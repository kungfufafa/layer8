use laravel::event::{Event, listener};
use laravel::model::Created;

use crate::events::ExampleEvent;
use crate::models::{Change, EntityType, Ip};

#[listener]
pub async fn handle_example(event: Event<ExampleEvent>) {
    tracing::info!(id = event.id, "Example event received");
}

/// Every change of the inventory is recorded, so that is where each address is put where it now belongs. Only
/// a change of an address, a network, a project, or a client can move one, and the others may be recorded deep
/// inside a sync...
#[listener(at_dispatch)]
pub async fn settle_addresses(event: Event<Created<Change>>) -> laravel::Result<()> {
    let kind = event.model.entity_type;

    if matches!(
        kind,
        EntityType::Ip | EntityType::Network | EntityType::Project | EntityType::Client
    ) {
        Box::pin(Ip::settle(&[])).await?;
    }

    Ok(())
}
