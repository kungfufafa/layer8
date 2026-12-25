use app::models::{
    AiConnection, AiProvider, ComputeCategory, ComputeNode, LinkedAccount, Monitor, ServerConnection, Subdomain,
    SyncFailure, User,
};
use app::seeders;
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn a_fresh_install_starts_with_everything_left_to_set_up(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.get("/")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Home")
        .has_count("problems", 0)
        .has_count("monitors", 0)
        .has_count("renewals", 0)
        .equals("sync.sources", 0)
        .equals(
            "setup",
            json!({
                "account": false,
                "server": false,
                "telegram": false,
                "storage": false,
                "backup": false,
                "ai": false,
            }),
        );

    Ok(())
}

#[laravel::test]
async fn what_is_connected_counts_as_set_up(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let server = create!(ComputeNode {
        category: ComputeCategory::Host,
        name: "vps-1"
    })
    .await?;

    create!(LinkedAccount::factory() {
        synced_at: laravel::now().timestamp()
    })
    .await?;
    create!(ServerConnection {
        compute_node_id: server.id,
        host: "192.0.2.10",
        port: 22,
        username: "root",
        failure: SyncFailure::Unreachable,
    })
    .await?;
    create!(AiConnection {
        name: "AI kantor",
        provider: AiProvider::Anthropic,
        model: "claude-opus-5-6",
        api_key: laravel::crypt::encrypt_string("right-key")?,
    })
    .await?;

    app.get("/")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("setup.account", true)
        .equals("setup.server", true)
        .equals("setup.ai", true)
        .equals("setup.telegram", false)
        .equals("setup.backup", false)
        .equals("sync.sources", 2)
        .equals("sync.failures", 1);

    Ok(())
}

#[laravel::test]
async fn the_home_page_sums_up_the_inventory(app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;
    let user = User::factory().create().await?;
    let subdomain = Subdomain::query().first_or_fail().await?;
    create!(Monitor {
        subdomain_id: subdomain.id
    })
    .await?;

    app.get("/")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("problems", 10)
        .has_count("renewals", 1)
        .equals("renewals.0.label", "Domain example.net")
        .equals("renewals.0.days_left", 21)
        .equals("monitors.0.entity.entity_type", "subdomain")
        .equals("monitors.0.status", "pending")
        .has_count("backed_up", 0);

    Ok(())
}
