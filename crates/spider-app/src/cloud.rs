//! Account & Sync: Google sign-in and Spider's settings kept in the user's
//! own Google Drive (see `spider_core::cloud`).
//!
//! The settings are synced in parts ([`Part`]); each part remembers when
//! it last changed here, and the newer copy wins. Tokens and API keys are
//! taken out of the parts and synced sealed with the sync password.
//! Things that only make sense on this computer (window, open tabs, paths
//! of tools, caches) are never synced.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use spider_core::cloud::crypto::{self, Kdf, Key, Sealed};
use spider_core::cloud::payload::{self, SecretMap};
use spider_core::cloud::{fingerprint, normalize_remote, oauth};

use crate::settings::Settings;

/// A part of the settings that is synced (or not) as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Preferences,
    Shortcuts,
    Commands,
    Ai,
    Profiles,
    Repositories,
    Accounts,
}

impl Part {
    pub const ALL: [Part; 7] = [
        Part::Preferences,
        Part::Shortcuts,
        Part::Commands,
        Part::Ai,
        Part::Profiles,
        Part::Repositories,
        Part::Accounts,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Part::Preferences => "preferences",
            Part::Shortcuts => "shortcuts",
            Part::Commands => "commands",
            Part::Ai => "ai",
            Part::Profiles => "profiles",
            Part::Repositories => "repositories",
            Part::Accounts => "accounts",
        }
    }

    pub fn label(self) -> String {
        match self {
            Part::Preferences => t!("Preferences"),
            Part::Shortcuts => t!("Keyboard shortcuts"),
            Part::Commands => t!("Custom commands"),
            Part::Ai => t!("AI settings"),
            Part::Profiles => t!("Identity profiles"),
            Part::Repositories => t!("Repositories and workspaces"),
            Part::Accounts => t!("Hosted service accounts"),
        }
    }

    pub fn hint(self) -> String {
        match self {
            Part::Preferences => {
                t!("Appearance, language, history, diff, commit, Git and safety options")
            }
            Part::Shortcuts => t!("Your changes to the keyboard shortcuts"),
            Part::Commands => t!("Your custom commands"),
            Part::Ai => t!("Provider, models and prompts (keys only with the sync password)"),
            Part::Profiles => t!("Names, emails and signing keys of your profiles"),
            Part::Repositories => t!(
                "Names, colors, groups, issue links and workspaces; repositories not cloned on this computer are listed to clone"
            ),
            Part::Accounts => t!(
                "GitHub, GitLab… accounts and their options (tokens only with the sync password)"
            ),
        }
    }
}

/// The Google account Spider is signed in with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Account {
    pub email: String,
    pub name: String,
    pub picture: String,
}

/// When a part last changed here and what it looked like then.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Stamp {
    /// Unix milliseconds; 0 = not changed since signing in here.
    pub updated: u64,
    pub hash: u64,
}

/// A synced repository that is not on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RemoteRepo {
    pub name: String,
    pub url: String,
    pub folder: String,
}

/// Saved with the settings (`Settings::cloud`); never synced itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CloudSettings {
    pub account: Option<Account>,
    /// The Google refresh token, sealed with this computer's local key.
    pub refresh: Option<Sealed>,
    /// OAuth client of a self-built Spider (Settings > Account & Sync > Advanced).
    pub client_id: String,
    pub client_secret: String,
    /// Ids of the parts not synced.
    pub off: BTreeSet<String>,
    /// Do not sync tokens and API keys at all.
    pub no_secrets: bool,
    /// The key derived from the sync password, sealed with the local key.
    pub key: Option<Sealed>,
    pub kdf: Option<Kdf>,
    /// Per part id (and "secrets").
    pub stamps: BTreeMap<String, Stamp>,
    pub file_id: String,
    pub version: u64,
    /// Unix seconds of the last successful sync.
    pub last_sync: u64,
    /// This computer, as named in the synced file.
    pub device: String,
    pub remote_repos: Vec<RemoteRepo>,
}

impl CloudSettings {
    pub fn signed_in(&self) -> bool {
        self.account.is_some() && self.refresh.is_some()
    }

    pub fn syncs(&self, part: Part) -> bool {
        !self.off.contains(part.id())
    }

    /// The OAuth client: the Settings override, else the one built in.
    pub fn client(&self) -> oauth::Client {
        if !self.client_id.trim().is_empty() {
            return oauth::Client {
                id: self.client_id.trim().to_owned(),
                secret: self.client_secret.trim().to_owned(),
            };
        }
        oauth::Client {
            id: option_env!("SPIDER_GOOGLE_CLIENT_ID")
                .unwrap_or_default()
                .to_owned(),
            secret: option_env!("SPIDER_GOOGLE_CLIENT_SECRET")
                .unwrap_or_default()
                .to_owned(),
        }
    }
}

pub const SECRETS: &str = "secrets";

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ----- Parts of the settings -----

fn put<T: Serialize>(out: &mut Map<String, Value>, name: &str, field: &T, keep: &[&str]) {
    let mut v = serde_json::to_value(field).unwrap_or(Value::Null);
    if let Value::Object(m) = &mut v {
        for k in keep {
            m.remove(*k);
        }
    }
    out.insert(name.to_owned(), v);
}

/// Replaces `field` with the synced copy, keeping this computer's `keep` keys.
fn get<T: Serialize + DeserializeOwned>(
    data: &Value,
    name: &str,
    field: &mut T,
    keep: &[&str],
) -> Result<(), String> {
    let Some(remote) = data.get(name) else {
        return Ok(());
    };
    let mut remote = remote.clone();
    if let (Value::Object(r), Ok(Value::Object(local))) =
        (&mut remote, serde_json::to_value(&*field))
    {
        for k in keep {
            match local.get(*k) {
                Some(v) => r.insert((*k).to_owned(), v.clone()),
                None => r.remove(*k),
            };
        }
    }
    *field = serde_json::from_value(remote).map_err(|e| format!("{name}: {e}"))?;
    Ok(())
}

/// The fields of each part, with the keys that stay on this computer.
macro_rules! fields {
    ($part:expr, $f:ident) => {
        match $part {
            Part::Preferences => {
                $f!(language, []);
                $f!(theme, []);
                $f!(zoom, []);
                $f!(pull, []);
                $f!(prefs, ["git_path"]);
                $f!(diff, []);
                $f!(history, ["repos", "recent_searches"]);
                $f!(details, []);
                $f!(commit, []);
                $f!(refs, []);
                $f!(submodules, []);
                $f!(sync, ["no_auto_fetch"]);
                $f!(background, ["last_update_check", "update_available"]);
                $f!(safety, []);
            }
            Part::Shortcuts => $f!(keymap, []),
            Part::Commands => $f!(custom, []),
            Part::Ai => $f!(ai, []),
            Part::Profiles => $f!(profiles, []),
            Part::Accounts => {
                $f!(accounts, []);
                $f!(forge, ["remotes"]);
            }
            Part::Repositories => {}
        }
    };
}

/// A part as JSON, secrets included.
pub fn extract(s: &Settings, part: Part) -> Value {
    let mut out = Map::new();
    macro_rules! out {
        ($name:ident, [$($k:literal),*]) => {
            put(&mut out, stringify!($name), &s.$name, &[$($k),*])
        };
    }
    fields!(part, out);
    if part == Part::Repositories {
        return repositories(s);
    }
    Value::Object(out)
}

/// Puts a synced part into the settings.
pub fn apply(
    s: &mut Settings,
    part: Part,
    data: &Value,
    index: &[LocalRepo],
) -> Result<(), String> {
    if part == Part::Repositories {
        apply_repositories(s, data, index);
        return Ok(());
    }
    let mut result = Ok(());
    macro_rules! take {
        ($name:ident, [$($k:literal),*]) => {
            if let Err(e) = get(data, stringify!($name), &mut s.$name, &[$($k),*]) {
                result = Err(e);
            }
        };
    }
    fields!(part, take);
    result
}

/// The part without its secrets, and the secrets keyed by
/// "/part/pointer".
pub fn without_secrets(s: &Settings, part: Part) -> (Value, SecretMap) {
    let mut v = extract(s, part);
    let mut map = SecretMap::new();
    payload::split_secrets(&mut v, &format!("/{}", part.id()), &mut map);
    (v, map)
}

/// Every secret of the synced parts.
pub fn secrets(s: &Settings) -> SecretMap {
    let mut all = SecretMap::new();
    for part in Part::ALL {
        if s.cloud.syncs(part) {
            all.extend(without_secrets(s, part).1);
        }
    }
    all
}

/// Puts synced secrets into the settings (only where they belong).
pub fn apply_secrets(s: &mut Settings, map: &SecretMap) {
    for part in Part::ALL {
        if !s.cloud.syncs(part) || part == Part::Repositories {
            continue;
        }
        let prefix = format!("/{}", part.id());
        let mut v = extract(s, part);
        let mut changed = false;
        for (path, secret) in map {
            if let Some(rel) = path.strip_prefix(&prefix)
                && rel.starts_with('/')
                && let Some(Value::String(old)) = v.pointer_mut(rel)
                && old != secret
            {
                *old = secret.clone();
                changed = true;
            }
        }
        if changed {
            let _ = apply(s, part, &v, &[]);
        }
    }
}

/// Fills empty secrets of a synced part with this computer's.
pub fn keep_local_secrets(s: &Settings, part: Part, data: &mut Value) {
    let (_, mine) = without_secrets(s, part);
    payload::fill_secrets(data, &format!("/{}", part.id()), &mine);
}

pub fn fingerprint_of(s: &Settings, part: Part) -> u64 {
    fingerprint(&extract(s, part))
}

pub fn secrets_fingerprint(map: &SecretMap) -> u64 {
    fingerprint(&serde_json::to_value(map).unwrap_or(Value::Null))
}

// ----- Repositories -----

/// A repository of this computer's list, as other computers know it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocalRepo {
    pub path: PathBuf,
    /// Normalized remote URL (see `normalize_remote`).
    pub remote: String,
    /// `repo_settings::shared_key` of the repository.
    pub shared_key: String,
}

fn repositories(s: &Settings) -> Value {
    let lib = &s.library;
    let repos: Vec<Value> = lib
        .repos
        .iter()
        .map(|r| {
            serde_json::json!({
                "path": r.path,
                "name": r.name,
                "folder": r.folder,
                "color": r.color,
            })
        })
        .collect();
    let rules: Map<String, Value> = s
        .history
        .repos
        .iter()
        .filter(|(k, p)| k.starts_with("common:") && !p.issue_rules.is_empty())
        .map(|(k, p)| {
            (
                k.clone(),
                serde_json::to_value(&p.issue_rules).unwrap_or(Value::Null),
            )
        })
        .collect();
    serde_json::json!({
        "folders": lib.folders,
        "workspaces": lib.workspaces.iter().map(|w| w.name.clone()).filter(|n| !n.is_empty()).collect::<Vec<_>>(),
        "repos": repos,
        "issue_rules": rules,
    })
}

/// The shared key of the repository at `path` (as `repo_settings::shared_key`).
fn shared_key(path: &Path) -> Option<String> {
    let repo = spider_core::Repo::open(path).ok()?;
    let dir = repo.common_dir();
    let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let text = dir.to_string_lossy();
    Some(format!("common:{}", text.trim_end_matches(['/', '\\'])))
}

fn remote_of(path: &Path) -> Option<String> {
    let repo = spider_core::Repo::open(path).ok()?;
    let remotes = repo.remotes().ok()?;
    remotes
        .iter()
        .find(|r| r.name == "origin")
        .or(remotes.first())
        .map(|r| r.url.clone())
}

/// What other computers need to recognise the repositories: their remote
/// URL and their issue links. Runs git, so it runs in the background.
pub fn enrich_repositories(data: &mut Value) {
    let rules = data
        .get("issue_rules")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(repos) = data.get_mut("repos").and_then(Value::as_array_mut) {
        for r in repos {
            let Some(path) = r.get("path").and_then(Value::as_str).map(PathBuf::from) else {
                continue;
            };
            if let Some(url) = remote_of(&path) {
                r["remote"] = Value::String(url);
            }
            if let Some(key) = shared_key(&path)
                && let Some(list) = rules.get(&key)
            {
                r["issue_rules"] = list.clone();
            }
        }
    }
    if let Some(o) = data.as_object_mut() {
        o.remove("issue_rules");
    }
}

/// This computer's repositories with their remotes. Runs git.
pub fn local_index(paths: &[PathBuf]) -> Vec<LocalRepo> {
    paths
        .iter()
        .map(|p| LocalRepo {
            path: p.clone(),
            remote: remote_of(p)
                .map(|u| normalize_remote(&u))
                .unwrap_or_default(),
            shared_key: shared_key(p).unwrap_or_default(),
        })
        .collect()
}

fn apply_repositories(s: &mut Settings, data: &Value, index: &[LocalRepo]) {
    let text = |v: &Value, k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let lib = &mut s.library;
    if let Some(folders) = data.get("folders").and_then(Value::as_array) {
        for f in folders.iter().filter_map(Value::as_str) {
            if !lib.folders.iter().any(|x| x == f) {
                lib.folders.push(f.to_owned());
            }
        }
    }
    if let Some(names) = data.get("workspaces").and_then(Value::as_array) {
        for n in names.iter().filter_map(Value::as_str) {
            if !n.is_empty() && !lib.workspaces.iter().any(|w| w.name == n) {
                lib.workspaces.push(crate::repos::Workspace {
                    name: n.to_owned(),
                    ..Default::default()
                });
            }
        }
    }
    let mut elsewhere = Vec::new();
    for r in data
        .get("repos")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let url = text(r, "remote");
        let norm = (!url.is_empty()).then(|| normalize_remote(&url));
        let path = PathBuf::from(text(r, "path"));
        let found = index
            .iter()
            .find(|l| {
                norm.as_ref()
                    .is_some_and(|n| !l.remote.is_empty() && &l.remote == n)
            })
            .or_else(|| index.iter().find(|l| l.path == path))
            .cloned()
            .or_else(|| {
                // The same path on this computer, not yet in the list.
                (!path.as_os_str().is_empty() && path.join(".git").exists()).then(|| LocalRepo {
                    path: path.clone(),
                    shared_key: shared_key(&path).unwrap_or_default(),
                    ..Default::default()
                })
            });
        match found {
            Some(local) => {
                let e = lib.entry(&local.path);
                let name = text(r, "name");
                if !name.is_empty() {
                    e.name = name;
                }
                e.folder = text(r, "folder");
                if let Some(c) = r.get("color") {
                    e.color = serde_json::from_value(c.clone()).unwrap_or(e.color);
                }
                if let Some(rules) = r.get("issue_rules")
                    && !local.shared_key.is_empty()
                    && let Ok(rules) = serde_json::from_value(rules.clone())
                {
                    s.history
                        .repos
                        .entry(local.shared_key.clone())
                        .or_default()
                        .issue_rules = rules;
                }
            }
            None if !url.is_empty() => {
                let name = Some(text(r, "name"))
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| repo_name(&url));
                elsewhere.push(RemoteRepo {
                    name,
                    url,
                    folder: text(r, "folder"),
                });
            }
            None => {}
        }
    }
    s.cloud.remote_repos = elsewhere;
    prune_remote_repos(s, index);
}

/// Drops synced repositories that are on this computer by now.
pub fn prune_remote_repos(s: &mut Settings, index: &[LocalRepo]) {
    let mut seen = BTreeSet::new();
    s.cloud.remote_repos.retain(|r| {
        let n = normalize_remote(&r.url);
        seen.insert(n.clone()) && !index.iter().any(|l| l.remote == n)
    });
}

/// "spider" from "git@github.com:me/spider.git".
pub fn repo_name(url: &str) -> String {
    let n = normalize_remote(url);
    n.rsplit('/').next().unwrap_or(&n).to_owned()
}

// ----- This computer's key -----

/// Where Spider keeps its files: the settings folder.
pub fn data_dir() -> Option<PathBuf> {
    if cfg!(test) {
        return Some(std::env::temp_dir().join("spider-test-data"));
    }
    std::env::var_os("SPIDER_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("SPIDER_SCREENSHOT")
                .map(|_| std::env::temp_dir().join("spider-screenshot"))
        })
        .or_else(|| eframe::storage_dir("Spider"))
}

/// A random key kept in `sync.key` in the settings folder (readable only
/// by the user). It seals the Google refresh token and the sync key in the
/// settings file, so copying that file alone does not reveal them.
pub fn local_key(dir: &Path) -> Result<Key, String> {
    let path = dir.join("sync.key");
    if let Ok(text) = std::fs::read_to_string(&path)
        && let Some(key) = crypto::key_from_base64(text.trim())
    {
        return Ok(key);
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let key: Key = crypto::random();
    write_private(&path, crypto::key_to_base64(&key).as_bytes()).map_err(|e| e.to_string())?;
    Ok(key)
}

fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)?.write_all(data)
}

pub fn seal_text(local: &Key, text: &str) -> Sealed {
    crypto::seal(local, text.as_bytes())
}

pub fn open_text(local: &Key, sealed: &Sealed) -> Option<String> {
    crypto::open(local, sealed)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
}

pub fn open_key(local: &Key, sealed: &Sealed) -> Option<Key> {
    crypto::open(local, sealed).ok()?.try_into().ok()
}

/// A name for this computer in the synced file.
pub fn device_name() -> String {
    let host = std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .or_else(|| {
            std::fs::read_to_string("/etc/hostname")
                .ok()
                .map(|s| s.trim().to_owned())
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "computer".into());
    format!("{host}-{}", crypto::base64url(&crypto::random::<4>()))
}

// ----- While the app runs -----

/// What the Account & Sync screens ask the app to do.
#[derive(Debug, Clone)]
pub enum CloudCmd {
    /// Open Settings > Account & Sync.
    Show,
    SignIn,
    CancelSignIn,
    SignOut,
    SyncNow,
    /// Set (or change) the sync password.
    SetPassword(String),
    /// Open the synced secrets with the password set on another computer.
    Unlock(String),
    /// Delete the synced file from Drive and sign out.
    DeleteData,
}

pub struct LoginRun {
    pub pending: crate::hosted::Pending<(oauth::Tokens, oauth::UserInfo)>,
    pub cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The browser page, to open again.
    pub url: String,
}

pub struct SyncDone {
    pub outcome: spider_core::cloud::Outcome,
    pub index: Vec<LocalRepo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordGoal {
    Set,
    Unlock,
}

pub struct Derived {
    pub kdf: Kdf,
    pub key: Key,
    pub goal: PasswordGoal,
}

/// Sync state while the app runs (`SpiderApp::cloud`).
#[derive(Default)]
pub struct Runtime {
    pub login: Option<LoginRun>,
    pub sync: Option<crate::hosted::Pending<SyncDone>>,
    pub derive: Option<crate::hosted::Pending<Derived>>,
    pub deleting: Option<crate::hosted::Pending<()>>,
    /// The last sync failed.
    pub error: Option<String>,
    /// The synced secrets need the sync password set on another computer.
    pub needs_password: bool,
    pub pending_secrets: Option<payload::Secrets>,
    /// The sync key, once opened.
    pub key: Option<Key>,
    /// Something synced changed here at this time.
    pub dirty_since: Option<std::time::Instant>,
    pub last_check: Option<std::time::Instant>,
    pub last_try: Option<std::time::Instant>,
}

/// The small sign in the status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Indicator {
    Syncing,
    Locked,
    Error(String),
}

impl Runtime {
    pub fn busy(&self) -> bool {
        self.sync.is_some() || self.deleting.is_some()
    }

    pub fn indicator(&self, s: &CloudSettings) -> Option<Indicator> {
        if !s.signed_in() {
            return None;
        }
        if self.busy() {
            Some(Indicator::Syncing)
        } else if let Some(e) = &self.error {
            Some(Indicator::Error(e.clone()))
        } else if self.needs_password {
            Some(Indicator::Locked)
        } else {
            None
        }
    }

    /// Sync at the next chance.
    pub fn soon(&mut self) {
        let long_ago = std::time::Instant::now()
            .checked_sub(std::time::Duration::from_secs(60))
            .unwrap_or_else(std::time::Instant::now);
        self.dirty_since = Some(long_ago);
    }
}
