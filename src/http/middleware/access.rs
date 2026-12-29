//! Which clients someone sees, enforced for every route: whole-installation pages are closed to
//! someone with limits, and an item outside their access answers like one that doesn't exist, whether
//! the route or the input names it.

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;

use laravel::auth::Auth;
use laravel::http::{Method, Next, middleware};
use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::{Map, Value, json};

use crate::graph::{Graph, Scope, with_graph_as_found};
use crate::models::{Change, Clearance, EntityKey, EntityType, MaintenanceWindow, Monitor, StorageAbility, User};

/// What only makes sense for the whole installation, or acts on all of it.
pub const CLOSED: [&str; 7] = [
    "/syncs",
    "/applied-differences",
    "/ignored-differences",
    "/kept-records",
    "/evaluations",
    "/findings",
    "/settings",
];

/// Route parameters that aren't items, and are left to the handler or `authorize_storage`.
const NOT_ITEMS: [&str; 9] = [
    "conversation",
    "template",
    "token",
    "api_token",
    "fallback",
    "backup_destination",
    "storage_transfer",
    "export",
    "import",
];

/// Input that names something besides an item, which everyone may name. Storages are left to the handler.
const NOT_ITEM_IDS: [&str; 3] = ["ai_connection_id", "source_destination_id", "target_destination_id"];

/// Routes whose body is a file, streamed by the handler as it comes.
const FILE_BODIES: [&str; 1] = ["/backup-destinations/{backup_destination}/files"];

#[middleware]
pub async fn authorize_access(auth: Auth<User>, request: Request, next: Next) -> laravel::Result<Response> {
    let (request, graph) = within_access(auth, request).await?;

    Ok(match graph {
        Some(graph) => with_graph_as_found(graph, next.run(request)).await,
        None => next.run(request).await,
    })
}

/// The request, and the inventory if checking it took loading that.
type Checked = (Request, Option<Arc<Graph>>);

/// Gives the request back when it stays within the person's access. Boxed, so that the checks don't
/// sit on the stack under every later middleware and handler.
fn within_access(
    auth: Auth<User>,
    mut request: Request,
) -> Pin<Box<dyn Future<Output = laravel::Result<Checked>> + Send>> {
    Box::pin(async move {
        let Some(user) = auth.user().await? else {
            return Ok((request, None));
        };
        let access = Clearance::of(&user).await?;
        access.remember();
        let Some(limits) = &access.limits else {
            return Ok((request, None));
        };

        let uri = request
            .current_route()
            .map(|route| route.uri().to_owned())
            .unwrap_or_default();
        let is_read = matches!(*request.method(), Method::GET | Method::HEAD);
        laravel::abort_if(CLOSED.iter().any(|page| is_under(&uri, page)), 403)?;

        let params: Vec<(String, String)> = request
            .current_route()
            .map(|route| route.params().to_vec())
            .unwrap_or_default();
        if is_read && params.is_empty() {
            return Ok((request, None));
        }

        let graph = Graph::as_found().await?;
        let scope = graph.scope(limits);
        let mut own = None;

        for (name, value) in &params {
            if name == "change" {
                let id: u64 = value.parse().unwrap_or_default();
                let Some(change) = Change::query()
                    .filter(Change::id.eq(id))
                    .filter(scope.history(&access).await?.rows())
                    .first()
                    .await?
                else {
                    return Err(laravel::abort(404));
                };
                // Taking back a change saves its item again, unless a deletion took it away...
                let item = change.entity().filter(|key| graph.row(*key).is_some());
                if !is_read && item.is_some() {
                    ensure_changeable(&scope, item, "restoration")?;
                }
            } else if !NOT_ITEMS.contains(&name.as_str()) {
                let item = item_of_param(&graph, name, value).await?;
                laravel::abort_unless(item.is_some_and(|key| scope.sees(key)), 404)?;
                if !is_read {
                    ensure_changeable(&scope, item, "item")?;
                }
                own = item.and_then(|key| graph.row(key).cloned());
            }
        }

        if !is_read && carries_input(&request) {
            request.load_input().await?;
            let input: HashMap<String, Value> = request.parse()?;
            let check = Check {
                scope: &scope,
                own: own.as_ref(),
            };
            check.input(&Value::Object(input.into_iter().collect()), "")?;
        }

        Ok((request, Some(Arc::clone(&graph))))
    })
}

/// Whether a body is input that names items, as JSON or a form. Any other body, such as a file that is
/// uploaded, is left for the handler to stream, and holds no input to read anyway. A route that only takes
/// files is never read here, whatever the body calls itself, because it has no limit for its size, and
/// its handler refuses whoever may not send there before it reads anything.
pub(super) fn carries_input(request: &Request) -> bool {
    let takes_files = request
        .current_route()
        .is_some_and(|route| FILE_BODIES.contains(&route.uri()));
    if takes_files {
        return false;
    }

    let kind = request.header("content-type").unwrap_or_default().to_ascii_lowercase();
    let kind = kind.split(';').next().unwrap_or_default().trim();

    matches!(
        kind,
        "application/json" | "application/x-www-form-urlencoded" | "multipart/form-data"
    ) || kind.ends_with("+json")
}

/// The item that a route parameter names. A parameter that this doesn't know names nothing, so that
/// a new kind of route is refused until someone decided it here.
async fn item_of_param(graph: &Graph, name: &str, value: &str) -> laravel::Result<Option<EntityKey>> {
    let Ok(id) = value.parse::<u64>() else {
        return Ok(None);
    };

    if name == "monitor" {
        return Ok(Monitor::find(id).await?.and_then(|monitor| graph.watched_by(&monitor)));
    }
    // A window for everything is no item, which someone with limits may not change...
    if name == "maintenance_window" {
        return Ok(MaintenanceWindow::find(id).await?.and_then(|window| window.target()));
    }

    Ok(EntityType::all()
        .find(|entity_type| entity_type.name() == name)
        .map(|entity_type| entity_type.key(id)))
}

pub fn ensure_changeable(scope: &Scope, item: Option<EntityKey>, field: &str) -> laravel::Result<()> {
    if !item.is_some_and(|key| scope.may_change(key)) {
        invalid!(field.to_owned() => lang::get!("This is used by another client too. Ask an admin to change it."));
    }

    Ok(())
}

/// Checks input that doesn't come in a request of its own, such as a row of a file, as a request's is
/// checked. `own` is the item that the input edits, as it is now.
pub fn check_input(scope: &Scope, own: Option<&Value>, input: &Value) -> laravel::Result<()> {
    Check { scope, own }.input(input, "")
}

/// Looks at every item that input names: by a foreign key or a list of them, as `{entity_type, id}`,
/// as `entity_type` with `ids`, or as the ids of `relations`. What is acted on (lists, `ids`,
/// `entities`, `items`, and where a link starts) has to be changeable, what is pointed at visible or
/// offered by name.
struct Check<'a> {
    scope: &'a Scope<'a>,
    /// The item that the route names, as it is now. Its own columns may keep pointing where they do.
    own: Option<&'a Value>,
}

impl Check<'_> {
    fn input(&self, input: &Value, path: &str) -> laravel::Result<()> {
        match input {
            Value::Array(values) => {
                for (index, value) in values.iter().enumerate() {
                    self.input(value, &format!("{path}{index}."))?;
                }
            }
            Value::Object(fields) => self.fields(fields, path)?,
            _ => {}
        }

        Ok(())
    }

    fn fields(&self, fields: &Map<String, Value>, path: &str) -> laravel::Result<()> {
        let entity_type = fields.get("entity_type").and_then(entity_type_of);
        let acts_on = ["entities.", "ids.", "items."]
            .iter()
            .any(|list| path.starts_with(list));

        if let (Some(entity_type), Some(id)) = (entity_type, fields.get("id")) {
            self.item(entity_type, id, acts_on, &format!("{path}id"))?;
        }

        for (name, value) in fields {
            let field = format!("{path}{name}");
            let is_unchanged = path.is_empty() && self.own.is_some_and(|row| id_of(&row[name]) == id_of(value));

            if name == "ids" {
                let Some(entity_type) = entity_type else {
                    invalid!(field.clone() => lang::get!("This item doesn't exist."));
                };
                for (index, id) in as_list(value).iter().enumerate() {
                    self.item(entity_type, id, true, &format!("{field}.{index}"))?;
                }
            } else if name == "relations" {
                for (index, id) in as_list(value).iter().enumerate() {
                    let field = format!("{field}.{index}");
                    let Some((from, to)) = id_of(id).and_then(|id| self.scope.link(id)) else {
                        invalid!(field.clone() => lang::get!("This item doesn't exist."));
                    };
                    self.item(from.entity_type, &json!(from.id), true, &field)?;
                    self.item(to.entity_type, &json!(to.id), false, &field)?;
                }
            } else if let Some(name) = name.strip_suffix("_ids") {
                let Some(entity_type) = type_of_id(&format!("{name}_id")) else {
                    invalid!(field.clone() => lang::get!("This item doesn't exist."));
                };
                for (index, id) in as_list(value).iter().enumerate() {
                    self.item(entity_type, id, true, &format!("{field}.{index}"))?;
                }
            } else if name.ends_with("_id") && !NOT_ITEM_IDS.contains(&name.as_str()) {
                match type_of_id(name) {
                    _ if is_unchanged => {}
                    Some(entity_type) => self.item(entity_type, value, false, &field)?,
                    None => invalid!(field.clone() => lang::get!("This item doesn't exist.")),
                }
            } else {
                self.input(value, &format!("{field}."))?;
            }
        }

        Ok(())
    }

    fn item(&self, entity_type: EntityType, id: &Value, acts_on: bool, field: &str) -> laravel::Result<()> {
        if matches!(id, Value::Null) || id.as_str() == Some("") {
            return Ok(());
        }
        let key = id_of(id).map(|id| entity_type.key(id));
        let is_named = key.is_some_and(|key| {
            if acts_on {
                self.scope.sees(key)
            } else {
                self.scope.may_point_at(key)
            }
        });

        if !is_named {
            invalid!(field.to_owned() => lang::get!("This item doesn't exist."));
        }
        if acts_on {
            ensure_changeable(self.scope, key, field)?;
        }

        Ok(())
    }
}

fn id_of(value: &Value) -> Option<u64> {
    match value {
        Value::String(text) => text.parse().ok(),
        value => value.as_u64(),
    }
}

fn as_list(value: &Value) -> Vec<Value> {
    match value {
        Value::Array(values) => values.clone(),
        value => vec![value.clone()],
    }
}

fn entity_type_of(value: &Value) -> Option<EntityType> {
    let name = value.as_str()?;

    EntityType::all().find(|entity_type| entity_type.name() == name)
}

/// The kind of item that a foreign key in input points at.
fn type_of_id(name: &str) -> Option<EntityType> {
    let extra = [
        ("project_id", EntityType::Project),
        ("compute_node_id", EntityType::ComputeNode),
        ("data_store_id", EntityType::DataStore),
        ("dns_record_id", EntityType::DnsRecord),
        ("workload_id", EntityType::Workload),
    ];

    EntityType::all()
        .flat_map(|parent| {
            parent
                .children()
                .into_iter()
                .map(move |child| (child.foreign_key, parent))
        })
        .chain(extra)
        .find(|(foreign_key, _)| *foreign_key == name)
        .map(|(_, entity_type)| entity_type)
}

fn is_under(uri: &str, page: &str) -> bool {
    uri.strip_prefix(page)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Lets a route with a `{backup_destination}` through only for someone who may do this with that
/// storage, such as `authorize_storage(StorageAbility::View)` for browsing it. A storage that someone
/// may not use answers like one that doesn't exist.
#[middleware]
pub async fn authorize_storage(
    auth: Auth<User>,
    request: Request,
    next: Next,
    ability: StorageAbility,
) -> laravel::Result<Response> {
    let user = auth.user().await?.ok_or_else(|| laravel::abort(403))?;
    let id = request
        .current_route()
        .and_then(|route| route.param("backup_destination")?.parse::<u64>().ok());
    let access = Clearance::of(&user).await?;
    let is_allowed = id.is_some_and(|id| match ability {
        StorageAbility::View => access.may_view_storage(id),
        StorageAbility::Manage => access.may_manage_storage(id),
    });

    laravel::abort_unless(is_allowed, 404)?;

    Ok(next.run(request).await)
}
