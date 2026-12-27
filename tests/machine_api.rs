use std::collections::BTreeSet;

use app::actions::{AccessInput, change_role, relate, remove_user, set_access};
use app::graph::Graph;
use app::models::{
    ApiToken, Change, ChangeAction, Client, ComputeCategory, ComputeNode, Environment, EnvironmentClass, Project,
    RelationType, Role, ServerConnection, SubjectType, User,
};
use laravel::db;
use laravel::http::Method;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Acme and Beta, each with a project and a server called "web 1". Acme's server is in production, and
/// Layer8 logs in to it over SSH.
struct Two {
    acme: Client,
    beta: Client,
    acme_server: ComputeNode,
    beta_server: ComputeNode,
}

async fn two_clients() -> laravel::Result<Two> {
    let production = create!(Environment {
        name: "Production",
        class: EnvironmentClass::Prod
    })
    .await?;
    let acme = create!(Client { name: "Acme" }).await?;
    let portal = create!(Project {
        client: &acme,
        name: "Portal"
    })
    .await?;
    let beta = create!(Client { name: "Beta" }).await?;
    let shop = create!(Project {
        client: &beta,
        name: "Shop"
    })
    .await?;
    let acme_server = create!(ComputeNode {
        name: "web 1",
        category: ComputeCategory::Host,
        environment: &production,
    })
    .await?;
    relate(&acme_server, RelationType::BelongsToProject, &portal).await?;
    let beta_server = create!(ComputeNode {
        name: "web 1",
        category: ComputeCategory::Host,
    })
    .await?;
    relate(&beta_server, RelationType::BelongsToProject, &shop).await?;
    create!(ServerConnection {
        compute_node_id: acme_server.id,
        host: "203.0.113.10",
        port: 2222,
        username: "deploy",
        host_key: "",
    })
    .await?;

    Ok(Two {
        acme,
        beta,
        acme_server,
        beta_server,
    })
}

async fn limited_to(clients: &[&Client], role: Role) -> laravel::Result<User> {
    let mut user = User::factory().create().await?;
    update!(user {
        role,
        sees_all_clients: false
    })
    .await?;
    for client in clients {
        user.clients().attach(client.id).await?;
    }

    Ok(user)
}

async fn token_of(user: &User, clients: Option<&[u64]>) -> laravel::Result<String> {
    let (_, value) = ApiToken::issue(user, "skrip", None, clients).await?;

    Ok(value)
}

async fn servers_read_with(app: &Application, token: &str) -> Vec<u64> {
    let response = app.get("/api/v1/inventory?kind=compute_node").token(token).await;
    response.assert_ok();

    response.json()["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["id"].as_u64())
        .collect()
}

/// Everything that a request could change: the inventory, its history, the people, and their tokens.
async fn snapshot() -> laravel::Result<(usize, u64, u64, u64)> {
    Ok((
        Graph::load().await?.keys().count(),
        Change::query().count().await?,
        User::query().count().await?,
        ApiToken::query().count().await?,
    ))
}

#[laravel::test]
async fn a_token_reads_the_inventory_as_its_owner_sees_it(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let admin = User::factory().create().await?;
    let viewer = limited_to(&[&two.acme], Role::Viewer).await?;

    let everything = servers_read_with(&app, &token_of(&admin, None).await?).await;
    assert_eq!(everything, vec![two.acme_server.id, two.beta_server.id]);

    let response = app
        .get("/api/v1/inventory?kind=compute_node")
        .token(&token_of(&viewer, None).await?)
        .await;
    response
        .assert_ok()
        .assert_json_path("total", 1)
        .assert_json_path("data.0.kind", "compute_node")
        .assert_json_path("data.0.id", two.acme_server.id)
        .assert_json_path("data.0.name", "web 1")
        .assert_json_path("data.0.lifecycle", "active")
        .assert_json_path("data.0.client_ids", json!([two.acme.id]))
        .assert_json_path("data.0.fields.category", "host")
        .assert_json_missing_path("data.0.fields.environment_id")
        .assert_json_missing_path("data.0.fields.id");
    let links = response.json()["data"][0]["links"].clone();
    assert!(
        links
            .as_array()
            .into_iter()
            .flatten()
            .any(|link| link["via"] == "environment_id" && link["kind"] == "environment"),
        "{links}"
    );
    assert!(!response.text().contains("Beta") && !response.text().contains("Shop"));

    Ok(())
}

#[laravel::test]
async fn a_token_changes_nothing_and_opens_no_page(app: Application) -> laravel::Result<()> {
    two_clients().await?;
    let token = token_of(&User::factory().create().await?, None).await?;
    let before = snapshot().await?;

    for route in app.routes().iter() {
        let is_api = route.uri.starts_with("/api/v1/");
        let uri = route.uri.replace(['{', '}'], "");
        for method in route.methods.iter().filter(|method| *method != "HEAD") {
            let method = Method::from_bytes(method.as_bytes())?;
            let with_token = app.request(method.clone(), &uri).token(&token).json(json!({})).await;

            if is_api {
                assert_eq!(method, Method::GET, "{uri} takes only reads");
                continue;
            }
            let without = app.request(method.clone(), &uri).json(json!({})).await;
            assert_eq!(
                (with_token.status(), with_token.header("location")),
                (without.status(), without.header("location")),
                "{method} {uri} answers a token otherwise than nobody"
            );
        }
    }
    for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
        let status = app
            .request(method.clone(), "/api/v1/inventory")
            .token(&token)
            .json(json!({}))
            .await
            .status();
        assert!(status.is_client_error(), "{method} answered {status}");
    }

    assert_eq!(snapshot().await?, before);

    Ok(())
}

#[laravel::test]
async fn every_refused_token_gets_the_same_answer(app: Application) -> laravel::Result<()> {
    let owner = User::factory().create().await?;
    let value = token_of(&owner, None).await?;
    let (_, expiring) = ApiToken::issue(&owner, "sebentar", Some(laravel::now().timestamp() + 1.hours()), None).await?;
    let (taken_back, revoked) = ApiToken::issue(&owner, "dicabut", None, None).await?;
    taken_back.delete().await?;
    let removed = User::factory().create().await?;
    let of_removed = token_of(&removed, None).await?;
    removed.delete().await?;
    app.travel(2.hours());

    let refused = [
        app.get("/api/v1/inventory"),
        app.get("/api/v1/inventory").token("l8_wrong"),
        app.get("/api/v1/inventory").token(&value[3..]),
        app.get("/api/v1/inventory").token(&expiring),
        app.get("/api/v1/inventory").token(&revoked),
        app.get("/api/v1/inventory").token(&of_removed),
        app.get(format!("/api/v1/inventory?token={value}")),
        app.get(format!("/api/v1/inventory?api_token={value}")),
        app.get("/api/v1/inventory")
            .header("authorization", format!("Basic {value}")),
        app.get("/api/v1/inventory").acting_as(&owner),
    ];
    let mut answers = BTreeSet::new();
    for request in refused {
        let response = request.await;
        response.assert_status(401).assert_header("www-authenticate", "Bearer");
        answers.insert(response.text());
    }

    assert_eq!(answers.len(), 1, "{answers:?}");
    app.get("/api/v1/inventory").token(&value).await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn taking_access_away_holds_for_tokens_at_once(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let editor = limited_to(&[&two.acme, &two.beta], Role::Editor).await?;
    let token = token_of(&editor, None).await?;
    assert_eq!(servers_read_with(&app, &token).await.len(), 2);

    let access = AccessInput {
        sees_all_clients: Some(false),
        client_ids: vec![two.acme.id],
        project_ids: Vec::new(),
        storages: Vec::new(),
    };
    set_access(&editor, &access, "sees_all_clients").await?;
    assert_eq!(servers_read_with(&app, &token).await, vec![two.acme_server.id]);

    User::factory().create().await?;
    let admin = User::factory().create().await?;
    let of_admin = token_of(&admin, None).await?;
    assert_eq!(servers_read_with(&app, &of_admin).await.len(), 2);
    change_role(&admin, Role::Editor).await?;
    assert_eq!(servers_read_with(&app, &of_admin).await, Vec::<u64>::new());

    remove_user(&editor).await?;
    app.get("/api/v1/inventory").token(&token).await.assert_status(401);

    Ok(())
}

#[laravel::test]
async fn a_token_for_some_clients_reads_only_those_of_its_owners(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let admin = User::factory().create().await?;
    let viewer = limited_to(&[&two.acme], Role::Viewer).await?;

    let of_acme = token_of(&admin, Some(&[two.acme.id])).await?;
    assert_eq!(servers_read_with(&app, &of_acme).await, vec![two.acme_server.id]);
    let beyond_its_owner = token_of(&viewer, Some(&[two.beta.id])).await?;
    assert_eq!(servers_read_with(&app, &beyond_its_owner).await, Vec::<u64>::new());
    app.get(format!("/api/v1/inventory?client={}", two.beta.id))
        .token(&beyond_its_owner)
        .await
        .assert_not_found();

    two.acme.delete().await?;
    assert_eq!(servers_read_with(&app, &of_acme).await, Vec::<u64>::new());
    app.get("/api/v1/problems")
        .token(&of_acme)
        .await
        .assert_ok()
        .assert_json_path("installation", json!([]));

    Ok(())
}

#[laravel::test]
async fn a_client_that_the_token_doesnt_see_answers_like_none(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let token = token_of(&limited_to(&[&two.acme], Role::Viewer).await?, None).await?;

    for path in ["inventory", "problems", "topology", "renewals", "ansible"] {
        let hidden = app
            .get(format!("/api/v1/{path}?client={}", two.beta.id))
            .token(&token)
            .await;
        let missing = app.get(format!("/api/v1/{path}?client=999999")).token(&token).await;
        hidden.assert_not_found();
        missing.assert_not_found();
        assert_eq!(hidden.text(), missing.text(), "{path}");
        app.get(format!("/api/v1/{path}?client={}", two.acme.id))
            .token(&token)
            .await
            .assert_ok();
    }

    Ok(())
}

#[laravel::test]
async fn the_inventory_comes_in_pages_that_keep_the_filters(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let token = token_of(&User::factory().create().await?, None).await?;

    let first = app
        .get("/api/v1/inventory?kind=compute_node&per_page=1")
        .token(&token)
        .await;
    first
        .assert_ok()
        .assert_json_path("total", 2)
        .assert_json_path("last_page", 2)
        .assert_json_path("data.0.id", two.acme_server.id)
        .assert_json_count_at("data", 1);
    let next = first.json()["next_page_url"].as_str().unwrap_or_default().to_owned();
    assert!(
        next.contains("kind=compute_node") && next.contains("per_page=1"),
        "{next}"
    );
    let path = next
        .split_once("/api/")
        .map(|(_, rest)| format!("/api/{rest}"))
        .unwrap_or_default();
    app.get(path)
        .token(&token)
        .await
        .assert_json_path("data.0.id", two.beta_server.id);

    app.get("/api/v1/inventory?kind=server")
        .token(&token)
        .await
        .assert_invalid(&["kind"]);
    app.get(format!("/api/v1/inventory?client={}", two.acme.id))
        .token(&token)
        .await
        .assert_json_path("total", 4);

    Ok(())
}

#[laravel::test]
async fn ansible_gets_every_server_by_a_name_it_accepts(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let token = token_of(&User::factory().create().await?, None).await?;

    let inventory = app.get("/api/v1/ansible").token(&token).await.assert_ok().json();
    let acme_host = format!("web-1_{}", two.acme_server.id);
    let beta_host = format!("web-1_{}", two.beta_server.id);
    assert_eq!(
        inventory["_meta"]["hostvars"][&acme_host],
        json!({
            "ansible_host": "203.0.113.10",
            "ansible_port": 2222,
            "ansible_user": "deploy",
            "layer8_id": two.acme_server.id,
            "layer8_name": "web 1",
            "layer8_category": "host",
            "layer8_host_type": null,
            "layer8_environment": "Production",
            "layer8_clients": ["Acme"],
            "layer8_projects": ["Portal"],
        })
    );
    assert_eq!(inventory["_meta"]["hostvars"][&beta_host]["ansible_host"], Value::Null);
    assert_eq!(inventory["client_acme"], json!({ "hosts": [acme_host] }));
    assert_eq!(inventory["project_shop"], json!({ "hosts": [beta_host] }));
    assert_eq!(inventory["environment_production"], json!({ "hosts": [acme_host] }));
    assert_eq!(inventory["category_host"], json!({ "hosts": [acme_host, beta_host] }));
    let groups: Vec<&str> = inventory
        .as_object()
        .into_iter()
        .flatten()
        .map(|(group, _)| group.as_str())
        .filter(|group| *group != "_meta" && *group != "all")
        .collect();
    assert_eq!(
        inventory["all"]["children"],
        json!(
            ["ungrouped"]
                .into_iter()
                .chain(groups.iter().copied())
                .collect::<Vec<_>>()
        )
    );
    for group in groups {
        assert!(
            group
                .chars()
                .all(|char| char.is_ascii_lowercase() || char.is_ascii_digit() || char == '_'),
            "{group}"
        );
    }

    let of_acme = app
        .get(format!("/api/v1/ansible?client={}", two.acme.id))
        .token(&token)
        .await
        .json();
    assert_eq!(of_acme["category_host"], json!({ "hosts": ["web-1"] }));

    if let Ok(path) = std::env::var("LAYER8_ANSIBLE_INVENTORY") {
        std::fs::write(path, serde_json::to_string_pretty(&inventory)?)?;
    }

    Ok(())
}

#[laravel::test]
async fn terraform_gets_one_item_as_texts(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let token = token_of(&User::factory().create().await?, None).await?;

    let item = app
        .get(format!("/api/v1/terraform?kind=compute_node&id={}", two.acme_server.id))
        .token(&token)
        .await
        .assert_ok()
        .json();
    let item = item.as_object().cloned().unwrap_or_default();
    assert!(item.values().all(Value::is_string), "{item:?}");
    assert_eq!(item["name"], "web 1");
    assert_eq!(item["kind"], "compute_node");
    assert_eq!(item["client_ids"], two.acme.id.to_string());
    assert_eq!(item["fields.category"], "host");
    assert_eq!(item["fields.provider_ref"], "");
    assert!(
        item["links.environment_id"]
            .as_str()
            .is_some_and(|link| link.starts_with("environment:")),
        "{item:?}"
    );

    app.get("/api/v1/terraform?kind=compute_node&name=web%201")
        .token(&token)
        .await
        .assert_invalid(&["name"]);
    app.get(format!(
        "/api/v1/terraform?kind=compute_node&name=web%201&client={}",
        two.beta.id
    ))
    .token(&token)
    .await
    .assert_ok()
    .assert_json_path("id", two.beta_server.id.to_string());
    app.get("/api/v1/terraform?kind=compute_node&name=web%202")
        .token(&token)
        .await
        .assert_not_found();
    app.get("/api/v1/terraform?name=web%201")
        .token(&token)
        .await
        .assert_invalid(&["kind"]);

    Ok(())
}

#[laravel::test]
async fn the_other_answers_are_those_of_their_pages(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let viewer = limited_to(&[&two.acme], Role::Viewer).await?;
    let token = token_of(&viewer, None).await?;

    let problems = app.get("/api/v1/problems").token(&token).await.assert_ok().json();
    let page = app
        .get("/problems")
        .acting_as(&viewer)
        .await
        .assert_ok()
        .assert_inertia();
    assert_eq!(problems["problems"], page.prop("problems").cloned().unwrap_or_default());
    assert_eq!(problems["installation"], json!([]));

    let renewals = app.get("/api/v1/renewals").token(&token).await.assert_ok().json();
    let page = app
        .get("/renewals")
        .acting_as(&viewer)
        .await
        .assert_ok()
        .assert_inertia();
    for prop in ["subscriptions", "certificates", "costs"] {
        assert_eq!(renewals[prop], page.prop(prop).cloned().unwrap_or_default(), "{prop}");
    }

    let topology = app.get("/api/v1/topology").token(&token).await.assert_ok().json();
    let map = app.get("/api/topology").acting_as(&viewer).await.assert_ok().json();
    let pairs = |list: &Value, [first, second]: [&str; 2]| -> Vec<(Value, Value)> {
        list.as_array()
            .into_iter()
            .flatten()
            .map(|entry| (entry[first].clone(), entry[second].clone()))
            .collect()
    };
    assert_eq!(
        pairs(&topology["nodes"], ["id", "name"]),
        pairs(&map["items"], ["id", "title"])
    );
    assert_eq!(
        pairs(&topology["edges"], ["source", "target"]),
        pairs(&map["edges"], ["source", "target"])
    );
    let server = json!({ "kind": "compute_node", "id": two.acme_server.id });
    assert!(
        topology["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|node| node["item"] == server)
    );

    Ok(())
}

#[laravel::test]
async fn someone_makes_a_token_that_is_shown_once(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let two = two_clients().await?;
    let viewer = limited_to(&[&two.acme], Role::Viewer).await?;

    let response = app
        .post("/api-tokens")
        .acting_as(&viewer)
        .json(json!({
            "name": "Ansible produksi",
            "expires_in_days": 30,
            "clients": [{ "entity_type": "client", "id": two.acme.id }],
        }))
        .await;
    response.assert_ok().assert_header("cache-control", "no-store");
    let value = response.json()["token"].as_str().unwrap_or_default().to_owned();
    assert!(value.starts_with("l8_") && value.len() > 40, "{value}");

    let token = ApiToken::query().first_or_fail().await?;
    let hash: String = Sha256::digest(value.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(token.token_hash, hash);
    assert_eq!(token.expires_at, Some(laravel::now().timestamp() + 720.hours()));
    assert!(!token.sees_all_clients);

    let change = Change::query().first_or_fail().await?;
    assert_eq!(
        (change.subject_type, change.subject_id, change.action),
        (Some(SubjectType::User), Some(viewer.id), ChangeAction::Create)
    );
    assert_eq!(change.changed_by, viewer.name);

    app.get("/api/v1/inventory").token(&value).await.assert_ok();
    let response = app.get("/api-tokens").acting_as(&viewer).await;
    assert!(!response.text().contains(&value) && !response.text().contains(&token.token_hash));
    let page = response.assert_ok().assert_inertia();
    let listed = page.prop("tokens").cloned().unwrap_or_default();
    assert_eq!(listed[0]["name"], "Ansible produksi");
    assert_eq!(listed[0]["clients"], json!([{ "id": two.acme.id, "name": "Acme" }]));
    assert!(!listed[0]["last_used_at"].is_null());
    assert_eq!(
        page.prop("clients"),
        Some(&json!([{ "id": two.acme.id, "name": "Acme" }]))
    );

    Ok(())
}

#[laravel::test]
async fn someone_with_limits_narrows_a_token_only_to_clients_they_see(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let viewer = limited_to(&[&two.acme], Role::Viewer).await?;

    for clients in [
        json!([{ "entity_type": "client", "id": two.beta.id }]),
        json!([{ "entity_type": "project", "id": 1 }]),
        json!([]),
    ] {
        app.post("/api-tokens")
            .acting_as(&viewer)
            .json(json!({ "name": "skrip", "clients": clients }))
            .await
            .assert_status(422);
    }
    app.post("/api-tokens")
        .acting_as(&viewer)
        .json(json!({ "name": "" }))
        .await
        .assert_invalid(&["name"]);
    assert_eq!(ApiToken::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn only_its_owner_and_an_admin_take_a_token_back(app: Application) -> laravel::Result<()> {
    let owner = User::factory().viewer().create().await?;
    let other = User::factory().editor().create().await?;
    let admin = User::factory().create().await?;
    let (first, first_value) = ApiToken::issue(&owner, "satu", None, None).await?;
    let (second, second_value) = ApiToken::issue(&owner, "dua", None, None).await?;

    app.delete(format!("/api-tokens/{}", first.id))
        .acting_as(&other)
        .await
        .assert_not_found();
    let page = app.get("/api-tokens").acting_as(&other).await.assert_inertia();
    assert_eq!(page.prop("tokens"), Some(&json!([])));
    app.get("/api/v1/inventory").token(&first_value).await.assert_ok();

    app.delete(format!("/api-tokens/{}", first.id))
        .acting_as(&owner)
        .await
        .assert_redirect();
    app.get("/api/v1/inventory")
        .token(&first_value)
        .await
        .assert_status(401);

    let page = app.get("/api-tokens").acting_as(&admin).await.assert_inertia();
    assert_eq!(
        page.prop("tokens").map(|tokens| tokens[0]["owner"].clone()),
        Some(json!(owner.name))
    );
    app.delete(format!("/api-tokens/{}", second.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    app.get("/api/v1/inventory")
        .token(&second_value)
        .await
        .assert_status(401);

    let taken_back: Vec<(Option<u64>, String)> = Change::query()
        .filter(Change::action.eq(ChangeAction::Revoke))
        .get()
        .await?
        .into_iter()
        .map(|change| (change.subject_id, change.changed_by))
        .collect();
    assert_eq!(
        taken_back,
        vec![
            (Some(owner.id), owner.name.clone()),
            (Some(owner.id), admin.name.clone())
        ]
    );

    Ok(())
}

#[laravel::test]
async fn a_use_is_written_at_most_once_a_minute(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let (token, value) = ApiToken::issue(&User::factory().create().await?, "skrip", None, None).await?;
    let started = laravel::now().timestamp();
    let last_used = async || -> laravel::Result<_> { Ok(ApiToken::find_or_fail(token.id).await?.last_used_at) };

    app.get("/api/v1/terraform").token(&value).await.assert_status(422);
    assert_eq!(last_used().await?, Some(started));

    app.travel(30.seconds());
    app.get("/api/v1/terraform").token(&value).await.assert_status(422);
    assert_eq!(last_used().await?, Some(started));

    app.travel(31.seconds());
    app.get("/api/v1/terraform").token(&value).await.assert_status(422);
    assert_eq!(last_used().await?, Some(laravel::now().timestamp()));

    Ok(())
}

#[laravel::test]
async fn each_token_has_a_limit_per_minute(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let owner = User::factory().create().await?;
    let busy = token_of(&owner, None).await?;
    let other = token_of(&owner, None).await?;

    for _ in 0..120 {
        app.get("/api/v1/terraform").token(&busy).await.assert_status(422);
    }

    app.get("/api/v1/terraform").token(&busy).await.assert_status(429);
    app.get("/api/v1/terraform").token(&other).await.assert_status(422);
    app.travel(1.minutes());
    app.get("/api/v1/terraform").token(&busy).await.assert_status(422);

    Ok(())
}

fn with_sessions_in_the_database() -> Application {
    app::testing::configure()
        .with_env("SESSION_DRIVER", "database")
        .create()
}

/// A backup of Layer8 holds its sessions, so the value of a new token must never be kept in one.
#[laravel::test(app = with_sessions_in_the_database)]
async fn a_new_token_never_reaches_the_session(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let logged_in = app
        .post("/login")
        .json(json!({ "email": viewer.email, "password": "password" }))
        .await;
    logged_in.assert_redirect_to("/");

    let made = app
        .post("/api-tokens")
        .with_cookies_from(&logged_in)
        .json(json!({ "name": "cadangan" }))
        .await;
    made.assert_ok();
    let value = made.json()["token"].as_str().unwrap_or_default().to_owned();

    let sessions: Vec<String> = db::table("sessions").pluck("payload").await?;
    assert!(
        sessions.iter().any(|session| session.contains("_flash")),
        "{sessions:?}"
    );
    assert!(sessions.iter().all(|session| !session.contains(&value)));
    let next = app.get("/api-tokens").with_cookies_from(&logged_in).await;
    assert!(!next.text().contains(&value));

    Ok(())
}
