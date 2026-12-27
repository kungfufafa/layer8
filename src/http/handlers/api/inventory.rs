use laravel::pagination::{self, Paginator};
use laravel::prelude::*;
use serde_json::Value;

use crate::http::handlers::api;
use crate::models::EntityKey;

#[laravel::query]
pub struct Filters {
    kind: Option<String>,
    client: Option<String>,
    #[default = 100]
    #[validate(min_value(1), max_value(1000))]
    per_page: u64,
}

pub async fn index(Query(filters): Query<Filters>) -> laravel::Result<Json<Paginator<Value>>> {
    let kind = filters.kind.as_deref().map(api::kind_named).transpose()?;
    let graph = api::graph(filters.client.as_deref()).await?;
    let keys: Vec<EntityKey> = graph
        .keys()
        .filter(|key| kind.is_none_or(|kind| key.entity_type == kind))
        .collect();

    let page = pagination::current_page();
    let items = keys
        .iter()
        .skip(((page - 1) * filters.per_page) as usize)
        .take(filters.per_page as usize)
        .map(|key| api::item(&graph, *key))
        .collect();

    Ok(Json(
        Paginator::new(items, keys.len() as u64, filters.per_page, page).with_query_string(),
    ))
}
