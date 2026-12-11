//! "Loading repositories": shown while the current tab's repository loads
//! in the background (tabs restored at startup), with every tab's progress.

use eframe::egui::{self, RichText};

use crate::tab::RepoTab;
use crate::theme;

/// Draws the window while the active tab is not loaded yet.
pub fn show(ctx: &egui::Context, tabs: &[RepoTab], active: usize) {
    if tabs.get(active).is_none_or(|t| t.loaded) {
        return;
    }
    let done = tabs.iter().filter(|t| t.loaded).count();
    egui::Modal::new(egui::Id::unique("loading-repositories"))
        .frame(theme::dialog_frame(&ctx.global_style()))
        .show(ctx, |ui| {
            ui.set_width(340.0);
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(22.0));
                ui.add_space(theme::SPACE_S);
                ui.vertical(|ui| {
                    ui.label(theme::strong(t!("Loading repositories…")).size(15.0));
                    if tabs.len() > 1 {
                        ui.weak(t!("{} of {} ready", done, tabs.len()));
                    }
                });
            });
            ui.add_space(theme::SPACE_M);
            for (i, t) in tabs.iter().enumerate() {
                ui.horizontal(|ui| {
                    if t.loaded {
                        ui.label(RichText::new(crate::icons::CHECK).color(theme::accent(ui)));
                    } else {
                        ui.add(egui::Spinner::new().size(12.0));
                    }
                    let name = RichText::new(&t.name);
                    if i == active {
                        ui.label(name.strong());
                    } else {
                        ui.label(name);
                    }
                });
            }
            ui.add_space(theme::SPACE_S);
            ui.weak(t!("Large histories take a moment the first time."));
        });
}
