use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use app::actions::{apply_differences, sync_accounts};
use app::graph::{DifferenceKind, ExpiryBucket, Graph, ProblemCode};
use app::models::{
    ComputeNode, DnsRecord, Domain, Lifecycle, LinkedAccount, Source, Subdomain, Subscription, User, ZoneEdit,
};
use app::sources::ZoneRecord;
use laravel::crypt;
use laravel::http::client::{self, FakeResponse, HttpFake, Request};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::Value;
use url::Url;

/// What a provider has right now, as it says so itself.
type Items = Arc<Mutex<Vec<Value>>>;

/// A list with what fits on one page, the number of that page, and how many there are.
type Page = fn(&str, Value, usize, usize) -> Value;

/// The providers that give every record an ID mostly differ in these.
#[derive(Clone, Copy)]
struct Dialect {
    list: &'static str,
    id: &'static str,
    number: fn(u64) -> Value,
    page: Page,
    /// What becomes of a record that was sent there.
    stored: fn(&mut Value),
    refusal: fn(&str) -> Value,
}

const SPF: &str = "v=spf1 include:_spf.example.org ~all";

/// None of the providers takes this one.
const REFUSED_ADDRESS: &str = "192.0.2.66";

/// A key that is too long for one part of a TXT record.
fn long_key() -> String {
    format!("v=DKIM1; k=rsa; p={}", "A".repeat(300))
}

fn items(list: Value) -> Items {
    Arc::new(Mutex::new(list.as_array().cloned().unwrap_or_default()))
}

fn now(items: &Items) -> Vec<Value> {
    items.lock().expect("nothing failed").clone()
}

/// Gives one item at a time, so that every page has to be asked for.
fn page_of(request: &Request, items: &[Value], key: &str, page: Page) -> Value {
    let url = Url::parse(request.url()).expect("the address is valid");
    let asked = url
        .query_pairs()
        .find(|(name, _)| matches!(&**name, "page" | "cursor"))
        .map_or(1, |(_, page)| {
            page.trim_start_matches("cursor-").parse().expect("the page exists")
        });
    let item: Vec<_> = items.iter().skip(asked - 1).take(1).collect();

    page(key, json!(item), asked, items.len().max(1))
}

fn pages(items: &Items, key: &'static str, page: Page) -> impl Fn(&Request) -> Value + Send + Sync + 'static {
    let items = items.clone();

    move |request| page_of(request, &now(&items), key, page)
}

fn records(items: &Items, dialect: Dialect) -> impl Fn(&Request) -> FakeResponse + Send + Sync + 'static {
    static LAST_ID: AtomicU64 = AtomicU64::new(100);
    let items = items.clone();

    move |request| {
        let mut items = items.lock().expect("nothing failed");
        let last = request.url().rsplit('/').next().unwrap_or_default();
        let position = items
            .iter()
            .position(|item| item[dialect.id].to_string().trim_matches('"') == last);

        let answer = match (request.method().as_str(), position) {
            ("POST", _) if request.data().to_string().contains(REFUSED_ADDRESS) => {
                return client::response()
                    .status(400)
                    .json((dialect.refusal)("That address is taken."));
            }
            ("POST", _) => {
                let mut record = request.data();
                record[dialect.id] = (dialect.number)(LAST_ID.fetch_add(1, Ordering::Relaxed));
                (dialect.stored)(&mut record);
                items.push(record.clone());
                record
            }
            ("PUT", Some(position)) => {
                for (name, value) in request.data().as_object().into_iter().flatten() {
                    items[position][name] = value.clone();
                }
                items[position].clone()
            }
            ("DELETE", Some(position)) => items.remove(position),
            ("GET", None) => page_of(request, &items, dialect.list, dialect.page),
            _ => return client::response().status(404),
        };

        client::response().json(answer)
    }
}

/// Public DNS sends everyone who asks about example.com to this nameserver.
fn hosted_at(fake: HttpFake, nameserver: &'static str) -> HttpFake {
    fake.with("cloudflare-dns.com/dns-query*", move |request: &Request| {
        if request.url().contains("name=example.com&type=2") {
            json!({ "Status": 0, "Answer": [{ "type": 2, "data": nameserver }] })
        } else {
            json!({ "Status": 3 })
        }
    })
}

async fn link(source: Source, token: &str) -> laravel::Result<LinkedAccount> {
    let token = crypt::encrypt_string(token)?;
    let account = create!(LinkedAccount::factory() {
        source,
        name: source.name(),
        token
    })
    .await?;
    sync_accounts().await?;

    LinkedAccount::find_or_fail(account.id).await
}

/// What a provider says about its servers, with sizes in gigabytes.
fn servers(account: &LinkedAccount) -> Value {
    assert_eq!(account.failure, None);
    let gigabytes = |size: u64| size as f64 / 1024f64.powi(3);
    let servers = account.observation.servers.iter().map(|server| {
        let plan = account
            .observation
            .subscriptions
            .iter()
            .find(|plan| Some(&plan.reference) == server.subscription_ref.as_ref())
            .map(|plan| {
                assert!(plan.auto_renew && plan.expires_on.is_none());
                format!("{}: {} {}", plan.plan_name, plan.price.normalized(), plan.currency)
            });

        json!({
            "id": server.reference,
            "name": server.name,
            "is_running": server.specs.is_running,
            "cpus": server.specs.cpus,
            "memory": server.specs.memory.map(gigabytes),
            "disk": server.specs.disks.first().map(|disk| gigabytes(disk.size)),
            "system": server.specs.system,
            "addresses": server.specs.addresses,
            "public": server.address,
            "plan": plan,
        })
    });

    servers.collect()
}

async fn differences() -> laravel::Result<Vec<(DifferenceKind, String)>> {
    let differences = Graph::load().await?.compare().differences;

    Ok(differences
        .into_iter()
        .map(|difference| (difference.kind, difference.label))
        .collect())
}

async fn apply_all() -> laravel::Result<()> {
    let differences = Graph::load().await?.compare().differences;
    let keys: Vec<_> = differences.into_iter().map(|difference| difference.key).collect();
    apply_differences(&keys).await?;

    Ok(())
}

/// Adds everything to the inventory, and then cancels the first server at its provider.
async fn cancel_the_first(servers: &Items) -> laravel::Result<Vec<(DifferenceKind, String)>> {
    apply_all().await?;
    assert_eq!(differences().await?, []);

    servers.lock().expect("nothing failed").remove(0);
    sync_accounts().await?;

    differences().await
}

fn gone(label: &str) -> (DifferenceKind, String) {
    (DifferenceKind::Gone, label.to_owned())
}

/// Everything that the DNS of a domain says, without the IDs, which are new for a record that comes back.
fn contents(items: &Items, id: &str) -> Vec<BTreeMap<String, Value>> {
    let mut contents: Vec<_> = now(items)
        .iter()
        .filter_map(Value::as_object)
        .map(|item| {
            let fields = item.iter().filter(|(name, _)| *name != id);

            fields.map(|(name, value)| (name.clone(), value.clone())).collect()
        })
        .collect();
    contents.sort_by_key(|fields: &BTreeMap<_, _>| format!("{fields:?}"));

    contents
}

/// Goes through everything that can be done with the DNS of a domain, which is the same again afterwards.
async fn edit_records(
    app: &Application,
    source: Source,
    token: &str,
    items: &Items,
    id: &'static str,
) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let before = contents(items, id);
    app.post("/linked-accounts")
        .json(json!({ "source": source, "name": source.name(), "token": token }))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);
    assert_eq!(differences().await?, []);

    let input = |subdomain_id: u64, record_type: &str, target: &str| {
        json!({
            "subdomain_id": subdomain_id, "record_type": record_type, "target": target, "proxied": null,
            "publish": true, "details": { "lifecycle": "active" },
        })
    };
    let website = DnsRecord::query().first_or_fail().await?;
    assert_eq!((&*website.record_type, &*website.target), ("A", "192.0.2.10"));
    let lead_to = async |target: &str| {
        app.put(format!("/dns-records/{}", website.id))
            .json(input(website.subdomain_id, "A", target))
            .acting_as(&user)
            .await
    };
    lead_to("192.0.2.20").await.assert_valid(&[]);
    let changed = contents(items, id);
    assert_ne!(changed, before);

    // The old address is already gone by the time that the new one is refused, so it has to come back...
    lead_to(REFUSED_ADDRESS)
        .await
        .assert_invalid_messages(&[("publish", "That address is taken.")]);
    assert_eq!(contents(items, id), changed);
    lead_to("192.0.2.10").await.assert_valid(&[]);

    let subdomain = create!(Subdomain::factory() {
        hostname: "new.example.com"
    })
    .await?;
    app.post("/dns-records")
        .json(input(subdomain.id, "CNAME", "www.example.com"))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_eq!(contents(items, id).len(), before.len() + 1);
    let alias = DnsRecord::query()
        .filter(DnsRecord::subdomain_id.eq(subdomain.id))
        .first_or_fail()
        .await?;
    app.delete(format!("/dns-records/{}?publish=1", alias.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_eq!(contents(items, id), before);

    let long_key = long_key();
    let others = [
        ("example.com", "CAA", "0 issue letsencrypt.org"),
        ("example.com", "MX", "10 mail.example.org"),
        ("example.com", "TXT", SPF),
        ("s1._domainkey.example.com", "TXT", &long_key),
        ("_sip._tcp.example.com", "SRV", "5 10 5060 sip.example.org"),
    ];
    let keys = others.map(|(name, record_type, content)| ZoneRecord::new(name, record_type, content).key());
    app.post("/zone-edits")
        .json(json!({ "domain_id": Domain::query().first_or_fail().await?.id, "remove": keys }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_eq!(contents(items, id).len(), before.len() - others.len());

    let edit = ZoneEdit::query().first_or_fail().await?;
    app.post(format!("/zone-edits/{}/reversal", edit.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_eq!(contents(items, id), before);

    sync_accounts().await?;
    assert_eq!(differences().await?, []);

    Ok(())
}

fn was_added(http: &HttpFake, record: Value) {
    http.assert_sent(|request| request.method() == "POST" && request.data() == record);
}

const DIGITALOCEAN: Dialect = Dialect {
    list: "domain_records",
    id: "id",
    number: |number| json!(number),
    page: |key, items, page, pages| {
        let next = format!("https://api.digitalocean.com/v2/{key}?page={}&per_page=200", page + 1);

        json!({
            key: items,
            "links": if page < pages { json!({ "pages": { "next": next } }) } else { json!({}) },
            "meta": { "total": pages },
        })
    },
    stored: |record| record["data"] = json!(record["data"].as_str().unwrap_or_default().trim_end_matches('.')),
    refusal: |reason| json!({ "id": "unprocessable_entity", "message": reason }),
};

fn digitalocean(droplets: &Items, domains: Value, zone: &Items) -> HttpFake {
    let page = DIGITALOCEAN.page;
    let fake = client::fake()
        .with("api.digitalocean.com/v2/droplets?*", pages(droplets, "droplets", page))
        .with(
            "api.digitalocean.com/v2/domains?*",
            pages(&items(domains), "domains", page),
        )
        .with(
            "api.digitalocean.com/v2/domains/example.com/records*",
            records(zone, DIGITALOCEAN),
        )
        .with(
            "api.digitalocean.com/v2/domains/example.net/records*",
            json!({ "domain_records": [] }),
        );

    hosted_at(fake, "ns1.digitalocean.com.")
}

#[laravel::test]
async fn droplets_are_read_with_what_they_cost(_app: Application) -> laravel::Result<()> {
    let droplet = |id: u64, name: &str, status: &str, address: &str| {
        json!({
            "id": id, "name": name, "memory": 2048, "vcpus": 2, "disk": 50, "status": status,
            "image": { "id": 1, "name": "24.04 (LTS) x64", "distribution": "Ubuntu", "slug": "ubuntu-24-04-x64" },
            "size": { "slug": "s-2vcpu-2gb", "price_monthly": 18.0, "price_hourly": 0.02679 },
            "networks": {
                "v4": [
                    { "ip_address": "10.104.0.2", "netmask": "255.255.240.0", "type": "private" },
                    { "ip_address": address, "netmask": "255.255.240.0", "type": "public" },
                ],
                "v6": [],
            },
        })
    };
    let droplets = items(json!([
        droplet(1, "Web", "active", "192.0.2.30"),
        droplet(2, "worker", "off", "192.0.2.31"),
    ]));
    let http = digitalocean(&droplets, json!([]), &items(json!([])));
    let account = link(Source::Digitalocean, "dop_v1_token").await?;
    http.assert_sent(|request| request.has_header("authorization", "Bearer dop_v1_token"));

    let expected = |id: &str, name: &str, is_running: bool, address: &str| {
        json!({
            "id": id, "name": name, "is_running": is_running, "cpus": 2, "memory": 2.0, "disk": 50.0,
            "system": "Ubuntu 24.04 (LTS) x64", "addresses": ["10.104.0.2", address], "public": address,
            "plan": format!("s-2vcpu-2gb ({name}): 18 USD"),
        })
    };
    assert_eq!(
        servers(&account),
        json!([
            expected("1", "web", true, "192.0.2.30"),
            expected("2", "worker", false, "192.0.2.31"),
        ])
    );
    assert_eq!(
        cancel_the_first(&droplets).await?,
        [gone("web"), gone("s-2vcpu-2gb (web)")]
    );

    Ok(())
}

#[laravel::test]
async fn a_domain_at_digitalocean_can_be_changed(app: Application) -> laravel::Result<()> {
    let zone = items(json!([
        { "id": 1, "type": "SOA", "name": "@", "data": "1800", "ttl": 1800 },
        { "id": 2, "type": "NS", "name": "@", "data": "ns1.digitalocean.com", "ttl": 1800 },
        { "id": 3, "type": "A", "name": "www", "data": "192.0.2.10", "ttl": 60 },
        { "id": 4, "type": "MX", "name": "@", "data": "mail.example.org", "priority": 10, "ttl": 1800 },
        { "id": 5, "type": "TXT", "name": "@", "data": SPF, "ttl": 1800 },
        { "id": 6, "type": "TXT", "name": "s1._domainkey", "data": long_key(), "ttl": 1800 },
        { "id": 7, "type": "CAA", "name": "@", "data": "letsencrypt.org", "flags": 0, "tag": "issue", "ttl": 1800 },
        { "id": 8, "type": "SRV", "name": "_sip._tcp", "data": "sip.example.org", "priority": 5, "weight": 10,
            "port": 5060, "ttl": 1800 },
    ]));
    let http = digitalocean(
        &items(json!([])),
        json!([{ "name": "example.com", "ttl": 1800 }, { "name": "example.net", "ttl": 1800 }]),
        &zone,
    );
    edit_records(&app, Source::Digitalocean, "dop_v1_token", &zone, "id").await?;

    // The other domain has its DNS elsewhere, so it's of no use here...
    assert_eq!(Domain::query().count().await?, 2);
    http.assert_sent(|request| request.method() == "DELETE" && request.url().ends_with("/example.com/records/3"));
    let target = "www.example.com.";
    for record in [
        json!({ "type": "A", "name": "www", "data": "192.0.2.20", "ttl": 60 }),
        json!({ "type": "CNAME", "name": "new", "data": target }),
        json!({ "type": "MX", "name": "@", "data": "mail.example.org.", "priority": 10, "ttl": 1800 }),
        json!({ "type": "TXT", "name": "@", "data": SPF, "ttl": 1800 }),
        json!({ "type": "TXT", "name": "s1._domainkey", "data": long_key(), "ttl": 1800 }),
        // Without the dot, DigitalOcean refuses it...
        json!({ "type": "CAA", "name": "@", "data": "letsencrypt.org.", "flags": 0, "tag": "issue", "ttl": 1800 }),
        json!({ "type": "SRV", "name": "_sip._tcp", "data": "sip.example.org.", "priority": 5, "weight": 10,
            "port": 5060, "ttl": 1800 }),
    ] {
        was_added(&http, record);
    }

    Ok(())
}

const VULTR: Dialect = Dialect {
    list: "records",
    id: "id",
    number: |number| json!(format!("cb676a46-66fd-4dfb-b839-{number:012}")),
    page: |key, items, page, pages| {
        let next = if page < pages {
            format!("cursor-{}", page + 1)
        } else {
            String::new()
        };

        json!({ key: items, "meta": { "total": pages, "links": { "next": next, "prev": "" } } })
    },
    stored: |_| {},
    refusal: |reason| json!({ "error": reason, "status": 400 }),
};

fn vultr(instances: &Items, metals: Value, domains: Value, zone: &Items) -> HttpFake {
    let page = VULTR.page;
    let plans = json!([{ "id": "vc2-1c-1gb", "monthly_cost": 5 }, { "id": "vc2-2c-4gb", "monthly_cost": 20.5 }]);
    let fake = client::fake()
        .with("api.vultr.com/v2/instances?*", pages(instances, "instances", page))
        .with(
            "api.vultr.com/v2/bare-metals?*",
            pages(&items(metals), "bare_metals", page),
        )
        .with("api.vultr.com/v2/plans?*", pages(&items(plans), "plans", page))
        .with(
            "api.vultr.com/v2/plans-metal?*",
            pages(
                &items(json!([{ "id": "vbm-4c-32gb", "monthly_cost": 120 }])),
                "plans_metal",
                page,
            ),
        )
        .with("api.vultr.com/v2/domains?*", pages(&items(domains), "domains", page))
        .with("api.vultr.com/v2/domains/example.com/records*", records(zone, VULTR));

    hosted_at(fake, "ns1.vultr.com.")
}

#[laravel::test]
async fn servers_at_vultr_can_be_virtual_or_physical(_app: Application) -> laravel::Result<()> {
    let password = "v5{Fkvb#2ycPGwHs";
    let instances = items(json!([
        { "id": "i-1", "label": "web", "hostname": "guest", "os": "Debian 12 x64", "ram": 1024, "disk": 25,
            "vcpu_count": 1, "plan": "vc2-1c-1gb", "main_ip": "192.0.2.30", "internal_ip": "10.1.96.3",
            "status": "active", "power_status": "running", "default_password": password,
            "kvm": "https://my.vultr.com/subs/vps/novnc/api.php?data=secret" },
        { "id": "i-2", "label": "", "hostname": "worker", "os": "Debian 12 x64", "ram": 4096, "disk": 80,
            "vcpu_count": 2, "plan": "vc2-2c-4gb", "main_ip": "0.0.0.0", "internal_ip": "",
            "status": "active", "power_status": "stopped" },
    ]));
    let metals = json!([{
        "id": "m-1", "label": "database", "os": "Ubuntu 24.04 LTS x64", "ram": "32768 MB", "disk": "2x 240GB SSD",
        "cpu_count": 4, "plan": "vbm-4c-32gb", "main_ip": "192.0.2.40", "status": "active",
        "default_password": password,
    }]);
    let _http = vultr(&instances, metals, json!([]), &items(json!([])));
    let account = link(Source::Vultr, "token").await?;

    assert_eq!(
        servers(&account),
        json!([
            { "id": "i-1", "name": "web", "is_running": true, "cpus": 1, "memory": 1.0, "disk": 25.0,
                "system": "Debian 12 x64", "addresses": ["192.0.2.30", "10.1.96.3"], "public": "192.0.2.30",
                "plan": "vc2-1c-1gb (web): 5 USD" },
            { "id": "i-2", "name": "worker", "is_running": false, "cpus": 2, "memory": 4.0, "disk": 80.0,
                "system": "Debian 12 x64", "addresses": [], "public": null,
                "plan": "vc2-2c-4gb (worker): 20.5 USD" },
            { "id": "m-1", "name": "database", "is_running": true, "cpus": 4, "memory": 32.0, "disk": null,
                "system": "Ubuntu 24.04 LTS x64", "addresses": ["192.0.2.40"], "public": "192.0.2.40",
                "plan": "vbm-4c-32gb (database): 120 USD" },
        ])
    );
    let kept = serde_json::to_string(&account.observation).expect("it can be written");
    assert!(!kept.contains(password) && !kept.contains("novnc"));

    assert_eq!(
        cancel_the_first(&instances).await?,
        [gone("web"), gone("vc2-1c-1gb (web)")]
    );

    Ok(())
}

#[laravel::test]
async fn a_domain_at_vultr_can_be_changed(app: Application) -> laravel::Result<()> {
    let quoted = |text: &str| format!("\"{text}\"");
    let zone = items(json!([
        { "id": "1", "type": "NS", "name": "", "data": "ns1.vultr.com", "priority": -1, "ttl": 300 },
        { "id": "2", "type": "A", "name": "www", "data": "192.0.2.10", "priority": 0, "ttl": 120 },
        { "id": "3", "type": "MX", "name": "", "data": "mail.example.org", "priority": 10, "ttl": 300 },
        { "id": "4", "type": "TXT", "name": "", "data": quoted(SPF), "priority": 0, "ttl": 300 },
        { "id": "5", "type": "TXT", "name": "s1._domainkey", "data": quoted(&long_key()), "priority": 0, "ttl": 300 },
        { "id": "6", "type": "CAA", "name": "", "data": "0 issue \"letsencrypt.org\"", "priority": 0, "ttl": 300 },
        { "id": "7", "type": "SRV", "name": "_sip._tcp", "data": "10 5060 sip.example.org", "priority": 5,
            "ttl": 300 },
    ]));
    let domains = json!([{ "domain": "example.com", "date_created": "2026-01-01T00:00:00+00:00" }]);
    let http = vultr(&items(json!([])), json!([]), domains, &zone);
    edit_records(&app, Source::Vultr, "token", &zone, "id").await?;

    for record in [
        json!({ "type": "A", "name": "www", "data": "192.0.2.20", "priority": 0, "ttl": 120 }),
        json!({ "type": "CNAME", "name": "new", "data": "www.example.com", "priority": 0 }),
        json!({ "type": "MX", "name": "", "data": "mail.example.org", "priority": 10, "ttl": 300 }),
        // It only takes quotes around the whole text...
        json!({ "type": "TXT", "name": "s1._domainkey", "data": quoted(&long_key()), "priority": 0, "ttl": 300 }),
        json!({ "type": "CAA", "name": "", "data": "0 issue \"letsencrypt.org\"", "priority": 0, "ttl": 300 }),
        json!({ "type": "SRV", "name": "_sip._tcp", "data": "10 5060 sip.example.org", "priority": 5, "ttl": 300 }),
    ] {
        was_added(&http, record);
    }

    // Another address for a name is remembered as long as the one that it has...
    let user = User::factory().create().await?;
    let subdomain = Subdomain::query()
        .filter(Subdomain::hostname.eq("www.example.com"))
        .first_or_fail()
        .await?;
    app.post("/dns-records")
        .json(json!({
            "subdomain_id": subdomain.id, "record_type": "A", "target": "192.0.2.11", "publish": true,
            "details": { "lifecycle": "active" },
        }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    was_added(
        &http,
        json!({ "type": "A", "name": "www", "data": "192.0.2.11", "priority": 0, "ttl": 120 }),
    );

    Ok(())
}

const LINODE: Dialect = Dialect {
    list: "data",
    id: "id",
    number: |number| json!(number),
    page: |key, items, page, pages| json!({ key: items, "page": page, "pages": pages, "results": pages }),
    stored: |record| {
        // How long it's remembered has to be said again...
        record["ttl_sec"] = json!(0);

        if let (Some(service), Some(protocol)) = (record["service"].as_str(), record["protocol"].as_str()) {
            record["name"] = json!(format!("_{service}._{protocol}"));
        }
    },
    refusal: |reason| json!({ "errors": [{ "field": "target", "reason": reason }] }),
};

fn linode(instances: &Items, domains: Value, zone: &Items) -> HttpFake {
    let page = LINODE.page;
    let types = json!([
        { "id": "g6-nanode-1", "label": "Nanode 1GB", "price": { "hourly": 0.0075, "monthly": 5.0 },
            "region_prices": [{ "id": "id-cgk", "hourly": 0.009, "monthly": 6.0 }] },
        { "id": "g6-standard-2", "label": "Linode 4GB", "price": { "hourly": 0.036, "monthly": 24.0 },
            "region_prices": [] },
    ]);
    let fake = client::fake()
        .with(
            "api.linode.com/v4/linode/instances?*",
            pages(instances, LINODE.list, page),
        )
        .with(
            "api.linode.com/v4/linode/types?*",
            pages(&items(types), LINODE.list, page),
        )
        .with("api.linode.com/v4/domains?*", pages(&items(domains), LINODE.list, page))
        .with("api.linode.com/v4/domains/9/records*", records(zone, LINODE));

    hosted_at(fake, "ns1.linode.com.")
}

#[laravel::test]
async fn a_linode_can_cost_more_in_some_places(_app: Application) -> laravel::Result<()> {
    let instances = items(json!([
        { "id": 11, "label": "web", "status": "running", "type": "g6-nanode-1", "region": "id-cgk",
            "image": "linode/ubuntu24.04", "ipv4": ["192.0.2.30", "192.168.128.5"],
            "specs": { "vcpus": 1, "memory": 1024, "disk": 25600, "transfer": 1000 } },
        { "id": 12, "label": "worker", "status": "offline", "type": "g6-standard-2", "region": "us-east",
            "image": null, "ipv4": ["192.0.2.31"],
            "specs": { "vcpus": 2, "memory": 4096, "disk": 81920, "transfer": 4000 } },
    ]));
    let _http = linode(&instances, json!([]), &items(json!([])));
    let account = link(Source::Linode, "token").await?;

    assert_eq!(
        servers(&account),
        json!([
            { "id": "11", "name": "web", "is_running": true, "cpus": 1, "memory": 1.0, "disk": 25.0,
                "system": "ubuntu24.04", "addresses": ["192.0.2.30", "192.168.128.5"], "public": "192.0.2.30",
                "plan": "Nanode 1GB (web): 6 USD" },
            { "id": "12", "name": "worker", "is_running": false, "cpus": 2, "memory": 4.0, "disk": 80.0,
                "system": null, "addresses": ["192.0.2.31"], "public": "192.0.2.31",
                "plan": "Linode 4GB (worker): 24 USD" },
        ])
    );
    assert_eq!(
        cancel_the_first(&instances).await?,
        [gone("web"), gone("Nanode 1GB (web)")]
    );

    Ok(())
}

#[laravel::test]
async fn a_domain_at_linode_can_be_changed(app: Application) -> laravel::Result<()> {
    let zone = items(json!([
        { "id": 1, "type": "A", "name": "www", "target": "192.0.2.10", "ttl_sec": 300 },
        { "id": 2, "type": "MX", "name": "", "target": "mail.example.org", "priority": 10, "ttl_sec": 0 },
        { "id": 3, "type": "TXT", "name": "", "target": SPF, "ttl_sec": 0 },
        { "id": 4, "type": "TXT", "name": "s1._domainkey", "target": long_key(), "ttl_sec": 0 },
        { "id": 5, "type": "CAA", "name": "", "target": "letsencrypt.org", "tag": "issue", "ttl_sec": 0 },
        { "id": 6, "type": "SRV", "name": "_sip._tcp", "service": "sip", "protocol": "tcp",
            "target": "sip.example.org", "priority": 5, "weight": 10, "port": 5060, "ttl_sec": 0 },
    ]));
    let domains = json!([
        { "id": 8, "domain": "example.net", "type": "slave", "status": "active" },
        { "id": 9, "domain": "example.com", "type": "master", "status": "active" },
    ]);
    let http = linode(&items(json!([])), domains, &zone);
    edit_records(&app, Source::Linode, "token", &zone, "id").await?;

    for record in [
        json!({ "type": "A", "name": "www", "target": "192.0.2.20", "ttl_sec": 300 }),
        json!({ "type": "CNAME", "name": "new", "target": "www.example.com", "ttl_sec": 0 }),
        json!({ "type": "MX", "name": "", "target": "mail.example.org", "priority": 10, "ttl_sec": 0 }),
        json!({ "type": "TXT", "name": "s1._domainkey", "target": long_key(), "ttl_sec": 0 }),
        json!({ "type": "CAA", "name": "", "target": "letsencrypt.org", "tag": "issue", "ttl_sec": 0 }),
        json!({ "type": "SRV", "name": "", "service": "sip", "protocol": "tcp", "target": "sip.example.org",
            "priority": 5, "weight": 10, "port": 5060, "ttl_sec": 0 }),
    ] {
        was_added(&http, record);
    }
    http.assert_sent(|request| request.method() == "PUT" && request.data() == json!({ "ttl_sec": 300 }));

    Ok(())
}

const HETZNER_PAGE: Page = |key, items, page, pages| {
    json!({ key: items, "meta": { "pagination": {
        "page": page, "per_page": 1, "previous_page": null, "last_page": pages, "total_entries": pages,
        "next_page": Some(page + 1).filter(|next| *next <= pages),
    } } })
};

fn hetzner(servers: &Items, zones: Value, sets: &Items) -> HttpFake {
    let fake = client::fake()
        .with(
            "api.hetzner.cloud/v1/servers?*",
            pages(servers, "servers", HETZNER_PAGE),
        )
        .with(
            "api.hetzner.cloud/v1/zones?*",
            pages(&items(zones), "zones", HETZNER_PAGE),
        )
        .with(
            "api.hetzner.cloud/v1/pricing",
            json!({ "pricing": { "currency": "EUR", "vat_rate": "19.00" } }),
        )
        .with(
            "api.hetzner.cloud/v1/zones/actions/7",
            json!({ "action": { "id": 7, "status": "success", "error": null } }),
        )
        .with("api.hetzner.cloud/v1/zones/example.com/rrsets*", record_sets(sets));

    hosted_at(fake, "hydrogen.ns.hetzner.com.")
}

/// Hetzner keeps all records with the same name and type together, and takes its time to change them.
fn record_sets(sets: &Items) -> impl Fn(&Request) -> Value + Send + Sync + 'static {
    let sets = sets.clone();

    move |request| {
        let mut sets = sets.lock().expect("nothing failed");
        let url = Url::parse(request.url()).expect("the address is valid");
        let path = url.path().replace("%40", "@");
        let Some((_, path)) = path.split_once("/rrsets/") else {
            return page_of(request, &sets, "rrsets", HETZNER_PAGE);
        };
        let parts: Vec<&str> = path.split('/').collect();
        let [name, kind, "actions", action] = parts[..] else {
            panic!("{path} doesn't exist");
        };
        let record = request.data()["records"][0].clone();
        let position = sets.iter().position(|set| set["name"] == name && set["type"] == kind);

        if record["value"] == REFUSED_ADDRESS {
            let error = json!({ "code": "invalid_input", "message": "That address is taken." });
            return json!({ "action": { "id": 8, "status": "error", "error": error } });
        }

        let position = position.unwrap_or_else(|| {
            sets.push(json!({ "name": name, "type": kind, "ttl": request.data()["ttl"], "records": [] }));
            sets.len() - 1
        });
        let records = sets[position]["records"].as_array_mut().expect("it's a list");

        if action == "add_records" {
            records.push(record);
        } else {
            records.retain(|other| other["value"] != record["value"]);
        }
        if records.is_empty() {
            sets.remove(position);
        }

        let status = if kind == "CNAME" { "running" } else { "success" };
        json!({ "action": { "id": 7, "status": status, "error": null } })
    }
}

#[laravel::test]
async fn servers_at_hetzner_cost_what_they_do_where_they_are(_app: Application) -> laravel::Result<()> {
    let price = |location: &str, net: &str, gross: &str| {
        json!({
            "location": location,
            "price_hourly": { "net": "0.0060", "gross": "0.0071" },
            "price_monthly": { "net": net, "gross": gross },
        })
    };
    let server = |id: u64, name: &str, status: &str, address: Value, location: &str| {
        json!({
            "id": id, "name": name, "status": status,
            "public_net": { "ipv4": address, "ipv6": { "ip": "2001:db8::/64" } },
            "private_net": [{ "network": 4711, "ip": "10.0.0.2" }],
            "server_type": { "id": 1, "name": "cx22", "cores": 2, "memory": 4.0, "disk": 40, "prices": [
                price("fsn1", "3.7900", "4.5101000000000000"), price("sin1", "7.0000", "8.3300000000000000"),
            ] },
            "location": { "id": 1, "name": location },
            "image": { "id": 1, "name": "ubuntu-24.04", "description": "Ubuntu 24.04" },
        })
    };
    let all = items(json!([
        server(42, "web", "running", json!({ "id": 1, "ip": "192.0.2.30" }), "sin1"),
        server(43, "database", "off", Value::Null, "fsn1"),
        server(44, "old", "deleting", Value::Null, "fsn1"),
    ]));
    let _http = hetzner(&all, json!([]), &items(json!([])));
    let account = link(Source::Hetzner, "token").await?;

    let expected = json!({ "cpus": 2, "memory": 4.0, "disk": 40.0, "system": "Ubuntu 24.04" });
    let with = |more: Value| {
        let fields = [&expected, &more].into_iter().filter_map(Value::as_object).flatten();

        Value::Object(fields.map(|(name, value)| (name.clone(), value.clone())).collect())
    };
    assert_eq!(
        servers(&account),
        json!([
            with(
                json!({ "id": "42", "name": "web", "is_running": true, "addresses": ["192.0.2.30", "10.0.0.2"],
                "public": "192.0.2.30", "plan": "CX22 (web): 8.33 EUR" })
            ),
            with(
                json!({ "id": "43", "name": "database", "is_running": false, "addresses": ["10.0.0.2"],
                "public": null, "plan": "CX22 (database): 4.51 EUR" })
            ),
        ])
    );
    assert_eq!(cancel_the_first(&all).await?, [gone("web"), gone("CX22 (web)")]);

    Ok(())
}

#[laravel::test]
async fn a_domain_at_hetzner_can_be_changed(app: Application) -> laravel::Result<()> {
    let quoted = |text: &str| format!("\"{text}\"");
    let long_key = long_key();
    // Longer texts have to be cut in parts...
    let parts = format!("{} {}", quoted(&long_key[..255]), quoted(&long_key[255..]));
    let set = |name: &str, kind: &str, ttl: Option<u32>, value: &str| json!({ "name": name, "type": kind, "ttl": ttl, "records": [{ "value": value }] });
    let sets = items(json!([
        set(
            "@",
            "SOA",
            None,
            "hydrogen.ns.hetzner.com. dns.hetzner.com. 2026122500 86400 10800 3600000 3600"
        ),
        set("@", "NS", None, "hydrogen.ns.hetzner.com."),
        set("www", "A", Some(120), "192.0.2.10"),
        set("@", "MX", None, "10 mail.example.org."),
        set("@", "TXT", None, &quoted(SPF)),
        set("s1._domainkey", "TXT", None, &parts),
        set("@", "CAA", None, "0 issue \"letsencrypt.org\""),
        set("_sip._tcp", "SRV", Some(600), "5 10 5060 sip.example.org."),
    ]));
    let zones = json!([
        { "id": 1, "name": "example.com", "mode": "primary", "ttl": 3600 },
        { "id": 2, "name": "example.net", "mode": "secondary", "ttl": 3600 },
    ]);
    let http = hetzner(&items(json!([])), zones, &sets);
    edit_records(&app, Source::Hetzner, "token", &sets, "id").await?;

    for (set, ttl, value) in [
        ("www/A", Some(120), "192.0.2.20"),
        ("new/CNAME", None, "www.example.com."),
        ("@/MX", None, "10 mail.example.org."),
        ("s1._domainkey/TXT", None, &*parts),
        ("@/CAA", None, "0 issue \"letsencrypt.org\""),
        ("_sip._tcp/SRV", Some(600), "5 10 5060 sip.example.org."),
    ] {
        http.assert_sent(|request| {
            request
                .url()
                .replace("%40", "@")
                .ends_with(&format!("/zones/example.com/rrsets/{set}/actions/add_records"))
                && request.data() == json!({ "ttl": ttl, "records": [{ "value": value }] })
        });
    }
    // The next change has to wait for this one...
    http.assert_sent(|request| request.url().ends_with("/zones/actions/7"));

    Ok(())
}

const CONTABO: Dialect = Dialect {
    list: "data",
    id: "recordId",
    number: |number| json!(number),
    page: |key, items, page, pages| {
        json!({ key: items, "_links": {}, "_pagination": {
            "size": 1, "totalElements": pages, "totalPages": pages, "page": page,
        } })
    },
    stored: |_| {},
    refusal: |reason| json!({ "statusCode": 400, "message": reason }),
};

const CONTABO_TOKEN: &str = "INT-1:client-secret:me@example.org:pass:word";

fn contabo(instances: &Items, owned: Value, zones: Value, zone: &Items) -> HttpFake {
    let page = CONTABO.page;
    let fake = client::fake()
        .with("auth.contabo.com/*", |request: &Request| {
            let sent = request.data();

            if (&sent["client_secret"], &sent["password"]) == (&json!("client-secret"), &json!("pass:word")) {
                client::response().json(json!({ "access_token": "short-lived", "expires_in": 300 }))
            } else {
                let error = json!({ "error": "invalid_grant", "error_description": "Invalid user credentials" });
                client::response().status(401).json(error)
            }
        })
        .with(
            "api.contabo.com/v1/compute/instances?*",
            pages(instances, CONTABO.list, page),
        )
        .with("api.contabo.com/v1/domains?*", pages(&items(owned), CONTABO.list, page))
        .with(
            "api.contabo.com/v1/dns/zones?*",
            pages(&items(zones), CONTABO.list, page),
        )
        .with(
            "api.contabo.com/v1/dns/zones/example.com/records*",
            records(zone, CONTABO),
        );

    hosted_at(fake, "ns1.contabo.net.")
}

#[laravel::test]
async fn servers_at_contabo_have_no_known_price(_app: Application) -> laravel::Result<()> {
    let instance = |id: u64, name: &str, display_name: &str, status: &str, address: &str| {
        json!({
            "instanceId": id, "name": name, "displayName": display_name, "status": status, "cpuCores": 4,
            "ramMb": 8192.0, "diskMb": 204800.0, "osType": "Linux", "productId": "V45", "additionalIps": [],
            "ipConfig": { "v4": { "ip": address, "gateway": "192.0.2.1", "netmaskCidr": 24 } },
        })
    };
    let instances = items(json!([
        instance(100, "vmi100", "Web", "running", "192.0.2.30"),
        instance(101, "vmi101", "", "stopped", "192.0.2.31"),
    ]));
    let http = contabo(&instances, json!([]), json!([]), &items(json!([])));
    let account = link(Source::Contabo, CONTABO_TOKEN).await?;
    http.assert_sent(|request| {
        request.url().ends_with("/openid-connect/token")
            && request.data()["username"] == "me@example.org"
            && request.data()["grant_type"] == "password"
    });
    http.assert_sent(|request| {
        request.has_header("authorization", "Bearer short-lived") && request.header("x-request-id").is_some()
    });

    let expected = |id: &str, name: &str, is_running: bool, address: &str| {
        json!({
            "id": id, "name": name, "is_running": is_running, "cpus": 4, "memory": 8.0, "disk": 200.0,
            "system": "Linux", "addresses": [address], "public": address, "plan": null,
        })
    };
    assert_eq!(
        servers(&account),
        json!([
            expected("100", "web", true, "192.0.2.30"),
            expected("101", "vmi101", false, "192.0.2.31"),
        ])
    );
    assert_eq!(cancel_the_first(&instances).await?, [gone("web")]);

    Ok(())
}

#[laravel::test]
async fn a_domain_at_contabo_can_be_changed(app: Application) -> laravel::Result<()> {
    let zone = items(json!([
        { "recordId": 1, "type": "A", "name": "www", "data": "192.0.2.10", "prio": 0, "ttl": 300 },
        { "recordId": 2, "type": "MX", "data": "mail.example.org", "prio": 10, "ttl": 3600 },
        { "recordId": 3, "type": "TXT", "data": SPF, "prio": 0, "ttl": 3600 },
        { "recordId": 4, "type": "TXT", "name": "s1._domainkey", "data": long_key(), "prio": 0, "ttl": 3600 },
        { "recordId": 5, "type": "CAA", "data": "letsencrypt.org", "prio": 0, "flag": 0, "tag": "issue", "ttl": 3600 },
        { "recordId": 6, "type": "SRV", "name": "_sip._tcp", "data": "sip.example.org", "prio": 5, "weight": 10,
            "port": 5060, "ttl": 3600 },
    ]));
    let owned = json!([
        { "domain": "example.com", "status": "ready", "nameservers": ["ns1.contabo.net", "ns2.contabo.net"],
            "renewalDate": "2027-07-03T06:27:12.000Z" },
        { "domain": "example.net", "status": "transferred", "nameservers": [] },
    ]);
    let zones = json!([{ "zoneName": "example.com", "tenantId": "INT" }]);
    let http = contabo(&items(json!([])), owned, zones, &zone);
    edit_records(&app, Source::Contabo, CONTABO_TOKEN, &zone, "recordId").await?;

    let domain = Domain::query().first_or_fail().await?;
    let expires_on = Graph::load().await?.domain_care(&domain).expires_on;
    assert_eq!(expires_on.map(|date| date.to_string()).as_deref(), Some("2027-07-03"));

    for record in [
        json!({ "type": "A", "name": "www", "data": "192.0.2.20", "prio": 0, "ttl": 300 }),
        json!({ "type": "CNAME", "name": "new", "data": "www.example.com", "prio": 0, "ttl": 3600 }),
        json!({ "type": "MX", "data": "mail.example.org", "prio": 10, "ttl": 3600 }),
        json!({ "type": "TXT", "name": "s1._domainkey", "data": long_key(), "prio": 0, "ttl": 3600 }),
        json!({ "type": "CAA", "data": "letsencrypt.org", "prio": 0, "flag": 0, "tag": "issue", "ttl": 3600 }),
        json!({ "type": "SRV", "name": "_sip._tcp", "data": "sip.example.org", "prio": 5, "weight": 10,
            "port": 5060, "ttl": 3600 }),
    ] {
        was_added(&http, record);
    }

    Ok(())
}

#[laravel::test]
async fn servers_at_idcloudhost_are_spread_over_locations(_app: Application) -> laravel::Result<()> {
    let machine = |uuid: &str, name: &str, status: &str| {
        json!({
            "uuid": uuid, "name": name, "hostname": "guest", "status": status, "vcpu": 2, "memory": 2048,
            "storage": [{ "id": 1, "name": "sda", "size": 20 }, { "id": 2, "name": "sdb", "size": 30 }],
            "os_name": "ubuntu", "os_version": "24.04", "private_ipv4": "10.8.0.5", "username": "tito",
        })
    };
    let jakarta = items(json!([machine("vm-1", "web", "running")]));
    let answer = |items: &Items| {
        let items = items.clone();
        move |_: &Request| json!(now(&items))
    };
    let http = client::fake()
        .with(
            "api.idcloudhost.com/v1/config/locations",
            json!([{ "slug": "jkt01", "display_name": "SouthJKT-a" }, { "slug": "sgp01", "display_name": "Singapore" }]),
        )
        .with("*/v1/jkt01/user-resource/vm/list", answer(&jakarta))
        .with(
            "*/v1/jkt01/network/ip_addresses",
            json!([
                { "address": "192.0.2.30", "assigned_to": "vm-1", "is_deleted": false },
                { "address": "192.0.2.39", "assigned_to": null, "is_deleted": false },
            ]),
        )
        .with(
            "*/v1/sgp01/user-resource/vm/list",
            json!([machine("vm-2", "", "stopped")]),
        )
        .with("*/v1/sgp01/network/ip_addresses", json!([]));
    let account = link(Source::Idcloudhost, "key").await?;
    http.assert_sent(|request| request.has_header("apikey", "key"));

    let expected = |id: &str, name: &str, is_running: bool, addresses: Value, public: Value| {
        json!({
            "id": id, "name": name, "is_running": is_running, "cpus": 2, "memory": 2.0, "disk": 50.0,
            "system": "ubuntu 24.04", "addresses": addresses, "public": public, "plan": null,
        })
    };
    assert_eq!(
        servers(&account),
        json!([
            expected(
                "vm-1",
                "web",
                true,
                json!(["192.0.2.30", "10.8.0.5"]),
                json!("192.0.2.30")
            ),
            expected("vm-2", "guest", false, json!(["10.8.0.5"]), Value::Null),
        ])
    );
    assert_eq!(cancel_the_first(&jakarta).await?, [gone("web")]);

    Ok(())
}

#[laravel::test]
async fn a_server_that_is_paid_for_as_long_as_it_exists_never_expires(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let droplets = items(json!([{
        "id": 1, "name": "web", "memory": 1024, "vcpus": 1, "disk": 25, "status": "active",
        "size": { "slug": "s-1vcpu-1gb", "price_monthly": 6.0 },
        "networks": { "v4": [{ "ip_address": "192.0.2.30", "type": "public" }] },
    }]));
    let _http = digitalocean(&droplets, json!([]), &items(json!([])));
    link(Source::Digitalocean, "token").await?;
    apply_all().await?;

    let graph = Graph::load().await?;
    let plan = Subscription::query().first_or_fail().await?;
    let billing = graph.billing(&plan);
    assert_eq!(billing.bucket, ExpiryBucket::NotApplicable);
    assert_eq!(
        billing.monthly.map(|price| price.normalized().to_string()).as_deref(),
        Some("6")
    );

    let about_expiry: Vec<_> = graph
        .problems(&graph.paths())
        .into_iter()
        .filter(|problem| {
            matches!(
                problem.code,
                ProblemCode::SubscriptionExpiryUnknown | ProblemCode::PaidWithoutSubscription
            )
        })
        .collect();
    assert!(about_expiry.is_empty(), "{about_expiry:?}");

    for path in ["/renewals", "/subscriptions", "/"] {
        app.get(path).acting_as(&user).await.assert_ok();
    }

    Ok(())
}

#[laravel::test]
async fn providers_can_number_their_servers_the_same_way(_app: Application) -> laravel::Result<()> {
    let droplets = items(json!([{
        "id": 11, "name": "web", "memory": 1024, "vcpus": 1, "disk": 25, "status": "active",
        "size": { "slug": "s-1vcpu-1gb", "price_monthly": 6.0 },
        "networks": { "v4": [{ "ip_address": "192.0.2.30", "type": "public" }] },
    }]));
    {
        let _http = digitalocean(&droplets, json!([]), &items(json!([])));
        link(Source::Digitalocean, "token").await?;
        apply_all().await?;
    }

    let instances = items(json!([{
        "id": 11, "label": "mail", "status": "running", "type": "g6-nanode-1", "region": "us-east",
        "ipv4": ["192.0.2.31"], "specs": { "vcpus": 1, "memory": 1024, "disk": 25600 },
    }]));
    let _http = linode(&instances, json!([]), &items(json!([])));
    link(Source::Linode, "token").await?;
    apply_all().await?;

    let servers = ComputeNode::query().order_by(ComputeNode::id).get().await?;
    let names: Vec<_> = servers.iter().map(|server| (&*server.name, server.lifecycle)).collect();
    assert_eq!(names, [("web", Lifecycle::Active), ("mail", Lifecycle::Active)]);
    let plans = Subscription::query()
        .order_by(Subscription::id)
        .pluck(Subscription::plan_name)
        .await?;
    assert_eq!(plans, ["s-1vcpu-1gb (web)", "Nanode 1GB (mail)"]);

    Ok(())
}
