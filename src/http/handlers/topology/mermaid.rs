use laravel::http::Download;
use laravel::prelude::*;

use crate::http::handlers::topology::Filters;
use crate::topology::to_mermaid;

pub async fn show(Query(filters): Query<Filters>) -> laravel::Result<Download> {
    let view = filters.view().await?;

    Ok(Download::new("topologi.mmd", to_mermaid(&view.model)))
}
