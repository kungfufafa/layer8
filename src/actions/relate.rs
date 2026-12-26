use std::collections::HashMap;

use laravel::db::{self, Condition, col};
use laravel::lang;
use laravel::model::create;
use laravel::validation::invalid;

use crate::graph::{DifferenceOrigin, unseen, way_told, way_up};
use crate::models::{ComputeNode, EntityKey, EntityType, Ip, Lifecycle, Relation, RelationType};

/// The sync that makes a link: the account or server connection, and the name that it goes by now.
#[derive(Clone, Copy)]
pub struct Maker<'a> {
    pub origin: DifferenceOrigin,
    pub name: &'a str,
}

/// Links two items, as a person does.
pub async fn relate(
    from: impl Into<EntityKey>,
    rel_type: RelationType,
    to: impl Into<EntityKey>,
) -> laravel::Result<Relation> {
    let (from, to) = (from.into(), to.into());

    Box::pin(Ip::moving(
        moved_address(from, rel_type),
        "relation",
        link(from, rel_type, to, None),
    ))
    .await
}

/// Links two items as an account or a server reports them, which vouches for the link while it reads.
pub async fn relate_from(
    maker: Maker<'_>,
    from: impl Into<EntityKey>,
    rel_type: RelationType,
    to: impl Into<EntityKey>,
) -> laravel::Result<Relation> {
    let (from, to) = (from.into(), to.into());

    Box::pin(Ip::moving(
        moved_address(from, rel_type),
        "relation",
        link(from, rel_type, to, Some(maker)),
    ))
    .await
}

/// Links two items as one of the writes of an action, which puts the addresses that it moves where they belong
/// once all of them are done, with [`Ip::moving`].
pub(crate) async fn relate_unsettled(
    from: EntityKey,
    rel_type: RelationType,
    to: EntityKey,
) -> laravel::Result<Relation> {
    link(from, rel_type, to, None).await
}

/// The address that a link to a project moves.
fn moved_address(from: EntityKey, rel_type: RelationType) -> Option<Condition> {
    Ip::itself(from).filter(|_| rel_type == RelationType::BelongsToProject)
}

async fn link(
    from: EntityKey,
    rel_type: RelationType,
    to: EntityKey,
    maker: Option<Maker<'_>>,
) -> laravel::Result<Relation> {
    if from == to {
        invalid!(relation => lang::get!("An item can't be related to itself."));
    }

    if !rel_type.allows(from.entity_type, to.entity_type) {
        invalid!(relation => lang::get!("These items can't be related this way."));
    }

    if !from.exists().await? || !to.exists().await? {
        invalid!(relation => lang::get!("One of these items no longer exists."));
    }

    let (source, account_id, connection_id) = match maker {
        Some(Maker {
            origin: DifferenceOrigin::Account(id),
            name,
        }) => (name, Some(id), None),
        Some(Maker {
            origin: DifferenceOrigin::Server(id),
            name,
        }) => (name, None, Some(id)),
        None => ("", None, None),
    };
    let relation =
        Relation::rel_type.eq(rel_type) & Relation::from_type.eq(from.entity_type) & Relation::from_id.eq(from.id);

    db::transaction(async |_| {
        if rel_type == RelationType::RunsOn {
            refuse_loop(from, to, &[]).await?;
        }

        if rel_type.is_exclusive() {
            Relation::query()
                .filter(relation.clone())
                .filter(!(Relation::to_type.eq(to.entity_type) & Relation::to_id.eq(to.id)))
                .delete()
                .await?;
        }

        let created = Relation::first_or_create(
            relation.clone() & Relation::to_type.eq(to.entity_type) & Relation::to_id.eq(to.id),
            create!(Relation {
                source,
                account_id,
                connection_id,
                ..
            }),
        )
        .await?;

        Ok(created)
    })
    .await
}

/// Refuses a server running on something that already runs on it, at any depth. What an undo brings
/// `back` is theirs like the server being saved, also where the request didn't find it.
pub async fn refuse_loop(from: EntityKey, to: EntityKey, back: &[EntityKey]) -> laravel::Result<()> {
    if from.entity_type != EntityType::ComputeNode || to.entity_type != EntityType::ComputeNode {
        return Ok(());
    }

    wait_for_other_hosts(from, RelationType::RunsOn).await?;

    let Some(way) = way_up(&hosts().await?, to.id, from.id) else {
        return Ok(());
    };
    let names: HashMap<u64, String> = ComputeNode::query()
        .filter(ComputeNode::id.is_in(way.clone()))
        .get()
        .await?
        .into_iter()
        .map(|server| (server.id, server.name))
        .collect();
    let hidden = unseen(
        way.iter()
            .map(|&id| EntityType::ComputeNode.key(id))
            .filter(|key| *key != from && !back.contains(key)),
    )
    .await?;
    let name = |id: &u64| {
        let is_hidden = hidden.contains(&EntityType::ComputeNode.key(*id));
        (!is_hidden).then(|| names.get(id).cloned().unwrap_or_default())
    };
    let way = way_told([from.id].iter().chain(&way).map(name));

    invalid!(relation => lang::get!(
        ":name would run on itself: :loop.",
        name = name(&from.id).unwrap_or_default(),
        loop = way
    ));
}

/// Makes everyone who changes the host of a server wait for the others until their transactions end, so that
/// two people can't close a loop together where each of them only sees their own half. It comes before the
/// first write, since whoever has it reads the relations meanwhile...
pub async fn wait_for_other_hosts(server: EntityKey, rel_type: RelationType) -> laravel::Result<()> {
    if rel_type != RelationType::RunsOn || server.entity_type != EntityType::ComputeNode {
        return Ok(());
    }

    db::table("graph_settings")
        .filter(col("key").eq("runs_on_lock"))
        .lock_for_update()
        .value::<String>("value")
        .await?;

    Ok(())
}

/// Which server runs on which, as committed now rather than as this transaction first saw it.
async fn hosts() -> laravel::Result<Vec<(u64, u64)>> {
    let relations = Relation::query()
        .filter(Relation::rel_type.eq(RelationType::RunsOn) & Relation::lifecycle.eq(Lifecycle::Active))
        .filter(Relation::from_type.eq(EntityType::ComputeNode) & Relation::to_type.eq(EntityType::ComputeNode))
        .shared_lock()
        .get()
        .await?;

    Ok(relations
        .into_iter()
        .map(|relation| (relation.from_id, relation.to_id))
        .collect())
}
