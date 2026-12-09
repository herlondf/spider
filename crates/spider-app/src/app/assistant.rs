//! The AI assistant panel on the right of the active tab, its shortcut and
//! `Command::Assistant` (see `crate::assistant`).

use eframe::egui;
use spider_core::agent::tools::AppAction;

use super::SpiderApp;
use crate::assistant::AssistantCmd;
use crate::command::{Command, Commands};
use crate::keymap::{self, Action};
use crate::ui::dialogs::Dialog;

impl SpiderApp {
    fn assistant_tab(&mut self) -> Option<&mut crate::tab::RepoTab> {
        if self.showing_home() {
            return None;
        }
        self.tabs.get_mut(self.active)
    }

    pub(super) fn assistant_shortcut(&mut self, ctx: &egui::Context, cmds: &mut Commands) {
        if self.assistant_tab().is_some() && keymap::pressed(ctx, Action::ToggleAssistant) {
            cmds.push(Command::Assistant(AssistantCmd::Toggle));
        }
    }

    /// Runs the routines and the conversation of the active tab, and shows
    /// the panel when it is open.
    pub(super) fn assistant_panel(&mut self, ui: &mut egui::Ui, cmds: &mut Commands) {
        if self.showing_home() {
            return;
        }
        let ctx = ui.ctx().clone();
        let cfg = crate::ui::ai_common::config(&ctx);
        let prefs = self.settings.ai.routines.clone();
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let mut routines = std::mem::take(&mut tab.assistant.routines);
        routines.tick(tab, &prefs, &ctx);
        tab.assistant.routines = routines;
        for action in tab.assistant.tick(&ctx, &cfg) {
            cmds.push(app_command(tab, action));
        }
        let path = tab.path().to_path_buf();
        let shown = tab
            .assistant
            .routines
            .list
            .iter()
            .filter(|s| !prefs.is_dismissed(&path, &s.key))
            .count();
        tab.assistant.badge = shown + tab.assistant.waiting_cards();
        if !tab.assistant.open {
            return;
        }
        // Narrow windows keep most of their width for the view.
        let width = (ui.available_width() * 0.3).clamp(280.0, 360.0);
        egui::Panel::right("ai-assistant")
            .resizable(true)
            .default_size(width)
            .min_size(280.0)
            .show(ui, |ui| {
                crate::ui::assistant::show(ui, tab, &prefs, &cfg, cmds)
            });
    }

    pub(super) fn handle_assistant(&mut self, cmd: AssistantCmd, ctx: &egui::Context) {
        match cmd {
            AssistantCmd::Dismiss { repo, key } => {
                self.settings
                    .ai
                    .routines
                    .dismissed
                    .insert(crate::assistant::repo_key(&repo, &key));
                return;
            }
            AssistantCmd::Reviewed { repo, branch, head } => {
                self.settings
                    .ai
                    .routines
                    .reviewed
                    .insert(crate::assistant::repo_key(&repo, &branch), head.to_string());
                return;
            }
            _ => {}
        }
        let cfg = crate::ui::ai_common::config(ctx);
        let Some(tab) = self.assistant_tab() else {
            return;
        };
        let a = &mut tab.assistant;
        match cmd {
            AssistantCmd::Toggle => {
                a.open = !a.open;
                a.focus_input = a.open;
            }
            AssistantCmd::Show => {
                a.open = true;
                a.focus_input = true;
            }
            AssistantCmd::DevCard { args, run } => {
                a.open = true;
                a.propose(
                    args,
                    "Show the history of every branch with the graph, to see where the feature branches split.".into(),
                );
                let last = a.cards.len() - 1;
                if run && let Some(op) = tab.assistant.approve(last) {
                    tab.run(op, ctx);
                }
            }
            AssistantCmd::Ask(text) => {
                a.open = true;
                a.input = text;
                let context = crate::assistant::context(tab);
                let path = tab.path().to_path_buf();
                tab.assistant.send(ctx, &cfg, &path, context);
            }
            AssistantCmd::Dismiss { .. } | AssistantCmd::Reviewed { .. } => {}
        }
        ctx.request_repaint();
    }
}

/// What the model asked the app to open.
fn app_command(tab: &crate::tab::RepoTab, action: AppAction) -> Command {
    match action {
        AppAction::Review { branch, base } => {
            let base = base.unwrap_or_else(|| crate::ui::ai_review::default_base(tab, &branch));
            Command::Hosted(crate::hosted::HostedCmd::Review { base, head: branch })
        }
        AppAction::PullRequest { title, body } => {
            let branch = tab.head.clone().unwrap_or_default();
            Command::Dialog(Dialog::Forge(crate::ui::forge::new_pull_request_with(
                tab, &branch, &title, &body,
            )))
        }
    }
}
