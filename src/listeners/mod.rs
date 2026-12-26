use laravel::event::{Event, listener};
use laravel::model::Created;

use crate::events::ExampleEvent;
use crate::models::{Change, Ip};

#[listener]
pub async fn handle_example(event: Event<ExampleEvent>) {
    tracing::info!(id = event.id, "Example event received");
}

/// Every change of the inventory is recorded, so that is where the addresses it can move are put where they now
/// belong: a change of an address, or of a project, whose client may have changed.
#[listener(at_dispatch)]
pub async fn settle_addresses(event: Event<Created<Change>>) -> laravel::Result<()> {
    if let Some(reach) = event.model.entity().and_then(Ip::moved_by) {
        Box::pin(Ip::settle(reach)).await?;
    }

    Ok(())
}
