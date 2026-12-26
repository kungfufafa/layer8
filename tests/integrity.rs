use app::actions::{delete_entity, relate, restore_entity};
use app::graph::{Graph, ProblemCode};
use app::models::{
    App, ComputeCategory, ComputeNode, Deployment, Hop, HopCategory, HopListener, HopRule, Relation, RelationType,
    User, Workload,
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
        .map(|problem| (problem.label, Value::Object(problem.values)))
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
async fn a_restore_cannot_close_a_loop(_app: Application) -> laravel::Result<()> {
    let [first, second, third] = [server("a").await?, server("b").await?, server("c").await?];
    relate(&first, RelationType::RunsOn, &second).await?;
    relate(&second, RelationType::RunsOn, &third).await?;

    let deletion = delete_entity(&second, true).await?;
    relate(&third, RelationType::RunsOn, &first).await?;

    assert!(restore_entity(deletion).await.is_err());
    assert!(ComputeNode::find(second.id).await?.is_none());
    assert!(problems(ProblemCode::RunsOnLoop).await?.is_empty());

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
