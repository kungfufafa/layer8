//! Adds the load balancers of a cloud.

use laravel::model::create;
use serde_json::json;

use crate::models::{EntityKey, Hop, HopCategory, LinkedAccount};

/// It passes requests on to servers that it doesn't run on, the way that a router does.
pub(super) async fn add_balancer(id: &str, name: &str, account: &LinkedAccount) -> laravel::Result<EntityKey> {
    let hop = create!(Hop {
        name,
        category: HopCategory::Forwarding,
        kind: "load_balancer",
        managed_by: account.source.name().to_lowercase(),
        attributes: json!({ "account_id": account.id, "load_balancer_id": id }),
    })
    .await?;

    Ok((&hop).into())
}
