use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use app::graph::{Graph, ZoneIssue};
use app::models::{DnsRecord, Domain, LinkedAccount, Subdomain, User, ZoneEdit};
use app::sources::ZoneRecord;
use base64::prelude::{BASE64_STANDARD, Engine};
use laravel::http::client::{self, HttpFake, Request};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;
use url::Url;

/// The records of every zone on the server.
type Zones = Arc<Mutex<BTreeMap<String, Vec<ZoneRecord>>>>;

/// The version of a zone, which is different for each of them.
fn serial(zone: &str) -> String {
    format!("20261225{:02}", zone.len())
}

/// A server with WHM, where alice has example.com and example.org, and bob example.net with its DNS elsewhere.
fn server() -> (Zones, HttpFake) {
    let zone = |records: &[(&str, &str, &str)]| -> Vec<ZoneRecord> {
        records
            .iter()
            .map(|(name, record_type, content)| ZoneRecord::new(name, record_type, content))
            .collect()
    };
    let zones: Zones = Arc::new(Mutex::new(BTreeMap::from([
        (
            "example.com".to_owned(),
            zone(&[
                ("example.com", "NS", "ns1.example.edu"),
                ("example.com", "A", "192.0.2.10"),
                ("example.com", "MX", "1 smtp.google.com"),
                ("example.com", "TXT", "v=spf1 include:_spf.google.com ~all"),
                ("_dmarc.example.com", "TXT", "v=DMARC1; p=none"),
                ("app.example.com", "A", "192.0.2.10"),
                ("cpanel.example.com", "A", "192.0.2.10"),
                ("example-org.example.com", "A", "192.0.2.10"),
                ("autoconfig.app.example.com", "A", "192.0.2.10"),
                ("www.app.example.com", "CNAME", "app.example.com"),
                ("cpcontacts.example-org.example.com", "A", "192.0.2.10"),
                ("localhost.example.com", "A", "127.0.0.1"),
                ("blog.example.com", "A", "192.0.2.10"),
            ]),
        ),
        (
            "example.org".to_owned(),
            zone(&[
                ("example.org", "NS", "ns1.example.edu"),
                ("example.org", "A", "192.0.2.10"),
                ("shop.example.org", "A", "192.0.2.10"),
            ]),
        ),
        (
            "example.net".to_owned(),
            zone(&[
                ("example.net", "NS", "ns1.example.edu"),
                ("example.net", "A", "192.0.2.10"),
            ]),
        ),
    ])));
    let live = zones.clone();

    let http = client::fake()
        .with("whm.example.edu:2087/json-api/*", move |request: &Request| {
            let url = Url::parse(request.url()).expect("the address is valid");
            let sent = |field: &str| -> Vec<String> {
                url.query_pairs()
                    .filter(|(name, _)| name == field)
                    .map(|(_, value)| value.into_owned())
                    .collect()
            };
            let function = url.path().rsplit('/').next().unwrap_or_default();

            answer(function, &sent, &mut live.lock().expect("nothing failed"))
        })
        .with("cloudflare-dns.com/dns-query*", |request: &Request| {
            let nameserver = match request.url() {
                url if url.contains("name=example.net&type=2") => "ns1.elsewhere.example.",
                url if url.contains("name=example.com&type=2") || url.contains("name=example.org&type=2") => {
                    "ns1.example.edu."
                }
                _ => return json!({ "Status": 3 }),
            };

            json!({ "Status": 0, "Answer": [{ "type": 2, "data": nameserver }] })
        });

    (zones, http)
}

fn answer(function: &str, sent: &dyn Fn(&str) -> Vec<String>, zones: &mut BTreeMap<String, Vec<ZoneRecord>>) -> Value {
    let refused = |reason: &str| json!({ "metadata": { "result": 0, "reason": reason, "version": 1 } });
    let accepted = |data: Value| json!({ "metadata": { "result": 1, "reason": "OK", "version": 1 }, "data": data });

    if sent("api.version") != ["1"] {
        return refused("Unknown version.");
    }

    match function {
        "get_domain_info" => accepted(json!({ "domains": [
            { "domain": "example.com", "domain_type": "main", "user": "alice", "ipv4": "192.0.2.10" },
            { "domain": "app.example.com", "domain_type": "sub", "user": "alice", "ipv4": "192.0.2.10" },
            { "domain": "example.org", "domain_type": "addon", "user": "alice", "ipv4": "192.0.2.10" },
            { "domain": "blog.cprapid.com", "domain_type": "parked", "user": "alice", "ipv4": "192.0.2.10" },
            { "domain": "example.net", "domain_type": "main", "user": "bob", "ipv4": "192.0.2.10" },
        ] })),
        "getdomainowner" => accepted(json!({ "user": "alice" })),
        "uapi_cpanel" => {
            let routing =
                |domain: &str, detected: &str| json!({ "domain": domain, "mxcheck": "auto", "detected": detected });
            let data = match (sent("cpanel.function")[0].as_str(), sent("cpanel.user")[0].as_str()) {
                ("list_mxs", "alice") => json!([routing("example.com", "local"), routing("example.org", "remote")]),
                ("list_mxs", _) => json!([routing("example.net", "remote")]),
                _ => json!([]),
            };

            accepted(json!({ "uapi": { "status": 1, "errors": null, "data": data } }))
        }
        _ => {
            let name = sent("zone").concat();
            let Some(records) = zones.get_mut(&name) else {
                return refused("The zone doesn't exist.");
            };

            if function == "parse_dns_zone" {
                return accepted(json!({ "payload": lines(&name, records) }));
            }
            if sent("serial") != [serial(&name)] {
                return refused("The zone has another serial number by now.");
            }

            let gone: Vec<usize> = sent("remove").iter().filter_map(|line| line.parse().ok()).collect();
            let mut index = 0;
            records.retain(|_| {
                index += 1;
                !gone.contains(&index)
            });
            records.extend(sent("add").iter().map(|line| {
                let line: Value = serde_json::from_str(line).expect("the record is valid");
                let data = line["data"].as_array().into_iter().flatten();
                let data: Vec<_> = data.filter_map(Value::as_str).collect();
                let text = |field: &str| line[field].as_str().unwrap_or_default().to_owned();

                ZoneRecord::new(&text("dname"), &text("record_type"), &data.join(" "))
            }));

            accepted(json!({ "new_serial": "2026122600" }))
        }
    }
}

/// A zone file, in which everything is encoded.
fn lines(zone: &str, records: &[ZoneRecord]) -> Vec<Value> {
    let encode = |text: &str| BASE64_STANDARD.encode(text);
    let mut lines = vec![json!({
        "line_index": 0, "type": "record", "record_type": "SOA", "ttl": 300, "dname_b64": encode(&format!("{zone}.")),
        "data_b64": [encode("ns1.example.edu."), encode("root.example.edu."), encode(&serial(zone))],
    })];
    lines.extend(records.iter().enumerate().map(|(index, record)| {
        let parts: Vec<_> = if record.record_type == "TXT" {
            vec![encode(&record.content)]
        } else {
            record.content.split(' ').map(encode).collect()
        };

        json!({
            "line_index": index + 1, "type": "record", "record_type": record.record_type, "ttl": 300,
            "dname_b64": encode(&format!("{}.", record.name)), "data_b64": parts,
        })
    }));

    lines
}

async fn link(app: &Application, user: &User) -> TestResponse {
    app.post("/linked-accounts")
        .json(json!({ "source": "whm", "name": "Server", "token": "root:TOKEN", "address": "whm.example.edu" }))
        .acting_as(user)
        .await
}

fn input(record: &DnsRecord, target: &str) -> Value {
    json!({
        "subdomain_id": record.subdomain_id,
        "record_type": record.record_type,
        "target": target,
        "proxied": null,
        "publish": true,
        "details": { "lifecycle": "active", "tags": null, "notes": null, "not_applicable": [], "links": [] },
    })
}

fn contents(zones: &Zones, zone: &str) -> Vec<String> {
    let zones = zones.lock().expect("nothing failed");

    zones[zone]
        .iter()
        .map(|record| format!("{} {} {}", record.name, record.record_type, record.content))
        .collect()
}

#[laravel::test]
async fn one_token_reads_every_account_on_a_server(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (_, http) = server();

    link(&app, &user).await.assert_redirect().assert_valid(&[]);

    http.assert_sent(|request| request.header("authorization") == Some("whm root:TOKEN"));
    // The names that cPanel makes up itself aren't part of the infrastructure, also below a subdomain, but
    // a temporary domain doesn't hide a name that starts like it...
    assert_eq!(
        Subdomain::query()
            .order_by(Subdomain::hostname)
            .pluck(Subdomain::hostname)
            .await?,
        [
            "app.example.com",
            "blog.example.com",
            "example.com",
            "example.org",
            "shop.example.org",
        ]
    );
    let observation = LinkedAccount::query().first_or_fail().await?.observation;
    let domains: Vec<_> = observation
        .domains
        .iter()
        .map(|domain| (&*domain.name, domain.records.is_some()))
        .collect();
    assert_eq!(
        domains,
        [("example.com", true), ("example.org", true), ("example.net", false)]
    );
    let routings: Vec<_> = observation
        .mail_routings
        .iter()
        .map(|routing| (&*routing.domain, routing.is_local))
        .collect();
    assert_eq!(
        routings,
        [("example.com", true), ("example.org", false), ("example.net", false)]
    );

    Ok(())
}

#[laravel::test]
async fn a_change_goes_to_the_zone_that_it_belongs_to(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (zones, http) = server();
    link(&app, &user).await.assert_valid(&[]);
    let before = contents(&zones, "example.com");
    let shop = Subdomain::query()
        .filter(Subdomain::hostname.eq("shop.example.org"))
        .first_or_fail()
        .await?;
    let record = DnsRecord::query()
        .filter(DnsRecord::subdomain_id.eq(shop.id))
        .first_or_fail()
        .await?;

    app.put(format!("/dns-records/{}", record.id))
        .json(input(&record, "192.0.2.20"))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    assert_eq!(
        contents(&zones, "example.org"),
        [
            "example.org NS ns1.example.edu",
            "example.org A 192.0.2.10",
            "shop.example.org A 192.0.2.20",
        ]
    );
    assert_eq!(contents(&zones, "example.com"), before);
    http.assert_sent(|request| {
        request.url().contains("/mass_edit_dns_zone?")
            && request.url().contains("zone=example.org")
            && request.url().contains(&format!("serial={}", serial("example.org")))
    });

    Ok(())
}

#[laravel::test]
async fn email_can_be_handed_to_where_dns_sends_it(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (_zones, http) = server();
    link(&app, &user).await.assert_valid(&[]);
    let domain = Domain::query()
        .filter(Domain::name.eq("example.com"))
        .first_or_fail()
        .await?;
    let keeps_mail = async || -> laravel::Result<bool> {
        let graph = Graph::load().await?;
        let review = graph
            .review_zone(&domain, None, &graph.paths())
            .expect("the zone was read");

        Ok(review
            .findings
            .iter()
            .any(|finding| finding.code == ZoneIssue::HostingKeepsMail))
    };
    let was_routed = |routing: &str| {
        let parts = [
            "/uapi_cpanel?",
            "cpanel.user=alice",
            "cpanel.function=set_always_accept",
            "&domain=example.com",
            routing,
        ];
        http.assert_sent(|request| parts.iter().all(|part| request.url().contains(part)));
    };
    assert!(keeps_mail().await?);

    app.post("/zone-edits")
        .json(json!({ "domain_id": domain.id, "fixes": ["hosting_keeps_mail"], "remove": [] }))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);
    was_routed("mxcheck=remote");
    assert!(!keeps_mail().await?);

    let edit = ZoneEdit::query().first_or_fail().await?;
    app.post(format!("/zone-edits/{}/reversal", edit.id))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);
    was_routed("mxcheck=local");
    assert!(keeps_mail().await?);

    Ok(())
}

#[laravel::test]
async fn whm_can_say_why_it_refuses_a_change(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (_zones, http) = server();
    link(&app, &user).await.assert_valid(&[]);
    drop(http);
    let record = DnsRecord::query().first_or_fail().await?;
    let refused = |reason: &str| json!({ "metadata": { "result": 0, "reason": reason, "version": 1 } });

    for reason in ["The zone is locked.", "Permission denied: edit-dns"] {
        let _http = client::fake()
            .with(
                "*/json-api/parse_dns_zone*",
                json!({
                    "metadata": { "result": 1, "reason": "OK" },
                    "data": { "payload": lines("example.com", &[
                        ZoneRecord::new("app.example.com", "A", "192.0.2.10"),
                        ZoneRecord::new("example.com", "A", "192.0.2.10"),
                    ]) },
                }),
            )
            .with("*/json-api/mass_edit_dns_zone*", refused(reason));

        app.put(format!("/dns-records/{}", record.id))
            .json(input(&record, "192.0.2.20"))
            .acting_as(&user)
            .await
            .assert_invalid_messages(&[("publish", reason)]);
        assert_eq!(DnsRecord::find_or_fail(record.id).await?.target, "192.0.2.10");
    }

    Ok(())
}

#[laravel::test]
async fn a_token_without_every_privilege_is_explained(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let refused = |reason: &str| json!({ "metadata": { "result": 0, "reason": reason, "version": 1 } });
    let domains = json!({
        "metadata": { "result": 1, "reason": "OK" },
        "data": { "domains": [{ "domain": "example.com", "domain_type": "main", "user": "alice" }] },
    });

    {
        let _http = client::fake().with("*/json-api/*", refused("Permission denied: list-accts"));
        link(&app, &user)
            .await
            .assert_invalid_messages(&[("token", "Permission denied: list-accts")]);
    }
    // Otherwise it would look as if the DNS of every domain is elsewhere...
    {
        let _http = client::fake()
            .with("*/json-api/get_domain_info*", domains.clone())
            .with("*/json-api/*", refused("Permission denied: edit-dns"));
        link(&app, &user)
            .await
            .assert_invalid_messages(&[("token", "Permission denied: edit-dns")]);
    }
    assert_eq!(LinkedAccount::query().count().await?, 0);

    // The email routing is worth less than everything else...
    let _http = client::fake()
        .with("*/json-api/get_domain_info*", domains)
        .with("*/json-api/uapi_cpanel*", refused("Permission denied: cpanel-api"))
        .with("*/json-api/parse_dns_zone*", refused("The zone doesn't exist."))
        .with("cloudflare-dns.com/dns-query*", json!({ "Status": 3 }));
    link(&app, &user).await.assert_valid(&[]);
    assert_eq!(LinkedAccount::query().count().await?, 1);

    Ok(())
}
