//! Settings > AI: turning AI on, the provider (Anthropic, OpenAI, a local
//! server or a command line tool), signing in, the model, a connection
//! test, where data goes, and the commit message prompt.
//!
//! [`ai_setup`] is the provider part alone, for the first-run assistant.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, RichText};
use spider_core::ai::anthropic::{self, cli};
use spider_core::ai::{self, Check, Provider};

use crate::commit_prefs::{
    AiEffort, AiPrefs, AiProvider, AnthropicAuth, DEFAULT_OLLAMA_URL, DEFAULT_OPENAI_URL,
    GEMINI_KEYS_PAGE, OPENAI_KEYS_PAGE,
};
use crate::hosted::Pending;
use crate::icons;
use crate::settings::Settings;
use crate::theme;

/// Tests, model lists and the Anthropic sign-in, kept between frames.
#[derive(Default)]
struct State {
    running: Option<Pending<Check>>,
    /// The provider tested, so results of an old one are not shown.
    tested: Option<Provider>,
    result: Option<Result<Check, String>>,
    /// Providers that answered a test, for the "Connected" badges.
    connected: Vec<Provider>,
    /// Anthropic models with their display names.
    claude_models: Option<Pending<Vec<anthropic::Model>>>,
    claude_list: Vec<anthropic::Model>,
    /// `ant auth status`, for the `ant` program it was read with.
    status: Option<Pending<cli::Status>>,
    status_of: Option<String>,
    status_now: Option<cli::Status>,
    login: Option<Pending<()>>,
    login_cancel: Arc<AtomicBool>,
    login_error: Option<String>,
    /// Downloading `ant` into Spider's folder.
    installing: Option<Pending<std::path::PathBuf>>,
    install_error: Option<String>,
}

fn state(ctx: &egui::Context) -> Arc<Mutex<State>> {
    let id = egui::Id::unique("ai-settings-state");
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Arc<Mutex<State>>>(id).clone())
}

impl State {
    fn poll(&mut self) {
        if let Some(r) = crate::hosted::take_done(&mut self.running) {
            if let (Ok(_), Some(p)) = (&r, &self.tested)
                && !self.connected.contains(p)
            {
                self.connected.push(p.clone());
            }
            self.result = Some(r);
        }
        if let Some(Ok(list)) = crate::hosted::take_done(&mut self.claude_models) {
            self.claude_list = list;
        }
        if let Some(r) = crate::hosted::take_done(&mut self.status) {
            self.status_now = r.ok();
        }
        if let Some(r) = crate::hosted::take_done(&mut self.login) {
            self.login_error = r.err();
            // Read the status again.
            self.status_of = None;
        }
    }

    fn test(&mut self, ctx: &egui::Context, provider: Provider) {
        let p = provider.clone();
        self.running = Some(Pending::spawn(ctx, move || {
            ai::test(&p).map_err(|e| crate::ai::error_text(&e))
        }));
        if let Provider::Anthropic { url, auth, .. } = &provider {
            let (url, auth) = (url.clone(), auth.clone());
            self.claude_models = Some(Pending::spawn(ctx, move || {
                anthropic::models(&url, &auth).map_err(|e| crate::ai::error_text(&e))
            }));
        }
        self.tested = Some(provider);
        self.result = None;
    }

    fn is_connected(&self, p: &Provider) -> bool {
        self.connected.contains(p)
    }

    /// Reads `ant auth status` once per `ant` program (and after signing in).
    fn refresh_status(&mut self, ctx: &egui::Context, ant: &str) {
        if self.status_of.as_deref() == Some(ant) || self.status.is_some() {
            return;
        }
        let a = ant.to_owned();
        self.status = Some(Pending::spawn(ctx, move || Ok(cli::status(&a))));
        self.status_of = Some(ant.to_owned());
    }
}

pub fn section(ui: &mut egui::Ui, settings: &mut Settings) {
    ui.label(theme::strong(t!("AI")).size(16.0));
    ui.add_space(theme::SPACE_S);
    ui.checkbox(&mut settings.ai.enabled, t!("Use AI features"))
        .on_hover_text(t!("Explain, conflict help, natural-language search, split into commits, pull request descriptions and commit messages"));
    ui.weak(t!("Nothing is sent to any model until this is on."));
    ui.add_space(theme::SPACE_L);

    ai_setup(ui, &mut settings.ai);

    ui.add_space(theme::SPACE_L);
    ui.label(theme::strong(t!("Privacy")));
    ui.add_space(theme::SPACE_XS);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(icons::KEY).color(ui.visuals().weak_text_color()));
        ui.label(t!("Lines the secret detector flags (Settings > Safety) are masked before anything is sent."));
    });
    ui.horizontal(|ui| {
        ui.label(t!("Context sent per request, at most"));
        ui.add(
            egui::DragValue::new(&mut settings.ai.max_kb)
                .range(4..=2048)
                .suffix(" KB"),
        );
    });
    ui.add_space(theme::SPACE_XL);
    routines(ui, &mut settings.ai.routines);
    ui.add_space(theme::SPACE_XL);
    super::commit_settings::ai(ui, settings);
}

/// Settings > AI > Routines: what the assistant suggests on its own.
fn routines(ui: &mut egui::Ui, r: &mut crate::assistant::RoutinePrefs) {
    ui.label(theme::strong(t!("Routines")));
    ui.add_space(theme::SPACE_XS);
    ui.checkbox(
        &mut r.enabled,
        t!("Suggest things to do in the assistant panel"),
    );
    ui.weak(t!(
        "Found with git alone, in the background, without sending anything to a model."
    ));
    ui.add_enabled_ui(r.enabled, |ui| {
        ui.indent("routines", |ui| {
            ui.checkbox(
                &mut r.worktrees,
                t!("Worktrees whose folder is gone or whose branch is merged"),
            );
            ui.checkbox(
                &mut r.merged_branches,
                t!("Local branches already merged into the default branch"),
            );
            ui.checkbox(
                &mut r.gone_branches,
                t!("Local branches whose upstream was deleted"),
            );
            ui.checkbox(&mut r.review, t!("Offer to review the current branch"));
            ui.horizontal(|ui| {
                ui.checkbox(&mut r.unpushed, t!("Commits not pushed for more than"));
                ui.add_enabled(
                    r.unpushed,
                    egui::DragValue::new(&mut r.unpushed_days).range(1..=365),
                );
                ui.label(t!("days"));
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut r.stashes, t!("Stashes older than"));
                ui.add_enabled(
                    r.stashes,
                    egui::DragValue::new(&mut r.stash_days).range(1..=3650),
                );
                ui.label(t!("days"));
            });
            ui.checkbox(&mut r.stopped, t!("A merge or rebase stopped halfway"));
        });
    });
    let hidden = r.dismissed.len();
    if hidden > 0
        && ui
            .button(t!("Show the {} hidden suggestions again", hidden))
            .clicked()
    {
        r.dismissed.clear();
        r.reviewed.clear();
    }
}

/// The four kinds of provider shown as cards.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Card {
    Anthropic,
    OpenAi,
    Gemini,
    Local,
    Cli,
}

fn card_of(p: AiProvider) -> Card {
    match p {
        AiProvider::Anthropic => Card::Anthropic,
        AiProvider::OpenAiPlatform => Card::OpenAi,
        AiProvider::Gemini => Card::Gemini,
        AiProvider::Ollama | AiProvider::OpenAi => Card::Local,
        AiProvider::Command => Card::Cli,
    }
}

/// Whether the provider has what it needs to send a request.
fn configured(p: &AiPrefs, card: Card, st: &State) -> bool {
    match card {
        Card::Anthropic => match p.anthropic_auth {
            AnthropicAuth::ApiKey => !p.anthropic_key.trim().is_empty(),
            AnthropicAuth::SignIn => matches!(st.status_now, Some(cli::Status::SignedIn(_))),
        },
        Card::OpenAi => !p.openai_platform_key.trim().is_empty(),
        Card::Gemini => !p.gemini_key.trim().is_empty(),
        Card::Local => match p.provider {
            AiProvider::OpenAi => !p.openai_model.trim().is_empty(),
            _ => !p.ollama_model.trim().is_empty(),
        },
        Card::Cli => !p.command.trim().is_empty(),
    }
}

/// Choosing and setting up the provider: cards, sign-in or key, model, a
/// connection test and where data goes.
pub fn ai_setup(ui: &mut egui::Ui, p: &mut AiPrefs) {
    let st = state(ui.ctx());
    let mut st = st.lock().unwrap_or_else(|e| e.into_inner());
    st.poll();
    if st.login.is_some() || st.status.is_some() || st.running.is_some() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(250));
    }
    match crate::hosted::take_done(&mut st.installing) {
        Some(Ok(path)) => {
            p.ant_path = path.display().to_string();
            st.status_of = None;
            st.install_error = None;
        }
        Some(Err(e)) => st.install_error = Some(e),
        None => {}
    }
    if p.provider == AiProvider::Anthropic && p.anthropic_auth == AnthropicAuth::SignIn {
        let ant = p.ant_path.trim().to_owned();
        st.refresh_status(ui.ctx(), &ant);
    }

    ui.label(theme::strong(t!("Provider")));
    ui.add_space(theme::SPACE_XS);
    let cards = [
        (
            Card::Anthropic,
            AiProvider::Anthropic,
            icons::CLOUD,
            "Anthropic",
            t!("Claude models, sign in or API key"),
        ),
        (
            Card::OpenAi,
            AiProvider::OpenAiPlatform,
            icons::CLOUD,
            "OpenAI",
            t!("GPT models with an API key"),
        ),
        (
            Card::Gemini,
            AiProvider::Gemini,
            icons::CLOUD,
            "Gemini",
            t!("Google's Gemini models with an API key"),
        ),
        (
            Card::Local,
            AiProvider::Ollama,
            icons::LOCK,
            "Local",
            t!("Ollama, LM Studio, llama.cpp, vLLM"),
        ),
        (
            Card::Cli,
            AiProvider::Command,
            icons::TERMINAL_WINDOW,
            "CLI",
            t!("Claude Code, Codex, Gemini CLI: your subscription"),
        ),
    ];
    let current = card_of(p.provider);
    let gap = theme::SPACE_S;
    let width = ((ui.available_width().min(640.0) - gap) / 2.0).max(180.0);
    for row in cards.chunks(2) {
        // Top aligned: `horizontal` centers on a text line, which pushed the
        // second card of each row down.
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (card, kind, icon, name, hint) in row {
                let on = current == *card;
                let ok = configured(p, *card, &st);
                let resp = provider_card(ui, width, on, icon, name, hint, ok);
                if resp.clicked() && !on {
                    p.provider = *kind;
                }
            }
        });
        ui.add_space(gap);
    }
    ui.add_space(theme::SPACE_S);

    let provider = crate::ai::provider(p);
    let models: Vec<String> = match (&st.result, &st.tested) {
        (Some(Ok(Check::Models(m))), Some(t)) if *t == provider => m.clone(),
        _ => Vec::new(),
    };
    match current {
        Card::Anthropic => anthropic_setup(ui, p, &mut st),
        Card::OpenAi => openai_setup(ui, p, &models),
        Card::Gemini => gemini_setup(ui, p, &models),
        Card::Local => local_setup(ui, p, &models),
        Card::Cli => cli_setup(ui, p),
    }
    ui.add_space(theme::SPACE_S);
    let provider = crate::ai::provider(p);
    test_row(ui, &mut st, &provider);
    // OpenAI's list is long; pick a model once the test found them.
    if p.provider == AiProvider::OpenAiPlatform
        && p.openai_platform_model.trim().is_empty()
        && st.tested.as_ref() == Some(&provider)
        && let Some(Ok(Check::Models(m))) = &st.result
        && let Some(first) = m.first()
    {
        p.openai_platform_model = first.clone();
    }
    if p.provider == AiProvider::Gemini
        && p.gemini_model.trim().is_empty()
        && st.tested.as_ref() == Some(&provider)
        && let Some(Ok(Check::Models(m))) = &st.result
        && let Some(best) = m.iter().find(|m| m.contains("flash")).or(m.first())
    {
        p.gemini_model = best.clone();
    }
    ui.add_space(theme::SPACE_M);
    destination(ui, &crate::ai::provider(p));
}

fn provider_card(
    ui: &mut egui::Ui,
    width: f32,
    on: bool,
    icon: &str,
    name: &str,
    hint: &str,
    ok: bool,
) -> egui::Response {
    let accent = theme::accent(ui);
    let stroke = if on {
        egui::Stroke::new(1.5, accent)
    } else {
        ui.visuals().widgets.noninteractive.bg_stroke
    };
    let frame = egui::Frame::new()
        .fill(if on {
            accent.gamma_multiply(0.10)
        } else {
            ui.visuals().faint_bg_color
        })
        .stroke(stroke)
        .corner_radius(theme::RADIUS)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(width - 24.0);
            ui.set_min_height(36.0);
            ui.horizontal_top(|ui| {
                ui.label(RichText::new(icon).size(18.0).color(if on {
                    accent
                } else {
                    ui.visuals().text_color()
                }));
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(theme::strong(name));
                        if ok {
                            ui.label(
                                RichText::new(icons::text(icons::CHECK, t!("Ready")))
                                    .size(11.0)
                                    .color(crate::util::added_color(ui)),
                            );
                        }
                    });
                    ui.label(RichText::new(hint).weak().size(11.0));
                });
            });
        });
    let resp = ui.interact(
        frame.response.rect,
        ui.scope_id().with(("ai-card", name)),
        egui::Sense::click(),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn anthropic_setup(ui: &mut egui::Ui, p: &mut AiPrefs, st: &mut State) {
    ui.horizontal(|ui| {
        ui.selectable_value(
            &mut p.anthropic_auth,
            AnthropicAuth::SignIn,
            icons::text(icons::SIGN_IN, t!("Sign in with Anthropic")),
        );
        ui.selectable_value(
            &mut p.anthropic_auth,
            AnthropicAuth::ApiKey,
            icons::text(icons::KEY, t!("API key")),
        );
    });
    ui.add_space(theme::SPACE_S);
    match p.anthropic_auth {
        AnthropicAuth::SignIn => sign_in(ui, p, st),
        AnthropicAuth::ApiKey => {
            ui.horizontal(|ui| {
                ui.label(t!("API key"));
                ui.add(
                    egui::TextEdit::singleline(&mut p.anthropic_key)
                        .password(true)
                        .hint_text("sk-ant-…")
                        .desired_width(300.0),
                );
                if ui
                    .button(icons::text(icons::ARROW_SQUARE_OUT, t!("Create a key")))
                    .on_hover_text(anthropic::KEYS_PAGE)
                    .clicked()
                {
                    ui.ctx()
                        .open_url(egui::OpenUrl::new_tab(anthropic::KEYS_PAGE));
                }
            });
        }
    }
    ui.add_space(theme::SPACE_XS);
    ui.add(
        egui::Label::new(
            RichText::new(t!("Usage is billed to your Anthropic Console account (API), not to a claude.ai subscription. To use your subscription, choose CLI > Claude Code."))
                .weak()
                .size(11.0),
        )
        .wrap(),
    );
    ui.add_space(theme::SPACE_S);
    egui::Grid::new("ai-anthropic")
        .num_columns(2)
        .spacing([16.0, 10.0])
        .show(ui, |ui| {
            ui.label(t!("Model"));
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut p.anthropic_model)
                        .hint_text(anthropic::DEFAULT_MODEL)
                        .desired_width(250.0),
                );
                let resp = egui::ComboBox::from_id_salt("ai-claude-models")
                    .selected_text("")
                    .width(24.0)
                    .show_ui(ui, |ui| {
                        if st.claude_list.is_empty() {
                            ui.weak(t!("Test the connection to list the models."));
                        }
                        for m in &st.claude_list {
                            ui.selectable_value(&mut p.anthropic_model, m.id.clone(), &m.name)
                                .on_hover_text(&m.id);
                        }
                    });
                resp.response.on_hover_text(t!("Models of your account"));
                if p.anthropic_model != anthropic::DEFAULT_MODEL
                    && ui.small_button(t!("Default")).clicked()
                {
                    p.anthropic_model = anthropic::DEFAULT_MODEL.into();
                }
            });
            ui.end_row();
            ui.label(t!("Effort"));
            ui.horizontal(|ui| {
                for (e, name) in [
                    (AiEffort::Low, t!("Low")),
                    (AiEffort::Medium, t!("Medium")),
                    (AiEffort::High, t!("High")),
                ] {
                    ui.selectable_value(&mut p.anthropic_effort, e, name);
                }
                ui.weak(t!("more effort: better answers, slower and more tokens"));
            });
            ui.end_row();
        });
}

fn sign_in(ui: &mut egui::Ui, p: &mut AiPrefs, st: &mut State) {
    let ant = p.ant_path.trim().to_owned();
    if st.login.is_some() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(t!("Approve the sign-in in the browser tab that opened…"));
            if ui.button(t!("Cancel")).clicked() {
                st.login_cancel.store(true, Ordering::Relaxed);
            }
        });
        return;
    }
    if let Some(e) = &st.login_error {
        ui.colored_label(
            ui.visuals().error_fg_color,
            icons::text(icons::WARNING, t!("Sign-in failed: {}", e)),
        );
    }
    match st.status_now.clone() {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(t!("Checking the Anthropic CLI…"));
            });
        }
        Some(cli::Status::NotInstalled) => {
            ui.label(t!(
                "Signing in uses Anthropic's official command line tool, ant, which is not installed."
            ));
            if st.installing.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(t!("Downloading ant from Anthropic's releases…"));
                });
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(250));
                return;
            }
            if let Some(e) = &st.install_error {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    icons::text(icons::WARNING, t!("Could not install ant: {}", e)),
                );
            }
            ui.horizontal(|ui| {
                if ui
                    .add(theme::primary(icons::text(
                        icons::DOWNLOAD_SIMPLE,
                        t!("Install ant"),
                    )))
                    .on_hover_text(t!(
                        "Downloads the official build from github.com/anthropics/anthropic-cli, checks its checksum and keeps it in Spider's folder"
                    ))
                    .clicked()
                    && let Some(dir) = crate::cloud::data_dir()
                {
                    st.install_error = None;
                    st.installing = Some(Pending::spawn(ui.ctx(), move || {
                        cli::install(&dir.join("tools"))
                    }));
                }
                if ui
                    .button(icons::text(icons::ARROW_SQUARE_OUT, t!("How to install")))
                    .clicked()
                {
                    ui.ctx()
                        .open_url(egui::OpenUrl::new_tab(anthropic::CLI_INSTALL_PAGE));
                }
                if ui
                    .button(icons::text(icons::ARROWS_CLOCKWISE, t!("Check again")))
                    .clicked()
                {
                    st.status_of = None;
                    st.status_now = None;
                }
                if ui.button(t!("Use an API key instead")).clicked() {
                    p.anthropic_auth = AnthropicAuth::ApiKey;
                }
            });
            // The button needs nothing else; Homebrew users may prefer it.
            let cmd = anthropic::CLI_BREW_INSTALL;
            if cfg!(target_os = "macos") {
                ui.horizontal(|ui| {
                    ui.weak(t!("or run:"));
                    ui.label(RichText::new(cmd).monospace());
                    if ui
                        .small_button(icons::COPY)
                        .on_hover_text(t!("Copy"))
                        .clicked()
                    {
                        ui.ctx().copy_text(cmd.into());
                    }
                });
            }
        }
        Some(cli::Status::SignedOut) => {
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(icons::text(
                                icons::SIGN_IN,
                                t!("Sign in with Anthropic"),
                            ))
                            .color(theme::on_accent()),
                        )
                        .fill(theme::accent(ui)),
                    )
                    .clicked()
                {
                    start_login(ui.ctx(), st, &ant);
                }
                ui.weak(t!("Opens the browser; approve and come back."));
            });
        }
        Some(cli::Status::SignedIn(lines)) => {
            ui.horizontal(|ui| {
                ui.colored_label(
                    crate::util::added_color(ui),
                    icons::text(icons::CHECK, t!("Signed in to Anthropic")),
                );
                if ui.small_button(t!("Sign out")).clicked() {
                    let _ = cli::logout(&ant);
                    st.status_of = None;
                    st.status_now = None;
                }
                if ui.small_button(t!("Switch account")).clicked() {
                    start_login(ui.ctx(), st, &ant);
                }
            });
            for l in lines.iter().take(4) {
                ui.label(RichText::new(l).weak().size(11.0).monospace());
            }
        }
    }
    ui.collapsing(t!("Advanced"), |ui| {
        ui.horizontal(|ui| {
            ui.label(t!("ant program"));
            ui.add(
                egui::TextEdit::singleline(&mut p.ant_path)
                    .font(egui::TextStyle::Monospace)
                    .hint_text(t!("found automatically"))
                    .desired_width(260.0),
            );
        });
    });
}

fn start_login(ctx: &egui::Context, st: &mut State, ant: &str) {
    st.login_error = None;
    st.login_cancel = Arc::new(AtomicBool::new(false));
    let (cancel, ant, ui_ctx) = (st.login_cancel.clone(), ant.to_owned(), ctx.clone());
    st.login = Some(Pending::spawn(ctx, move || {
        cli::login(&ant, &cancel, &mut |url| {
            ui_ctx.open_url(egui::OpenUrl::new_tab(url));
            ui_ctx.request_repaint();
        })
        .map_err(|e| crate::ai::error_text(&e))
    }));
}

fn openai_setup(ui: &mut egui::Ui, p: &mut AiPrefs, models: &[String]) {
    egui::Grid::new("ai-openai")
        .num_columns(2)
        .spacing([16.0, 10.0])
        .show(ui, |ui| {
            ui.label(t!("API key"));
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut p.openai_platform_key)
                        .password(true)
                        .hint_text("sk-…")
                        .desired_width(300.0),
                );
                if ui
                    .button(icons::text(icons::ARROW_SQUARE_OUT, t!("Create a key")))
                    .on_hover_text(OPENAI_KEYS_PAGE)
                    .clicked()
                {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(OPENAI_KEYS_PAGE));
                }
            });
            ui.end_row();
            ui.label(t!("Model"));
            model_field(ui, &mut p.openai_platform_model, models, t!("test to list"));
            ui.end_row();
        });
    ui.add(
        egui::Label::new(
            RichText::new(t!("Usage is billed to your OpenAI API account. To use a ChatGPT subscription, choose CLI > Codex."))
                .weak()
                .size(11.0),
        )
        .wrap(),
    );
}

fn gemini_setup(ui: &mut egui::Ui, p: &mut AiPrefs, models: &[String]) {
    egui::Grid::new("ai-gemini")
        .num_columns(2)
        .spacing([16.0, 10.0])
        .show(ui, |ui| {
            ui.label(t!("API key"));
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut p.gemini_key)
                        .password(true)
                        .hint_text("AIza…")
                        .desired_width(300.0),
                );
                if ui
                    .button(icons::text(icons::ARROW_SQUARE_OUT, t!("Create a key")))
                    .on_hover_text(GEMINI_KEYS_PAGE)
                    .clicked()
                {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(GEMINI_KEYS_PAGE));
                }
            });
            ui.end_row();
            ui.label(t!("Model"));
            model_field(ui, &mut p.gemini_model, models, t!("test to list"));
            ui.end_row();
        });
    ui.add(
        egui::Label::new(
            RichText::new(t!("Keys from Google AI Studio have a free tier. To use a Google account subscription, choose CLI > Gemini CLI."))
                .weak()
                .size(11.0),
        )
        .wrap(),
    );
}

fn local_setup(ui: &mut egui::Ui, p: &mut AiPrefs, models: &[String]) {
    ui.horizontal(|ui| {
        ui.selectable_value(&mut p.provider, AiProvider::Ollama, "Ollama");
        ui.selectable_value(
            &mut p.provider,
            AiProvider::OpenAi,
            t!("OpenAI-compatible server"),
        );
    });
    ui.add_space(theme::SPACE_S);
    egui::Grid::new("ai-provider")
        .num_columns(2)
        .spacing([16.0, 10.0])
        .show(ui, |ui| {
            if p.provider == AiProvider::OpenAi {
                ui.label(t!("Base URL"));
                url_field(ui, &mut p.openai_url, DEFAULT_OPENAI_URL);
                ui.end_row();
                ui.label(t!("API key"));
                ui.add(
                    egui::TextEdit::singleline(&mut p.openai_key)
                        .password(true)
                        .hint_text(t!("optional"))
                        .desired_width(320.0),
                );
                ui.end_row();
                ui.label(t!("Model"));
                model_field(
                    ui,
                    &mut p.openai_model,
                    models,
                    "qwen2.5-coder-7b-instruct".into(),
                );
                ui.end_row();
            } else {
                ui.label(t!("Server"));
                url_field(ui, &mut p.ollama_url, DEFAULT_OLLAMA_URL);
                ui.end_row();
                ui.label(t!("Model"));
                model_field(ui, &mut p.ollama_model, models, "llama3.1:8b".into());
                ui.end_row();
            }
        });
}

fn cli_setup(ui: &mut egui::Ui, p: &mut AiPrefs) {
    egui::Grid::new("ai-cli")
        .num_columns(2)
        .spacing([16.0, 10.0])
        .show(ui, |ui| {
            ui.label(t!("Command"));
            ui.vertical(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut p.command)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(320.0),
                );
                ui.horizontal(|ui| {
                    ui.weak(t!("Examples:"));
                    for example in ["claude -p", "codex exec -", "gemini", "ollama run llama3.1"] {
                        if ui.small_button(example).clicked() {
                            p.command = example.into();
                        }
                    }
                });
                ui.weak(t!("It gets the prompt on standard input and runs in a temporary folder, not in the repository."));
                ui.weak(t!("Uses the tool's own sign-in (a Claude or ChatGPT subscription). Command line tools answer in text only, so the AI assistant cannot run git commands through them."));
            });
            ui.end_row();
        });
}

fn test_row(ui: &mut egui::Ui, st: &mut State, provider: &Provider) {
    ui.horizontal(|ui| {
        if st.running.is_some() {
            ui.spinner();
            ui.label(t!("Testing…"));
        } else if ui
            .button(icons::text(icons::PULSE, t!("Test connection")))
            .on_hover_text(t!(
                "Checks that the provider answers, without sending any of your code"
            ))
            .clicked()
        {
            st.test(ui.ctx(), provider.clone());
        }
        if st.tested.as_ref() == Some(provider) {
            match &st.result {
                Some(Ok(Check::Models(m))) if m.is_empty() => {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        t!("Connected, but the server has no models."),
                    );
                }
                Some(Ok(Check::Models(m))) => {
                    let text = if m.len() == 1 {
                        t!("Connected · 1 model")
                    } else {
                        t!("Connected · {} models", m.len())
                    };
                    ui.colored_label(
                        crate::util::added_color(ui),
                        icons::text(icons::CHECK, text),
                    );
                }
                Some(Ok(Check::Program(path))) => {
                    ui.colored_label(
                        crate::util::added_color(ui),
                        icons::text(icons::CHECK, t!("Found {}", path)),
                    );
                }
                Some(Err(e)) => {
                    ui.add(
                        egui::Label::new(
                            RichText::new(icons::text(icons::WARNING, e))
                                .color(ui.visuals().error_fg_color),
                        )
                        .wrap(),
                    );
                }
                None => {}
            }
        } else if st.is_connected(provider) {
            ui.colored_label(
                crate::util::added_color(ui),
                icons::text(icons::CHECK, t!("Connected")),
            );
        }
    });
}

fn url_field(ui: &mut egui::Ui, url: &mut String, default: &str) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(url)
                .font(egui::TextStyle::Monospace)
                .hint_text(default)
                .desired_width(320.0),
        );
        if url != default && ui.small_button(t!("Default")).clicked() {
            *url = default.into();
        }
    });
}

fn model_field(ui: &mut egui::Ui, model: &mut String, models: &[String], example: String) {
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(model)
                .hint_text(example)
                .desired_width(250.0),
        );
        let resp = egui::ComboBox::from_id_salt("ai-models")
            .selected_text("")
            .width(24.0)
            .show_ui(ui, |ui| {
                if models.is_empty() {
                    ui.weak(t!("Test the connection to list the models."));
                }
                for m in models {
                    ui.selectable_value(model, m.clone(), m);
                }
            });
        resp.response.on_hover_text(t!("Models of the server"));
    });
}

/// Where the data goes with this provider, in a colored line.
fn destination(ui: &mut egui::Ui, provider: &Provider) {
    let w = crate::ai::where_to(provider);
    let color = if w.local {
        crate::util::added_color(ui)
    } else {
        ui.visuals().warn_fg_color
    };
    egui::Frame::new()
        .fill(color.gamma_multiply(0.10))
        .corner_radius(theme::RADIUS)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(w.icon).color(color));
                ui.label(RichText::new(&w.long).color(color));
            });
        });
}
