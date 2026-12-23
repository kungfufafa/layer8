use app::graph::Graph;
use app::models::{Environment, Hop, HopCategory, HopListener, StackTemplate, User, Workload};
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn a_template_adds_an_app_with_its_workloads_and_route(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let environment = create!(Environment::factory() { name: "Production" }).await?;
    let proxy = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy
    })
    .await?;
    let listener = create!(HopListener {
        hop: &proxy,
        port: 443u16
    })
    .await?;
    let template = StackTemplate::query()
        .filter(StackTemplate::slug.eq("laravel-shared-nginx"))
        .first_or_fail()
        .await?;

    app.post(format!("/templates/{}/applications", template.id))
        .json(json!({
            "service_name": "app.example.com",
            "environment_id": environment.id,
            "listener_id": listener.id,
            "listen_port": 9000,
        }))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    let workloads = Workload::query().order_by(Workload::id).get().await?;
    let workloads: Vec<_> = workloads
        .iter()
        .map(|workload| (workload.role.as_str(), workload.listen_port))
        .collect();

    assert_eq!(workloads, [("web", Some(9000)), ("worker", None)]);

    let graph = Graph::load().await?;
    assert_eq!(graph.apps[0].framework_kind.as_deref(), Some("laravel"));
    assert_eq!(graph.rules[0].match_host.as_deref(), Some("app.example.com"));
    assert_eq!(graph.rules[0].target_workload_id, Some(graph.workloads[0].id));

    app.get("/templates")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Templates/Index")
        .has_count("templates", 2);

    Ok(())
}
