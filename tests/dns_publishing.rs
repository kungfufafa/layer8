use app::actions::sync_accounts;
use app::graph::{DifferenceKind, Graph};
use app::models::{Change, DnsRecord, Domain, EntityType, Lifecycle, LinkedAccount, Source, Subdomain, User};
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::create;
use laravel::testing::prelude::*;

async fn link_accounts() -> laravel::Result<()> {
    for (source, name) in [(Source::Hostinger, "Hostinger"), (Source::Cloudflare, "Cloudflare")] {
        create!(LinkedAccount::factory() { source, name }).await?;
    }

    sync_accounts().await
}

/// Cloudflare hosts example.com, and Hostinger hosts example.net.
fn providers(cloudflare: serde_json::Value, hostinger: serde_json::Value) -> HttpFake {
    client::fake()
        .with(
            "cloudflare.com/client/v4/zones/zone-1/dns_records*",
            move |request: &Request| match request.method().as_str() {
                "GET" => json!({ "result": cloudflare }),
                _ => json!({ "success": true, "result": {} }),
            },
        )
        .with(
            "cloudflare.com/client/v4/zones?*",
            json!({ "result": [{ "id": "zone-1", "name": "example.com", "type": "full" }] }),
        )
        .with(
            "hostinger.com/api/domains/v1/portfolio/example.net",
            json!({ "name_servers": { "ns1": "ns1.dns-parking.com" } }),
        )
        .with(
            "hostinger.com/api/domains/v1/portfolio",
            json!([{ "domain": "example.net", "status": "active", "expires_at": null }]),
        )
        .with(
            "hostinger.com/api/dns/v1/zones/example.net*",
            move |request: &Request| match request.method().as_str() {
                "GET" => hostinger.clone(),
                _ => json!({ "message": "Request accepted" }),
            },
        )
        .with("hostinger.com/*", json!([]))
}

fn at_cloudflare(id: &str, name: &str, kind: &str, content: &str) -> serde_json::Value {
    json!({ "id": id, "name": name, "type": kind, "content": content, "proxied": true, "ttl": 300 })
}

fn at_hostinger(name: &str, kind: &str, contents: &[&str]) -> serde_json::Value {
    let records: Vec<_> = contents.iter().map(|content| json!({ "content": content })).collect();

    json!({ "name": name, "type": kind, "ttl": 300, "records": records })
}

fn was_sent(http: &HttpFake, method: &str, url: &str, data: serde_json::Value) {
    http.assert_sent(|request| request.method() == method && request.url().ends_with(url) && request.data() == data);
}

fn nothing_was_changed(http: &HttpFake) {
    http.assert_not_sent(|request| request.method() != "GET");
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

fn input(subdomain_id: u64, record_type: &str, target: &str, publish: bool) -> serde_json::Value {
    json!({
        "subdomain_id": subdomain_id,
        "record_type": record_type,
        "target": target,
        "proxied": null,
        "publish": publish,
        "details": { "lifecycle": "active", "tags": null, "notes": null, "not_applicable": [], "links": [] },
    })
}

#[laravel::test]
async fn a_new_record_is_added_at_the_provider_that_hosts_the_domain(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let http = providers(json!([]), json!([]));
    link_accounts().await?;

    for (hostname, record_type, target) in [
        ("new.example.com", "A", "192.0.2.10"),
        ("new.example.net", "CNAME", "www.example.com"),
        ("example.net", "CNAME", "www.example.com"),
    ] {
        let subdomain = create!(Subdomain::factory() { hostname }).await?;

        app.post("/dns-records")
            .json(input(subdomain.id, record_type, target, true))
            .acting_as(&user)
            .await
            .assert_redirect()
            .assert_valid(&[]);
    }

    was_sent(
        &http,
        "POST",
        "/zones/zone-1/dns_records",
        json!({ "type": "A", "name": "new.example.com", "content": "192.0.2.10", "ttl": 1 }),
    );
    let records = "/zones/example.net/records";
    let content = "www.example.com.";
    was_sent(
        &http,
        "POST",
        records,
        json!({ "name": "new", "type": "CNAME", "content": content }),
    );
    was_sent(
        &http,
        "POST",
        records,
        json!({ "name": "@", "type": "ALIAS", "content": content }),
    );

    assert_eq!(DnsRecord::query().count().await?, 3);
    let found = Graph::load().await?.compare().differences;
    assert!(
        found
            .iter()
            .all(|difference| difference.entity_type != EntityType::DnsRecord),
        "{found:?}"
    );
    assert!(
        Change::query()
            .get()
            .await?
            .iter()
            .any(|change| change.summary.contains("Cloudflare") && change.changed_by == user.name)
    );

    Ok(())
}

#[laravel::test]
async fn only_the_chosen_record_is_changed_or_removed(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let at_first = recorded("www.example.com", "A", "192.0.2.10").await?;
    let at_second = recorded("www.example.net", "A", "192.0.2.10").await?;
    let http = providers(
        json!([
            at_cloudflare("r1", "www.example.com", "A", "192.0.2.9"),
            at_cloudflare("r2", "www.example.com", "A", "192.0.2.10"),
        ]),
        json!([at_hostinger("www", "A", &["192.0.2.9", "192.0.2.10"])]),
    );
    link_accounts().await?;

    for record in [&at_first, &at_second] {
        app.put(format!("/dns-records/{}", record.id))
            .json(input(record.subdomain_id, "A", "192.0.2.20", true))
            .acting_as(&user)
            .await
            .assert_valid(&[]);
        assert_eq!(DnsRecord::find_or_fail(record.id).await?.target, "192.0.2.20");
    }

    was_sent(
        &http,
        "PATCH",
        "/zones/zone-1/dns_records/r2",
        json!({ "type": "A", "name": "www.example.com", "content": "192.0.2.20", "ttl": 300 }),
    );
    was_sent(
        &http,
        "PATCH",
        "/zones/example.net/records",
        json!({ "name": "www", "type": "A", "content": "192.0.2.10", "new_content": "192.0.2.20" }),
    );

    // The fakes still have the old address...
    for record in [&at_first, &at_second] {
        app.put(format!("/dns-records/{}", record.id))
            .json(input(record.subdomain_id, "A", "192.0.2.10", false))
            .acting_as(&user)
            .await
            .assert_valid(&[]);
        app.delete(format!("/dns-records/{}?publish=1", record.id))
            .acting_as(&user)
            .await
            .assert_valid(&[]);
        assert!(DnsRecord::find(record.id).await?.is_none());
    }

    http.assert_sent(|request| request.method() == "DELETE" && request.url().ends_with("/dns_records/r2"));
    was_sent(
        &http,
        "DELETE",
        "/zones/example.net",
        json!({ "filters": [{ "name": "www", "type": "A", "content": "192.0.2.10" }] }),
    );

    Ok(())
}

#[laravel::test]
async fn nothing_is_published_unless_asked(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let record = recorded("www.example.com", "A", "192.0.2.10").await?;
    let http = providers(
        json!([at_cloudflare("r1", "www.example.com", "A", "192.0.2.10")]),
        json!([]),
    );
    link_accounts().await?;

    app.put(format!("/dns-records/{}", record.id))
        .json(input(record.subdomain_id, "A", "192.0.2.20", false))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    app.delete(format!("/dns-records/{}", record.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    nothing_was_changed(&http);

    Ok(())
}

#[laravel::test]
async fn a_change_that_cant_be_published_isnt_saved_either(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let record = recorded("www.example.com", "A", "192.0.2.10").await?;
    let elsewhere = recorded("www.example.org", "A", "192.0.2.10").await?;

    let http = providers(
        json!([at_cloudflare("r1", "www.example.com", "A", "192.0.2.99")]),
        json!([]),
    );
    link_accounts().await?;

    let change = async |record: &DnsRecord, record_type: &str| {
        app.put(format!("/dns-records/{}", record.id))
            .json(input(record.subdomain_id, record_type, "192.0.2.20", true))
            .acting_as(&user)
            .await
    };

    // Somebody changed it at Cloudflare in the meantime...
    change(&record, "A")
        .await
        .assert_invalid_messages(&[("publish", "192.0.2.99")]);
    change(&elsewhere, "A").await.assert_invalid(&["publish"]);
    app.put(format!("/dns-records/{}", record.id))
        .json(input(elsewhere.subdomain_id, "A", "192.0.2.20", true))
        .acting_as(&user)
        .await
        .assert_invalid(&["publish"]);
    nothing_was_changed(&http);
    drop(http);

    let refused = json!({ "success": false, "errors": [{ "code": 9999, "message": "Not today" }] });

    for (status, part) in [(400, "Not today"), (403, "Token"), (500, "Cloudflare")] {
        let refused = refused.clone();
        let _http = client::fake()
            .with("*/dns_records*", move |request: &Request| {
                match request.method().as_str() {
                    "GET" => client::response()
                        .json(json!({ "result": [at_cloudflare("r1", "www.example.com", "A", "192.0.2.10")] })),
                    _ => client::response().status(status).json(refused.clone()),
                }
            })
            .with(
                "*",
                json!({ "result": [{ "id": "zone-1", "name": "example.com", "type": "full" }] }),
            );

        change(&record, "A").await.assert_invalid_messages(&[("publish", part)]);
    }

    assert_eq!(DnsRecord::find_or_fail(record.id).await?.target, "192.0.2.10");
    assert_eq!(DnsRecord::find_or_fail(elsewhere.id).await?.target, "192.0.2.10");
    assert_eq!(Change::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn a_difference_can_be_settled_at_the_provider(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;

    for (hostname, target) in [("www.example.com", "192.0.2.10"), ("new.example.com", "192.0.2.11")] {
        let subdomain = create!(Subdomain::factory() {
            hostname,
            lifecycle: Lifecycle::Active,
            domain: &domain
        })
        .await?;
        create!(DnsRecord {
            subdomain: &subdomain,
            record_type: "A",
            target
        })
        .await?;
    }

    let http = client::fake()
        .with("*/dns_records?*name.exact=new.example.com*", json!({ "result": [] }))
        .with(
            "*/dns_records*",
            json!({ "result": [at_cloudflare("r1", "www.example.com", "A", "192.0.2.99")] }),
        )
        .with(
            "*/zones?*",
            json!({ "result": [{ "id": "zone-1", "name": "example.com", "type": "full" }] }),
        )
        .with("*", json!([]));
    link_accounts().await?;

    let of_records = async || -> laravel::Result<Vec<_>> {
        let found = Graph::load().await?.compare().differences;
        Ok(found
            .into_iter()
            .filter(|difference| difference.label.ends_with(" A") && difference.field != Some("proxied"))
            .map(|difference| (difference.kind, difference.field, difference.key))
            .collect())
    };

    let found = of_records().await?;
    assert_eq!(
        found.iter().map(|(kind, field, _)| (*kind, *field)).collect::<Vec<_>>(),
        [(DifferenceKind::Gone, None), (DifferenceKind::Changed, Some("target"))]
    );

    for (_, _, key) in &found {
        app.post("/published-differences")
            .json(json!({ "key": key }))
            .acting_as(&user)
            .await
            .assert_valid(&[]);
    }

    was_sent(
        &http,
        "POST",
        "/dns_records",
        json!({ "type": "A", "name": "new.example.com", "content": "192.0.2.11", "ttl": 1 }),
    );
    was_sent(
        &http,
        "PATCH",
        "/dns_records/r1",
        json!({ "type": "A", "name": "www.example.com", "content": "192.0.2.10", "ttl": 300 }),
    );
    assert!(of_records().await?.is_empty());

    app.post("/published-differences")
        .json(json!({ "key": found[0].2 }))
        .acting_as(&user)
        .await
        .assert_invalid(&["publish"]);

    Ok(())
}
