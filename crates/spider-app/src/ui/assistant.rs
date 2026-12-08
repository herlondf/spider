//! The AI assistant panel: suggestions on top, the conversation with the
//! cards of the changes waiting for approval, and the message box.

use eframe::egui::{self, RichText};
use spider_core::agent::classify::Danger;
use spider_core::agent::routines::{Kind, Suggestion};

use crate::ai::Config;
use crate::assistant::{AssistantCmd, Attachment, CardState, Item, RoutinePrefs, TabAssistant};
use crate::command::{Command, Commands};
use crate::tab::RepoTab;
use crate::{icons, theme};

pub fn show(
    ui: &mut egui::Ui,
    tab: &mut RepoTab,
    prefs: &RoutinePrefs,
    cfg: &Config,
    cmds: &mut Commands,
) {
    header(ui, tab, cmds);
    ui.separator();
    if !cfg.enabled {
        crate::ui::ai_common::off_card(ui, cmds);
        ui.add_space(theme::SPACE_M);
    } else if !cfg.provider.supports_tools() {
        notice(
            ui,
            icons::INFO,
            &t!(
                "This AI service can't use tools: the assistant only answers with text and can't look at the repository or run commands. Choose Ollama, OpenAI or Anthropic in Settings > AI for that."
            ),
        );
    }
    egui::Panel::bottom("assistant-input")
        .resizable(false)
        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(0, 6)))
        .show(ui, |ui| input(ui, tab, cfg, cmds));
    egui::ScrollArea::vertical()
        .id_salt("assistant-log")
        .stick_to_bottom(true)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            suggestions(ui, tab, prefs, cmds);
            conversation(ui, &mut tab.assistant);
            cards(ui, &mut tab.assistant, cmds);
        });
}

fn header(ui: &mut egui::Ui, tab: &mut RepoTab, cmds: &mut Commands) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(icons::ROBOT).size(16.0));
        ui.label(theme::strong(t!("Assistant")).size(14.0));
        crate::ui::ai_common::badge(ui);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .small_button(icons::X)
                .on_hover_text(t!("Close"))
                .clicked()
            {
                cmds.push(Command::Assistant(AssistantCmd::Toggle));
            }
            let busy = tab
                .assistant
                .session
                .as_ref()
                .is_some_and(|s| !s.is_empty());
            if ui
                .add_enabled(busy, egui::Button::new(icons::PLUS).small())
                .on_hover_text(t!("New conversation"))
                .clicked()
            {
                tab.assistant.new_conversation();
            }
        });
    });
}

fn notice(ui: &mut egui::Ui, icon: &str, text: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(icon).color(ui.visuals().weak_text_color()));
        ui.add(egui::Label::new(RichText::new(text).weak()).wrap());
    });
    ui.add_space(theme::SPACE_S);
}

// ----- Suggestions -----

/// The sentence of a suggestion, the git command that acts on it (if any)
/// and what to ask the assistant.
fn describe(s: &Suggestion, head: Option<&str>) -> (String, Option<Vec<String>>) {
    let list = |v: &[String]| v.join(", ");
    match &s.kind {
        Kind::Worktree {
            path,
            missing: true,
            ..
        } => (
            t!("The folder of the worktree {} no longer exists.", path),
            Some(vec!["worktree".into(), "prune".into()]),
        ),
        Kind::Worktree {
            path, branch, base, ..
        } => (
            t!(
                "The worktree {} ({}) is merged into {}.",
                path,
                branch.clone().unwrap_or_default(),
                base
            ),
            Some(vec!["worktree".into(), "remove".into(), path.clone()]),
        ),
        Kind::MergedBranches { base, branches } => (
            t!(
                "{} branches are already merged into {}: {}",
                branches.len(),
                base,
                list(branches)
            ),
            Some(
                ["branch", "-d"]
                    .iter()
                    .map(|s| s.to_string())
                    .chain(branches.iter().cloned())
                    .collect(),
            ),
        ),
        Kind::GoneBranches(branches) => (
            t!(
                "{} branches lost their upstream (deleted on the remote): {}",
                branches.len(),
                list(branches)
            ),
            Some(
                ["branch", "-D"]
                    .iter()
                    .map(|s| s.to_string())
                    .chain(branches.iter().cloned())
                    .collect(),
            ),
        ),
        Kind::Review {
            branch,
            base,
            commits,
            ..
        } => (
            t!(
                "Do you want me to review the branch {}? ({} commits not in {})",
                branch,
                commits,
                base
            ),
            None,
        ),
        Kind::Unpushed {
            branch,
            commits,
            days,
        } => (
            t!(
                "{} commits on {} have not been pushed for {} days.",
                commits,
                branch,
                days
            ),
            (head == Some(branch.as_str())).then(|| vec!["push".into()]),
        ),
        Kind::OldStashes { stashes, days } => (
            t!("{} stashes are older than {} days.", stashes.len(), days),
            None,
        ),
        Kind::Stopped(state) => (
            t!(
                "A {} stopped halfway and waits to be continued or aborted.",
                format!("{state:?}").to_lowercase()
            ),
            None,
        ),
    }
}

fn suggestions(ui: &mut egui::Ui, tab: &mut RepoTab, prefs: &RoutinePrefs, cmds: &mut Commands) {
    let path = tab.path().to_path_buf();
    let list: Vec<Suggestion> = tab
        .assistant
        .routines
        .list
        .iter()
        .filter(|s| !prefs.is_dismissed(&path, &s.key))
        .cloned()
        .collect();
    for s in list {
        let (text, command) = describe(&s, tab.head.as_deref());
        theme::card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(icons::SPARKLE).color(ui.visuals().selection.bg_fill));
                ui.add(egui::Label::new(&text).wrap());
            });
            ui.add_space(theme::SPACE_S);
            ui.horizontal_wrapped(|ui| {
                if let Kind::Review {
                    branch, base, head, ..
                } = &s.kind
                {
                    if ui
                        .add(theme::primary(icons::text(icons::EYE, t!("Review"))))
                        .clicked()
                    {
                        cmds.push(Command::Hosted(crate::hosted::HostedCmd::Review {
                            base: base.clone(),
                            head: branch.clone(),
                        }));
                        cmds.push(reviewed(&path, branch, *head));
                    }
                    if ui.button(t!("Not now")).clicked() {
                        cmds.push(reviewed(&path, branch, *head));
                    }
                } else if let Some(args) = &command
                    && ui
                        .add(theme::primary(icons::text(icons::PLAY, t!("Run…"))))
                        .on_hover_text(format!(
                            "git {}",
                            spider_core::agent::classify::command_line(args)
                        ))
                        .clicked()
                {
                    tab.assistant.propose(args.clone(), text.clone());
                }
                if ui
                    .button(icons::text(icons::CHAT_TEXT, t!("Ask the assistant")))
                    .clicked()
                {
                    cmds.push(Command::Assistant(AssistantCmd::Ask(t!(
                        "{} What do you suggest?",
                        text
                    ))));
                }
                if ui
                    .button(t!("Don't ask again"))
                    .on_hover_text(t!("Hide this suggestion until the situation changes"))
                    .clicked()
                {
                    cmds.push(Command::Assistant(AssistantCmd::Dismiss {
                        repo: path.clone(),
                        key: s.key.clone(),
                    }));
                }
            });
        });
        ui.add_space(theme::SPACE_S);
    }
}

fn reviewed(path: &std::path::Path, branch: &str, head: spider_core::Oid) -> Command {
    Command::Assistant(AssistantCmd::Reviewed {
        repo: path.to_path_buf(),
        branch: branch.to_owned(),
        head,
    })
}

// ----- Conversation -----

fn conversation(ui: &mut egui::Ui, a: &mut TabAssistant) {
    let Some(session) = &a.session else {
        if a.routines.list.is_empty() {
            ui.add_space(theme::SPACE_L);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(icons::ROBOT).size(28.0).weak());
                ui.add(
                    egui::Label::new(
                        RichText::new(t!(
                            "Ask about this repository: what changed, why a branch diverged, how to undo something. The assistant reads the repository on its own and asks before changing anything."
                        ))
                        .weak(),
                    )
                    .wrap(),
                );
            });
        }
        return;
    };
    let items = session.items();
    let running = session.running();
    let n = items.len();
    for (i, item) in items.iter().enumerate() {
        match item {
            Item::User { text, attachments } => {
                ui.add_space(theme::SPACE_S);
                egui::Frame::new()
                    .fill(ui.visuals().faint_bg_color)
                    .corner_radius(6)
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(egui::Label::new(text).wrap());
                        for att in attachments {
                            ui.label(RichText::new(icons::text(icons::FILE, att)).small().weak());
                        }
                    });
            }
            Item::Assistant(text) => {
                crate::ui::ai_common::answer(ui, &mut a.cache, text, running && i + 1 == n);
            }
            Item::Tool {
                name,
                detail,
                output,
                is_error,
            } => {
                let icon = if *is_error {
                    icons::WARNING
                } else {
                    icons::CHECK
                };
                egui::CollapsingHeader::new(
                    RichText::new(icons::text(
                        icon,
                        if detail.is_empty() { name } else { detail },
                    ))
                    .small()
                    .weak(),
                )
                .id_salt(("assistant-tool", i))
                .default_open(false)
                .show(ui, |ui| {
                    let shown: String = output.chars().take(4000).collect();
                    ui.add(egui::Label::new(RichText::new(shown).monospace().small()).wrap());
                });
            }
            Item::Notice(text) => notice(ui, icons::INFO, text),
            Item::Error(text) => {
                ui.horizontal_wrapped(|ui| {
                    let c = ui.visuals().error_fg_color;
                    ui.label(RichText::new(icons::WARNING).color(c));
                    ui.add(egui::Label::new(RichText::new(text).color(c)).wrap());
                });
            }
        }
    }
    let last_is_text = matches!(items.last(), Some(Item::Assistant(_)));
    if running && !last_is_text {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.weak(t!("Working…"));
        });
    }
}

fn danger_text(d: Danger) -> String {
    match d {
        Danger::RemoteRewrite => t!("Rewrites or deletes branches on the remote, for everyone."),
        Danger::DropsWork => t!("Throws away local changes that are not committed."),
        Danger::DeletesRefs => t!("Deletes branches, tags or stashes."),
        Danger::RewritesHistory => t!("Rewrites the history of the repository."),
    }
}

/// The changes waiting for approval (and the ones already handled).
fn cards(ui: &mut egui::Ui, a: &mut TabAssistant, cmds: &mut Commands) {
    let mut approve = None;
    let mut decline = None;
    for (i, card) in a.cards.iter().enumerate() {
        let red = ui.visuals().error_fg_color;
        let mut frame = theme::card(ui);
        if card.danger.is_some() && card.waiting() {
            frame = frame.stroke(egui::Stroke::new(1.5, red));
        }
        ui.add_space(theme::SPACE_S);
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            if card.waiting() {
                ui.label(theme::strong(t!("Run this command?")));
            }
            // Why the assistant wants it, then what git does with it.
            if card.reason.is_empty() {
                ui.label(
                    RichText::new(t!("The assistant gave no reason."))
                        .weak()
                        .italics(),
                );
            } else {
                ui.add(egui::Label::new(&card.reason).wrap());
            }
            if let Some(what) = card.what_it_does() {
                ui.add(
                    egui::Label::new(RichText::new(icons::text(icons::INFO, what)).weak().small())
                        .wrap(),
                );
            }
            ui.add_space(theme::SPACE_XS);
            // Long commands scroll inside their box instead of growing the card.
            let command = card.command();
            egui::Frame::new()
                .fill(ui.visuals().extreme_bg_color)
                .corner_radius(theme::RADIUS)
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt(("assistant-command", i))
                        .max_height(140.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(&command).monospace())
                                    .wrap()
                                    .selectable(true),
                            );
                        });
                });
            if ui
                .small_button(icons::text(icons::COPY, t!("Copy command")))
                .clicked()
            {
                ui.ctx().copy_text(command.clone());
            }
            match &card.state {
                CardState::Waiting => {
                    if let Some(d) = card.danger {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(icons::WARNING).color(red));
                            ui.add(
                                egui::Label::new(RichText::new(danger_text(d)).color(red).strong())
                                    .wrap(),
                            );
                        });
                    }
                    ui.label(
                        RichText::new(t!("A restore point is taken first."))
                            .small()
                            .weak(),
                    );
                    ui.add_space(theme::SPACE_S);
                    ui.horizontal(|ui| {
                        let run = icons::text(icons::PLAY, t!("Run"));
                        let button = if card.danger.is_some() {
                            theme::danger(run)
                        } else {
                            theme::primary(run)
                        };
                        if ui.add(button).clicked() {
                            approve = Some(i);
                        }
                        if ui.button(t!("Decline")).clicked() {
                            decline = Some(i);
                        }
                    });
                }
                CardState::Running(_) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak(t!("Running…"));
                    });
                }
                CardState::Done { ok: true } => {
                    ui.label(RichText::new(icons::text(icons::CHECK, t!("Done"))).weak());
                }
                CardState::Done { ok: false } => {
                    ui.label(RichText::new(icons::text(icons::WARNING, t!("Failed"))).color(red));
                }
                CardState::Declined => {
                    ui.label(RichText::new(t!("Declined")).weak());
                }
            }
        });
    }
    if let Some(i) = approve
        && let Some(op) = a.approve(i)
    {
        cmds.push(Command::Run(op));
    }
    if let Some(i) = decline {
        a.decline(i);
    }
}

// ----- Input -----

fn input(ui: &mut egui::Ui, tab: &mut RepoTab, cfg: &Config, cmds: &mut Commands) {
    let _ = cmds;
    let running = tab.assistant.session.as_ref().is_some_and(|s| s.running());
    // Attachments.
    ui.horizontal_wrapped(|ui| {
        let mut remove = None;
        for (i, att) in tab.assistant.attachments.iter().enumerate() {
            if ui
                .small_button(format!("{} {}", att.label(), icons::X))
                .on_hover_text(t!("Remove"))
                .clicked()
            {
                remove = Some(i);
            }
        }
        if let Some(i) = remove {
            tab.assistant.attachments.remove(i);
        }
        let commit = tab.history.selected.map(Attachment::Commit);
        if let Some(c) = commit
            && !tab.assistant.attachments.contains(&c)
            && ui
                .small_button(icons::text(icons::GIT_COMMIT, c.label()))
                .on_hover_text(t!("Attach the selected commit"))
                .clicked()
        {
            tab.assistant.attachments.push(c);
        }
        if !tab.status.is_empty()
            && !tab
                .assistant
                .attachments
                .contains(&Attachment::LocalChanges)
            && ui
                .small_button(icons::text(icons::FILE, t!("Local changes")))
                .on_hover_text(t!("Attach the diff of the local changes"))
                .clicked()
        {
            tab.assistant.attachments.push(Attachment::LocalChanges);
        }
    });
    let edit = egui::TextEdit::multiline(&mut tab.assistant.input)
        .id_salt("assistant-input")
        .hint_text(t!("Ask about this repository…"))
        .desired_rows(2)
        .desired_width(f32::INFINITY);
    let response = ui.add_enabled(cfg.enabled, edit);
    if std::mem::take(&mut tab.assistant.focus_input) {
        response.request_focus();
    }
    let enter =
        response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(t!("Enter to send, Shift+Enter for a new line"))
                .small()
                .weak(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if running {
                if ui
                    .add(theme::danger(icons::text(icons::X, t!("Stop"))))
                    .clicked()
                    && let Some(s) = &tab.assistant.session
                {
                    s.stop();
                }
            } else {
                let can = cfg.enabled && !tab.assistant.input.trim().is_empty();
                let send = ui
                    .add_enabled(
                        can,
                        theme::primary(icons::text(icons::ARROW_UP, t!("Send"))),
                    )
                    .clicked();
                if (send || (enter && can)) && !running {
                    if enter {
                        // Drop the newline Enter just typed.
                        let t = tab.assistant.input.trim_end_matches('\n').to_owned();
                        tab.assistant.input = t;
                    }
                    let context = crate::assistant::context(tab);
                    let path = tab.path().to_path_buf();
                    tab.assistant.send(ui.ctx(), cfg, &path, context);
                }
            }
        });
    });
}
