//! What the pages of every kind of entity share: listing, saving, and deleting.

mod table;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use laravel::axum::body::Body;
use laravel::db::{self, col};
use laravel::http::Method;
use laravel::http::header::CONTENT_TYPE;
use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::pagination::Paginator;
use laravel::prelude::*;
use laravel::session::Session;
use laravel::validation::{ValidatesRequest, invalid};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::actions::{Details, delete_entities, describe, record_edit};
use crate::graph::{CheckedSuggestion, Excerpt, Graph, Path, Problem, ensure_within_access};
use crate::models::{
    Change, ChangeAction, Clearance, DnsRecord, EntityKey, EntityType, GraphKind, Ip, RelationType, SshKey, Subdomain,
};

use table::Scope;
pub use table::Table;

/// The client or project that someone chose in the side menu, which `useScope` keeps where every page sees it.
pub const SCOPE_COOKIE: &str = "layer8_scope";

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

/// What a bulk action needs to know about each item that it acts on.
#[derive(Serialize)]
struct Picked {
    id: u64,
    label: String,
    confirmed: bool,
    /// The account where a DNS record could be deleted too.
    dns_host: Option<String>,
}

/// One page of the items of a kind, as the table of the address lists them, with the open item besides.
pub async fn page(entity_type: EntityType, table: Table, request: &Request) -> laravel::Result<Page> {
    let graph = Graph::visible_with_ages().await?;
    let paths = graph.paths();
    let problems = graph.problems(&paths);
    let scope = request.cookie(SCOPE_COOKIE).and_then(|scope| Scope::of(&graph, &scope));
    let listed = table.listed(&graph, entity_type, scope.as_ref(), &paths, &problems);
    let per_page = table.per_page();
    let current_page = table.page_in(listed.len());
    let rows = listed
        .iter()
        .skip(((current_page - 1) * per_page) as usize)
        .take(per_page as usize)
        .copied();
    let open = table
        .item
        .map(|id| entity_type.key(id))
        .filter(|key| graph.row(*key).is_some());
    let open_item_listed = open.is_some_and(|key| listed.contains(&key));
    let keys: BTreeSet<EntityKey> = rows.clone().chain(open).collect();

    let mut shown = items(&graph, rows.chain(open), &paths, &problems);
    let open_item = open.and_then(|_| shown.pop());
    let items = Paginator::new(shown, listed.len() as u64, per_page, current_page);
    let problems: Vec<_> = problems
        .into_iter()
        .filter(|problem| keys.contains(&problem.entity))
        .collect();
    let selectable = listed.iter().filter(|key| graph.may_change(**key)).count();
    // What a new item gets opened by after it's saved, wherever it's listed.
    let newest = graph
        .keys()
        .filter(|key| key.entity_type == entity_type)
        .map(|key| key.id)
        .max();
    // Where the records of every subdomain can be changed, so that the page needn't work out zones itself.
    let dns_hosts: BTreeMap<u64, String> = match entity_type {
        EntityType::DnsRecord => graph
            .subdomains
            .iter()
            .filter_map(|subdomain| Some((subdomain.id, graph.dns_host_of(&subdomain.hostname)?.name.clone())))
            .collect(),
        _ => BTreeMap::new(),
    };
    let kinds = GraphKind::query().order_by(GraphKind::label).get().await?;
    let directory = graph.directory();
    let graph = Arc::new(graph);

    Ok(inertia::render(
        "Inventory/Index",
        props! {
            "type" => entity_type,
            items,
            open_item,
            open_item_listed,
            "scope" => scope.map(|scope| scope.key),
            problems,
            selectable,
            newest,
            selection => inertia::optional(async move || picked(&graph, &listed)),
            kinds,
            dns_hosts,
            directory,
            if entity_type == EntityType::ComputeNode {
                ssh_key => inertia::optional(SshKey::current),
            }
        },
    ))
}

/// Every listed item that the person may select, for a bulk action on all of them.
fn picked(graph: &Graph, listed: &[EntityKey]) -> Vec<Picked> {
    let confirmed = graph.compare().confirmed;
    let dns_host = |key: EntityKey| {
        let record = graph
            .find::<DnsRecord>(key.id)
            .filter(|_| key.entity_type == EntityType::DnsRecord)?;
        let subdomain = graph.find::<Subdomain>(record.subdomain_id)?;

        ["A", "AAAA", "CNAME"]
            .contains(&record.record_type.as_str())
            .then(|| graph.dns_host_of(&subdomain.hostname))
            .flatten()
            .map(|account| account.name.clone())
    };

    listed
        .iter()
        .filter(|key| graph.may_change(**key))
        .map(|key| Picked {
            id: key.id,
            label: graph.label(*key),
            confirmed: confirmed.contains_key(key),
            dns_host: dns_host(*key),
        })
        .collect()
}

/// Everything that is shown about entities, which is also what their forms start with.
pub fn items(graph: &Graph, keys: impl Iterator<Item = EntityKey>, paths: &[Path], problems: &[Problem]) -> Vec<Value> {
    let confirmed = graph.compare().confirmed;

    keys.map(|key| {
        json!({
            "id": key.id,
            "label": graph.label(key),
            "values": graph.row(key),
            "links": links(graph, key),
            "hidden_links": graph.hidden_links(key),
            "changeable": graph.may_change(key),
            "not_applicable": graph.not_applicable(key),
            "related": graph.connections(key),
            "projects": graph.effective_projects(key),
            "facts": graph.facts(key, paths, problems),
            "confirmed": confirmed.get(&key),
            "checked": graph.checks.get(&key),
            "relations": relations(graph, key),
        })
    })
    .collect()
}

/// The items that a suggestion would still change, by key, for the forms that make those changes.
pub fn changeable<'a>(graph: &Graph, suggestions: impl Iterator<Item = &'a CheckedSuggestion>) -> Map<String, Value> {
    let paths = graph.paths();
    let problems = graph.problems(&paths);
    let keys: BTreeSet<EntityKey> = suggestions
        .filter(|checked| !checked.is_done)
        .map(|checked| checked.suggestion.entity)
        .collect();

    keys.iter()
        .map(EntityKey::to_string)
        .zip(items(graph, keys.iter().copied(), &paths, &problems))
        .collect()
}

/// The item that an import saves a row of, for the rules of a form that tell an edit from a new item.
#[derive(Clone, Copy, Debug)]
pub struct Editing(pub EntityKey);

/// The id of the item of this kind that input edits: the one that its route names, or the one that an
/// import edits.
pub fn edited(request: &Request, entity_type: EntityType) -> Option<u64> {
    match request.extension::<Editing>() {
        Some(Editing(key)) => (key.entity_type == entity_type).then_some(key.id),
        None => request.route(entity_type.name())?.parse().ok(),
    }
}

/// The input of a form, read and checked as a request to its route would be: in this session, and with
/// the item that it edits for the rules that ask.
pub(crate) async fn validate_input<T>(
    session: &Session,
    form: &Map<String, Value>,
    item: Option<EntityKey>,
) -> laravel::Result<T>
where
    T: serde::de::DeserializeOwned + ValidatesRequest + Send,
{
    let mut built = laravel::axum::http::Request::builder()
        .method(Method::POST)
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(Value::Object(form.clone()).to_string()))?;
    built.extensions_mut().insert(session.clone());
    if let Some(item) = item {
        built.extensions_mut().insert(Editing(item));
    }
    let mut row = Request::from_http(built);
    row.load_input().await?;

    Ok(row.validate::<T>().await?)
}

/// Saves a new entity and its details inside the caller's transaction, settling address moves.
pub(crate) async fn save_new_entity<M>(
    details: &Details,
    entity: impl Future<Output = laravel::Result<M>>,
) -> laravel::Result<M>
where
    for<'a> EntityKey: From<&'a M>,
{
    let model = entity.await?;
    let key = EntityKey::from(&model);
    Box::pin(Ip::moving(Ip::itself(key), "address", describe(key, details))).await?;

    Ok(model)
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
        let model = save_new_entity(details, entity).await?;
        let entity = EntityKey::from(&model);
        ensure_within_access(&[entity]).await?;

        Change::record(
            entity,
            ChangeAction::Create,
            lang::get!(":name was added.", name = Excerpt::of(&[entity]).await?.label(entity)),
        )
        .await
    })
    .await?;

    toast_of(change).await
}

/// Saves the changes to an entity with its details, and records what they changed in the history.
pub async fn updated(
    entity: EntityKey,
    details: &Details,
    changes: impl Future<Output = laravel::Result<()>>,
) -> laravel::Result<Redirect> {
    let changes = Ip::moving(Ip::itself(entity), "address", async {
        changes.await?;
        describe(entity, details).await
    });
    let change = Box::pin(record_edit(
        entity,
        ChangeAction::Update,
        Box::pin(changes),
        |previous, name| {
            if name == previous {
                lang::get!(":name was updated.", name = name)
            } else {
                lang::get!(":previous was renamed to :name.", previous = previous, name = name)
            }
        },
    ))
    .await?;

    match change {
        Some(change) => toast_of(change).await,
        None => toast(&lang::get!("Nothing was changed.")),
    }
}

/// Answers a save. Its form was checked before it had its turn to save, so when someone else took its place
/// meanwhile, this checks that again and says so like the form does.
pub async fn or_taken(
    saved: laravel::Result<Redirect>,
    check: impl Future<Output = laravel::Result<()>>,
) -> laravel::Result<Redirect> {
    if saved.as_ref().is_err_and(db::is_unique_violation) {
        check.await?;
    }

    saved
}

/// Refuses a name that another item has already, in the words of `Rule::unique`.
pub async fn reject_taken(
    entity_type: EntityType,
    id: Option<u64>,
    (field, label): (&str, &str),
    name: &str,
) -> laravel::Result<()> {
    let is_taken = db::table(entity_type.table())
        .filter(col(field).eq(name) & col("id").ne(id.unwrap_or_default()))
        .exists()
        .await?;

    if is_taken {
        invalid!(field.to_owned() => lang::get!(
            "The :attribute has already been taken.",
            attribute = lang::get!(label)
        ));
    }

    Ok(())
}

pub async fn deleted(entity: impl Into<EntityKey>, options: DeleteOptions) -> laravel::Result<Redirect> {
    let EntityKey { entity_type, id } = entity.into();

    deleted_all(entity_type, &[id], options.force).await
}

pub async fn deleted_all(entity_type: EntityType, ids: &[u64], force: bool) -> laravel::Result<Redirect> {
    let change = delete_entities(entity_type, ids, force).await?;
    let undo = Some(change.id);
    let message = match change.entity_id {
        Some(_) => told(change).await?,
        None => lang::get!(":count items were deleted.", count = ids.len().to_string()),
    };

    inertia::flash(
        "toast",
        Toast {
            message: &message,
            undo,
        },
    )?;

    Ok(Redirect::back())
}

/// Tells someone what their change did, in the words that their history uses.
pub async fn toast_of(change: Change) -> laravel::Result<Redirect> {
    toast(&told(change).await?)
}

/// What a change says to the person of this request. Someone with limits hears it from their own graph
/// after the change, or as the request found it when the item is gone, never in the stored words.
pub async fn told(change: Change) -> laravel::Result<String> {
    if Clearance::current()?.limits.is_none() {
        return Ok(change.summary);
    }
    let now = Graph::visible_now().await?;
    let graph = match change.entity().is_some_and(|key| now.row(key).is_none()) {
        true => Graph::visible().await?,
        false => now,
    };

    Ok(graph.told(change, &HashMap::new(), &Clearance::current()?).summary)
}

pub fn toast(message: &str) -> laravel::Result<Redirect> {
    notify(message)?;

    Ok(Redirect::back())
}

pub fn notify(message: &str) -> laravel::Result<()> {
    inertia::flash("toast", Toast { message, undo: None })
}

fn relations(graph: &Graph, key: EntityKey) -> Vec<Value> {
    graph
        .relations
        .iter()
        .filter(|relation| relation.from_key() == key)
        .map(|relation| {
            json!({
                "id": relation.id,
                "rel_type": relation.rel_type,
                "to": relation.to_key(),
                "last_verified": relation.last_verified,
            })
        })
        .collect()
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
