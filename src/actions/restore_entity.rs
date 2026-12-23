use laravel::model::update;
use laravel::validation::invalid;
use laravel::{db, lang};

use crate::actions::snapshot::Snapshot;
use crate::graph::Graph;
use crate::models::{Change, ChangeAction};

/// Undoes a deletion, with everything that was deleted or detached along with it.
pub async fn restore_entity(mut deletion: Change) -> laravel::Result<Change> {
    db::transaction(async |tx| {
        let (Some(snapshot), Some(id), None) = (deletion.snapshot.clone(), deletion.entity_id, deletion.restored_at)
        else {
            invalid!(restoration => lang::get!("This was already restored."));
        };

        serde_json::from_value::<Snapshot>(snapshot)?.restore(tx).await?;
        update!(deletion {
            restored_at: laravel::now().timestamp()
        })
        .await?;

        let entity = deletion.entity_type.key(id);
        let name = Graph::load().await?.label(entity);

        Change::record(
            entity,
            ChangeAction::Restore,
            lang::get!(":name was restored.", name = name),
        )
        .await
    })
    .await
}
