use std::collections::{BTreeMap, BTreeSet};

use app::actions::{AccessInput, add_monitors, change_role, mark_checked, record_edit, relate, set_access};
use app::ai::agents::Assistant;
use app::graph::{Cell, FieldKind, Graph, Problem, Step, StepNote, StepStatus};
use app::models::{
    AiConnection, AiProvider, ApiToken, App, Backup, BackupCopy, BackupDestination, BackupPlan, BackupSource,
    BackupStatus, Certificate, Change, ChangeAction, Clearance, Client, ComputeCategory, ComputeNode, Conversation,
    ConversationMessage, CopyStatus, DataResource, DataStore, Deployment, DestinationKind, DnsRecord, Domain, Engine,
    EntityKey, EntityType, Environment, Exposure, ExternalService, Frequency, GraphSetting, Hop, HopCategory,
    HopListener, HopRule, ImportDraft, Ip, Lifecycle, Limits, LinkedAccount, MailCheck, Monitor, MonitorStatus,
    Network, Outage, Person, Policy, PolicyAttachment, Project, Provider, Relation, RelationType, Role, SelfBackup,
    SelfBackupPlan, ServerConnection, ServiceKind, StorageAbility, StoragePermission, Subdomain, Subscription, Team,
    User, Workload, ZoneCheck,
};
use app::seeders;
use app::sources::{
    MailRecords, Observation, ObservedDomain, ObservedRecord, ObservedServer, Place, ServerDiscovery, Specs,
};
use laravel::ai::Agent as _;
use laravel::db::{self, Values, col, values};
use laravel::http::Method;
use laravel::http::client::Attachment;
use laravel::lang;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use regex::Regex;
use serde_json::Value;

/// Client A, which the person with limits may see. Client B is everything that the inventory seeder
/// makes, and shares its hypervisor with A. A points at some of B: a record at B's address, and a
/// workload on B's server.
struct Alfa {
    client: Client,
    project: Project,
    server: ComputeNode,
    hypervisor: ComputeNode,
    record: DnsRecord,
    workload: Workload,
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
    let pointing = create!(Subdomain {
        hostname: "app.alfa.example",
        domain: &domain
    })
    .await?;
    let record = create!(DnsRecord {
        subdomain: &pointing,
        record_type: "A",
        target: "192.0.2.10"
    })
    .await?;
    let staging = ComputeNode::query()
        .filter(ComputeNode::name.eq("vps-staging"))
        .first_or_fail()
        .await?;
    relate(&workload, RelationType::RunsOn, &staging).await?;
    let registrar = Provider::query()
        .filter(Provider::name.eq("Contoh Registrar"))
        .first_or_fail()
        .await?;
    relate(&domain, RelationType::RegisteredAt, &registrar).await?;
    let platform = Team::query().filter(Team::name.eq("Platform")).first_or_fail().await?;
    relate(&deployment, RelationType::OwnedBy, &platform).await?;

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
    Change::record(
        &hypervisor,
        ChangeAction::AssignProject,
        "hypervisor-1 was moved to Klien Contoh / Portal.",
    )
    .await?;
    rows_of_b_behind_every_page(&runs_on_it).await?;
    made_by_the_jobs(&domain).await?;

    Ok(Alfa {
        client,
        project,
        server,
        hypervisor,
        record,
        workload,
    })
}

/// What B has besides items, each named with `rahasia-b`: a storage with a backup that failed, checks
/// and outages, the reading of its DNS and mail, and a login to its server.
async fn rows_of_b_behind_every_page(server: &ComputeNode) -> laravel::Result<()> {
    let store = DataStore::query()
        .filter(DataStore::name.eq("postgres-main"))
        .first_or_fail()
        .await?;
    let storage = checked(storage("Gudang rahasia-b").await?, "rahasia-b").await?;
    let source = BackupSource::Database(Place {
        engine: Engine::Postgres,
        container: None,
    });
    let plan = create!(BackupPlan {
        data_store_id: store.id,
        compute_node_id: server.id,
        backup_destination_id: storage.id,
        source: source,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;
    create!(Backup {
        backup_plan_id: plan.id,
        backup_destination_id: storage.id,
        status: BackupStatus::Failed,
        failure: "rahasia-b bucket penuh",
        started_at: laravel::now().timestamp(),
        finished_at: laravel::now().timestamp(),
    })
    .await?;

    let host = Subdomain::query()
        .filter(Subdomain::hostname.eq("www.example.com"))
        .first_or_fail()
        .await?;
    let watched = create!(Monitor {
        subdomain_id: host.id,
        status: MonitorStatus::Down,
        failure: "rahasia-b tidak menjawab",
    })
    .await?;
    create!(Monitor {
        name: "Pantau rahasia-b",
        address: "https://rahasia-b.test/health",
    })
    .await?;
    create!(Outage {
        monitor_id: watched.id,
        reason: "rahasia-b mati",
        started_at: laravel::now().timestamp(),
    })
    .await?;

    let domain = Domain::query()
        .filter(Domain::name.eq("example.com"))
        .first_or_fail()
        .await?;
    create!(MailCheck {
        domain_id: domain.id,
        checked_at: laravel::now().timestamp(),
    })
    .await?;
    create!(ZoneCheck {
        domain_id: domain.id,
        checked_at: laravel::now().timestamp(),
    })
    .await?;
    create!(ServerConnection {
        compute_node_id: server.id,
        host: "192.0.2.99",
        port: 22,
        username: "rahasia-b",
        host_key: "",
    })
    .await?;

    Ok(())
}

/// What the jobs make by themselves: a monitor for everything that can be checked, the reading of a
/// domain's DNS and mail, and backups of Layer8 itself, one of which failed.
async fn made_by_the_jobs(domain: &Domain) -> laravel::Result<()> {
    add_monitors().await?;
    create!(MailCheck {
        domain_id: domain.id,
        checked_at: laravel::now().timestamp(),
    })
    .await?;
    create!(ZoneCheck {
        domain_id: domain.id,
        checked_at: laravel::now().timestamp(),
    })
    .await?;
    let archive = storage("Arsip Layer8").await?;
    create!(SelfBackupPlan {
        backup_destination_id: archive.id,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;
    for failure in [None, Some("layer8-rahasia ditolak")] {
        create!(SelfBackup {
            backup_destination_id: archive.id,
            status: if failure.is_some() {
                BackupStatus::Failed
            } else {
                BackupStatus::Succeeded
            },
            path: failure.is_none().then_some("layer8/layer8-rahasia.sql.gz"),
            key_fingerprint: "layer8-rahasia",
            failure,
            started_at: laravel::now().timestamp(),
            finished_at: laravel::now().timestamp(),
        })
        .await?;
    }

    Ok(())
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
    /// A provider that serves other clients too, and what is only offered by name, show nothing but
    /// their names.
    async fn hidden_from(client: &Client) -> laravel::Result<Self> {
        let graph = Graph::load().await?;
        let scope = graph.scope(&limits_of(client));
        let is_named_only = |key: EntityKey| key.entity_type == EntityType::Provider || !scope.sees(key);
        let seen: String = graph
            .keys()
            .filter(|key| scope.may_point_at(*key))
            .map(|key| match is_named_only(key) {
                true => graph.label(key),
                false => format!("{} {}", json!(graph.row(key)), graph.label(key)),
            })
            .chain(form_words())
            .collect();
        let words = graph
            .keys()
            .filter(|key| is_named_only(*key))
            .flat_map(|key| words_of(&graph, key))
            .chain([
                "rahasia-b".to_owned(),
                "192.0.2.99".to_owned(),
                "layer8-rahasia".to_owned(),
            ])
            .filter(|word| word.len() >= 4 && !seen.contains(word.as_str()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let hidden: Vec<EntityKey> = graph.keys().filter(|key| !scope.may_point_at(*key)).collect();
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

/// The words that an export heads its columns with and writes its choices in, which everyone reads.
fn form_words() -> impl Iterator<Item = String> {
    EntityType::all()
        .flat_map(EntityType::form_columns)
        .flat_map(|column| {
            let choices = match column.cell {
                Cell::Choice(choices) => choices,
                _ => &[],
            };
            std::iter::once(column.label).chain(choices.iter().map(|(_, word)| *word))
        })
        .map(|word| format!(" {} ", lang::get!(word)))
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
        "manage_url",
        "ns_hint",
        "account_label",
        "access_how",
        "notes",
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

/// A page as someone reads it: with their login, or the API with a token of their own, which it
/// mustn't refuse.
async fn read_page(app: &Application, page: &str, user: &User) -> laravel::Result<laravel::testing::TestResponse> {
    if !page.starts_with("/api/v1/") {
        return Ok(app.get(page).acting_as(user).await);
    }
    let (walk, token) = ApiToken::issue(user, "walk", None, None).await?;
    let response = app.get(page).token(&token).await;
    walk.delete().await?;
    let status = response.status().as_u16();
    assert!(
        !matches!(status, 401 | 403 | 429),
        "{page} refused the token of {:?}",
        user.role
    );

    Ok(response)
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

/// The ids that fill the parameters of a route with items of B, by the name of the parameter: of an item
/// where the parameter is a kind of item, and of a change to one of them.
async fn ids_of_b(client: &Client) -> laravel::Result<BTreeMap<&'static str, u64>> {
    let graph = Graph::load().await?;
    let scope = graph.scope(&limits_of(client));
    let change = Change::query()
        .get()
        .await?
        .into_iter()
        .find(|change| {
            change
                .entity()
                .is_some_and(|key| graph.row(key).is_some() && !scope.sees(key))
        })
        .map(|change| ("change", change.id));
    let items = EntityType::all().filter_map(|entity_type| {
        let key = graph
            .keys()
            .find(|key| key.entity_type == entity_type && !scope.sees(*key))?;
        Some((entity_type.name(), key.id))
    });

    Ok(items.chain(change).collect())
}

fn of_b(uri: &str, ids: &BTreeMap<&str, u64>) -> String {
    let placeholder = Regex::new(r"\{(\w+)\}").expect("a valid pattern");

    placeholder
        .replace_all(uri, |captures: &regex::Captures| {
            ids.get(&captures[1]).copied().unwrap_or(1).to_string()
        })
        .into_owned()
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

    assert_no_page_shows_b(&app, &alfa, &secrets).await
}

/// Every page, from the router, with the items of B where a route names one, and the pages that only a
/// query of B's opens.
async fn pages_to_walk(app: &Application, alfa: &Alfa) -> laravel::Result<Vec<String>> {
    let b_domain = Domain::query()
        .filter(Domain::name.eq("example.com"))
        .first_or_fail()
        .await?;
    let ids = ids_of_b(&alfa.client).await?;
    let mut pages: Vec<String> = routes(app)
        .into_iter()
        .filter(|(method, _)| *method == Method::GET)
        .map(|(_, uri)| of_b(&uri, &ids))
        .collect();
    pages.extend([
        format!("/zone-checks?domain={}", b_domain.id),
        "/topology?project=portal".to_owned(),
        "/api/topology?project=portal".to_owned(),
        "/api/topology/view?project=portal".to_owned(),
        "/api/topology/mermaid".to_owned(),
        "/changes?kind=relation".to_owned(),
        "/changes?kind=storage".to_owned(),
        "/changes?kind=user".to_owned(),
        "/exports/all".to_owned(),
        format!("/api/v1/inventory?client={}", ids["client"]),
        "/api/v1/inventory?per_page=1000".to_owned(),
        format!(
            "/api/v1/inventory?client={}&kind=compute_node&per_page=1&page=2",
            alfa.client.id
        ),
        format!("/api/v1/problems?client={}", alfa.client.id),
        format!("/api/v1/topology?client={}", alfa.client.id),
        format!("/api/v1/renewals?client={}", ids["client"]),
        format!("/api/v1/ansible?client={}", alfa.client.id),
        format!("/api/v1/ssh-config?client={}", alfa.client.id),
        format!("/api/v1/prometheus-targets?client={}", alfa.client.id),
        "/api/v1/terraform?kind=compute_node&name=alfa-vm".to_owned(),
        format!("/api/v1/terraform?kind=client&id={}", ids["client"]),
    ]);
    pages.extend(EntityType::all().map(|entity_type| format!("/exports/{}", entity_type.name())));

    Ok(pages)
}

/// Walks every page as a viewer and as an editor of A, and finds nothing of B on any of them.
async fn assert_no_page_shows_b(app: &Application, alfa: &Alfa, secrets: &Secrets) -> laravel::Result<()> {
    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let pages = pages_to_walk(app, alfa).await?;

    for user in [&viewer, &editor] {
        for page in &pages {
            let response = read_page(app, page, user).await?;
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
    // ...and the lists alone, as a bulk edit sends them with a note, so that no other field gets the
    // request refused.
    let mut lists = json!({ "notes": "x" });
    for parent in EntityType::all() {
        for child in parent.children() {
            if let Some(key) = hidden_of(parent) {
                body[child.foreign_key] = json!(key.id);
                body[format!("{}s", child.foreign_key)] = json!([key.id]);
                lists[format!("{}s", child.foreign_key)] = json!([key.id]);
            }
        }
    }
    for (field, entity_type) in [
        ("compute_node_id", EntityType::ComputeNode),
        ("data_store_id", EntityType::DataStore),
    ] {
        body[field] = json!(hidden_of(entity_type).map(|key| key.id));
    }

    // What is marked as checked: an item that another client uses too, and a link to B...
    let shared = json!({ "items": [EntityKey::from(&alfa.hypervisor)] });
    let link = json!({ "relations": [link_to_b(&alfa).await?.id] });

    let before = snapshot().await?;
    let mut undecided = Vec::new();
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

    let ids = ids_of_b(&alfa.client).await?;
    for (method, uri) in routes(&app) {
        if method == Method::GET {
            continue;
        }
        let in_route = of_b(&uri, &ids);
        let own_route = placeholder
            .replace_all(&uri, |captures: &regex::Captures| {
                own_of(&captures[1]).map_or("1".to_owned(), |key| key.id.to_string())
            })
            .into_owned();

        // A list of ids that doesn't say what kind of item they are...
        let bare = json!({ "ids": [hidden_of(EntityType::Domain).map(|key| key.id)], "notes": "x" });
        let elsewhere: Vec<Value> = ITEMS_ELSEWHERE
            .iter()
            .filter(|(route, _, _)| is_one_of(&uri, &[route]))
            .map(|(_, field, entity_type)| {
                let mut body = json!({ "notes": "x" });
                body[*field] = json!(hidden_of(*entity_type).map(|key| key.id));
                body
            })
            .collect();
        let mut statuses = Vec::new();

        for (target, body) in [
            (&in_route, &body),
            (&own_route, &body),
            (&own_route, &bare),
            (&in_route, &lists),
            (&own_route, &shared),
            (&own_route, &link),
        ]
        .into_iter()
        .chain(elsewhere.iter().map(|body| (&own_route, body)))
        {
            let status = app
                .request(method.clone(), target)
                .acting_as(&editor)
                .json(body.clone())
                .await
                .status();
            statuses.push(status);

            assert_eq!(
                snapshot().await?,
                before,
                "{method} {target} changed something and answered {status}"
            );
        }
        let is_decided = is_one_of(&uri, &USUAL_FIELDS) || !elsewhere.is_empty();
        if !is_decided && statuses.iter().any(|status| status.as_u16() != 403) {
            undecided.push(format!("{method} {uri}"));
        }
    }
    assert!(
        undecided.is_empty(),
        "open to someone with limits, decide in USUAL_FIELDS or ITEMS_ELSEWHERE how they name items: {undecided:#?}"
    );

    Ok(())
}

/// The routes open to an editor with limits that name items only as the access check reads them:
/// as `<kind>_id`, `<kind>_ids`, `ids`, `entities`, `items`, `relations`, or `entity_type` with `id`.
/// The walk refuses a route that is open to them and neither here nor in `ITEMS_ELSEWHERE`, so that
/// whoever adds one decides.
const USUAL_FIELDS: [&str; 52] = [
    "/setup",
    "/logout",
    "/onboarding",
    "/password",
    "/two-factor",
    "/two-factor/recovery-codes",
    "/api-tokens",
    "/calendar-feed",
    "/conversations",
    "/conversations/{conversation}/messages",
    "/backup-destinations/{backup_destination}/files",
    "/storage-transfers",
    "/storage-transfers/{storage_transfer}/retry",
    "/domains",
    "/subdomains",
    "/dns-records",
    "/networks",
    "/ips",
    "/hops",
    "/hop-listeners",
    "/hop-rules",
    "/certificates",
    "/compute-nodes",
    "/environments",
    "/apps",
    "/deployments",
    "/workloads",
    "/data-stores",
    "/data-resources",
    "/external-services",
    "/policies",
    "/clients",
    "/projects",
    "/providers",
    "/subscriptions",
    "/teams",
    "/people",
    "/project-assignments",
    "/deletions",
    "/changes/{change}/restoration",
    "/verifications",
    "/templates/{template}/applications",
    "/paths",
    "/imports",
    "/imports/{import}/check",
    "/imports/{import}/confirmation",
    "/mail-checks",
    "/zone-checks",
    "/monitors",
    "/monitors/{monitor}/pause",
    "/monitors/{monitor}/check",
    "/maintenance-windows",
];

/// The fields that name an item in another way, by their route.
const ITEMS_ELSEWHERE: [(&str, &str, EntityType); 0] = [];

/// Whether the route is one of these, or one of their resources by its id, as the roles decide it.
fn is_one_of(uri: &str, routes: &[&str]) -> bool {
    routes.iter().any(|route| {
        uri.strip_prefix(route).is_some_and(|rest| {
            rest.is_empty()
                || rest
                    .strip_prefix("/{")
                    .is_some_and(|id| id.ends_with('}') && !id.contains('/'))
        })
    })
}

/// Everything in the inventory and its history, and what is kept about it, to tell whether a request
/// changed any of it.
async fn snapshot() -> laravel::Result<(Vec<Value>, u64)> {
    let graph = Graph::load().await?;
    let rows = EntityType::all()
        .flat_map(|entity_type| graph.rows(entity_type).to_vec())
        .chain(graph.relations.iter().map(|relation| json!(relation)))
        .chain(graph.backup_plans.iter().map(|plan| json!(plan)))
        .chain(graph.monitors.iter().map(|monitor| json!(monitor)))
        .chain(graph.connections.iter().map(|connection| json!(connection)))
        .chain(graph.mail_checks.iter().map(|check| json!(check)))
        .chain(graph.zone_checks.iter().map(|check| json!(check)))
        .chain(SelfBackupPlan::query().get().await?.iter().map(|plan| json!(plan)))
        .chain(SelfBackup::query().get().await?.iter().map(|backup| json!(backup)))
        .collect();

    Ok((rows, Change::query().count().await?))
}

/// One way that an item points at another.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pointer {
    /// A link of a kind, from an item of the first kind to one of the second.
    Link(RelationType, EntityType, EntityType),
    /// The column of a child kind that holds the id of its parent, as `EntityType::children` lists them.
    Column(EntityType, &'static str, EntityType),
    /// A policy that protects an item of a kind.
    Protection(EntityType),
    /// The id of an item of the last kind among the attributes of one of the first.
    Attribute(EntityType, &'static str, EntityType),
}

/// The ids of other items that items keep among their attributes, which no type lists.
const ATTRIBUTE_POINTERS: [Pointer; 2] = [
    Pointer::Attribute(EntityType::Hop, "provider_id", EntityType::Provider),
    Pointer::Attribute(EntityType::DataStore, "server_id", EntityType::ComputeNode),
];

/// Every way that an item points at another, from the code, so that a new one gets crossed too.
fn pointers() -> Vec<Pointer> {
    let links = RelationType::VARIANTS.iter().flat_map(|&rel_type| {
        EntityType::all().flat_map(move |from| {
            EntityType::all()
                .filter(move |&to| rel_type.allows(from, to))
                .map(move |to| Pointer::Link(rel_type, from, to))
        })
    });
    let columns = EntityType::all().flat_map(|parent| {
        parent
            .children()
            .into_iter()
            .map(move |child| Pointer::Column(parent, child.foreign_key, child.entity_type))
    });
    let protections = EntityType::all()
        .filter(|entity_type| entity_type.can_be_protected())
        .map(Pointer::Protection);

    links
        .chain(columns)
        .chain(protections)
        .chain(ATTRIBUTE_POINTERS)
        .collect()
}

/// In which chains a pointer is crossed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Crossing {
    /// With the other pointers that requests don't follow, in one pair of chains.
    Together,
    /// In a pair of its own, where the hostname of theirs leads into the other client's chain only here.
    Alone,
    /// Their items are in a project of the other client too, which only goes one way: an item of the
    /// other client in a project of theirs is theirs.
    IntoTheirProject,
    Never,
}

fn crossing(pointer: Pointer) -> Crossing {
    use EntityType::{ComputeNode, Deployment, DnsRecord, Hop, HopListener, HopRule, Ip, Subdomain, Workload};

    match pointer {
        // Every client shares the environments, and a project is the client's that it's under...
        Pointer::Column(EntityType::Environment | EntityType::Client, ..) => Crossing::Never,
        Pointer::Link(RelationType::BelongsToProject, ..) => Crossing::IntoTheirProject,
        // A workload is named after its deployment and that after its app, so these two don't meet...
        Pointer::Column(Subdomain, _, DnsRecord)
        | Pointer::Column(Ip | Hop, _, HopListener)
        | Pointer::Column(HopListener | Hop | Workload, _, HopRule)
        | Pointer::Column(Deployment, _, Workload)
        | Pointer::Link(RelationType::RunsOn, Workload | ComputeNode, _) => Crossing::Alone,
        _ => Crossing::Together,
    }
}

/// One item of every kind in a project, linked the way an inventory links them, so that its hostname
/// leads through most of them: the record, the address, a proxy whose rule sends on to a second hop
/// and to a workload, and the servers under that. Each item is in the project itself, so that it stays
/// the client's whatever it points at.
struct Chain {
    project: Project,
    items: Vec<EntityKey>,
}

impl Chain {
    async fn of(project: &Project, tag: &str, who: &str, octet: u8) -> laravel::Result<Self> {
        let production = Environment::query()
            .filter(Environment::name.eq("Production"))
            .first_or_fail()
            .await?;
        let notes = format!("catatan {tag}");
        let notes = notes.as_str();
        let provider = create!(Provider {
            name: format!("Penyedia {who}"),
            category: "hosting",
            notes
        })
        .await?;
        let domain = create!(Domain {
            name: format!("{tag}.example"),
            notes
        })
        .await?;
        let subdomain = create!(Subdomain {
            hostname: format!("www.{tag}.example"),
            domain: &domain,
            notes
        })
        .await?;
        let network = create!(Network {
            name: format!("{tag} lan"),
            cidr: format!("10.{octet}.0.0/24"),
            notes
        })
        .await?;
        let ip = create!(Ip {
            address: format!("10.{octet}.0.6"),
            network: &network,
            notes
        })
        .await?;
        let record = create!(DnsRecord {
            subdomain: &subdomain,
            record_type: "A",
            target: ip.address.clone(),
            notes
        })
        .await?;
        let host = create!(ComputeNode {
            name: format!("{tag} host"),
            category: ComputeCategory::Host,
            environment: &production,
            provider: &provider,
            notes,
        })
        .await?;
        let server = create!(ComputeNode {
            name: format!("{tag} vm"),
            category: ComputeCategory::Host,
            environment: &production,
            provider: &provider,
            notes,
        })
        .await?;
        let hop = create!(Hop {
            name: format!("{tag} proxy"),
            category: HopCategory::Proxy,
            attributes: json!({ "provider_id": provider.id }),
            notes,
        })
        .await?;
        let listener = create!(HopListener {
            hop: &hop,
            ip: &ip,
            port: 443u16,
            notes
        })
        .await?;
        let next_hop = create!(Hop {
            name: format!("{tag} gateway"),
            category: HopCategory::Proxy,
            notes
        })
        .await?;
        let next_listener = create!(HopListener {
            hop: &next_hop,
            port: 8080u16,
            notes
        })
        .await?;
        let app = create!(App {
            service_name: format!("{tag} app"),
            notes
        })
        .await?;
        let deployment = create!(Deployment {
            app: &app,
            environment: &production,
            location: tag,
            notes
        })
        .await?;
        let other_app = create!(App {
            service_name: format!("{tag} api"),
            notes
        })
        .await?;
        let other_deployment = create!(Deployment {
            app: &other_app,
            environment: &production,
            location: tag,
            notes
        })
        .await?;
        let workload = create!(Workload {
            deployment: &deployment,
            role: "web",
            listen_port: 8080u16,
            notes
        })
        .await?;
        let rule = create!(HopRule {
            listener: &listener,
            match_host: subdomain.hostname.clone(),
            target_hop: &next_hop,
            notes,
        })
        .await?;
        let next_rule = create!(HopRule {
            listener: &next_listener,
            match_host: subdomain.hostname.clone(),
            target_workload: &workload,
            notes,
        })
        .await?;
        let certificate = create!(Certificate {
            listener: &listener,
            hostnames: subdomain.hostname.clone(),
            notes
        })
        .await?;
        let store = create!(DataStore {
            name: format!("{tag} db"),
            kind: "postgresql",
            notes
        })
        .await?;
        let replica = create!(DataStore {
            name: format!("{tag} db replica"),
            kind: "postgresql",
            attributes: json!({ "server_id": server.id }),
            notes,
        })
        .await?;
        let resource = create!(DataResource {
            store: &store,
            name: format!("{tag} data"),
            kind: "database",
            notes
        })
        .await?;
        let service = create!(ExternalService {
            name: format!("{tag} mail"),
            kind: "mail",
            notes
        })
        .await?;
        let policy = create!(Policy {
            name: format!("{tag} firewall"),
            category: "firewall",
            notes
        })
        .await?;
        let subscription = create!(Subscription {
            provider: &provider,
            service_kind: ServiceKind::Vps,
            plan_name: format!("{tag} plan"),
            notes,
        })
        .await?;
        let person = create!(Person {
            name: format!("Orang {who}"),
            notes
        })
        .await?;
        let team = create!(Team {
            name: format!("Tim {who}"),
            notes
        })
        .await?;

        let items = vec![
            EntityType::Client.key(project.client_id),
            EntityKey::from(project),
            EntityKey::from(&production),
            EntityKey::from(&provider),
            EntityKey::from(&domain),
            EntityKey::from(&subdomain),
            EntityKey::from(&network),
            EntityKey::from(&ip),
            EntityKey::from(&record),
            EntityKey::from(&host),
            EntityKey::from(&server),
            EntityKey::from(&hop),
            EntityKey::from(&listener),
            EntityKey::from(&next_hop),
            EntityKey::from(&next_listener),
            EntityKey::from(&app),
            EntityKey::from(&deployment),
            EntityKey::from(&other_app),
            EntityKey::from(&other_deployment),
            EntityKey::from(&workload),
            EntityKey::from(&rule),
            EntityKey::from(&next_rule),
            EntityKey::from(&certificate),
            EntityKey::from(&store),
            EntityKey::from(&replica),
            EntityKey::from(&resource),
            EntityKey::from(&service),
            EntityKey::from(&policy),
            EntityKey::from(&subscription),
            EntityKey::from(&person),
            EntityKey::from(&team),
        ];
        for item in &items {
            if RelationType::BelongsToProject.allows(item.entity_type, EntityType::Project) {
                relate(*item, RelationType::BelongsToProject, project).await?;
            }
        }
        for (from, rel_type, to) in [
            (
                EntityKey::from(&workload),
                RelationType::RunsOn,
                EntityKey::from(&server),
            ),
            (EntityKey::from(&server), RelationType::RunsOn, EntityKey::from(&host)),
            (EntityKey::from(&hop), RelationType::RunsOn, EntityKey::from(&server)),
            (EntityKey::from(&store), RelationType::RunsOn, EntityKey::from(&server)),
            (
                EntityKey::from(&replica),
                RelationType::ReplicaOf,
                EntityKey::from(&store),
            ),
            (
                EntityKey::from(&workload),
                RelationType::BindsTo,
                EntityKey::from(&resource),
            ),
            (
                EntityKey::from(&deployment),
                RelationType::BindsTo,
                EntityKey::from(&resource),
            ),
            (
                EntityKey::from(&deployment),
                RelationType::DependsOn,
                EntityKey::from(&other_deployment),
            ),
            (
                EntityKey::from(&deployment),
                RelationType::DependsOn,
                EntityKey::from(&service),
            ),
            (
                EntityKey::from(&deployment),
                RelationType::AssignedTo,
                EntityKey::from(&person),
            ),
            (
                EntityKey::from(&deployment),
                RelationType::OwnedBy,
                EntityKey::from(&team),
            ),
            (
                EntityKey::from(&domain),
                RelationType::RegisteredAt,
                EntityKey::from(&provider),
            ),
            (
                EntityKey::from(&domain),
                RelationType::DnsHostedAt,
                EntityKey::from(&provider),
            ),
            (
                EntityKey::from(&domain),
                RelationType::HostedAt,
                EntityKey::from(&provider),
            ),
            (
                EntityKey::from(&domain),
                RelationType::MailAt,
                EntityKey::from(&provider),
            ),
        ] {
            relate(from, rel_type, to).await?;
        }
        for covered in [
            EntityKey::from(&domain),
            EntityKey::from(&server),
            EntityKey::from(&provider),
            EntityKey::from(&network),
            EntityKey::from(&certificate),
            EntityKey::from(&service),
        ] {
            relate(&subscription, RelationType::Covers, covered).await?;
        }
        for protected in [
            EntityKey::from(&hop),
            EntityKey::from(&server),
            EntityKey::from(&network),
            EntityKey::from(&store),
            EntityKey::from(&app),
        ] {
            create!(PolicyAttachment {
                policy: &policy,
                target_type: protected.entity_type,
                target_id: protected.id,
            })
            .await?;
        }

        Ok(Self {
            project: project.clone(),
            items,
        })
    }

    fn has(&self, key: EntityKey) -> bool {
        self.items.contains(&key)
    }

    /// The item of the other chain in the place of this one of this chain.
    fn counterpart(&self, other: &Chain, key: EntityKey) -> EntityKey {
        let place = self.items.iter().position(|item| *item == key);

        other.items[place.unwrap_or_else(|| panic!("{key} isn't in the chain"))]
    }

    /// The first item of a kind that points with `read` at one of this chain, and that one.
    fn pointing(
        &self,
        graph: &Graph,
        holder: EntityType,
        target: EntityType,
        read: impl Fn(&Value) -> Option<u64>,
    ) -> Option<(EntityKey, EntityKey)> {
        graph.rows(holder).iter().find_map(|row| {
            let key = holder.key(row["id"].as_u64()?);
            let points_at = target.key(read(row)?);

            (self.has(key) && self.has(points_at)).then_some((key, points_at))
        })
    }

    /// Makes this chain point at the other one where the pointer is and nowhere else, and tells which
    /// item of this chain now points at which of the other.
    async fn cross(&self, other: &Chain, pointer: Pointer, graph: &Graph) -> laravel::Result<(EntityKey, EntityKey)> {
        let (holder, target) = match pointer {
            Pointer::Link(RelationType::BelongsToProject, kind, _) => {
                let holder = *self
                    .items
                    .iter()
                    .find(|key| key.entity_type == kind)
                    .unwrap_or_else(|| missing(pointer));
                relate(holder, RelationType::BelongsToProject, &other.project).await?;
                return Ok((holder, (&other.project).into()));
            }
            Pointer::Link(rel_type, from, to) => {
                let relation = graph
                    .relations
                    .iter()
                    .find(|relation| {
                        (relation.rel_type, relation.from_type, relation.to_type) == (rel_type, from, to)
                            && self.has(relation.from_key())
                            && self.has(relation.to_key())
                    })
                    .unwrap_or_else(|| missing(pointer));
                let target = self.counterpart(other, relation.to_key());
                db::table("relations")
                    .filter(col("id").eq(relation.id))
                    .update(values! { to_id: target.id })
                    .await?;
                return Ok((relation.from_key(), target));
            }
            Pointer::Column(parent, column, child) => {
                let (holder, target) = self
                    .pointing(graph, child, parent, |row| row[column].as_u64())
                    .unwrap_or_else(|| missing(pointer));
                let target = self.counterpart(other, target);
                db::table(child.table())
                    .filter(col("id").eq(holder.id))
                    .update(Values::new().set(column, target.id))
                    .await?;
                (holder, target)
            }
            Pointer::Attribute(kind, attribute, target) => {
                let (holder, target) = self
                    .pointing(graph, kind, target, |row| row["attributes"][attribute].as_u64())
                    .unwrap_or_else(|| missing(pointer));
                let target = self.counterpart(other, target);
                db::table(kind.table())
                    .filter(col("id").eq(holder.id))
                    .update(Values::new().set(format!("attributes->{attribute}"), target.id))
                    .await?;
                (holder, target)
            }
            Pointer::Protection(kind) => {
                let attachment = graph
                    .attachments
                    .iter()
                    .find(|attachment| attachment.target_type == kind && self.has(attachment.policy_key()))
                    .unwrap_or_else(|| missing(pointer));
                let target = self.counterpart(other, attachment.target_key());
                db::table("policy_attachments")
                    .filter(col("id").eq(attachment.id))
                    .update(values! { target_id: target.id })
                    .await?;
                (attachment.policy_key(), target)
            }
        };

        Ok((holder, target))
    }
}

fn missing<T>(pointer: Pointer) -> T {
    panic!("the chains have nothing for {pointer:?}, add it to Chain::of")
}

/// Pairs of chains of A and B, crossed at every pointer from the code: an item of A points at one of B
/// there, and one of B at one of A. Every item of B is named with `sembunyi`, but the providers, teams
/// and people, which may be named where an item of A uses them, have it in their notes. Tells which
/// items of A point at B or are pointed at.
async fn crossed_chains(alfa: &Alfa) -> laravel::Result<Vec<EntityKey>> {
    let portal = Project::query()
        .filter(Project::name.eq("Portal"))
        .first_or_fail()
        .await?;
    let mut pairs: Vec<Vec<Pointer>> = vec![Vec::new(), Vec::new()];
    for pointer in pointers() {
        match crossing(pointer) {
            Crossing::Together => pairs[0].push(pointer),
            Crossing::IntoTheirProject => pairs[1].push(pointer),
            Crossing::Alone => pairs.push(vec![pointer]),
            Crossing::Never => {}
        }
    }

    let mut chains = Vec::new();
    for (place, pointers) in pairs.into_iter().enumerate() {
        let octet = u8::try_from(100 + place).unwrap_or(u8::MAX);
        let theirs = Chain::of(&alfa.project, &format!("milik-{place}"), &format!("A{place}"), octet).await?;
        let others = Chain::of(&portal, &format!("sembunyi-{place}"), &format!("B{place}"), octet + 100).await?;
        chains.push((theirs, others, pointers));
    }

    let graph = Graph::load().await?;
    let mut touched = Vec::new();
    for (theirs, others, pointers) in &chains {
        for pointer in pointers {
            touched.push(theirs.cross(others, *pointer, &graph).await?.0);
            if crossing(*pointer) != Crossing::IntoTheirProject {
                touched.push(others.cross(theirs, *pointer, &graph).await?.1);
            }
        }
    }
    touched.sort();
    touched.dedup();

    Ok(touched)
}

#[laravel::test]
async fn every_pointer_from_the_code_is_crossed_between_two_clients(_app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    crossed_chains(&alfa).await?;
    let graph = Graph::load().await?;
    let columns: Vec<(EntityType, &str)> = pointers()
        .into_iter()
        .filter_map(|pointer| match pointer {
            Pointer::Column(_, column, child) => Some((child, column)),
            _ => None,
        })
        .collect();

    // A column that names a parent but isn't one of its children has no crossing either...
    for entity_type in EntityType::all() {
        for row in graph.rows(entity_type) {
            for column in row.as_object().into_iter().flat_map(|row| row.keys()) {
                assert!(
                    !column.ends_with("_id") || columns.contains(&(entity_type, column.as_str())),
                    "{entity_type:?}.{column} points at another item, list it in EntityType::children"
                );
            }
        }
    }
    Ok(())
}

/// The mark of every free value that the crossed fixture gives the other client: a word in its names,
/// hosts, notes and ids, and the second number of its addresses, private and public.
const MARK: &str = "sembunyi";
const THEIR_OCTETS: std::ops::RangeInclusive<u16> = 200..=219;
const THEIR_PUBLIC: &str = "198.18.";

/// A free value of the other client as the second build of the fixture has it. A slug writes an
/// address with dashes.
fn varied(text: &str) -> String {
    let mut text = text.replace(MARK, "teduh");
    for dot in [".", "-"] {
        text = text.replace(&THEIR_PUBLIC.replace('.', dot), &format!("198{dot}19{dot}"));
        for octet in THEIR_OCTETS {
            text = text.replace(&format!("10{dot}{octet}{dot}"), &format!("10{dot}{}{dot}", octet + 30));
        }
    }

    text
}

/// Whether a column or attribute holds the id of another item or a time, which a build keeps. An id
/// that is a text, such as a tunnel's, is one of their free values.
fn is_kept(column: &str, value: &Value) -> bool {
    column == "id" || column.ends_with("_at") || (column.ends_with("_id") && !value.is_string())
}

/// Whether A's own items hold the value too, which makes it A's word: a name that A's alias points at,
/// or a port that A's own listener has too, so that a step of A matches theirs in both builds. A number
/// is A's only at the column where A holds it.
fn is_held(column: &str, value: &Value, theirs: &BTreeSet<String>) -> bool {
    match value {
        Value::String(text) => theirs.contains(text),
        Value::Number(number) => theirs.contains(&held_number(column, number)),
        _ => false,
    }
}

/// A number as held at a column. The ports of listeners, rules, and workloads lead to each other, so
/// they're one column.
fn held_number(column: &str, number: &serde_json::Number) -> String {
    let column = if column.ends_with("port") { "port" } else { column };

    format!("{column}={number}")
}

/// A value of the other client as the second build has it: what has a mark is varied, any other text
/// gets more, numbers count one on, and what A's own items hold too stays.
fn vary(column: &str, value: &Value, theirs: &BTreeSet<String>) -> Value {
    match value {
        _ if is_kept(column, value) || is_held(column, value, theirs) => value.clone(),
        Value::String(text) if varied(text) == *text => Value::String(format!("{text}-lain")),
        Value::String(text) => Value::String(varied(text)),
        Value::Number(number) => number
            .as_u64()
            .map_or_else(|| value.clone(), |number| json!(number + 1)),
        Value::Array(items) => Value::Array(items.iter().map(|item| vary(column, item, theirs)).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), vary(key, value, theirs)))
                .collect(),
        ),
        _ => value.clone(),
    }
}

/// Every text that the items A sees hold, and every number with the column where they hold it, besides
/// their ids and times.
fn held_by(graph: &Graph, client: &Client) -> BTreeSet<String> {
    fn texts(column: &str, value: &Value, into: &mut BTreeSet<String>) {
        match value {
            _ if is_kept(column, value) => {}
            Value::String(text) => {
                into.insert(text.clone());
            }
            Value::Number(number) => {
                into.insert(held_number(column, number));
            }
            Value::Array(items) => items.iter().for_each(|item| texts(column, item, into)),
            Value::Object(fields) => fields.iter().for_each(|(column, value)| texts(column, value, into)),
            _ => {}
        }
    }
    let scope = graph.scope(&limits_of(client));
    let mut held = BTreeSet::new();
    for key in graph.keys().filter(|key| scope.sees(*key)) {
        texts("", graph.row(key).unwrap_or(&Value::Null), &mut held);
    }

    held
}

/// A read without the names of the other client's items that A's own items hold, such as the target
/// of A's alias, so that what's left of the mark is what A has no words for.
async fn without_their_names(client: &Client) -> laravel::Result<impl Fn(&str) -> String> {
    let mut held: Vec<String> = held_by(&Graph::load().await?, client)
        .into_iter()
        .filter(|text| text.contains(MARK))
        .collect();
    held.sort_by_key(|text| std::cmp::Reverse(text.len()));

    Ok(move |read: &str| {
        held.iter()
            .fold(read.to_owned(), |read, text| read.replace(text.as_str(), ""))
    })
}

/// The items of the other client that the crossed fixture made: the ones it hides that weren't there yet.
fn made_for_them(graph: &Graph, client: &Client, seeded: &BTreeSet<EntityKey>) -> Vec<EntityKey> {
    let scope = graph.scope(&limits_of(client));

    graph
        .keys()
        .filter(|key| !scope.sees(*key) && !seeded.contains(key))
        .collect()
}

/// A reading of an account as the second build has it. It isn't an item of theirs: only the names of
/// their items in it, which have a mark, change with them.
fn vary_reading(value: &Value, theirs: &BTreeSet<String>) -> Value {
    match value {
        Value::String(text) if !theirs.contains(text) => Value::String(varied(text)),
        Value::Array(items) => Value::Array(items.iter().map(|item| vary_reading(item, theirs)).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), vary_reading(value, theirs)))
                .collect(),
        ),
        _ => value.clone(),
    }
}

/// Gives every free value of the other client's items in the crossed fixture another one, the same way
/// everywhere, so that a name that one of them repeats in another still matches. Every column and
/// attribute takes part, as the rows have them. So do the readings of accounts, which name their items.
async fn vary_their_items(client: &Client, seeded: &BTreeSet<EntityKey>) -> laravel::Result<()> {
    let graph = Graph::load().await?;
    let theirs = held_by(&graph, client);
    for key in made_for_them(&graph, client, seeded) {
        let Some(Value::Object(row)) = graph.row(key) else {
            continue;
        };
        let varied: Vec<(&String, Value)> = row
            .iter()
            .filter(|(column, _)| is_free(key.entity_type, column))
            .map(|(column, value)| (column, vary(column, value, &theirs)))
            .filter(|(column, new)| row.get(*column) != Some(new))
            .collect();
        if varied.is_empty() {
            continue;
        }
        let values = varied
            .into_iter()
            .fold(Values::new(), |values, (column, new)| match new {
                Value::String(text) => values.set(column, text),
                Value::Number(number) => values.set(column, number.as_u64().unwrap_or_default()),
                json => values.set(column, json),
            });
        db::table(key.entity_type.table())
            .filter(col("id").eq(key.id))
            .update(values)
            .await?;
    }
    for account in LinkedAccount::query().get().await? {
        let observation = vary_reading(&json!(account.observation), &theirs);
        db::table("linked_accounts")
            .filter(col("id").eq(account.id))
            .update(Values::new().set("observation", observation))
            .await?;
    }
    for connection in ServerConnection::query().get().await? {
        let text = |value: &str| {
            vary_reading(&json!(value), &theirs)
                .as_str()
                .unwrap_or(value)
                .to_owned()
        };
        db::table("server_connections")
            .filter(col("id").eq(connection.id))
            .update(
                Values::new()
                    .set("host", text(&connection.host))
                    .set("username", text(&connection.username))
                    .set("specs", vary_reading(&json!(connection.specs), &theirs))
                    .set("discovery", vary_reading(&json!(connection.discovery), &theirs)),
            )
            .await?;
    }

    Ok(())
}

/// Whether a column of their item holds a value of its own. A kind or a choice is one of a list that the
/// code or people keep, and the name of a provider, team, or person, with the slug made from it, is
/// named to everyone for the pickers.
fn is_free(entity_type: EntityType, column: &str) -> bool {
    let is_a_kind = column == "lifecycle"
        || entity_type.new_fields().iter().any(|(name, kind)| {
            *name == column
                && matches!(
                    kind,
                    FieldKind::Choice(_) | FieldKind::Kind(_) | FieldKind::Kinds(_) | FieldKind::YesNo
                )
        });
    let is_named = matches!(
        entity_type,
        EntityType::Provider | EntityType::Team | EntityType::Person
    ) && ["name", "slug"].contains(&column);

    !is_a_kind && !is_named
}

/// The free values of the other client's items that the variation left as they were, besides what A's
/// own items hold too.
fn left_as_they_were(before: &Graph, after: &Graph, client: &Client, seeded: &BTreeSet<EntityKey>) -> Vec<String> {
    fn compare(path: &str, before: &Value, after: &Value, theirs: &BTreeSet<String>, into: &mut Vec<String>) {
        let column = path.rsplit('.').next().unwrap_or_default();
        match (before, after) {
            _ if is_kept(column, before) || is_held(column, before, theirs) => {}
            (Value::Object(fields), Value::Object(others)) => {
                for (key, value) in fields {
                    let other = others.get(key).unwrap_or(&Value::Null);
                    compare(&format!("{path}.{key}"), value, other, theirs, into);
                }
            }
            (Value::Array(items), Value::Array(others)) => {
                for (item, other) in items.iter().zip(others) {
                    compare(path, item, other, theirs, into);
                }
            }
            (Value::String(_) | Value::Number(_), _) if before == after => into.push(format!("{path} = {before}")),
            _ => {}
        }
    }
    let theirs = held_by(before, client);
    let mut left = Vec::new();
    for key in made_for_them(before, client, seeded) {
        let mut row = before.row(key).cloned().unwrap_or_default();
        if let Some(fields) = row.as_object_mut() {
            fields.retain(|column, _| is_free(key.entity_type, column));
        }
        let path = format!("{}:{}", key.entity_type.name(), key.id);
        compare(&path, &row, after.row(key).unwrap_or(&Value::Null), &theirs, &mut left);
    }

    left
}

/// A small generator of numbers that are the same for the same seed.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;

        self.0 % sides
    }

    fn chance(&mut self) -> bool {
        self.roll(2) == 0
    }
}

/// Hosts of A that are aliases of names of the other client, made from a seed: behind A's own edge or
/// not, over one or two of their names, and then to an address with or without an item, a tunnel that
/// is known or not, a name outside the inventory, or nothing, and through hops of either client after
/// an address, so that A's hop, listener and rule stand in the middle of theirs. Tells A's hosts.
async fn crossed_hosts(alfa: &Alfa, seed: u64, count: u64) -> laravel::Result<Vec<String>> {
    let portal = Project::query()
        .filter(Project::name.eq("Portal"))
        .first_or_fail()
        .await?;
    let production = Environment::query()
        .filter(Environment::name.eq("Production"))
        .first_or_fail()
        .await?;
    let ours = |item: EntityKey| relate(item, RelationType::BelongsToProject, &alfa.project);
    let theirs = |item: EntityKey| relate(item, RelationType::BelongsToProject, &portal);
    let domain = create!(Domain {
        name: "milik-acak.example"
    })
    .await?;
    ours((&domain).into()).await?;
    let provider = create!(Provider {
        name: "Penyedia milik-acak",
        category: "dns"
    })
    .await?;
    relate(&domain, RelationType::DnsHostedAt, &provider).await?;
    let edge = create!(Hop {
        name: "milik-acak tepi",
        category: HopCategory::Proxy,
        kind: "cdn",
        attributes: json!({ "provider_id": provider.id }),
    })
    .await?;
    ours((&edge).into()).await?;
    let zone = create!(Domain {
        name: "sembunyi-acak.example"
    })
    .await?;
    theirs((&zone).into()).await?;
    let network = create!(Network {
        name: "sembunyi-acak lan",
        cidr: "10.213.0.0/16"
    })
    .await?;
    theirs((&network).into()).await?;

    let mut dice = Dice(seed);
    let mut hosts = Vec::new();
    for host in 0..count {
        let subdomain = create!(Subdomain {
            hostname: format!("h{host}.milik-acak.example"),
            domain: &domain
        })
        .await?;
        let names = 1 + dice.roll(2);
        let mut target = format!("h{host}-1.sembunyi-acak.example");
        create!(DnsRecord {
            subdomain: &subdomain,
            record_type: "CNAME",
            target: target.clone(),
            proxied: Some(dice.chance()),
        })
        .await?;
        for name in 1..=names {
            let hidden = create!(Subdomain {
                hostname: target.clone(),
                domain: &zone,
                notes: MARK,
            })
            .await?;
            let (record_type, next) = match (name < names, dice.roll(6)) {
                (true, _) => ("CNAME", format!("h{host}-{}.sembunyi-acak.example", name + 1)),
                (false, 0) => continue,
                (false, 1) => ("CNAME", format!("sembunyi-luar-{host}.example.net")),
                (false, 2) => ("CNAME", format!("sembunyi-terowongan-{host}.cfargotunnel.com")),
                (false, 3) => ("A", format!("{THEIR_PUBLIC}{}.{}", host / 250, host % 250 + 1)),
                (false, _) => ("A", format!("10.213.{}.{}", host / 250, host % 250 + 1)),
            };
            create!(DnsRecord {
                subdomain: &hidden,
                record_type,
                target: next.clone(),
                notes: MARK,
            })
            .await?;
            target = next;
        }

        if let Some(tunnel) = target.strip_suffix(".cfargotunnel.com").filter(|_| dice.chance()) {
            let hop = create!(Hop {
                name: format!("{MARK}-acak terowongan {host}"),
                category: HopCategory::Proxy,
                kind: "tunnel",
                attributes: json!({ "tunnel_id": tunnel }),
            })
            .await?;
            theirs((&hop).into()).await?;
        }
        if target.starts_with("10.213.") {
            let ip = create!(Ip {
                address: target.clone(),
                network: &network,
                notes: MARK,
            })
            .await?;
            through_hops(
                &mut dice,
                host,
                &subdomain.hostname,
                &ip,
                (&alfa.project, &portal),
                &production,
            )
            .await?;
        }
        hosts.push(subdomain.hostname);
    }

    Ok(hosts)
}

/// Hops after an address, each of either client, whose rules for the host lead from one to the next,
/// and from the last to a workload of either client or to nothing.
async fn through_hops(
    dice: &mut Dice,
    host: u64,
    hostname: &str,
    ip: &Ip,
    (ours, theirs): (&Project, &Project),
    production: &Environment,
) -> laravel::Result<()> {
    let hops = 1 + dice.roll(3);
    let mut listener: Option<HopListener> = None;
    let mut rule: Option<HopRule> = None;
    for step in 0..hops {
        // A port of every hop of its own, so that one of theirs is A's word only where A's rule names it.
        let (owner, project, port) = match dice.chance() {
            true => ("milik", ours, 10_000 + host * 10 + step),
            false => (MARK, theirs, 40_000 + host * 10 + step),
        };
        let hop = create!(Hop {
            name: format!("{owner}-acak hop {host}-{step}"),
            category: HopCategory::Proxy,
            notes: owner,
        })
        .await?;
        relate(&hop, RelationType::BelongsToProject, project).await?;
        let port = u16::try_from(port).unwrap_or_default();
        let next = match listener {
            None => create!(HopListener { hop: &hop, ip, port }).await?,
            Some(_) => create!(HopListener { hop: &hop, port }).await?,
        };
        if let Some(rule) = rule.take() {
            db::table("hop_rules")
                .filter(col("id").eq(rule.id))
                .update(values! { target_hop_id: hop.id, target_port: port })
                .await?;
        }
        rule = Some(
            create!(HopRule {
                listener: &next,
                match_host: hostname,
                notes: owner,
            })
            .await?,
        );
        listener = Some(next);
    }

    let Some(rule) = rule else { return Ok(()) };
    let (owner, project, port) = match dice.roll(3) {
        0 => ("milik", ours, 20_000 + host),
        1 => (MARK, theirs, 50_000 + host),
        _ => return Ok(()),
    };
    let app = create!(App {
        service_name: format!("{owner}-acak app {host}"),
        notes: owner,
    })
    .await?;
    relate(&app, RelationType::BelongsToProject, project).await?;
    let deployment = create!(Deployment {
        app: &app,
        environment: production,
        location: owner,
    })
    .await?;
    let workload = create!(Workload {
        deployment: &deployment,
        role: "web",
        listen_port: u16::try_from(port).unwrap_or_default(),
        notes: owner,
    })
    .await?;
    db::table("hop_rules")
        .filter(col("id").eq(rule.id))
        .update(values! { target_workload_id: workload.id })
        .await?;

    Ok(())
}

/// Servers of A that a server of the other client closes into a loop: once by a link that A would add,
/// and once by an undo of A's deletion. Tells the server and links of the first, and the deletion.
async fn loops_through_theirs(app: &Application, alfa: &Alfa, editor: &User) -> laravel::Result<(u64, Value, u64)> {
    let portal = Project::query()
        .filter(Project::name.eq("Portal"))
        .first_or_fail()
        .await?;
    let production = Environment::query()
        .filter(Environment::name.eq("Production"))
        .first_or_fail()
        .await?;
    let mut loops = Vec::new();
    for kind in ["tautan", "batal"] {
        let mut servers = Vec::new();
        for (name, project) in [
            (format!("alfa-{kind}-tamu"), &alfa.project),
            (format!("alfa-{kind}-induk"), &alfa.project),
            (format!("{MARK}-{kind}-induk"), &portal),
            (format!("alfa-{kind}-dasar"), &alfa.project),
        ] {
            let server = create!(ComputeNode {
                name,
                category: ComputeCategory::Host,
                environment: &production,
            })
            .await?;
            relate(&server, RelationType::BelongsToProject, project).await?;
            servers.push(server);
        }
        loops.push(servers);
    }

    let link = &loops[0];
    for pair in [[1, 2], [2, 3], [3, 0]] {
        relate(&link[pair[0]], RelationType::RunsOn, &link[pair[1]]).await?;
    }
    let onto_host = json!({
        "name": link[0].name,
        "category": "host",
        "details": { "lifecycle": "active", "links": [{
            "rel_type": "runs_on",
            "targets": [{ "entity_type": "compute_node", "id": link[1].id }],
        }] },
    });

    let undo = &loops[1];
    for pair in [[2, 3], [0, 1], [3, 0]] {
        relate(&undo[pair[0]], RelationType::RunsOn, &undo[pair[1]]).await?;
    }
    app.delete(format!("/compute-nodes/{}?force=true", undo[0].id))
        .acting_as(editor)
        .await
        .assert_redirect();
    let deletion = Change::query()
        .filter(Change::snapshot.is_not_null())
        .latest(Change::id)
        .first_or_fail()
        .await?;
    relate(&undo[1], RelationType::RunsOn, &undo[2]).await?;

    Ok((link[0].id, onto_host, deletion.id))
}

/// A reading of the zone of the other client's subdomain that a record of A is under, where the record
/// points elsewhere, so that A's record differs from what the provider says.
/// What a provider read otherwise than A recorded: A's record in the other client's zone with another
/// target, and A's server on a server of theirs.
async fn read_otherwise(alfa: &Alfa) -> laravel::Result<Vec<EntityKey>> {
    let graph = Graph::load().await?;
    let scope = graph.scope(&limits_of(&alfa.client));
    let (record, subdomain) = graph
        .dns_records
        .iter()
        .find_map(|record| {
            let subdomain = graph.find::<Subdomain>(record.subdomain_id)?;
            (scope.sees(record.into()) && !scope.sees(subdomain.into())).then_some((record, subdomain))
        })
        .expect("a record of A under a subdomain of the other client");
    let zone = subdomain
        .domain_id
        .and_then(|id| graph.find::<Domain>(id))
        .expect("the zone of their subdomain");
    let portal = Project::query()
        .filter(Project::name.eq("Portal"))
        .first_or_fail()
        .await?;
    let mut servers = Vec::new();
    for (name, address, project) in [
        ("alfa-dibaca-tamu".to_owned(), "203.0.113.150", &alfa.project),
        (format!("{MARK}-dibaca-induk"), "198.18.0.150", &portal),
    ] {
        let server = create!(ComputeNode {
            name,
            category: ComputeCategory::Host,
            environment_id: alfa.server.environment_id,
            attributes: json!({ "recorded_public_ip": address }),
        })
        .await?;
        relate(&server, RelationType::BelongsToProject, project).await?;
        servers.push(ObservedServer {
            name: server.name.clone(),
            address: Some(address.to_owned()),
            reference: Some(server.name.clone()),
            host: None,
            host_type: None,
            ownership: None,
            subscription_ref: None,
            specs: Default::default(),
        });
    }
    servers[0].host = servers[1].reference.clone();
    create!(LinkedAccount::factory() {
        synced_at: laravel::now().timestamp(),
        observation: (Observation {
            domains: vec![ObservedDomain {
                name: zone.name.clone(),
                is_registered: true,
                expires_on: None,
                auto_renew: None,
                nameservers: Vec::new(),
                records: Some(vec![ObservedRecord {
                    hostname: subdomain.hostname.clone(),
                    record_type: record.record_type.clone(),
                    target: "198.51.100.99".to_owned(),
                    proxied: None,
                }]),
                delegated: Vec::new(),
            }],
            servers,
            ..Observation::default()
        }),
    })
    .await?;
    let guest = ComputeNode::query()
        .filter(ComputeNode::name.eq("alfa-dibaca-tamu"))
        .first_or_fail()
        .await?;

    Ok(vec![record.into(), (&guest).into()])
}

/// The sections of a reading that nothing in it fills, so that one a provider can fill and the fixture
/// leaves out, such as a new one, fails. Only the parts that weren't read stay empty.
fn empty_sections(path: &str, value: &Value) -> BTreeSet<String> {
    match value {
        Value::Null => BTreeSet::from([path.to_owned()]),
        Value::Array(items) if items.is_empty() => BTreeSet::from([path.to_owned()]),
        Value::Array(items) => items
            .iter()
            .map(|item| empty_sections(path, item))
            .reduce(|one, other| &one & &other)
            .unwrap_or_default(),
        Value::Object(fields) => fields
            .iter()
            .filter(|(key, _)| *key != "unread")
            .flat_map(|(key, value)| empty_sections(&format!("{path}.{key}"), value))
            .collect(),
        _ => BTreeSet::new(),
    }
}

async fn item_of<M>(item: impl IntoFuture<Output = laravel::Result<M>>, project: &Project) -> laravel::Result<M>
where
    for<'a> &'a M: Into<EntityKey>,
{
    let item = item.await?;
    relate(&item, RelationType::BelongsToProject, project).await?;

    Ok(item)
}

/// What a provider and a server can read, every section of it, crossed both ways: what A's account
/// reads of A's items names the other client's, and the other client's server reads A's hop and app.
/// Besides that, an address of A that leads to an address of theirs where nothing listens, and an alias
/// of A into a loop inside their zone.
async fn everything_read(alfa: &Alfa) -> laravel::Result<Vec<EntityKey>> {
    let portal = Project::query()
        .filter(Project::name.eq("Portal"))
        .first_or_fail()
        .await?;
    let production = alfa.server.environment_id;
    let own = &alfa.project;

    let zone = item_of(
        create!(Domain {
            name: format!("{MARK}-baca.example")
        }),
        &portal,
    )
    .await?;
    let server = item_of(
        create!(ComputeNode {
            name: format!("{MARK}-baca"),
            category: ComputeCategory::Host,
            environment_id: production,
            attributes: json!({ "recorded_public_ip": "198.18.0.160" }),
        }),
        &portal,
    )
    .await?;
    for address in ["198.18.0.160", "198.18.0.161"] {
        item_of(create!(Ip { address }), &portal).await?;
    }
    item_of(
        create!(ComputeNode {
            name: format!("{MARK}-asal"),
            category: ComputeCategory::Host,
            environment_id: production,
            attributes: json!({ "recorded_public_ip": "198.18.0.162" }),
        }),
        &portal,
    )
    .await?;
    let their_app = item_of(
        create!(App {
            service_name: format!("{MARK}-app")
        }),
        &portal,
    )
    .await?;
    let their_deployment = create!(Deployment {
        app: &their_app,
        environment_id: production.unwrap_or_default(),
    })
    .await?;
    let their_workload = create!(Workload {
        deployment: &their_deployment,
        role: "web",
        listen_port: 443u16,
    })
    .await?;
    relate(&their_workload, RelationType::RunsOn, &server).await?;
    let mut loop_names = Vec::new();
    for step in 1..=2 {
        loop_names.push(format!("{MARK}-putar-{step}.{}", zone.name));
    }
    for (index, name) in loop_names.iter().enumerate() {
        let subdomain = create!(Subdomain {
            hostname: name.as_str(),
            domain: &zone
        })
        .await?;
        create!(DnsRecord {
            subdomain: &subdomain,
            record_type: "CNAME",
            target: loop_names[(index + 1) % 2].as_str(),
        })
        .await?;
    }

    let domain = Domain::query()
        .filter(Domain::name.eq("alfa.example"))
        .first_or_fail()
        .await?;
    let mut touched = Vec::new();
    let their_name = create!(Subdomain {
        hostname: format!("{MARK}-induk.{}", zone.name),
        domain: &zone
    })
    .await?;
    let dangling = item_of(
        create!(DnsRecord {
            subdomain: &their_name,
            record_type: "CNAME",
            target: "hilang.alfa.example"
        }),
        own,
    )
    .await?;
    touched.push(EntityKey::from(&dangling));
    // A holds the address of their server itself, which is what its tunnel's rule sends to.
    for (hostname, record_type, target) in [
        ("kosong.alfa.example", "A", "198.18.0.161".to_owned()),
        ("putar.alfa.example", "CNAME", loop_names[0].clone()),
        ("tamu.alfa.example", "A", "198.18.0.160".to_owned()),
    ] {
        let subdomain = create!(Subdomain {
            hostname,
            domain: &domain
        })
        .await?;
        create!(DnsRecord {
            subdomain: &subdomain,
            record_type,
            target
        })
        .await?;
        touched.push(EntityKey::from(&subdomain));
    }
    for address in ["203.0.113.170", "203.0.113.171"] {
        item_of(create!(Ip { address }), own).await?;
    }
    let proxy = item_of(
        create!(Hop {
            name: "alfa-nginx-tamu",
            category: HopCategory::Proxy
        }),
        own,
    )
    .await?;
    relate(&proxy, RelationType::RunsOn, &server).await?;
    create!(HopListener {
        hop: &proxy,
        port: 8443u16
    })
    .await?;
    let app = item_of(
        create!(App {
            service_name: "alfa-tamu"
        }),
        own,
    )
    .await?;
    let deployment = create!(Deployment {
        app: &app,
        environment_id: production.unwrap_or_default(),
    })
    .await?;
    let workload = create!(Workload {
        deployment: &deployment,
        role: "web"
    })
    .await?;
    relate(&workload, RelationType::RunsOn, &server).await?;
    let store = item_of(
        create!(DataStore {
            name: "alfa-gudang-tamu",
            kind: "postgresql"
        }),
        own,
    )
    .await?;
    relate(&store, RelationType::RunsOn, &server).await?;
    let mut tunnels = Vec::new();
    for name in ["alfa-terowongan-baca", "alfa-terowongan-alamat"] {
        let tunnel = item_of(
            create!(Hop {
                name,
                category: HopCategory::Proxy,
                kind: "tunnel"
            }),
            own,
        )
        .await?;
        tunnels.push(EntityKey::from(&tunnel));
    }
    let former = item_of(
        create!(ComputeNode {
            name: format!("{MARK}-bekas"),
            category: ComputeCategory::Host,
            environment_id: production,
        }),
        &portal,
    )
    .await?;
    relate(tunnels[0], RelationType::RunsOn, &former).await?;
    let entrance = create!(HopListener {
        hop_id: tunnels[0].id,
        protocol: "tcp"
    })
    .await?;
    create!(HopRule {
        listener: &entrance,
        match_host: "tamu.alfa.example",
        match_path: "/x",
        attributes: json!({ "service": "http://198.18.0.160:443" }),
    })
    .await?;
    let router = item_of(
        create!(Hop {
            name: "alfa-router",
            category: HopCategory::Forwarding
        }),
        own,
    )
    .await?;
    let balancer = item_of(
        create!(Hop {
            name: "alfa-penyeimbang",
            category: HopCategory::Proxy,
            kind: "load_balancer"
        }),
        own,
    )
    .await?;
    let ips = Ip::query().get().await?;
    let ip_of = |address: &str| ips.iter().find(|ip| ip.address == address).map(|ip| ip.id);
    for (hop, address, port) in [(&router, "203.0.113.170", 8080u16), (&balancer, "203.0.113.171", 443)] {
        create!(HopListener {
            hop,
            ip_id: ip_of(address),
            port
        })
        .await?;
    }
    let cluster = item_of(
        create!(ComputeNode {
            name: "alfa-kluster",
            category: ComputeCategory::Cluster,
            environment_id: production,
        }),
        own,
    )
    .await?;
    let subscription = item_of(
        create!(Subscription {
            plan_name: "Alfa Paket",
            service_kind: ServiceKind::SharedHosting,
            provider_ref: "alfa-langganan",
        }),
        own,
    )
    .await?;
    let policy = item_of(
        create!(Policy {
            name: "Alfa aturan",
            category: "firewall"
        }),
        own,
    )
    .await?;

    let account = create!(LinkedAccount::factory() {
        name: "Awan Alfa",
        synced_at: laravel::now().timestamp(),
    })
    .await?;
    let found = json!({
        "scanned": true,
        "proxies": [{
            "program": "nginx",
            "config_location": "/etc/nginx/alfa-tamu.conf",
            "terminates_tls": true,
            "ports": [8443],
            "rules": [{
                "match_host": "tamu.alfa.example",
                "match_path": "/",
                "listener_port": 8443,
                "target_port": 20999,
                "target_service": "alfa-tamu",
            }],
        }],
        "workloads": [{
            "service_name": "alfa-tamu",
            "framework_kind": "laravel",
            "runtime_kind": "php-fpm",
            "listen_address": "127.0.0.1",
            "listen_port": 20999,
            "socket": "/run/php/alfa-tamu.sock",
            "databases": ["alfa-tamu"],
        }],
        "stores": [{
            "kind": "postgresql",
            "name": "alfa-gudang-tamu",
            "container": "alfa-pg",
            "resources": [{ "name": "alfa-tamu", "kind": "database" }],
            "open_port": 5432,
        }],
        "tunnels": [{
            "tunnel": "alfa-terowongan-baca-id",
            "config_location": "/etc/cloudflared/alfa.yml",
            "ingress": [{ "hostname": "tamu.alfa.example", "path": "/x", "service": "http://198.18.0.160:443" }],
        }],
        "endpoints": [{
            "host": format!("{MARK}-app"),
            "port": 80,
            "runtime_kind": "php-fpm",
            "framework_kind": "laravel",
            "databases": [format!("{MARK}-db")],
        }],
    });
    let specs = json!({
        "is_running": true,
        "cpus": 2,
        "memory": 4096,
        "memory_used": 1024,
        "disks": [{ "mount": "/", "size": 100, "used": 10 }],
        "system": "Debian 12",
        "started_at": laravel::now().timestamp(),
        "addresses": ["198.18.0.160", "10.200.0.160"],
    });
    create!(ServerConnection {
        compute_node_id: server.id,
        host: "198.18.0.160",
        port: 22,
        username: format!("{MARK}-ssh"),
        specs: serde_json::from_value::<Specs>(specs.clone())?,
        discovery: serde_json::from_value::<ServerDiscovery>(found.clone())?,
        read_at: laravel::now().timestamp(),
    })
    .await?;
    create!(ServerConnection {
        compute_node_id: former.id,
        host: "198.18.0.163",
        port: 22,
        username: format!("{MARK}-ssh-bekas"),
        discovery: serde_json::from_value::<ServerDiscovery>(json!({ "scanned": true }))?,
        read_at: laravel::now().timestamp(),
    })
    .await?;
    for (key, attributes) in [
        (
            EntityKey::from(&cluster),
            json!({ "account_id": account.id, "panel_ref": "panel-alfa-kluster" }),
        ),
        (
            EntityKey::from(&policy),
            json!({ "account_id": account.id, "rule_id": "alfa-aturan-1" }),
        ),
    ] {
        db::table(key.entity_type.table())
            .filter(col("id").eq(key.id))
            .update(Values::new().set("attributes", attributes))
            .await?;
    }
    let tunnel = |name: &str, connector: &str, ingress: Value| {
        json!({
            "id": format!("{name}-id"),
            "name": name,
            "status": "healthy",
            "connectors": [{ "address": connector, "version": "2024.1", "places": ["sin"] }],
            "ingress": ingress,
            "is_private_network": false,
        })
    };
    let server_read = |name: &str, address: &str, host: &str| {
        let mut specs = specs.clone();
        specs["addresses"] = json!([address]);
        json!({
            "name": name,
            "address": address,
            "reference": format!("ref-{name}"),
            "host": format!("ref-{host}"),
            "host_type": "vm",
            "ownership": "paid",
            "subscription_ref": "alfa-langganan",
            "specs": specs,
        })
    };
    let their_server = server.name.clone();
    let reading = json!({
        "domains": [{
            "name": "alfa.example",
            "is_registered": true,
            "expires_on": "2027-06-01",
            "auto_renew": true,
            "nameservers": ["ns1.alfa-dns.example"],
            "records": [
                { "hostname": "kosong.alfa.example", "record_type": "A", "target": "198.18.0.161", "proxied": false },
                { "hostname": "putar.alfa.example", "record_type": "CNAME", "target": loop_names[0], "proxied": false },
            ],
            "delegated": ["k8s.alfa.example"],
        }],
        "servers": [
            server_read("alfa-vm", "203.0.113.180", &their_server),
            server_read(&their_server, "198.18.0.160", "alfa-vm"),
        ],
        "subscriptions": [{
            "reference": "alfa-langganan",
            "plan_name": "Alfa Paket",
            "service_kind": "shared_hosting",
            "domain": zone.name,
            "billing_cycle": "monthly",
            "cycle_months": 1,
            "price": "10.00",
            "currency": "USD",
            "expires_on": "2027-01-01",
            "auto_renew": true,
        }],
        "mail_routings": [{ "domain": "alfa.example", "is_local": true }],
        "edge": {
            "tunnels": [
                tunnel("alfa-terowongan-baca", "203.0.113.190", json!([{
                    "hostname": "tamu.alfa.example",
                    "path": "/x",
                    "service": "http://198.18.0.160:443",
                }])),
                tunnel("alfa-terowongan-alamat", "198.18.0.162", json!([{
                    "hostname": "alamat.alfa.example",
                    "path": "/y",
                    "service": "http://198.18.0.162:443",
                }])),
            ],
            "programs": [{
                "kind": "worker",
                "name": "alfa-pekerja",
                "role": "web",
                "data": [{ "store": "d1", "name": format!("{MARK}-data") }],
                "calls": [format!("{MARK}-pekerja")],
            }],
            "routes": [{ "host": "tamu.alfa.example", "path": "/api", "program": ["worker", "alfa-pekerja"] }],
            "stores": [{
                "kind": "d1",
                "name": "alfa-d1",
                "container": "alfa-d1",
                "resources": [{ "name": format!("{MARK}-data"), "kind": "database" }],
                "open_port": 443,
            }],
            "unread": [],
        },
        "gateway": {
            "name": "alfa-router",
            "addresses": ["203.0.113.170"],
            "forwards": [{
                "address": "203.0.113.170",
                "protocol": "tcp",
                "port": 8080,
                "target": "198.18.0.160",
                "target_port": 443,
                "source": "203.0.113.0/24",
                "note": "ke server tamu",
            }],
            "hides_forwards": false,
            "left_out": 0,
            "firewall": [{
                "reference": "alfa-aturan-1",
                "allows": true,
                "family": "ipv4",
                "yields": false,
                "protocol": "tcp",
                "ports": "8080",
                "source": "203.0.113.0/24",
                "destination": "198.18.0.160",
                "is_for_router": false,
                "conditions": ["new"],
                "note": "tamu",
            }],
        },
        "hosts": [
            {
                "reference": "panel-sembunyi",
                "name": their_server,
                "address": "198.18.0.160",
                "entrances": ["198.18.0.160"],
                "nodes": null,
                "found": found,
            },
            {
                "reference": "panel-alfa-kluster",
                "name": "alfa-kluster",
                "address": "203.0.113.181",
                "entrances": ["203.0.113.181"],
                "nodes": [{ "name": their_server, "addresses": ["198.18.0.160"] }],
                "found": found,
            },
        ],
        "balancers": [{
            "id": "alfa-penyeimbang-id",
            "name": "alfa-penyeimbang",
            "addresses": ["203.0.113.171"],
            "ports": [{ "protocol": "tcp", "port": 443, "targets": ["198.18.0.160"] }],
        }],
        "reserved_addresses": ["198.18.0.161", "203.0.113.172"],
        "made_by_host": [{ "hostname": "_acme.alfa.example", "record_type": "TXT", "target": "alfa", "proxied": false }],
    });
    let observation: Observation = serde_json::from_value(reading)?;
    let connection = ServerConnection::query()
        .filter(ServerConnection::compute_node_id.eq(server.id))
        .first_or_fail()
        .await?;
    let empty: BTreeSet<String> = [
        empty_sections("observation", &json!(observation)),
        empty_sections("discovery", &json!(connection.discovery)),
        empty_sections("specs", &json!(connection.specs)),
    ]
    .into_iter()
    .flatten()
    .collect();
    assert!(empty.is_empty(), "fill every section that can be read: {empty:?}");
    db::table("linked_accounts")
        .filter(col("id").eq(account.id))
        .update(Values::new().set("observation", json!(observation)))
        .await?;
    touched.extend([
        EntityKey::from(&proxy),
        EntityKey::from(&workload),
        EntityKey::from(&store),
        EntityKey::from(&router),
        EntityKey::from(&balancer),
        EntityKey::from(&cluster),
        EntityKey::from(&subscription),
        EntityKey::from(&policy),
        EntityKey::from(&alfa.server),
    ]);
    touched.extend(tunnels);

    Ok(touched)
}

/// What a provider and a server read of A's items names the other client's, in every section that can,
/// and A's addresses lead to nothing listening and to a loop of aliases inside their zone.
#[laravel::test]
async fn what_is_read_of_their_items_names_the_other_clients(_app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    everything_read(&alfa).await?;
    let graph = Graph::load().await?;
    let scope = graph.scope(&limits_of(&alfa.client));
    let mut crossing: BTreeSet<(String, &str, &str)> = BTreeSet::new();
    for difference in graph.compare().differences {
        if !difference.entity.is_some_and(|key| scope.sees(key)) {
            continue;
        }
        let sides = [
            ("source", &difference.source),
            ("recorded", &difference.recorded),
            ("observed", &difference.observed),
        ];
        for (side, said) in sides {
            if said.from.items().iter().any(|key| !scope.sees(*key)) {
                crossing.insert((difference.label.clone(), difference.field.unwrap_or_default(), side));
            }
        }
    }
    for (label, field, side) in [
        ("alfa-vm", "runs_on", "observed"),
        ("Alfa Paket", "covers", "observed"),
        ("alfa-terowongan-alamat", "runs_on", "observed"),
        ("alfa-terowongan-baca", "runs_on", "recorded"),
        ("alfa-terowongan-baca", "runs_on", "observed"),
        (
            "tamu.alfa.example/x @ alfa-terowongan-baca",
            "target_workload_id",
            "observed",
        ),
        ("alfa-kluster", "runs_on", "observed"),
        ("alfa-nginx-tamu", "tls_mode", "source"),
        ("alfa-nginx-tamu :8443", "ip_id", "observed"),
        ("alfa-tamu (Production) web", "socket", "source"),
    ] {
        assert!(
            crossing.contains(&(label.to_owned(), field, side)),
            "the {side} side of {label} {field} isn't read across: {crossing:#?}"
        );
    }

    let paths = graph.paths();
    for (host, note) in [
        ("kosong.alfa.example", StepNote::NoListener),
        ("putar.alfa.example", StepNote::CnameLoop),
    ] {
        let notes: Vec<StepNote> = paths
            .iter()
            .filter(|path| path.host == host)
            .flat_map(|path| &path.steps)
            .filter_map(|step| step.note)
            .collect();
        assert!(notes.contains(&note), "{host} leads to {notes:?}");
    }
    Ok(())
}

/// Everything of the crossed fixture that someone reads: the chains crossed at every pointer, A's hosts
/// that are aliases of the other client's names, the loops through their server, A's record that differs
/// from what the provider read in their zone, and the imports of the editor's own files.
struct Crossed {
    touched: Vec<EntityKey>,
    hosts: Vec<String>,
    link: (u64, Value),
    deletion: u64,
    /// The previews of the editor's own file of every kind.
    previews: Vec<String>,
}

async fn crossed_fixture(app: &Application, alfa: &Alfa, editor: &User) -> laravel::Result<Crossed> {
    let mut touched = crossed_chains(alfa).await?;
    touched.extend(everything_read(alfa).await?);
    let mut hosts = aliases_into_their_zone(alfa).await?;
    hosts.extend(crossed_hosts(alfa, 17, 24).await?);
    let (server, links, deletion) = loops_through_theirs(app, alfa, editor).await?;
    touched.extend(read_otherwise(alfa).await?);
    let previews = their_files_read(app, editor).await?;

    Ok(Crossed {
        touched,
        hosts,
        link: (server, links),
        deletion,
        previews,
    })
}

/// The editor's own file of every kind, as the export gives it, read for an import. Its check saves each
/// row through its form against what the editor may see, and takes it back.
async fn their_files_read(app: &Application, editor: &User) -> laravel::Result<Vec<String>> {
    let mut previews = Vec::new();
    for entity_type in EntityType::all() {
        let file = app
            .get(format!("/exports/{}", entity_type.name()))
            .acting_as(editor)
            .await
            .text();
        app.post("/imports")
            .acting_as(editor)
            .attach("file", Attachment::from_data(file.into_bytes(), "file.csv"))
            .form([("kind", entity_type.name())])
            .await
            .assert_redirect();
        let draft = ImportDraft::query().latest(ImportDraft::id).first_or_fail().await?;
        let preview = format!("/imports/{}", draft.id);
        while ImportDraft::query()
            .filter(ImportDraft::id.eq(draft.id))
            .first_or_fail()
            .await?
            .contents()
            .await?
            .rows
            .iter()
            .any(|row| row.result.is_none())
        {
            app.post(format!("{preview}/check"))
                .acting_as(editor)
                .from(&preview)
                .json(json!({}))
                .await
                .assert_redirect();
        }
        previews.push(preview);
    }

    Ok(previews)
}

/// A response as someone reads it, without the nonce that every page gets anew.
fn read_of(response: &laravel::testing::TestResponse, page: &str) -> String {
    let nonce = Regex::new(r#"nonce="[^"]*""#).expect("a valid pattern");

    nonce
        .replace_all(&page_text(response).replace(page, ""), "")
        .into_owned()
}

/// What a refused request tells, in its answer and on the page that it goes back to.
async fn refusal_read(app: &Application, user: &User, response: laravel::testing::TestResponse) -> String {
    let next = page_of(&app.get("/changes").acting_as(user).with_cookies_from(&response).await);

    format!(
        "{} {} {}",
        response.text(),
        next["props"]["errors"],
        [&next["flash"], &next["props"]["flash"]]
            .into_iter()
            .find(|flash| !flash.is_null())
            .unwrap_or(&Value::Null)
    )
}

/// Whether something else points at an item, so that deleting it without force is refused.
fn is_in_use(graph: &Graph, key: EntityKey) -> bool {
    graph.edges_to(key).any(|edge| edge.from != key)
}

async fn exists(key: EntityKey) -> laravel::Result<bool> {
    Ok(db::table(key.entity_type.table())
        .filter(col("id").eq(key.id))
        .count()
        .await?
        == 1)
}

/// The parts that the walk of the crossed fixture is split into, so that they run side by side. Each one
/// builds the whole fixture and reads its share of the plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    ViewerPages,
    EditorPages,
    Assistant,
    Refusals,
}

/// One read of the crossed fixture: a page, a tool of the assistant, or what an editor is told when a
/// deletion, a link, or an undo is refused.
enum Ask {
    Page(Role, String),
    Tool(Role, &'static str, Value),
    CurrentPage(Role, EntityKey),
    Deletion(EntityKey, String),
    Link,
    Undo,
}

impl Ask {
    fn part(&self) -> Part {
        match self {
            Ask::Page(Role::Viewer, _) => Part::ViewerPages,
            Ask::Page(..) => Part::EditorPages,
            Ask::Tool(..) | Ask::CurrentPage(..) => Part::Assistant,
            Ask::Deletion(..) | Ask::Link | Ask::Undo => Part::Refusals,
        }
    }

    fn place(&self) -> String {
        match self {
            Ask::Page(role, page) => format!("{role:?} {page}"),
            Ask::Tool(role, tool, arguments) => format!("{role:?} {tool} {arguments}"),
            Ask::CurrentPage(role, key) => format!("{role:?} get_current_page on {key}"),
            Ask::Deletion(_, uri) => format!("Editor DELETE {uri}"),
            Ask::Link => "Editor a link that closes a loop".to_owned(),
            Ask::Undo => "Editor an undo that closes a loop".to_owned(),
        }
    }
}

/// The tools of the assistant that read nothing of the inventory, only what the internet answers.
const READS_NO_INVENTORY: [&str; 2] = ["look_up_dns", "visit_websites"];

struct People {
    viewer: User,
    editor: User,
}

impl People {
    fn of(&self, role: Role) -> &User {
        match role {
            Role::Viewer => &self.viewer,
            _ => &self.editor,
        }
    }
}

/// The pages of one item: its own, and its list opened at it.
fn pages_of(item_routes: &[(Method, String, EntityType)], key: EntityKey) -> Vec<String> {
    let routes: Vec<&String> = item_routes
        .iter()
        .filter(|(method, _, kind)| *method == Method::GET && *kind == key.entity_type)
        .map(|(_, uri, _)| uri)
        .collect();
    let index = routes.first().and_then(|uri| uri.split("/{").next());

    routes
        .iter()
        .map(|uri| uri.replace(&format!("{{{}}}", key.entity_type.name()), &key.id.to_string()))
        .chain(index.map(|index| format!("{index}?item={}", key.id)))
        .collect()
}

/// Everything that is read of the crossed fixture: every page as a viewer and as an editor, with the
/// pages of the items of A that point at the other client or that it points at; every tool of the
/// assistant as both; and what an editor is told when a deletion, a link, or an undo is refused.
async fn plan(app: &Application, alfa: &Alfa, crossed: &Crossed) -> laravel::Result<Vec<Ask>> {
    let item_routes = item_routes(app);
    let mut pages = pages_to_walk(app, alfa).await?;
    for key in &crossed.touched {
        pages.extend(pages_of(&item_routes, *key));
    }
    pages.extend(crossed.previews.iter().cloned());
    pages.sort();
    pages.dedup();

    let keys: Vec<String> = crossed.touched.iter().map(ToString::to_string).collect();
    let graph = Graph::load().await?;
    let read_rule = graph.rules.iter().find(|rule| rule.match_path.as_deref() == Some("/x"));
    let read_workload = graph
        .workloads
        .iter()
        .find(|workload| graph.label(EntityKey::from(*workload)).starts_with("alfa-tamu ("));
    let objected = [
        json!({ "item": read_rule.map(|rule| EntityKey::from(rule).to_string()), "field": "target_workload_id", "action": "set", "value": EntityKey::from(&alfa.workload).to_string() }),
        json!({ "item": read_workload.map(|workload| EntityKey::from(workload).to_string()), "field": "socket", "action": "set", "value": "/run/lain.sock" }),
    ];
    let own_hosts: Vec<String> = graph
        .subdomains
        .iter()
        .filter(|subdomain| crossed.hosts.contains(&subdomain.hostname))
        .map(|subdomain| EntityKey::from(subdomain).to_string())
        .collect();
    let mut asked = vec![
        ("get_overview", json!({})),
        ("find_items", json!({})),
        ("find_items", json!({ "text": "milik" })),
        ("find_items", json!({ "text": "10.2" })),
        ("list_hosts", json!({})),
        ("list_problems", json!({})),
        (
            "review_dns",
            json!({ "domains": ["alfa.example", "milik-0.example", "milik-acak.example"] }),
        ),
        ("list_costs", json!({})),
        ("list_monitors", json!({})),
        ("list_backups", json!({})),
        ("list_changes", json!({})),
        ("look_up_registrations", json!({ "names": [] })),
        ("propose_changes", json!({ "changes": objected })),
        (
            "list_fields",
            json!({ "item_types": EntityType::all().take(24).collect::<Vec<_>>() }),
        ),
        (
            "list_fields",
            json!({ "item_types": EntityType::all().skip(24).chain([EntityType::Hop]).collect::<Vec<_>>() }),
        ),
        (
            "propose_changes",
            json!({
                "changes": keys.iter().take(100).map(|key| json!({ "item": key, "field": "notes", "action": "set", "value": "dicek" })).collect::<Vec<_>>(),
                "new_items": [{ "name": "new:tamu", "item_type": "compute_node", "values": keys
                    .iter()
                    .filter(|key| key.starts_with("compute_node:"))
                    .map(|key| json!({ "field": "runs_on", "value": key }))
                    .chain([json!({ "field": "name", "value": "alfa-tamu-baru" }), json!({ "field": "category", "value": "host" })])
                    .collect::<Vec<_>>() }],
            }),
        ),
    ];
    asked.extend(
        keys.iter()
            .chain(&own_hosts)
            .collect::<Vec<_>>()
            .chunks(30)
            .map(|keys| ("look_at_items", json!({ "keys": keys }))),
    );
    let mut kinds = BTreeSet::new();
    let about: Vec<EntityKey> = crossed
        .touched
        .iter()
        .copied()
        .filter(|key| kinds.insert(key.entity_type))
        .collect();

    let mut plan = Vec::new();
    for role in [Role::Viewer, Role::Editor] {
        plan.extend(pages.iter().map(|page| Ask::Page(role, page.clone())));
        plan.extend(
            asked
                .iter()
                .map(|(tool, arguments)| Ask::Tool(role, tool, arguments.clone())),
        );
        plan.extend(about.iter().map(|key| Ask::CurrentPage(role, *key)));
    }
    let graph = Graph::load().await?;
    for key in crossed.touched.iter().filter(|key| is_in_use(&graph, **key)) {
        if let Some(uri) = deletion_of(&item_routes, *key) {
            plan.push(Ask::Deletion(*key, uri));
        }
    }
    plan.extend([Ask::Link, Ask::Undo]);

    Ok(plan)
}

fn deletion_of(item_routes: &[(Method, String, EntityType)], key: EntityKey) -> Option<String> {
    let (_, uri, _) = item_routes
        .iter()
        .find(|(method, _, kind)| *method == Method::DELETE && *kind == key.entity_type)?;

    Some(uri.replace(&format!("{{{}}}", key.entity_type.name()), &key.id.to_string()))
}

/// The plan reads every page of the router, every tool of the assistant, and every crossed item, as both
/// people, and nothing twice, so that each read is in exactly one part and no part is empty.
async fn assert_nothing_left_out(
    app: &Application,
    alfa: &Alfa,
    crossed: &Crossed,
    plan: &[Ask],
) -> laravel::Result<()> {
    let places: BTreeSet<String> = plan.iter().map(Ask::place).collect();
    assert_eq!(places.len(), plan.len(), "a read is planned twice");
    for part in [Part::ViewerPages, Part::EditorPages, Part::Assistant, Part::Refusals] {
        assert!(plan.iter().any(|ask| ask.part() == part), "{part:?} reads nothing");
    }

    let ids = ids_of_b(&alfa.client).await?;
    let item_routes = item_routes(app);
    for role in [Role::Viewer, Role::Editor] {
        let read = |place: String| places.contains(&format!("{role:?} {place}"));
        for (_, route) in routes(app).into_iter().filter(|(method, _)| *method == Method::GET) {
            assert!(read(of_b(&route, &ids)), "{role:?} doesn't read {route}");
        }
        let clearance = access_of(&alfa.client, role);
        let assistant = Assistant::new("Server".to_owned(), None, "Asia/Jakarta".to_owned(), clearance).await?;
        for tool in assistant.tools().as_slice().iter().map(|tool| tool.name()) {
            let is_asked = plan.iter().any(|ask| match ask {
                Ask::Tool(who, asked, _) => *who == role && *asked == tool,
                Ask::CurrentPage(who, _) => *who == role && tool == "get_current_page",
                _ => false,
            });
            assert!(
                is_asked || READS_NO_INVENTORY.contains(&tool),
                "{role:?} isn't asked {tool}"
            );
        }
        let looked_at: BTreeSet<&str> = plan
            .iter()
            .filter_map(|ask| match ask {
                Ask::Tool(who, "look_at_items", arguments) if *who == role => arguments["keys"].as_array(),
                _ => None,
            })
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        for key in &crossed.touched {
            assert!(
                looked_at.contains(key.to_string().as_str()),
                "{role:?} doesn't ask about {key}"
            );
            for page in pages_of(&item_routes, *key) {
                assert!(read(page.clone()), "{role:?} doesn't read {page}");
            }
        }
    }

    Ok(())
}

/// What the asks read, by their place. Reading changes nothing but the chats with the assistant, which go
/// again at the end.
async fn read_all(
    app: &Application,
    people: &People,
    crossed: &Crossed,
    asks: &[&Ask],
) -> laravel::Result<BTreeMap<String, String>> {
    let call = Regex::new(r#""id":"call_[0-9a-z]+""#).expect("a valid pattern");
    let editor = &people.editor;
    let mut reads = BTreeMap::new();
    for ask in asks {
        let read = match ask {
            Ask::Page(role, page) => read_of(&read_page(app, page, people.of(*role)).await?, page),
            Ask::Tool(role, tool, arguments) => {
                let answer = tool_answer(app, people.of(*role), tool, arguments.clone()).await?;
                call.replace_all(&answer, "").into_owned()
            }
            Ask::CurrentPage(role, key) => {
                let answer =
                    tool_answer_about(app, people.of(*role), Some(*key), "get_current_page", json!({})).await?;
                call.replace_all(&answer, "").into_owned()
            }
            Ask::Deletion(key, uri) => {
                let response = app.delete(uri).acting_as(editor).await;
                assert!(
                    exists(*key).await?,
                    "DELETE {uri} went through, while something points at it"
                );
                refusal_read(app, editor, response).await
            }
            Ask::Link => {
                let (server, links) = &crossed.link;
                let response = app
                    .put(format!("/compute-nodes/{server}"))
                    .acting_as(editor)
                    .json(links.clone())
                    .await;
                refusal_read(app, editor, response).await
            }
            Ask::Undo => {
                let response = app
                    .post(format!("/changes/{}/restoration", crossed.deletion))
                    .acting_as(editor)
                    .await;
                refusal_read(app, editor, response).await
            }
        };
        reads.insert(ask.place(), read);
    }

    forget_chats().await?;

    Ok(reads)
}

async fn forget_chats() -> laravel::Result<()> {
    ConversationMessage::query().delete().await?;
    Conversation::query().delete().await?;

    Ok(())
}

/// Where two builds of the fixture read differently, with the place where they part.
fn differences_between(first: &BTreeMap<String, String>, second: &BTreeMap<String, String>) -> Vec<String> {
    first
        .iter()
        .filter_map(|(place, read)| {
            let other = second.get(place).map_or("", String::as_str);
            let at = read.bytes().zip(other.bytes()).position(|(one, two)| one != two);
            let at = match at {
                Some(at) => at,
                None if read.len() == other.len() => return None,
                None => read.len().min(other.len()),
            };
            let around = |text: &str| {
                let start = (0..=at.saturating_sub(120))
                    .rev()
                    .find(|at| text.is_char_boundary(*at))
                    .unwrap_or(0);
                text[start..].chars().take(240).collect::<String>()
            };
            Some(format!(
                "{place}:\n  first:  …{}…\n  second: …{}…",
                around(read),
                around(other)
            ))
        })
        .collect()
}

/// The routes of one item, by its kind.
fn item_routes(app: &Application) -> Vec<(Method, String, EntityType)> {
    routes(app)
        .into_iter()
        .filter_map(|(method, uri)| {
            let kind = EntityType::all().find(|kind| uri.contains(&format!("{{{}}}", kind.name())))?;
            (uri.matches('{').count() == 1).then_some((method, uri, kind))
        })
        .collect()
}

/// Walks one part of what someone with limits reads of the crossed fixture and finds nothing of the other
/// client. Then it reads that part again with every free value of the other client's items different, and
/// reads the same, byte for byte, so that also what has no mark in it can't get through.
async fn walk(app: &Application, part: Part) -> laravel::Result<()> {
    let _http = laravel::http::client::fake().prevent_stray_requests();
    app.freeze_second();
    let alfa = two_clients().await?;
    let people = People {
        viewer: limited_to(&alfa.client, Role::Viewer).await?,
        editor: limited_to(&alfa.client, Role::Editor).await?,
    };
    let admin = User::factory().create().await?;
    let seeded: BTreeSet<EntityKey> = Graph::load().await?.keys().collect();
    let crossed = crossed_fixture(app, &alfa, &people.editor).await?;
    ai_connection().await?;
    let plan = plan(app, &alfa, &crossed).await?;
    assert_nothing_left_out(app, &alfa, &crossed, &plan).await?;
    let asks: Vec<&Ask> = plan.iter().filter(|ask| ask.part() == part).collect();
    let secrets = Secrets::hidden_from(&alfa.client).await?;
    let unmarked = without_their_names(&alfa.client).await?;
    let changes = Change::query().count().await?;

    let first = read_all(app, &people, &crossed, &asks).await?;
    for (place, read) in &first {
        let found = secrets.found_in(read);
        assert!(found.is_empty(), "{place} shows another client: {found:?}");
        let read = unmarked(read);
        let at = read
            .find(MARK)
            .map(|at| &read[at.saturating_sub(80)..(at + 80).min(read.len())]);
        assert!(
            at.is_none(),
            "{place} shows another client: …{}…",
            at.unwrap_or_default()
        );
    }
    assert_eq!(Change::query().count().await?, changes, "reading changes nothing");
    if part == Part::Assistant {
        assert_their_zone_is_only_named(app, &people).await?;
    }
    let whole = read_of(&app.get("/subdomains").acting_as(&admin).await, "");

    let before = Graph::load().await?;
    vary_their_items(&alfa.client, &seeded).await?;
    let left = left_as_they_were(&before, &Graph::load().await?, &alfa.client, &seeded);
    assert!(
        left.is_empty(),
        "give these values of the other client a mark in the fixture: {left:#?}"
    );
    assert_ne!(whole, read_of(&app.get("/subdomains").acting_as(&admin).await, ""));
    let second = read_all(app, &people, &crossed, &asks).await?;

    let differences = differences_between(&first, &second);
    assert!(
        differences.is_empty(),
        "{} of {} reads tell what the other client's items hold:\n{}",
        differences.len(),
        first.len(),
        differences.join("\n")
    );
    if part == Part::Refusals {
        assert_no_deletion_tells_theirs(app, &alfa, &crossed, &people.editor).await?;
    }

    Ok(())
}

/// The name of the other client's zone that they ask the assistant about comes back, and only that.
async fn assert_their_zone_is_only_named(app: &Application, people: &People) -> laravel::Result<()> {
    for user in [&people.viewer, &people.editor] {
        let answer = tool_answer(app, user, "review_dns", json!({ "domains": ["sembunyi-0.example"] })).await?;
        let answer: Value = serde_json::from_str(&answer).unwrap_or_default();
        assert_eq!(
            answer["content"][0]["output"]["value"],
            json!([{ "name": "sembunyi-0.example", "failure": "This domain isn't in the inventory." }]),
            "{:?} reads their zone",
            user.role
        );
    }

    forget_chats().await
}

/// A deletion that goes through changes what the next build reads, so it's read once, at the end.
async fn assert_no_deletion_tells_theirs(
    app: &Application,
    alfa: &Alfa,
    crossed: &Crossed,
    editor: &User,
) -> laravel::Result<()> {
    let secrets = Secrets::hidden_from(&alfa.client).await?;
    let graph = Graph::load().await?;
    let item_routes = item_routes(app);
    for key in crossed.touched.iter().filter(|key| !is_in_use(&graph, **key)) {
        let Some(uri) = deletion_of(&item_routes, *key) else {
            continue;
        };
        let response = app.delete(&uri).acting_as(editor).await;
        let told = format!("{} {}", page_text(&response), toast_after(app, editor, &response).await);
        let found = secrets.found_in(&told);
        assert!(found.is_empty(), "DELETE {uri} shows another client: {found:?}");
        assert!(!told.contains("teduh"), "DELETE {uri} shows another client: {told}");
    }

    Ok(())
}

#[laravel::test]
async fn nothing_that_their_items_point_at_or_that_points_at_theirs_shows_on_a_viewers_page(
    app: Application,
) -> laravel::Result<()> {
    walk(&app, Part::ViewerPages).await
}

#[laravel::test]
async fn nothing_that_their_items_point_at_or_that_points_at_theirs_shows_on_an_editors_page(
    app: Application,
) -> laravel::Result<()> {
    walk(&app, Part::EditorPages).await
}

#[laravel::test]
async fn nothing_that_their_items_point_at_or_that_points_at_theirs_shows_in_the_assistant(
    app: Application,
) -> laravel::Result<()> {
    walk(&app, Part::Assistant).await
}

#[laravel::test]
async fn nothing_that_their_items_point_at_or_that_points_at_theirs_shows_in_a_refusal(
    app: Application,
) -> laravel::Result<()> {
    walk(&app, Part::Refusals).await
}

fn worst(steps: &[Step]) -> Option<StepStatus> {
    [StepStatus::Problem, StepStatus::Unknown, StepStatus::Ok]
        .into_iter()
        .find(|status| steps.iter().any(|step| step.status == *status))
}

/// The paths of A's hosts that are aliases of the other client's names, made from a seed, read the same
/// whatever the other client's items hold, while the whole paths don't.
#[laravel::test]
async fn a_path_into_the_other_clients_names_reads_the_same_whatever_they_hold(
    _app: Application,
) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let seeded: BTreeSet<EntityKey> = Graph::load().await?.keys().collect();
    let hosts = crossed_hosts(&alfa, 7, 300).await?;
    let clearance = access_of(&alfa.client, Role::Viewer);
    let paths = async |graph: Graph| -> BTreeMap<String, String> {
        graph
            .paths()
            .into_iter()
            .filter(|path| hosts.contains(&path.host))
            .map(|path| (path.host.clone(), format!("{path:?}")))
            .collect()
    };
    let told = paths(Graph::load_for(&clearance).await?).await;
    let whole = paths(Graph::load().await?).await;
    assert_eq!(told.len(), hosts.len());

    let before = Graph::load().await?;
    vary_their_items(&alfa.client, &seeded).await?;
    let left = left_as_they_were(&before, &Graph::load().await?, &alfa.client, &seeded);
    assert!(
        left.is_empty(),
        "give these values of the other client a mark in the generator: {left:#?}"
    );

    let differences = differences_between(&told, &paths(Graph::load_for(&clearance).await?).await);
    assert!(differences.is_empty(), "{}", differences.join("\n"));
    let varied = differences_between(&whole, &paths(Graph::load().await?).await);
    assert!(
        varied.len() * 2 > hosts.len(),
        "the variation reaches only {} paths",
        varied.len()
    );

    Ok(())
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

    let part = Graph::load_for(&Clearance {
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
    assert!(Clearance::of(&sari).await?.sees_every_client());

    Ok(())
}

#[laravel::test]
async fn whoever_sees_every_client_keeps_every_page_open(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;

    for (user, sees_every_client) in [
        (person(Role::Admin).await?, true),
        (person(Role::Editor).await?, true),
        (limited_to(&alfa.client, Role::Editor).await?, false),
    ] {
        for uri in ["/", "/domains"] {
            let props = props_of(&app.get(uri).acting_as(&user).await);
            let closed = props["user"]["closed"].as_array().map_or(0, Vec::len);

            assert_eq!(props["user"]["sees_every_client"], json!(sees_every_client), "{uri}");
            assert_eq!(closed == 0, sees_every_client, "{uri}");
        }
    }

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
    let access = Clearance::of(&sari).await?;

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
    let part = Graph::load_for(&Clearance {
        role: Role::Viewer,
        limits: Some(limits_of(&alfa.client)),
        storages: Default::default(),
    })
    .await?;
    let truth: BTreeSet<_> = whole
        .problems(&whole.paths())
        .into_iter()
        .map(|problem| (problem.code, problem.entity, problem.host.map(|host| host.to_string())))
        .collect();

    for problem in part.problems(&part.paths()) {
        assert!(part.row(problem.entity).is_some());
        assert!(truth.contains(&(problem.code, problem.entity, problem.host.map(|host| host.to_string()))));
    }

    Ok(())
}

/// An item with two differences, and one with two problems of the same code, read the same for someone
/// with limits as for an admin: every problem is told once, and from itself.
#[laravel::test]
async fn every_problem_on_their_item_is_told_once_as_to_an_admin(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let admin = User::factory().create().await?;
    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    let tunnel = create!(Hop {
        name: "alfa-terowongan-dua",
        category: HopCategory::Proxy,
        kind: "tunnel",
    })
    .await?;
    relate(&tunnel, RelationType::BelongsToProject, &alfa.project).await?;
    let origin = create!(ComputeNode {
        name: "alfa-asal-tiga",
        category: ComputeCategory::Host,
        environment_id: alfa.server.environment_id,
        attributes: json!({ "recorded_public_ip": "203.0.113.214" }),
    })
    .await?;
    relate(&origin, RelationType::BelongsToProject, &alfa.project).await?;
    let observation: Observation = serde_json::from_value(json!({ "edge": { "tunnels": [{
        "id": "alfa-terowongan-dua-id",
        "name": "alfa-terowongan-dua",
        "status": "healthy",
        "connectors": [{ "address": "203.0.113.214", "version": null, "places": [] }],
        "ingress": null,
        "is_private_network": false,
    }] } }))?;
    create!(LinkedAccount::factory() {
        name: "Cloudflare Alfa",
        observation,
        synced_at: laravel::now().timestamp(),
    })
    .await?;
    let deployment = Deployment::find_or_fail(alfa.workload.deployment_id).await?;
    for name in ["Pegawai Lama", "Pegawai Pindah"] {
        let person = create!(Person { name, active: false }).await?;
        relate(&deployment, RelationType::AssignedTo, &person).await?;
    }
    let labels = [
        json!("alfa-terowongan-dua"),
        json!(Graph::load().await?.label((&deployment).into())),
    ];
    let read = async |user: &User| {
        let problems = props_of(&app.get("/problems").acting_as(user).await)["problems"].clone();
        let mut read: Vec<Value> = problems
            .as_array()
            .into_iter()
            .flatten()
            .filter(|problem| labels.contains(&problem["label"]))
            .cloned()
            .collect();
        for problem in &mut read {
            problem.as_object_mut().map(|problem| problem.remove("is_unchangeable"));
        }
        read
    };

    let truth = read(&admin).await;
    let codes: Vec<&Value> = truth.iter().map(|problem| &problem["code"]).collect();
    assert_eq!(codes.iter().filter(|code| **code == "differs_from_provider").count(), 2);
    assert_eq!(codes.iter().filter(|code| **code == "pic_inactive").count(), 2);
    assert_eq!(read(&viewer).await, truth);

    Ok(())
}

/// The problems that A's items have with the other client's, by their code and A's item: the ones told with
/// none of their values, and the ones whose values A sees anyway, such as a provider that A's domain uses.
struct Across {
    hidden: Vec<(&'static str, EntityKey)>,
    named: Vec<(&'static str, EntityKey)>,
}

/// Problems of A's items that the other client's items cause or share, one of every kind whose values
/// come from items, with each value the other client's alone in one of them.
async fn problems_across(alfa: &Alfa) -> laravel::Result<Across> {
    let portal = Project::query()
        .filter(Project::name.eq("Portal"))
        .first_or_fail()
        .await?;
    let staging = Environment::query()
        .filter(Environment::name.eq("Staging"))
        .first_or_fail()
        .await?;
    let production = alfa.server.environment_id;
    let own = &alfa.project;
    let mut expected = Vec::new();
    let mut named = Vec::new();

    // A proxy of A's with rules of both clients at its port, two ports of A's at the other client's address,
    // and a port of theirs beside one of A's at another address of A's.
    let gate = item_of(
        create!(Hop {
            name: "alfa-gerbang",
            category: HopCategory::Proxy
        }),
        own,
    )
    .await?;
    relate(&gate, RelationType::RunsOn, &alfa.server).await?;
    let address = item_of(
        create!(Ip {
            address: "203.0.113.150",
            exposure: Exposure::Public
        }),
        own,
    )
    .await?;
    let door = create!(HopListener {
        hop: &gate,
        ip: &address,
        port: 443u16
    })
    .await?;
    create!(Certificate {
        listener: &door,
        hostnames: "lain.alfa.example"
    })
    .await?;
    let twice = item_of(
        create!(HopRule {
            listener: &door,
            match_host: "ganda.alfa.example",
            match_path: "/"
        }),
        own,
    )
    .await?;
    item_of(
        create!(HopRule {
            listener: &door,
            match_host: "ganda.alfa.example",
            match_path: "/"
        }),
        &portal,
    )
    .await?;
    expected.push(("duplicate_match", EntityKey::from(&twice)));
    let domain = Domain::query()
        .filter(Domain::name.eq("alfa.example"))
        .first_or_fail()
        .await?;
    let uncovered = create!(Subdomain {
        hostname: "ganda.alfa.example",
        domain: &domain
    })
    .await?;
    create!(DnsRecord {
        subdomain: &uncovered,
        record_type: "A",
        target: "203.0.113.150"
    })
    .await?;
    expected.push(("cert_hostname", EntityKey::from(&uncovered)));

    let their_address = item_of(
        create!(Ip {
            address: "198.18.0.170"
        }),
        &portal,
    )
    .await?;
    let their_gate = item_of(
        create!(Hop {
            name: format!("{MARK}-gerbang"),
            category: HopCategory::Proxy
        }),
        &portal,
    )
    .await?;
    let second = item_of(
        create!(Hop {
            name: "alfa-gerbang-dua",
            category: HopCategory::Proxy
        }),
        own,
    )
    .await?;
    let clash = item_of(
        create!(HopListener {
            hop: &gate,
            ip: &their_address,
            port: 9000u16
        }),
        own,
    )
    .await?;
    item_of(
        create!(HopListener {
            hop: &second,
            ip: &their_address,
            port: 9000u16
        }),
        own,
    )
    .await?;
    expected.push(("listener_conflict", EntityKey::from(&clash)));
    let shared = item_of(
        create!(Ip {
            address: "203.0.113.152"
        }),
        own,
    )
    .await?;
    let crowded = create!(HopListener {
        hop: &gate,
        ip: &shared,
        port: 9001u16
    })
    .await?;
    create!(HopListener {
        hop: &their_gate,
        ip: &shared,
        port: 9001u16
    })
    .await?;
    expected.push(("listener_conflict", EntityKey::from(&crowded)));

    // A critical app of A's beside an app of theirs on a server of theirs, depending on theirs, and running
    // on two servers of theirs that are both on one of A's.
    let their_server = item_of(
        create!(ComputeNode {
            name: format!("{MARK}-lintas"),
            category: ComputeCategory::Host,
            environment_id: production,
        }),
        &portal,
    )
    .await?;
    let our_app = item_of(
        create!(App {
            service_name: "alfa-lintas",
            tier: 1u8
        }),
        own,
    )
    .await?;
    let our_deployment = create!(Deployment {
        app: &our_app,
        environment_id: production.unwrap_or_default(),
    })
    .await?;
    let ours = create!(Workload {
        deployment: &our_deployment,
        role: "web",
        listen_address: "0.0.0.0",
        listen_port: 9200u16,
    })
    .await?;
    relate(&ours, RelationType::RunsOn, &their_server).await?;
    let their_app = item_of(
        create!(App {
            service_name: format!("{MARK}-lintas"),
            tier: 2u8
        }),
        &portal,
    )
    .await?;
    let their_deployment = create!(Deployment {
        app: &their_app,
        environment_id: production.unwrap_or_default(),
    })
    .await?;
    let theirs = create!(Workload {
        deployment: &their_deployment,
        role: "web",
        listen_address: "0.0.0.0",
        listen_port: 9200u16,
    })
    .await?;
    relate(&theirs, RelationType::RunsOn, &their_server).await?;
    expected.push(("listen_conflict", EntityKey::from(&ours)));
    expected.push(("spof_host", EntityKey::from(&ours)));
    let mother = item_of(
        create!(ComputeNode {
            name: "alfa-induk",
            category: ComputeCategory::Host,
            environment_id: production,
        }),
        own,
    )
    .await?;
    let worker = create!(Workload {
        deployment: &our_deployment,
        role: "worker"
    })
    .await?;
    for name in ["mesin-1", "mesin-2"] {
        let machine = item_of(
            create!(ComputeNode {
                name: format!("{MARK}-{name}"),
                category: ComputeCategory::Host,
                environment_id: production,
            }),
            &portal,
        )
        .await?;
        relate(&machine, RelationType::RunsOn, &mother).await?;
        relate(&worker, RelationType::RunsOn, &machine).await?;
    }
    expected.push(("spof_host", EntityKey::from(&worker)));
    let wrong_port = item_of(
        create!(HopRule {
            listener: &door,
            match_host: "port.alfa.example",
            target_workload: &theirs,
            target_port: 9300u16,
        }),
        own,
    )
    .await?;
    expected.push(("port_mismatch", EntityKey::from(&wrong_port)));
    let to_theirs = create!(Subdomain {
        hostname: "port.alfa.example",
        domain: &domain
    })
    .await?;
    create!(DnsRecord {
        subdomain: &to_theirs,
        record_type: "A",
        target: "203.0.113.150"
    })
    .await?;
    let mut depends = relate(&our_deployment, RelationType::DependsOn, &their_deployment).await?;
    update!(depends {
        fields: json!({ "strength": "hard" })
    })
    .await?;
    expected.push(("tier_inversion", EntityKey::from(&our_deployment)));

    // A critical app of theirs that only A's proxy leads to, away from the server of their other one.
    let their_zone = item_of(
        create!(Domain {
            name: format!("{MARK}-lintas.example")
        }),
        &portal,
    )
    .await?;
    let their_name = create!(Subdomain {
        hostname: format!("jalan.{MARK}-lintas.example"),
        domain: &their_zone
    })
    .await?;
    create!(DnsRecord {
        subdomain: &their_name,
        record_type: "A",
        target: "203.0.113.150"
    })
    .await?;
    let critical = item_of(
        create!(App {
            service_name: format!("{MARK}-utama"),
            tier: 1u8
        }),
        &portal,
    )
    .await?;
    let critical = create!(Deployment {
        app: &critical,
        environment_id: production.unwrap_or_default(),
    })
    .await?;
    let critical = create!(Workload {
        deployment: &critical,
        role: "web"
    })
    .await?;
    relate(&critical, RelationType::RunsOn, &alfa.server).await?;
    item_of(
        create!(HopRule {
            listener: &door,
            match_host: their_name.hostname.as_str(),
            target_workload: &critical,
        }),
        &portal,
    )
    .await?;
    expected.push(("spof_hop", EntityKey::from(&gate)));

    // Stores of A's on servers of theirs: one keeps its backup there and is open to anyone, one's server is
    // decommissioned.
    let store = item_of(
        create!(DataStore {
            name: "alfa-gudang-lintas",
            kind: "postgresql",
            backup_target: "lokal",
        }),
        own,
    )
    .await?;
    relate(&store, RelationType::RunsOn, &their_server).await?;
    expected.push(("backup_same_server", EntityKey::from(&store)));
    let open = json!({ "stores": [{ "kind": "postgresql", "container": null, "resources": [], "open_port": 5432 }] });
    create!(ServerConnection {
        compute_node_id: their_server.id,
        host: "198.18.0.190",
        port: 22,
        username: format!("{MARK}-ssh-lintas"),
        discovery: serde_json::from_value::<ServerDiscovery>(open)?,
        read_at: laravel::now().timestamp(),
    })
    .await?;
    expected.push(("database_exposed", EntityKey::from(&store)));
    let retired = item_of(
        create!(ComputeNode {
            name: format!("{MARK}-pensiun"),
            category: ComputeCategory::Host,
            lifecycle: Lifecycle::Decommissioned,
        }),
        &portal,
    )
    .await?;
    let old_store = item_of(
        create!(DataStore {
            name: "alfa-gudang-lama",
            kind: "postgresql"
        }),
        own,
    )
    .await?;
    relate(&old_store, RelationType::RunsOn, &retired).await?;
    expected.push(("refs_decommissioned", EntityKey::from(&old_store)));

    // A router of A's that a rule of theirs passes on to a database port.
    let router = item_of(
        create!(Hop {
            name: "alfa-penerus",
            category: HopCategory::Forwarding
        }),
        own,
    )
    .await?;
    let public = item_of(
        create!(Ip {
            address: "203.0.113.151",
            exposure: Exposure::Public
        }),
        own,
    )
    .await?;
    let forwarded = create!(HopListener {
        hop: &router,
        ip: &public,
        port: 8081u16
    })
    .await?;
    item_of(
        create!(HopRule {
            listener: &forwarded,
            target_port: 5432u16
        }),
        &portal,
    )
    .await?;
    expected.push(("database_exposed", EntityKey::from(&forwarded)));

    // A production host of A's at the address of a staging server of theirs.
    let prod = item_of(
        create!(App {
            service_name: "prod.alfa.example"
        }),
        own,
    )
    .await?;
    let prod = create!(Deployment {
        app: &prod,
        environment_id: production.unwrap_or_default(),
    })
    .await?;
    create!(Workload {
        deployment: &prod,
        role: "web"
    })
    .await?;
    let prod_host = create!(Subdomain {
        hostname: "prod.alfa.example",
        domain: &domain
    })
    .await?;
    create!(DnsRecord {
        subdomain: &prod_host,
        record_type: "A",
        target: "198.18.0.175"
    })
    .await?;
    item_of(
        create!(ComputeNode {
            name: format!("{MARK}-uji"),
            category: ComputeCategory::Host,
            environment: &staging,
            attributes: json!({ "recorded_public_ip": "198.18.0.175" }),
        }),
        &portal,
    )
    .await?;
    expected.push(("prod_dns_other_env", EntityKey::from(&prod_host)));
    // And one whose address record is theirs, at the address of a staging server of A's.
    let other_prod = item_of(
        create!(App {
            service_name: "produksi.alfa.example"
        }),
        own,
    )
    .await?;
    let other_prod = create!(Deployment {
        app: &other_prod,
        environment_id: production.unwrap_or_default(),
    })
    .await?;
    create!(Workload {
        deployment: &other_prod,
        role: "web"
    })
    .await?;
    let their_record_host = create!(Subdomain {
        hostname: "produksi.alfa.example",
        domain: &domain
    })
    .await?;
    item_of(
        create!(DnsRecord {
            subdomain: &their_record_host,
            record_type: "A",
            target: "203.0.113.176"
        }),
        &portal,
    )
    .await?;
    item_of(
        create!(ComputeNode {
            name: "alfa-uji",
            category: ComputeCategory::Host,
            environment: &staging,
            attributes: json!({ "recorded_public_ip": "203.0.113.176" }),
        }),
        own,
    )
    .await?;
    expected.push(("prod_dns_other_env", EntityKey::from(&their_record_host)));

    // Domains of A's whose DNS host and mailbox are providers of theirs, and whose mail arrives at a server
    // of theirs.
    let their_dns = item_of(
        create!(Provider::factory() {
            name: format!("{MARK}-dns"),
            ns_hint: format!("ns.{MARK}-dns.example"),
        }),
        &portal,
    )
    .await?;
    let their_mail = item_of(create!(Provider::factory() { name: format!("{MARK}-surat") }), &portal).await?;
    let google = item_of(create!(Provider::factory() { name: "Google Workspace Alfa" }), own).await?;
    let elsewhere = item_of(
        create!(Domain {
            name: "alfa-lintas.example",
            nameservers: "ns1.alfa-dns.example"
        }),
        own,
    )
    .await?;
    relate(&elsewhere, RelationType::DnsHostedAt, &their_dns).await?;
    relate(&elsewhere, RelationType::MailAt, &their_mail).await?;
    named.push(("domain_ns_mismatch", EntityKey::from(&elsewhere)));
    named.push(("mail_undeliverable", EntityKey::from(&elsewhere)));
    item_of(
        create!(ComputeNode {
            name: format!("{MARK}-surat-mesin"),
            category: ComputeCategory::Host,
            attributes: json!({ "recorded_public_ip": "198.18.0.160" }),
        }),
        &portal,
    )
    .await?;
    let mailed = item_of(
        create!(Domain {
            name: "alfa-surat.example"
        }),
        own,
    )
    .await?;
    relate(&mailed, RelationType::MailAt, &google).await?;
    let mail_servers = [
        json!({ "host": format!("mx.{MARK}-lintas.example"), "addresses": ["198.18.0.160"] }),
        json!({ "host": "aspmx.l.google.com", "addresses": ["142.250.4.26"] }),
    ];
    for (checked, servers) in [(&mailed, json!(mail_servers)), (&elsewhere, json!([]))] {
        create!(MailCheck {
            domain_id: checked.id,
            records: serde_json::from_value::<MailRecords>(json!({ "servers": servers }))?,
            checked_at: laravel::now().timestamp(),
        })
        .await?;
    }
    expected.push(("mail_detour", EntityKey::from(&mailed)));
    expected.push(("mail_split", EntityKey::from(&mailed)));

    // A subscription of A's that a project of theirs shares, and one of theirs that A's host runs on.
    let shared = item_of(
        create!(Subscription {
            plan_name: "Alfa Bersama",
            service_kind: ServiceKind::SharedHosting,
        }),
        own,
    )
    .await?;
    relate(&shared, RelationType::BelongsToProject, &portal).await?;
    expected.push(("subscription_split_missing", EntityKey::from(&shared)));
    let their_plan = item_of(
        create!(Subscription {
            plan_name: format!("{MARK} Paket"),
            service_kind: ServiceKind::Vps,
            expires_on: laravel::now().date().saturating_add(5.days()),
        }),
        &portal,
    )
    .await?;
    relate(&their_plan, RelationType::Covers, &their_server).await?;
    let through = create!(Subdomain {
        hostname: "lintas.alfa.example",
        domain: &domain
    })
    .await?;
    create!(DnsRecord {
        subdomain: &through,
        record_type: "A",
        target: "203.0.113.150"
    })
    .await?;
    item_of(
        create!(HopRule {
            listener: &door,
            match_host: "lintas.alfa.example",
            target_workload: &ours,
        }),
        own,
    )
    .await?;
    expected.push(("prod_subscription_expiring", EntityKey::from(&through)));

    Ok(Across {
        hidden: expected,
        named,
    })
}

/// A problem of A's item that the other client's items cause or share is told once, with none of its
/// values: not what those items are called, how many there are, or what they hold. One whose values A
/// sees anyway is told as it is.
#[laravel::test]
async fn a_problem_that_their_items_cause_or_share_tells_none_of_its_values(_app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let across = problems_across(&alfa).await?;
    let whole = Graph::load().await?;
    let found = whole.problems(&whole.paths());
    let part = Graph::load_for(&access_of(&alfa.client, Role::Viewer)).await?;
    let told = part.problems(&part.paths());
    let on = |problems: &[Problem], code: &str, key: EntityKey| -> Vec<Problem> {
        problems
            .iter()
            .filter(|problem| json!(problem.code) == code && problem.entity == key)
            .cloned()
            .collect()
    };

    for (code, key) in across.hidden {
        let truth = on(&found, code, key);
        assert!(
            truth.iter().any(|problem| !problem.values.to_map().is_empty()),
            "{code} isn't found on {key}"
        );
        let told = on(&told, code, key);
        assert_eq!(told.len(), 1, "{code} on {key} is told {} times", told.len());
        assert!(
            told[0].has_hidden_cause && told[0].values.to_map().is_empty(),
            "{code} on {key} tells {:?}",
            told[0].values
        );
    }
    for (code, key) in across.named {
        let truth = on(&found, code, key);
        let told = on(&told, code, key);
        assert_eq!(told.len(), 1, "{code} on {key} is told {} times", told.len());
        assert!(
            !told[0].has_hidden_cause
                && !told[0].values.to_map().is_empty()
                && truth
                    .iter()
                    .any(|problem| problem.values.to_map() == told[0].values.to_map()),
            "{code} on {key} tells {:?}",
            told[0].values
        );
    }

    Ok(())
}

#[laravel::test]
async fn the_ai_of_someone_with_limits_only_knows_their_clients(_app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let access = Clearance {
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

fn access_of(client: &Client, role: Role) -> Clearance {
    Clearance {
        role,
        limits: Some(limits_of(client)),
        storages: Default::default(),
    }
}

/// The props of an Inertia page.
fn props_of(response: &laravel::testing::TestResponse) -> Value {
    page_of(response)["props"].clone()
}

fn page_of(response: &laravel::testing::TestResponse) -> Value {
    let text = page_text(response);
    let start = text
        .find(r#"data-page="app""#)
        .and_then(|at| text[at..].find('>').map(|end| at + end + 1));
    let page = start.and_then(|start| text[start..].find("</script>").map(|end| &text[start..start + end]));

    page.and_then(|page| serde_json::from_str::<Value>(page).ok())
        .unwrap_or_default()
}

fn labels(list: &Value) -> Vec<&str> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["label"].as_str())
        .collect()
}

fn item<'a>(props: &'a Value, label: &str) -> &'a Value {
    let items = props["items"]["data"].as_array().expect("a list of items");

    items
        .iter()
        .find(|item| item["label"] == label)
        .unwrap_or_else(|| panic!("{label} is listed"))
}

fn domain_in(project: &Project, name: &str) -> Value {
    json!({
        "name": name,
        "renewal": {},
        "details": {
            "lifecycle": "active",
            "links": [{ "rel_type": "belongs_to_project", "targets": [{ "entity_type": "project", "id": project.id }] }],
        },
    })
}

#[laravel::test]
async fn the_history_tells_what_is_about_their_items_also_after_a_deletion(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let admin = User::factory().create().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    let b_domain = Domain::query()
        .filter(Domain::name.eq("example.net"))
        .first_or_fail()
        .await?;

    app.post("/domains")
        .acting_as(&editor)
        .json(domain_in(&alfa.project, "alfa-hapus.example"))
        .await
        .assert_redirect();
    let own = Domain::query()
        .filter(Domain::name.eq("alfa-hapus.example"))
        .first_or_fail()
        .await?;
    app.delete(format!("/domains/{}", own.id))
        .acting_as(&editor)
        .await
        .assert_redirect();
    app.delete(format!("/domains/{}?force=true", b_domain.id))
        .acting_as(&admin)
        .await
        .assert_redirect();

    let changes = props_of(&app.get("/changes").acting_as(&viewer).await)["changes"].to_string();
    assert_eq!(changes.matches("alfa-hapus.example").count(), 2, "{changes}");
    assert!(changes.contains("hypervisor-1"));
    for other in ["Portal", "Klien Contoh", "vm-app-1", "example.net"] {
        assert!(!changes.contains(other), "the history names {other}: {changes}");
    }

    Ok(())
}

#[laravel::test]
async fn someone_with_limits_takes_back_only_a_deletion_of_theirs(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let admin = User::factory().create().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;

    app.delete(format!("/compute-nodes/{}?force=true", alfa.server.id))
        .acting_as(&editor)
        .await
        .assert_redirect();
    let own = Change::query().latest(Change::id).first_or_fail().await?;
    app.post(format!("/changes/{}/restoration", own.id))
        .acting_as(&editor)
        .await
        .assert_redirect();
    assert!(ComputeNode::find(alfa.server.id).await?.is_some());
    assert!(
        Graph::load()
            .await?
            .scope(&limits_of(&alfa.client))
            .may_change((&alfa.server).into())
    );

    let other = ComputeNode::query()
        .filter(ComputeNode::name.eq("vps-staging"))
        .first_or_fail()
        .await?;
    app.delete(format!("/compute-nodes/{}?force=true", other.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    let theirs = Change::query().latest(Change::id).first_or_fail().await?;
    app.post(format!("/changes/{}/restoration", theirs.id))
        .acting_as(&editor)
        .await
        .assert_not_found();
    assert!(ComputeNode::find(other.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn an_undo_that_a_taken_name_stops_tells_them_why(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let admin = person(Role::Admin).await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let portal = Project::query()
        .filter(Project::name.eq("Portal"))
        .first_or_fail()
        .await?;
    let domain = Domain::query()
        .filter(Domain::name.eq("alfa.example"))
        .first_or_fail()
        .await?;

    app.delete(format!("/domains/{}?force=true", domain.id))
        .acting_as(&editor)
        .await
        .assert_redirect();
    let deletion = Change::query()
        .filter(Change::snapshot.is_not_null())
        .latest(Change::id)
        .first_or_fail()
        .await?;
    app.post("/domains")
        .acting_as(&admin)
        .json(domain_in(&portal, "alfa.example"))
        .await
        .assert_redirect();

    let undo = app
        .post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&editor)
        .await;
    let next = page_of(&app.get("/changes").acting_as(&editor).with_cookies_from(&undo).await);
    assert_eq!(
        next["props"]["errors"]["restoration"],
        json!("Namanya sudah dipakai item lain, jadi tidak bisa dipulihkan.")
    );
    assert!(Domain::find(domain.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn what_came_back_from_a_deletion_of_theirs_is_read_by_where_it_is_now(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let admin = User::factory().create().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    let portal = Project::query()
        .filter(Project::name.eq("Portal"))
        .first_or_fail()
        .await?;
    let domain = Domain::query()
        .filter(Domain::name.eq("alfa.example"))
        .first_or_fail()
        .await?;
    let www = Subdomain::query()
        .filter(Subdomain::hostname.eq("www.alfa.example"))
        .first_or_fail()
        .await?;
    let (item, side) = (EntityKey::from(&domain), EntityKey::from(&www));
    let last_deletion = async || {
        Change::query()
            .filter(Change::snapshot.is_not_null())
            .latest(Change::id)
            .first_or_fail()
            .await
    };

    app.delete(format!("/domains/{}?force=true", domain.id))
        .acting_as(&editor)
        .await
        .assert_redirect();
    let deletion = last_deletion().await?;
    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&editor)
        .await
        .assert_redirect();
    app.post("/domains")
        .acting_as(&editor)
        .json(domain_in(&alfa.project, "alfa-tetap-hapus.example"))
        .await
        .assert_redirect();
    let stays_away = Domain::query()
        .filter(Domain::name.eq("alfa-tetap-hapus.example"))
        .first_or_fail()
        .await?;
    app.delete(format!("/domains/{}", stays_away.id))
        .acting_as(&editor)
        .await
        .assert_redirect();

    app.post("/project-assignments")
        .acting_as(&admin)
        .json(json!({ "project_id": portal.id, "entities": [item] }))
        .await
        .assert_redirect();
    let graph = Graph::load().await?;
    let scope = graph.scope(&limits_of(&alfa.client));
    assert!(!scope.sees(item) && !scope.sees(side), "both are another client's now");
    app.put(format!("/domains/{}", domain.id))
        .acting_as(&admin)
        .json(json!({
            "name": "alfa.example",
            "renewal": {},
            "details": {
                "lifecycle": "active",
                "notes": "catatan-b-rahasia",
                "links": [{ "rel_type": "belongs_to_project", "targets": [{ "entity_type": "project", "id": portal.id }] }],
            },
        }))
        .await
        .assert_valid(&[]);
    app.put(format!("/subdomains/{}", www.id))
        .acting_as(&admin)
        .json(json!({
            "hostname": "www.alfa.example",
            "details": { "lifecycle": "active", "notes": "catatan-sub-rahasia" },
        }))
        .await
        .assert_valid(&[]);
    let edit = Change::query()
        .filter(Change::entity_type.eq(EntityType::Subdomain) & Change::entity_id.eq(www.id))
        .latest(Change::id)
        .first_or_fail()
        .await?;

    let is_about = |row: &Value| {
        [item, side]
            .iter()
            .any(|key| row["entity_type"] == json!(key.entity_type) && row["entity_id"] == json!(key.id))
    };
    let mut undos = vec![deletion.id, edit.id];
    for is_deleted_there in [false, true] {
        if is_deleted_there {
            for path in [format!("subdomains/{}", www.id), format!("domains/{}", domain.id)] {
                app.delete(format!("/{path}?force=true"))
                    .acting_as(&admin)
                    .await
                    .assert_redirect();
                undos.push(last_deletion().await?.id);
            }
        }
        for user in [&viewer, &editor] {
            let rows = every_change(&app, user).await;
            let text = Value::Array(rows.clone()).to_string();
            assert!(
                !rows.iter().any(is_about),
                "{:?} reads what lives elsewhere now: {text}",
                user.role
            );
            for word in ["catatan-b-rahasia", "catatan-sub-rahasia", admin.name.as_str()] {
                assert!(!text.contains(word), "{:?} reads {word}: {text}", user.role);
            }
            assert_eq!(
                text.matches("alfa-tetap-hapus.example").count(),
                2,
                "a deletion that stays keeps telling"
            );

            let page = props_of(&app.get("/changes").acting_as(user).await);
            assert_eq!(page["changes"]["total"], json!(rows.len()));
            assert!(!page["people"].to_string().contains(&admin.name));
            for filter in [
                format!("item=domain:{}", domain.id),
                format!("item=subdomain:{}", www.id),
            ] {
                let filtered = props_of(&app.get(format!("/changes?{filter}")).acting_as(user).await);
                assert_eq!(
                    filtered["changes"]["total"],
                    json!(0),
                    "{:?} counts rows for {filter}",
                    user.role
                );
            }
        }
        for id in &undos {
            app.post(format!("/changes/{id}/restoration"))
                .acting_as(&editor)
                .await
                .assert_not_found();
        }
        let answer = tool_answer(&app, &editor, "list_changes", json!({})).await?;
        for word in ["catatan-b-rahasia", "catatan-sub-rahasia", admin.name.as_str()] {
            assert!(!answer.contains(word), "the assistant tells {word}: {answer}");
        }
    }

    Ok(())
}

#[laravel::test]
async fn their_record_works_at_an_address_they_dont_see_and_shows_nothing_behind_it(
    app: Application,
) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let record = |target: &str| {
        json!({
            "subdomain_id": alfa.record.subdomain_id,
            "record_type": "A",
            "target": target,
            "details": { "lifecycle": "active" },
        })
    };

    // B's proxy, and an address that nothing has, answer alike...
    for target in ["10.0.0.11", "198.51.100.200"] {
        app.put(format!("/dns-records/{}", alfa.record.id))
            .acting_as(&editor)
            .json(record(target))
            .await
            .assert_redirect();
        assert_eq!(DnsRecord::find_or_fail(alfa.record.id).await?.target, target);
    }
    app.post("/dns-records")
        .acting_as(&editor)
        .json(record("203.0.113.8"))
        .await
        .assert_redirect();

    let graph = Graph::load().await?;
    let scope = graph.scope(&limits_of(&alfa.client));
    let behind = graph.keys().filter(|key| {
        [
            "10.0.0.11",
            "203.0.113.8",
            "proxy-production",
            "proxy-staging",
            "vm-app-1",
        ]
        .contains(&graph.label(*key).as_str())
    });
    for key in behind {
        assert!(!scope.sees(key), "{} came into view", graph.label(key));
    }

    app.delete(format!("/dns-records/{}", alfa.record.id))
        .acting_as(&editor)
        .await
        .assert_redirect();
    assert!(DnsRecord::find(alfa.record.id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn a_path_through_another_clients_items_tells_its_true_status(_app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    everything_read(&alfa).await?;
    problems_across(&alfa).await?;
    let whole = Graph::load().await?;
    let part = Graph::load_for(&access_of(&alfa.client, Role::Viewer)).await?;
    let truth = whole.paths();
    let to_theirs = truth
        .iter()
        .find(|path| path.host == "port.alfa.example")
        .expect("a path");
    let theirs = to_theirs.workload_id.map(|id| EntityType::Workload.key(id));
    assert!(
        theirs.is_some_and(|key| part.row(key).is_none()),
        "{:?}",
        to_theirs.steps
    );
    assert!(
        to_theirs
            .servers
            .iter()
            .any(|id| part.row(EntityType::ComputeNode.key(*id)).is_none())
    );

    for path in part.paths() {
        let true_path = truth
            .iter()
            .find(|other| other.subdomain_id == path.subdomain_id)
            .expect("the same path");
        let sees = |key: EntityKey| part.row(key).is_some();

        assert_eq!(path.status, true_path.status, "{}", path.host);
        assert_eq!(worst(&path.steps), worst(&true_path.steps), "{}", path.host);
        assert!(path.steps.iter().all(|step| step.entity.is_none_or(sees)));
        let ends = path
            .workload_id
            .map(|id| EntityType::Workload.key(id))
            .into_iter()
            .chain(path.listeners.iter().map(|id| EntityType::HopListener.key(*id)))
            .chain(path.servers.iter().map(|id| EntityType::ComputeNode.key(*id)))
            .chain(path.reached.iter().copied());
        assert!(
            ends.into_iter().all(sees),
            "{} ends at another client's item",
            path.host
        );
        assert!(path.steps.len() <= true_path.steps.len());
    }

    let through = part
        .paths()
        .into_iter()
        .find(|path| path.host == "app.alfa.example")
        .expect("a path");
    let hidden: Vec<_> = truth
        .iter()
        .find(|path| path.host == "app.alfa.example")
        .map(|path| {
            path.steps
                .iter()
                .filter(|step| step.entity.is_some_and(|key| part.row(key).is_none()))
                .count()
        })
        .into_iter()
        .collect();
    assert!(hidden[0] >= 2, "the path passes several of B's items");
    let neutral = through
        .steps
        .iter()
        .filter(|step| step.entity.is_none() && step.note.is_none());
    assert_eq!(neutral.count(), 1, "{:?}", through.steps);

    Ok(())
}

/// Hosts of theirs that are aliases of the other client's names, behind the edge of their own DNS
/// provider and not: the other client's origin address, tunnel, a name outside the inventory, and a
/// chain over two of its names.
async fn aliases_into_their_zone(alfa: &Alfa) -> laravel::Result<Vec<String>> {
    let portal = Project::query()
        .filter(Project::name.eq("Portal"))
        .first_or_fail()
        .await?;
    let domain = Domain::query()
        .filter(Domain::name.eq("alfa.example"))
        .first_or_fail()
        .await?;
    let provider = create!(Provider {
        name: "Alfa DNS",
        category: "dns"
    })
    .await?;
    relate(&domain, RelationType::DnsHostedAt, &provider).await?;
    let edge = create!(Hop {
        name: "alfa-edge",
        category: HopCategory::Proxy,
        kind: "cdn",
        attributes: json!({ "provider_id": provider.id }),
    })
    .await?;
    relate(&edge, RelationType::BelongsToProject, &alfa.project).await?;
    let zone = create!(Domain {
        name: "sembunyi-zone.example"
    })
    .await?;
    relate(&zone, RelationType::BelongsToProject, &portal).await?;

    let mut theirs = Vec::new();
    let names = [
        ("satu", "origin", Some(("A", "198.18.0.201"))),
        ("dua", "tunnel", Some(("CNAME", "sembunyi-tunnel-id.cfargotunnel.com"))),
        ("tiga", "luar", Some(("CNAME", "sembunyi-vendor.example.net"))),
        (
            "empat",
            "rantai",
            Some(("CNAME", "sembunyi-ujung.sembunyi-zone.example")),
        ),
        ("", "sembunyi-ujung", None),
    ];
    for (ours, name, record) in names {
        let hidden = create!(Subdomain {
            hostname: format!("{name}.sembunyi-zone.example"),
            domain: &zone
        })
        .await?;
        if let Some((record_type, target)) = record {
            create!(DnsRecord {
                subdomain: &hidden,
                record_type,
                target
            })
            .await?;
        }
        for (prefix, proxied) in [("", true), ("langsung-", false)]
            .into_iter()
            .filter(|_| !ours.is_empty())
        {
            let own = create!(Subdomain {
                hostname: format!("{prefix}{ours}.alfa.example"),
                domain: &domain
            })
            .await?;
            create!(DnsRecord {
                subdomain: &own,
                record_type: "CNAME",
                target: hidden.hostname.clone(),
                proxied: Some(proxied),
            })
            .await?;
            theirs.push(own.hostname);
        }
    }

    Ok(theirs)
}

/// The steps of a host's path as someone reads them on the page of subdomains.
async fn steps_read(app: &Application, user: &User, host: &str) -> Vec<String> {
    fn steps(value: &Value) -> Option<&Value> {
        match value {
            Value::Object(fields) => fields
                .get("steps")
                .filter(|steps| steps.is_array())
                .or_else(|| fields.values().find_map(steps)),
            Value::Array(items) => items.iter().find_map(steps),
            _ => None,
        }
    }
    let page = props_of(&app.get("/subdomains").acting_as(user).await);
    let item = page["items"]["data"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|item| item.to_string().contains(&format!("\"host\":\"{host}\"")));

    item.and_then(steps)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|step| {
            let detail = step["detail"].as_str().map(|detail| format!(" ({detail})"));
            let note = step["note"].as_str().map(|note| format!(" [{note}]"));
            format!(
                "{} {}{}{}",
                step["kind"].as_str().unwrap_or_default(),
                step["label"].as_str().unwrap_or_default(),
                detail.unwrap_or_default(),
                note.unwrap_or_default()
            )
        })
        .collect()
}

#[laravel::test]
async fn a_path_past_their_own_edge_tells_nothing_that_the_other_clients_records_hold(
    app: Application,
) -> laravel::Result<()> {
    let _http = laravel::http::client::fake().prevent_stray_requests();
    let alfa = two_clients().await?;
    let hosts = aliases_into_their_zone(&alfa).await?;
    let admin = User::factory().create().await?;
    let unlimited = person(Role::Editor).await?;
    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let held = [
        "198.18.0.201",
        "sembunyi-tunnel-id",
        "sembunyi-vendor",
        "sembunyi-ujung",
    ];
    let own: Vec<String> = Graph::load()
        .await?
        .subdomains
        .iter()
        .filter(|subdomain| subdomain.hostname.ends_with(".alfa.example"))
        .map(|subdomain| EntityKey::from(subdomain).to_string())
        .collect();

    for user in [&viewer, &editor] {
        let page = page_text(&app.get("/subdomains").acting_as(user).await);
        let answer = tool_answer(&app, user, "look_at_items", json!({ "keys": own })).await?;
        for word in held {
            assert!(
                !page.contains(word),
                "the page of subdomains tells {word} to {:?}",
                user.role
            );
            assert!(!answer.contains(word), "look_at_items tells {word} to {:?}", user.role);
        }
    }
    assert_eq!(
        steps_read(&app, &viewer, "satu.alfa.example").await,
        [
            "dns origin.sembunyi-zone.example (CNAME)",
            "dns Item klien lain",
            "hop alfa-edge",
            "ip Item klien lain",
        ]
    );
    assert!(
        steps_read(&app, &viewer, "www.alfa.example")
            .await
            .contains(&"ip 198.51.100.77 (Alfa LAN)".to_owned())
    );
    for host in hosts.iter().map(String::as_str).chain(["www.alfa.example"]) {
        assert_eq!(
            steps_read(&app, &admin, host).await,
            steps_read(&app, &unlimited, host).await,
            "{host}"
        );
    }

    Ok(())
}

#[laravel::test]
async fn how_a_storage_and_its_backups_are_is_told_only_to_whoever_has_it(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let limited = limited_to(&alfa.client, Role::Editor).await?;
    let everyone = person(Role::Editor).await?;
    let storage = checked(storage("Arsip alfa").await?, "akun-alfa").await?;
    let store = DataStore::query()
        .filter(DataStore::name.eq("alfa-db"))
        .first_or_fail()
        .await?;
    let source = BackupSource::Database(Place {
        engine: Engine::Postgres,
        container: None,
    });
    let plan = create!(BackupPlan {
        data_store_id: store.id,
        compute_node_id: alfa.server.id,
        backup_destination_id: storage.id,
        source: source,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;
    create!(Backup {
        backup_plan_id: plan.id,
        backup_destination_id: storage.id,
        status: BackupStatus::Failed,
        failure: "kunci-alfa salah",
        started_at: laravel::now().timestamp(),
        finished_at: laravel::now().timestamp(),
    })
    .await?;

    for user in [&limited, &everyone] {
        for page in [
            "/backups",
            "/problems",
            "/data-stores",
            "/api/v1/problems",
            "/api/v1/inventory?kind=data_store",
        ] {
            let text = page_text(&read_page(&app, page, user).await?);
            for secret in ["kunci-alfa", "akun-alfa", "4200000000"] {
                assert!(!text.contains(secret), "{page} tells {} {secret}", user.email);
            }
        }
    }
    assert!(page_text(&app.get("/backups").acting_as(&limited).await).contains("alfa-db"));

    create!(StoragePermission {
        user_id: limited.id,
        backup_destination_id: storage.id,
        ability: StorageAbility::View,
    })
    .await?;
    let text = page_text(&app.get("/backups").acting_as(&limited).await);
    assert!(
        [
            "kunci-alfa",
            "4200000000",
            "Penyimpanan ini sedang tidak bisa dihubungi."
        ]
        .iter()
        .all(|told| text.contains(told))
    );
    // Where the storage is, and what it answered, stay with the admins who fix it...
    assert!(!text.contains("akun-alfa"));

    Ok(())
}

#[laravel::test]
async fn files_of_a_server_are_told_only_to_whoever_sees_the_server(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let beta = create!(Client { name: "Klien Beta" }).await?;
    let beta_project = create!(Project {
        client: &beta,
        name: "Beta Web"
    })
    .await?;
    let of_alfa = limited_to(&alfa.client, Role::Editor).await?;
    let of_beta = limited_to(&beta, Role::Editor).await?;
    let read = async |user: &User| -> laravel::Result<String> {
        let mut read = String::new();
        for page in ["/", "/backups", "/problems", "/data-stores"] {
            read += &read_of(&app.get(page).acting_as(user).await, page);
        }

        Ok(read)
    };
    let before = read(&of_beta).await?;

    let storage = storage("Arsip file").await?;
    let store = create!(DataStore {
        name: "/srv/rahasia-alfa (alfa-vm)",
        kind: "files"
    })
    .await?;
    let source = BackupSource::Paths {
        paths: vec!["/srv/rahasia-alfa".to_owned()],
        leave_out: vec!["*.pola-alfa".to_owned()],
    };
    let plan = create!(BackupPlan {
        data_store_id: store.id,
        compute_node_id: alfa.server.id,
        backup_destination_id: storage.id,
        source: source,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;
    let now = laravel::now().timestamp();
    create!(Backup {
        backup_plan_id: plan.id,
        backup_destination_id: storage.id,
        status: BackupStatus::Failed,
        failure: "/srv/rahasia-alfa doesn't exist on alfa-vm.",
        started_at: now,
        finished_at: now,
    })
    .await?;

    assert_eq!(read(&of_beta).await?, before);
    let seen = read(&of_alfa).await?;
    assert!(seen.contains("/srv/rahasia-alfa") && seen.contains("*.pola-alfa"));

    Relation::query()
        .filter(Relation::rel_type.eq(RelationType::BelongsToProject))
        .filter(Relation::from_type.eq(EntityType::ComputeNode) & Relation::from_id.eq(alfa.server.id))
        .delete()
        .await?;
    relate(&alfa.server, RelationType::BelongsToProject, &beta_project).await?;

    let seen = read(&of_alfa).await?;
    assert!(!seen.contains("rahasia-alfa") && !seen.contains("pola-alfa"));
    assert!(read(&of_beta).await?.contains("/srv/rahasia-alfa"));

    Ok(())
}

#[laravel::test]
async fn why_a_second_copy_failed_is_told_only_to_whoever_has_its_storage(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let limited = limited_to(&alfa.client, Role::Editor).await?;
    let first = storage("Arsip alfa").await?;
    let second = storage("Arsip kedua").await?;
    let given = |storage: &BackupDestination| {
        create!(StoragePermission {
            user_id: limited.id,
            backup_destination_id: storage.id,
            ability: StorageAbility::View,
        })
    };
    given(&first).await?;
    let store = DataStore::query()
        .filter(DataStore::name.eq("alfa-db"))
        .first_or_fail()
        .await?;
    let source = BackupSource::Database(Place {
        engine: Engine::Postgres,
        container: None,
    });
    let plan = create!(BackupPlan {
        data_store_id: store.id,
        compute_node_id: alfa.server.id,
        backup_destination_id: first.id,
        copy_destination_id: second.id,
        source: source,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;
    let now = laravel::now().timestamp();
    let backup = create!(Backup {
        backup_plan_id: plan.id,
        backup_destination_id: first.id,
        status: BackupStatus::Succeeded,
        started_at: now,
        finished_at: now,
    })
    .await?;
    let mut copy = create!(BackupCopy {
        backup_id: backup.id,
        backup_plan_id: plan.id,
        backup_destination_id: second.id,
        status: CopyStatus::Failed,
        tries: 3,
        failure: "token-kedua-satu ditolak",
        finished_at: now,
        created_at: now,
    })
    .await?;
    let read = async || -> laravel::Result<String> {
        let mut read = String::new();
        for page in ["/", "/backups", "/problems", "/data-stores"] {
            read += &read_of(&app.get(page).acting_as(&limited).await, page);
        }
        let part = Graph::load_for(&Clearance::of(&limited).await?).await?;
        let problems: Vec<Problem> = part
            .problems(&part.paths())
            .into_iter()
            .filter(|problem| json!(problem.code) == "backup_copy_failed")
            .collect();
        assert_eq!(problems.len(), 1);

        Ok(read + &json!(problems).to_string())
    };

    let told = read().await?;
    update!(copy {
        failure: "token-kedua-dua kedaluwarsa"
    })
    .await?;
    assert_eq!(read().await?, told);
    assert!(!told.contains("token-kedua"));

    given(&second).await?;
    assert!(read().await?.contains("token-kedua-dua kedaluwarsa"));

    Ok(())
}

/// A storage as its latest check left it: failing with what names its account, and with its space.
async fn checked(mut storage: BackupDestination, account: &str) -> laravel::Result<BackupDestination> {
    let now = laravel::now().timestamp();
    update!(storage {
        settings: json!({ "host": format!("{account}.example") }),
        checked_at: now,
        failure: format!("{account} ditolak"),
        failing_since: now,
        free_bytes: 4_200_000_000u64,
        usage_read_at: now,
    })
    .await?;

    Ok(storage)
}

#[laravel::test]
async fn providers_and_people_of_other_clients_are_only_named(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let props = |page: &str| {
        let request = app.get(page).acting_as(&viewer);
        async move { props_of(&request.await) }
    };

    let providers = props("/providers").await;
    assert_eq!(labels(&providers["items"]["data"]), ["Contoh Registrar"]);
    let registrar = item(&providers, "Contoh Registrar").to_string();
    assert!(!registrar.contains("panel.example.com") && !registrar.contains("ns.example.com"));
    assert!(labels(&providers["directory"]).contains(&"Contoh Cloud"));

    let people = props("/people").await;
    assert!(labels(&people["items"]["data"]).is_empty());
    assert!(labels(&people["directory"]).contains(&"Operator Contoh"));
    assert_eq!(labels(&props("/teams").await["items"]["data"]), ["Platform"]);

    let isp = Provider::query()
        .filter(Provider::name.eq("Contoh ISP"))
        .first_or_fail()
        .await?;
    let mut domain = domain_in(&alfa.project, "alfa-baru.example");
    domain["details"]["links"]
        .as_array_mut()
        .expect("links")
        .push(json!({ "rel_type": "registered_at", "targets": [{ "entity_type": "provider", "id": isp.id }] }));
    app.post("/domains")
        .acting_as(&editor)
        .json(domain)
        .await
        .assert_redirect();

    Ok(())
}

#[laravel::test]
async fn their_item_shows_where_its_parent_or_host_is_another_clients(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let b_domain = Domain::query()
        .filter(Domain::name.eq("example.com"))
        .first_or_fail()
        .await?;
    let subdomain = create!(Subdomain {
        hostname: "klien-alfa.example.com",
        domain: &b_domain
    })
    .await?;
    relate(&subdomain, RelationType::BelongsToProject, &alfa.project).await?;

    let props = props_of(&app.get("/subdomains").acting_as(&viewer).await);
    assert_eq!(item(&props, "klien-alfa.example.com")["changeable"], json!(true));
    assert!(
        !Graph::load()
            .await?
            .scope(&limits_of(&alfa.client))
            .sees((&b_domain).into())
    );
    app.put(format!("/subdomains/{}", subdomain.id))
        .acting_as(&editor)
        .json(json!({
            "hostname": "klien-alfa.example.com",
            "details": {
                "lifecycle": "active",
                "notes": "punya Alfa",
                "links": [{ "rel_type": "belongs_to_project", "targets": [{ "entity_type": "project", "id": alfa.project.id }] }],
            },
        }))
        .await
        .assert_redirect();

    let props = props_of(&app.get("/workloads").acting_as(&viewer).await);
    let workload = item(&props, "www.alfa.example (Production) web");
    assert_eq!(workload["hidden_links"]["runs_on"], json!(1));
    app.put(format!("/workloads/{}", alfa.workload.id))
        .acting_as(&editor)
        .json(json!({
            "deployment_id": alfa.workload.deployment_id,
            "role": "web",
            "details": {
                "lifecycle": "active",
                "links": [{ "rel_type": "runs_on", "targets": [{ "entity_type": "compute_node", "id": alfa.server.id }] }],
            },
        }))
        .await
        .assert_redirect();
    let graph = Graph::load().await?;
    assert_eq!(
        graph.related(&alfa.workload, RelationType::RunsOn).count(),
        2,
        "the hidden server is kept"
    );

    Ok(())
}

#[laravel::test]
async fn their_checks_and_monitors_reach_only_their_items(app: Application) -> laravel::Result<()> {
    let http = laravel::http::client::fake();
    let alfa = two_clients().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;

    app.post("/mail-checks").acting_as(&editor).await.assert_redirect();
    app.post("/zone-checks").acting_as(&editor).await.assert_redirect();
    http.assert_sent(|request| request.url().contains("alfa.example"));
    http.assert_not_sent(|request| {
        ["example.com", "example.net", "example.org"]
            .iter()
            .any(|name| request.url().contains(name))
    });

    app.post("/monitors")
        .acting_as(&editor)
        .json(json!({ "name": "Alfa sehat", "address": "https://www.alfa.example/health" }))
        .await
        .assert_redirect();
    let monitor = Monitor::query()
        .filter(Monitor::name.eq("Alfa sehat"))
        .first_or_fail()
        .await?;
    let www = Subdomain::query()
        .filter(Subdomain::hostname.eq("www.alfa.example"))
        .first_or_fail()
        .await?;
    assert_eq!(monitor.entity(), None);
    assert_eq!(Graph::load().await?.watched_by(&monitor), Some(EntityKey::from(&www)));
    app.post("/monitors")
        .acting_as(&editor)
        .json(json!({ "name": "Lain", "address": "https://www.example.com" }))
        .await
        .assert_invalid(&["address"]);

    let other = create!(Monitor {
        name: "Lain",
        address: "https://www.example.com"
    })
    .await?;
    app.post(format!("/monitors/{}/check", other.id))
        .acting_as(&editor)
        .await
        .assert_not_found();
    assert_eq!(Monitor::find_or_fail(other.id).await?.checked_at, None);
    http.assert_not_sent(|request| request.url().contains("www.example.com"));
    app.post(format!("/monitors/{}/check", monitor.id))
        .acting_as(&editor)
        .await
        .assert_redirect();
    assert_eq!(Monitor::find_or_fail(monitor.id).await?.status, MonitorStatus::Up);

    Ok(())
}

#[laravel::test]
async fn outages_of_another_client_crowd_out_none_of_theirs_for_the_ai(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    let theirs = create!(Monitor {
        name: "Alfa sehat",
        address: "https://www.alfa.example/health"
    })
    .await?;
    let other = create!(Monitor {
        name: "Lain",
        address: "https://www.example.com"
    })
    .await?;
    let now = laravel::now().timestamp();
    create!(Outage {
        monitor_id: theirs.id,
        reason: "Pernah mati lama",
        started_at: now - 48.hours(),
    })
    .await?;
    for hours in 1..=60 {
        create!(Outage {
            monitor_id: other.id,
            reason: "Milik klien lain",
            started_at: now - hours.minutes(),
        })
        .await?;
    }

    let answer = tool_answer(&app, &viewer, "list_monitors", json!({})).await?;
    assert!(answer.contains("Pernah mati lama"), "{answer}");
    assert!(!answer.contains("Milik klien lain"), "{answer}");

    Ok(())
}

#[laravel::test]
async fn what_they_see_but_may_not_change_tells_them_to_ask_an_admin(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let production = Environment::query()
        .filter(Environment::name.eq("Production"))
        .first_or_fail()
        .await?;

    let servers = props_of(&app.get("/compute-nodes").acting_as(&editor).await);
    assert_eq!(item(&servers, "hypervisor-1")["changeable"], json!(false));
    assert_eq!(item(&servers, "alfa-vm")["changeable"], json!(true));
    let retired = create!(ComputeNode {
        name: "rak-lama",
        category: ComputeCategory::Host,
        lifecycle: Lifecycle::Decommissioned,
    })
    .await?;
    relate(&alfa.hypervisor, RelationType::RunsOn, &retired).await?;
    let problems = props_of(&app.get("/problems").acting_as(&editor).await)["problems"].clone();
    let asks_of = |label: &str| -> Vec<bool> {
        let rows = problems.as_array().into_iter().flatten();
        let rows = rows.filter(|problem| problem["label"] == label);
        rows.map(|problem| problem["is_unchangeable"] == true).collect()
    };
    assert!(!asks_of("hypervisor-1").is_empty() && asks_of("hypervisor-1").iter().all(|asks| *asks));
    assert!(asks_of("alfa-vm").iter().all(|asks| !asks));

    for target in [
        format!("/compute-nodes/{}", alfa.hypervisor.id),
        format!("/environments/{}", production.id),
    ] {
        app.delete(&target).acting_as(&editor).await.assert_invalid(&["item"]);
    }
    assert!(ComputeNode::find(alfa.hypervisor.id).await?.is_some());
    assert!(Environment::find(production.id).await?.is_some());

    Ok(())
}

#[laravel::test]
async fn no_page_links_someone_with_limits_to_one_closed_to_them(app: Application) -> laravel::Result<()> {
    let _http = laravel::http::client::fake().prevent_stray_requests();
    let alfa = two_clients().await?;
    let closed = Regex::new(
        r#""(/syncs|/applied-differences|/ignored-differences|/kept-records|/evaluations|/findings|/settings)([/?#][^"]*)?""#,
    )?;
    let graph = Graph::load().await?;
    let scope = graph.scope(&limits_of(&alfa.client));
    let placeholder = Regex::new(r"\{(\w+)\}")?;

    for user in [
        limited_to(&alfa.client, Role::Viewer).await?,
        limited_to(&alfa.client, Role::Editor).await?,
    ] {
        for (method, uri) in routes(&app) {
            let page = placeholder
                .replace_all(&uri, |captures: &regex::Captures| {
                    graph
                        .keys()
                        .find(|key| key.entity_type.name() == &captures[1] && scope.sees(*key))
                        .map_or("1".to_owned(), |key| key.id.to_string())
                })
                .into_owned();
            if method != Method::GET {
                continue;
            }
            let response = app.get(&page).acting_as(&user).await;
            if response.status() != 200 {
                continue;
            }
            let mut props = props_of(&response);
            props["user"]["closed"] = Value::Null;

            assert!(
                !closed.is_match(&props.to_string()),
                "{page} links {:?} to a page closed to them",
                user.role
            );
        }
    }

    Ok(())
}

#[laravel::test]
async fn only_whoever_has_a_storage_may_look_through_it(_app: Application) -> laravel::Result<()> {
    let mut storage = storage("Arsip kantor").await?;
    update!(storage {
        access: app::models::Access::AllFiles,
        checked_at: laravel::now().timestamp(),
    })
    .await?;
    let editor = person(Role::Editor).await?;
    let may_browse =
        async |user: &User| -> laravel::Result<bool> { Ok(storage.may_be_browsed_by(&Clearance::of(user).await?)) };

    assert!(may_browse(&User::factory().create().await?).await?);
    assert!(!may_browse(&editor).await?);
    create!(StoragePermission {
        user_id: editor.id,
        backup_destination_id: storage.id,
        ability: StorageAbility::View,
    })
    .await?;
    assert!(may_browse(&editor).await?);

    Ok(())
}

#[laravel::test]
async fn a_viewer_is_never_given_a_storage_to_manage(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = person(Role::Viewer).await?;
    let storage = storage("Arsip kantor").await?;

    app.put(format!("/users/{}/access", viewer.id))
        .acting_as(&admin)
        .json(json!({ "sees_all_clients": true, "storages": [{ "id": storage.id, "ability": "manage" }] }))
        .await
        .assert_invalid(&["storages.0.ability"]);
    create!(StoragePermission {
        user_id: viewer.id,
        backup_destination_id: storage.id,
        ability: StorageAbility::Manage,
    })
    .await?;

    assert!(app::models::may_view_storage(&viewer, &storage).await?);
    assert!(!app::models::may_manage_storage(&viewer, &storage).await?);

    Ok(())
}

#[laravel::test]
async fn every_route_of_a_storage_asks_whether_it_was_given(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let storage = BackupDestination::query()
        .filter(BackupDestination::name.eq("Gudang rahasia-b"))
        .first_or_fail()
        .await?;
    let placeholder = Regex::new(r"\{(\w+)\}")?;
    let routes: Vec<_> = routes(&app)
        .into_iter()
        .filter(|(_, uri)| uri.contains("{backup_destination}"))
        .collect();
    assert!(!routes.is_empty());

    for user in [
        person(Role::Editor).await?,
        limited_to(&alfa.client, Role::Editor).await?,
    ] {
        for (method, uri) in &routes {
            let target = placeholder
                .replace_all(uri, |captures: &regex::Captures| match &captures[1] {
                    "backup_destination" => storage.id.to_string(),
                    _ => "1".to_owned(),
                })
                .into_owned();
            let status = app
                .request(method.clone(), &target)
                .acting_as(&user)
                .json(json!({}))
                .await
                .status();

            assert!(
                [403, 404].contains(&status.as_u16()),
                "{method} {uri} answers {status} to someone who wasn't given the storage"
            );
        }
    }

    Ok(())
}

#[laravel::test]
async fn layer8s_own_backups_stay_with_the_admins_whoever_has_their_storage(app: Application) -> laravel::Result<()> {
    let _http = laravel::http::client::fake().prevent_stray_requests();
    let alfa = two_clients().await?;
    let archive = BackupDestination::query()
        .filter(BackupDestination::name.eq("Arsip Layer8"))
        .first_or_fail()
        .await?;
    let people = [
        (limited_to(&alfa.client, Role::Editor).await?, StorageAbility::Manage),
        (person(Role::Editor).await?, StorageAbility::Manage),
        (person(Role::Viewer).await?, StorageAbility::View),
    ];
    for (user, ability) in &people {
        create!(StoragePermission {
            user_id: user.id,
            backup_destination_id: archive.id,
            ability: *ability,
        })
        .await?;
    }
    let admin = person(Role::Admin).await?;
    assert!(page_text(&app.get("/backups").acting_as(&admin).await).contains("layer8-rahasia"));

    let graph = Graph::load().await?;
    let placeholder = Regex::new(r"\{(\w+)\}")?;
    let pages: Vec<String> = routes(&app)
        .into_iter()
        .filter(|(method, _)| *method == Method::GET)
        .map(|(_, uri)| {
            placeholder
                .replace_all(&uri, |captures: &regex::Captures| {
                    graph
                        .keys()
                        .find(|key| key.entity_type.name() == &captures[1])
                        .map_or("1".to_owned(), |key| key.id.to_string())
                })
                .into_owned()
        })
        .collect();
    let own_backups = async || -> laravel::Result<Value> {
        Ok(json!([
            SelfBackupPlan::query().get().await?,
            SelfBackup::query().get().await?
        ]))
    };
    let before = own_backups().await?;
    let plan = json!({
        "backup_destination_id": archive.id,
        "frequency": "daily",
        "hour": 3,
        "timezone": "Asia/Jakarta",
        "keep_days": 1,
    });

    for (user, _) in &people {
        for page in &pages {
            let text = page_text(&read_page(&app, page, user).await?);
            assert!(
                !text.contains("layer8-rahasia"),
                "{page} shows Layer8's own backups to {:?}",
                user.role
            );
        }
        for (method, uri) in routes(&app)
            .into_iter()
            .filter(|(_, uri)| uri.starts_with("/self-backup"))
        {
            let status = app
                .request(method.clone(), &uri)
                .acting_as(user)
                .json(plan.clone())
                .await
                .status();
            assert_eq!(status.as_u16(), 403, "{method} {uri} is open to {:?}", user.role);
        }
        let answer = tool_answer(&app, user, "list_problems", json!({})).await?;
        assert!(
            !answer.contains("layer8-rahasia"),
            "the assistant tells {:?}: {answer}",
            user.role
        );
    }
    assert_eq!(own_backups().await?, before);

    Ok(())
}

#[laravel::test]
async fn two_admins_saving_someones_access_at_once_end_with_one_of_the_saves(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let contoh = Client::query()
        .filter(Client::name.eq("Klien Contoh"))
        .first_or_fail()
        .await?;
    let (first, second) = (User::factory().create().await?, User::factory().create().await?);
    let viewer = person(Role::Viewer).await?;
    let save = |admin: &User, client: &Client| {
        app.put(format!("/users/{}/access", viewer.id))
            .acting_as(admin)
            .json(json!({ "sees_all_clients": false, "client_ids": [client.id] }))
    };

    let (one, other) = tokio::join!(save(&first, &alfa.client), save(&second, &contoh));
    one.assert_redirect();
    other.assert_redirect();

    let saved = User::find_or_fail(viewer.id).await?;
    let clients = Clearance::of(&saved).await?.limits.map(|limits| limits.clients);
    assert!(
        [BTreeSet::from([alfa.client.id]), BTreeSet::from([contoh.id])]
            .iter()
            .any(|saved| clients.as_ref() == Some(saved)),
        "{clients:?}"
    );

    Ok(())
}

#[laravel::test]
async fn a_problem_that_another_clients_item_causes_is_kept_without_naming_it(
    _app: Application,
) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let whole = Graph::load().await?;
    let part = Graph::load_for(&access_of(&alfa.client, Role::Viewer)).await?;
    let problems = part.problems(&part.paths());
    let told: BTreeSet<_> = problems.iter().map(|problem| (problem.code, problem.entity)).collect();

    for problem in whole.problems(&whole.paths()) {
        if part.row(problem.entity).is_some() {
            assert!(told.contains(&(problem.code, problem.entity)), "{problem:?} isn't told");
        }
    }
    assert!(problems.iter().any(|problem| problem.has_hidden_cause));
    let found = Secrets::hidden_from(&alfa.client)
        .await?
        .found_in(&json!(problems).to_string());
    assert!(found.is_empty(), "{found:?}");

    Ok(())
}

#[laravel::test]
async fn a_problem_between_two_clients_items_names_only_theirs(app: Application) -> laravel::Result<()> {
    let _http = laravel::http::client::fake().prevent_stray_requests();
    let alfa = two_clients().await?;
    let portal = Project::query()
        .filter(Project::name.eq("Portal"))
        .first_or_fail()
        .await?;
    let production = Environment::query()
        .filter(Environment::name.eq("Production"))
        .first_or_fail()
        .await?;

    // Public ranges that collide, where B's is found first once and A's once...
    let mut networks = Vec::new();
    for (name, cidr, project) in [
        ("rahasia-b-net-1", "45.67.89.0/24", &portal),
        ("Alfa Publik 1", "45.67.89.128/25", &alfa.project),
        ("Alfa Publik 2", "45.67.90.0/25", &alfa.project),
        ("rahasia-b-net-2", "45.67.90.0/24", &portal),
    ] {
        let network = create!(Network { name, cidr }).await?;
        relate(&network, RelationType::BelongsToProject, project).await?;
        networks.push(network);
    }
    // A public address is in one place only, so of two alike the other one stays open, A's once and B's once.
    let mut open = Vec::new();
    for (holder, other) in [(&portal, &alfa.project), (&alfa.project, &portal)] {
        let address = format!("45.67.91.{}", open.len() + 5);
        let held = create!(Ip { address: &address }).await?;
        relate(&held, RelationType::BelongsToProject, holder).await?;
        let left = create!(Ip { address: "45.67.91.99" }).await?;
        relate(&left, RelationType::BelongsToProject, other).await?;
        db::table("ips")
            .filter(col("id").eq(left.id))
            .update(values! { address: &address, client_scope: None::<u64> })
            .await?;
        open.push(left);
    }
    // A loop that B's server is found in first, which only a mistake or an older version let in.
    let hidden = create!(ComputeNode {
        name: "rahasia-b-host",
        category: ComputeCategory::Host,
        environment: &production,
    })
    .await?;
    relate(&hidden, RelationType::BelongsToProject, &portal).await?;
    for (from, to) in [(&hidden, &alfa.server), (&alfa.server, &hidden)] {
        create!(Relation {
            rel_type: RelationType::RunsOn,
            from_type: EntityType::ComputeNode,
            from_id: from.id,
            to_type: EntityType::ComputeNode,
            to_id: to.id,
        })
        .await?;
    }
    // Certificates renewed by hand that are due, A's and one at B's listener.
    let due = laravel::now().date().checked_add(5.days())?;
    db::table("certificates")
        .update(values! { expires_at: due.to_string() })
        .await?;
    let theirs: Vec<u64> = Certificate::query()
        .filter(Certificate::hostnames.eq("www.alfa.example"))
        .pluck(Certificate::id)
        .await?;
    let b_listener = create!(HopListener {
        hop: &create!(Hop {
            name: "rahasia-b-proxy",
            category: HopCategory::Proxy
        })
        .await?,
        port: 8443u16
    })
    .await?;
    relate(
        &Hop::find_or_fail(b_listener.hop_id).await?,
        RelationType::BelongsToProject,
        &portal,
    )
    .await?;
    let b_certificate = create!(Certificate {
        listener: &b_listener,
        hostnames: "rahasia-b-cert.example",
        expires_at: due
    })
    .await?;

    let secrets = Secrets::hidden_from(&alfa.client).await?;
    assert!(secrets.words.iter().any(|word| word == "rahasia-b-host"));
    assert_no_page_shows_b(&app, &alfa, &secrets).await?;

    let admin = User::factory().create().await?;
    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    let problems_of = async |user: &User| {
        let problems = props_of(&app.get("/problems").acting_as(user).await)["problems"].clone();
        let of = |code: &str| -> Vec<(EntityKey, Value)> {
            problems
                .as_array()
                .into_iter()
                .flatten()
                .filter(|problem| problem["code"] == code)
                .filter_map(|problem| {
                    Some((
                        serde_json::from_value(problem["entity"].clone()).ok()?,
                        problem["values"].clone(),
                    ))
                })
                .collect()
        };
        (
            of("network_overlap"),
            of("ip_used_twice"),
            of("runs_on_loop"),
            of("certificate_renewal_due"),
        )
    };
    let key = |id: u64, entity_type: EntityType| entity_type.key(id);

    let (overlaps, twice, loops, renewals) = problems_of(&admin).await;
    assert_eq!(
        overlaps
            .iter()
            .map(|(entity, values)| (entity.id, values["other"].clone()))
            .collect::<Vec<_>>(),
        [
            (networks[1].id, json!("rahasia-b-net-1")),
            (networks[3].id, json!("Alfa Publik 2"))
        ],
        "an admin reads both, on the one found later"
    );
    assert_eq!(twice.len(), 2);
    assert_eq!(
        loops,
        [(
            key(hidden.id, EntityType::ComputeNode),
            json!({ "loop": "rahasia-b-host → alfa-vm → rahasia-b-host" })
        )]
    );
    assert!(renewals.iter().any(|(entity, _)| entity.id == b_certificate.id));

    let (overlaps, twice, loops, renewals) = problems_of(&viewer).await;
    assert_eq!(
        overlaps,
        [
            (
                key(networks[1].id, EntityType::Network),
                json!({ "other": null, "cidr": "45.67.89.128/25" })
            ),
            (
                key(networks[2].id, EntityType::Network),
                json!({ "other": null, "cidr": "45.67.90.0/25" })
            ),
        ],
        "each of theirs, also the one that B's was found against"
    );
    assert_eq!(
        twice,
        [(key(open[0].id, EntityType::Ip), json!({ "other": null }))],
        "their open address without B's, and not B's open one, which only B can move"
    );
    assert_eq!(
        loops,
        [(
            key(alfa.server.id, EntityType::ComputeNode),
            json!({ "loop": "Item klien lain → alfa-vm → Item klien lain" })
        )]
    );
    assert_eq!(renewals.iter().map(|(entity, _)| entity.id).collect::<Vec<_>>(), theirs);

    let found = secrets.found_in(&tool_answer(&app, &viewer, "list_problems", json!({})).await?);
    assert!(found.is_empty(), "{found:?}");

    Ok(())
}

async fn server_named(name: &str) -> laravel::Result<ComputeNode> {
    ComputeNode::query()
        .filter(ComputeNode::name.eq(name))
        .first_or_fail()
        .await
}

/// The link that a workload of A runs on B's server through.
async fn link_to_b(alfa: &Alfa) -> laravel::Result<Relation> {
    let staging = server_named("vps-staging").await?;

    Relation::query()
        .filter(Relation::from_type.eq(EntityType::Workload) & Relation::from_id.eq(alfa.workload.id))
        .filter(Relation::to_type.eq(EntityType::ComputeNode) & Relation::to_id.eq(staging.id))
        .first_or_fail()
        .await
}

async fn unlink(relation: Relation) -> laravel::Result<Change> {
    let edit = record_edit(
        relation.from_key(),
        ChangeAction::Update,
        async move { relation.delete().await },
        |_, name| format!("{name} diubah."),
    )
    .await?;

    Ok(edit.expect("a link was taken away"))
}

async fn noted(key: EntityKey, notes: &'static str) -> laravel::Result<Change> {
    let edit = record_edit(
        key,
        ChangeAction::Update,
        async move {
            let mut node = ComputeNode::find_or_fail(key.id).await?;
            update!(node {
                notes,
                attributes: json!({ "recorded_public_ip": notes })
            })
            .await
        },
        |_, name| format!("{name} diubah."),
    )
    .await?;

    Ok(edit.expect("the notes changed"))
}

#[laravel::test]
async fn the_history_names_nothing_that_their_changes_point_at_in_another_client(
    app: Application,
) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let admin = User::factory().create().await?;
    let link = link_to_b(&alfa).await?;
    mark_checked(&[], &[link.id]).await?;
    let unlinked = unlink(link).await?;
    let secrets = Secrets::hidden_from(&alfa.client).await?;
    assert!(secrets.words.iter().any(|word| word == "10.0.0.11"));
    // An address of B in their own notes is still told without naming it...
    noted((&alfa.server).into(), "10.0.0.11").await?;

    let changes = |user: &User| {
        let response = app.get("/changes").acting_as(user);
        async move { props_of(&response.await)["changes"]["data"].clone() }
    };
    assert!(changes(&admin).await.to_string().contains("vps-staging"));

    for user in [
        limited_to(&alfa.client, Role::Viewer).await?,
        limited_to(&alfa.client, Role::Editor).await?,
    ] {
        let changes = changes(&user).await;
        let found = secrets.found_in(&changes.to_string());
        assert!(found.is_empty(), "{:?} reads {found:?} in {changes}", user.role);

        let rows = changes.as_array().expect("a page of changes");
        let edit = rows
            .iter()
            .find(|row| row["id"] == unlinked.id)
            .expect("their edit is told");
        let field = &edit["diff"].as_array().expect("its fields")[0];
        assert_eq!(field["field"], "links.runs_on");
        let neutral = json!({ "entity_type": "compute_node", "id": null, "label": "Item klien lain" });
        assert!(
            field["before"]
                .as_array()
                .is_some_and(|before| before.contains(&neutral)),
            "{field}"
        );
        let check = rows
            .iter()
            .find(|row| row["action"] == "verify")
            .expect("the check is told");
        assert_eq!(check["subject_name"], "Item klien lain");
    }

    Ok(())
}

#[laravel::test]
async fn the_filters_of_the_history_tell_nothing_of_another_clients_rows(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let sari = create!(User::factory() { name: "Sari Admin" }).await?;
    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    let b_domain = Domain::query()
        .filter(Domain::name.eq("example.net"))
        .first_or_fail()
        .await?;
    app.delete(format!("/domains/{}?force=true", b_domain.id))
        .acting_as(&sari)
        .await
        .assert_redirect();
    let hidden = server_named("vm-app-1").await?;
    let props = |user: &User, query: String| {
        let response = app.get(format!("/changes{query}")).acting_as(user);
        async move { props_of(&response.await) }
    };

    assert!(
        props(&sari, String::new()).await["people"]
            .to_string()
            .contains("Sari Admin")
    );
    let all = props(&viewer, String::new()).await;
    assert_eq!(all["people"], json!([]));
    assert_eq!(
        all["changes"]["total"],
        json!(all["changes"]["data"].as_array().map(Vec::len))
    );
    let found = Secrets::hidden_from(&alfa.client)
        .await?
        .found_in(&all["directory"].to_string());
    assert!(found.is_empty(), "{found:?}");

    let unknown = props(&viewer, "?item=compute_node:999999".to_owned()).await["changes"].clone();
    for query in [
        format!("?item=compute_node:{}", hidden.id),
        format!("?item=domain:{}", b_domain.id),
        "?by=Sari%20Admin".to_owned(),
        "?kind=domain&action=delete".to_owned(),
    ] {
        let changes = &props(&viewer, query.clone()).await["changes"];
        assert_eq!(changes["total"], unknown["total"], "{query}");
        assert_eq!(changes["last_page"], unknown["last_page"], "{query}");
        assert_eq!(changes["data"], json!([]), "{query}");
    }

    Ok(())
}

#[laravel::test]
async fn they_mark_as_checked_only_what_they_may_change(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let to_b = link_to_b(&alfa).await?;
    let own = relate(&alfa.workload, RelationType::RunsOn, &alfa.server).await?;
    let from_shared = relate(&alfa.hypervisor, RelationType::BelongsToProject, &alfa.project).await?;
    let before = Change::query().count().await?;

    for (input, field) in [
        (json!({ "items": [EntityKey::from(&alfa.hypervisor)] }), "items.0.id"),
        (json!({ "relations": [to_b.id] }), "relations.0"),
        (json!({ "relations": [from_shared.id] }), "relations.0"),
        (json!({ "relations": [999_999] }), "relations.0"),
    ] {
        app.post("/verifications")
            .acting_as(&editor)
            .json(input)
            .await
            .assert_invalid(&[field]);
    }
    assert_eq!(Change::query().count().await?, before);

    app.post("/verifications")
        .acting_as(&editor)
        .json(json!({ "items": [EntityKey::from(&alfa.server)], "relations": [own.id] }))
        .await
        .assert_valid(&[]);
    assert_eq!(Change::query().count().await?, before + 2);

    Ok(())
}

#[laravel::test]
async fn a_rollback_puts_back_nothing_of_another_client_and_asks_what_a_save_asks(
    app: Application,
) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let admin = User::factory().create().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let restore = |change: &Change| {
        app.post(format!("/changes/{}/restoration", change.id))
            .acting_as(&editor)
    };

    let shared = noted((&alfa.hypervisor).into(), "rak 2").await?;
    restore(&shared).await.assert_invalid_messages(&[(
        "restoration",
        "Ini dipakai klien lain juga. Minta admin untuk mengubahnya.",
    )]);

    let unlinked = unlink(link_to_b(&alfa).await?).await?;
    restore(&unlinked)
        .await
        .assert_invalid_messages(&[("links.runs_on", "Ini mengarah ke item yang tidak bisa Anda lihat.")]);
    assert!(link_to_b(&alfa).await.is_err());

    let staging = server_named("vps-staging").await?;
    relate(&alfa.workload, RelationType::RunsOn, &staging).await?;
    let own = Relation::query()
        .filter(Relation::from_type.eq(EntityType::Workload) & Relation::from_id.eq(alfa.workload.id))
        .filter(Relation::to_type.eq(EntityType::ComputeNode) & Relation::to_id.eq(alfa.server.id))
        .first_or_fail()
        .await?;
    let kept_b = unlink(own).await?;
    restore(&kept_b).await.assert_valid(&[]);
    let runs_on: BTreeSet<u64> = Relation::query()
        .filter(Relation::from_type.eq(EntityType::Workload) & Relation::from_id.eq(alfa.workload.id))
        .filter(Relation::rel_type.eq(RelationType::RunsOn))
        .get()
        .await?
        .iter()
        .map(|relation| relation.to_id)
        .collect();
    assert_eq!(runs_on, BTreeSet::from([alfa.server.id, staging.id]));

    app.post(format!("/changes/{}/restoration", unlinked.id))
        .acting_as(&admin)
        .await
        .assert_invalid(&["links.runs_on"]);

    Ok(())
}

#[laravel::test]
async fn a_refusal_names_no_place_of_another_client(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let admin = User::factory().create().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let portal = Project::query()
        .filter(Project::name.eq("Portal"))
        .first_or_fail()
        .await?;
    // An address of theirs in B's network, where B has an address of its own...
    let lan = create!(Network {
        name: "rahasia-b-lan",
        cidr: "10.60.0.0/24"
    })
    .await?;
    relate(&lan, RelationType::BelongsToProject, &portal).await?;
    let ip_in_lan =
        |address: &str| json!({ "address": address, "network_id": lan.id, "details": { "lifecycle": "active" } });
    app.post("/ips")
        .acting_as(&admin)
        .json(ip_in_lan("10.60.0.5"))
        .await
        .assert_valid(&[]);
    let ours = create!(Ip {
        address: "10.60.0.6",
        network: &lan
    })
    .await?;
    relate(&ours, RelationType::BelongsToProject, &alfa.project).await?;
    // A form sent as JSON reads the refusal in the answer, and an undo on the page it goes back to...
    let refused = async |user: &User, response: laravel::testing::TestResponse| {
        let next = page_of(&app.get("/changes").acting_as(user).with_cookies_from(&response).await);
        format!("{} {}", response.text(), next["props"]["errors"])
    };
    let assert_told = async |taken: &str, save: &dyn Fn(&User) -> laravel::testing::TestRequest| {
        let told = refused(&admin, save(&admin).await).await;
        assert!(told.contains("rahasia-b-lan"), "an admin reads where: {told}");
        let told = refused(&editor, save(&editor).await).await;
        assert!(told.contains(taken), "they read that it's taken: {told}");
        assert!(!told.contains("rahasia-b"), "they read where: {told}");
    };

    assert_told("10.60.0.5", &|user| {
        app.put(format!("/ips/{}", ours.id))
            .acting_as(user)
            .json(ip_in_lan("10.60.0.5"))
    })
    .await;

    app.put(format!("/ips/{}", ours.id))
        .acting_as(&editor)
        .json(ip_in_lan("10.60.0.7"))
        .await
        .assert_valid(&[]);
    let edit = Change::query()
        .filter(Change::entity_type.eq(EntityType::Ip) & Change::entity_id.eq(ours.id))
        .latest(Change::id)
        .first_or_fail()
        .await?;
    app.post("/ips")
        .acting_as(&admin)
        .json(ip_in_lan("10.60.0.6"))
        .await
        .assert_valid(&[]);
    assert_told("10.60.0.6", &|user| {
        app.post(format!("/changes/{}/restoration", edit.id)).acting_as(user)
    })
    .await;

    app.delete(format!("/ips/{}?force=true", ours.id))
        .acting_as(&editor)
        .await
        .assert_valid(&[]);
    let deletion = Change::query()
        .filter(Change::snapshot.is_not_null())
        .latest(Change::id)
        .first_or_fail()
        .await?;
    app.post("/ips")
        .acting_as(&admin)
        .json(ip_in_lan("10.60.0.7"))
        .await
        .assert_valid(&[]);
    let told = refused(
        &admin,
        app.post(format!("/changes/{}/restoration", deletion.id))
            .acting_as(&admin)
            .await,
    )
    .await;
    assert!(told.contains("rahasia-b-lan"), "an admin reads where: {told}");
    let told = refused(
        &editor,
        app.post(format!("/changes/{}/restoration", deletion.id))
            .acting_as(&editor)
            .await,
    )
    .await;
    assert!(
        !told.contains("rahasia-b") && told != "{}",
        "they read why, but not where: {told}"
    );
    assert!(Ip::find(ours.id).await?.is_none());

    // A loop through B's server tells only that it goes through another client...
    let production = Environment::query()
        .filter(Environment::name.eq("Production"))
        .first_or_fail()
        .await?;
    let mut servers = Vec::new();
    for (name, project) in [
        ("alfa-guest", &alfa.project),
        ("alfa-host", &alfa.project),
        ("rahasia-b-host", &portal),
        ("alfa-base", &alfa.project),
    ] {
        let server = create!(ComputeNode {
            name,
            category: ComputeCategory::Host,
            environment: &production,
        })
        .await?;
        relate(&server, RelationType::BelongsToProject, project).await?;
        servers.push(server);
    }
    for pair in [[1, 2], [2, 3], [3, 0]] {
        relate(&servers[pair[0]], RelationType::RunsOn, &servers[pair[1]]).await?;
    }
    let onto_host = json!({
        "name": "alfa-guest",
        "category": "host",
        "details": { "lifecycle": "active", "links": [{
            "rel_type": "runs_on",
            "targets": [{ "entity_type": "compute_node", "id": servers[1].id }],
        }] },
    });

    app.put(format!("/compute-nodes/{}", servers[0].id))
        .acting_as(&admin)
        .json(onto_host.clone())
        .await
        .assert_invalid_messages(&[(
            "relation",
            "alfa-guest → alfa-host → rahasia-b-host → alfa-base → alfa-guest",
        )]);
    app.put(format!("/compute-nodes/{}", servers[0].id))
        .acting_as(&editor)
        .json(onto_host)
        .await
        .assert_invalid_messages(&[(
            "relation",
            "alfa-guest → alfa-host → Item klien lain → alfa-base → alfa-guest",
        )]);

    // An undo that would close it names their server that it brings back...
    Relation::query()
        .filter(Relation::rel_type.eq(RelationType::RunsOn))
        .filter(Relation::from_type.eq(EntityType::ComputeNode))
        .filter(Relation::from_id.is_in([servers[1].id, servers[3].id]))
        .delete()
        .await?;
    relate(&servers[0], RelationType::RunsOn, &servers[1]).await?;
    relate(&servers[3], RelationType::RunsOn, &servers[0]).await?;
    app.delete(format!("/compute-nodes/{}?force=true", servers[0].id))
        .acting_as(&editor)
        .await
        .assert_redirect();
    let deletion = Change::query()
        .filter(Change::snapshot.is_not_null())
        .latest(Change::id)
        .first_or_fail()
        .await?;
    relate(&servers[1], RelationType::RunsOn, &servers[2]).await?;
    let undo = app
        .post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&editor)
        .await;
    let told = refused(&editor, undo).await;
    assert!(
        told.contains("alfa-base → alfa-guest → alfa-host → Item klien lain → alfa-base"),
        "{told}"
    );
    assert!(ComputeNode::find(servers[0].id).await?.is_none());

    Ok(())
}

#[laravel::test]
async fn saving_a_policy_keeps_what_it_protects_of_another_client(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let policy = Policy::query()
        .filter(Policy::name.eq("Alfa firewall"))
        .first_or_fail()
        .await?;
    let hidden = server_named("vm-app-1").await?;
    create!(PolicyAttachment {
        policy_id: policy.id,
        target_type: EntityType::ComputeNode,
        target_id: hidden.id,
    })
    .await?;

    app.put(format!("/policies/{}", policy.id))
        .acting_as(&editor)
        .json(json!({
            "name": "Alfa firewall",
            "category": "firewall",
            "targets": [EntityKey::from(&alfa.server)],
            "details": {
                "lifecycle": "active",
                "links": [{ "rel_type": "belongs_to_project", "targets": [{ "entity_type": "project", "id": alfa.project.id }] }],
            },
        }))
        .await
        .assert_valid(&[]);

    let protects: BTreeSet<u64> = PolicyAttachment::query()
        .filter(PolicyAttachment::policy_id.eq(policy.id))
        .get()
        .await?
        .iter()
        .map(|attachment| attachment.target_id)
        .collect();
    assert_eq!(protects, BTreeSet::from([alfa.server.id, hidden.id]));

    Ok(())
}

#[laravel::test]
async fn only_what_they_see_goes_stale_for_them(app: Application) -> laravel::Result<()> {
    app.travel_to(
        "2027-01-01T08:00:00Z"
            .parse::<laravel::time::Timestamp>()
            .expect("a moment"),
    );
    GraphSetting::update_or_create(
        GraphSetting::key.eq("verification_started_on"),
        create!(GraphSetting {
            value: "2027-01-01",
            ..
        }),
    )
    .await?;
    let alfa = two_clients().await?;
    let admin = User::factory().create().await?;
    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    app.travel_to(
        "2027-06-01T08:00:00Z"
            .parse::<laravel::time::Timestamp>()
            .expect("a moment"),
    );

    let problems = |user: &User| {
        let response = app.get("/problems").acting_as(user);
        async move { props_of(&response.await)["problems"].clone() }
    };
    let stale_links = |problems: &Value| {
        problems
            .as_array()
            .into_iter()
            .flatten()
            .find(|problem| {
                problem["code"] == "links_stale" && problem["entity"] == json!(EntityKey::from(&alfa.workload))
            })
            .map(|problem| problem["values"]["count"].clone())
    };

    assert_eq!(stale_links(&problems(&admin).await), Some(json!(2)));
    let theirs = problems(&viewer).await;
    assert_eq!(stale_links(&theirs), Some(json!(1)));
    assert!(theirs.to_string().contains("data_stale"));
    let found = Secrets::hidden_from(&alfa.client).await?.found_in(&theirs.to_string());
    assert!(found.is_empty(), "{found:?}");

    // A sync read their own link just now, which the part knows only from the whole inventory...
    let graph = Graph::load().await?;
    let scope = graph.scope(&limits_of(&alfa.client));
    let mut own_link = Relation::query()
        .filter(Relation::from_type.eq(EntityType::Workload) & Relation::from_id.eq(alfa.workload.id))
        .get()
        .await?
        .into_iter()
        .find(|link| scope.sees(link.to_key()))
        .expect("a link of their own");
    let mut panel = create!(LinkedAccount::factory() { name: "Panel Alfa" }).await?;
    update!(own_link {
        source: "Panel Alfa",
        account_id: Some(panel.id),
    })
    .await?;
    update!(panel {
        synced_at: laravel::now().timestamp()
    })
    .await?;

    assert_eq!(stale_links(&problems(&admin).await), Some(json!(1)));
    assert_eq!(stale_links(&problems(&viewer).await), None);

    Ok(())
}

#[laravel::test]
async fn a_person_or_team_that_another_client_uses_too_is_only_named(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let admin = User::factory().create().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    let own = Deployment::find_or_fail(alfa.workload.deployment_id).await?;
    let theirs = Deployment::query()
        .filter(Deployment::id.ne(own.id))
        .first_or_fail()
        .await?;
    let contact = create!(Person {
        name: "Kontak Beta",
        notes: "kode pintu lama",
        tags: "vip-beta",
    })
    .await?;
    let team = create!(Team {
        name: "Tim Beta",
        notes: "jaga malam",
        tags: "regu-b",
    })
    .await?;
    relate(&theirs, RelationType::AssignedTo, &contact).await?;
    relate(&theirs, RelationType::OwnedBy, &team).await?;

    app.put(format!("/deployments/{}", own.id))
        .acting_as(&editor)
        .json(json!({
            "app_id": own.app_id,
            "environment_id": own.environment_id,
            "details": {
                "lifecycle": "active",
                "links": [
                    { "rel_type": "assigned_to", "targets": [EntityKey::from(&contact)] },
                    { "rel_type": "owned_by", "targets": [EntityKey::from(&team)] },
                ],
            },
        }))
        .await
        .assert_valid(&[]);
    app.put(format!("/people/{}", contact.id))
        .acting_as(&admin)
        .json(json!({ "name": "Kontak Beta", "active": true, "details": { "lifecycle": "active", "notes": "kode pintu baru" } }))
        .await
        .assert_valid(&[]);

    for user in [&viewer, &editor] {
        // Words, because digits could turn up in a timestamp...
        for (page, name) in [("/people", "Kontak Beta"), ("/teams", "Tim Beta")] {
            let props = props_of(&app.get(page).acting_as(user).await);
            assert_eq!(item(&props, name)["changeable"], json!(false));
            for secret in ["kode pintu", "vip-beta", "jaga malam", "regu-b"] {
                assert!(
                    !props.to_string().contains(secret),
                    "{page} tells {:?} {secret}",
                    user.role
                );
            }
        }
        let changes = props_of(&app.get("/changes").acting_as(user).await)["changes"].to_string();
        assert!(changes.contains("Kontak Beta"));
        assert!(!changes.contains("kode pintu"), "{changes}");
    }

    Ok(())
}

#[laravel::test]
async fn no_link_of_theirs_shows_more_of_what_it_points_at(_app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let secrets = Secrets::hidden_from(&alfa.client).await?;
    let graph = Graph::load().await?;
    let scope = graph.scope(&limits_of(&alfa.client));
    let own: Vec<EntityKey> = graph.keys().filter(|key| scope.may_change(*key)).collect();
    let others: Vec<EntityKey> = graph.keys().filter(|key| !scope.sees(*key)).collect();

    // Every kind of link from one of their items to every item that they don't see...
    for &rel_type in <RelationType as laravel::Enum>::VARIANTS {
        for &other in &others {
            if let Some(&from) = own
                .iter()
                .find(|from| rel_type.allows(from.entity_type, other.entity_type))
            {
                relate(from, rel_type, other).await?;
            }
        }
    }
    // ...and every parent that a column of theirs can name. There is one deployment of an app in one
    // place, so theirs moves to a place of its own first.
    db::table("deployments")
        .filter(col("id").eq(alfa.workload.deployment_id))
        .update(values! { location: "alfa" })
        .await?;
    for parent in EntityType::all() {
        for child in parent.children() {
            let from = own.iter().find(|key| key.entity_type == child.entity_type);
            let other = others.iter().find(|key| key.entity_type == parent);
            if let (Some(from), Some(other)) = (from, other) {
                db::table(child.entity_type.table())
                    .filter(col("id").eq(from.id))
                    .update(db::Values::new().set(child.foreign_key, other.id))
                    .await?;
            }
        }
    }

    let part = Graph::load_for(&access_of(&alfa.client, Role::Editor)).await?;
    let rows: String = EntityType::all()
        .map(|entity_type| json!(part.rows(entity_type)).to_string())
        .collect();
    let found = secrets.found_in(&rows);
    assert!(found.is_empty(), "{found:?}");
    assert!(others.iter().all(|other| !part.may_change(*other)));

    Ok(())
}

#[laravel::test]
async fn a_monitor_of_theirs_only_ever_watches_their_own_subdomains(app: Application) -> laravel::Result<()> {
    let _http = laravel::http::client::fake();
    let alfa = two_clients().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    app.post("/monitors")
        .acting_as(&editor)
        .json(json!({ "name": "Alfa sehat", "address": "https://www.alfa.example/health" }))
        .await
        .assert_redirect();
    let monitor = Monitor::query()
        .filter(Monitor::name.eq("Alfa sehat"))
        .first_or_fail()
        .await?;
    let url = format!("/monitors/{}", monitor.id);

    app.put(&url)
        .acting_as(&editor)
        .json(json!({ "name": "Alfa sehat", "address": "https://www.example.com/admin" }))
        .await
        .assert_invalid(&["address"]);
    assert_eq!(Monitor::find_or_fail(monitor.id).await?.address, monitor.address);

    app.put(&url)
        .acting_as(&editor)
        .json(json!({ "name": "Alfa sehat", "address": "https://www.alfa.example/status" }))
        .await
        .assert_valid(&[]);
    assert_ne!(Monitor::find_or_fail(monitor.id).await?.address, monitor.address);

    Ok(())
}

#[laravel::test]
async fn a_refused_deletion_counts_only_what_they_see(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let ip = Ip::query()
        .filter(Ip::address.eq("198.51.100.77"))
        .first_or_fail()
        .await?;
    let host = Subdomain::query()
        .filter(Subdomain::hostname.eq("www.example.com"))
        .first_or_fail()
        .await?;
    create!(DnsRecord {
        subdomain: &host,
        record_type: "A",
        target: "198.51.100.77"
    })
    .await?;

    app.delete(format!("/ips/{}", ip.id))
        .acting_as(&editor)
        .await
        .assert_invalid_messages(&[("usage", "Masih dipakai: 1 DNS record, 1 listener, klien lain.")]);

    Ok(())
}

#[laravel::test]
async fn a_zone_that_their_subdomain_brings_along_is_theirs(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;

    app.post("/subdomains")
        .acting_as(&editor)
        .json(json!({
            "hostname": "toko.zona-baru-alfa.example",
            "details": {
                "lifecycle": "active",
                "links": [{ "rel_type": "belongs_to_project", "targets": [{ "entity_type": "project", "id": alfa.project.id }] }],
            },
        }))
        .await
        .assert_valid(&[]);

    let domains = props_of(&app.get("/domains").acting_as(&editor).await);
    assert_eq!(item(&domains, "zona-baru-alfa.example")["changeable"], json!(true));

    Ok(())
}

#[laravel::test]
async fn an_admin_made_an_editor_sees_no_client_until_one_is_chosen(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let admin = User::factory().create().await?;
    let other = User::factory().create().await?;
    let limited = limited_to(&alfa.client, Role::Editor).await?;

    for (user, role) in [(&other, "editor"), (&limited, "viewer")] {
        app.put(format!("/users/{}", user.id))
            .acting_as(&admin)
            .json(json!({ "role": role }))
            .await
            .assert_valid(&[]);
    }

    let demoted = User::find_or_fail(other.id).await?;
    let limits = Clearance::of(&demoted).await?.limits.map(|limits| limits.clients);
    assert_eq!(limits, Some(BTreeSet::new()));
    let clients = props_of(&app.get("/clients").acting_as(&demoted).await);
    assert!(labels(&clients["items"]["data"]).is_empty());

    let viewer = User::find_or_fail(limited.id).await?;
    let limits = Clearance::of(&viewer).await?.limits.map(|limits| limits.clients);
    assert_eq!(limits, Some(BTreeSet::from([alfa.client.id])));

    Ok(())
}

#[laravel::test]
async fn a_project_moved_from_another_client_names_nothing_of_it(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let admin = User::factory().create().await?;
    let toko = Project::query()
        .filter(Project::name.eq("Toko"))
        .first_or_fail()
        .await?;

    app.put(format!("/projects/{}", toko.id))
        .acting_as(&admin)
        .json(json!({ "client_id": alfa.client.id, "name": "Toko", "details": { "lifecycle": "active" } }))
        .await
        .assert_redirect();

    for role in [Role::Viewer, Role::Editor] {
        let user = limited_to(&alfa.client, role).await?;
        let changes = props_of(&app.get("/changes").acting_as(&user).await)["changes"]["data"].to_string();

        assert!(changes.contains("Toko"), "{changes}");
        assert!(
            !changes.contains("Klien Contoh"),
            "{role:?} reads the old client: {changes}"
        );
    }

    Ok(())
}

#[laravel::test]
async fn a_change_of_their_item_names_nothing_of_its_hidden_parent(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    let resource = hidden_parents_child(&alfa).await?;

    app.put(format!("/data-resources/{}", resource.id))
        .acting_as(&editor)
        .json(resource_saved(&alfa, &resource, "penting"))
        .await
        .assert_redirect();
    app.post("/verifications")
        .acting_as(&editor)
        .json(json!({ "items": [EntityKey::from(&resource)] }))
        .await
        .assert_valid(&[]);

    for user in [&viewer, &editor] {
        let changes = props_of(&app.get("/changes").acting_as(user).await)["changes"]["data"].to_string();

        assert!(changes.contains("alfa_app"), "{changes}");
        assert!(
            !changes.contains("postgres-main"),
            "{:?} reads the hidden store: {changes}",
            user.role
        );
    }

    Ok(())
}

/// A database of theirs on a server of another client, whose name the whole inventory puts before it.
async fn hidden_parents_child(alfa: &Alfa) -> laravel::Result<DataResource> {
    let store = DataStore::query()
        .filter(DataStore::name.eq("postgres-main"))
        .first_or_fail()
        .await?;
    let resource = create!(DataResource {
        store: &store,
        name: "alfa_app",
        kind: "database"
    })
    .await?;
    relate(&resource, RelationType::BelongsToProject, &alfa.project).await?;

    Ok(resource)
}

fn resource_saved(alfa: &Alfa, resource: &DataResource, tags: &str) -> Value {
    json!({
        "store_id": resource.store_id,
        "name": "alfa_app",
        "kind": "database",
        "details": {
            "lifecycle": "active",
            "tags": tags,
            "links": [{ "rel_type": "belongs_to_project", "targets": [{ "entity_type": "project", "id": alfa.project.id }] }],
        },
    })
}

#[laravel::test]
async fn no_change_names_what_they_dont_see_in_the_history_a_toast_or_the_assistant(
    app: Application,
) -> laravel::Result<()> {
    let _http = laravel::http::client::fake();
    let alfa = two_clients().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    let resource = hidden_parents_child(&alfa).await?;
    let hidden_link = relate(&alfa.workload, RelationType::RunsOn, &server_named("vm-app-1").await?).await?;
    let given = storage("Brankas alfa").await?;
    for user in [&editor, &viewer] {
        create!(StoragePermission {
            user_id: user.id,
            backup_destination_id: given.id,
            ability: StorageAbility::View,
        })
        .await?;
    }
    let words = ["postgres-main", "vm-app-1", "rahasia-b"];
    let stored = "postgres-main / vm-app-1 / rahasia-b";

    for &action in <ChangeAction as laravel::Enum>::VARIANTS {
        Change::record_from("postgres-main", &resource, action, stored, Vec::new()).await?;
        Change::record_link(&hidden_link, stored.to_owned(), action, stored).await?;
        Change::record_about(&given, action, stored).await?;
    }

    for user in [&viewer, &editor] {
        let rows = every_change(&app, user).await;
        for &action in <ChangeAction as laravel::Enum>::VARIANTS {
            let told = rows.iter().filter(|row| row["action"] == json!(action)).count();
            assert!(told >= 3, "{action:?} is told {told} times to {:?}", user.role);
        }
        assert!(
            rows.iter()
                .all(|row| row["summary"].as_str().is_some_and(|text| !text.is_empty()))
        );
        let text = Value::Array(rows).to_string();
        let found: Vec<_> = words.iter().filter(|word| text.contains(*word)).collect();
        assert!(found.is_empty(), "{:?} reads {found:?} in the history", user.role);
    }

    let answer = tool_answer(&app, &editor, "list_changes", json!({})).await?;
    assert!(answer.contains("alfa_app"), "{answer}");
    let found: Vec<_> = words.iter().filter(|word| answer.contains(*word)).collect();
    assert!(found.is_empty(), "the assistant reads {found:?}: {answer}");

    let url = format!("/data-resources/{}", resource.id);
    let saved = app
        .put(&url)
        .acting_as(&editor)
        .json(resource_saved(&alfa, &resource, "penting"))
        .await;
    let save = Change::query().latest(Change::id).first_or_fail().await?;
    let checked = app
        .post("/verifications")
        .acting_as(&editor)
        .json(json!({ "items": [EntityKey::from(&resource)] }))
        .await;
    let rolled_back = app
        .post(format!("/changes/{}/restoration", save.id))
        .acting_as(&editor)
        .await;
    let moved = app
        .post("/project-assignments")
        .acting_as(&editor)
        .json(json!({ "project_id": alfa.project.id, "entities": [EntityKey::from(&resource)] }))
        .await;
    let deleted = app.delete(&url).acting_as(&editor).await;
    let deletion = Change::query().latest(Change::id).first_or_fail().await?;
    let undone = app
        .post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&editor)
        .await;

    for (what, response) in [
        ("save", saved),
        ("check", checked),
        ("rollback", rolled_back),
        ("move", moved),
        ("deletion", deleted),
        ("undo", undone),
    ] {
        let toast = toast_after(&app, &editor, &response).await;
        assert!(!toast.is_empty(), "the {what} tells nothing");
        let found: Vec<_> = words.iter().filter(|word| toast.contains(*word)).collect();
        assert!(found.is_empty(), "the {what} tells {found:?}: {toast}");
    }

    Ok(())
}

/// Every row of the history that someone sees, page by page.
async fn every_change(app: &Application, user: &User) -> Vec<Value> {
    let mut rows = Vec::new();

    for page in 1.. {
        let props = props_of(&app.get(format!("/changes?page={page}")).acting_as(user).await);
        let data = props["changes"]["data"].as_array().cloned().unwrap_or_default();
        if data.is_empty() {
            break;
        }
        rows.extend(data);
    }

    rows
}

/// What the toast after a request says, as the next page gets it.
async fn toast_after(app: &Application, user: &User, response: &laravel::testing::TestResponse) -> String {
    let next = page_of(&app.get("/changes").acting_as(user).with_cookies_from(response).await);

    [&next["flash"], &next["props"]["flash"]]
        .into_iter()
        .find_map(|flash| flash["toast"]["message"].as_str())
        .unwrap_or_default()
        .to_owned()
}

async fn ai_connection() -> laravel::Result<AiConnection> {
    if let Some(connection) = AiConnection::query().first().await? {
        return Ok(connection);
    }

    create!(AiConnection {
        name: "AI kantor",
        provider: AiProvider::Anthropic,
        model: "claude-opus-5-6",
        api_key: laravel::crypt::encrypt_string("right-key")?,
    })
    .await
}

fn say(
    app: &Application,
    user: &User,
    connection: &AiConnection,
    id: &str,
    text: &str,
) -> laravel::testing::TestRequest {
    app.post(format!("/conversations/{id}/messages"))
        .json(json!({
            "text": text,
            "ai_connection_id": connection.id,
            "page": "Server",
            "item": null,
            "timezone": "Asia/Jakarta",
        }))
        .acting_as(user)
}

async fn start_chat(app: &Application, user: &User, text: &str) -> String {
    let started = app
        .post("/conversations")
        .json(json!({ "text": text }))
        .acting_as(user)
        .await;

    started.assert_ok().json()["id"].as_str().unwrap_or_default().to_owned()
}

/// What a tool of the AI answered to this person, in a chat of theirs.
async fn tool_answer(app: &Application, user: &User, tool: &str, arguments: Value) -> laravel::Result<String> {
    tool_answer_about(app, user, None, tool, arguments).await
}

async fn tool_answer_about(
    app: &Application,
    user: &User,
    item: Option<EntityKey>,
    tool: &str,
    arguments: Value,
) -> laravel::Result<String> {
    let connection = ai_connection().await?;
    let _fake = Assistant::fake().script([
        laravel::ai::Reply::call(tool, arguments),
        laravel::ai::Reply::text("Baik."),
    ]);
    let id = start_chat(app, user, "apa yang berubah?").await;
    app.post(format!("/conversations/{id}/messages"))
        .acting_as(user)
        .json(json!({
            "text": "apa yang berubah?",
            "ai_connection_id": connection.id,
            "page": "Server",
            "item": item,
            "timezone": "Asia/Jakarta",
        }))
        .await
        .assert_ok();

    let answers = ConversationMessage::query()
        .filter(ConversationMessage::conversation_id.eq(&id))
        .filter(ConversationMessage::role.eq("tool"))
        .get()
        .await?;

    Ok(answers.into_iter().map(|answer| answer.payload).collect())
}

#[laravel::test]
async fn a_stale_item_names_no_account_that_read_only_another_client(app: Application) -> laravel::Result<()> {
    app.travel_to(
        "2027-01-01T08:00:00Z"
            .parse::<laravel::time::Timestamp>()
            .expect("a moment"),
    );
    GraphSetting::update_or_create(
        GraphSetting::key.eq("verification_started_on"),
        create!(GraphSetting {
            value: "2027-01-01",
            ..
        }),
    )
    .await?;
    let alfa = two_clients().await?;
    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    for (name, server) in [("Hetzner Klien Contoh", "vm-app-1"), ("Hetzner Alfa", "alfa-vm")] {
        let observation: app::sources::Observation = serde_json::from_value(json!({
            "servers": [{ "name": server, "address": "203.0.113.50", "reference": server }],
        }))?;
        create!(LinkedAccount::factory() {
            name,
            observation,
            synced_at: laravel::now().timestamp(),
        })
        .await?;
    }
    app.travel_to(
        "2027-06-01T08:00:00Z"
            .parse::<laravel::time::Timestamp>()
            .expect("a moment"),
    );

    let problems = props_of(&app.get("/problems").acting_as(&viewer).await)["problems"].clone();
    let home = props_of(&app.get("/").acting_as(&viewer).await)["problems"].to_string();
    let source_of = |label: &str| {
        problems
            .as_array()
            .into_iter()
            .flatten()
            .find(|problem| problem["code"] == "data_stale" && problem["label"] == label)
            .map(|problem| problem["values"]["source"].clone())
    };

    assert!(!problems.to_string().contains("Hetzner Klien Contoh"), "{problems}");
    assert!(!home.contains("Hetzner Klien Contoh"), "{home}");
    assert_eq!(source_of("alfa-vm"), Some(json!("Hetzner Alfa")));

    Ok(())
}

#[laravel::test]
async fn a_stale_item_names_no_server_of_another_client_that_read_it(app: Application) -> laravel::Result<()> {
    app.travel_to(
        "2027-01-01T08:00:00Z"
            .parse::<laravel::time::Timestamp>()
            .expect("a moment"),
    );
    GraphSetting::update_or_create(
        GraphSetting::key.eq("verification_started_on"),
        create!(GraphSetting {
            value: "2027-01-01",
            ..
        }),
    )
    .await?;
    let alfa = two_clients().await?;
    let admin = User::factory().create().await?;
    let viewer = limited_to(&alfa.client, Role::Viewer).await?;
    let hidden = ComputeNode::query()
        .filter(ComputeNode::name.eq("vm-app-1"))
        .first_or_fail()
        .await?;

    // An app of theirs on the server of the other client, and one on their own. Each server reads itself...
    for (server, name) in [(&hidden, "alfa-tamu"), (&alfa.server, "alfa-rumah")] {
        let own = create!(App { service_name: name }).await?;
        let environment = Environment::query()
            .filter(Environment::name.eq("Production"))
            .first_or_fail()
            .await?;
        let deployment = create!(Deployment {
            app: &own,
            environment: &environment
        })
        .await?;
        let workload = create!(Workload {
            deployment: &deployment,
            role: "web"
        })
        .await?;
        relate(&own, RelationType::BelongsToProject, &alfa.project).await?;
        relate(&workload, RelationType::RunsOn, server).await?;
        let found = json!({
            "scanned": true,
            "workloads": [{
                "service_name": name,
                "framework_kind": null,
                "runtime_kind": "php-fpm",
                "listen_address": null,
                "listen_port": null,
                "socket": null,
            }],
        });
        ServerConnection::update_or_create(
            ServerConnection::compute_node_id.eq(server.id),
            create!(ServerConnection {
                host: "203.0.113.220",
                port: 22,
                username: "root",
                host_key: "",
                discovery: serde_json::from_value::<ServerDiscovery>(found)?,
                read_at: laravel::now().timestamp(),
                ..
            }),
        )
        .await?;
    }
    app.travel_to(
        "2027-06-01T08:00:00Z"
            .parse::<laravel::time::Timestamp>()
            .expect("a moment"),
    );

    let sources = |user: &User| {
        let response = app.get("/problems").acting_as(user);
        async move {
            let problems = props_of(&response.await)["problems"].clone();
            ["alfa-tamu", "alfa-rumah"].map(|label| {
                problems
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|problem| problem["code"] == "data_stale" && problem["label"] == label)
                    .map(|problem| problem["values"]["source"].clone())
            })
        }
    };

    assert_eq!(sources(&admin).await, [Some(json!("vm-app-1")), Some(json!("alfa-vm"))]);
    assert_eq!(sources(&viewer).await, [Some(Value::Null), Some(json!("alfa-vm"))]);
    let answer = tool_answer(&app, &viewer, "list_problems", json!({})).await?;
    assert!(!answer.contains("vm-app-1"), "{answer}");

    Ok(())
}

#[laravel::test]
async fn an_admin_made_an_editor_again_gets_no_storage_back(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let editor = person(Role::Editor).await?;
    let given = storage("Brankas").await?;
    create!(StoragePermission {
        user_id: editor.id,
        backup_destination_id: given.id,
        ability: StorageAbility::Manage,
    })
    .await?;

    for role in ["admin", "editor"] {
        app.put(format!("/users/{}", editor.id))
            .acting_as(&admin)
            .json(json!({ "role": role }))
            .await
            .assert_valid(&[]);
    }
    let demoted = User::find_or_fail(editor.id).await?;

    assert!(Clearance::of(&demoted).await?.storages.is_empty());
    assert!(!page_text(&app.get("/backups").acting_as(&demoted).await).contains("Brankas"));

    Ok(())
}

#[laravel::test]
async fn a_chat_from_before_their_access_got_narrower_stays_closed(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let admin = User::factory().create().await?;
    let editor = person(Role::Editor).await?;
    let connection = ai_connection().await?;
    let fake = Assistant::fake()
        .script([
            laravel::ai::Reply::call("find_items", json!({ "item_type": "compute_node" })),
            laravel::ai::Reply::text("Ada beberapa server."),
        ])
        .reply("Masih sama.")
        .reply("Baik.")
        .prevent_stray_prompts();
    let id = start_chat(&app, &editor, "server apa saja?").await;
    say(&app, &editor, &connection, &id, "server apa saja?")
        .await
        .assert_ok();
    say(&app, &editor, &connection, &id, "ulangi daftar tadi")
        .await
        .assert_ok();
    // What a tool told goes along with every later message of the chat...
    fake.assert_prompted(|prompt| {
        prompt.text == "ulangi daftar tadi" && format!("{:?}", prompt.messages).contains("vm-app-1")
    });

    app.put(format!("/users/{}/access", editor.id))
        .acting_as(&admin)
        .json(json!({ "sees_all_clients": false, "client_ids": [alfa.client.id] }))
        .await
        .assert_redirect();
    let editor = User::find_or_fail(editor.id).await?;

    let chats = app.get("/conversations").acting_as(&editor).await.assert_ok().json();
    assert_eq!(chats["conversations"], json!([]));
    app.get(format!("/conversations/{id}"))
        .acting_as(&editor)
        .await
        .assert_not_found();
    say(&app, &editor, &connection, &id, "ulangi lagi")
        .await
        .assert_not_found();
    fake.assert_prompted_times(2);
    assert!(Conversation::find(id.clone()).await?.is_some(), "nothing is deleted");

    let fresh = start_chat(&app, &editor, "halo").await;
    say(&app, &editor, &connection, &fresh, "halo").await.assert_ok();
    fake.assert_prompted(|prompt| prompt.text == "halo" && !format!("{:?}", prompt.messages).contains("vm-app-1"));

    Ok(())
}

#[laravel::test]
async fn only_what_takes_access_away_closes_the_chats_before_it(app: Application) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    let admin = User::factory().create().await?;
    let other = Client::query()
        .filter(Client::name.eq("Klien Contoh"))
        .first_or_fail()
        .await?;
    let limited = limited_to(&alfa.client, Role::Editor).await?;
    let narrowed = async |user: &User| -> laravel::Result<bool> {
        Ok(User::find_or_fail(user.id).await?.access_narrowed_at.is_some())
    };

    app.put(format!("/users/{}/access", limited.id))
        .acting_as(&admin)
        .json(json!({ "sees_all_clients": false, "client_ids": [alfa.client.id, other.id] }))
        .await
        .assert_redirect();
    assert!(!narrowed(&limited).await?, "a client more takes nothing away");

    app.put(format!("/users/{}/access", limited.id))
        .acting_as(&admin)
        .json(json!({ "sees_all_clients": false, "client_ids": [alfa.client.id] }))
        .await
        .assert_redirect();
    assert!(narrowed(&limited).await?);

    let lowered = person(Role::Editor).await?;
    app.put(format!("/users/{}", lowered.id))
        .acting_as(&admin)
        .json(json!({ "role": "viewer" }))
        .await
        .assert_valid(&[]);
    assert!(narrowed(&lowered).await?);

    Ok(())
}

#[laravel::test]
async fn their_checks_sit_beside_the_monitor_that_the_job_gives_a_subdomain(app: Application) -> laravel::Result<()> {
    let _http = laravel::http::client::fake();
    let alfa = two_clients().await?;
    let editor = limited_to(&alfa.client, Role::Editor).await?;
    let admin = person(Role::Admin).await?;
    let other = Client::query()
        .filter(Client::name.eq("Klien Contoh"))
        .first_or_fail()
        .await?;
    let stranger = limited_to(&other, Role::Editor).await?;
    let www = Subdomain::query()
        .filter(Subdomain::hostname.eq("www.alfa.example"))
        .first_or_fail()
        .await?;
    let own_monitor = Monitor::query()
        .filter(Monitor::subdomain_id.eq(www.id))
        .first_or_fail()
        .await?;

    for (name, path) in [("Alfa sehat", "health"), ("Alfa status", "status")] {
        app.post("/monitors")
            .acting_as(&editor)
            .json(json!({ "name": name, "address": format!("https://www.alfa.example/{path}") }))
            .await
            .assert_redirect();
    }
    let check = async |name: &str| Monitor::query().filter(Monitor::name.eq(name)).first().await;
    let healthy = check("Alfa sehat").await?.expect("their first check");
    let status = check("Alfa status").await?.expect("their second check");
    assert_eq!(healthy.entity(), None);
    assert_eq!(
        Monitor::query()
            .filter(Monitor::subdomain_id.eq(www.id))
            .get()
            .await?
            .len(),
        1
    );

    let theirs = props_of(&app.get("/monitors").acting_as(&editor).await);
    let listed = |props: &Value, name: &str| {
        props["monitors"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|monitor| monitor["name"] == name)
            .cloned()
    };
    assert_eq!(
        listed(&theirs, "Alfa sehat").map(|monitor| monitor["changeable"].clone()),
        Some(json!(true))
    );
    let strangers = props_of(&app.get("/monitors").acting_as(&stranger).await);
    assert!(listed(&strangers, "Alfa sehat").is_none() && listed(&strangers, "Alfa status").is_none());
    app.delete(format!("/monitors/{}", healthy.id))
        .acting_as(&stranger)
        .await
        .assert_not_found();

    for (user, monitor, name) in [(&editor, &healthy, "Alfa baru"), (&admin, &status, "Status alfa")] {
        let url = format!("/monitors/{}", monitor.id);
        app.put(&url)
            .acting_as(user)
            .json(json!({ "name": name, "address": monitor.address }))
            .await
            .assert_valid(&[]);
        assert_eq!(Monitor::find_or_fail(monitor.id).await?.name.as_deref(), Some(name));

        app.delete(&url).acting_as(user).await.assert_redirect();
        assert!(Monitor::find(monitor.id).await?.is_none());
    }
    assert!(
        Monitor::find(own_monitor.id).await?.is_some(),
        "the job's monitor stays"
    );

    Ok(())
}

#[laravel::test]
async fn an_access_saved_with_an_old_role_in_hand_follows_the_role_that_was_saved(
    _app: Application,
) -> laravel::Result<()> {
    let alfa = two_clients().await?;
    person(Role::Admin).await?;
    let read_as_admin = person(Role::Admin).await?;
    // Another admin made them an editor after this one opened the form...
    change_role(&read_as_admin, Role::Editor).await?;

    let access = AccessInput {
        sees_all_clients: Some(false),
        client_ids: vec![alfa.client.id],
        project_ids: Vec::new(),
        storages: Vec::new(),
    };
    set_access(&read_as_admin, &access, "sees_all_clients").await?;
    let saved = Clearance::of(&User::find_or_fail(read_as_admin.id).await?).await?;

    assert_eq!(saved.role, Role::Editor);
    assert_eq!(
        saved.limits.map(|limits| limits.clients),
        Some(BTreeSet::from([alfa.client.id]))
    );

    Ok(())
}

/// What someone may only pick by name is listed without the tags of another client.
#[laravel::test]
async fn offered_items_do_not_tell_their_tags(app: Application) -> laravel::Result<()> {
    let client = create!(Client { name: "Klien Alfa" }).await?;
    create!(Project {
        client: &client,
        name: "Alfa Web"
    })
    .await?;
    let viewer = limited_to(&client, Role::Viewer).await?;
    create!(Provider::factory() {
        name: "Registrar Beta",
        tags: "tag-provider-beta"
    })
    .await?;
    create!(Person {
        name: "Kontak Beta",
        notes: "",
        tags: "tag-person-beta"
    })
    .await?;
    create!(Team {
        name: "Tim Beta",
        notes: "",
        tags: "tag-team-beta"
    })
    .await?;

    let mut leaks = Vec::new();
    for page in [
        "/topology",
        "/people",
        "/backup-destinations",
        "/maintenance-windows",
        "/problems",
    ] {
        let text = app.get(page).acting_as(&viewer).await.text().replace("&quot;", "\"");
        for tag in ["tag-provider-beta", "tag-person-beta", "tag-team-beta"] {
            if text.contains(tag) {
                leaks.push(format!("{page} -> {tag}"));
            }
        }
    }

    assert!(leaks.is_empty(), "{leaks:#?}");

    let graph = Graph::load_for(&Clearance::of(&viewer).await?).await?;
    for listing in graph.offered() {
        assert!(
            listing.tags.is_empty(),
            "{} still tells {}",
            listing.label,
            listing.tags
        );
    }
    for listing in graph.directory() {
        if matches!(
            listing.entity_type,
            EntityType::Provider | EntityType::Person | EntityType::Team
        ) {
            assert!(
                listing.tags.is_empty()
                    || ["tag-provider-beta", "tag-person-beta", "tag-team-beta"]
                        .iter()
                        .all(|tag| listing.tags != *tag),
                "{} still tells {}",
                listing.label,
                listing.tags
            );
        }
    }

    Ok(())
}
