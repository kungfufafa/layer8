use std::sync::{Arc, Mutex};

use app::actions::relate;
use app::models::{
    App, Client, ComputeCategory, ComputeNode, Deployment, Domain, Environment, Project, RelationType, Subdomain, User,
};
use laravel::db::{self, Driver};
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

/// On SQLite everyone else waits to save meanwhile, so the time that a save takes can't grow with the inventory.
#[laravel::test]
async fn a_save_leaves_what_it_has_nothing_to_do_with_unread(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let client = Client::factory().create().await?;
    let project = create!(Project::factory() { client: &client }).await?;
    let subdomain = create!(Subdomain::factory() { hostname: "api.example.com" }).await?;

    let read = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&read);
    db::listen(move |query| {
        let sql = query.sql.to_lowercase();
        if ["workloads", "data_stores", "certificates"]
            .iter()
            .any(|table| sql.contains(table))
        {
            seen.lock().expect("no test panicked while holding it").push(sql);
        }
    });

    let details = json!({ "lifecycle": "active", "notes": "Baru", "links": [
        { "rel_type": "belongs_to_project", "targets": [{ "entity_type": "project", "id": project.id }] },
    ] });
    app.post("/subdomains")
        .acting_as(&user)
        .json(json!({ "hostname": "www.example.com", "details": details }))
        .await
        .assert_valid(&[]);
    app.put(format!("/subdomains/{}", subdomain.id))
        .acting_as(&user)
        .json(json!({ "hostname": "api.example.com", "details": details }))
        .await
        .assert_valid(&[]);

    assert_eq!(
        *read.lock().expect("no test panicked while holding it"),
        Vec::<String>::new()
    );

    // A page shows whatever has to do with its items, so that one does read them...
    app.get("/subdomains").acting_as(&user).await.assert_ok();
    assert!(!read.lock().expect("no test panicked while holding it").is_empty());

    Ok(())
}

/// Both forms are checked before either is saved, so only the unique index keeps the second one out.
#[laravel::test]
async fn whoever_adds_the_same_item_second_is_told_that_it_is_taken(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let service = App::factory().create().await?;
    let environment = Environment::factory().create().await?;

    for (path, field, input) in [
        ("/domains", "name", json!({ "name": "example.org", "renewal": {} })),
        ("/subdomains", "hostname", json!({ "hostname": "www.example.com" })),
        ("/environments", "name", json!({ "name": "Uji", "class": "nonprod" })),
        (
            "/deployments",
            "app_id",
            json!({ "app_id": service.id, "environment_id": environment.id, "location": "Jakarta" }),
        ),
    ] {
        let mut input = input;
        input["details"] = json!({ "lifecycle": "active" });
        let save = || app.post(path).acting_as(&user).json(input.clone());

        let (first, second) = tokio::join!(save(), save());
        let (saved, refused) = match first.status().is_redirection() {
            true => (first, second),
            false => (second, first),
        };
        saved.assert_valid(&[]);
        refused.assert_invalid(&[field]);
        assert_eq!(refused.json()["errors"], save().await.json()["errors"], "{path}");
    }
    assert_eq!(Domain::query().filter(Domain::name.eq("example.org")).count().await?, 1);
    assert_eq!(Deployment::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn of_two_renames_to_the_same_name_the_second_is_told_that_it_is_taken(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let first = create!(Subdomain::factory() { hostname: "a.example.com" }).await?;
    let second = create!(Subdomain::factory() { hostname: "b.example.com" }).await?;
    let rename = |subdomain: &Subdomain| {
        app.put(format!("/subdomains/{}", subdomain.id))
            .acting_as(&user)
            .json(json!({ "hostname": "www.example.com", "details": { "lifecycle": "active" } }))
    };

    let (first, second) = tokio::join!(rename(&first), rename(&second));
    let (saved, refused) = match first.status().is_redirection() {
        true => (first, second),
        false => (second, first),
    };

    saved.assert_valid(&[]);
    refused.assert_invalid(&["hostname"]);

    Ok(())
}

#[laravel::test]
async fn sqlite_waits_for_its_turn_to_save_for_longer_than_usual(_app: Application) -> laravel::Result<()> {
    let connection = db::default_connection()?;
    if connection.driver() == Driver::Sqlite {
        let wait = connection.query("PRAGMA busy_timeout").scalar::<i64>().await?;
        assert_eq!(wait, Some(20_000));
    }

    Ok(())
}
