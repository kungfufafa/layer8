use app::actions::{delete_entity, relate};
use app::graph::{Graph, ProblemCode};
use app::models::{
    App, Change, Client, ComputeCategory, ComputeNode, Deployment, Hop, HopCategory, HopListener, HopRule, Network,
    Project, Relation, RelationType, User, Workload,
};
use laravel::db::{self, values};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::Value;

async fn problems(code: ProblemCode) -> laravel::Result<Vec<(String, Value)>> {
    let graph = Graph::load().await?;

    Ok(graph
        .problems(&graph.paths())
        .into_iter()
        .filter(|problem| problem.code == code)
        .map(|problem| (problem.label, Value::Object(problem.values.to_map())))
        .collect())
}

async fn server(name: &str) -> laravel::Result<ComputeNode> {
    create!(ComputeNode {
        name,
        category: ComputeCategory::Host
    })
    .await
}

fn running_on(guest: &ComputeNode, server: &ComputeNode) -> Value {
    json!({
        "name": guest.name,
        "category": "host",
        "details": { "lifecycle": "active", "links": [{
            "rel_type": "runs_on",
            "targets": [{ "entity_type": "compute_node", "id": server.id }],
        }] },
    })
}

#[laravel::test]
async fn a_hop_rule_needs_somewhere_to_send_requests(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let hop = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy
    })
    .await?;
    let listener = create!(HopListener {
        hop: &hop,
        port: 443u16
    })
    .await?;
    let other = create!(Hop {
        name: "backend",
        category: HopCategory::Proxy
    })
    .await?;

    app.post("/hop-rules")
        .acting_as(&user)
        .json(json!({ "listener_id": listener.id, "match_host": "app.example.com", "target_port": 8080, "details": { "lifecycle": "active" } }))
        .await
        .assert_invalid(&["target_hop_id"]);
    app.assert_database_empty("hop_rules").await;

    app.post("/hop-rules")
        .acting_as(&user)
        .json(json!({ "listener_id": listener.id, "target_hop_id": other.id, "details": { "lifecycle": "active" } }))
        .await
        .assert_valid(&[]);
    let rule = HopRule::query().first_or_fail().await?;

    app.put(format!("/hop-rules/{}", rule.id))
        .acting_as(&user)
        .json(json!({ "listener_id": listener.id, "match_host": "app.example.com", "details": { "lifecycle": "active" } }))
        .await
        .assert_invalid(&["target_hop_id"]);
    app.assert_database_has("hop_rules", json!({ "id": rule.id, "target_hop_id": other.id }))
        .await;

    Ok(())
}

#[laravel::test]
async fn a_rule_that_a_sync_made_without_a_target_is_saved_as_it_is(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let router = create!(Hop {
        name: "router",
        category: HopCategory::Forwarding
    })
    .await?;
    let listener = create!(HopListener {
        hop: &router,
        port: 443u16
    })
    .await?;
    let tunnel = create!(HopRule {
        listener: &listener,
        target_port: 443u16,
        attributes: json!({ "discovered": true, "service": "tcp://10.0.0.5:443" })
    })
    .await?;
    let route = create!(HopRule {
        listener: &listener,
        match_host: "foto.example.com",
        match_path: "/api/*",
        attributes: json!({ "discovered": true, "account_id": 1 })
    })
    .await?;
    let entered = create!(HopRule {
        listener: &listener,
        match_host: "old.example.com",
        target_port: 443u16
    })
    .await?;
    let noted = |rule: &HopRule| {
        json!({
            "listener_id": listener.id,
            "match_host": rule.match_host,
            "match_path": rule.match_path,
            "target_port": rule.target_port,
            "details": { "lifecycle": "active", "notes": "Dicek 26 Des" },
        })
    };

    app.put(format!("/hop-rules/{}", entered.id))
        .acting_as(&user)
        .json(noted(&entered))
        .await
        .assert_invalid(&["target_hop_id"]);

    for rule in [&tunnel, &route] {
        app.put(format!("/hop-rules/{}", rule.id))
            .acting_as(&user)
            .json(noted(rule))
            .await
            .assert_valid(&[]);
        app.assert_database_has("hop_rules", json!({ "id": rule.id, "notes": "Dicek 26 Des" }))
            .await;
    }

    Ok(())
}

#[laravel::test]
async fn a_server_cannot_run_on_itself_through_others(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let vm = server("vm-1").await?;
    let hypervisor = server("hv-1").await?;
    let cluster = server("cluster").await?;

    relate(&vm, RelationType::RunsOn, &hypervisor).await?;
    relate(&hypervisor, RelationType::RunsOn, &cluster).await?;

    app.put(format!("/compute-nodes/{}", cluster.id))
        .acting_as(&user)
        .json(running_on(&cluster, &vm))
        .await
        .assert_invalid_messages(&[("relation", "cluster → vm-1 → hv-1 → cluster")]);
    app.put(format!("/compute-nodes/{}", hypervisor.id))
        .acting_as(&user)
        .json(running_on(&hypervisor, &vm))
        .await
        .assert_invalid_messages(&[("relation", "hv-1 → vm-1 → hv-1")]);

    assert!(relate(&cluster, RelationType::RunsOn, &vm).await.is_err());
    assert_eq!(Relation::query().count().await?, 2);
    assert!(problems(ProblemCode::RunsOnLoop).await?.is_empty());

    let app_server = server("app-1").await?;
    app.put(format!("/compute-nodes/{}", app_server.id))
        .acting_as(&user)
        .json(running_on(&app_server, &vm))
        .await
        .assert_valid(&[]);

    let workload = workload_on(&cluster).await?;
    assert!(
        Relation::query()
            .filter(Relation::from_id.eq(workload.id))
            .exists()
            .await?
    );

    Ok(())
}

#[laravel::test]
async fn a_loop_from_before_is_reported_and_followed_to_its_end(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let [first, second, third] = [server("a").await?, server("b").await?, server("c").await?];

    for (guest, host) in [(&first, &second), (&second, &third), (&third, &first)] {
        db::table("relations")
            .insert(values! {
                rel_type: "runs_on",
                from_type: "compute_node",
                from_id: guest.id,
                to_type: "compute_node",
                to_id: host.id,
            })
            .await?;
    }
    workload_on(&first).await?;

    assert_eq!(
        problems(ProblemCode::RunsOnLoop).await?,
        [("a".to_owned(), json!({ "loop": "a → b → c → a" }))]
    );

    let graph = Graph::load().await?;
    assert_eq!(graph.servers_of(&first).len(), 3);

    for page in ["/topology", "/compute-nodes", "/problems", "/workloads"] {
        app.get(page).acting_as(&user).await.assert_ok();
    }

    Ok(())
}

#[laravel::test]
async fn a_restore_or_a_rollback_cannot_close_a_loop(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let [first, second, third] = [server("a").await?, server("b").await?, server("c").await?];
    relate(&first, RelationType::RunsOn, &second).await?;
    relate(&second, RelationType::RunsOn, &third).await?;

    let deletion = delete_entity(&second, true).await?;
    relate(&third, RelationType::RunsOn, &first).await?;
    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("relation", "jadi berjalan di atas dirinya sendiri")]);
    assert!(ComputeNode::find(second.id).await?.is_none());

    let [guest, host] = [server("x").await?, server("y").await?];
    let url = format!("/compute-nodes/{}", guest.id);
    app.put(&url)
        .acting_as(&user)
        .json(running_on(&guest, &host))
        .await
        .assert_valid(&[]);
    let mut unhosted = running_on(&guest, &host);
    unhosted["details"]["links"][0]["targets"] = json!([]);
    app.put(&url).acting_as(&user).json(unhosted).await.assert_valid(&[]);
    let unhosting = Change::query().latest(Change::id).first_or_fail().await?;
    relate(&host, RelationType::RunsOn, &guest).await?;
    app.post(format!("/changes/{}/restoration", unhosting.id))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("relation", "x jadi berjalan di atas dirinya sendiri: x → y → x.")]);

    let hosts: Vec<u64> = Relation::query()
        .filter(Relation::rel_type.eq(RelationType::RunsOn) & Relation::from_id.eq(guest.id))
        .pluck(Relation::to_id)
        .await?;
    assert!(hosts.is_empty(), "{hosts:?}");
    assert!(problems(ProblemCode::RunsOnLoop).await?.is_empty());

    Ok(())
}

/// Making the row while relating takes a shared lock first on MySQL and MariaDB, where two people relating at
/// once then wait for each other.
#[laravel::test]
async fn the_lock_for_servers_on_servers_is_there_before_anyone_relates(app: Application) -> laravel::Result<()> {
    app.assert_database_has("graph_settings", json!({ "key": "runs_on_lock" }))
        .await;

    Ok(())
}

#[laravel::test]
async fn the_same_range_only_clashes_where_one_address_could_mean_both(_app: Application) -> laravel::Result<()> {
    let [first, second] = [Client::factory().create().await?, Client::factory().create().await?];
    let [one, other, own] = [
        create!(Project::factory() { client: &first }).await?,
        create!(Project::factory() { client: &second }).await?,
        create!(Project::factory() { client: &first }).await?,
    ];

    for (name, cidr, project) in [
        ("A office", "10.0.0.0/24", &one),
        ("B office", "10.0.0.0/24", &other),
        ("A vpc", "fd00:1::/64", &one),
        ("B vpc", "fd00:1::/64", &other),
        ("A office subnet", "10.0.0.128/25", &one),
        ("A public", "203.0.113.0/28", &one),
        ("A public v6", "2001:db8::/48", &one),
        ("A public v6 slice", "2001:db8::/56", &one),
    ] {
        let network = create!(Network { name, cidr }).await?;
        relate(&network, RelationType::BelongsToProject, project).await?;
    }

    assert!(problems(ProblemCode::NetworkOverlap).await?.is_empty());

    for (name, cidr, project) in [
        ("A branch", "10.0.0.0/24", Some(&own)),
        ("A branch v6", "fd00:1:0:0::/64", Some(&own)),
        ("Old public", "203.0.113.5/28", None),
        ("Somewhere", "10.0.0.0/24", None),
    ] {
        let network = create!(Network { name, cidr }).await?;

        if let Some(project) = project {
            relate(&network, RelationType::BelongsToProject, project).await?;
        }
    }

    let found = problems(ProblemCode::NetworkOverlap).await?;
    let found: Vec<_> = found
        .iter()
        .map(|(label, values)| (label.as_str(), values["other"].as_str().unwrap_or_default()))
        .collect();
    assert_eq!(
        found,
        [
            ("A branch", "A office"),
            ("A branch v6", "A vpc"),
            ("Old public", "A public")
        ]
    );

    Ok(())
}

#[laravel::test]
async fn public_ranges_of_two_clients_and_private_ranges_of_nobody_clash(_app: Application) -> laravel::Result<()> {
    let [first, second] = [Client::factory().create().await?, Client::factory().create().await?];
    let [one, other] = [
        create!(Project::factory() { client: &first }).await?,
        create!(Project::factory() { client: &second }).await?,
    ];

    add_networks(&[
        ("Hoster block", "198.51.100.0/24", None),
        ("A block", "198.51.100.0/28", Some(&one)),
        ("A slice", "198.51.100.0/29", Some(&one)),
        ("Lab", "10.9.0.0/24", None),
        ("Lab subnet", "10.9.0.128/25", None),
    ])
    .await?;
    assert!(problems(ProblemCode::NetworkOverlap).await?.is_empty());

    add_networks(&[
        ("B block", "198.51.100.8/29", Some(&other)),
        ("Lab again", "10.9.0.0/24", None),
    ])
    .await?;

    let found = problems(ProblemCode::NetworkOverlap).await?;
    let found: Vec<_> = found
        .iter()
        .map(|(label, values)| (label.as_str(), values["other"].as_str().unwrap_or_default()))
        .collect();
    assert_eq!(found, [("B block", "A block"), ("Lab again", "Lab")]);

    Ok(())
}

async fn add_networks(networks: &[(&str, &str, Option<&Project>)]) -> laravel::Result<()> {
    for &(name, cidr, project) in networks {
        let network = create!(Network { name, cidr }).await?;

        if let Some(project) = project {
            relate(&network, RelationType::BelongsToProject, project).await?;
        }
    }

    Ok(())
}

async fn workload_on(server: &ComputeNode) -> laravel::Result<Workload> {
    let app = create!(App {
        service_name: "api",
        tier: 1
    })
    .await?;
    let deployment = create!(Deployment::factory() { app: &app }).await?;
    let workload = create!(Workload {
        deployment: &deployment,
        role: "web"
    })
    .await?;
    relate(&workload, RelationType::RunsOn, server).await?;

    Ok(workload)
}
