use std::collections::BTreeSet;

use app::actions::relate;
use app::ai::agents::Assistant;
use app::graph::Graph;
use app::models::{
    Access, App, BackupDestination, Certificate, Change, ChangeAction, Client, ComputeCategory, ComputeNode,
    DataResource, DataStore, Deployment, DestinationKind, DnsRecord, Domain, EntityKey, EntityType, Environment,
    ExternalService, Hop, HopCategory, HopListener, HopRule, Ip, Limits, Network, Policy, Project, RelationType, Role,
    StorageAbility, StoragePermission, Subdomain, User, Workload,
};
use app::seeders;
use laravel::db::{self, col, values};
use laravel::http::Method;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use regex::Regex;
use serde_json::Value;

/// Client A, which the person with limits may see. Client B is everything that the inventory seeder
/// makes, and shares its hypervisor with A.
struct Alfa {
    client: Client,
    project: Project,
    server: ComputeNode,
    hypervisor: ComputeNode,
}

async fn two_clients() -> laravel::Result<Alfa> {
    seeders::inventory().await?;

    let production = Environment::query()
        .filter(Environment::name.eq("Production"))
        .first_or_fail()
        .await?;
    let client = create!(Client { name: "Klien Alfa" }).await?;
    let project = create!(Project {
        client: &client,
        name: "Alfa Web"
    })
    .await?;
    let domain = create!(Domain { name: "alfa.example" }).await?;
    let subdomain = create!(Subdomain {
        hostname: "www.alfa.example",
        domain: &domain
    })
    .await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "198.51.100.77"
    })
    .await?;
    let network = create!(Network {
        name: "Alfa LAN",
        cidr: "198.51.100.64/26"
    })
    .await?;
    let ip = create!(Ip {
        address: "198.51.100.77",
        network: &network
    })
    .await?;
    let server = create!(ComputeNode {
        name: "alfa-vm",
        category: ComputeCategory::Host,
        environment: &production,
    })
    .await?;
    let app = create!(App {
        service_name: "www.alfa.example"
    })
    .await?;
    let deployment = create!(Deployment {
        app: &app,
        environment: &production
    })
    .await?;
    let workload = create!(Workload {
        deployment: &deployment,
        role: "web"
    })
    .await?;
    let store = create!(DataStore {
        name: "alfa-db",
        kind: "postgresql"
    })
    .await?;
    create!(DataResource {
        store: &store,
        name: "alfa",
        kind: "database"
    })
    .await?;
    let proxy = create!(Hop {
        name: "alfa-proxy",
        category: HopCategory::Proxy
    })
    .await?;
    let listener = create!(HopListener {
        hop: &proxy,
        ip: &ip,
        port: 443u16
    })
    .await?;
    create!(HopRule {
        listener: &listener,
        match_host: "www.alfa.example",
        target_workload: &workload
    })
    .await?;
    create!(Certificate {
        listener: &listener,
        hostnames: "www.alfa.example"
    })
    .await?;
    let service = create!(ExternalService {
        name: "Alfa Mail",
        kind: "mail"
    })
    .await?;
    let policy = create!(Policy {
        name: "Alfa firewall",
        category: "firewall"
    })
    .await?;

    relate(&domain, RelationType::BelongsToProject, &project).await?;
    relate(&network, RelationType::BelongsToProject, &project).await?;
    relate(&server, RelationType::BelongsToProject, &project).await?;
    relate(&app, RelationType::BelongsToProject, &project).await?;
    relate(&store, RelationType::BelongsToProject, &project).await?;
    relate(&proxy, RelationType::BelongsToProject, &project).await?;
    relate(&service, RelationType::BelongsToProject, &project).await?;
    relate(&policy, RelationType::BelongsToProject, &project).await?;
    relate(&workload, RelationType::RunsOn, &server).await?;

    let hypervisor = ComputeNode::query()
        .filter(ComputeNode::name.eq("hypervisor-1"))
        .first_or_fail()
        .await?;
    relate(&hypervisor, RelationType::BelongsToProject, &project).await?;
    let runs_on_it = ComputeNode::query()
        .filter(ComputeNode::name.eq("vm-app-1"))
        .first_or_fail()
        .await?;
    Change::record(&runs_on_it, ChangeAction::Update, "vm-app-1 was updated.").await?;

    Ok(Alfa {
        client,
        project,
        server,
        hypervisor,
    })
}

async fn limited_to(client: &Client, role: Role) -> laravel::Result<User> {
    let user = person(role).await?;
    let mut user = user;
    update!(user {
        sees_all_clients: false
    })
    .await?;
    user.clients().attach(client.id).await?;

    Ok(user)
}

/// Someone whose own email address, which every page shows them, names none of the example domains.
async fn person(role: Role) -> laravel::Result<User> {
    let mut user = User::factory().create().await?;
    let email = format!("{}-{}@alfa.example", json!(role).as_str().unwrap_or_default(), user.id);
    update!(user { role, email }).await?;

    Ok(user)
}

fn limits_of(client: &Client) -> Limits {
    Limits {
        clients: BTreeSet::from([client.id]),
        projects: BTreeSet::new(),
    }
}

/// What gives away an item that someone may not see: its name, its address, or its id in a key.
struct Secrets {
    words: Vec<String>,
    keys: Vec<Regex>,
}

impl Secrets {
    async fn hidden_from(client: &Client) -> laravel::Result<Self> {
        let graph = Graph::load().await?;
        let scope = graph.scope(&limits_of(client));
        // A shared provider's link to its panel at example.com doesn't give away the domain example.com...
        let seen: String = graph
            .keys()
            .filter(|key| scope.sees(*key))
            .map(|key| format!("{} {}", json!(graph.row(key)), graph.label(key)))
            .collect();
        let hidden: Vec<EntityKey> = graph.keys().filter(|key| !scope.sees(*key)).collect();
        let words = hidden
            .iter()
            .flat_map(|key| words_of(&graph, *key))
            .filter(|word| word.len() >= 4 && !seen.contains(word.as_str()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let keys = hidden
            .iter()
            .flat_map(|key| {
                let (name, id) = (key.entity_type.name(), key.id);
                [
                    format!(r"(^|[^a-z_]){name}:{id}([^0-9]|$)"),
                    format!(r#""entity_type":"{name}","id":{id}([^0-9]|$)"#),
                ]
            })
            .map(|pattern| Regex::new(&pattern).expect("a valid pattern"))
            .collect();

        Ok(Self { words, keys })
    }

    fn found_in(&self, text: &str) -> Vec<String> {
        let words = self.words.iter().filter(|word| text.contains(word.as_str())).cloned();
        let keys = self
            .keys
            .iter()
            .filter(|key| key.is_match(text))
            .map(|key| key.as_str().to_owned());

        words.chain(keys).collect()
    }
}

/// The label of an item and the columns that name or address it.
fn words_of(graph: &Graph, key: EntityKey) -> Vec<String> {
    let row = graph.row(key).cloned().unwrap_or_default();
    let columns = [
        "name",
        "hostname",
        "service_name",
        "address",
        "target",
        "match_host",
        "cidr",
        "plan_name",
    ];

    columns
        .iter()
        .filter_map(|column| row[*column].as_str().map(str::to_owned))
        .chain([graph.label(key)])
        .collect()
}

fn page_text(response: &laravel::testing::TestResponse) -> String {
    response
        .text()
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&#39;", "'")
        .replace("&#x2F;", "/")
        .replace("&#47;", "/")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace(r"\/", "/")
}

/// Every route, as its method and URI, from the router itself, so that a new one is walked too.
fn routes(app: &Application) -> Vec<(Method, String)> {
    app.routes()
        .iter()
        .flat_map(|route| {
            route
                .methods
                .iter()
                .filter(|method| *method != "HEAD")
                .filter_map(|method| Some((Method::from_bytes(method.as_bytes()).ok()?, route.uri.clone())))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Fills the parameters of a route with the ids of items of B, where the parameter is a kind of item.
async fn of_b(uri: &str, client: &Client) -> laravel::Result<String> {
    let graph = Graph::load().await?;
    let scope = graph.scope(&limits_of(client));
    let placeholder = Regex::new(r"\{(\w+)\}")?;

    Ok(placeholder
        .replace_all(uri, |captures: &regex::Captures| {
            let hidden = EntityType::all()
                .find(|entity_type| entity_type.name() == &captures[1])
                .and_then(|entity_type| {
                    graph
                        .keys()
                        .find(|key| key.entity_type == entity_type && !scope.sees(*key))
                });

            hidden.map_or("1".to_owned(), |key| key.id.to_string())
        })
        .into_owned())
}

#[laravel::test]
async fn someone_with_limits_sees_nothing_of_another_client_on_any_page(app: Application) -> laravel::Result<()> {
    let _http = laravel::http::client::fake().prevent_stray_requests();
    let alfa = two_clients().await?;
    let secrets = Secrets::hidden_from(&alfa.client).await?;
    assert!(
        secrets.words.iter().any(|word| word == "vm-app-1"),
        "{:?}",
        secrets.words
    );
    assert!(secrets.words.iter().any(|word| word == "Klien Contoh"));

    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let b_domain = Domain::query()
        .filter(Domain::name.eq("example.com"))
        .first_or_fail()
        .await?;
    let mut pages: Vec<String> = Vec::new();
    for (method, uri) in routes(&app) {
        if method == Method::GET {
            pages.push(of_b(&uri, &alfa.client).await?);
        }
    }
    pages.extend([
        format!("/zone-checks?domain={}", b_domain.id),
        "/topology?project=portal".to_owned(),
        "/api/topology?project=portal".to_owned(),
        "/api/topology/view?project=portal".to_owned(),
        "/api/topology/mermaid".to_owned(),
    ]);

    for user in [&viewer, &editor] {
        for page in &pages {
            let response = app.get(page).acting_as(user).await;
            // The page repeats its own address, which names what was asked for...
            let found = secrets.found_in(&page_text(&response).replace(page.as_str(), ""));

            assert!(
                found.is_empty(),
                "{page} shows another client to {:?}: {found:?}",
                user.role
            );
        }
    }

    Ok(())
}

#[laravel::test]
async fn nothing_of_another_client_can_be_changed_through_any_route(app: Application) -> laravel::Result<()> {
    let _http = laravel::http::client::fake().prevent_stray_requests();
    let alfa = two_clients().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let graph = Graph::load().await?;
    let scope = graph.scope(&limits_of(&alfa.client));
    let hidden_of = |entity_type: EntityType| {
        graph
            .keys()
            .find(|key| key.entity_type == entity_type && !scope.sees(*key))
    };
    let portal = Project::query()
        .filter(Project::name.eq("Portal"))
        .first_or_fail()
        .await?;

    // Every foreign key and list of items that a form can send, all pointing at B...
    let mut body = json!({
        "project_id": portal.id,
        "entity_type": "domain",
        "ids": [hidden_of(EntityType::Domain).map(|key| key.id)],
        "entities": [hidden_of(EntityType::ComputeNode)],
        "details": {
            "lifecycle": "active",
            "links": [{ "rel_type": "belongs_to_project", "targets": [{ "entity_type": "project", "id": portal.id }] }],
        },
    });
    for parent in EntityType::all() {
        for child in parent.children() {
            if let Some(key) = hidden_of(parent) {
                body[child.foreign_key] = json!(key.id);
            }
        }
    }
    for (field, entity_type) in [
        ("compute_node_id", EntityType::ComputeNode),
        ("data_store_id", EntityType::DataStore),
    ] {
        body[field] = json!(hidden_of(entity_type).map(|key| key.id));
    }

    let before = snapshot().await?;
    let placeholder = Regex::new(r"\{(\w+)\}")?;
    let own_of = |name: &str| {
        EntityType::all()
            .find(|entity_type| entity_type.name() == name)
            .and_then(|entity_type| {
                graph
                    .keys()
                    .find(|key| key.entity_type == entity_type && scope.may_change(*key))
            })
    };

    for (method, uri) in routes(&app) {
        if method == Method::GET {
            continue;
        }
        let in_route = of_b(&uri, &alfa.client).await?;
        let own_route = placeholder
            .replace_all(&uri, |captures: &regex::Captures| {
                own_of(&captures[1]).map_or("1".to_owned(), |key| key.id.to_string())
            })
            .into_owned();

        for target in [in_route, own_route] {
            let status = app
                .request(method.clone(), &target)
                .acting_as(&editor)
                .json(body.clone())
                .await
                .status();

            assert_eq!(
                snapshot().await?,
                before,
                "{method} {target} changed something and answered {status}"
            );
        }
    }

    Ok(())
}

/// Everything in the inventory and its history, to tell whether a request changed any of it.
async fn snapshot() -> laravel::Result<(Vec<Value>, u64)> {
    let graph = Graph::load().await?;
    let rows = EntityType::all()
        .flat_map(|entity_type| graph.rows(entity_type).to_vec())
        .chain(graph.relations.iter().map(|relation| json!(relation)))
        .collect();

    Ok((rows, Change::query().count().await?))
}

#[laravel::test]
async fn a_shared_server_is_seen_but_not_what_another_client_runs_on_it(_app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let graph = Graph::load().await?;
    let scope = graph.scope(&limits_of(&alfa.client));
    let named = |name: &str| {
        let server = graph.compute_nodes.iter().find(|server| server.name == name);
        EntityKey::from(server.expect("the server exists"))
    };
    let proxy = graph
        .hops
        .iter()
        .find(|hop| hop.name == "proxy-production")
        .expect("the proxy exists");

    assert!(scope.sees((&alfa.hypervisor).into()));
    assert!(!scope.may_change((&alfa.hypervisor).into()));
    assert!(!scope.sees(named("vm-app-1")));
    assert!(!scope.sees(proxy.into()));
    assert!(scope.may_change((&alfa.server).into()));

    let part = Graph::load_for(&Access {
        role: Role::Viewer,
        limits: Some(limits_of(&alfa.client)),
        storages: Default::default(),
    })
    .await?;
    let projects = part.effective_projects(EntityKey::from(&alfa.hypervisor)).ids;
    assert_eq!(projects, BTreeSet::from([alfa.project.id]));
    assert!(
        part.relations
            .iter()
            .all(|relation| part.row(relation.to_key()).is_some())
    );

    Ok(())
}

#[laravel::test]
async fn an_item_without_a_project_is_hidden_from_someone_with_limits(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let firewall = Hop::query().filter(Hop::name.eq("fw-edge")).first_or_fail().await?;
    let graph = Graph::load().await?;

    assert!(graph.effective_projects(EntityKey::from(&firewall)).ids.is_empty());
    assert!(!graph.scope(&limits_of(&alfa.client)).sees((&firewall).into()));

    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    let everyone = person(Role::Viewer).await?;
    let hops = |user: &User| app.get("/hops").acting_as(user);

    let seen = page_text(&hops(&viewer).await);
    assert!(seen.contains("alfa-proxy") && !seen.contains("fw-edge"));
    assert!(page_text(&hops(&everyone).await).contains("fw-edge"));

    Ok(())
}

#[laravel::test]
async fn everyone_who_existed_before_keeps_seeing_every_client(_app: Application) -> laravel::Result<()> {
    db::table("users")
        .insert(values! {
            name: "Sari",
            email: "sari@example.com",
            password: "x",
            role: "viewer",
            created_at: laravel::now(),
            updated_at: laravel::now(),
        })
        .await?;
    let sari = User::query()
        .filter(User::email.eq("sari@example.com"))
        .first_or_fail()
        .await?;

    assert!(sari.sees_all_clients);
    assert!(Access::of(&sari).await?.sees_every_client());

    Ok(())
}

#[laravel::test]
async fn a_new_person_who_isnt_an_admin_gets_a_choice_of_clients(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let admin = User::factory().create().await?;
    let person = |access: Value| {
        json!({
            "name": "Sari",
            "email": "sari@example.com",
            "role": "viewer",
            "password": "kata sandi aman",
            "access": access,
        })
    };

    app.post("/users")
        .acting_as(&admin)
        .json(person(json!({ "sees_all_clients": null })))
        .await
        .assert_invalid(&["access.sees_all_clients"]);
    assert!(
        !User::query()
            .filter(User::email.eq("sari@example.com"))
            .exists()
            .await?
    );

    app.post("/users")
        .acting_as(&admin)
        .json(person(
            json!({ "sees_all_clients": false, "client_ids": [alfa.client.id] }),
        ))
        .await
        .assert_redirect();
    let sari = User::query()
        .filter(User::email.eq("sari@example.com"))
        .first_or_fail()
        .await?;
    let access = Access::of(&sari).await?;

    assert_eq!(
        access.limits.map(|limits| limits.clients),
        Some(BTreeSet::from([alfa.client.id]))
    );

    Ok(())
}

#[laravel::test]
async fn an_admin_limits_a_viewer_who_then_sees_only_their_client(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let admin = User::factory().create().await?;
    let viewer = person(Role::Viewer).await?;

    let label = |name: &str| format!(r#""label":"{name}""#);
    assert!(page_text(&app.get("/domains").acting_as(&viewer).await).contains(&label("example.org")));

    app.put(format!("/users/{}/access", viewer.id))
        .acting_as(&admin)
        .json(json!({ "sees_all_clients": false, "client_ids": [alfa.client.id] }))
        .await
        .assert_redirect();

    // Logging in reads the person again, which acting_as doesn't...
    let viewer = User::find_or_fail(viewer.id).await?;
    let domains = page_text(&app.get("/domains").acting_as(&viewer).await);
    assert!(domains.contains(&label("alfa.example")));
    assert!(!domains.contains(&label("example.org")) && !domains.contains(&label("example.net")));
    app.get("/syncs").acting_as(&viewer).await.assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn what_someone_with_limits_saves_has_to_stay_within_their_clients(app: Application) -> laravel::Result<()> {
    let client = create!(Client { name: "Klien Alfa" }).await?;
    let project = create!(Project {
        client: &client,
        name: "Alfa Web"
    })
    .await?;
    let editor = limited_to(&client, Role::Editor).await?;
    let domain = |name: &str, projects: Vec<u64>| {
        json!({
            "name": name,
            "renewal": {},
            "details": {
                "lifecycle": "active",
                "links": [{
                    "rel_type": "belongs_to_project",
                    "targets": projects.iter().map(|id| json!({ "entity_type": "project", "id": id })).collect::<Vec<_>>(),
                }],
            },
        })
    };
    let exists = async |name: &str| Domain::query().filter(Domain::name.eq(name)).exists().await;

    app.post("/domains")
        .acting_as(&editor)
        .json(domain("example.com", vec![]))
        .await
        .assert_invalid(&["projects"]);
    assert!(!exists("example.com").await?);

    app.post("/domains")
        .acting_as(&editor)
        .json(domain("example.net", vec![project.id]))
        .await
        .assert_redirect();
    assert!(exists("example.net").await?);

    let saved = Domain::query()
        .filter(Domain::name.eq("example.net"))
        .first_or_fail()
        .await?;
    app.put(format!("/domains/{}", saved.id))
        .acting_as(&editor)
        .json(domain("example.net", vec![]))
        .await
        .assert_invalid(&["projects"]);
    assert!(!Graph::load().await?.direct_projects(EntityKey::from(&saved)).is_empty());

    Ok(())
}

#[laravel::test]
async fn problems_are_worked_out_on_the_whole_graph(_app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let whole = Graph::load().await?;
    let part = Graph::load_for(&Access {
        role: Role::Viewer,
        limits: Some(limits_of(&alfa.client)),
        storages: Default::default(),
    })
    .await?;
    let truth: BTreeSet<_> = whole
        .problems(&whole.paths())
        .into_iter()
        .map(|problem| (problem.code, problem.entity, problem.host))
        .collect();

    for problem in part.problems(&part.paths()) {
        assert!(part.row(problem.entity).is_some());
        assert!(truth.contains(&(problem.code, problem.entity, problem.host)));
    }

    Ok(())
}

#[laravel::test]
async fn the_ai_of_someone_with_limits_only_knows_their_clients(_app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let access = Access {
        role: Role::Editor,
        limits: Some(limits_of(&alfa.client)),
        storages: Default::default(),
    };
    let assistant = Assistant::new("Beranda".to_owned(), None, "Asia/Jakarta".to_owned(), access).await?;
    let graph = assistant.graph();

    assert!(graph.domains.iter().all(|domain| domain.name == "alfa.example"));
    assert!(
        laravel::ai::Agent::tools(&assistant)
            .find("read_accounts_and_servers")
            .is_none()
    );
    assert!(laravel::ai::Agent::tools(&assistant).find("propose_changes").is_some());

    Ok(())
}

async fn storage(name: &str) -> laravel::Result<BackupDestination> {
    create!(BackupDestination {
        name,
        kind: DestinationKind::S3,
        config: "",
    })
    .await
}

#[laravel::test]
async fn a_storage_is_only_for_admins_until_one_gives_it_to_someone(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let editor = person(Role::Editor).await?;
    let backups = storage("Arsip kantor").await?;
    let other = storage("Arsip rahasia").await?;

    assert!(app::models::may_view_storage(&admin, &backups).await?);
    assert!(!app::models::may_view_storage(&editor, &backups).await?);
    assert!(!page_text(&app.get("/backups").acting_as(&editor).await).contains("Arsip kantor"));

    app.put(format!("/users/{}/access", editor.id))
        .acting_as(&admin)
        .json(json!({ "sees_all_clients": true, "storages": [{ "id": backups.id, "ability": "view" }] }))
        .await
        .assert_redirect();

    assert!(app::models::may_view_storage(&editor, &backups).await?);
    assert!(!app::models::may_manage_storage(&editor, &backups).await?);
    assert!(!app::models::may_view_storage(&editor, &other).await?);
    let page = page_text(&app.get("/backups").acting_as(&editor).await);
    assert!(page.contains("Arsip kantor") && !page.contains("Arsip rahasia"));

    app.put(format!("/users/{}/access", editor.id))
        .acting_as(&admin)
        .json(json!({ "sees_all_clients": true, "storages": [{ "id": backups.id, "ability": "manage" }] }))
        .await
        .assert_redirect();
    assert!(app::models::may_manage_storage(&editor, &backups).await?);

    Ok(())
}

#[laravel::test]
async fn removing_someone_or_a_storage_removes_what_was_given(_app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let backups = storage("Arsip kantor").await?;
    let other = storage("Arsip lama").await?;
    for destination in [&backups, &other] {
        create!(StoragePermission {
            user_id: editor.id,
            backup_destination_id: destination.id,
            ability: StorageAbility::View,
        })
        .await?;
    }

    other.delete().await?;
    assert_eq!(StoragePermission::query().count().await?, 1);

    app::actions::remove_user(&editor).await?;
    assert_eq!(StoragePermission::query().count().await?, 0);
    let grants: Vec<u64> = db::table("client_user")
        .filter(col("user_id").eq(editor.id))
        .pluck("client_id")
        .await?;
    assert!(grants.is_empty());

    Ok(())
}
