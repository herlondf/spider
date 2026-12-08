//! Account & Sync in the main window: signing in with Google, noticing
//! changes to synced settings, syncing in the background and the sync
//! password (see `cloud.rs`).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use eframe::egui;
use spider_core::cloud::crypto::{Kdf, Key};
use spider_core::cloud::payload::{self, Secrets, Section};
use spider_core::cloud::{self as core_cloud, oauth};

use super::SpiderApp;
use crate::cloud::{
    self, Account, CloudCmd, Derived, LoginRun, Part, PasswordGoal, SECRETS, Stamp, SyncDone,
};
use crate::hosted::{Pending, take_done};
use crate::ui::toasts::Kind;

/// A change waits this long for more before it is uploaded.
const DEBOUNCE: Duration = Duration::from_secs(5);
/// Changes made on other computers are fetched this often.
const PULL_EVERY: Duration = Duration::from_secs(15 * 60);
/// After a failure, try again this long after.
const RETRY: Duration = Duration::from_secs(60);
const CHECK_EVERY: Duration = Duration::from_secs(2);

/// Dev and test runs never talk to Google by themselves.
fn dev_run() -> bool {
    cfg!(test)
        || std::env::var_os("SPIDER_SCREENSHOT").is_some()
        || std::env::var_os("SPIDER_NO_UPDATE_CHECK").is_some()
}

fn part_of(id: &str) -> Option<Part> {
    Part::ALL.into_iter().find(|p| p.id() == id)
}

impl SpiderApp {
    pub(super) fn cloud_tick(&mut self, ctx: &egui::Context) {
        self.cloud_poll(ctx);
        if dev_run() || !self.settings.cloud.signed_in() {
            return;
        }
        let rt = &self.cloud;
        if rt.last_check.is_none_or(|t| t.elapsed() >= CHECK_EVERY) {
            self.cloud.last_check = Some(Instant::now());
            self.notice_changes();
        }
        let rt = &self.cloud;
        let idle = !rt.busy() && rt.derive.is_none();
        let first = rt.last_try.is_none();
        let since_try = rt.last_try.map_or(Duration::MAX, |t| t.elapsed());
        let dirty = rt
            .dirty_since
            .is_some_and(|t| t.elapsed() >= DEBOUNCE && (rt.error.is_none() || since_try >= RETRY));
        if idle && (first || dirty || since_try >= PULL_EVERY) {
            self.start_sync(ctx);
        }
        if self.cloud.dirty_since.is_some() || self.cloud.busy() {
            ctx.request_repaint_after(CHECK_EVERY);
        }
    }

    /// Stamps the parts that changed here since the last look.
    pub(crate) fn notice_changes(&mut self) {
        let now = cloud::now_ms();
        let mut changed = false;
        let mut seen =
            |stamps: &mut BTreeMap<String, Stamp>, id: &str, hash: u64| match stamps.get_mut(id) {
                // First look after signing in: not a change, its age is unknown.
                None => {
                    stamps.insert(id.to_owned(), Stamp { updated: 0, hash });
                }
                Some(st) if st.hash != hash => {
                    *st = Stamp { updated: now, hash };
                    changed = true;
                }
                Some(_) => {}
            };
        for part in Part::ALL {
            if self.settings.cloud.syncs(part) {
                let hash = cloud::fingerprint_of(&self.settings, part);
                seen(&mut self.settings.cloud.stamps, part.id(), hash);
            }
        }
        if !self.settings.cloud.no_secrets {
            let hash = cloud::secrets_fingerprint(&cloud::secrets(&self.settings));
            seen(&mut self.settings.cloud.stamps, SECRETS, hash);
        }
        if changed && self.cloud.dirty_since.is_none() {
            self.cloud.dirty_since = Some(Instant::now());
        }
    }

    fn local_key(&self) -> Result<Key, String> {
        let dir = cloud::data_dir().ok_or_else(|| t!("No folder for Spider's settings"))?;
        cloud::local_key(&dir)
    }

    /// The sync key, opened with this computer's key when needed.
    fn sync_key(&mut self) -> Option<Key> {
        if self.cloud.key.is_none()
            && let Some(sealed) = &self.settings.cloud.key
            && let Ok(local) = self.local_key()
        {
            self.cloud.key = cloud::open_key(&local, sealed);
        }
        self.cloud.key
    }

    fn cloud_error(&mut self, e: String) {
        let e = if e == oauth::NO_DRIVE {
            no_drive_text()
        } else {
            e
        };
        if self.cloud.error.as_ref() != Some(&e) {
            self.toasts
                .push(Kind::Error, t!("Settings sync: {}", e), None);
        }
        self.cloud.error = Some(e);
    }

    fn start_sync(&mut self, ctx: &egui::Context) {
        self.cloud.last_try = Some(Instant::now());
        self.cloud.dirty_since = None;
        self.notice_changes();
        let c = &self.settings.cloud;
        let client = c.client();
        if !client.is_set() {
            return self.cloud_error(t!("no Google client is set up"));
        }
        let local_key = match self.local_key() {
            Ok(k) => k,
            Err(e) => return self.cloud_error(e),
        };
        let Some(refresh) = c
            .refresh
            .as_ref()
            .and_then(|s| cloud::open_text(&local_key, s))
        else {
            return self.cloud_error(t!("sign in again"));
        };
        if self.settings.cloud.device.is_empty() {
            self.settings.cloud.device = cloud::device_name();
        }
        let mut local = BTreeMap::new();
        for part in Part::ALL {
            if self.settings.cloud.syncs(part) {
                let (data, _) = cloud::without_secrets(&self.settings, part);
                let updated = self
                    .settings
                    .cloud
                    .stamps
                    .get(part.id())
                    .map_or(0, |s| s.updated);
                local.insert(part.id().to_owned(), Section { updated, data });
            }
        }
        let local_secrets = if self.settings.cloud.no_secrets {
            None
        } else {
            match (self.sync_key(), self.settings.cloud.kdf.clone()) {
                (Some(key), Some(kdf)) => {
                    let updated = self
                        .settings
                        .cloud
                        .stamps
                        .get(SECRETS)
                        .map_or(0, |s| s.updated);
                    Some(Secrets::seal(
                        &cloud::secrets(&self.settings),
                        &key,
                        &kdf,
                        updated,
                    ))
                }
                _ => None,
            }
        };
        let c = &self.settings.cloud;
        let request = core_cloud::Request {
            service: core_cloud::Service {
                endpoints: oauth::Endpoints::default(),
                client,
                drive: None,
            },
            refresh_token: refresh,
            device: c.device.clone(),
            file_id: c.file_id.clone(),
            local,
            local_secrets,
            now: cloud::now_ms(),
        };
        let paths: Vec<_> = self
            .settings
            .library
            .repos
            .iter()
            .map(|r| r.path.clone())
            .collect();
        self.cloud.sync = Some(Pending::spawn(ctx, move || {
            let mut request = request;
            if let Some(s) = request.local.get_mut(Part::Repositories.id()) {
                cloud::enrich_repositories(&mut s.data);
            }
            let index = cloud::local_index(&paths);
            let outcome = core_cloud::sync(request)?;
            Ok(SyncDone { outcome, index })
        }));
    }

    fn cloud_poll(&mut self, ctx: &egui::Context) {
        if let Some(run) = &self.cloud.login
            && let Some(r) = run.pending.poll()
        {
            self.cloud.login = None;
            match r {
                Ok((tokens, user)) => self.signed_in(tokens, user),
                Err(e) if e == oauth::NO_DRIVE => {
                    self.toasts.push(Kind::Error, no_drive_text(), None);
                }
                Err(e) => {
                    if !e.contains("cancelled") {
                        self.toasts
                            .push(Kind::Error, t!("Google sign-in: {}", e), None);
                    }
                }
            }
        }
        if let Some(r) = take_done(&mut self.cloud.sync) {
            match r {
                Ok(done) => self.apply_sync(done),
                Err(e) => self.cloud_error(e),
            }
        }
        if let Some(r) = take_done(&mut self.cloud.derive) {
            match r {
                Ok(d) => self.password_ready(d),
                Err(e) => self.toasts.push(Kind::Error, e, None),
            }
        }
        if let Some(r) = take_done(&mut self.cloud.deleting) {
            match r {
                Ok(()) => {
                    self.toasts
                        .push(Kind::Success, t!("Synced settings deleted"), None);
                    self.sign_out(ctx);
                }
                Err(e) => self.toasts.push(Kind::Error, e, None),
            }
        }
    }

    fn signed_in(&mut self, tokens: oauth::Tokens, user: oauth::UserInfo) {
        let Some(refresh) = tokens.refresh else {
            self.toasts.push(
                Kind::Error,
                t!(
                    "Google did not allow offline access. Remove Spider at myaccount.google.com/permissions and sign in again."
                ),
                None,
            );
            return;
        };
        let local = match self.local_key() {
            Ok(k) => k,
            Err(e) => return self.toasts.push(Kind::Error, e, None),
        };
        let c = &mut self.settings.cloud;
        c.refresh = Some(cloud::seal_text(&local, &refresh));
        c.account = Some(Account {
            email: user.email.clone(),
            name: user.name,
            picture: user.picture,
        });
        // A new start: what is synced wins over this computer's untouched settings.
        c.stamps.clear();
        c.file_id.clear();
        c.version = 0;
        if c.device.is_empty() {
            c.device = cloud::device_name();
        }
        self.cloud.error = None;
        self.cloud.last_try = None;
        self.toasts
            .push(Kind::Success, t!("Signed in as {}", user.email), None);
    }

    /// Puts what a sync brought into the settings.
    pub(crate) fn apply_sync(&mut self, done: SyncDone) {
        let SyncDone { outcome, index } = done;
        let merged = outcome.merged;
        let c = &mut self.settings.cloud;
        c.file_id = outcome.file_id;
        c.version = merged.doc.version;
        c.last_sync = cloud::now_ms() / 1000;
        self.cloud.error = None;

        // The secrets first, so the parts get them.
        let mut opened = None;
        if let Some(s) = merged
            .take_secrets
            .filter(|_| !self.settings.cloud.no_secrets)
        {
            match self.sync_key().map(|k| s.open(&k)) {
                Some(Ok(map)) => opened = Some((map, s.updated)),
                _ => {
                    self.cloud.needs_password = true;
                    self.cloud.pending_secrets = Some(s);
                }
            }
        }
        let mut touched: Vec<Part> = Vec::new();
        for (id, section) in merged.take {
            let Some(part) = part_of(&id).filter(|p| self.settings.cloud.syncs(*p)) else {
                continue;
            };
            let mut data = section.data;
            if let Some((map, _)) = &opened {
                payload::fill_secrets(&mut data, &format!("/{id}"), map);
            }
            cloud::keep_local_secrets(&self.settings, part, &mut data);
            if let Err(e) = cloud::apply(&mut self.settings, part, &data, &index) {
                self.toasts
                    .push(Kind::Error, t!("Settings sync: {}", e), None);
            }
            self.settings.cloud.stamps.insert(
                id,
                Stamp {
                    updated: section.updated,
                    hash: 0,
                },
            );
            touched.push(part);
        }
        if let Some((map, updated)) = &opened {
            cloud::apply_secrets(&mut self.settings, map);
            touched.extend(
                payload::secret_sections(map)
                    .iter()
                    .filter_map(|id| part_of(id)),
            );
            let hash = cloud::secrets_fingerprint(&cloud::secrets(&self.settings));
            self.settings.cloud.stamps.insert(
                SECRETS.into(),
                Stamp {
                    updated: *updated,
                    hash,
                },
            );
            self.cloud.needs_password = false;
            self.cloud.pending_secrets = None;
        }
        // What was just applied is not a change made here.
        for part in touched {
            let hash = cloud::fingerprint_of(&self.settings, part);
            if let Some(st) = self.settings.cloud.stamps.get_mut(part.id()) {
                st.hash = hash;
            }
        }
        cloud::prune_remote_repos(&mut self.settings, &index);
    }

    fn password_ready(&mut self, d: Derived) {
        let local = match self.local_key() {
            Ok(k) => k,
            Err(e) => return self.toasts.push(Kind::Error, e, None),
        };
        match d.goal {
            PasswordGoal::Unlock => {
                let Some(pending) = self.cloud.pending_secrets.clone() else {
                    return;
                };
                let map = match pending.open(&d.key) {
                    Ok(m) => m,
                    Err(_) => {
                        return self
                            .toasts
                            .push(Kind::Error, t!("Wrong sync password"), None);
                    }
                };
                self.store_key(&local, d.key, d.kdf);
                cloud::apply_secrets(&mut self.settings, &map);
                let hash = cloud::secrets_fingerprint(&cloud::secrets(&self.settings));
                self.settings.cloud.stamps.insert(
                    SECRETS.into(),
                    Stamp {
                        updated: pending.updated,
                        hash,
                    },
                );
                self.cloud.needs_password = false;
                self.cloud.pending_secrets = None;
                self.notice_changes();
                self.toasts
                    .push(Kind::Success, t!("Synced tokens and keys unlocked"), None);
            }
            PasswordGoal::Set => {
                self.store_key(&local, d.key, d.kdf);
                // Sealed again with the new key: upload them.
                let hash = cloud::secrets_fingerprint(&cloud::secrets(&self.settings));
                self.settings.cloud.stamps.insert(
                    SECRETS.into(),
                    Stamp {
                        updated: cloud::now_ms(),
                        hash,
                    },
                );
                self.cloud.needs_password = false;
                self.cloud.pending_secrets = None;
                self.cloud.soon();
                self.toasts
                    .push(Kind::Success, t!("Sync password saved"), None);
            }
        }
    }

    fn store_key(&mut self, local: &Key, key: Key, kdf: Kdf) {
        self.settings.cloud.key = Some(spider_core::cloud::crypto::seal(local, &key));
        self.settings.cloud.kdf = Some(kdf);
        self.cloud.key = Some(key);
    }

    fn sign_out(&mut self, _ctx: &egui::Context) {
        let refresh = self.local_key().ok().and_then(|k| {
            self.settings
                .cloud
                .refresh
                .as_ref()
                .and_then(|s| cloud::open_text(&k, s))
        });
        if let Some(token) = refresh {
            // Best effort: the account page also lists Spider's access.
            std::thread::spawn(move || {
                let _ = oauth::revoke(&oauth::Endpoints::default(), &token);
            });
        }
        let c = &mut self.settings.cloud;
        c.account = None;
        c.refresh = None;
        c.key = None;
        c.kdf = None;
        c.stamps.clear();
        c.file_id.clear();
        c.version = 0;
        c.last_sync = 0;
        c.remote_repos.clear();
        if let Some(run) = &self.cloud.login {
            run.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.cloud = Default::default();
    }

    pub(super) fn handle_cloud(&mut self, cmd: CloudCmd, ctx: &egui::Context) {
        match cmd {
            CloudCmd::Show => {
                self.settings_window.open = true;
                self.settings_window.select("sync");
            }
            CloudCmd::SignIn => {
                if self.cloud.login.is_some() {
                    return;
                }
                let client = self.settings.cloud.client();
                if !client.is_set() {
                    return self.toasts.push(
                        Kind::Error,
                        t!("Set up a Google OAuth client first (see Advanced)"),
                        None,
                    );
                }
                let login = match oauth::Login::start(oauth::Endpoints::default(), client) {
                    Ok(l) => l,
                    Err(e) => return self.toasts.push(Kind::Error, e, None),
                };
                let url = login.url.clone();
                ctx.open_url(egui::OpenUrl::new_tab(url.clone()));
                let cancel = Arc::new(AtomicBool::new(false));
                let flag = cancel.clone();
                let pending = Pending::spawn(ctx, move || {
                    login.finish(&flag, Duration::from_secs(5 * 60))
                });
                self.cloud.login = Some(LoginRun {
                    pending,
                    cancel,
                    url,
                });
            }
            CloudCmd::CancelSignIn => {
                if let Some(run) = self.cloud.login.take() {
                    run.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            CloudCmd::SignOut => {
                self.sign_out(ctx);
                self.toasts
                    .push(Kind::Info, t!("Signed out of Google"), None);
            }
            CloudCmd::SyncNow => {
                if self.settings.cloud.signed_in() && !self.cloud.busy() {
                    self.cloud.error = None;
                    self.start_sync(ctx);
                }
            }
            CloudCmd::SetPassword(password) => {
                self.cloud.derive = Some(Pending::spawn(ctx, move || {
                    let kdf = Kdf::new();
                    let key = kdf.derive(&password)?;
                    Ok(Derived {
                        kdf,
                        key,
                        goal: PasswordGoal::Set,
                    })
                }));
            }
            CloudCmd::Unlock(password) => {
                let Some(kdf) = self.cloud.pending_secrets.as_ref().map(|s| s.kdf.clone()) else {
                    return;
                };
                self.cloud.derive = Some(Pending::spawn(ctx, move || {
                    let key = kdf.derive(&password)?;
                    Ok(Derived {
                        kdf,
                        key,
                        goal: PasswordGoal::Unlock,
                    })
                }));
            }
            CloudCmd::DeleteData => {
                let c = &self.settings.cloud;
                let Ok(local) = self.local_key() else { return };
                let Some(refresh) = c.refresh.as_ref().and_then(|s| cloud::open_text(&local, s))
                else {
                    return;
                };
                let service = core_cloud::Service {
                    endpoints: oauth::Endpoints::default(),
                    client: c.client(),
                    drive: None,
                };
                self.cloud.deleting = Some(Pending::spawn(ctx, move || {
                    core_cloud::delete(&service, &refresh)
                }));
            }
        }
    }
}

/// What to do when Google signed in without Drive access.
fn no_drive_text() -> String {
    t!(
        "Google did not allow Spider to keep its settings in your Drive. Sign in again (sign out first if needed) and, on Google's page, tick the box \"See, create and delete its own configuration data in your Google Drive\"."
    )
}
