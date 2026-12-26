use app::actions::{delete_entity, relate, restore_entity};
use app::graph::{Graph, ProblemCode, StepNote};
use app::models::{
    App, Change, Client, ComputeCategory, ComputeNode, Deployment, DnsRecord, EntityType, Hop, HopCategory,
    HopListener, HopRule, Ip, Network, Project, RelationType, Subdomain, User, Workload,
};
use app::topology::build_topology;
use laravel::db::{self, col, values};
use laravel::model::{create, update};
use laravel::testing::prelude::*;

struct Place {
    network: Network,
    project: Project,
}

async fn place(name: &str) -> laravel::Result<Place> {
    let client = create!(Client { name }).await?;
    let project = create!(Project::factory() { client: &client }).await?;
    let network = create!(Network {
        name: format!("LAN {name}"),
        cidr: "10.0.0.0/24"
    })
    .await?;
    relate(&network, RelationType::BelongsToProject, &project).await?;

    Ok(Place { network, project })
}

fn ip(address: &str, network: Option<&Network>) -> serde_json::Value {
    json!({
        "address": address,
        "network_id": network.map(|network| network.id),
        "details": { "lifecycle": "active" },
    })
}

async fn website(host: &str, place: &Place, ip: &Ip) -> laravel::Result<(Subdomain, ComputeNode)> {
    let server = create!(ComputeNode {
        name: format!("server {host}"),
        category: ComputeCategory::Host
    })
    .await?;
    let hop = create!(Hop {
        name: format!("proxy {host}"),
        category: HopCategory::Proxy
    })
    .await?;
    relate(&hop, RelationType::RunsOn, &server).await?;
    let listener = create!(HopListener {
        hop: &hop,
        ip,
        port: 443u16
    })
    .await?;
    let app = create!(App { service_name: host }).await?;
    let deployment = create!(Deployment::factory() { app: &app }).await?;
    let workload = create!(Workload {
        deployment: &deployment,
        role: "web",
        listen_port: 8080u16
    })
    .await?;
    relate(&workload, RelationType::RunsOn, &server).await?;
    create!(HopRule {
        listener: &listener,
        match_host: host,
        target_workload: &workload,
        target_port: 8080u16
    })
    .await?;
    let subdomain = create!(Subdomain::factory() { hostname: host }).await?;
    relate(&subdomain, RelationType::BelongsToProject, &place.project).await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: &ip.address
    })
    .await?;

    Ok((subdomain, server))
}

#[laravel::test]
async fn two_clients_can_use_the_same_private_address(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);

    for (input, errors) in [
        (ip("10.0.0.5", Some(&first.network)), vec![]),
        (ip("10.0.0.5", Some(&second.network)), vec![]),
        (ip("10.0.0.5", Some(&first.network)), vec!["address"]),
        (ip("10.0.0.5", None), vec![]),
        (ip("10.0.0.5", None), vec!["address"]),
        (ip("203.0.113.5", Some(&first.network)), vec![]),
        (ip("203.0.113.5", Some(&second.network)), vec!["address"]),
        (ip("203.0.113.5", None), vec!["address"]),
    ] {
        let response = app.post("/ips").acting_as(&user).json(input.clone()).await;

        if errors.is_empty() {
            response.assert_valid(&[]);
        } else {
            response.assert_invalid(&errors);
        }
    }

    assert_eq!(Ip::query().filter(Ip::address.eq("10.0.0.5")).count().await?, 3);

    let mut moved = Ip::query()
        .filter(Ip::address.eq("10.0.0.5") & Ip::network_id.is_null())
        .first_or_fail()
        .await?;
    app.put(format!("/ips/{}", moved.id))
        .acting_as(&user)
        .json(ip("10.0.0.5", Some(&second.network)))
        .await
        .assert_invalid(&["address"]);

    assert!(
        update!(moved {
            network_id: second.network.id
        })
        .await
        .is_err()
    );

    Ok(())
}

#[laravel::test]
async fn each_client_reaches_its_own_server_at_the_same_address(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);
    let ip_a = create!(Ip {
        address: "10.0.0.5",
        network: &first.network
    })
    .await?;
    let ip_b = create!(Ip {
        address: "10.0.0.5",
        network: &second.network
    })
    .await?;
    let (site_a, server_a) = website("app.a.example", &first, &ip_a).await?;
    let (site_b, server_b) = website("app.b.example", &second, &ip_b).await?;

    let graph = Graph::load().await?;
    let paths = graph.paths();
    let path_of = |subdomain: &Subdomain| paths.iter().find(|path| path.subdomain_id == subdomain.id);

    assert_eq!(
        path_of(&site_a).map(|path| path.servers.clone()),
        Some(vec![server_a.id])
    );
    assert_eq!(
        path_of(&site_b).map(|path| path.servers.clone()),
        Some(vec![server_b.id])
    );
    assert_eq!(graph.label((&ip_a).into()), "10.0.0.5 (LAN A)");
    assert_eq!(graph.label((&ip_b).into()), "10.0.0.5 (LAN B)");
    assert!(
        graph
            .problems(&paths)
            .iter()
            .all(|problem| problem.code != ProblemCode::DnsDangling)
    );

    let map = build_topology(&graph, &paths, &graph.problems(&paths), None);
    let title = |id: &str| map.item(id).map_or(id.to_owned(), |item| item.title.clone());
    let lines: Vec<String> = map
        .edges
        .iter()
        .filter(|edge| edge.is_request())
        .map(|edge| format!("{} -> {}", title(&edge.source), title(&edge.target)))
        .filter(|line| line.contains("10.0.0.5"))
        .collect();
    assert_eq!(
        lines,
        [
            "app.a.example -> 10.0.0.5 (LAN A)",
            "app.b.example -> 10.0.0.5 (LAN B)",
            "10.0.0.5 (LAN A) -> proxy app.a.example",
            "10.0.0.5 (LAN B) -> proxy app.b.example",
        ]
    );

    for page in ["/topology", "/ips", "/subdomains", "/problems"] {
        app.get(page).acting_as(&user).await.assert_ok();
    }

    // Nothing tells which of the two a hostname of nobody in particular means...
    let unknown = create!(Subdomain::factory() { hostname: "app.c.example" }).await?;
    create!(DnsRecord {
        subdomain: &unknown,
        record_type: "A",
        target: "10.0.0.5"
    })
    .await?;

    let graph = Graph::load().await?;
    let paths = graph.paths();
    let path = paths.iter().find(|path| path.subdomain_id == unknown.id);
    assert!(path.is_some_and(|path| path.has(StepNote::IpUnclear) && path.servers.is_empty()));
    let dangling: Vec<_> = graph
        .problems(&paths)
        .into_iter()
        .filter(|problem| problem.code == ProblemCode::DnsDangling)
        .map(|problem| problem.values["reason"].clone())
        .collect();
    assert_eq!(dangling, [json!("ip_unclear")]);

    Ok(())
}

#[laravel::test]
async fn a_record_never_leads_to_the_private_address_of_another_client(_app: Application) -> laravel::Result<()> {
    let (first, second) = (place("A").await?, place("B").await?);
    let ip_b = create!(Ip {
        address: "10.0.0.5",
        network: &second.network
    })
    .await?;
    let subdomain = create!(Subdomain::factory() { hostname: "app.a.example" }).await?;
    relate(&subdomain, RelationType::BelongsToProject, &first.project).await?;
    let record = create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "10.0.0.5"
    })
    .await?;

    let graph = Graph::load().await?;
    assert!(graph.edges_from((&record).into()).all(|edge| edge.to != (&ip_b).into()));
    assert!(graph.ip_at("10.0.0.5", &record).is_none());

    Ok(())
}

#[laravel::test]
async fn a_restored_address_still_has_to_be_the_only_one_in_its_network(_app: Application) -> laravel::Result<()> {
    let (first, second) = (place("A").await?, place("B").await?);
    let ip_a = create!(Ip {
        address: "10.0.0.5",
        network: &first.network
    })
    .await?;
    let ip_b = create!(Ip {
        address: "10.0.0.5",
        network: &second.network
    })
    .await?;

    let deletion = delete_entity(&ip_a, true).await?;
    create!(Ip {
        address: "10.0.0.5",
        network: &first.network
    })
    .await?;
    assert!(restore_entity(deletion).await.is_err());

    // A deletion from before addresses were unique per network has no scope in its copy...
    let mut deletion = delete_entity(&ip_b, true).await?;
    let mut snapshot = deletion.snapshot.clone().unwrap_or_default();
    snapshot["entities"][0][1]
        .as_object_mut()
        .map(|row| row.remove("network_scope"));
    update!(deletion { snapshot }).await?;
    restore_entity(Change::find_or_fail(deletion.id).await?).await?;

    app_has_scope(ip_b.id, second.network.id).await
}

#[laravel::test]
async fn an_address_is_back_in_its_network_when_that_is_restored(_app: Application) -> laravel::Result<()> {
    let first = place("A").await?;
    let ip = create!(Ip {
        address: "10.0.0.5",
        network: &first.network
    })
    .await?;

    let deletion = delete_entity(&first.network, true).await?;
    assert_eq!(Ip::find_or_fail(ip.id).await?.network_id, None);
    restore_entity(deletion).await?;

    let ip = Ip::find_or_fail(ip.id).await?;
    assert_eq!(
        (ip.network_id, ip.network_scope),
        (Some(first.network.id), first.network.id)
    );

    Ok(())
}

async fn app_has_scope(id: u64, scope: u64) -> laravel::Result<()> {
    let found: Option<u64> = db::table("ips").filter(col("id").eq(id)).value("network_scope").await?;
    assert_eq!(found, Some(scope));

    Ok(())
}

#[laravel::test]
async fn addresses_from_before_keep_their_ids_and_links(app: Application) -> laravel::Result<()> {
    let (first, second) = (place("A").await?, place("B").await?);
    let connection = db::default_connection()?;
    connection
        .schema()
        .alter("ips", |table| {
            table.drop_unique(["address", "network_scope"]);
        })
        .await?;
    connection
        .schema()
        .alter("ips", |table| {
            table.drop_column("network_scope");
        })
        .await?;
    connection
        .schema()
        .alter("ips", |table| {
            table.unique(["address"]);
        })
        .await?;
    db::table("migrations")
        .filter(col("migration").eq("2026_12_26_150000_scope_addresses_by_network"))
        .delete()
        .await?;

    let rows = [
        (101, "10.0.0.5", Some(first.network.id)),
        (102, "203.0.113.5", Some(first.network.id)),
        (103, "10.0.0.9", None),
    ];
    for (id, address, network_id) in rows {
        db::table("ips")
            .insert(values! { id: id, slug: address, address: address, network_id: network_id })
            .await?;
    }
    let hop = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy
    })
    .await?;
    db::table("hop_listeners")
        .insert(values! { id: 201, slug: "proxy-443", hop_id: hop.id, ip_id: 101, port: 443 })
        .await?;

    for _ in 0..2 {
        app.command("migrate").await.assert_successful();
        db::table("migrations")
            .filter(col("migration").eq("2026_12_26_150000_scope_addresses_by_network"))
            .delete()
            .await?;
    }

    app_has_scope(101, first.network.id).await?;
    app_has_scope(102, 0).await?;
    app_has_scope(103, 0).await?;
    app.assert_database_has("hop_listeners", json!({ "id": 201, "ip_id": 101 }))
        .await;

    let other = create!(Ip {
        address: "10.0.0.5",
        network: &second.network
    })
    .await?;
    assert_eq!(other.network_scope, second.network.id);
    assert!(
        create!(Ip {
            address: "203.0.113.5",
            network: &second.network
        })
        .await
        .is_err()
    );
    assert_eq!(Graph::load().await?.label(EntityType::Ip.key(101)), "10.0.0.5 (LAN A)");

    Ok(())
}
