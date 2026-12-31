use app::models::{
    AiConnection, AiProvider, BackupDestination, BillingCycle, ComputeCategory, ComputeNode, DestinationKind,
    Heartbeat, LinkedAccount, Monitor, Process, ServerConnection, ServiceKind, Subdomain, Subscription, SyncFailure,
    User,
};
use app::seeders;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};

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
async fn what_keeps_layer8_from_staying_up_to_date_is_on_both_pages(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    app.travel_to("2026-12-25T03:00:00Z".parse::<Timestamp>()?);
    create!(LinkedAccount::factory() {
        name: "Cloudflare kantor",
        synced_at: (laravel::now() - 5.days()).timestamp(),
        failure: SyncFailure::Unauthorized
    })
    .await?;
    create!(LinkedAccount::factory() {
        synced_at: laravel::now().timestamp()
    })
    .await?;
    for _ in 0..4 {
        Heartbeat::record(Process::Web).await?;
        Heartbeat::record(Process::Worker).await?;
        app.travel(2.minutes());
    }

    for page in ["/", "/problems"] {
        app.get(page)
            .acting_as(&user)
            .await
            .assert_ok()
            .assert_inertia()
            .has_count("interruptions", 2)
            .equals(
                "interruptions.0",
                json!({ "kind": "process", "process": "scheduler", "since": null }),
            )
            .equals("interruptions.1.kind", "account")
            .equals("interruptions.1.name", "Cloudflare kantor")
            .equals("interruptions.1.failure", "unauthorized")
            .equals("interruptions.1.since", "2026-12-20T03:00:00Z");
    }

    // A source that was read a moment ago doesn't hide an old one...
    app.get("/")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("sync.checked_at", "2026-12-20T03:00:00Z");

    Ok(())
}

#[laravel::test]
async fn only_admins_see_on_the_home_page_what_is_wrong_with_storages(app: Application) -> laravel::Result<()> {
    let at = |time: &str| time.parse::<Timestamp>().expect("a time");
    create!(BackupDestination {
        name: "NAS kantor",
        kind: DestinationKind::Sftp,
        config: "",
        checked_at: at("2026-12-26T05:00:00Z"),
        failure: "connection refused",
        failing_since: at("2026-12-26T02:00:00Z"),
    })
    .await?;
    create!(BackupDestination {
        name: "R2",
        kind: DestinationKind::S3,
        config: "",
        checked_at: at("2026-12-26T05:00:00Z"),
        used_bytes: 950,
        free_bytes: 50,
        total_bytes: 1000,
        usage_read_at: at("2026-12-26T05:00:00Z"),
    })
    .await?;

    let admin = User::factory().create().await?;
    app.get("/")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("admin_problems", 2)
        .equals("admin_problems.0.code", "storage_unreachable")
        .equals("admin_problems.0.label", "NAS kantor")
        .equals("admin_problems.1.code", "storage_nearly_full")
        .equals("admin_problems.1.label", "R2");

    for user in [
        User::factory().editor().create().await?,
        User::factory().viewer().create().await?,
    ] {
        app.get("/")
            .acting_as(&user)
            .await
            .assert_inertia()
            .has_count("admin_problems", 0);
    }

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
        .has_count("problems", 11)
        .has_count("renewals", 5)
        .equals("renewals.0.label", "VPS 4 GB")
        .equals("renewals.0.days_left", 5)
        .equals("renewals.0.is_due", false)
        .equals("renewals.1.label", "Domain example.net")
        .equals("renewals.1.days_left", 21)
        .equals("renewals.1.is_due", true)
        .equals("monitors.0.entity.entity_type", "subdomain")
        .equals("monitors.0.status", "pending")
        .has_count("backed_up", 0);

    Ok(())
}

#[laravel::test]
async fn the_home_page_shows_what_runs_out_within_a_year(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    for (name, days, auto_renew, billing_cycle) in [
        ("Lewat", -3, None, BillingCycle::Yearly),
        ("Otomatis", 4, Some(true), BillingCycle::Monthly),
        ("Setahun lagi", 365, Some(false), BillingCycle::Yearly),
        ("Lebih dari setahun", 366, Some(false), BillingCycle::Yearly),
        ("Sesuai pemakaian", 10, None, BillingCycle::UsageBased),
    ] {
        create!(Subscription {
            service_kind: ServiceKind::Vps,
            plan_name: name,
            billing_cycle,
            expires_on: laravel::now().date().checked_add(days.days())?,
            auto_renew,
        })
        .await?;
    }

    app.get("/")
        .acting_as(&user)
        .await
        .assert_inertia()
        .has_count("renewals", 3)
        .equals("renewals.0.label", "Lewat")
        .equals("renewals.0.days_left", -3)
        .equals("renewals.0.is_due", true)
        .equals("renewals.1.label", "Otomatis")
        .equals("renewals.1.is_due", false)
        .equals("renewals.2.label", "Setahun lagi")
        .equals("renewals.2.days_left", 365)
        .equals("renewals.2.is_due", false);

    Ok(())
}
