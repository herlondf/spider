//! The AI assistant of a repository: a conversation with tools that read
//! the repository on their own and change it only after the user approves
//! ([`classify`], [`tools`]), and the suggestions found without any AI
//! ([`routines`]).
//!
//! [`run`] sends the conversation, runs the reading calls of each turn and
//! goes on until the model is done or a call waits for the user. The app
//! then answers each waiting call with [`Agent::resolve`] and runs again.

pub mod classify;
pub mod routines;
#[cfg(test)]
mod tests;
pub mod tools;

use std::sync::atomic::{AtomicBool, Ordering};

use crate::ai::chat::{self, ChatEvent, ChatMessage, ChatRequest, Part, Role, Stop, ToolCall};
use crate::ai::{AiError, Provider};
use tools::{Plan, Toolbox};

/// Most model turns in one [`run`], so a confused model cannot loop forever.
pub const MAX_STEPS: usize = 24;

/// A conversation and the calls of its last turn still waiting for answers.
#[derive(Debug, Clone, Default)]
pub struct Agent {
    pub system: String,
    pub messages: Vec<ChatMessage>,
    /// The last turn's calls in order, with their results once known.
    calls: Vec<(String, Option<(String, bool)>)>,
}

/// A call that waits for the user (or for the app).
#[derive(Debug, Clone, PartialEq)]
pub struct Pending {
    pub call_id: String,
    pub tool: String,
    pub plan: Plan,
}

/// What happens while [`run`] goes on.
#[derive(Debug)]
pub enum Event<'a> {
    /// Streamed answer text.
    Text(&'a str),
    /// A new model turn starts.
    Turn,
    /// A call ran (or was refused) without asking the user.
    ToolRan {
        call: &'a ToolCall,
        output: &'a str,
        is_error: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The model finished (or stopped: refusal, output limit…).
    Done(Stop),
    /// These calls wait; answer each with [`Agent::resolve`].
    Waiting(Vec<Pending>),
}

impl Agent {
    pub fn new(system: impl Into<String>) -> Self {
        Self {
            system: system.into(),
            ..Default::default()
        }
    }

    /// Adds the user's message.
    pub fn say(&mut self, text: impl Into<String>) {
        self.messages.push(ChatMessage::user(text));
    }

    /// Whether calls of the last turn still wait for an answer.
    pub fn waiting(&self) -> bool {
        self.calls.iter().any(|(_, r)| r.is_none())
    }

    /// Whether [`run`] has something to send: the last message is the
    /// user's (or the results of the calls) and nothing waits.
    pub fn ready(&self) -> bool {
        !self.waiting() && self.messages.last().is_some_and(|m| m.role == Role::User)
    }

    /// Answers the waiting call `id`. Once every call of the turn has its
    /// result they go back as one message. Returns whether that happened.
    pub fn resolve(&mut self, id: &str, content: impl Into<String>, is_error: bool) -> bool {
        if let Some((_, slot)) = self.calls.iter_mut().find(|(c, r)| c == id && r.is_none()) {
            *slot = Some((content.into(), is_error));
        }
        self.flush()
    }

    /// Drops what waits (a new question while calls waited, or "stop"):
    /// every open call is answered as declined so the history stays valid.
    pub fn cancel_waiting(&mut self) {
        let open: Vec<String> = self
            .calls
            .iter()
            .filter(|(_, r)| r.is_none())
            .map(|(id, _)| id.clone())
            .collect();
        for id in open {
            self.resolve(&id, "The user cancelled this call.", true);
        }
    }

    fn flush(&mut self) -> bool {
        if self.calls.is_empty() || self.waiting() {
            return false;
        }
        let parts = std::mem::take(&mut self.calls)
            .into_iter()
            .map(|(id, r)| {
                let (content, is_error) = r.expect("every call answered");
                Part::ToolResult {
                    id,
                    content,
                    is_error,
                }
            })
            .collect();
        self.messages.push(ChatMessage {
            role: Role::User,
            parts,
        });
        true
    }
}

/// Sends the conversation and goes on through the reading calls until the
/// model is done or calls wait for the user. Text streams to `on_event`.
pub fn run(
    agent: &mut Agent,
    provider: &Provider,
    toolbox: &Toolbox,
    cancel: &AtomicBool,
    on_event: &mut dyn FnMut(Event),
) -> Result<Outcome, AiError> {
    let tools = if provider.supports_tools() {
        tools::specs()
    } else {
        Vec::new()
    };
    for _ in 0..MAX_STEPS {
        if !agent.ready() {
            return Ok(Outcome::Done(Stop::EndTurn));
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        on_event(Event::Turn);
        let req = ChatRequest {
            system: agent.system.clone(),
            messages: agent.messages.clone(),
            tools: tools.clone(),
        };
        let turn = chat::chat(provider, &req, cancel, &mut |e| {
            if let ChatEvent::Text(t) = e {
                on_event(Event::Text(t));
            }
        })?;
        let calls: Vec<ToolCall> = turn.message.tool_calls().cloned().collect();
        agent.messages.push(turn.message);
        if calls.is_empty() {
            return Ok(Outcome::Done(turn.stop));
        }
        agent.calls = calls.iter().map(|c| (c.id.clone(), None)).collect();
        let mut pending = Vec::new();
        for call in &calls {
            let plan = tools::plan(call);
            let result = match &plan {
                Plan::Read(_) | Plan::ReadFile { .. } => Some(toolbox.read(&plan)),
                Plan::Refuse(why) => Some((why.clone(), true)),
                Plan::Write { .. } | Plan::App(_) => None,
            };
            match result {
                Some((output, is_error)) => {
                    on_event(Event::ToolRan {
                        call,
                        output: &output,
                        is_error,
                    });
                    agent.resolve(&call.id, output, is_error);
                }
                None => pending.push(Pending {
                    call_id: call.id.clone(),
                    tool: call.name.clone(),
                    plan,
                }),
            }
        }
        if !pending.is_empty() {
            return Ok(Outcome::Waiting(pending));
        }
    }
    Ok(Outcome::Done(Stop::Other(
        "too many steps in a row; ask again to go on".into(),
    )))
}
