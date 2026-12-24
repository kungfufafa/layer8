use laravel::db;
use laravel::lang;
use laravel::model::create;
use laravel::validation::invalid;

use crate::models::{EntityKey, Relation, RelationType};

pub async fn relate(
    from: impl Into<EntityKey>,
    rel_type: RelationType,
    to: impl Into<EntityKey>,
) -> laravel::Result<Relation> {
    let (from, to) = (from.into(), to.into());

    if from == to {
        invalid!(relation => lang::get!("An item can't be related to itself."));
    }

    if !rel_type.allows(from.entity_type, to.entity_type) {
        invalid!(relation => lang::get!("These items can't be related this way."));
    }

    if !from.exists().await? || !to.exists().await? {
        invalid!(relation => lang::get!("One of these items no longer exists."));
    }

    let relation =
        Relation::rel_type.eq(rel_type) & Relation::from_type.eq(from.entity_type) & Relation::from_id.eq(from.id);

    db::transaction(async |_| {
        if rel_type.is_exclusive() {
            Relation::query()
                .filter(relation.clone())
                .filter(!(Relation::to_type.eq(to.entity_type) & Relation::to_id.eq(to.id)))
                .delete()
                .await?;
        }

        Relation::first_or_create(
            relation.clone() & Relation::to_type.eq(to.entity_type) & Relation::to_id.eq(to.id),
            create!(Relation { .. }),
        )
        .await
    })
    .await
}
