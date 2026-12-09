//! The built-in terminal in the main window: its panel under the active
//! tab, the keys it takes while focused, and `Command::Terminal`.

use eframe::egui;

use super::SpiderApp;
use crate::command::{Command, Commands};
use crate::keymap::{self, Action};
use crate::terminal::TerminalCmd;
use crate::ui::terminal as terminal_ui;

impl SpiderApp {
    /// The active tab, unless the Repository Manager is shown.
    fn terminal_tab(&mut self) -> Option<&mut crate::tab::RepoTab> {
        if self.showing_home() {
            return None;
        }
        self.tabs.get_mut(self.active)
    }

    /// Early in the frame: the focused terminal takes the keys.
    pub(super) fn terminal_input(&mut self, ctx: &egui::Context) {
        if self.dialog.is_some() {
            return;
        }
        if let Some(tab) = self.terminal_tab() {
            terminal_ui::route_input(ctx, tab);
        }
    }

    /// The show/hide shortcut.
    pub(super) fn terminal_shortcut(&mut self, ctx: &egui::Context, cmds: &mut Commands) {
        if self.terminal_tab().is_some() && keymap::pressed(ctx, Action::ToggleTerminal) {
            cmds.push(Command::Terminal(TerminalCmd::ToggleFocus));
        }
    }

    /// The panel at the bottom of the tab, across the sidebar and the view.
    pub(super) fn terminal_panel(&mut self, ui: &mut egui::Ui, cmds: &mut Commands) {
        let settings = &self.settings;
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        if !tab.terminal.open {
            return;
        }
        // About a third of the window: the view above stays usable.
        let height = (ui.available_height() * 0.3).clamp(140.0, 320.0);
        egui::Panel::bottom("terminal")
            .resizable(true)
            .default_size(height)
            .min_size(90.0)
            .frame(
                egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin {
                    left: 6,
                    right: 6,
                    top: 2,
                    bottom: 6,
                }),
            )
            .show(ui, |ui| terminal_ui::show(ui, tab, settings, cmds));
    }

    pub(super) fn handle_terminal(&mut self, cmd: TerminalCmd, ctx: &egui::Context) {
        let Some(tab) = self.terminal_tab() else {
            return;
        };
        let focused = terminal_ui::has_focus(ctx, tab);
        tab.terminal.apply(cmd, focused);
        if !tab.terminal.open && focused {
            ctx.memory_mut(|m| m.surrender_focus(terminal_ui::focus_id(tab)));
        }
        ctx.request_repaint();
    }
}
