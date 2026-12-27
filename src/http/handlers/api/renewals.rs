use laravel::prelude::*;

use crate::http::handlers::api::{self, ClientFilter};
use crate::http::handlers::renewals::Renewals;

pub async fn index(Query(filter): Query<ClientFilter>) -> laravel::Result<Json<Renewals>> {
    let graph = api::graph(filter.client.as_deref()).await?;

    Ok(Json(Renewals::of(&graph)))
}
