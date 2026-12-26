use std::sync::{Arc, Mutex};

use app::actions::relate;
use app::models::{Client, ComputeCategory, ComputeNode, Project, RelationType, User};
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;

async fn server(name: &str) -> laravel::Result<ComputeNode> {
    create!(ComputeNode {
        name,
        category: ComputeCategory::Host
    })
    .await
}

/// Whoever holds the lock for hosts reads the relations meanwhile, so someone who wrote one before asking for
/// the lock would wait for them while they wait for that write. The form may send the links in any order.
#[laravel::test]
async fn moving_a_server_to_another_host_locks_before_it_writes(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (guest, old, new) = (server("vm-1").await?, server("hv-1").await?, server("hv-2").await?);
    relate(&guest, RelationType::RunsOn, &old).await?;
    let client = Client::factory().create().await?;
    let project = create!(Project::factory() { client: &client }).await?;
    let to_project =
        json!({ "rel_type": "belongs_to_project", "targets": [{ "entity_type": "project", "id": project.id }] });
    let to_host = |host: &ComputeNode| json!({ "rel_type": "runs_on", "targets": [{ "entity_type": "compute_node", "id": host.id }] });

    let queries = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&queries);
    db::listen(move |query| {
        let sql = query.sql.to_lowercase();
        let is_lock = sql.contains("graph_settings") && query.location.file().ends_with("relate.rs");
        let is_write = sql.starts_with("delete") || sql.starts_with("insert") || sql.starts_with("update");

        if is_lock || (is_write && sql.contains("relations")) {
            seen.lock().expect("no test panicked while holding it").push(is_lock);
        }
    });

    for links in [json!([to_host(&new)]), json!([to_project, to_host(&old)])] {
        queries.lock().expect("no test panicked while holding it").clear();
        app.put(format!("/compute-nodes/{}", guest.id))
            .acting_as(&user)
            .json(
                json!({ "name": guest.name, "category": "host", "details": { "lifecycle": "active", "links": links } }),
            )
            .await
            .assert_valid(&[]);

        let queries = queries.lock().expect("no test panicked while holding it");
        assert_eq!(queries.first(), Some(&true), "{links}: {queries:?}");
    }

    Ok(())
}
