//! Records the rules of a router's firewall as policies on it.

use laravel::model::{create, update};
use serde_json::json;

use crate::graph::Fix;
use crate::models::{EntityKey, EntityType, Lifecycle, LinkedAccount, Policy, PolicyAttachment};

pub(super) async fn add_rule(
    hop_id: u64,
    reference: &str,
    name: &str,
    notes: &str,
    account: &LinkedAccount,
) -> laravel::Result<EntityKey> {
    let policy = create!(Policy {
        name,
        category: "firewall",
        notes,
        attributes: json!({ "discovered": true, "account_id": account.id, "rule_id": reference }),
    })
    .await?;
    create!(PolicyAttachment {
        policy: &policy,
        target_type: EntityType::Hop,
        target_id: hop_id,
    })
    .await?;

    Ok((&policy).into())
}

pub(super) async fn change_policy(id: u64, fix: &Fix) -> laravel::Result<()> {
    let mut policy = Policy::find_or_fail(id).await?;

    match fix {
        Fix::SetFirewallRule { name, notes } => update!(policy { name, notes }).await,
        Fix::Decommission => {
            update!(policy {
                lifecycle: Lifecycle::Decommissioned
            })
            .await
        }
        _ => Ok(()),
    }
}
