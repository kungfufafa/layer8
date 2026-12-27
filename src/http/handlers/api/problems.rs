use laravel::prelude::*;
use serde_json::{Value, json};

use crate::graph::admin_problems;
use crate::http::handlers::api::{self, ClientFilter};
use crate::models::{Clearance, Role};

/// What Masalah shows: the problems of items, the outages, and for an admin what is wrong with the
/// installation itself.
pub async fn index(Query(filter): Query<ClientFilter>) -> laravel::Result<Json<Value>> {
    let graph = api::graph(filter.client.as_deref()).await?;
    let installation = match Clearance::current()?.role {
        Role::Admin => admin_problems(&graph).await?,
        Role::Editor | Role::Viewer => Vec::new(),
    };

    Ok(Json(json!({
        "problems": graph.problems(&graph.paths()),
        "interruptions": graph.interruptions(),
        "installation": installation,
    })))
}
