//! What the pages of every kind of entity share: listing, saving, and deleting.

use std::collections::BTreeMap;

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::{db, lang};
use serde::Serialize;
use serde_json::{Value, json};

use crate::actions::{Details, delete_entities, describe};
use crate::graph::Graph;
use crate::models::{Change, ChangeAction, EntityKey, EntityType, GraphKind, LinkedAccount, RelationType, SshKey};

#[laravel::query]
pub struct DeleteOptions {
    #[default]
    pub force: bool,
}

/// A message about a change, which can be undone while `undo` names it.
#[derive(Serialize)]
struct Toast<'a> {
    message: &'a str,
    undo: Option<u64>,
}

pub async fn page(entity_type: EntityType) -> laravel::Result<Page> {
    let graph = Graph::load().await?;
    let paths = graph.paths();
    let problems = graph.problems(&paths);
    let confirmed = graph.compare().confirmed;

    let items: Vec<Value> = graph
        .rows(entity_type)
        .iter()
        .map(|row| {
            let key = entity_type.key(row["id"].as_u64().unwrap_or_default());

            json!({
                "id": key.id,
                "label": graph.label(key),
                "values": row,
                "links": links(&graph, key),
                "not_applicable": graph.not_applicable(key),
                "related": graph.connections(key),
                "projects": graph.effective_projects(key),
                "facts": graph.facts(key, &paths, &problems),
                "confirmed": confirmed.get(&key),
            })
        })
        .collect();

    let problems: Vec<_> = problems
        .into_iter()
        .filter(|problem| problem.entity.entity_type == entity_type)
        .collect();
    let dns_hosts: BTreeMap<String, String> = match entity_type {
        EntityType::DnsRecord => LinkedAccount::dns_hosts()
            .await?
            .into_iter()
            .map(|(domain, account)| (domain, account.name))
            .collect(),
        _ => BTreeMap::new(),
    };
    let kinds = GraphKind::query().order_by(GraphKind::label).get().await?;

    Ok(inertia::render(
        "Inventory/Index",
        props! {
            "type" => entity_type,
            items,
            problems,
            kinds,
            dns_hosts,
            "directory" => graph.directory(),
            if entity_type == EntityType::ComputeNode {
                ssh_key => inertia::optional(SshKey::current),
            }
        },
    ))
}

/// Saves a new entity with its details, and records it in the history.
pub async fn created<M>(
    details: &Details,
    entity: impl Future<Output = laravel::Result<M>>,
) -> laravel::Result<Redirect>
where
    for<'a> EntityKey: From<&'a M>,
{
    let change = db::transaction(async |_| {
        let entity = EntityKey::from(&entity.await?);
        describe(entity, details).await?;

        let name = Graph::load().await?.label(entity);
        Change::record(
            entity,
            ChangeAction::Create,
            lang::get!(":name was added.", name = name),
        )
        .await
    })
    .await?;

    toast(&change.summary)
}

/// Saves the changes to an entity with its details, and records them in the history.
pub async fn updated(
    entity: EntityKey,
    details: &Details,
    changes: impl Future<Output = laravel::Result<()>>,
) -> laravel::Result<Redirect> {
    let change = db::transaction(async |_| {
        let previous = Graph::load().await?.label(entity);
        changes.await?;
        describe(entity, details).await?;

        let name = Graph::load().await?.label(entity);
        let summary = if name == previous {
            lang::get!(":name was updated.", name = name)
        } else {
            lang::get!(":previous was renamed to :name.", previous = previous, name = name)
        };

        Change::record(entity, ChangeAction::Update, summary).await
    })
    .await?;

    toast(&change.summary)
}

pub async fn deleted(entity: impl Into<EntityKey>, options: DeleteOptions) -> laravel::Result<Redirect> {
    let EntityKey { entity_type, id } = entity.into();

    deleted_all(entity_type, &[id], options.force).await
}

pub async fn deleted_all(entity_type: EntityType, ids: &[u64], force: bool) -> laravel::Result<Redirect> {
    let change = delete_entities(entity_type, ids, force).await?;
    let message = match change.entity_id {
        Some(_) => change.summary,
        None => lang::get!(":count items were deleted.", count = ids.len().to_string()),
    };

    inertia::flash(
        "toast",
        Toast {
            message: &message,
            undo: Some(change.id),
        },
    )?;

    Ok(Redirect::back())
}

pub fn toast(message: &str) -> laravel::Result<Redirect> {
    notify(message)?;

    Ok(Redirect::back())
}

pub fn notify(message: &str) -> laravel::Result<()> {
    inertia::flash("toast", Toast { message, undo: None })
}

fn links(graph: &Graph, key: EntityKey) -> BTreeMap<RelationType, Vec<Value>> {
    let mut links: BTreeMap<RelationType, Vec<Value>> = BTreeMap::new();

    for relation in graph.relations.iter().filter(|relation| relation.from_key() == key) {
        links.entry(relation.rel_type).or_default().push(json!({
            "entity_type": relation.to_type,
            "id": relation.to_id,
            "share_pct": relation.fields["share_pct"],
            "strength": relation.fields["strength"],
            "dns_url": relation.fields["dns_url"],
        }));
    }

    links
}
