//! What `/api/v1` answers, held against the examples in `docs/api/` that `docs/api.md` shows, so that
//! no change to a table or a page changes v1 without one of these failing. `LAYER8_BLESS=1` writes the
//! examples anew from the answers.

use std::collections::BTreeSet;

use app::actions::relate;
use app::graph::{ProblemCode, Severity};
use app::http::handlers::api::problems::words;
use app::http::handlers::api::relation_name;
use app::models::{
    ApiToken, App, BillingCycle, Certificate, Client, ComputeCategory, ComputeNode, DataResource, DataStore,
    Deployment, DnsRecord, Domain, EntityKey, EntityType, Environment, EnvironmentClass, Exposure, ExternalService,
    Hop, HopCategory, HopListener, HopRule, HostType, Ip, Lifecycle, Monitor, Network, Ownership, Person, Policy,
    PolicyAttachment, Process, Project, Provider, RelationType, ServerConnection, ServiceKind, Source, Subdomain,
    Subscription, SyncFailure, Team, TlsMode, User, Workload,
};
use app::topology::{TopologyEdgeKind, TopologyKind, TopologyLayer};
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::Serialize;
use serde_json::{Map, Value};

const ANSWERS: [(&str, &str); 7] = [
    ("inventory", "/api/v1/inventory?per_page=1000"),
    ("problems", "/api/v1/problems"),
    ("topology", "/api/v1/topology"),
    ("renewals", "/api/v1/renewals"),
    ("ansible", "/api/v1/ansible"),
    ("terraform", "/api/v1/terraform?kind=compute_node&name=web-1"),
    ("prometheus-targets", "/api/v1/prometheus-targets"),
];

fn day(text: &str) -> laravel::Result<Date> {
    Ok(text.parse()?)
}

/// One item of every kind, with every field of it filled in, of the client Acme.
async fn every_kind() -> laravel::Result<()> {
    let production = create!(Environment {
        name: "Production",
        class: EnvironmentClass::Prod
    })
    .await?;
    let acme = create!(Client {
        name: "Acme",
        contact_pic: "Tim infrastruktur"
    })
    .await?;
    let portal = create!(Project {
        client: &acme,
        name: "Portal"
    })
    .await?;
    let provider = create!(Provider {
        name: "Contoh Cloud",
        category: "cloud",
        kind: "cloud",
        kinds: "vps, dns",
        account_label: "Akun infrastruktur",
        manage_url: "https://panel.example.com",
        access_how: "Di password manager, folder Infra",
        ns_hint: "ns1.example.com, ns2.example.com",
    })
    .await?;
    let domain = create!(Domain {
        name: "contoh.id",
        auto_renew_method: "kartu kredit",
        nameservers: "ns1.example.com, ns2.example.com",
        owner: "Tim infrastruktur",
        runbook_url: "https://wiki.example.com/runbook/contoh-id",
        incident_url: "https://insiden.example.com/contoh-id",
        tags: "produksi, utama",
        notes: "Domain utama Portal.",
    })
    .await?;
    let subdomain = create!(Subdomain {
        hostname: "app.contoh.id",
        domain: &domain,
        runbook_url: "https://wiki.example.com/runbook/app-contoh-id",
        incident_url: "https://insiden.example.com/app-contoh-id",
    })
    .await?;
    let network = create!(Network {
        name: "Publik",
        cidr: "203.0.113.0/24",
        gateway: "203.0.113.1",
        vlan: "10",
    })
    .await?;
    let ip = create!(Ip {
        address: "203.0.113.10",
        network: &network,
        exposure: Exposure::Public
    })
    .await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "203.0.113.10",
        proxied: false
    })
    .await?;
    let server = create!(ComputeNode {
        name: "web-1",
        category: ComputeCategory::Host,
        kind: "web",
        environment: &production,
        host_type: HostType::Vps,
        provider: &provider,
        provider_ref: "1001",
        location: "Jakarta",
        site: "Ruang server kantor",
        ownership: Ownership::Paid,
        runbook_url: "https://wiki.example.com/runbook/web-1",
        incident_url: "https://insiden.example.com/web-1",
        attributes: json!({ "recorded_public_ip": "203.0.113.10" }),
    })
    .await?;
    create!(ServerConnection {
        compute_node_id: server.id,
        host: "203.0.113.10",
        port: 22u16,
        username: "deploy",
        host_key: "",
    })
    .await?;
    create!(ComputeNode {
        name: "arsip",
        category: ComputeCategory::Host
    })
    .await?;
    let unreadable = create!(ComputeNode {
        name: "db-1",
        category: ComputeCategory::Host,
        environment: &production,
    })
    .await?;
    create!(ServerConnection {
        compute_node_id: unreadable.id,
        host: "10.0.0.5",
        port: 22u16,
        username: "layer8",
        host_key: "",
        failure: SyncFailure::Unauthorized,
        read_at: "2027-01-10T08:00:00Z".parse::<Timestamp>()?,
    })
    .await?;
    let hop = create!(Hop {
        name: "nginx",
        category: HopCategory::Proxy,
        kind: "nginx",
        tls_mode: TlsMode::Terminate,
        config_location: "/etc/nginx/sites-enabled/portal",
        managed_by: "Tim ops",
        runbook_url: "https://wiki.example.com/runbook/nginx",
        incident_url: "https://insiden.example.com/nginx",
    })
    .await?;
    let edge = create!(Hop {
        name: "cloudflare",
        category: HopCategory::Forwarding,
        kind: "cloudflare"
    })
    .await?;
    let listener = create!(HopListener {
        hop: &hop,
        ip: &ip,
        port: 443u16,
        protocol: "https"
    })
    .await?;
    let app = create!(App {
        service_name: "Portal",
        service_version: "2.4",
        tier: 1u8,
        framework_kind: "laravel",
        runbook_url: "https://wiki.example.com/runbook/portal",
        incident_url: "https://insiden.example.com/portal",
    })
    .await?;
    let deployment = create!(Deployment {
        app: &app,
        environment: &production,
        location: "/srv/portal",
        deployment_environment_name: "production",
    })
    .await?;
    let workload = create!(Workload {
        deployment: &deployment,
        role: "web",
        runtime_category: "process",
        runtime_kind: "php-fpm",
        listen_address: "127.0.0.1",
        listen_port: 8080u16,
        socket: "/run/php/php-fpm.sock",
        instance_count: 2u32,
        min_instances: 1u32,
        max_instances: 4u32,
        runbook_url: "https://wiki.example.com/runbook/portal-web",
        incident_url: "https://insiden.example.com/portal-web",
    })
    .await?;
    create!(HopRule {
        listener: &listener,
        match_host: "app.contoh.id",
        match_path: "/",
        target_hop: &edge,
        target_workload: &workload,
        target_port: 8080u16,
    })
    .await?;
    let certificate = create!(Certificate {
        listener: &listener,
        hostnames: "contoh.id, app.contoh.id",
        issuer: "Let's Encrypt",
        auto_renew: true,
        auto_renew_method: "certbot",
        expires_at: day("2027-02-20")?,
    })
    .await?;
    let store = create!(DataStore {
        name: "postgres",
        category: "database",
        kind: "postgresql",
        backup_schedule: "Setiap hari 02.00",
        backup_target: "S3 kantor",
        last_restore_test: day("2026-12-01")?,
        runbook_url: "https://wiki.example.com/runbook/postgres",
        incident_url: "https://insiden.example.com/postgres",
    })
    .await?;
    let resource = create!(DataResource {
        store: &store,
        name: "portal",
        kind: "database"
    })
    .await?;
    let payments = create!(ExternalService {
        name: "Payment gateway",
        kind: "payment"
    })
    .await?;
    let policy = create!(Policy {
        name: "SSH hanya dari VPN",
        category: "firewall",
        kind: "ufw"
    })
    .await?;
    create!(PolicyAttachment {
        policy: &policy,
        target_type: EntityType::ComputeNode,
        target_id: server.id,
    })
    .await?;
    let subscription = create!(Subscription {
        provider: &provider,
        service_kind: ServiceKind::Vps,
        plan_name: "VPS 4 GB",
        provider_ref: "C-1001",
        starts_on: day("2026-02-01")?,
        billing_cycle: BillingCycle::Monthly,
        cycle_months: 1u16,
        price: "12.50".parse::<Decimal>()?,
        currency: "USD",
        expires_on: day("2027-02-01")?,
        auto_renew: true,
        renewal_url: "https://panel.example.com/billing",
        payment_method: "Kartu kredit",
        owner: "Tim infrastruktur",
    })
    .await?;
    let team = create!(Team { name: "Platform" }).await?;
    let person = create!(Person {
        name: "PIC utama",
        active: true
    })
    .await?;

    let of_portal: [EntityKey; 12] = [
        (&domain).into(),
        (&subdomain).into(),
        (&network).into(),
        (&server).into(),
        (&hop).into(),
        (&edge).into(),
        (&app).into(),
        (&store).into(),
        (&payments).into(),
        (&policy).into(),
        (&provider).into(),
        (&subscription).into(),
    ];
    for item in of_portal {
        relate(item, RelationType::BelongsToProject, &portal).await?;
    }
    relate(&workload, RelationType::RunsOn, &server).await?;
    relate(&hop, RelationType::RunsOn, &server).await?;
    relate(&store, RelationType::RunsOn, &server).await?;
    relate(&workload, RelationType::BindsTo, &resource).await?;
    relate(&deployment, RelationType::DependsOn, &payments).await?;
    relate(&deployment, RelationType::OwnedBy, &team).await?;
    relate(&deployment, RelationType::AssignedTo, &person).await?;
    relate(&domain, RelationType::RegisteredAt, &provider).await?;
    relate(&domain, RelationType::DnsHostedAt, &provider).await?;
    relate(&subscription, RelationType::Covers, &server).await?;
    relate(&subscription, RelationType::Covers, &certificate).await?;
    create!(Monitor {
        subdomain_id: subdomain.id
    })
    .await?;
    create!(Monitor {
        compute_node_id: server.id
    })
    .await?;
    create!(Monitor {
        name: "Halaman status",
        address: "https://status.example.com/up",
    })
    .await?;

    Ok(())
}

/// The keys and the kinds of values of an answer. A list holds each different shape of its items once.
fn shape(value: &Value) -> Value {
    match value {
        Value::Null => json!("null"),
        Value::Bool(_) => json!("boolean"),
        Value::Number(_) => json!("number"),
        Value::String(_) => json!("string"),
        Value::Array(items) => {
            let shapes: BTreeSet<String> = items.iter().map(|item| shape(item).to_string()).collect();
            Value::Array(
                shapes
                    .iter()
                    .filter_map(|shape| serde_json::from_str(shape).ok())
                    .collect(),
            )
        }
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(name, value)| match name.as_str() {
                    "attributes" => (name.clone(), json!("object")),
                    _ => (name.clone(), shape(value)),
                })
                .collect(),
        ),
    }
}

async fn answers(app: &Application) -> laravel::Result<Vec<(&'static str, Value)>> {
    app.travel_to("2027-01-15T03:00:00Z".parse::<Timestamp>()?);
    app.freeze_time();
    every_kind().await?;
    let (_, token) = ApiToken::issue(&User::factory().create().await?, "contoh", None, None).await?;

    let mut answers = Vec::new();
    for (name, path) in ANSWERS {
        let response = app.get(path).token(&token).await;
        response.assert_ok();
        answers.push((name, response.json()));
    }

    Ok(answers)
}

#[laravel::test]
async fn every_answer_keeps_the_shape_of_its_example(app: Application) -> laravel::Result<()> {
    for (name, answer) in answers(&app).await? {
        let file = format!("docs/api/{name}.json");
        if std::env::var("LAYER8_BLESS").is_ok() {
            std::fs::write(&file, format!("{}\n", serde_json::to_string_pretty(&answer)?))?;
        }
        let example: Value = serde_json::from_str(&std::fs::read_to_string(&file)?)?;
        assert_eq!(
            shape(&answer),
            shape(&example),
            "/api/v1/{name} answers otherwise than {file}: change docs/api.md with it, then run with LAYER8_BLESS=1"
        );
    }

    Ok(())
}

#[test]
fn the_inventory_has_every_kind_in_its_example() -> laravel::Result<()> {
    let example: Value = serde_json::from_str(&std::fs::read_to_string("docs/api/inventory.json")?)?;
    let kinds: BTreeSet<&str> = example["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["kind"].as_str())
        .collect();
    let every: BTreeSet<&str> = EntityType::all().map(EntityType::name).collect();
    assert_eq!(kinds, every);

    for kind in every {
        let is_filled = example["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| item["kind"] == kind)
            .any(|item| {
                item["fields"]
                    .as_object()
                    .is_some_and(|fields| fields.values().all(|value| !value.is_null()))
            });
        assert!(
            is_filled,
            "an item of {kind} has every field filled in, so that the example holds their types"
        );
    }
    Ok(())
}

/// Every key that an answer may have, every kind, relation, and value of a list of words, as
/// `docs/api.md` must name them.
#[test]
fn the_document_names_everything_that_an_answer_holds() -> laravel::Result<()> {
    let document = std::fs::read_to_string("docs/api.md")?;
    let mut names = BTreeSet::new();
    for (name, _) in ANSWERS {
        let example: Value = serde_json::from_str(&std::fs::read_to_string(format!("docs/api/{name}.json"))?)?;
        match name {
            "ansible" => {
                for vars in example["_meta"]["hostvars"].as_object().into_iter().flatten() {
                    keys_of(vars.1, &mut names);
                }
                keys_of(&example["all"], &mut names);
            }
            "terraform" => {}
            _ => keys_of(&example, &mut names),
        }
    }
    names.remove("__ansible_unsafe");
    names.extend(EntityType::all().map(|kind| kind.name().to_owned()));
    names.extend(
        RelationType::VARIANTS
            .iter()
            .filter_map(|rel_type| relation_name(*rel_type))
            .map(str::to_owned),
    );
    names.extend(["points_to", "protects"].map(str::to_owned));
    names.extend(words_of(Lifecycle::VARIANTS));
    names.extend(words_of(Exposure::VARIANTS));
    names.extend(words_of(HopCategory::VARIANTS));
    names.extend(words_of(TlsMode::VARIANTS));
    names.extend(words_of(ComputeCategory::VARIANTS));
    names.extend(words_of(HostType::VARIANTS));
    names.extend(words_of(Ownership::VARIANTS));
    names.extend(words_of(ServiceKind::VARIANTS));
    names.extend(words_of(BillingCycle::VARIANTS));
    names.extend(words_of(EnvironmentClass::VARIANTS));
    names.extend(words_of(Severity::VARIANTS));
    names.extend(words_of(TopologyLayer::VARIANTS));
    names.extend(words_of(TopologyKind::VARIANTS));
    names.extend(words_of(TopologyEdgeKind::VARIANTS));
    names.extend(words_of(Process::VARIANTS));
    names.extend(words_of(Source::VARIANTS));
    names.extend(words_of(SyncFailure::VARIANTS));

    let missing: Vec<&String> = names
        .iter()
        .filter(|name| !document.contains(&format!("`{name}`")))
        .collect();
    assert!(missing.is_empty(), "docs/api.md doesn't name {missing:?}");
    Ok(())
}

/// The JSON in `docs/api.md` after `<!-- example: <answer> -->` holds nothing that the example of that
/// answer doesn't, in the same kind of value.
#[test]
fn the_snippets_of_the_document_fit_its_examples() -> laravel::Result<()> {
    let document = std::fs::read_to_string("docs/api.md")?;
    let mut checked = 0;
    for part in document.split("<!-- example: ").skip(1) {
        let (name, rest) = part.split_once(" -->").unwrap_or_default();
        let snippet = rest
            .split_once("```json")
            .and_then(|(_, rest)| rest.split_once("```"))
            .map(|(snippet, _)| snippet)
            .unwrap_or_default();
        let snippet: Value = serde_json::from_str(snippet)?;
        let example: Value = serde_json::from_str(&std::fs::read_to_string(format!("docs/api/{name}.json"))?)?;
        assert!(
            fits(&snippet, &example),
            "the snippet of {name} in docs/api.md: {snippet}"
        );
        checked += 1;
    }
    assert!(checked >= 7, "{checked}");
    Ok(())
}

#[test]
fn every_problem_has_a_section_in_the_runbook() -> laravel::Result<()> {
    let runbook = std::fs::read_to_string("docs/masalah.md")?;
    let missing: Vec<String> = ProblemCode::VARIANTS
        .iter()
        .map(|code| words_of(&[*code]).remove(0))
        .filter(|code| !runbook.contains(&format!("\n### `{code}`\n")))
        .collect();
    assert!(missing.is_empty(), "docs/masalah.md has no section for {missing:?}");
    Ok(())
}

/// The same words as Masalah, which `resources/js/lib/problems.test.ts` holds against the same file.
#[test]
fn problems_are_told_in_the_words_of_masalah() -> laravel::Result<()> {
    let examples: Vec<Value> = serde_json::from_str(&std::fs::read_to_string("tests/snapshots/problem_words.json")?)?;
    let mut codes = BTreeSet::new();
    for example in &examples {
        let (problem, admin) = (&example["problem"], &example["admin"]);
        let told = match problem.is_object() {
            true => {
                let code: ProblemCode = serde_json::from_value(problem["code"].clone())?;
                let kind: EntityType = serde_json::from_value(problem["entity"]["entity_type"].clone())?;
                codes.insert(code);
                words::of(
                    code,
                    kind,
                    problem["label"].as_str().unwrap_or_default(),
                    problem["host"].as_str(),
                    problem["values"].as_object().unwrap_or(&Map::new()),
                    problem["has_hidden_cause"] == true,
                )
            }
            false => {
                let code: ProblemCode = serde_json::from_value(admin["code"].clone())?;
                codes.insert(code);
                words::of_installation(
                    code,
                    admin["label"].as_str().unwrap_or_default(),
                    admin["values"].as_object().unwrap_or(&Map::new()),
                )
            }
        };
        assert_eq!(
            (told.title.as_str(), told.text.as_str()),
            (
                example["title"].as_str().unwrap_or_default(),
                example["text"].as_str().unwrap_or_default()
            ),
            "{example}"
        );
    }
    assert_eq!(codes, ProblemCode::VARIANTS.iter().copied().collect());
    Ok(())
}

fn keys_of(value: &Value, names: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                names.insert(name.clone());
                if name != "attributes" {
                    keys_of(value, names);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| keys_of(item, names)),
        _ => {}
    }
}

fn words_of<T: Serialize>(values: &[T]) -> Vec<String> {
    values
        .iter()
        .filter_map(|value| serde_json::to_value(value).ok())
        .filter_map(|value| value.as_str().map(str::to_owned))
        .collect()
}

fn fits(snippet: &Value, example: &Value) -> bool {
    match (snippet, example) {
        (Value::Object(snippet), Value::Object(example)) => snippet.iter().all(|(name, value)| {
            example
                .get(name)
                .is_some_and(|other| name == "attributes" || fits(value, other))
        }),
        (Value::Array(snippet), Value::Array(example)) => snippet
            .iter()
            .all(|value| example.iter().any(|other| fits(value, other))),
        (Value::Null, _) => true,
        (snippet, example) => shape(snippet) == shape(example),
    }
}
