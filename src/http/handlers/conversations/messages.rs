use laravel::ai::Event;
use laravel::auth::Authenticated;
use laravel::http::sse::EventStream;
use laravel::lang;
use laravel::prelude::*;
use laravel::stream::StreamExt;
use serde_json::json;

use super::ensure_open;
use crate::ai::Refusal;
use crate::ai::agents::Assistant;
use crate::models::{AiConnection, Clearance, Conversation, EntityKey, User};

#[laravel::input]
#[validate(authenticated)]
pub struct MessageInput {
    #[validate(required, max_length(10000), label = "message")]
    text: String,
    #[validate(exists(AiConnection::id), label = "connection")]
    ai_connection_id: u64,
    /// What the page is called that it's written on, and the item that is open there.
    #[validate(max_length(255))]
    page: String,
    item: Option<EntityKey>,
    #[validate(timezone)]
    timezone: String,
}

/// Answers a message while the AI is still writing, together with what it does to find out.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    conversation: Conversation,
    Valid(input): Valid<MessageInput>,
) -> laravel::Result<EventStream> {
    ensure_open(&user, &conversation)?;

    let connection = AiConnection::find_or_fail(input.ai_connection_id).await?;
    let access = connection.access()?;
    let text = input.text.trim().to_owned();
    let assistant = Assistant::new(input.page, input.item, input.timezone, Clearance::current()?).await?;
    conversation.settle(&text).await?;

    Ok(EventStream::channel(async move |sender| {
        let mut answer = access.converse(assistant, &user, &conversation, connection.id, &text);

        while let Some(event) = answer.next().await {
            let told = match event {
                Ok(Event::TextDelta { delta, .. }) => json!({ "type": "text", "text": delta }),
                Ok(Event::ReasoningDelta { delta, .. }) => json!({ "type": "thought", "text": delta }),
                Ok(Event::ToolCall(call)) => {
                    json!({ "type": "step", "id": call.id, "name": call.name, "arguments": call.arguments })
                }
                Ok(Event::Finished(response)) if response.output.trim().is_empty() => {
                    json!({ "type": "failure", "message": lang::get!("The AI stopped without an answer. Try again, or ask it in another way.") })
                }
                Ok(_) => continue,
                Err(error) => {
                    tracing::warn!(conversation = conversation.id, %error, "an AI couldn't answer in a chat");

                    json!({ "type": "failure", "message": explain(&Refusal::from(&error)) })
                }
            };

            sender.send(Json(told)).await?;
        }

        Ok(())
    })
    .without_end_event())
}

fn explain(refusal: &Refusal) -> String {
    match refusal {
        Refusal::TooLong => lang::get!("This chat has become too long for the model. Start a new one."),
        refusal => refusal.explain(),
    }
}
