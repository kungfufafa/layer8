use std::collections::BTreeSet;

use app::actions::relate;
use app::graph::Graph;
use app::models::{Client, Domain, EntityType, Lifecycle, Project, RelationType, Role, User};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

/// The names that a table lists at an address, from each of its pages.
async fn listed(app: &Application, user: &User, address: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut page = 1;

    loop {
        let props = app
            .get(format!("{address}&page={page}"))
            .acting_as(user)
            .await
            .assert_ok()
            .assert_inertia();
        let items = props
            .prop("items.data")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        names.extend(
            items
                .iter()
                .map(|item| item["label"].as_str().unwrap_or_default().to_owned()),
        );
        if page >= props.prop("items.last_page").and_then(Value::as_u64).unwrap_or(1) {
            return names;
        }
        page += 1;
    }
}

fn shops(numbers: impl IntoIterator<Item = usize>) -> Vec<String> {
    numbers
        .into_iter()
        .map(|number| format!("toko{number}.example"))
        .collect()
}

/// Sixty domains, made in the order of their numbers, of which the ones in the fifties are planned and the last
/// five belong to a project.
async fn sixty_shops() -> laravel::Result<(Vec<Domain>, Project)> {
    let client = create!(Client { name: "Toko Maju" }).await?;
    let project = create!(Project::factory() { name: "Toko Online", client: &client }).await?;
    let mut domains = Vec::new();
    for number in 1..=60 {
        let lifecycle = if (50..60).contains(&number) {
            Lifecycle::Planned
        } else {
            Lifecycle::Active
        };
        let domain = create!(Domain::factory() {
            name: format!("toko{number}.example"),
            lifecycle,
            tags: if number == 7 { "Gudang" } else { "" },
            notes: if number == 33 { "Dekat gudang timur." } else { "" },
        })
        .await?;
        if number > 55 {
            relate(&domain, RelationType::BelongsToProject, &project).await?;
        }
        domains.push(domain);
    }

    Ok((domains, project))
}

#[laravel::test]
async fn a_table_lists_everything_it_finds_one_page_at_a_time(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let (domains, project) = sixty_shops().await?;

    assert_eq!(listed(&app, &admin, "/domains?per_page=25").await, shops(1..=60));
    app.get("/domains?per_page=25&page=99")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("items.current_page", 3)
        .equals("items.last_page", 3)
        .equals("items.total", 60)
        .has_count("items.data", 10);
    app.get("/domains?per_page=7")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("items.per_page", 50)
        .has_count("items.data", 50);

    let newest: Vec<String> = shops(1..=60).into_iter().rev().collect();
    assert_eq!(listed(&app, &admin, "/domains?sort=newest").await, newest);
    assert_eq!(listed(&app, &admin, "/domains?column=name&desc=1").await, newest);
    assert_eq!(
        listed(&app, &admin, "/domains?sort=lifecycle&column=lifecycle").await,
        [shops(50..60), shops((1..50).chain(60..=60))].concat()
    );
    assert_eq!(
        listed(&app, &admin, "/domains?sort=newest&column=lifecycle&desc=1").await,
        [shops((1..50).chain(60..=60).rev()), shops((50..60).rev())].concat()
    );

    assert_eq!(listed(&app, &admin, "/domains?q=+TOKO1.").await, shops([1]));
    assert_eq!(
        listed(&app, &admin, "/domains?q=toko1").await,
        shops([1].into_iter().chain(10..20))
    );
    assert_eq!(listed(&app, &admin, "/domains?q=gudang").await, shops([7, 33]));
    assert_eq!(listed(&app, &admin, "/domains?status=planned").await, shops(50..60));
    assert_eq!(
        listed(&app, &admin, "/domains?status=active,planned&q=toko5").await,
        shops([5].into_iter().chain(50..60))
    );
    assert!(listed(&app, &admin, "/domains?status=none").await.is_empty());
    app.get("/domains?status=none")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("newest", domains[59].id);

    for (kind, id) in [("project", project.id), ("client", project.client_id)] {
        let page = app
            .get("/domains")
            .cookie("layer8_scope", format!("{kind}:{id}"))
            .acting_as(&admin)
            .await;
        let page = page.assert_inertia();
        page.equals("scope", json!({ "entity_type": kind, "id": id }));
        let labels: Vec<&str> = page
            .prop("items.data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|item| item["label"].as_str())
            .collect();
        assert_eq!(labels, shops(56..=60));
    }
    app.get("/domains")
        .cookie("layer8_scope", "client:999999")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("scope", Value::Null)
        .equals("items.total", 60);

    let graph = Graph::load().await?;
    let troubled: BTreeSet<u64> = graph
        .problems(&graph.paths())
        .iter()
        .filter(|problem| problem.entity.entity_type == EntityType::Domain)
        .map(|problem| problem.entity.id)
        .collect();
    let with_problems: Vec<String> = domains
        .iter()
        .filter(|domain| troubled.contains(&domain.id))
        .map(|domain| domain.name.clone())
        .collect();
    assert_eq!(listed(&app, &admin, "/domains?problems=1").await, with_problems);

    Ok(())
}

#[laravel::test]
async fn the_open_item_stays_open_on_any_page(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let (domains, _) = sixty_shops().await?;
    let first = &domains[0];
    let last = &domains[59];

    app.get(format!("/domains?per_page=25&q=toko1&item={}", last.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("items.data", 11)
        .equals("open_item.id", last.id)
        .equals("open_item.label", "toko60.example")
        .equals("open_item_listed", false);
    app.get(format!("/domains?per_page=25&q=toko1&item={}", first.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("open_item.id", first.id)
        .equals("open_item_listed", true);
    app.get("/domains?item=999999")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("open_item", Value::Null)
        .equals("open_item_listed", false);

    Ok(())
}

#[laravel::test]
async fn selecting_all_selects_exactly_what_is_listed(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let (domains, project) = sixty_shops().await?;

    let page = app
        .get("/domains?per_page=25&q=toko1")
        .acting_as(&admin)
        .await
        .assert_inertia();
    page.equals("selectable", 11).missing("selection");
    let selection = page.reload_only(&["selection"]).await;
    let picked = selection
        .prop("selection")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let labels: Vec<&str> = picked.iter().filter_map(|picked| picked["label"].as_str()).collect();
    assert_eq!(labels, shops([1].into_iter().chain(10..20)));

    let ids: Vec<u64> = picked.iter().filter_map(|picked| picked["id"].as_u64()).collect();
    app.post("/deletions")
        .acting_as(&admin)
        .json(json!({ "entity_type": "domain", "ids": ids, "force": false }))
        .await
        .assert_redirect();
    assert_eq!(
        listed(&app, &admin, "/domains?per_page=25").await,
        shops((2..10).chain(20..=60))
    );

    let client = Client::find_or_fail(project.client_id).await?;
    let mut editor = User::factory().create().await?;
    update!(editor {
        role: Role::Editor,
        sees_all_clients: false
    })
    .await?;
    editor.clients().attach(client.id).await?;
    app.get("/domains")
        .acting_as(&editor)
        .await
        .assert_inertia()
        .equals("items.total", 5)
        .equals("selectable", 5);
    assert_eq!(domains.len(), 60);

    Ok(())
}
