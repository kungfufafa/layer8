//! Which clients someone sees, enforced for every route: whole-installation pages are closed to
//! someone with limits, and an item outside their access answers like one that doesn't exist, whether
//! the route or the input names it.

use std::collections::HashMap;
use std::pin::Pin;

use laravel::auth::Auth;
use laravel::http::{Method, Next, middleware};
use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::Value;

use crate::graph::{Graph, Scope};
use crate::models::{Access, EntityKey, EntityType, Monitor, StorageAbility, User};

/// What only makes sense for the whole installation, or acts on all of it.
const CLOSED: [&str; 8] = [
    "/syncs",
    "/applied-differences",
    "/ignored-differences",
    "/kept-records",
    "/evaluations",
    "/findings",
    "/settings",
    "/changes/{change}/restoration",
];

/// What makes something that belongs to no project, or checks every domain at once.
const CLOSED_TO_ADD: [&str; 3] = ["/mail-checks", "/zone-checks", "/monitors"];

/// Route parameters that aren't items, and are left to the handler or `authorize_storage`.
const NOT_ITEMS: [&str; 5] = ["conversation", "template", "token", "fallback", "backup_destination"];

/// Input that names something besides an item, which everyone may name.
const NOT_ITEM_IDS: [&str; 1] = ["ai_connection_id"];

#[middleware]
pub async fn authorize_access(auth: Auth<User>, request: Request, next: Next) -> laravel::Result<Response> {
    let request = within_access(auth, request).await?;

    Ok(next.run(request).await)
}

/// Gives the request back when it stays within the person's access. Boxed, so that the checks don't
/// sit on the stack under every later middleware and handler.
fn within_access(
    auth: Auth<User>,
    mut request: Request,
) -> Pin<Box<dyn Future<Output = laravel::Result<Request>> + Send>> {
    Box::pin(async move {
        let Some(user) = auth.user().await? else {
            return Ok(request);
        };
        let access = Access::of(&user).await?;
        access.remember();
        let Some(limits) = &access.limits else {
            return Ok(request);
        };

        let uri = request
            .current_route()
            .map(|route| route.uri().to_owned())
            .unwrap_or_default();
        let is_read = matches!(*request.method(), Method::GET | Method::HEAD);
        let is_closed = CLOSED.iter().any(|page| is_under(&uri, page))
            || *request.method() == Method::POST && CLOSED_TO_ADD.contains(&uri.as_str());
        laravel::abort_if(is_closed, 403)?;

        let params: Vec<(String, String)> = request
            .current_route()
            .map(|route| route.params().to_vec())
            .unwrap_or_default();
        if is_read && params.is_empty() {
            return Ok(request);
        }

        let graph = Graph::load().await?;
        let scope = graph.scope(limits);

        for (name, value) in &params {
            if !NOT_ITEMS.contains(&name.as_str()) {
                let item = item_of_param(name, value).await?;
                let is_allowed = item.is_some_and(|key| {
                    if is_read {
                        scope.sees(key)
                    } else {
                        scope.may_change(key)
                    }
                });
                laravel::abort_unless(is_allowed, 404)?;
            }
        }

        if !is_read {
            request.load_input().await?;
            let input: HashMap<String, Value> = request.parse()?;
            check_input(&scope, &Value::Object(input.into_iter().collect()), "")?;
        }

        Ok(request)
    })
}

/// The item that a route parameter names. A parameter that this doesn't know names nothing, so that
/// a new kind of route is refused until someone decided it here.
async fn item_of_param(name: &str, value: &str) -> laravel::Result<Option<EntityKey>> {
    let Ok(id) = value.parse::<u64>() else {
        return Ok(None);
    };

    if name == "monitor" {
        return Ok(Monitor::find(id).await?.and_then(|monitor| monitor.entity()));
    }

    Ok(EntityType::all()
        .find(|entity_type| entity_type.name() == name)
        .map(|entity_type| entity_type.key(id)))
}

/// Looks at every item that input names: by a foreign key, as `{entity_type, id}`, or as `entity_type`
/// with `ids`. What is acted on (`ids` and `entities`) has to be changeable, what is pointed at visible.
fn check_input(scope: &Scope, input: &Value, path: &str) -> laravel::Result<()> {
    match input {
        Value::Array(values) => {
            for (index, value) in values.iter().enumerate() {
                check_input(scope, value, &format!("{path}{index}."))?;
            }
        }
        Value::Object(fields) => {
            let entity_type = fields.get("entity_type").and_then(entity_type_of);
            let acts_on = path.starts_with("entities.") || path.starts_with("ids.");

            if let (Some(entity_type), Some(id)) = (entity_type, fields.get("id")) {
                check_item(scope, entity_type, id, acts_on, &format!("{path}id"))?;
            }
            if let (Some(entity_type), Some(Value::Array(ids))) = (entity_type, fields.get("ids")) {
                for (index, id) in ids.iter().enumerate() {
                    check_item(scope, entity_type, id, true, &format!("{path}ids.{index}"))?;
                }
            }

            for (name, value) in fields {
                let field = format!("{path}{name}");

                if name.ends_with("_id") && !NOT_ITEM_IDS.contains(&name.as_str()) {
                    match type_of_id(name) {
                        Some(entity_type) => check_item(scope, entity_type, value, false, &field)?,
                        None => invalid!(field => lang::get!("This item doesn't exist.")),
                    }
                } else if name != "ids" {
                    check_input(scope, value, &format!("{field}."))?;
                }
            }
        }
        _ => {}
    }

    Ok(())
}

fn check_item(scope: &Scope, entity_type: EntityType, id: &Value, acts_on: bool, field: &str) -> laravel::Result<()> {
    let id = match id {
        Value::Null => return Ok(()),
        Value::String(text) if text.is_empty() => return Ok(()),
        Value::String(text) => text.parse().ok(),
        value => value.as_u64(),
    };
    let is_allowed = id.is_some_and(|id| {
        let key = entity_type.key(id);
        if acts_on {
            scope.may_change(key)
        } else {
            scope.sees(key)
        }
    });

    if !is_allowed {
        invalid!(field.to_owned() => lang::get!("This item doesn't exist."));
    }

    Ok(())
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
    let access = Access::of(&user).await?;
    let is_allowed = id.is_some_and(|id| match ability {
        StorageAbility::View => access.may_view_storage(id),
        StorageAbility::Manage => access.may_manage_storage(id),
    });

    laravel::abort_unless(is_allowed, 404)?;

    Ok(next.run(request).await)
}
