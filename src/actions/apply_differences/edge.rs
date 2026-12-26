//! Adds what runs at a provider itself, instead of on a server.

use laravel::model::{create, update};
use serde_json::json;

use crate::actions::apply_differences::{deployment_for, provider_for};
use crate::actions::{Maker, relate_from};
use crate::models::{
    ComputeCategory, ComputeNode, EntityKey, FieldMeta, FieldState, Hop, HopCategory, HopListener, HopRule, Lifecycle,
    LinkedAccount, RelationType, TlsMode, Workload,
};
use crate::sources::ObservedProgram;

pub(super) async fn add_platform(name: &str, account: &LinkedAccount) -> laravel::Result<EntityKey> {
    let platform = create!(ComputeNode {
        name,
        category: ComputeCategory::ManagedPlatform,
        kind: "paas",
        provider_id: provider_for(account).await?.id,
    })
    .await?;
    // Most of it is free, and what isn't belongs to the account rather than to this...
    FieldMeta::mark(&platform, "general", "covers", FieldState::NotApplicable).await?;

    Ok((&platform).into())
}

pub(super) async fn add_edge(name: &str, account: &LinkedAccount) -> laravel::Result<EntityKey> {
    let hop = create!(Hop {
        name,
        category: HopCategory::Proxy,
        kind: "cdn",
        tls_mode: TlsMode::Terminate,
        managed_by: account.source.name().to_lowercase(),
        attributes: json!({ "provider_id": provider_for(account).await?.id }),
    })
    .await?;
    create!(HopListener {
        hop: &hop,
        port: 443,
        protocol: "tcp",
    })
    .await?;

    Ok((&hop).into())
}

pub(super) async fn add_tunnel(id: &str, name: &str, account: &LinkedAccount) -> laravel::Result<EntityKey> {
    let hop = create!(Hop {
        name,
        category: HopCategory::Proxy,
        kind: "tunnel",
        managed_by: account.source.name().to_lowercase(),
        attributes: json!({ "provider_id": provider_for(account).await?.id, "tunnel_id": id }),
    })
    .await?;
    create!(HopListener {
        hop: &hop,
        protocol: "tcp",
    })
    .await?;
    // HTTPS ends at the edge, before the requests get into the tunnel...
    FieldMeta::mark(&hop, "general", "tls_mode", FieldState::NotApplicable).await?;

    Ok((&hop).into())
}

pub(super) async fn add_program(
    platform_id: u64,
    app: &str,
    environment_id: Option<u64>,
    program: &ObservedProgram,
    maker: Maker<'_>,
) -> laravel::Result<EntityKey> {
    let platform = ComputeNode::find_or_fail(platform_id).await?;
    let deployment = deployment_for(app, None, environment_id).await?;
    let workload = create!(Workload {
        deployment: &deployment,
        role: &program.role,
        runtime_category: "runtime",
        runtime_kind: program.kind.runtime(),
        attributes: json!({ "discovered": true, "program": program.name }),
    })
    .await?;
    relate_from(maker, &workload, RelationType::RunsOn, &platform).await?;

    Ok((&workload).into())
}

/// A tunnel or load balancer that was deleted takes its rules along, which nothing else would tell.
pub(super) async fn retire_rules(tunnel: &Hop) -> laravel::Result<()> {
    let listeners = HopListener::query()
        .filter(HopListener::hop_id.eq(tunnel.id))
        .get()
        .await?;

    for mut listener in listeners {
        retire_rules_of(&listener).await?;
        update!(listener {
            lifecycle: Lifecycle::Decommissioned
        })
        .await?;
    }

    Ok(())
}

pub(super) async fn retire_rules_of(listener: &HopListener) -> laravel::Result<()> {
    let rules = HopRule::query()
        .filter(HopRule::listener_id.eq(listener.id))
        .get()
        .await?;

    for mut rule in rules {
        update!(rule {
            lifecycle: Lifecycle::Decommissioned
        })
        .await?;
    }

    Ok(())
}
