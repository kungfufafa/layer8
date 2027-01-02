use std::collections::{BTreeMap, BTreeSet};

use app::actions::{AccessInput, change_role, relate, remove_user, set_access};
use app::graph::{Graph, ProblemCode};
use app::http::handlers::api::problems::words;
use app::models::{
    ApiToken, Change, ChangeAction, Client, ComputeCategory, ComputeNode, DnsRecord, EntityType, Environment,
    EnvironmentClass, Lifecycle, Monitor, Project, RelationType, Role, ServerConnection, Subdomain, SubjectType, User,
};
use laravel::db;
use laravel::http::Method;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// Acme and Beta, each with a project and a server called "web 1". Acme's server is in production, and
/// Layer8 logs in to it over SSH.
struct Two {
    acme: Client,
    portal: Project,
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
        portal,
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

/// Every answer that `client` narrows, besides the one of a single item.
const WITH_A_CLIENT: [&str; 7] = [
    "inventory",
    "problems",
    "topology",
    "renewals",
    "ansible",
    "ssh-config",
    "prometheus-targets",
];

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
        .assert_json_path(
            "data.0.clients",
            json!([{ "kind": "client", "id": two.acme.id, "name": "Acme" }]),
        )
        .assert_json_path("data.0.fields.category", "host")
        .assert_json_path("data.0.fields.environment.kind", "environment")
        .assert_json_path("data.0.fields.environment.name", "Production")
        .assert_json_path("data.0.fields.addresses", json!(["203.0.113.10"]))
        .assert_json_missing_path("data.0.fields.environment_id")
        .assert_json_missing_path("data.0.client_ids");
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
async fn a_token_and_a_calendar_address_each_open_only_their_own_route(app: Application) -> laravel::Result<()> {
    let owner = User::factory().create().await?;
    let token = token_of(&owner, None).await?;
    let made = app.post("/calendar-feed").acting_as(&owner).await;
    made.assert_ok();
    let address = made.json()["url"].as_str().expect("the address").to_owned();
    let calendar = address
        .rsplit("token=")
        .next()
        .expect("a token in the address")
        .to_owned();

    app.get(format!("/calendar.ics?token={calendar}")).await.assert_ok();
    app.get("/api/v1/inventory").token(&token).await.assert_ok();

    for refused in [
        app.get(format!("/calendar.ics?token={token}")),
        app.get(format!("/calendar.ics?token={}", &token[3..])),
        app.get("/calendar.ics").token(&token),
    ] {
        refused.await.assert_status(404);
    }
    for refused in [
        app.get("/api/v1/inventory").token(&calendar),
        app.get("/api/v1/inventory").token(format!("l8_{calendar}")),
        app.get(format!("/api/v1/inventory?token={calendar}")),
    ] {
        refused.await.assert_status(401);
    }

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
        .assert_json_path("problems", json!([]));

    Ok(())
}

#[laravel::test]
async fn a_client_that_the_token_doesnt_see_answers_like_none(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let token = token_of(&limited_to(&[&two.acme], Role::Viewer).await?, None).await?;

    for path in WITH_A_CLIENT {
        let hidden = app
            .get(format!("/api/v1/{path}?client={}", two.beta.id))
            .token(&token)
            .await;
        let missing = app.get(format!("/api/v1/{path}?client=999999")).token(&token).await;
        hidden.assert_not_found();
        missing.assert_not_found();
        assert_eq!(hidden.text(), missing.text(), "{path}");
        for beyond in [u64::MAX, i64::MAX as u64 + 1] {
            let beyond = app.get(format!("/api/v1/{path}?client={beyond}")).token(&token).await;
            beyond.assert_not_found();
            assert_eq!(beyond.text(), missing.text(), "{path}");
        }
        app.get(format!("/api/v1/{path}?client={}", two.acme.id))
            .token(&token)
            .await
            .assert_ok();
    }

    Ok(())
}

#[laravel::test]
async fn a_filter_that_is_empty_or_wrong_is_refused(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let token = token_of(&User::factory().create().await?, None).await?;

    for path in WITH_A_CLIENT {
        for (query, field) in [
            ("client=", "client"),
            ("client=acme", "client"),
            ("client[]=1", "client[]"),
            ("clients=1", "clients"),
        ] {
            app.get(format!("/api/v1/{path}?{query}"))
                .token(&token)
                .await
                .assert_invalid(&[field]);
        }
        app.get(format!("/api/v1/{path}?client={}&client={}", two.acme.id, two.beta.id))
            .token(&token)
            .await
            .assert_invalid(&["client"]);
    }
    for query in [
        "per_page=0",
        "per_page=1001",
        "per_page=ten",
        "page=0",
        "page=-1",
        "page=",
    ] {
        let field = query.split('=').next().unwrap_or_default();
        app.get(format!("/api/v1/inventory?{query}"))
            .token(&token)
            .await
            .assert_invalid(&[field]);
    }
    app.get("/api/v1/terraform?kind=compute_node&id=one")
        .token(&token)
        .await
        .assert_invalid(&["id"]);

    let far = app
        .get(format!("/api/v1/inventory?per_page=1000&page={}", u64::MAX))
        .token(&token)
        .await
        .assert_ok()
        .json();
    assert_eq!(far["data"], serde_json::json!([]));
    assert!(far["next_page_url"].is_null());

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
        .assert_json_path("per_page", 1)
        .assert_json_path("current_page", 1)
        .assert_json_path("last_page", 2)
        .assert_json_path("data.0.id", two.acme_server.id)
        .assert_json_count_at("data", 1);
    let keys: BTreeSet<String> = first
        .json()
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, _)| key.clone())
        .collect();
    assert_eq!(
        keys,
        [
            "current_page",
            "data",
            "last_page",
            "next_page_url",
            "per_page",
            "total"
        ]
        .map(str::to_owned)
        .into()
    );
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
        .assert_json_path("data.0.id", two.beta_server.id)
        .assert_json_path("next_page_url", Value::Null);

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

/// A text as Ansible reads it from the mark that keeps it from being a template.
fn plain(value: &Value) -> Value {
    match value {
        Value::Object(object) if object.len() == 1 && object.contains_key("__ansible_unsafe") => {
            object["__ansible_unsafe"].clone()
        }
        Value::Object(object) => Value::Object(
            object
                .iter()
                .map(|(name, value)| (name.clone(), plain(value)))
                .collect(),
        ),
        Value::Array(values) => Value::Array(values.iter().map(plain).collect()),
        value => value.clone(),
    }
}

fn texts_in(value: &Value) -> Vec<&str> {
    match value {
        Value::String(text) => vec![text.as_str()],
        Value::Array(values) => values.iter().flat_map(texts_in).collect(),
        Value::Object(object) if object.contains_key("__ansible_unsafe") => Vec::new(),
        Value::Object(object) => object.values().flat_map(texts_in).collect(),
        _ => Vec::new(),
    }
}

/// The hosts of each group, and the hosts by their names, as Ansible lists them.
fn groups_and_hosts(inventory: &Value) -> (BTreeMap<String, BTreeSet<String>>, Map<String, Value>) {
    let groups = inventory
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, _)| *name != "_meta" && *name != "all")
        .map(|(name, group)| {
            let hosts = group["hosts"].as_array().into_iter().flatten();
            (
                name.clone(),
                hosts.filter_map(Value::as_str).map(str::to_owned).collect(),
            )
        })
        .collect();
    let hosts = inventory["_meta"]["hostvars"].as_object().cloned().unwrap_or_default();

    (groups, hosts)
}

/// Every name is one that Ansible takes, and no host is called as a group or as what Ansible keeps.
fn assert_names_apart(inventory: &Value) {
    let (groups, hosts) = groups_and_hosts(inventory);
    for group in groups.keys() {
        assert!(
            group
                .chars()
                .all(|char| char.is_ascii_lowercase() || char.is_ascii_digit() || char == '_'),
            "{group}"
        );
    }
    for host in hosts.keys() {
        assert!(
            host.chars()
                .all(|char| char.is_ascii_alphanumeric() || char == '.' || char == '-'),
            "{host}"
        );
        assert!(!host.starts_with(['-', '.']) && !groups.contains_key(host), "{host}");
        assert!(
            !["all", "ungrouped", "localhost", "_meta"].contains(&host.as_str()),
            "{host}"
        );
    }
    assert_eq!(
        inventory["all"]["children"],
        json!(
            ["ungrouped"]
                .into_iter()
                .chain(groups.keys().map(String::as_str))
                .collect::<Vec<_>>()
        )
    );
    assert!(texts_in(&inventory["_meta"]).is_empty() && texts_in(&inventory["all"]["vars"]).is_empty());
}

/// Names that Ansible could run a playbook as on another machine than the one meant.
const TEMPLATE: &str = "{{ lookup('pipe', 'touch layer8-pwned') }}";

#[laravel::test]
async fn ansible_gets_every_server_with_an_address_by_its_own_name(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let mut beta_server = two.beta_server.clone();
    update!(beta_server {
        attributes: json!({ "recorded_public_ip": "198.51.100.20" })
    })
    .await?;
    create!(ComputeNode {
        name: "gudang",
        category: ComputeCategory::Host,
        attributes: json!({ "recorded_public_ip": "198.51.100.30" }),
    })
    .await?;
    let foreign = create!(ComputeNode {
        name: "サーバー",
        category: ComputeCategory::Cluster,
        attributes: json!({ "recorded_public_ip": "198.51.100.40" }),
    })
    .await?;
    relate(&foreign, RelationType::BelongsToProject, &two.portal).await?;
    let without_address = create!(ComputeNode {
        name: "arsip",
        category: ComputeCategory::Host
    })
    .await?;
    let option = create!(ComputeNode {
        name: "bajakan",
        category: ComputeCategory::Host,
        attributes: json!({ "recorded_public_ip": "-oProxyCommand=touch layer8-pwned" }),
    })
    .await?;
    let tricky_client = create!(Client { name: TEMPLATE }).await?;
    let tricky_project = create!(Project {
        client: &tricky_client,
        name: TEMPLATE
    })
    .await?;
    let tricky = create!(ComputeNode {
        name: TEMPLATE,
        category: ComputeCategory::Host,
        attributes: json!({ "recorded_public_ip": "198.51.100.50" }),
    })
    .await?;
    relate(&tricky, RelationType::BelongsToProject, &tricky_project).await?;
    let token = token_of(&User::factory().create().await?, None).await?;

    let inventory = app.get("/api/v1/ansible").token(&token).await.assert_ok().json();
    assert_names_apart(&inventory);
    let (groups, hosts) = groups_and_hosts(&inventory);
    let acme_host = format!("web-1--{}", two.acme_server.id);
    let beta_host = format!("web-1--{}", two.beta_server.id);
    let foreign_host = format!("server--{}", foreign.id);
    assert_eq!(
        hosts.keys().map(String::as_str).collect::<BTreeSet<_>>(),
        BTreeSet::from([
            acme_host.as_str(),
            beta_host.as_str(),
            "gudang",
            foreign_host.as_str(),
            "lookup-pipe-touch-layer8-pwned"
        ])
    );
    let production = Environment::query().first_or_fail().await?;
    assert_eq!(
        plain(&hosts[&acme_host]),
        json!({
            "ansible_host": "203.0.113.10",
            "ansible_port": 2222,
            "ansible_user": "deploy",
            "layer8_item": { "kind": "compute_node", "id": two.acme_server.id, "name": "web 1" },
            "layer8_category": "host",
            "layer8_host_type": null,
            "layer8_environment": { "kind": "environment", "id": production.id, "name": "Production" },
            "layer8_clients": [{ "kind": "client", "id": two.acme.id, "name": "Acme" }],
            "layer8_projects": [{ "kind": "project", "id": two.portal.id, "name": "Acme / Portal" }],
            "layer8_apps": [],
            "layer8_addresses": ["203.0.113.10"],
        })
    );
    assert_eq!(plain(&hosts["gudang"])["layer8_clients"], json!([]));
    assert_eq!(
        plain(&inventory["all"]["vars"]),
        json!({ "layer8_without_address": [
            { "kind": "compute_node", "id": without_address.id, "name": "arsip" },
            { "kind": "compute_node", "id": option.id, "name": "bajakan" },
        ] })
    );
    assert_eq!(
        groups["client_acme"],
        BTreeSet::from([acme_host.clone(), foreign_host.clone()])
    );
    assert_eq!(groups["project_shop"], BTreeSet::from([beta_host.clone()]));
    assert_eq!(groups["environment_production"], BTreeSet::from([acme_host.clone()]));
    assert_eq!(groups["category_cluster"], BTreeSet::from([foreign_host.clone()]));
    assert!(
        groups
            .iter()
            .filter(|(name, _)| name.starts_with("client_") || name.starts_with("project_"))
            .all(|(_, hosts)| !hosts.contains("gudang"))
    );
    assert_eq!(
        groups["client_lookup_pipe_touch_layer8_pwned"],
        BTreeSet::from(["lookup-pipe-touch-layer8-pwned".to_owned()])
    );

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

/// Names of people that try to be one another, as servers, clients, projects, and environments.
const LOOKALIKES: [&str; 18] = [
    "web 1",
    "web-1",
    "web_1",
    "web--1",
    "Web 1",
    "web.1",
    "-web-1",
    "web-1-",
    "web-1--2",
    "web_1__2",
    "all",
    "ungrouped",
    "localhost",
    "_meta",
    "client_acme",
    "サーバー",
    "----",
    "a b 2",
];

#[laravel::test]
async fn no_name_leads_ansible_to_another_server(app: Application) -> laravel::Result<()> {
    let mut servers = BTreeMap::new();
    for (index, name) in LOOKALIKES.iter().enumerate() {
        let client = create!(Client { name: *name }).await?;
        let project = create!(Project {
            client: &client,
            name: LOOKALIKES[(index + 1) % LOOKALIKES.len()]
        })
        .await?;
        let environment = create!(Environment {
            // An environment's name is unique, and MySQL takes "Web 1" and "web 1" for one name.
            name: LOOKALIKES[(index + 2) % LOOKALIKES.len()].replace("Web 1", "web:1"),
            class: EnvironmentClass::Prod
        })
        .await?;
        let address = format!("198.51.100.{}", index + 1);
        let server = create!(ComputeNode {
            name: LOOKALIKES[(index + 3) % LOOKALIKES.len()],
            category: ComputeCategory::Host,
            environment: &environment,
            attributes: json!({ "recorded_public_ip": address }),
        })
        .await?;
        relate(&server, RelationType::BelongsToProject, &project).await?;
        servers.insert(server.id, (address, client.id, project.id, environment.id));
    }
    let token = token_of(&User::factory().create().await?, None).await?;

    let inventory = app.get("/api/v1/ansible").token(&token).await.assert_ok().json();
    assert_names_apart(&inventory);
    let (groups, hosts) = groups_and_hosts(&inventory);
    assert_eq!(hosts.len(), servers.len());

    let mut members: BTreeMap<(&str, u64), BTreeSet<String>> = BTreeMap::new();
    for (host, vars) in &hosts {
        let vars = plain(vars);
        let id = vars["layer8_item"]["id"].as_u64().unwrap_or_default();
        let (address, client, project, environment) = &servers[&id];
        assert_eq!(vars["ansible_host"], json!(address), "{host}");
        for item in [
            ("client", *client),
            ("project", *project),
            ("environment", *environment),
        ] {
            members.entry(item).or_default().insert(host.clone());
        }
    }
    let ids: BTreeSet<u64> = hosts
        .values()
        .filter_map(|vars| plain(vars)["layer8_item"]["id"].as_u64())
        .collect();
    assert_eq!(ids, servers.keys().copied().collect());

    for prefix in ["client", "project", "environment"] {
        let of_prefix: Vec<&BTreeSet<String>> = groups
            .iter()
            .filter(|(name, _)| name.starts_with(&format!("{prefix}_")))
            .map(|(_, hosts)| hosts)
            .collect();
        let expected: Vec<&BTreeSet<String>> = members
            .iter()
            .filter(|((kind, _), _)| *kind == prefix)
            .map(|(_, hosts)| hosts)
            .collect();
        assert_eq!(of_prefix.len(), expected.len(), "{prefix}");
        for hosts in expected {
            assert!(
                of_prefix.contains(&hosts),
                "{prefix}: {hosts:?} has no group of its own"
            );
        }
    }

    Ok(())
}

/// A server in no project, entered over SSH when `login` is given.
async fn server(name: &str, address: Option<&str>, login: Option<(&str, u16, &str)>) -> laravel::Result<ComputeNode> {
    let server = create!(ComputeNode {
        name,
        category: ComputeCategory::Host,
        attributes: address.map_or(json!({}), |address| json!({ "recorded_public_ip": address })),
    })
    .await?;
    if let Some((host, port, username)) = login {
        create!(ServerConnection {
            compute_node_id: server.id,
            host,
            port,
            username,
            host_key: "ssh-ed25519 AAAARAHASIA",
        })
        .await?;
    }

    Ok(server)
}

#[laravel::test]
async fn ssh_gets_every_server_in_use_under_a_name_of_its_own(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let token = token_of(&User::factory().create().await?, None).await?;
    let same = server("WEB_1", None, Some(("2001:DB8:0:0::1", 22, "root"))).await?;
    server("Arsip", Some("198.51.100.7"), None).await?;
    server("Tanpa alamat", None, None).await?;
    let mut gone = server("Lama", None, Some(("198.51.100.9", 22, "root"))).await?;
    update!(gone {
        lifecycle: Lifecycle::Decommissioned
    })
    .await?;

    let response = app.get("/api/v1/ssh-config").token(&token).await;
    response
        .assert_ok()
        .assert_header("content-type", "text/plain; charset=utf-8");
    let (acme, same) = (two.acme_server.id, same.id);
    // They're in the order of their names as text, where `--101` comes before `--99`.
    let mut of_web = [
        format!("Host web-1--{acme}\n    HostName 203.0.113.10\n    Port 2222\n    User deploy\n"),
        format!("Host web-1--{same}\n    HostName 2001:db8::1\n    Port 22\n    User root\n"),
    ];
    of_web.sort();
    assert_eq!(
        response.text(),
        format!("Host arsip\n    HostName 198.51.100.7\n\n{}", of_web.join("\n"))
    );

    let of_acme = app
        .get(format!("/api/v1/ssh-config?client={}", two.acme.id))
        .token(&token)
        .await;
    assert_eq!(
        of_acme.text(),
        "Host web-1\n    HostName 203.0.113.10\n    Port 2222\n    User deploy\n"
    );

    Ok(())
}

#[laravel::test]
async fn nothing_that_a_server_says_adds_a_line_to_an_ssh_config(app: Application) -> laravel::Result<()> {
    let token = token_of(&User::factory().create().await?, None).await?;
    for (index, (host, port, username)) in [
        ("198.51.100.1\n    ProxyCommand id", 22, "root"),
        ("-oProxyCommand=id", 22, "root"),
        ("*.example.com", 22, "root"),
        ("web?.example.com", 22, "root"),
        ("!web.example.com", 22, "root"),
        ("%h.example.com", 22, "root"),
        ("web.example.com #", 22, "root"),
        ("\"web.example.com\"", 22, "root"),
        ("web\\example.com", 22, "root"),
        ("web\u{212a}.example.com", 22, "root"),
        ("fe80::1%eth0", 22, "root"),
        ("web..example.com", 22, "root"),
        ("198.51.100.2", 0, "root"),
        ("198.51.100.3", 22, "root\n    ProxyCommand id"),
        ("198.51.100.4", 22, "-oProxyCommand=id"),
        ("198.51.100.5", 22, "%r"),
        ("198.51.100.6", 22, ""),
    ]
    .into_iter()
    .enumerate()
    {
        server(&format!("salah {index}"), None, Some((host, port, username))).await?;
    }
    server(
        "x\n    ProxyCommand id # * ?",
        None,
        Some(("db.example.com", 22, "root")),
    )
    .await?;

    let config = app.get("/api/v1/ssh-config").token(&token).await.assert_ok().text();
    assert_eq!(
        config,
        "Host x-proxycommand-id\n    HostName db.example.com\n    Port 22\n    User root\n"
    );

    Ok(())
}

#[laravel::test]
async fn prometheus_gets_the_host_and_port_of_what_is_watched(app: Application) -> laravel::Result<()> {
    let token = token_of(&User::factory().create().await?, None).await?;
    let site = create!(Subdomain {
        hostname: "shop.example.com"
    })
    .await?;
    create!(DnsRecord {
        subdomain_id: site.id,
        record_type: "A",
        target: "192.0.2.10"
    })
    .await?;
    let by_address = server("vps 1", None, Some(("2001:db8::1", 2222, "deploy"))).await?;
    let of_site = create!(Monitor { subdomain_id: site.id }).await?;
    let of_server = create!(Monitor {
        compute_node_id: by_address.id
    })
    .await?;
    let mut expected = vec![
        json!({ "targets": ["shop.example.com:443"], "labels": {
            "layer8_monitor_id": of_site.id.to_string(), "layer8_kind": "host",
            "layer8_entity_type": "subdomain", "layer8_entity_id": site.id.to_string(),
        } }),
        json!({ "targets": ["[2001:db8::1]:2222"], "labels": {
            "layer8_monitor_id": of_server.id.to_string(), "layer8_kind": "port",
            "layer8_entity_type": "compute_node", "layer8_entity_id": by_address.id.to_string(),
        } }),
    ];
    for (address, target) in [
        (
            "https://api.example.com/health?token=rahasia#rahasia",
            Some(("site", "api.example.com:443")),
        ),
        ("http://api.example.com:8080/up", Some(("site", "api.example.com:8080"))),
        ("http://[2001:db8::2]/", Some(("site", "[2001:db8::2]:80"))),
        ("https://user:rahasia@api.example.com/", None),
        ("ftp://files.example.com/", None),
        ("https://*.example.com/", None),
        ("192.0.2.10:5432", Some(("port", "192.0.2.10:5432"))),
        ("[2001:db8::3]:5432", Some(("port", "[2001:db8::3]:5432"))),
        ("db.example.com:0", None),
        ("db.example.com:99999", None),
        ("db example.com:22", None),
    ] {
        let monitor = create!(Monitor {
            name: "rahasia",
            address,
            failure: "rahasia"
        })
        .await?;
        if let Some((kind, target)) = target {
            expected.push(json!({ "targets": [target], "labels": {
                "layer8_monitor_id": monitor.id.to_string(), "layer8_kind": kind,
            } }));
        }
    }
    create!(Monitor {
        name: "Dijeda",
        address: "https://dijeda.example.com/",
        is_paused: true
    })
    .await?;

    let response = app.get("/api/v1/prometheus-targets").token(&token).await;
    response.assert_ok();
    assert_eq!(response.json(), json!(expected));
    assert!(!response.text().contains("rahasia"));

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
    assert_eq!(item["clients"], format!("client:{}", two.acme.id));
    assert_eq!(item["fields.category"], "host");
    assert_eq!(item["fields.provider_ref"], "");
    assert_eq!(item["fields.addresses"], "203.0.113.10");
    assert!(
        item["fields.environment"]
            .as_str()
            .is_some_and(|environment| environment.starts_with("environment:")),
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
    for name in ["Portal", "Acme%20%2F%20Portal"] {
        app.get(format!("/api/v1/terraform?kind=project&name={name}"))
            .token(&token)
            .await
            .assert_ok()
            .assert_json_path("name", "Acme / Portal");
    }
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
async fn problems_and_the_map_are_those_of_their_pages(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let viewer = limited_to(&[&two.acme], Role::Viewer).await?;
    let token = token_of(&viewer, None).await?;

    let answer = app.get("/api/v1/problems").token(&token).await.assert_ok().json();
    let page = app
        .get("/problems")
        .acting_as(&viewer)
        .await
        .assert_ok()
        .assert_inertia();
    let shown = page.prop("problems").cloned().unwrap_or_default();
    let shown = shown.as_array().cloned().unwrap_or_default();
    let told = answer["problems"].as_array().cloned().unwrap_or_default();
    assert!(!shown.is_empty());
    assert_eq!(told.len(), shown.len());
    for (told, shown) in told.iter().zip(&shown) {
        let code: ProblemCode = serde_json::from_value(shown["code"].clone())?;
        let kind: EntityType = serde_json::from_value(shown["entity"]["entity_type"].clone())?;
        let words = words::of(
            code,
            kind,
            shown["label"].as_str().unwrap_or_default(),
            shown["host"].as_str(),
            shown["values"].as_object().unwrap_or(&Map::new()),
            shown["has_hidden_cause"] == true,
        );
        assert_eq!(told["code"], shown["code"]);
        assert_eq!(told["severity"], shown["severity"]);
        assert_eq!(told["item"]["kind"], shown["entity"]["entity_type"]);
        assert_eq!(told["item"]["id"], shown["entity"]["id"]);
        assert_eq!(
            (told["title"].as_str(), told["text"].as_str()),
            (Some(words.title.as_str()), Some(words.text.as_str()))
        );
        assert_eq!(
            told["runbook"],
            format!(
                "https://github.com/kungfufafa/layer8/blob/main/docs/masalah.md#{}",
                shown["code"].as_str().unwrap_or_default()
            )
        );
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
        pairs(&topology["nodes"], ["id", "type"]),
        pairs(&map["items"], ["id", "kind"])
    );
    assert_eq!(
        pairs(&topology["edges"], ["source", "target"]),
        pairs(&map["edges"], ["source", "target"])
    );
    let server = json!({ "kind": "compute_node", "id": two.acme_server.id, "name": "web 1" });
    assert!(
        topology["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|node| node["item"] == server)
    );
    assert!(!topology.to_string().contains("Beta"));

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

    let page = app.get("/api-tokens").acting_as(&admin).await.assert_inertia();
    assert_eq!(page.prop("tokens"), Some(&json!([])));
    app.delete(format!("/api-tokens/{}", second.id))
        .acting_as(&admin)
        .await
        .assert_not_found();
    let page = app.get("/api-tokens").acting_as(&owner).await.assert_inertia();
    let told = page.prop("tokens").map(|tokens| tokens[0].clone()).unwrap_or_default();
    assert_eq!(
        (told["name"].clone(), told["revoked_by"].clone()),
        (json!("dua"), json!(admin.name))
    );
    assert!(told["revoked_at"].is_string());
    app.delete(format!("/api-tokens/{}", second.id))
        .acting_as(&owner)
        .await
        .assert_redirect();
    assert_eq!(ApiToken::query().count().await?, 0);

    let taken_back: Vec<(Option<u64>, String)> = Change::query()
        .filter(Change::action.eq(ChangeAction::Revoke))
        .order_by(Change::id)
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
