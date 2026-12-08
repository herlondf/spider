//! Settings > Account & Sync: the Google account, what is synced, the sync
//! password; the sign in the status bar; synced repositories that are not
//! on this computer (Repository Manager). See `cloud.rs`.

use std::cell::RefCell;
use std::collections::HashMap;

use eframe::egui::{self, RichText};

use crate::cloud::{CloudCmd, Indicator, Part, RemoteRepo, Runtime};
use crate::command::{Command, Commands};
use crate::icons;
use crate::settings::Settings;
use crate::theme;
use crate::ui::dialogs::Dialog;

/// Text typed in the section.
#[derive(Default)]
pub struct State {
    password: String,
    confirm: String,
    unlock: String,
    /// "Change password…" is open.
    changing: bool,
    /// "Delete synced data" asks again.
    confirm_delete: bool,
}

fn guide_url() -> String {
    format!(
        "{}/blob/main/docs/google-sync.md",
        crate::ui::settings::REPO_URL
    )
}

pub fn section(
    ui: &mut egui::Ui,
    st: &mut State,
    settings: &mut Settings,
    rt: &Runtime,
    cmds: &mut Commands,
) {
    ui.label(theme::strong(t!("Account & Sync")).size(16.0));
    ui.add_space(6.0);
    ui.label(t!(
        "Sign in with Google to keep Spider's settings the same on every computer. They are kept in a hidden folder of your own Google Drive that only Spider can see; there is no Spider server."
    ));
    ui.add_space(theme::SPACE_M);
    account_card(ui, settings, rt, cmds);
    if !settings.cloud.signed_in() {
        ui.add_space(theme::SPACE_L);
        advanced(ui, st, settings, cmds);
        return;
    }

    ui.add_space(theme::SPACE_L);
    ui.label(theme::strong(t!("What to sync")));
    for part in Part::ALL {
        let mut on = settings.cloud.syncs(part);
        if ui
            .checkbox(&mut on, part.label())
            .on_hover_text(part.hint())
            .changed()
        {
            if on {
                settings.cloud.off.remove(part.id());
            } else {
                settings.cloud.off.insert(part.id().to_owned());
            }
        }
    }
    ui.weak(t!(
        "Never synced: window size, open tabs, caches, the git program, the terminal and other tools of this computer."
    ));

    ui.add_space(theme::SPACE_L);
    secrets(ui, st, settings, rt, cmds);
    ui.add_space(theme::SPACE_L);
    advanced(ui, st, settings, cmds);
}

/// The account with its sign-in / sign-out button and the sync state.
/// Also used by the first-run assistant.
pub fn account_card(ui: &mut egui::Ui, settings: &Settings, rt: &Runtime, cmds: &mut Commands) {
    let c = &settings.cloud;
    egui::Frame::group(ui.style())
        .inner_margin(theme::SPACE_L)
        .show(ui, |ui| {
            ui.set_width(ui.available_width().min(520.0));
            match (&c.account, &rt.login) {
                (Some(acc), _) if c.signed_in() => {
                    ui.horizontal(|ui| {
                        picture(ui, &acc.picture, &acc.name, &acc.email, 40.0);
                        ui.vertical(|ui| {
                            let name = if acc.name.is_empty() {
                                &acc.email
                            } else {
                                &acc.name
                            };
                            ui.label(theme::strong(name.as_str()));
                            ui.weak(acc.email.as_str());
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button(format!("{} {}", icons::SIGN_OUT, t!("Sign out")))
                                .clicked()
                            {
                                cmds.push(Command::Cloud(CloudCmd::SignOut));
                            }
                        });
                    });
                    ui.add_space(theme::SPACE_S);
                    ui.horizontal(|ui| {
                        state_line(ui, settings, rt);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(
                                    !rt.busy(),
                                    egui::Button::new(format!(
                                        "{} {}",
                                        icons::ARROWS_CLOCKWISE,
                                        t!("Sync now")
                                    )),
                                )
                                .clicked()
                            {
                                cmds.push(Command::Cloud(CloudCmd::SyncNow));
                            }
                        });
                    });
                }
                (_, Some(run)) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(t!("Waiting for you to allow Spider in the browser…"));
                    });
                    ui.horizontal(|ui| {
                        if ui.button(t!("Open the page again")).clicked() {
                            cmds.push(Command::OpenUrl(run.url.clone()));
                        }
                        if ui.button(t!("Cancel")).clicked() {
                            cmds.push(Command::Cloud(CloudCmd::CancelSignIn));
                        }
                    });
                }
                _ => {
                    let ready = c.client().is_set();
                    let button = egui::Button::new(
                        RichText::new(format!("{}  {}", icons::USER_CIRCLE, t!("Sign in with Google")))
                            .size(14.0),
                    )
                    .min_size(egui::vec2(220.0, 32.0));
                    if ui.add_enabled(ready, button).clicked() {
                        cmds.push(Command::Cloud(CloudCmd::SignIn));
                    }
                    if ready {
                        ui.weak(t!(
                            "Your browser opens; allow Spider there and come back. Spider asks only for your name, email and its own folder in Drive."
                        ));
                    } else {
                        ui.label(t!(
                            "This copy of Spider has no Google client set up. Create one (it takes a few minutes) and enter it under Advanced."
                        ));
                        if ui.link(t!("How to set it up")).clicked() {
                            cmds.push(Command::OpenUrl(guide_url()));
                        }
                    }
                }
            }
        });
}

fn state_line(ui: &mut egui::Ui, settings: &Settings, rt: &Runtime) {
    if rt.busy() {
        ui.spinner();
        ui.weak(t!("Syncing…"));
    } else if let Some(e) = &rt.error {
        ui.colored_label(
            ui.visuals().error_fg_color,
            format!("{} {e}", icons::WARNING),
        );
    } else if settings.cloud.last_sync > 0 {
        let now = (crate::cloud::now_ms() / 1000) as i64;
        ui.weak(t!(
            "Last synced {}",
            crate::util::relative_time(settings.cloud.last_sync as i64, now)
        ));
    } else {
        ui.weak(t!("Not synced yet"));
    }
}

fn secrets(
    ui: &mut egui::Ui,
    st: &mut State,
    settings: &mut Settings,
    rt: &Runtime,
    cmds: &mut Commands,
) {
    ui.label(theme::strong(t!("Tokens and API keys")));
    let mut sync = !settings.cloud.no_secrets;
    ui.checkbox(&mut sync, t!("Sync them, encrypted with a sync password"))
        .on_hover_text(t!(
            "Account tokens and AI keys are encrypted on this computer (Argon2id and XChaCha20-Poly1305) before they reach Google Drive."
        ));
    settings.cloud.no_secrets = !sync;
    if !sync {
        ui.weak(t!("Sign in to your accounts again on each computer."));
        return;
    }
    let deriving = rt.derive.is_some();
    if rt.needs_password {
        ui.label(t!(
            "Tokens and keys were synced from another computer. Enter the sync password you chose there."
        ));
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut st.unlock)
                    .password(true)
                    .hint_text(t!("Sync password"))
                    .desired_width(220.0),
            );
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui
                .add_enabled(
                    !deriving && !st.unlock.is_empty(),
                    egui::Button::new(t!("Unlock")),
                )
                .clicked()
                || enter)
                && !st.unlock.is_empty()
            {
                cmds.push(Command::Cloud(CloudCmd::Unlock(std::mem::take(
                    &mut st.unlock,
                ))));
            }
            if deriving {
                ui.spinner();
            }
        });
        ui.weak(t!(
            "Forgot it? Set a new password below: this computer's tokens are synced with it, and the other computers ask for it."
        ));
    } else if settings.cloud.key.is_some() {
        ui.horizontal(|ui| {
            ui.label(format!(
                "{} {}",
                icons::LOCK,
                t!("Encrypted with your sync password")
            ));
            if !st.changing && ui.button(t!("Change password…")).clicked() {
                st.changing = true;
            }
        });
        if !st.changing {
            return;
        }
    } else {
        ui.label(t!(
            "Choose a sync password. You will type it once on each computer you sign in on."
        ));
    }
    new_password(ui, st, deriving, cmds);
}

fn new_password(ui: &mut egui::Ui, st: &mut State, deriving: bool, cmds: &mut Commands) {
    egui::Grid::new("sync-password")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label(t!("New sync password"));
            ui.add(
                egui::TextEdit::singleline(&mut st.password)
                    .password(true)
                    .desired_width(220.0),
            );
            ui.end_row();
            ui.label(t!("Repeat it"));
            ui.add(
                egui::TextEdit::singleline(&mut st.confirm)
                    .password(true)
                    .desired_width(220.0),
            );
            ui.end_row();
        });
    let short = st.password.chars().count() < 8;
    let differ = st.password != st.confirm;
    if !st.password.is_empty() && short {
        ui.weak(t!("Use at least 8 characters."));
    } else if !st.confirm.is_empty() && differ {
        ui.colored_label(ui.visuals().error_fg_color, t!("The passwords differ."));
    }
    ui.label(
        RichText::new(t!(
            "Spider cannot recover this password. If you lose it, the synced tokens and keys are lost (your other settings are not): set a new one and sign in to your accounts again."
        ))
        .color(ui.visuals().warn_fg_color),
    );
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                !deriving && !short && !differ,
                egui::Button::new(t!("Save password")),
            )
            .clicked()
        {
            cmds.push(Command::Cloud(CloudCmd::SetPassword(std::mem::take(
                &mut st.password,
            ))));
            st.confirm.clear();
            st.changing = false;
        }
        if st.changing && ui.button(t!("Cancel")).clicked() {
            st.changing = false;
            st.password.clear();
            st.confirm.clear();
        }
        if deriving {
            ui.spinner();
        }
    });
}

fn advanced(ui: &mut egui::Ui, st: &mut State, settings: &mut Settings, cmds: &mut Commands) {
    egui::CollapsingHeader::new(t!("Advanced"))
        .id_salt("sync-advanced")
        .show(ui, |ui| {
            ui.weak(t!(
                "The Google OAuth client (type \"Desktop app\") Spider signs in with. Builds from GitHub have one; a self-built Spider needs its own."
            ));
            if ui.link(t!("How to set it up")).clicked() {
                cmds.push(Command::OpenUrl(guide_url()));
            }
            let c = &mut settings.cloud;
            egui::Grid::new("sync-client").num_columns(2).show(ui, |ui| {
                ui.label(t!("Client ID"));
                ui.add(
                    egui::TextEdit::singleline(&mut c.client_id)
                        .hint_text(t!("built in"))
                        .desired_width(320.0),
                );
                ui.end_row();
                ui.label(t!("Client secret"));
                ui.add(
                    egui::TextEdit::singleline(&mut c.client_secret)
                        .password(true)
                        .desired_width(320.0),
                );
                ui.end_row();
            });
            if !settings.cloud.signed_in() {
                return;
            }
            ui.add_space(theme::SPACE_M);
            if st.confirm_delete {
                ui.label(t!(
                    "Delete the synced settings from your Google Drive and sign out? This computer keeps its settings."
                ));
                ui.horizontal(|ui| {
                    if ui.button(t!("Delete")).clicked() {
                        cmds.push(Command::Cloud(CloudCmd::DeleteData));
                        st.confirm_delete = false;
                    }
                    if ui.button(t!("Cancel")).clicked() {
                        st.confirm_delete = false;
                    }
                });
            } else if ui.button(t!("Delete synced data…")).clicked() {
                st.confirm_delete = true;
            }
        });
}

/// The sign in the status bar while syncing, locked or failing.
pub fn status(ui: &mut egui::Ui, ind: &Indicator, cmds: &mut Commands) {
    let (icon, color, tip) = match ind {
        Indicator::Syncing => (
            icons::CLOUD_ARROW_UP,
            ui.visuals().weak_text_color(),
            t!("Syncing settings…"),
        ),
        Indicator::Locked => (
            icons::LOCK,
            ui.visuals().warn_fg_color,
            t!("Synced tokens and keys need the sync password"),
        ),
        Indicator::Error(e) => (
            icons::CLOUD,
            ui.visuals().error_fg_color,
            t!("Settings sync failed: {}", e),
        ),
    };
    let button = egui::Button::new(RichText::new(icon).size(12.0).color(color))
        .frame_when_inactive(false)
        .small();
    if ui.add(button).on_hover_text(tip).clicked() {
        cmds.push(Command::Cloud(CloudCmd::Show));
    }
}

/// Synced repositories that are not on this computer, to clone
/// (Repository Manager, left column).
pub fn not_cloned(ui: &mut egui::Ui, settings: &Settings, cmds: &mut Commands) {
    if settings.cloud.remote_repos.is_empty() {
        return;
    }
    ui.add_space(theme::SPACE_XL);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::SPACE_S + 2.0;
        ui.label(RichText::new(icons::CLOUD_ARROW_DOWN).color(ui.visuals().weak_text_color()));
        ui.label(theme::strong(t!("Not on this computer")));
    });
    ui.weak(t!("Synced from your other computers."));
    for r in &settings.cloud.remote_repos {
        ui.horizontal(|ui| {
            ui.label(r.name.as_str()).on_hover_text(r.url.as_str());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(t!("Clone…")).clicked() {
                    cmds.push(Command::Dialog(clone_dialog(settings, r)));
                }
            });
        });
    }
}

fn clone_dialog(settings: &Settings, r: &RemoteRepo) -> Dialog {
    let mut d = Dialog::clone_repo(settings);
    if let Dialog::Clone { url, name, .. } = &mut d {
        *url = r.url.clone();
        *name = crate::cloud::repo_name(&r.url);
    }
    d
}

// ----- The account picture -----

enum Picture {
    Loading(std::sync::mpsc::Receiver<Option<egui::ColorImage>>),
    Ready(egui::TextureHandle),
    Missing,
}

thread_local! {
    static PICTURES: RefCell<HashMap<String, Picture>> = RefCell::new(HashMap::new());
}

fn picture(ui: &mut egui::Ui, url: &str, name: &str, email: &str, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    if let Some(tex) = picture_texture(ui.ctx(), url) {
        egui::Image::new((tex.id(), rect.size()))
            .corner_radius(size / 2.0)
            .paint_at(ui, rect);
        return;
    }
    crate::ui::avatars::paint(ui, ui.painter(), rect, name, email, false);
}

fn picture_texture(ctx: &egui::Context, url: &str) -> Option<egui::TextureHandle> {
    if cfg!(test) || url.is_empty() {
        return None;
    }
    PICTURES.with(|p| {
        let mut p = p.borrow_mut();
        if let Some(Picture::Loading(rx)) = p.get(url)
            && let Ok(img) = rx.try_recv()
        {
            let next = match img {
                Some(img) => Picture::Ready(ctx.load_texture(
                    "account-picture",
                    img,
                    egui::TextureOptions::LINEAR,
                )),
                None => Picture::Missing,
            };
            p.insert(url.to_owned(), next);
        }
        match p.get(url) {
            Some(Picture::Ready(t)) => Some(t.clone()),
            Some(_) => None,
            None => {
                let (tx, rx) = std::sync::mpsc::channel();
                let (u, ctx) = (url.to_owned(), ctx.clone());
                std::thread::spawn(move || {
                    let img = spider_core::cloud::fetch_picture(&u)
                        .ok()
                        .and_then(|b| image::load_from_memory(&b).ok())
                        .map(|i| {
                            let i = i.to_rgba8();
                            egui::ColorImage::from_rgba_unmultiplied(
                                [i.width() as usize, i.height() as usize],
                                i.as_raw(),
                            )
                        });
                    let _ = tx.send(img);
                    ctx.request_repaint();
                });
                p.insert(url.to_owned(), Picture::Loading(rx));
                None
            }
        }
    })
}
