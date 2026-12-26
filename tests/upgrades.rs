use app::actions::relate;
use app::graph::{Graph, ProblemCode};
use app::models::{Certificate, Client, EntityType, Hop, HopCategory, HopListener, Ip, Network, Project, RelationType};
use laravel::db::{self, col, values};
use laravel::model::create;
use laravel::testing::prelude::*;

/// A database of its own next to the one of the other tests, which an older schema can't be built in.
fn on_own_database(name: &str) -> Application {
    let url = std::env::var("DATABASE_URL").unwrap_or_default();
    let database = match url.rsplit_once('/') {
        Some((server, _)) if !url.starts_with("sqlite") => format!("{server}/layer8_upgrade_{name}"),
        _ => {
            let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("upgrade-{name}.sqlite"));
            format!("sqlite://{}?mode=rwc", file.to_string_lossy().replace('\\', "/"))
        }
    };

    app::testing::configure_on(&database).create()
}

fn app_for_addresses() -> Application {
    on_own_database("addresses")
}

fn app_for_certificates() -> Application {
    on_own_database("certificates")
}

async fn forget(migration: &str) -> laravel::Result<()> {
    db::table("migrations")
        .filter(col("migration").eq(migration))
        .delete()
        .await?;

    Ok(())
}

async fn upgrade_twice(app: &Application, migration: &str) -> laravel::Result<()> {
    for _ in 0..2 {
        forget(migration).await?;
        app.command("migrate").await.assert_successful();
    }

    Ok(())
}

async fn network(client: &str) -> laravel::Result<(Network, Project)> {
    let client = create!(Client { name: client }).await?;
    let project = create!(Project::factory() { client: &client }).await?;
    let network = create!(Network {
        name: format!("LAN {}", client.name),
        cidr: "10.0.0.0/24"
    })
    .await?;
    relate(&network, RelationType::BelongsToProject, &project).await?;

    Ok((network, project))
}

async fn scope_of(id: u64) -> laravel::Result<Option<(u64, Option<u64>)>> {
    db::table("ips")
        .select(["network_scope", "client_scope"])
        .filter(col("id").eq(id))
        .first()
        .await
}

#[laravel::test(app = app_for_addresses)]
async fn addresses_from_before_keep_their_ids_and_links(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let ((first, own), (second, theirs)) = (network("A").await?, network("B").await?);
    let connection = db::default_connection()?;
    connection
        .schema()
        .alter("ips", |table| {
            table.drop_unique(["address", "network_scope", "client_scope"])
        })
        .await?;
    for column in ["network_scope", "client_scope"] {
        connection
            .schema()
            .alter("ips", |table| {
                table.drop_column(column);
            })
            .await?;
    }
    connection
        .schema()
        .alter("ips", |table| {
            table.unique(["address"]);
        })
        .await?;

    for (id, address, network_id) in [
        (101, "10.0.0.5", Some(first.id)),
        (102, "203.0.113.5", Some(first.id)),
        (103, "10.0.0.9", None),
        (104, "10.0.0.10", None),
    ] {
        db::table("ips")
            .insert(values! { id: id, slug: address, address: address, network_id: network_id })
            .await?;
    }
    db::table("relations")
        .insert(values! { rel_type: "belongs_to_project", from_type: "ip", from_id: 103, to_type: "project", to_id: own.id })
        .await?;
    let hop = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy
    })
    .await?;
    db::table("hop_listeners")
        .insert(values! { id: 201, slug: "proxy-443", hop_id: hop.id, ip_id: 101, port: 443 })
        .await?;

    upgrade_twice(&app, "2026_12_26_150000_scope_addresses_by_network").await?;

    assert_eq!(scope_of(101).await?, Some((first.id, Some(0))));
    assert_eq!(scope_of(102).await?, Some((0, Some(0))));
    assert_eq!(scope_of(103).await?, Some((0, Some(own.client_id))));
    assert_eq!(scope_of(104).await?, Some((0, Some(0))));
    app.assert_database_has("hop_listeners", json!({ "id": 201, "ip_id": 101 }))
        .await;

    let other = create!(Ip {
        address: "10.0.0.5",
        network: &second
    })
    .await?;
    assert_eq!(other.network_scope, second.id);
    let again = create!(Ip {
        address: "203.0.113.5",
        network: &second
    })
    .await?;
    assert_eq!(scope_of(again.id).await?, Some((0, None)));
    let elsewhere = create!(Ip { address: "10.0.0.9" }).await?;
    relate(&elsewhere, RelationType::BelongsToProject, &theirs).await?;
    assert_eq!(scope_of(elsewhere.id).await?, Some((0, Some(theirs.client_id))));
    assert_eq!(Graph::load().await?.label(EntityType::Ip.key(101)), "10.0.0.5 (LAN A)");

    Ok(())
}

#[laravel::test(app = app_for_certificates)]
async fn certificates_from_before_keep_their_rows(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let ip = create!(Ip { address: "192.0.2.10" }).await?;
    let hop = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy
    })
    .await?;
    let listener = create!(HopListener {
        hop: &hop,
        ip: &ip,
        port: 443u16
    })
    .await?;
    let certificate = create!(Certificate {
        listener: &listener,
        hostnames: "shop.example.com",
        issuer: "Sectigo"
    })
    .await?;
    db::default_connection()?
        .schema()
        .alter("certificates", |table| {
            table.drop_column("expires_at");
        })
        .await?;
    db::table("certificates")
        .insert(values! { slug: "old", listener_id: listener.id, hostnames: "old.example.com" })
        .await?;

    upgrade_twice(&app, "2026_12_26_150001_add_expiry_to_certificates").await?;

    app.assert_database_has(
        "certificates",
        json!({ "id": certificate.id, "issuer": "Sectigo", "expires_at": null }),
    )
    .await;
    app.assert_database_has("certificates", json!({ "slug": "old", "hostnames": "old.example.com" }))
        .await;
    let graph = Graph::load().await?;
    assert!(
        graph
            .problems(&graph.paths())
            .iter()
            .all(|problem| problem.code != ProblemCode::CertificateRenewalDue)
    );

    Ok(())
}
