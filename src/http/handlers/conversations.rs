pub mod messages;

use laravel::ai::{ContentPart, Message, Role, ToolOutput};
use laravel::auth::Authenticated;
use laravel::prelude::*;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::graph::{CheckedSuggestion, Draft, Graph};
use crate::http::inventory::changeable;
use crate::models::{AiConnection, Conversation, ConversationMessage, Suggestion, User};

/// How many chats can be looked back at.
const SHOWN: u64 = 50;

#[laravel::input]
#[validate(authenticated)]
pub struct ConversationInput {
    #[validate(required, max_length(10000), label = "message")]
    text: String,
}

/// A question with the answer to it.
#[derive(Default)]
struct Turn {
    question: String,
    parts: Vec<Part>,
    suggestions: Vec<Suggestion>,
    drafts: Vec<Draft>,
    is_answered: bool,
}

/// What the AI did on the way to an answer, and what it said.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Part {
    Text {
        text: String,
    },
    Thought {
        text: String,
    },
    Step {
        id: String,
        name: String,
        arguments: Value,
        is_failed: bool,
    },
}

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Json<Value>> {
    let connections = AiConnection::query().order_by(AiConnection::name).get().await?;
    let conversations = Conversation::query()
        .filter(Conversation::is_of(&user))
        .latest(Conversation::updated_at)
        .limit(SHOWN)
        .get()
        .await?;

    Ok(Json(json!({
        "connections": connections
            .iter()
            .map(|connection| json!({ "id": connection.id, "name": connection.name, "model": connection.model }))
            .collect::<Vec<_>>(),
        "conversations": conversations
            .iter()
            .map(|conversation| {
                json!({
                    "id": conversation.id,
                    "title": conversation.title,
                    "ai_connection_id": conversation.ai_connection_id(),
                    "updated_at": conversation.updated_at,
                })
            })
            .collect::<Vec<_>>(),
    })))
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(input): Valid<ConversationInput>,
) -> laravel::Result<Json<Value>> {
    let conversation = Conversation::start(&user, &input.text).await?;

    Ok(Json(json!({ "id": conversation.id })))
}

pub async fn show(
    Authenticated(user): Authenticated<User>,
    conversation: Conversation,
) -> laravel::Result<Json<Value>> {
    ensure_own(&user, &conversation)?;

    let turns = turns(&conversation.messages().await?)?;
    let graph = Graph::load().await?;
    let items: Map<String, Value> = changeable(&graph, turns.iter().flat_map(|turn| &turn.suggestions));

    Ok(Json(json!({
        "id": conversation.id,
        "turns": turns.iter().map(|turn| describe(&graph, turn)).collect::<Vec<_>>(),
        "items": items,
    })))
}

pub async fn destroy(
    Authenticated(user): Authenticated<User>,
    conversation: Conversation,
) -> laravel::Result<StatusCode> {
    ensure_own(&user, &conversation)?;
    conversation.delete_with_messages().await?;

    Ok(StatusCode::NO_CONTENT)
}

fn ensure_own(user: &User, conversation: &Conversation) -> laravel::Result<()> {
    if conversation.belongs_to(user) {
        Ok(())
    } else {
        Err(laravel::abort(404))
    }
}

/// A turn without the proposals about what has disappeared from the inventory since.
fn describe(graph: &Graph, turn: &Turn) -> Value {
    let suggestions: Vec<CheckedSuggestion> = turn
        .suggestions
        .iter()
        .filter_map(|suggestion| graph.check(suggestion))
        .collect();

    json!({
        "question": turn.question,
        "parts": turn.parts,
        "suggestions": suggestions,
        "drafts": turn.drafts,
        "is_answered": turn.is_answered,
    })
}

fn turns(messages: &[ConversationMessage]) -> laravel::Result<Vec<Turn>> {
    let mut turns: Vec<Turn> = Vec::new();

    for message in messages {
        let message = message.message()?;

        if message.role == Role::User {
            turns.push(Turn {
                question: message.text(),
                ..Turn::default()
            });
        } else if let Some(turn) = turns.last_mut() {
            turn.add(message);
        }
    }

    Ok(turns)
}

impl Turn {
    fn add(&mut self, message: Message) {
        self.is_answered =
            message.role == Role::Assistant && message.tool_calls().next().is_none() && !message.text().is_empty();

        for part in message.content {
            match part {
                ContentPart::Text { text } if !text.is_empty() => self.parts.push(Part::Text { text }),
                ContentPart::Reasoning { text, .. } if !text.is_empty() => self.parts.push(Part::Thought { text }),
                ContentPart::ToolCall(call) => self.parts.push(Part::Step {
                    id: call.id,
                    name: call.name,
                    arguments: call.arguments,
                    is_failed: false,
                }),
                ContentPart::ToolResult(result) => {
                    self.mark(&result.id, result.failed);
                    self.propose(result.output);
                }
                _ => {}
            }
        }
    }

    fn mark(&mut self, call: &str, has_failed: bool) {
        for part in &mut self.parts {
            if let Part::Step { id, is_failed, .. } = part
                && id == call
            {
                *is_failed = has_failed;
            }
        }
    }

    /// Keeps what a tool proposed, if that is what it did.
    fn propose(&mut self, output: ToolOutput) {
        let ToolOutput::Json(Value::Object(mut output)) = output else {
            return;
        };
        let mut take = |name: &str| output.remove(name).unwrap_or_default();

        if let Ok(suggestions) = serde_json::from_value::<Vec<Suggestion>>(take("proposed")) {
            for suggestion in suggestions {
                if !self.suggestions.contains(&suggestion) {
                    self.suggestions.push(suggestion);
                }
            }
        }
        if let Ok(draft) = serde_json::from_value::<Draft>(take("draft")) {
            self.drafts.push(draft);
        }
    }
}
