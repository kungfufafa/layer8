use laravel::ai::{ConversationId, Message, Participant, Role};
use laravel::db;
use laravel::model::{create, model, update};
use laravel::time::Timestamp;
use serde_json::Value;

use crate::models::User;

/// How long the title of a chat can be.
const TITLE_LENGTH: usize = 100;

/// A chat with an AI, in the table that the framework keeps it in.
#[model(table = "agent_conversations")]
pub struct Conversation {
    pub id: String,
    pub participant_type: String,
    pub participant_id: String,
    pub title: String,
    pub meta: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// Something that a person, the AI, or one of its tools said in a chat.
#[model(table = "agent_conversation_messages")]
pub struct ConversationMessage {
    pub id: u64,
    pub conversation_id: String,
    pub role: String,
    /// The whole message, as JSON.
    pub payload: String,
}

impl Conversation {
    /// The chats of one person. Nobody else gets to see them.
    pub fn is_of(user: &User) -> db::Condition {
        let (participant_type, participant_id) = user.participant_identity();

        Self::participant_type.eq(participant_type) & Self::participant_id.eq(participant_id)
    }

    pub async fn start(user: &User, text: &str) -> laravel::Result<Self> {
        let (participant_type, participant_id) = user.participant_identity();
        let title: String = text.trim().chars().take(TITLE_LENGTH).collect();

        create!(Self {
            id: ConversationId::generate().to_string(),
            participant_type,
            participant_id,
            title: title.replace('\n', " "),
        })
        .await
    }

    pub fn belongs_to(&self, user: &User) -> bool {
        user.participant_identity() == (self.participant_type.clone(), self.participant_id.clone())
    }

    /// The chats that a person may still open and go on with. One from before they lost access holds
    /// what the AI's tools told them then, and the AI would read it again with every new message...
    pub fn is_open_to(user: &User) -> db::Condition {
        match user.access_narrowed_at {
            Some(narrowed) => Self::is_of(user) & Self::created_at.ge(narrowed),
            None => Self::is_of(user),
        }
    }

    pub fn is_open(&self, user: &User) -> bool {
        self.belongs_to(user)
            && user
                .access_narrowed_at
                .is_none_or(|narrowed| self.created_at >= narrowed)
    }

    /// The connection that it was last continued with.
    pub fn ai_connection_id(&self) -> Option<u64> {
        let meta: Value = serde_json::from_str(self.meta.as_deref()?).ok()?;

        meta["ai_connection_id"].as_u64()
    }

    pub async fn messages(&self) -> laravel::Result<Vec<ConversationMessage>> {
        ConversationMessage::query()
            .filter(ConversationMessage::conversation_id.eq(&self.id))
            .order_by(ConversationMessage::id)
            .get()
            .await
    }

    /// Gets it ready to go on with, whatever happened to the previous answer.
    pub async fn settle(&self, text: &str) -> laravel::Result<()> {
        let mut messages = self.messages().await?;
        let asked = messages.iter().rposition(|message| message.role == "user");
        let is_answered = messages.last().map_or(Ok(true), ConversationMessage::is_answer)?;

        if let Some(asked) = asked.filter(|_| !is_answered) {
            // Someone who asks the same again wants another try...
            let kept = if messages[asked].message()?.text() == text {
                asked
            } else {
                messages.len() - usize::from(messages.last().is_some_and(|message| message.role == "assistant"))
            };

            ConversationMessage::destroy(messages.split_off(kept).iter().map(|message| message.id)).await?;
        }

        for message in messages {
            message.forget_thoughts().await?;
        }

        Ok(())
    }

    pub async fn delete_with_messages(self) -> laravel::Result<()> {
        db::transaction(async |_| {
            ConversationMessage::query()
                .filter(ConversationMessage::conversation_id.eq(&self.id))
                .delete()
                .await?;

            self.delete().await
        })
        .await
    }
}

impl ConversationMessage {
    pub fn message(&self) -> laravel::Result<Message> {
        Ok(serde_json::from_str(&self.payload)?)
    }

    /// Whether it ends an answer, rather than being a step on the way to one.
    fn is_answer(&self) -> laravel::Result<bool> {
        let message = self.message()?;

        Ok(message.role == Role::Assistant && message.tool_calls().next().is_none() && !message.text().is_empty())
    }

    /// Claude only accepts its thoughts back after exactly the same instructions and tools, which another
    /// version of Layer8 may not have. It can do without the ones behind earlier answers.
    async fn forget_thoughts(mut self) -> laravel::Result<()> {
        let mut message = self.message()?;

        if message.replay_provider.as_deref() != Some("anthropic") || message.replay_blocks.is_empty() {
            return Ok(());
        }

        message.replay_blocks.clear();
        update!(self {
            payload: serde_json::to_string(&message)?
        })
        .await
    }
}
