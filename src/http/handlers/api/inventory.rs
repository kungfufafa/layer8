use laravel::lang;
use laravel::pagination::Paginator;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::http::handlers::api::{self, Params};
use crate::models::EntityKey;

pub async fn index(request: Request) -> laravel::Result<Json<Value>> {
    let params = Params::of(&request, &["kind", "client", "per_page", "page"])?;
    let kind = params.get("kind").map(api::kind_named).transpose()?;
    let per_page = match params.get("per_page").map(str::parse::<u64>) {
        None => 100,
        Some(Ok(per_page @ 1..=1000)) => per_page,
        Some(_) => invalid!(per_page => lang::get!("Choose from 1 to 1000 items a page.")),
    };
    let page = match params.get("page").map(str::parse::<u64>) {
        None => 1,
        Some(Ok(page @ 1..)) => page,
        Some(_) => invalid!(page => lang::get!("Pages start at 1.")),
    };
    let graph = api::graph(params.get("client")).await?;
    let keys: Vec<EntityKey> = graph
        .keys()
        .filter(|key| kind.is_none_or(|kind| key.entity_type == kind))
        .collect();

    let skipped = usize::try_from((page - 1).saturating_mul(per_page)).unwrap_or(usize::MAX);
    let items: Vec<Value> = keys
        .iter()
        .skip(skipped)
        .take(per_page as usize)
        .map(|key| api::item(&graph, *key))
        .collect();
    let paginator = Paginator::<Value>::new(Vec::new(), keys.len() as u64, per_page, page).with_query_string();

    Ok(Json(json!({
        "data": items,
        "total": keys.len(),
        "per_page": per_page,
        "current_page": page,
        "last_page": paginator.last_page(),
        "next_page_url": paginator.next_page_url(),
    })))
}
