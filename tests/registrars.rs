use std::sync::{Arc, Mutex};

use app::actions::{refresh_inventory, sync_accounts};
use app::graph::{DifferenceKind, Graph, ProblemCode};
use app::models::{Change, DnsRecord, Domain, LinkedAccount, Source, Subdomain, SyncFailure, User, ZoneEdit};
use app::sources::{Access, Observation, ObservedDomain, ZoneRecord, observe};
use laravel::crypt;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::{create, update};
use laravel::str;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::Value;
use url::Url;

/// The records of example.com, the way that a provider writes them.
type Records = Arc<Mutex<Vec<Value>>>;

/// An address that no provider takes, and a record that none lets go of.
const UNACCEPTABLE: &str = "192.0.2.66";
const LOCKED: &str = "locked";

fn records(records: Value) -> Records {
    Arc::new(Mutex::new(records.as_array().cloned().unwrap_or_default()))
}

fn access(source: Source, token: &str) -> Access {
    Access {
        source,
        token: token.to_owned(),
        address: None,
        fingerprint: None,
    }
}

async fn link(app: &Application, user: &User, source: &str, token: &str) -> TestResponse {
    app.post("/linked-accounts")
        .json(json!({ "source": source, "name": "Registrar", "token": token }))
        .acting_as(user)
        .await
}

async fn recorded(hostname: &str, record_type: &str, target: &str) -> laravel::Result<DnsRecord> {
    let subdomain = create!(Subdomain::factory() { hostname }).await?;

    create!(DnsRecord {
        subdomain: &subdomain,
        record_type,
        target
    })
    .await
}

fn input(subdomain_id: u64, record_type: &str, target: &str) -> Value {
    json!({
        "subdomain_id": subdomain_id,
        "record_type": record_type,
        "target": target,
        "proxied": null,
        "publish": true,
        "details": { "lifecycle": "active", "tags": null, "notes": null, "not_applicable": [], "links": [] },
    })
}

/// Removes records from the DNS of example.com, and then takes that back.
async fn remove_and_undo(app: &Application, user: &User, gone: &[ZoneRecord]) -> laravel::Result<()> {
    let domain = Domain::query()
        .filter(Domain::name.eq("example.com"))
        .first_or_fail()
        .await?;
    let keys: Vec<_> = gone.iter().map(ZoneRecord::key).collect();

    app.post("/zone-edits")
        .json(json!({ "domain_id": domain.id, "fixes": [], "remove": keys }))
        .acting_as(user)
        .await
        .assert_redirect()
        .assert_valid(&[]);
    let edit = ZoneEdit::query().first_or_fail().await?;
    app.post(format!("/zone-edits/{}/reversal", edit.id))
        .acting_as(user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    Ok(())
}

/// The bodies of everything that was sent somewhere, in the order of the texts in them.
fn sent(http: &HttpFake, method: &str, path: &str) -> Vec<Value> {
    let mut sent: Vec<Value> = http
        .recorded()
        .iter()
        .filter(|(request, _)| request.method() == method && request.url().ends_with(path))
        .map(|(request, _)| request.data())
        .collect();
    sent.sort_by_key(Value::to_string);

    sent
}

fn found<'a>(observation: &'a Observation, name: &str) -> &'a ObservedDomain {
    let mut domains = observation.domains.iter();

    domains
        .find(|domain| domain.name == name)
        .expect("the domain is listed")
}

fn targets(domain: &ObservedDomain) -> Vec<String> {
    let records = domain.records.iter().flatten();

    records
        .map(|record| format!("{} {} {}", record.hostname, record.record_type, record.target))
        .collect()
}

/// Porkbun hosts example.com, while example.net has its DNS elsewhere.
fn porkbun(records: &Records) -> HttpFake {
    let records = records.clone();

    client::fake()
        .with(
            "porkbun.com/api/json/v3/domain/listAll*",
            json!({ "status": "SUCCESS", "domains": [
                { "domain": "example.com", "status": "ACTIVE", "expireDate": "2027-01-15 10:00:00", "apiAccess": 1 },
                { "domain": "example.net", "status": "ACTIVE", "expireDate": "2027-02-15 10:00:00", "apiAccess": 1 },
            ] }),
        )
        .with(
            "porkbun.com/api/json/v3/domain/getNs/example.com",
            json!({ "status": "SUCCESS", "ns": ["curitiba.ns.porkbun.com", "salvador.ns.porkbun.com"] }),
        )
        .with(
            "porkbun.com/api/json/v3/domain/getNs/example.net",
            json!({ "status": "SUCCESS", "ns": ["ns1.example.org"] }),
        )
        .with("porkbun.com/api/json/v3/dns/*", move |request: &Request| {
            let mut records = records.lock().expect("nothing failed");
            let asked: Vec<_> = request
                .url()
                .split("/dns/")
                .last()
                .unwrap_or_default()
                .split('/')
                .collect();
            let data = request.data();

            match asked[..] {
                ["retrieve", _] => client::response().json(json!({ "status": "SUCCESS", "records": *records })),
                ["delete", _, LOCKED] => client::response()
                    .status(400)
                    .json(json!({ "status": "ERROR", "message": "Not today." })),
                ["delete", _, id] => {
                    records.retain(|record| record["id"] != id);
                    client::response().json(json!({ "status": "SUCCESS" }))
                }
                _ if data["content"] == UNACCEPTABLE => client::response()
                    .status(400)
                    .json(json!({ "status": "ERROR", "message": "Not today." })),
                _ => {
                    let label = data["name"].as_str().unwrap_or_default();
                    let id = str::uuid();
                    records.push(json!({
                        "id": id,
                        "name": format!("{label}.example.com").trim_start_matches('.'),
                        "type": data["type"],
                        "content": data["content"],
                        "ttl": "600",
                        "prio": data["prio"].as_u64().map(|priority| priority.to_string()),
                    }));
                    client::response().json(json!({ "status": "SUCCESS", "id": id }))
                }
            }
        })
        .with("cloudflare-dns.com/dns-query*", json!({ "Status": 3 }))
}

fn at_porkbun(id: &str, name: &str, record_type: &str, content: &str, priority: Option<&str>) -> Value {
    json!({ "id": id, "name": name, "type": record_type, "content": content, "ttl": "600", "prio": priority })
}

#[laravel::test]
async fn porkbun_tells_about_every_domain(_app: Application) -> laravel::Result<()> {
    let closed: Vec<_> = (0..1000)
        .map(|number| json!({ "domain": format!("closed-{number}.com"), "expireDate": null, "apiAccess": 0 }))
        .collect();
    let http = client::fake()
        .with(
            "*/domain/listAll?start=0",
            json!({ "status": "SUCCESS", "domains": closed }),
        )
        .with(
            "*/domain/listAll?start=1000",
            json!({ "status": "SUCCESS", "domains": [
                {
                    "domain": "example.com", "expireDate": "2027-01-15 10:00:00", "apiAccess": 1, "notLocal": 0,
                    "autoRenew": 1,
                },
                { "domain": "example.net", "expireDate": "2027-02-15 10:00:00", "apiAccess": "1", "notLocal": 0 },
                { "domain": "example.org", "expireDate": null, "apiAccess": 1, "notLocal": 1, "autoRenew": 0 },
            ] }),
        )
        .with(
            "*/domain/getNs/example.com",
            json!({ "ns": ["Curitiba.ns.porkbun.com"] }),
        )
        .with("*/domain/getNs/example.*", json!({ "ns": ["ns1.example.edu"] }))
        .with(
            "*/dns/retrieve/example.com",
            json!({ "status": "SUCCESS", "records": [
                at_porkbun("1", "example.com", "ALIAS", "pages.example.org", None),
                at_porkbun("2", "www.example.com", "A", "192.0.2.10", None),
                at_porkbun("3", "example.com", "MX", "mail.example.com", Some("10")),
                at_porkbun("4", "_dmarc.example.com", "TXT", "v=DMARC1; p=none", None),
            ] }),
        );

    let observation = observe(&access(Source::Porkbun, "pk1_key:sk1_secret"))
        .await
        .expect("it answers");

    assert_eq!(observation.domains.len(), 1003);
    let domain = found(&observation, "example.com");
    assert_eq!(domain.expires_on, Some("2027-01-15".parse()?));
    assert_eq!(domain.auto_renew, Some(true));
    assert_eq!(domain.nameservers, ["curitiba.ns.porkbun.com"]);
    assert_eq!(
        targets(domain),
        ["example.com CNAME pages.example.org", "www.example.com A 192.0.2.10"]
    );
    let elsewhere = found(&observation, "example.net");
    assert_eq!((elsewhere.is_registered, &elsewhere.records), (true, &None));
    let hosted = found(&observation, "example.org");
    assert_eq!((hosted.is_registered, hosted.auto_renew), (false, None));
    http.assert_sent(|request| {
        request.header("x-api-key") == Some("pk1_key") && request.header("x-secret-api-key") == Some("sk1_secret")
    });

    Ok(())
}

#[laravel::test]
async fn single_records_are_changed_at_porkbun(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let live = records(json!([
        at_porkbun("1", "www.example.com", "A", "192.0.2.9", None),
        at_porkbun("2", "www.example.com", "A", "192.0.2.10", None),
    ]));
    let changed = recorded("www.example.com", "A", "192.0.2.10").await?;
    let elsewhere = recorded("www.example.net", "A", "192.0.2.10").await?;
    let http = porkbun(&live);
    link(&app, &user, "porkbun", "pk1_key:sk1_secret")
        .await
        .assert_valid(&[]);

    // What Porkbun can't know about a domain with its DNS elsewhere isn't gone...
    let differences = Graph::load().await?.compare().differences;
    assert!(
        differences
            .iter()
            .all(|difference| difference.kind != DifferenceKind::Gone),
        "{differences:?}"
    );

    for (hostname, record_type, target) in [
        ("new.example.com", "A", "192.0.2.11"),
        ("example.com", "CNAME", "a.example.org"),
    ] {
        let subdomain = create!(Subdomain::factory() { hostname }).await?;
        app.post("/dns-records")
            .json(input(subdomain.id, record_type, target))
            .acting_as(&user)
            .await
            .assert_redirect()
            .assert_valid(&[]);
    }
    let create = "/dns/create/example.com";
    assert_eq!(
        sent(&http, "POST", create),
        [
            json!({ "name": "", "type": "ALIAS", "content": "a.example.org" }),
            json!({ "name": "new", "type": "A", "content": "192.0.2.11" }),
        ]
    );

    // Its neighbour with the same name and type stays...
    let change = async |record: &DnsRecord, target: &str| {
        app.put(format!("/dns-records/{}", record.id))
            .json(input(record.subdomain_id, "A", target))
            .acting_as(&user)
            .await
    };
    change(&changed, "192.0.2.20").await.assert_valid(&[]);
    http.assert_sent(|request| request.url().ends_with("/dns/delete/example.com/2"));
    http.assert_not_sent(|request| request.url().ends_with("/dns/delete/example.com/1"));
    assert!(sent(&http, "POST", create).contains(&json!({
        "name": "www", "type": "A", "content": "192.0.2.20", "ttl": 600,
    })));

    // The old address comes back when the new one isn't accepted...
    change(&changed, UNACCEPTABLE)
        .await
        .assert_invalid_messages(&[("publish", "Not today.")]);
    change(&elsewhere, "192.0.2.20").await.assert_invalid(&["publish"]);
    let addresses = || -> Vec<Value> {
        let live = live.lock().expect("nothing failed");
        let of_www = live.iter().filter(|record| record["name"] == "www.example.com");

        of_www.map(|record| record["content"].clone()).collect()
    };
    assert_eq!(addresses(), ["192.0.2.9", "192.0.2.20"]);

    app.delete(format!("/dns-records/{}?publish=1", changed.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_eq!(addresses(), ["192.0.2.9"]);

    Ok(())
}

#[laravel::test]
async fn every_kind_of_record_can_come_back_at_porkbun(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let live = records(json!([
        { "id": "1", "name": "example.com", "type": "MX", "content": "mail.example.com", "ttl": 300, "prio": 10 },
        at_porkbun("2", "_sip._tcp.example.com", "SRV", "5 5060 sip.example.com", Some("1")),
        at_porkbun("3", "example.com", "CAA", "0 issue \"letsencrypt.org\"", None),
        at_porkbun("4", "example.com", "TXT", "v=spf1 mx -all", None),
        at_porkbun("5", "example.com", "TXT", "verification=abc", None),
    ]));
    let http = porkbun(&live);
    link(&app, &user, "porkbun", "pk1_key:sk1_secret")
        .await
        .assert_valid(&[]);

    remove_and_undo(
        &app,
        &user,
        &[
            ZoneRecord::new("example.com", "MX", "10 mail.example.com"),
            ZoneRecord::new("_sip._tcp.example.com", "SRV", "1 5 5060 sip.example.com"),
            ZoneRecord::new("example.com", "CAA", "0 issue letsencrypt.org"),
            ZoneRecord::new("example.com", "TXT", "verification=abc"),
        ],
    )
    .await?;

    assert_eq!(
        sent(&http, "POST", "/dns/create/example.com"),
        [
            json!({ "name": "", "type": "CAA", "content": "0 issue \"letsencrypt.org\"", "ttl": 600 }),
            // Nothing is remembered shorter than this there...
            json!({ "name": "", "type": "MX", "content": "mail.example.com", "prio": 10, "ttl": 600 }),
            json!({ "name": "", "type": "TXT", "content": "verification=abc", "ttl": 600 }),
            json!({ "name": "_sip._tcp", "type": "SRV", "content": "5 5060 sip.example.com", "prio": 1, "ttl": 600 }),
        ]
    );
    http.assert_not_sent(|request| request.url().ends_with("/dns/delete/example.com/4"));
    assert_eq!(live.lock().expect("nothing failed").len(), 5);

    Ok(())
}

#[laravel::test]
async fn records_are_not_removed_halfway(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let live = records(json!([
        at_porkbun("1", "example.com", "TXT", "verification=abc", None),
        at_porkbun(LOCKED, "example.com", "TXT", "verification=def", None),
    ]));
    let _http = porkbun(&live);
    link(&app, &user, "porkbun", "pk1_key:sk1_secret")
        .await
        .assert_valid(&[]);
    let domain = Domain::query()
        .filter(Domain::name.eq("example.com"))
        .first_or_fail()
        .await?;
    let keys = ["verification=abc", "verification=def"].map(|text| ZoneRecord::new("example.com", "TXT", text).key());

    app.post("/zone-edits")
        .json(json!({ "domain_id": domain.id, "fixes": [], "remove": keys }))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("publish", "Not today.")]);

    assert_eq!(ZoneEdit::query().count().await?, 0);
    let live = live.lock().expect("nothing failed");
    let mut texts: Vec<_> = live.iter().map(|record| record["content"].as_str()).collect();
    texts.sort_unstable();
    assert_eq!(texts, [Some("verification=abc"), Some("verification=def")]);

    Ok(())
}

/// GoDaddy hosts example.com, and lists two things at a time.
fn godaddy(records: &Records) -> HttpFake {
    let records = records.clone();

    client::fake()
        .with("godaddy.com/v3/domains/domain-names*", |request: &Request| {
            if request.url().contains("pageToken=second") {
                return json!({
                    "items": [{
                        "domain": "example.net", "status": "ACTIVE", "expiresAt": "2027-08-01T00:00:00Z",
                        "nameServers": ["ns1.example.org"],
                    }],
                    "links": [{ "rel": "self", "href": request.url() }],
                });
            }

            json!({
                "items": [{
                    "domain": "EXAMPLE.COM", "status": "ACTIVE", "expiresAt": "2027-06-12T10:02:10Z",
                    "nameServers": ["ns01.domaincontrol.com", "ns02.domaincontrol.com"],
                }],
                "links": [{
                    "rel": "next",
                    "href": "https://api.godaddy.com/v3/domains/domain-names?pageSize=100&pageToken=second",
                }],
            })
        })
        .with(
            "godaddy.com/v3/domains/zones/example.com/dns-records*",
            move |request: &Request| {
                let mut records = records.lock().expect("nothing failed");
                let url = Url::parse(request.url()).expect("the address is valid");

                match request.method().as_str() {
                    "GET" => {
                        let page = url.query_pairs().find(|(name, _)| name == "page");
                        let page: usize = page.and_then(|(_, page)| page.parse().ok()).unwrap_or(1);
                        let next = format!("{}?pageSize=2&page={}", url.path(), page + 1);
                        let is_last = page * 2 >= records.len();
                        let links = if is_last {
                            json!([])
                        } else {
                            json!([{ "rel": "next", "href": next }])
                        };
                        let items: Vec<_> = records.iter().skip((page - 1) * 2).take(2).collect();

                        client::response().json(json!({ "items": items, "links": links }))
                    }
                    "DELETE" => {
                        let id = url.path().rsplit('/').next().unwrap_or_default();
                        records.retain(|record| record["recordId"] != id);
                        client::response().status(204)
                    }
                    _ if request.data()["data"] == UNACCEPTABLE => client::response()
                        .status(422)
                        .json(json!({ "name": "INVALID", "message": "Not today." })),
                    _ => {
                        let mut record = request.data();
                        record["recordId"] = json!(str::uuid());
                        records.push(record.clone());
                        client::response().status(201).json(record)
                    }
                }
            },
        )
        .with("cloudflare-dns.com/dns-query*", json!({ "Status": 3 }))
}

fn at_godaddy(id: &str, name: &str, record_type: &str, data: &str) -> Value {
    json!({ "recordId": id, "name": name, "type": record_type, "data": data, "ttl": 3600 })
}

#[laravel::test]
async fn godaddy_tells_about_every_domain(_app: Application) -> laravel::Result<()> {
    let live = records(json!([
        at_godaddy("rec_1", "@", "NS", "ns01.domaincontrol.com"),
        at_godaddy("rec_2", "@", "SOA", "ns01.domaincontrol.com"),
        at_godaddy("rec_3", "@", "A", "192.0.2.10"),
        at_godaddy("rec_4", "www", "CNAME", "@"),
        at_godaddy("rec_5", "shop", "CNAME", "shops.example.org."),
    ]));
    let http = godaddy(&live);

    let observation = observe(&access(Source::Godaddy, "pat-token"))
        .await
        .expect("it answers");

    let domain = found(&observation, "example.com");
    assert_eq!(domain.expires_on, Some("2027-06-12".parse()?));
    assert_eq!(domain.auto_renew, None);
    assert_eq!(domain.nameservers, ["ns01.domaincontrol.com", "ns02.domaincontrol.com"]);
    assert_eq!(
        targets(domain),
        [
            "example.com A 192.0.2.10",
            "www.example.com CNAME example.com",
            "shop.example.com CNAME shops.example.org",
        ]
    );
    let elsewhere = found(&observation, "example.net");
    assert_eq!((elsewhere.is_registered, &elsewhere.records), (true, &None));
    assert_eq!(observation.domains.len(), 2);
    http.assert_sent(|request| request.header("authorization") == Some("Bearer pat-token"));

    Ok(())
}

#[laravel::test]
async fn single_records_are_changed_at_godaddy(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let live = records(json!([
        at_godaddy("rec_1", "www", "A", "192.0.2.8"),
        at_godaddy("rec_2", "www", "A", "192.0.2.9"),
        at_godaddy("rec_3", "www", "A", "192.0.2.10"),
    ]));
    let changed = recorded("www.example.com", "A", "192.0.2.10").await?;
    let http = godaddy(&live);
    link(&app, &user, "godaddy", "pat-token").await.assert_valid(&[]);
    let addresses = || -> Vec<Value> {
        let live = live.lock().expect("nothing failed");

        live.iter().map(|record| record["data"].clone()).collect()
    };

    let subdomain = create!(Subdomain::factory() {
        hostname: "new.example.com"
    })
    .await?;
    app.post("/dns-records")
        .json(input(subdomain.id, "CNAME", "a.example.org"))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);
    let change = async |target: &str| {
        app.put(format!("/dns-records/{}", changed.id))
            .json(input(changed.subdomain_id, "A", target))
            .acting_as(&user)
            .await
    };
    change("192.0.2.20").await.assert_valid(&[]);

    assert_eq!(
        sent(&http, "POST", "/zones/example.com/dns-records"),
        [
            json!({ "name": "new", "type": "CNAME", "data": "a.example.org", "ttl": 3600 }),
            json!({ "name": "www", "type": "A", "data": "192.0.2.20", "ttl": 3600 }),
        ]
    );
    // Only the one with that address was replaced, and never all with the same name...
    assert_eq!(addresses(), ["192.0.2.8", "192.0.2.9", "a.example.org", "192.0.2.20"]);
    http.assert_not_sent(|request| request.method() == "PUT" || request.method() == "PATCH");

    change(UNACCEPTABLE)
        .await
        .assert_invalid_messages(&[("publish", "Not today.")]);
    assert_eq!(addresses(), ["192.0.2.8", "192.0.2.9", "a.example.org", "192.0.2.20"]);

    app.delete(format!("/dns-records/{}?publish=1", changed.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_eq!(addresses(), ["192.0.2.8", "192.0.2.9", "a.example.org"]);

    Ok(())
}

#[laravel::test]
async fn every_kind_of_record_can_come_back_at_godaddy(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let live = records(json!([
        { "recordId": "rec_1", "name": "@", "type": "MX", "data": "mail.example.com", "ttl": 3600, "priority": 10 },
        {
            "recordId": "rec_2", "name": "@", "type": "SRV", "data": "sip.example.com", "ttl": 3600,
            "service": "_sip", "protocol": "_tcp", "priority": 1, "weight": 5, "port": 5060,
        },
        {
            "recordId": "rec_3", "name": "@", "type": "CAA", "data": "letsencrypt.org", "ttl": 3600,
            "flag": 0, "tag": "issue",
        },
        at_godaddy("rec_4", "@", "TXT", "v=spf1 mx -all"),
        at_godaddy("rec_5", "note", "TXT", "This ends with a dot."),
    ]));
    let http = godaddy(&live);
    link(&app, &user, "godaddy", "pat-token").await.assert_valid(&[]);

    remove_and_undo(
        &app,
        &user,
        &[
            ZoneRecord::new("example.com", "MX", "10 mail.example.com"),
            ZoneRecord::new("_sip._tcp.example.com", "SRV", "1 5 5060 sip.example.com"),
            ZoneRecord::new("example.com", "CAA", "0 issue letsencrypt.org"),
            ZoneRecord::new("note.example.com", "TXT", "This ends with a dot."),
        ],
    )
    .await?;

    let mut created = sent(&http, "POST", "/zones/example.com/dns-records");
    created.sort_by_key(|record| record["type"].to_string());
    assert_eq!(
        created,
        [
            json!({ "name": "@", "type": "CAA", "data": "letsencrypt.org", "flag": 0, "tag": "issue", "ttl": 3600 }),
            json!({ "name": "@", "type": "MX", "data": "mail.example.com", "priority": 10, "ttl": 3600 }),
            json!({
                "name": "@", "type": "SRV", "data": "sip.example.com", "service": "_sip", "protocol": "_tcp",
                "priority": 1, "weight": 5, "port": 5060, "ttl": 3600,
            }),
            json!({ "name": "note", "type": "TXT", "data": "This ends with a dot.", "ttl": 3600 }),
        ]
    );
    http.assert_not_sent(|request| request.method() == "DELETE" && request.url().ends_with("/rec_4"));

    Ok(())
}

/// Namecheap hosts example.com, while example.co.uk has its DNS elsewhere.
fn namecheap() -> HttpFake {
    let answer = |body: &str| {
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
            <ApiResponse Status="OK" xmlns="http://api.namecheap.com/xml.response"><Errors />
            <CommandResponse>{body}</CommandResponse></ApiResponse>"#
        )
    };

    client::fake()
        .with("api.namecheap.com/xml.response*", move |request: &Request| {
            let url = Url::parse(request.url()).expect("the address is valid");
            let asked = |name: &str| {
                let mut pairs = url.query_pairs();
                pairs.find(|(other, _)| other == name).map(|(_, value)| value.into_owned())
            };

            let body = match asked("Command").unwrap_or_default().as_str() {
                "namecheap.domains.getList" if asked("Page").as_deref() == Some("1") => answer(
                    r#"<DomainGetListResult>
                        <Domain ID="1" Name="example.com" Created="02/15/2020" Expires="02/15/2027" IsOurDNS="true" />
                    </DomainGetListResult><Paging><TotalItems>2</TotalItems></Paging>"#,
                ),
                "namecheap.domains.getList" => answer(
                    r#"<DomainGetListResult>
                        <Domain ID="2" Name="example.co.uk" Expires="11/03/2026" IsOurDNS="false" />
                    </DomainGetListResult><Paging><TotalItems>2</TotalItems></Paging>"#,
                ),
                "namecheap.domains.dns.getList" => answer(
                    "<DomainDNSGetListResult><Nameserver>ns1.example.org</Nameserver></DomainDNSGetListResult>",
                ),
                _ => answer(
                    r#"<DomainDNSGetHostsResult Domain="example.com" IsUsingOurDNS="true">
                        <host HostId="1" Name="@" Type="A" Address="192.0.2.10" MXPref="10" TTL="1800" IsActive="true" />
                        <host HostId="2" Name="www" Type="CNAME" Address="example.com." TTL="1800" IsActive="true" />
                        <host HostId="3" Name="old" Type="A" Address="192.0.2.9" TTL="1800" IsActive="false" />
                        <host HostId="4" Name="blog" Type="URL301" Address="https://example.org" TTL="1800" />
                    </DomainDNSGetHostsResult>"#,
                ),
            };

            client::response().header("content-type", "text/xml").body(body)
        })
        .with("cloudflare-dns.com/dns-query*", json!({ "Status": 3 }))
}

#[laravel::test]
async fn namecheap_tells_about_every_domain(_app: Application) -> laravel::Result<()> {
    let http = namecheap();

    let observation = observe(&access(Source::Namecheap, "someone:key:203.0.113.5"))
        .await
        .expect("it answers");

    let domain = found(&observation, "example.com");
    assert_eq!(domain.expires_on, Some("2027-02-15".parse()?));
    assert_eq!(
        targets(domain),
        ["example.com A 192.0.2.10", "www.example.com CNAME example.com"]
    );
    let elsewhere = found(&observation, "example.co.uk");
    assert_eq!(elsewhere.nameservers, ["ns1.example.org"]);
    assert_eq!((elsewhere.is_registered, &elsewhere.records), (true, &None));
    http.assert_sent(|request| {
        let url = request.url();

        [
            "ApiUser=someone",
            "ApiKey=key",
            "ClientIp=203.0.113.5",
            "SLD=example",
            "TLD=co.uk",
        ]
        .iter()
        .all(|part| url.contains(part))
    });

    Ok(())
}

#[laravel::test]
async fn records_are_only_changed_at_namecheap_itself(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let record = recorded("example.com", "A", "192.0.2.10").await?;
    let http = namecheap();
    link(&app, &user, "namecheap", "someone:key:203.0.113.5")
        .await
        .assert_valid(&[]);

    app.put(format!("/dns-records/{}", record.id))
        .json(input(record.subdomain_id, "A", "192.0.2.20"))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("publish", "SRV")]);

    assert_eq!(DnsRecord::find_or_fail(record.id).await?.target, "192.0.2.10");
    http.assert_not_sent(|request| request.url().contains("setHosts") || request.method() != "GET");

    Ok(())
}

#[laravel::test]
async fn namecheap_says_which_address_it_does_not_let_in(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _http = client::fake().with(
        "api.namecheap.com/*",
        client::response().body(
            r#"<ApiResponse Status="ERROR" xmlns="http://api.namecheap.com/xml.response">
            <Errors><Error Number="1011150">Invalid request IP: 203.0.113.5</Error></Errors></ApiResponse>"#,
        ),
    );

    link(&app, &user, "namecheap", "someone:key:203.0.113.5")
        .await
        .assert_invalid_messages(&[("token", "Invalid request IP: 203.0.113.5")]);
    link(&app, &user, "namecheap", "someone:key")
        .await
        .assert_invalid(&["token"]);
    assert_eq!(LinkedAccount::query().count().await?, 0);

    // An address can also change later...
    let mut account = create!(LinkedAccount::factory() {
        source: Source::Namecheap
    })
    .await?;
    update!(account {
        token: laravel::crypt::encrypt_string("someone:key:203.0.113.5")?
    })
    .await?;
    sync_accounts().await?;
    let account = LinkedAccount::query().first_or_fail().await?;
    assert_eq!(account.failure, Some(SyncFailure::Unauthorized));

    Ok(())
}

/// Whether a registrar says that example.com renews by itself. It says that example.net doesn't, and nothing
/// about example.org.
type Renews = Arc<Mutex<bool>>;

fn renews() -> Renews {
    Arc::new(Mutex::new(true))
}

async fn auto_renewals() -> laravel::Result<Vec<(String, Option<bool>)>> {
    let graph = Graph::load().await?;
    let domains = Domain::query().order_by(Domain::name).get().await?;

    Ok(domains
        .iter()
        .map(|domain| {
            let renewal = graph.domain_subscription(domain);
            (domain.name.clone(), renewal.and_then(|renewal| renewal.auto_renew))
        })
        .collect())
}

async fn is_warned(domain: &str) -> laravel::Result<bool> {
    let graph = Graph::load().await?;
    let label = format!("Domain {domain}");
    let about_renewing = [ProblemCode::SubscriptionExpiry, ProblemCode::SubscriptionAutoRenew];

    Ok(graph
        .problems(&graph.paths())
        .iter()
        .any(|problem| about_renewing.contains(&problem.code) && problem.label == label))
}

/// Syncs a registrar every hour, and expects the renewal of a domain to be warned about only when the
/// registrar says that it doesn't renew by itself, or nobody knows.
async fn renewals_follow_the_registrar(
    app: &Application,
    source: Source,
    token: &str,
    renews: &Renews,
) -> laravel::Result<()> {
    app.travel_to("2026-12-24T03:00:00Z".parse::<Timestamp>()?);
    let token = crypt::encrypt_string(token)?;
    create!(LinkedAccount::factory() { source, name: "Registrar", token }).await?;

    refresh_inventory().await?;

    let owned = |name: &str, auto_renew| (name.to_owned(), auto_renew);
    assert_eq!(
        auto_renewals().await?,
        [
            owned("example.com", Some(true)),
            owned("example.net", Some(false)),
            owned("example.org", None)
        ]
    );
    assert!(!is_warned("example.com").await?);
    assert!(is_warned("example.net").await?);

    // Another sync finds nothing more to change...
    let changes = Change::query().count().await?;
    refresh_inventory().await?;
    assert_eq!(Change::query().count().await?, changes);
    let differences = Graph::load().await?.compare().differences;
    assert!(differences.is_empty(), "{differences:?}");

    // What someone recorded stays when the registrar doesn't tell...
    let graph = Graph::load().await?;
    let quiet = Domain::query()
        .filter(Domain::name.eq("example.org"))
        .first_or_fail()
        .await?;
    let mut renewal = graph
        .domain_subscription(&quiet)
        .expect("the domain has a subscription")
        .clone();
    update!(renewal { auto_renew: true }).await?;
    refresh_inventory().await?;
    assert!(!is_warned("example.org").await?);

    // And the warning comes back once someone turns it off there.
    *renews.lock().expect("nothing failed") = false;
    refresh_inventory().await?;
    assert_eq!(
        auto_renewals().await?,
        [
            owned("example.com", Some(false)),
            owned("example.net", Some(false)),
            owned("example.org", Some(true))
        ]
    );
    assert!(is_warned("example.com").await?);

    Ok(())
}

#[laravel::test]
async fn godaddy_says_which_domains_renew_by_themselves(app: Application) -> laravel::Result<()> {
    let renewing = renews();
    let renews = renewing.clone();
    let _http = client::fake()
        .with("godaddy.com/v3/domains/domain-names*", move |_: &Request| {
            let registered = |domain: &str| {
                json!({
                    "domain": domain, "status": "ACTIVE", "expiresAt": "2027-01-10T00:00:00Z",
                    "nameServers": ["ns1.example.edu"], "privacy": false,
                })
            };
            let mut items = ["example.com", "example.net", "example.org"].map(registered);
            items[0]["autoRenew"] = json!(*renews.lock().expect("nothing failed"));
            items[1]["autoRenew"] = json!(false);

            json!({ "items": items, "links": [] })
        })
        .with("cloudflare-dns.com/dns-query*", json!({ "Status": 3 }));

    renewals_follow_the_registrar(&app, Source::Godaddy, "pat-token", &renewing).await
}

#[laravel::test]
async fn porkbun_says_which_domains_renew_by_themselves(app: Application) -> laravel::Result<()> {
    let renewing = renews();
    let renews = renewing.clone();
    let _http = client::fake()
        .with("porkbun.com/api/json/v3/domain/listAll*", move |_: &Request| {
            // It used to write a flag that is on as text, and one that is off as a number...
            let on = if *renews.lock().expect("nothing failed") {
                json!("1")
            } else {
                json!(0)
            };

            json!({ "status": "SUCCESS", "domains": [
                { "domain": "example.com", "expireDate": "2027-01-10 10:00:00", "apiAccess": 0, "autoRenew": on },
                { "domain": "example.net", "expireDate": "2027-01-10 10:00:00", "apiAccess": 0, "autoRenew": 0 },
                { "domain": "example.org", "expireDate": "2027-01-10 10:00:00", "apiAccess": 0 },
            ] })
        })
        .with("cloudflare-dns.com/dns-query*", json!({ "Status": 3 }));

    renewals_follow_the_registrar(&app, Source::Porkbun, "pk1_key:sk1_secret", &renewing).await
}

#[laravel::test]
async fn namecheap_says_which_domains_renew_by_themselves(app: Application) -> laravel::Result<()> {
    let renewing = renews();
    let renews = renewing.clone();
    let _http = client::fake()
        .with("api.namecheap.com/xml.response*", move |request: &Request| {
            let body = if request.url().contains("namecheap.domains.getList") {
                let on = if *renews.lock().expect("nothing failed") {
                    "true"
                } else {
                    "false"
                };
                format!(
                    r#"<DomainGetListResult>
                        <Domain ID="1" Name="example.com" Expires="01/10/2027" AutoRenew="{on}" IsOurDNS="false" />
                        <Domain ID="2" Name="example.net" Expires="01/10/2027" AutoRenew="false" IsOurDNS="false" />
                        <Domain ID="3" Name="example.org" Expires="01/10/2027" IsOurDNS="false" />
                    </DomainGetListResult><Paging><TotalItems>3</TotalItems></Paging>"#
                )
            } else {
                "<DomainDNSGetListResult><Nameserver>ns1.example.edu</Nameserver></DomainDNSGetListResult>".to_owned()
            };

            client::response().header("content-type", "text/xml").body(format!(
                r#"<?xml version="1.0" encoding="utf-8"?>
                <ApiResponse Status="OK" xmlns="http://api.namecheap.com/xml.response"><Errors />
                <CommandResponse>{body}</CommandResponse></ApiResponse>"#
            ))
        })
        .with("cloudflare-dns.com/dns-query*", json!({ "Status": 3 }));

    renewals_follow_the_registrar(&app, Source::Namecheap, "someone:key:203.0.113.5", &renewing).await
}

#[laravel::test]
async fn what_was_synced_before_can_still_be_read(_app: Application) -> laravel::Result<()> {
    let synced: Observation = serde_json::from_value(json!({ "domains": [{
        "name": "example.com", "is_registered": true, "expires_on": "2027-01-15", "nameservers": [], "records": null,
    }] }))
    .expect("it can be read");

    assert_eq!(found(&synced, "example.com").auto_renew, None);

    Ok(())
}
