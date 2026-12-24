use laravel::prelude::*;

use crate::http::handlers::topology::Filters;
use crate::topology::View;

pub async fn show(Query(filters): Query<Filters>) -> laravel::Result<Json<View>> {
    Ok(Json(filters.view().await?))
}
