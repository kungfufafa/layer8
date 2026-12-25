//! example.com is hosted at Cloudflare, and hands k8s.example.com on to DigitalOcean.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use app::actions::{check_zones, refresh_inventory, relate, sync_accounts};
use app::graph::{Graph, ProblemCode};
use app::models::{
    DnsRecord, Domain, Lifecycle, LinkedAccount, Provider, RelationType, Source, Subdomain, User, ZoneEdit,
};
use app::sources::{Observation, ObservedDomain, ObservedEdge, ZoneRecord};
use app::support::zones::{self, zone_of};
use laravel::db::{self, values};
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::Value;
use url::Url;

/// What a provider has in a zone right now.
type Zone = Arc<Mutex<Vec<Value>>>;

static LAST_ID: AtomicU64 = AtomicU64::new(100);

fn live(records: Value) -> Zone {
    Arc::new(Mutex::new(records.as_array().cloned().unwrap_or_default()))
}

fn cloudflare_zone() -> Zone {
    live(json!([
        { "id": "r1", "name": "example.com", "type": "A", "content": "192.0.2.10", "proxied": false, "ttl": 300 },
        { "id": "r2", "name": "www.example.com", "type": "CNAME", "content": "example.com", "proxied": false, "ttl": 300 },
        { "id": "r3", "name": "example.com", "type": "TXT", "content": "v=spf1 -all", "ttl": 300 },
        { "id": "r4", "name": "k8s.example.com", "type": "NS", "content": "ns1.digitalocean.com", "ttl": 300 },
        // From before k8s.example.com was handed on, so nobody is answered with it anymore...
        { "id": "r5", "name": "api.k8s.example.com", "type": "A", "content": "192.0.2.21", "proxied": false, "ttl": 300 },
    ]))
}

fn digitalocean_zone() -> Zone {
    live(json!([
        { "id": 1, "type": "NS", "name": "@", "data": "ns1.digitalocean.com", "ttl": 1800 },
        { "id": 2, "type": "A", "name": "@", "data": "192.0.2.20", "ttl": 1800 },
        { "id": 3, "type": "A", "name": "api", "data": "192.0.2.21", "ttl": 1800 },
        { "id": 4, "type": "A", "name": "*", "data": "192.0.2.21", "ttl": 1800 },
    ]))
}

fn query(request: &Request, name: &str) -> Option<String> {
    let url = Url::parse(request.url()).ok()?;
    let mut pairs = url.query_pairs();

    pairs.find(|(key, _)| key == name).map(|(_, value)| value.into_owned())
}

/// The last part of the path, which names a record or what is done to several.
fn last_part(request: &Request) -> String {
    let path = request.url().split('?').next().unwrap_or_default();

    path.rsplit('/').next().unwrap_or_default().to_owned()
}

fn providers(cloudflare: &Zone, digitalocean: &Zone) -> HttpFake {
    let (cloudflare, digitalocean) = (cloudflare.clone(), digitalocean.clone());

    client::fake()
        .with(
            "cloudflare.com/client/v4/zones/zone-1/dns_records*",
            move |request: &Request| json!({ "result": at_cloudflare(&cloudflare, request) }),
        )
        .with("cloudflare.com/client/v4/zones?*", |request: &Request| {
            let zones = match query(request, "name") {
                Some(name) if name != "example.com" => json!([]),
                _ => json!([{ "id": "zone-1", "name": "example.com", "type": "full" }]),
            };

            json!({ "result": zones })
        })
        .with(
            "api.digitalocean.com/v2/droplets?*",
            json!({ "droplets": [], "links": {} }),
        )
        .with(
            "api.digitalocean.com/v2/domains?*",
            json!({ "domains": [{ "name": "k8s.example.com" }], "links": {} }),
        )
        .with(
            "api.digitalocean.com/v2/domains/k8s.example.com/records*",
            move |request: &Request| at_digitalocean(&digitalocean, request),
        )
        // Public DNS sends everyone who asks about k8s.example.com on to DigitalOcean...
        .with("cloudflare-dns.com/dns-query*", |request: &Request| {
            let name = query(request, "name");

            if name.as_deref() == Some("k8s.example.com") && query(request, "type").as_deref() == Some("2") {
                json!({ "Status": 0, "Answer": [{ "type": 2, "data": "ns1.digitalocean.com." }] })
            } else {
                json!({ "Status": 3 })
            }
        })
}

fn at_cloudflare(zone: &Zone, request: &Request) -> Value {
    let mut zone = zone.lock().expect("nothing failed");
    let id = last_part(request);
    let data = request.data();
    let new_id = || json!(format!("r{}", LAST_ID.fetch_add(1, Ordering::Relaxed)));

    match request.method().as_str() {
        "GET" => {
            let is_asked = |record: &&Value, field: &str, query_name: &str| {
                query(request, query_name).is_none_or(|value| record[field] == json!(value))
            };
            let found = zone
                .iter()
                .filter(|record| is_asked(record, "name", "name.exact") && is_asked(record, "type", "type"));

            return json!(found.cloned().collect::<Vec<_>>());
        }
        "POST" if id == "batch" => {
            let deletes: Vec<_> = data["deletes"].as_array().into_iter().flatten().collect();
            zone.retain(|record| !deletes.iter().any(|deleted| deleted["id"] == record["id"]));
            for mut record in data["posts"].as_array().cloned().into_iter().flatten() {
                record["id"] = new_id();
                zone.push(record);
            }
        }
        "POST" => {
            let mut record = data;
            record["id"] = new_id();
            zone.push(record);
        }
        "PATCH" => {
            for record in zone.iter_mut().filter(|record| record["id"] == json!(id)) {
                for (name, value) in data.as_object().into_iter().flatten() {
                    record[name] = value.clone();
                }
            }
        }
        "DELETE" => zone.retain(|record| record["id"] != json!(id)),
        _ => {}
    }

    json!({})
}

fn at_digitalocean(zone: &Zone, request: &Request) -> Value {
    let mut zone = zone.lock().expect("nothing failed");
    let id = last_part(request);

    match request.method().as_str() {
        "POST" => {
            let mut record = request.data();
            record["id"] = json!(LAST_ID.fetch_add(1, Ordering::Relaxed));
            zone.push(record.clone());

            json!({ "domain_record": record })
        }
        "DELETE" => {
            zone.retain(|record| record["id"].as_u64() != id.parse().ok());

            json!({})
        }
        _ => json!({ "domain_records": *zone, "links": {} }),
    }
}

async fn link(order: &[Source]) -> laravel::Result<()> {
    for &source in order {
        create!(LinkedAccount::factory() {
            source,
            name: source.name()
        })
        .await?;
    }

    Ok(())
}

/// The changes that a provider was asked for, as the method and the path.
fn changes_at(http: &HttpFake, host: &str) -> Vec<String> {
    http.sent()
        .iter()
        .filter(|request| request.method() != "GET" && request.url().contains(host))
        .map(|request| {
            let url = Url::parse(request.url()).expect("the address is valid");
            format!("{} {}", request.method(), url.path())
        })
        .collect()
}

async fn differences() -> laravel::Result<Vec<String>> {
    let differences = Graph::load().await?.compare().differences;

    Ok(differences
        .iter()
        .map(|difference| format!("{:?} {} at {}", difference.kind, difference.label, difference.source))
        .collect())
}

/// Every record in the inventory, by its name, type, and target.
async fn records() -> laravel::Result<Vec<String>> {
    let mut found = Vec::new();

    for record in DnsRecord::query().get().await? {
        let subdomain = Subdomain::find_or_fail(record.subdomain_id).await?;
        found.push(format!(
            "{} {} {}",
            subdomain.hostname, record.record_type, record.target
        ));
    }
    found.sort();

    Ok(found)
}

const RECORDS: [&str; 5] = [
    "*.k8s.example.com A 192.0.2.21",
    "api.k8s.example.com A 192.0.2.21",
    "example.com A 192.0.2.10",
    "k8s.example.com A 192.0.2.20",
    "www.example.com CNAME example.com",
];

async fn refreshes_change_nothing(order: &[Source]) -> laravel::Result<()> {
    let (cloudflare, digitalocean) = (cloudflare_zone(), digitalocean_zone());
    let _http = providers(&cloudflare, &digitalocean);
    link(order).await?;

    let mut counts = Vec::new();
    for _ in 0..3 {
        refresh_inventory().await?;
        counts.push(DnsRecord::query().count().await?);
    }

    let expected: Vec<_> = RECORDS
        .into_iter()
        .filter(|record| order.contains(&Source::Cloudflare) || record.contains("k8s"))
        .collect();
    assert_eq!(counts, [expected.len() as u64; 3]);
    assert_eq!(records().await?, expected);
    assert_eq!(differences().await?, Vec::<String>::new());

    // Nobody registers a zone that a domain hands on, so it's no domain of its own...
    let domains = Domain::query().pluck(Domain::name).await?;
    assert_eq!(domains, ["example.com"]);
    let domain = Domain::query().first_or_fail().await?;
    let subdomains = Subdomain::query().get().await?;
    assert!(
        subdomains
            .iter()
            .all(|subdomain| subdomain.domain_id == Some(domain.id))
    );

    Ok(())
}

#[laravel::test]
async fn a_zone_inside_another_is_read_once(_app: Application) -> laravel::Result<()> {
    refreshes_change_nothing(&[Source::Cloudflare, Source::Digitalocean]).await
}

#[laravel::test]
async fn a_zone_inside_another_is_read_once_whichever_account_comes_first(_app: Application) -> laravel::Result<()> {
    refreshes_change_nothing(&[Source::Digitalocean, Source::Cloudflare]).await
}

#[laravel::test]
async fn a_zone_inside_another_is_read_once_without_the_other(_app: Application) -> laravel::Result<()> {
    refreshes_change_nothing(&[Source::Digitalocean]).await
}

/// Puts the records of example.com in the inventory by hand.
async fn write_down() -> laravel::Result<()> {
    let domain = create!(Domain::factory() { name: "example.com" }).await?;

    for record in RECORDS {
        let [hostname, record_type, target] = record.splitn(3, ' ').collect::<Vec<_>>()[..] else {
            unreachable!("every record has a name, a type, and a target");
        };
        let subdomain = create!(Subdomain::factory() {
            hostname,
            lifecycle: Lifecycle::Active,
            domain: &domain
        })
        .await?;
        create!(DnsRecord {
            subdomain: &subdomain,
            record_type,
            target
        })
        .await?;
    }

    Ok(())
}

#[laravel::test]
async fn a_record_is_only_compared_with_the_zone_it_is_in(_app: Application) -> laravel::Result<()> {
    write_down().await?;
    let (cloudflare, digitalocean) = (cloudflare_zone(), digitalocean_zone());
    let _http = providers(&cloudflare, &digitalocean);
    link(&[Source::Cloudflare, Source::Digitalocean]).await?;
    sync_accounts().await?;

    // Neither does Cloudflare miss what DigitalOcean has, nor the other way around...
    let found = differences().await?;
    let of_records: Vec<_> = found
        .iter()
        .filter(|difference| [" A ", " CNAME "].iter().any(|kind| difference.contains(kind)))
        .collect();
    assert_eq!(of_records, Vec::<&String>::new());

    Ok(())
}

fn input(subdomain_id: u64, record_type: &str, target: &str) -> Value {
    json!({
        "subdomain_id": subdomain_id, "record_type": record_type, "target": target, "proxied": null,
        "publish": true, "details": { "lifecycle": "active" },
    })
}

async fn record_of(hostname: &str) -> laravel::Result<DnsRecord> {
    let subdomain = Subdomain::query()
        .filter(Subdomain::hostname.eq(hostname))
        .first_or_fail()
        .await?;

    DnsRecord::query()
        .filter(DnsRecord::subdomain_id.eq(subdomain.id))
        .first_or_fail()
        .await
}

#[laravel::test]
async fn records_are_changed_where_their_zone_is(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (cloudflare, digitalocean) = (cloudflare_zone(), digitalocean_zone());
    let http = providers(&cloudflare, &digitalocean);
    link(&[Source::Cloudflare, Source::Digitalocean]).await?;
    refresh_inventory().await?;

    let subdomain = create!(Subdomain::factory() {
        hostname: "new.k8s.example.com"
    })
    .await?;
    app.post("/dns-records")
        .json(input(subdomain.id, "A", "192.0.2.30"))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    // A name inside k8s.example.com is changed where that zone is, and nowhere else...
    assert_eq!(changes_at(&http, "api.cloudflare.com"), Vec::<String>::new());
    assert_eq!(
        changes_at(&http, "api.digitalocean.com"),
        ["POST /v2/domains/k8s.example.com/records"]
    );

    let api = record_of("api.k8s.example.com").await?;
    app.put(format!("/dns-records/{}", api.id))
        .json(input(api.subdomain_id, "A", "192.0.2.31"))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    let apex = record_of("k8s.example.com").await?;
    app.delete(format!("/dns-records/{}?publish=1", apex.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    let www = record_of("www.example.com").await?;
    app.put(format!("/dns-records/{}", www.id))
        .json(input(www.subdomain_id, "CNAME", "k8s.example.com"))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    let path = "/v2/domains/k8s.example.com/records";
    assert_eq!(
        changes_at(&http, "api.digitalocean.com"),
        [
            format!("POST {path}"),
            format!("DELETE {path}/3"),
            format!("POST {path}"),
            format!("DELETE {path}/2"),
        ]
    );
    assert_eq!(
        changes_at(&http, "api.cloudflare.com"),
        ["PATCH /client/v4/zones/zone-1/dns_records/r2"]
    );

    // What each provider was told is what it has now, so nothing differs afterwards...
    for _ in 0..3 {
        refresh_inventory().await?;
    }
    assert_eq!(
        records().await?,
        [
            "*.k8s.example.com A 192.0.2.21",
            "api.k8s.example.com A 192.0.2.31",
            "example.com A 192.0.2.10",
            "new.k8s.example.com A 192.0.2.30",
            "www.example.com CNAME k8s.example.com",
        ]
    );
    assert_eq!(differences().await?, Vec::<String>::new());

    Ok(())
}

#[laravel::test]
async fn the_dns_of_a_domain_is_edited_without_the_zone_it_hands_on(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (cloudflare, digitalocean) = (cloudflare_zone(), digitalocean_zone());
    let http = providers(&cloudflare, &digitalocean);
    link(&[Source::Digitalocean, Source::Cloudflare]).await?;
    refresh_inventory().await?;
    assert_eq!(check_zones().await?, 0);
    let at_digitalocean = LinkedAccount::query()
        .filter(LinkedAccount::source.eq(Source::Digitalocean))
        .first_or_fail()
        .await?;

    let domain = Domain::query()
        .filter(Domain::name.eq("example.com"))
        .first_or_fail()
        .await?;
    let api = record_of("api.k8s.example.com").await?;
    let remove = [
        ZoneRecord::new("example.com", "TXT", "v=spf1 -all").key(),
        ZoneRecord::new("api.k8s.example.com", "A", "192.0.2.21").key(),
    ];
    app.post("/zone-edits")
        .json(json!({ "domain_id": domain.id, "remove": remove }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    assert_eq!(
        changes_at(&http, "api.cloudflare.com"),
        ["POST /client/v4/zones/zone-1/dns_records/batch"]
    );
    assert_eq!(cloudflare.lock().expect("nothing failed").len(), 3);
    assert_eq!(changes_at(&http, "api.digitalocean.com"), Vec::<String>::new());
    assert_eq!(digitalocean.lock().expect("nothing failed").len(), 4);
    assert_eq!(
        LinkedAccount::find_or_fail(at_digitalocean.id).await?.observation,
        at_digitalocean.observation
    );
    // The record that DigitalOcean answers with stays as it was...
    assert_eq!(record_of("api.k8s.example.com").await?.id, api.id);
    assert_eq!(records().await?, RECORDS);
    assert_eq!(differences().await?, Vec::<String>::new());

    Ok(())
}

#[laravel::test]
async fn a_record_can_be_changed_from_here_where_its_zone_is(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (cloudflare, digitalocean) = (cloudflare_zone(), digitalocean_zone());
    let _http = providers(&cloudflare, &digitalocean);
    link(&[Source::Cloudflare, Source::Digitalocean]).await?;
    refresh_inventory().await?;

    let api = record_of("api.k8s.example.com").await?;
    let www = record_of("www.example.com").await?;
    let wildcard = record_of("*.k8s.example.com").await?;

    app.get("/dns-records")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .equals(&format!("dns_hosts.{}", api.subdomain_id), "DigitalOcean")
        .equals(&format!("dns_hosts.{}", wildcard.subdomain_id), "DigitalOcean")
        .equals(&format!("dns_hosts.{}", www.subdomain_id), "Cloudflare");

    Ok(())
}

#[laravel::test]
async fn a_tunnel_is_looked_for_where_the_zone_of_its_record_is(_app: Application) -> laravel::Result<()> {
    // Here it's the other way around: example.com is at DigitalOcean, and hands k8s.example.com on to Cloudflare.
    let cloudflare = create!(Provider::factory() { name: "Cloudflare" }).await?;
    let digitalocean = create!(Provider::factory() { name: "DigitalOcean" }).await?;
    create!(LinkedAccount::factory() {
        source: Source::Cloudflare,
        name: "Cloudflare",
        provider_id: cloudflare.id,
        observation: (Observation {
            domains: vec![ObservedDomain {
                name: "k8s.example.com".to_owned(),
                is_registered: false,
                expires_on: None,
                auto_renew: None,
                nameservers: Vec::new(),
                records: Some(Vec::new()),
                delegated: Vec::new(),
            }],
            edge: Some(ObservedEdge::default()),
            ..Observation::default()
        }),
    })
    .await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    relate(&domain, RelationType::DnsHostedAt, &digitalocean).await?;
    let subdomain = create!(Subdomain::factory() {
        hostname: "app.k8s.example.com",
        lifecycle: Lifecycle::Active,
        domain: &domain
    })
    .await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "CNAME",
        target: "99999999-2222-4333-8444-555555555555.cfargotunnel.com",
        proxied: true,
    })
    .await?;

    // Cloudflare knows every tunnel there is, so one that it doesn't have is missing...
    let graph = Graph::load().await?;
    let reasons: Vec<_> = graph
        .problems(&graph.paths())
        .into_iter()
        .filter(|problem| problem.code == ProblemCode::DnsDangling)
        .map(|problem| problem.values["reason"].clone())
        .collect();
    assert_eq!(reasons, [json!("tunnel_missing")]);

    Ok(())
}

#[laravel::test]
async fn a_tunnel_below_a_zone_handed_on_elsewhere_isnt_missing(_app: Application) -> laravel::Result<()> {
    let cloudflare = create!(Provider::factory() { name: "Cloudflare" }).await?;
    create!(LinkedAccount::factory() {
        source: Source::Cloudflare,
        name: "Cloudflare",
        provider_id: cloudflare.id,
        observation: (Observation {
            domains: vec![ObservedDomain {
                name: "example.com".to_owned(),
                is_registered: false,
                expires_on: None,
                auto_renew: None,
                nameservers: Vec::new(),
                records: Some(Vec::new()),
                delegated: vec!["k8s.example.com".to_owned()],
            }],
            edge: Some(ObservedEdge::default()),
            ..Observation::default()
        }),
    })
    .await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    relate(&domain, RelationType::DnsHostedAt, &cloudflare).await?;

    for hostname in ["app.example.com", "app.k8s.example.com"] {
        let subdomain = create!(Subdomain::factory() {
            hostname,
            lifecycle: Lifecycle::Active,
            domain: &domain
        })
        .await?;
        create!(DnsRecord {
            subdomain: &subdomain,
            record_type: "CNAME",
            target: "99999999-2222-4333-8444-555555555555.cfargotunnel.com",
            proxied: true,
        })
        .await?;
    }

    // The tunnel of the other one can be in the account that k8s.example.com was handed on to...
    let graph = Graph::load().await?;
    let mut reasons: Vec<_> = graph
        .problems(&graph.paths())
        .into_iter()
        .filter(|problem| problem.code == ProblemCode::DnsDangling)
        .map(|problem| (problem.label, problem.values["reason"].clone()))
        .collect();
    reasons.sort_by(|one, other| one.0.cmp(&other.0));
    assert_eq!(
        reasons,
        [
            ("app.example.com CNAME".to_owned(), json!("tunnel_missing")),
            ("app.k8s.example.com CNAME".to_owned(), json!("tunnel_unknown")),
        ]
    );

    Ok(())
}

#[laravel::test]
async fn what_is_written_down_below_a_zone_handed_on_elsewhere_isnt_gone(_app: Application) -> laravel::Result<()> {
    write_down().await?;
    let (cloudflare, digitalocean) = (cloudflare_zone(), digitalocean_zone());
    let _http = providers(&cloudflare, &digitalocean);
    link(&[Source::Cloudflare]).await?;

    for _ in 0..3 {
        refresh_inventory().await?;
    }

    // Nobody asks Cloudflare about k8s.example.com, so it can't miss what DigitalOcean answers with...
    assert_eq!(records().await?, RECORDS);
    assert_eq!(differences().await?, Vec::<String>::new());

    Ok(())
}

#[laravel::test]
async fn what_is_left_below_a_part_handed_on_elsewhere_isnt_proposed(_app: Application) -> laravel::Result<()> {
    let (cloudflare, digitalocean) = (cloudflare_zone(), digitalocean_zone());
    let _http = providers(&cloudflare, &digitalocean);
    link(&[Source::Cloudflare]).await?;

    for _ in 0..3 {
        refresh_inventory().await?;
    }

    assert_eq!(
        records().await?,
        ["example.com A 192.0.2.10", "www.example.com CNAME example.com"]
    );
    assert_eq!(differences().await?, Vec::<String>::new());

    Ok(())
}

#[laravel::test]
async fn nothing_is_sent_for_a_name_handed_on_elsewhere(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    write_down().await?;
    let (cloudflare, digitalocean) = (cloudflare_zone(), digitalocean_zone());
    let http = providers(&cloudflare, &digitalocean);
    link(&[Source::Cloudflare]).await?;
    refresh_inventory().await?;

    let new = create!(Subdomain::factory() {
        hostname: "new.k8s.example.com"
    })
    .await?;
    let apex = record_of("k8s.example.com").await?;
    let wildcard = record_of("*.k8s.example.com").await?;
    let www = record_of("www.example.com").await?;

    app.post("/dns-records")
        .json(input(new.id, "A", "192.0.2.30"))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("publish", "new.k8s.example.com A")]);
    app.put(format!("/dns-records/{}", apex.id))
        .json(input(apex.subdomain_id, "A", "192.0.2.31"))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("publish", "k8s.example.com A")]);
    app.delete(format!("/dns-records/{}?publish=1", wildcard.id))
        .acting_as(&user)
        .await
        .assert_invalid(&["publish"]);
    assert_eq!(changes_at(&http, "api.cloudflare.com"), Vec::<String>::new());
    assert_eq!(records().await?, RECORDS);

    app.get("/dns-records")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .equals(&format!("dns_hosts.{}", www.subdomain_id), "Cloudflare")
        .missing(&format!("dns_hosts.{}", new.id))
        .missing(&format!("dns_hosts.{}", apex.subdomain_id))
        .missing(&format!("dns_hosts.{}", wildcard.subdomain_id));

    Ok(())
}

#[laravel::test]
async fn a_zone_handed_on_elsewhere_can_be_linked_later(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (cloudflare, digitalocean) = (cloudflare_zone(), digitalocean_zone());
    let http = providers(&cloudflare, &digitalocean);
    link(&[Source::Cloudflare]).await?;
    refresh_inventory().await?;

    link(&[Source::Digitalocean]).await?;
    for _ in 0..3 {
        refresh_inventory().await?;
    }
    assert_eq!(records().await?, RECORDS);
    assert_eq!(differences().await?, Vec::<String>::new());

    let api = record_of("api.k8s.example.com").await?;
    app.put(format!("/dns-records/{}", api.id))
        .json(input(api.subdomain_id, "A", "192.0.2.31"))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    let path = "/v2/domains/k8s.example.com/records";
    assert_eq!(
        changes_at(&http, "api.digitalocean.com"),
        [format!("DELETE {path}/3"), format!("POST {path}")]
    );
    assert_eq!(changes_at(&http, "api.cloudflare.com"), Vec::<String>::new());

    Ok(())
}

#[laravel::test]
async fn an_observation_from_before_hands_nothing_on(_app: Application) -> laravel::Result<()> {
    let account = create!(LinkedAccount::factory() {
        source: Source::Cloudflare,
        name: "Cloudflare"
    })
    .await?;
    let before = json!({ "domains": [{
        "name": "example.com", "is_registered": false, "expires_on": null, "nameservers": [], "records": [],
    }] });
    db::table("linked_accounts")
        .filter(db::col("id").eq(account.id))
        .update(values! { observation: before })
        .await?;

    let graph = Graph::load().await?;
    assert_eq!(graph.dns_zone_of("api.k8s.example.com"), Some("example.com"));

    Ok(())
}

#[laravel::test]
async fn the_dns_of_a_domain_is_edited_without_a_zone_it_hands_on_elsewhere(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    write_down().await?;
    let (cloudflare, digitalocean) = (cloudflare_zone(), digitalocean_zone());
    let _http = providers(&cloudflare, &digitalocean);
    link(&[Source::Cloudflare]).await?;
    refresh_inventory().await?;
    assert_eq!(check_zones().await?, 0);
    let domain = Domain::query().first_or_fail().await?;
    let remove = async |record: ZoneRecord| {
        app.post("/zone-edits")
            .json(json!({ "domain_id": domain.id, "remove": [record.key()] }))
            .acting_as(&user)
            .await
    };

    // What DigitalOcean answers with stays, when Cloudflare lets go of what it still had there...
    remove(ZoneRecord::new("api.k8s.example.com", "A", "192.0.2.21"))
        .await
        .assert_valid(&[]);
    assert_eq!(records().await?, RECORDS);
    assert_eq!(differences().await?, Vec::<String>::new());

    // Without the NS record, Cloudflare is asked about k8s.example.com again, and it has nothing there...
    remove(ZoneRecord::new("k8s.example.com", "NS", "ns1.digitalocean.com"))
        .await
        .assert_valid(&[]);
    assert_eq!(
        differences().await?,
        [
            "Gone *.k8s.example.com A at Cloudflare",
            "Gone api.k8s.example.com A at Cloudflare",
            "Gone k8s.example.com A at Cloudflare",
        ]
    );

    let done = ZoneEdit::query().order_by(ZoneEdit::id.desc()).first_or_fail().await?;
    app.post(format!("/zone-edits/{}/reversal", done.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_eq!(cloudflare.lock().expect("nothing failed").len(), 4);
    assert_eq!(differences().await?, Vec::<String>::new());

    Ok(())
}

#[laravel::test]
async fn digitalocean_tells_what_its_zone_hands_on(_app: Application) -> laravel::Result<()> {
    let digitalocean = digitalocean_zone();
    digitalocean.lock().expect("nothing failed").push(json!(
        { "id": 5, "type": "NS", "name": "edge", "data": "ns1.example.net.", "ttl": 1800 }
    ));
    let _http = providers(&cloudflare_zone(), &digitalocean);
    link(&[Source::Digitalocean]).await?;
    sync_accounts().await?;

    let account = LinkedAccount::query().first_or_fail().await?;
    let handed_on: Vec<_> = account
        .observation
        .domains
        .iter()
        .map(|domain| (domain.name.as_str(), domain.delegated.clone()))
        .collect();
    assert_eq!(
        handed_on,
        [("k8s.example.com", vec!["edge.k8s.example.com".to_owned()])]
    );

    Ok(())
}

#[test]
fn hostnames_are_in_the_closest_zone() {
    let hosted = ["example.com", "k8s.example.com", "example.co.id"].map(|name| zones::Zone { name, delegated: &[] });

    for (hostname, zone) in [
        ("example.com", Some("example.com")),
        ("www.example.com", Some("example.com")),
        ("k8s.example.com", Some("k8s.example.com")),
        ("api.k8s.example.com", Some("k8s.example.com")),
        ("*.k8s.example.com", Some("k8s.example.com")),
        ("*.example.com", Some("example.com")),
        ("API.K8s.Example.COM", Some("k8s.example.com")),
        ("api.k8s.example.com.", Some("k8s.example.com")),
        ("notk8s.example.com", Some("example.com")),
        ("notexample.com", None),
        ("www.notexample.com", None),
        ("app.example.co.id", Some("example.co.id")),
        ("co.id", None),
        ("example.org", None),
    ] {
        assert_eq!(zone_of(hostname, hosted), zone, "{hostname}");
        assert_eq!(zone_of(hostname, hosted.into_iter().rev()), zone, "{hostname}");
    }
}

#[test]
fn a_name_that_the_closest_zone_hands_on_is_in_none_of_them() {
    let handed_on = ["k8s.example.com".to_owned()];
    let example = zones::Zone {
        name: "example.com",
        delegated: &handed_on,
    };
    let inside = zones::Zone {
        name: "app.k8s.example.com",
        delegated: &[],
    };

    for (hostname, zone) in [
        ("example.com", Some("example.com")),
        ("www.example.com.", Some("example.com")),
        ("notk8s.example.com", Some("example.com")),
        ("k8s.example.com", None),
        ("api.k8s.example.com", None),
        ("*.k8s.example.com", None),
        ("API.K8s.Example.COM.", None),
        // A zone inside the part that was handed on is closer...
        ("app.k8s.example.com", Some("app.k8s.example.com")),
        ("*.app.k8s.example.com", Some("app.k8s.example.com")),
    ] {
        assert_eq!(zone_of(hostname, [example, inside]), zone, "{hostname}");
        assert_eq!(zone_of(hostname, [inside, example]), zone, "{hostname}");
    }

    let handed = zones::Zone {
        name: "k8s.example.com",
        delegated: &[],
    };
    assert_eq!(
        zone_of("api.k8s.example.com", [example, handed]),
        Some("k8s.example.com")
    );
}
