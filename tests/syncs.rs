use app::actions::{apply_differences, sync_accounts};
use app::graph::{Difference, DifferenceKind, Graph, ProblemCode};
use app::models::{
    BillingCycle, Change, ChangeAction, ComputeNode, DnsRecord, Domain, EntityKey, EntityType, HostType, Lifecycle,
    LinkedAccount, Provider, RelationType, ServiceKind, Source, Subdomain, Subscription, SyncFailure, User,
};
use laravel::crypt;
use laravel::http::client::{self, HttpFake};
use laravel::lang;
use laravel::model::{create, update};
use laravel::testing::prelude::*;

async fn link(source: Source, name: &str) -> laravel::Result<LinkedAccount> {
    let token = crypt::encrypt_string(&format!("{name}-token"))?;

    create!(LinkedAccount::factory() { source, name, token }).await
}

fn page(result: serde_json::Value) -> serde_json::Value {
    json!({ "success": true, "result": result, "result_info": { "page": 1, "total_pages": 1 } })
}

fn with_cloudflare(fake: HttpFake, records: serde_json::Value) -> HttpFake {
    fake.with("api.cloudflare.com/client/v4/zones/zone-1/dns_records*", page(records))
        .with(
            "api.cloudflare.com/client/v4/zones?*",
            page(json!([{
                "id": "zone-1",
                "name": "example.com",
                "type": "full",
                "status": "active",
                "name_servers": ["bob.ns.cloudflare.com", "amy.ns.cloudflare.com"],
            }])),
        )
}

fn record(name: &str, kind: &str, content: &str) -> serde_json::Value {
    json!({ "id": name, "name": name, "type": kind, "content": content, "proxied": false, "ttl": 1 })
}

fn with_hostinger(fake: HttpFake) -> HttpFake {
    fake.with(
        "developers.hostinger.com/api/domains/v1/portfolio/example.com",
        json!({ "domain": "example.com", "name_servers": { "ns1": "amy.ns.cloudflare.com", "ns2": "bob.ns.cloudflare.com" } }),
    )
    .with(
        "developers.hostinger.com/api/domains/v1/portfolio/example.net",
        json!({ "domain": "example.net", "name_servers": { "ns1": "ns1.dns-parking.com", "ns2": "ns2.dns-parking.com" } }),
    )
    .with(
        "developers.hostinger.com/api/domains/v1/portfolio",
        json!([
            { "id": 1, "domain": "example.com", "type": "domain", "status": "active", "expires_at": "2027-03-27T11:54:22Z" },
            { "id": 2, "domain": "example.net", "type": "domain", "status": "active", "expires_at": "2027-05-01T00:00:00Z" },
            { "id": 3, "domain": null, "type": "free_domain", "status": "pending_setup", "expires_at": null },
        ]),
    )
    .with(
        "developers.hostinger.com/api/dns/v1/zones/example.net",
        json!([
            { "name": "@", "type": "ALIAS", "ttl": 300, "records": [{ "content": "example.net.cdn.example.", "is_disabled": false }] },
            { "name": "app", "type": "A", "ttl": 300, "records": [
                { "content": "192.0.2.30", "is_disabled": false },
                { "content": "192.0.2.31", "is_disabled": true },
            ] },
            { "name": "@", "type": "TXT", "ttl": 300, "records": [{ "content": "v=spf1 -all", "is_disabled": false }] },
        ]),
    )
    .with(
        "developers.hostinger.com/api/vps/v1/virtual-machines",
        json!([{
            "id": 7,
            "subscription_id": "sub-vps",
            "plan": "KVM 2",
            "hostname": "srv7.example.net",
            "state": "running",
            "ipv4": [{ "id": 1, "address": "192.0.2.30", "ptr": null }],
            "ipv6": null,
            "created_at": "2026-01-05T07:25:36.00000Z",
        }]),
    )
    .with(
        "developers.hostinger.com/api/billing/v1/subscriptions",
        json!([
            subscription("sub-vps", "KVM 2", "active", 2, "2028-01-05T07:25:36Z"),
            subscription("sub-domain", ".COM Domain", "active", 1, "2027-02-28T10:00:00Z"),
            subscription("sub-other", ".COM Domain", "active", 1, "2027-12-01T10:00:00Z"),
            subscription("sub-old", "KVM 1", "cancelled", 1, "2027-01-05T07:25:36Z"),
        ]),
    )
}

fn subscription(id: &str, name: &str, status: &str, years: u8, next_billing_at: &str) -> serde_json::Value {
    json!({
        "id": id,
        "name": name,
        "status": status,
        "billing_period": years,
        "billing_period_unit": "year",
        "currency_code": "IDR",
        "total_price": 100,
        "renewal_price": 240_000_000,
        "is_auto_renewed": true,
        "created_at": "2026-01-05T07:25:36Z",
        "expires_at": null,
        "next_billing_at": next_billing_at,
    })
}

async fn differences() -> laravel::Result<Vec<Difference>> {
    Ok(Graph::load().await?.compare().differences)
}

fn summary(differences: &[Difference]) -> Vec<(DifferenceKind, &str, Option<&str>)> {
    differences
        .iter()
        .map(|difference| (difference.kind, difference.label.as_str(), difference.field))
        .collect()
}

async fn apply_all() -> laravel::Result<usize> {
    let keys: Vec<_> = differences()
        .await?
        .into_iter()
        .map(|difference| difference.key)
        .collect();

    apply_differences(&keys).await
}

#[laravel::test]
async fn an_empty_inventory_can_be_filled_from_the_providers(_app: Application) -> laravel::Result<()> {
    link(Source::Hostinger, "Hostinger").await?;
    link(Source::Cloudflare, "Cloudflare").await?;
    let http = with_hostinger(with_cloudflare(
        client::fake(),
        json!([
            record("www.example.com", "A", "192.0.2.10"),
            record("shop.example.com", "CNAME", "www.example.com"),
            record("example.com", "MX", "mail.example.com"),
            record("s1._domainkey.example.com", "CNAME", "s1.mail.example"),
        ]),
    ));
    sync_accounts().await?;
    http.assert_sent(|request| {
        request.url().contains("cloudflare") && request.has_header("authorization", "Bearer Cloudflare-token")
    });
    http.assert_not_sent(|request| request.url().ends_with("/dns/v1/zones/example.com"));

    use DifferenceKind::Missing;
    assert_eq!(
        summary(&differences().await?),
        [
            (Missing, "example.com", None),
            (Missing, "example.net", None),
            (Missing, "app.example.net A", None),
            (Missing, "example.net CNAME", None),
            (Missing, "shop.example.com CNAME", None),
            (Missing, "www.example.com A", None),
            (Missing, "192.0.2.10", None),
            (Missing, "192.0.2.30", None),
            (Missing, "srv7.example.net", None),
            (Missing, "KVM 2 (srv7.example.net)", None),
        ]
    );

    assert_eq!(apply_all().await?, 10);
    assert_eq!(summary(&differences().await?), []);

    let graph = Graph::load().await?;
    let domain = Domain::query()
        .filter(Domain::name.eq("example.com"))
        .first_or_fail()
        .await?;
    let care = graph.domain_care(&domain);
    assert_eq!(care.registrar.as_deref(), Some("Hostinger"));
    assert_eq!(care.dns_host.as_deref(), Some("Cloudflare"));
    assert_eq!(care.nameservers_match, Some(true));
    assert_eq!(
        care.expires_on.map(|date| date.to_string()).as_deref(),
        Some("2027-03-27")
    );

    let renewal = graph
        .domain_subscription(&domain)
        .expect("the domain has a subscription");
    assert_eq!(renewal.provider_ref.as_deref(), Some("sub-domain"));
    assert_eq!(renewal.auto_renew, Some(true));
    assert_eq!(renewal.billing_cycle, Some(BillingCycle::Yearly));
    assert!(renewal.price.is_some());

    let server = ComputeNode::query().first_or_fail().await?;
    assert_eq!(server.host_type, Some(HostType::Vps));
    assert_eq!(server.recorded_public_ip(), Some("192.0.2.30"));

    let plan = Subscription::query()
        .filter(Subscription::service_kind.eq(ServiceKind::Vps))
        .first_or_fail()
        .await?;
    assert_eq!(plan.billing_cycle, Some(BillingCycle::MultiYear));
    assert_eq!(plan.cycle_months, Some(24));
    assert_eq!(
        plan.price.map(|price| price.normalized().to_string()).as_deref(),
        Some("2400000")
    );
    assert_eq!(
        plan.expires_on.map(|date| date.to_string()).as_deref(),
        Some("2028-01-05")
    );
    assert!(
        graph
            .subscriptions_covering(&server)
            .any(|covering| covering.id == plan.id)
    );

    assert_eq!(Provider::query().count().await?, 2);
    assert!(graph.compare().confirmed.contains_key(&EntityKey::from(&server)));

    Ok(())
}

#[laravel::test]
async fn nameservers_that_hostinger_leaves_out_are_kept(_app: Application) -> laravel::Result<()> {
    link(Source::Hostinger, "Hostinger").await?;
    let _http = with_hostinger(client::fake());
    sync_accounts().await?;
    apply_all().await?;

    let mut domain = Domain::query()
        .filter(Domain::name.eq("example.net"))
        .first_or_fail()
        .await?;
    update!(domain {
        nameservers: "ns1.dns-parking.com, ns2.dns-parking.com, ns3.dns-parking.com"
    })
    .await?;
    assert_eq!(summary(&differences().await?), []);

    update!(domain {
        nameservers: "ns1.dns-parking.com, ns3.dns-parking.com"
    })
    .await?;
    assert_eq!(
        summary(&differences().await?),
        [(DifferenceKind::Changed, "example.net", Some("nameservers"))]
    );

    Ok(())
}

#[laravel::test]
async fn a_domain_that_left_the_provider_is_passed_over(_app: Application) -> laravel::Result<()> {
    let mut account = link(Source::Hostinger, "Hostinger").await?;
    // Hostinger still lists a domain that was transferred to someone else...
    let _http = with_hostinger(
        client::fake().with(
            "developers.hostinger.com/api/domains/v1/portfolio/example.net",
            client::response()
                .status(404)
                .json(json!({ "message": "[Domains:2006] Domain is not registered at Hostinger." })),
        ),
    );
    sync_accounts().await?;

    account.refresh().await?;
    let domains: Vec<_> = account.observation.domains.iter().map(|domain| &domain.name).collect();
    assert_eq!(account.failure, None);
    assert_eq!(domains, ["example.com"]);
    assert_eq!(account.observation.servers.len(), 1);

    Ok(())
}

#[laravel::test]
async fn a_record_that_was_changed_or_deleted_elsewhere_is_reported(app: Application) -> laravel::Result<()> {
    link(Source::Cloudflare, "Cloudflare").await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    let mut records = Vec::new();

    for (hostname, lifecycle, target) in [
        ("www.example.com", Lifecycle::Active, "192.0.2.10"),
        ("same.example.com", Lifecycle::Active, "192.0.2.10"),
        ("gone.example.com", Lifecycle::Active, "192.0.2.10"),
        ("soon.example.com", Lifecycle::Planned, "192.0.2.10"),
        ("www.example.net", Lifecycle::Active, "192.0.2.10"),
    ] {
        let subdomain = create!(Subdomain::factory() { hostname, lifecycle, domain: &domain }).await?;
        records.push(
            create!(DnsRecord {
                subdomain: &subdomain,
                record_type: "A",
                target
            })
            .await?,
        );
    }

    let _http = with_cloudflare(
        client::fake(),
        json!([
            record("www.example.com", "A", "192.0.2.25"),
            record("same.example.com", "A", "192.0.2.10"),
        ]),
    );
    sync_accounts().await?;

    let found = differences().await?;
    let found: Vec<_> = found
        .iter()
        .filter(|difference| difference.entity_type == EntityType::DnsRecord)
        .collect();
    assert_eq!(found.len(), 2);
    assert_eq!(
        (found[0].kind, found[0].label.as_str()),
        (DifferenceKind::Gone, "gone.example.com A")
    );
    assert_eq!(
        (found[1].kind, found[1].field),
        (DifferenceKind::Changed, Some("target"))
    );
    assert_eq!(
        (&found[1].recorded.value, &found[1].observed.value),
        (&json!("192.0.2.10"), &json!("192.0.2.25"))
    );

    let graph = Graph::load().await?;
    let problem = graph
        .problems(&graph.paths())
        .into_iter()
        .find(|problem| {
            problem.entity == EntityKey::from(&records[0]) && problem.code == ProblemCode::DiffersFromProvider
        })
        .expect("the changed record is a problem");
    assert_eq!(problem.values["observed"], "192.0.2.25");
    assert!(graph.compare().confirmed.contains_key(&EntityKey::from(&records[1])));

    let user = User::factory().create().await?;
    app.post("/applied-differences")
        .json(json!({ "keys": [found[0].key, found[1].key, "unknown"] }))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    assert_eq!(DnsRecord::find_or_fail(records[0].id).await?.target, "192.0.2.25");
    assert!(DnsRecord::find(records[2].id).await?.is_none());

    let deletion = Change::query()
        .filter(Change::action.eq(ChangeAction::Delete))
        .first_or_fail()
        .await?;
    assert!(deletion.is_restorable());
    assert_eq!(deletion.changed_by, user.name);

    Ok(())
}

#[laravel::test]
async fn known_servers_and_subscriptions_are_recognized(_app: Application) -> laravel::Result<()> {
    let hostinger = create!(Provider::factory() { name: "Akun Hostinger kantor" }).await?;
    link(Source::Cloudflare, "Cloudflare").await?;
    let mut account = link(Source::Hostinger, "Hostinger").await?;
    update!(account {
        provider_id: hostinger.id
    })
    .await?;
    let renamed = create!(ComputeNode {
        name: "server-toko",
        category: app::models::ComputeCategory::Host,
        host_type: HostType::Vps,
        provider: &hostinger,
        attributes: json!({ "recorded_public_ip": "192.0.2.30" }),
    })
    .await?;
    let stopped = create!(ComputeNode {
        name: "server-lama",
        category: app::models::ComputeCategory::Host,
        host_type: HostType::Vps,
        provider: &hostinger,
    })
    .await?;
    let plan = create!(Subscription {
        provider: &hostinger,
        service_kind: ServiceKind::Vps,
        plan_name: "VPS toko",
        currency: "IDR",
    })
    .await?;
    app::actions::relate(&plan, RelationType::Covers, &renamed).await?;

    let _http = with_hostinger(with_cloudflare(client::fake(), json!([])));
    sync_accounts().await?;
    apply_all().await?;

    assert_eq!(ComputeNode::query().count().await?, 2);
    assert_eq!(ComputeNode::find_or_fail(renamed.id).await?.name, "server-toko");
    assert_eq!(
        ComputeNode::find_or_fail(stopped.id).await?.lifecycle,
        Lifecycle::Decommissioned
    );

    let plan = Subscription::find_or_fail(plan.id).await?;
    assert_eq!(plan.plan_name, "VPS toko");
    assert_eq!(plan.provider_ref.as_deref(), Some("sub-vps"));
    assert_eq!(plan.auto_renew, Some(true));
    assert_eq!(summary(&differences().await?), []);

    Ok(())
}

#[laravel::test]
async fn a_server_with_a_new_address_is_still_known_to_its_panel(_app: Application) -> laravel::Result<()> {
    let hostinger = create!(Provider::factory() { name: "Hostinger" }).await?;
    let mut account = link(Source::Hostinger, "Hostinger").await?;
    update!(account {
        provider_id: hostinger.id
    })
    .await?;
    let server = create!(ComputeNode {
        name: "srv7.example.net",
        category: app::models::ComputeCategory::Host,
        host_type: HostType::Vps,
        provider: &hostinger,
        attributes: json!({ "recorded_public_ip": "192.0.2.29", "account_id": 5, "panel_ref": "srv-own" }),
    })
    .await?;

    let _http = with_hostinger(client::fake());
    sync_accounts().await?;
    apply_all().await?;

    assert_eq!(ComputeNode::query().count().await?, 1);
    assert_eq!(
        ComputeNode::find_or_fail(server.id).await?.attributes,
        json!({ "recorded_public_ip": "192.0.2.30", "account_id": 5, "panel_ref": "srv-own" })
    );

    Ok(())
}

#[laravel::test]
async fn an_ignored_difference_comes_back_when_it_changes(app: Application) -> laravel::Result<()> {
    link(Source::Cloudflare, "Cloudflare").await?;
    let user = User::factory().create().await?;
    let subdomain = create!(Subdomain::factory() { hostname: "www.example.com" }).await?;
    let mut dns_record = create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "192.0.2.10"
    })
    .await?;
    let _http = with_cloudflare(client::fake(), json!([record("www.example.com", "A", "192.0.2.25")]));
    sync_accounts().await?;

    let of_record = async || -> laravel::Result<Difference> {
        let found = differences().await?;
        Ok(found
            .into_iter()
            .find(|difference| difference.entity_type == EntityType::DnsRecord)
            .expect("the record differs"))
    };

    let key = of_record().await?.key;
    app.post("/ignored-differences")
        .json(json!({ "keys": [key] }))
        .acting_as(&user)
        .await
        .assert_redirect();

    let ignored = of_record().await?.ignored_id.expect("the difference is ignored");
    let graph = Graph::load().await?;
    assert!(
        !graph
            .problems(&graph.paths())
            .iter()
            .any(|problem| problem.code == ProblemCode::DiffersFromProvider)
    );

    app.delete(format!("/ignored-differences/{ignored}"))
        .acting_as(&user)
        .await
        .assert_redirect();
    assert_eq!(of_record().await?.ignored_id, None);

    app.post("/ignored-differences")
        .json(json!({ "keys": [key] }))
        .acting_as(&user)
        .await
        .assert_redirect();
    update!(dns_record { target: "192.0.2.11" }).await?;
    assert_eq!(of_record().await?.ignored_id, None);

    Ok(())
}

#[laravel::test]
async fn a_failed_check_keeps_what_was_reported_before(app: Application) -> laravel::Result<()> {
    link(Source::Cloudflare, "Cloudflare").await?;
    let user = User::factory().create().await?;

    {
        let _http = with_cloudflare(client::fake(), json!([record("www.example.com", "A", "192.0.2.10")]));
        sync_accounts().await?;
    }

    for (status, failure) in [
        (403, SyncFailure::Unauthorized),
        (500, SyncFailure::Unreachable),
        (404, SyncFailure::Unexpected),
    ] {
        let _http = client::fake().with("*", status);
        app.post("/syncs").acting_as(&user).await.assert_redirect();

        let account = LinkedAccount::query().first_or_fail().await?;
        assert_eq!(account.failure, Some(failure));
        assert_eq!(account.observation.domains.len(), 1);
        assert!(account.synced_at.is_some());
    }

    app.get("/syncs")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Syncs/Index")
        .has_count("accounts", 1)
        .equals("accounts.0.records", 1)
        .equals("accounts.0.failure", "unexpected")
        .missing("differences.0.fix");

    Ok(())
}

#[laravel::test]
async fn every_page_of_zones_is_read(_app: Application) -> laravel::Result<()> {
    link(Source::Cloudflare, "Cloudflare").await?;
    let zone = |id: &str, page: u8| {
        json!({
            "result": [{ "id": id, "name": format!("{id}.example"), "type": "full", "name_servers": [] }],
            "result_info": { "page": page, "total_pages": 2 },
        })
    };
    let _http = client::fake()
        .with("*/dns_records*", page(json!([])))
        .with("*/zones?*page=2*", zone("two", 2))
        .with("*/zones?*", zone("one", 1));
    sync_accounts().await?;

    let names: Vec<_> = differences()
        .await?
        .into_iter()
        .map(|difference| difference.label)
        .collect();
    assert_eq!(names, ["one.example", "two.example"]);

    Ok(())
}

#[laravel::test]
async fn sync_auto_applies_safe_changes_while_keeping_gone_ignored_and_local_dns_edits(
    app: Application,
) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    link(Source::Cloudflare, "Cloudflare").await?;

    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    let local_sub = create!(Subdomain::factory() { hostname: "local.example.com", domain: &domain }).await?;
    let local_record = create!(DnsRecord {
        subdomain: &local_sub,
        record_type: "A",
        target: "192.0.2.10",
    })
    .await?;
    let gone_sub = create!(Subdomain::factory() { hostname: "gone.example.com", domain: &domain }).await?;
    let gone_record = create!(DnsRecord {
        subdomain: &gone_sub,
        record_type: "A",
        target: "192.0.2.10",
    })
    .await?;
    let ignored_sub = create!(Subdomain::factory() { hostname: "ign.example.com", domain: &domain }).await?;
    let ignored_record = create!(DnsRecord {
        subdomain: &ignored_sub,
        record_type: "A",
        target: "192.0.2.10",
    })
    .await?;

    // Local un-published DNS edit by a human user...
    app.put(format!("/dns-records/{}", local_record.id))
        .json(json!({
            "subdomain_id": local_sub.id,
            "record_type": "A",
            "target": "192.0.2.50",
            "proxied": null,
            "publish": false,
            "details": { "lifecycle": "active", "tags": null, "notes": null, "not_applicable": [], "links": [] },
        }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    let _http = with_cloudflare(
        client::fake(),
        json!([
            record("local.example.com", "A", "192.0.2.10"),
            record("ign.example.com", "A", "192.0.2.99"),
            record("new.example.com", "A", "192.0.2.77"),
        ]),
    );
    sync_accounts().await?;

    let ignored_diff = differences()
        .await?
        .into_iter()
        .find(|difference| difference.label == "ign.example.com A" && difference.field == Some("target"))
        .expect("ignored record differs");
    app.post("/ignored-differences")
        .json(json!({ "keys": [ignored_diff.key] }))
        .acting_as(&user)
        .await
        .assert_redirect();

    app.post("/syncs").acting_as(&user).await.assert_redirect();

    // Safe new record was applied automatically...
    assert!(
        Subdomain::query()
            .filter(Subdomain::hostname.eq("new.example.com"))
            .exists()
            .await?
    );
    // Gone, ignored, and local un-published DNS edit stayed untouched...
    assert!(DnsRecord::find(gone_record.id).await?.is_some());
    assert_eq!(DnsRecord::find_or_fail(ignored_record.id).await?.target, "192.0.2.10");
    assert_eq!(DnsRecord::find_or_fail(local_record.id).await?.target, "192.0.2.50");

    // Turning auto_apply_sync off keeps new provider items pending...
    app.put("/settings")
        .json(json!({
            "domain_expiry_warn_days": 30,
            "restore_test_max_days": 90,
            "auto_apply_sync": false,
        }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    let _http2 = with_cloudflare(
        client::fake(),
        json!([
            record("local.example.com", "A", "192.0.2.10"),
            record("ign.example.com", "A", "192.0.2.99"),
            record("new.example.com", "A", "192.0.2.77"),
            record("manual.example.com", "A", "192.0.2.88"),
        ]),
    );
    app.post("/syncs").acting_as(&user).await.assert_redirect();
    assert!(
        !Subdomain::query()
            .filter(Subdomain::hostname.eq("manual.example.com"))
            .exists()
            .await?
    );

    Ok(())
}

#[laravel::test]
async fn what_a_person_deletes_is_not_added_again_by_the_next_sync(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    link(Source::Cloudflare, "Cloudflare").await?;
    let _http = with_cloudflare(
        client::fake(),
        json!([
            record("one.example.com", "A", "192.0.2.10"),
            record("two.example.com", "A", "192.0.2.10"),
            record("three.example.com", "A", "192.0.2.10"),
        ]),
    );
    app.post("/syncs").acting_as(&user).await.assert_redirect();

    let hostnames = async || {
        Subdomain::query()
            .order_by(Subdomain::id)
            .pluck(Subdomain::hostname)
            .await
    };
    let ids = Subdomain::query()
        .filter(Subdomain::hostname.ne("three.example.com"))
        .pluck(Subdomain::id)
        .await?;
    assert_eq!(ids.len(), 2);

    app.post("/deletions")
        .json(json!({ "entity_type": "subdomain", "ids": ids, "force": true }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    app.post("/syncs").acting_as(&user).await.assert_redirect();

    assert_eq!(hostnames().await?, ["three.example.com"]);
    assert_eq!(
        differences()
            .await?
            .iter()
            .filter(|difference| difference.ignored_id.is_some())
            .count(),
        2
    );

    Ok(())
}

#[laravel::test]
async fn a_local_dns_edit_is_kept_after_it_was_checked(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    link(Source::Cloudflare, "Cloudflare").await?;
    let (subdomain, local) = local_record().await?;
    edit_record(&app, &user, &subdomain, &local, "192.0.2.50").await;

    let _http = with_cloudflare(client::fake(), json!([record("local.example.com", "A", "192.0.2.10")]));
    app.post("/verifications")
        .acting_as(&user)
        .json(json!({ "items": [{ "entity_type": "dns_record", "id": local.id }] }))
        .await
        .assert_valid(&[]);
    app.post("/syncs").acting_as(&user).await.assert_redirect();

    assert_eq!(DnsRecord::find_or_fail(local.id).await?.target, "192.0.2.50");

    Ok(())
}

#[laravel::test]
async fn a_local_dns_edit_is_kept_after_a_later_one_is_rolled_back(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    link(Source::Cloudflare, "Cloudflare").await?;
    let (subdomain, local) = local_record().await?;
    edit_record(&app, &user, &subdomain, &local, "192.0.2.50").await;
    edit_record(&app, &user, &subdomain, &local, "192.0.2.60").await;
    let later = Change::query().latest(Change::id).first_or_fail().await?;
    app.post(format!("/changes/{}/restoration", later.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    let _http = with_cloudflare(client::fake(), json!([record("local.example.com", "A", "192.0.2.10")]));
    app.post("/syncs").acting_as(&user).await.assert_redirect();

    assert_eq!(DnsRecord::find_or_fail(local.id).await?.target, "192.0.2.50");

    Ok(())
}

#[laravel::test]
async fn a_value_taken_from_the_provider_follows_it_again(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    link(Source::Cloudflare, "Cloudflare").await?;
    let (subdomain, local) = local_record().await?;
    edit_record(&app, &user, &subdomain, &local, "192.0.2.50").await;

    let _http = with_cloudflare(client::fake(), json!([record("local.example.com", "A", "192.0.2.10")]));
    sync_accounts().await?;
    let keys: Vec<String> = differences()
        .await?
        .into_iter()
        .map(|difference| difference.key)
        .collect();
    app.post("/applied-differences")
        .acting_as(&user)
        .json(json!({ "keys": keys }))
        .await
        .assert_redirect();
    assert_eq!(DnsRecord::find_or_fail(local.id).await?.target, "192.0.2.10");

    let _http = with_cloudflare(client::fake(), json!([record("local.example.com", "A", "192.0.2.20")]));
    app.post("/syncs").acting_as(&user).await.assert_redirect();

    assert_eq!(DnsRecord::find_or_fail(local.id).await?.target, "192.0.2.20");

    Ok(())
}

#[laravel::test]
async fn a_record_follows_its_provider_again_once_the_local_edit_is_rolled_back(
    app: Application,
) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    link(Source::Cloudflare, "Cloudflare").await?;
    let _http = with_cloudflare(client::fake(), json!([record("local.example.com", "A", "192.0.2.10")]));
    app.post("/syncs").acting_as(&user).await.assert_redirect();
    let local = DnsRecord::query().first_or_fail().await?;
    let subdomain = Subdomain::find_or_fail(local.subdomain_id).await?;
    edit_record(&app, &user, &subdomain, &local, "192.0.2.50").await;
    let edit = Change::query().latest(Change::id).first_or_fail().await?;
    app.post("/syncs").acting_as(&user).await.assert_redirect();
    assert_eq!(DnsRecord::find_or_fail(local.id).await?.target, "192.0.2.50");

    app.post(format!("/changes/{}/restoration", edit.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    let _http = with_cloudflare(client::fake(), json!([record("local.example.com", "A", "192.0.2.20")]));
    app.post("/syncs").acting_as(&user).await.assert_redirect();

    assert_eq!(DnsRecord::find_or_fail(local.id).await?.target, "192.0.2.20");

    Ok(())
}

#[laravel::test]
async fn rows_from_before_the_upgrade_keep_only_what_a_person_edited(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    link(Source::Cloudflare, "Cloudflare").await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    let read = old_record(&domain, "read.example.com").await?;
    old_row(
        &read,
        "",
        lang::get!(
            ":name was updated from :source.",
            name = "read.example.com A",
            source = "Cloudflare"
        ),
    )
    .await?;
    let synced = old_record(&domain, "synced.example.com").await?;
    old_row(
        &synced,
        "Sari",
        lang::get!(
            ":name was updated from :source.",
            name = "synced.example.com A",
            source = "Cloudflare"
        ),
    )
    .await?;
    let published = old_record(&domain, "published.example.com").await?;
    old_row(
        &published,
        "Sari",
        lang::get!(
            ":name was applied at :source.",
            name = "published.example.com A",
            source = "Cloudflare"
        ),
    )
    .await?;
    let edited = old_record(&domain, "edited.example.com").await?;
    old_row(
        &edited,
        "Sari",
        lang::get!(":name was updated.", name = "edited.example.com A"),
    )
    .await?;

    let _http = with_cloudflare(
        client::fake(),
        json!([
            record("read.example.com", "A", "192.0.2.20"),
            record("synced.example.com", "A", "192.0.2.20"),
            record("published.example.com", "A", "192.0.2.20"),
            record("edited.example.com", "A", "192.0.2.20"),
        ]),
    );
    app.post("/syncs").acting_as(&user).await.assert_redirect();

    for (record, target) in [
        (read, "192.0.2.20"),
        (synced, "192.0.2.20"),
        (published, "192.0.2.20"),
        (edited, "192.0.2.10"),
    ] {
        assert_eq!(
            DnsRecord::find_or_fail(record.id).await?.target,
            target,
            "{}",
            record.id
        );
    }

    Ok(())
}

async fn old_record(domain: &Domain, hostname: &str) -> laravel::Result<DnsRecord> {
    let subdomain = create!(Subdomain::factory() { hostname: hostname, domain: domain }).await?;

    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "192.0.2.10",
    })
    .await
}

/// A row as the history wrote it before it kept what changed and where it came from.
async fn old_row(record: &DnsRecord, by: &str, summary: String) -> laravel::Result<Change> {
    create!(Change {
        entity_type: EntityType::DnsRecord,
        entity_id: record.id,
        action: ChangeAction::Update,
        summary,
        changed_by: by,
        changed_at: laravel::now().timestamp(),
    })
    .await
}

async fn local_record() -> laravel::Result<(Subdomain, DnsRecord)> {
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    let subdomain = create!(Subdomain::factory() { hostname: "local.example.com", domain: &domain }).await?;
    let record = create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "192.0.2.10",
    })
    .await?;

    Ok((subdomain, record))
}

async fn edit_record(app: &Application, user: &User, subdomain: &Subdomain, record: &DnsRecord, target: &str) {
    app.put(format!("/dns-records/{}", record.id))
        .json(json!({
            "subdomain_id": subdomain.id,
            "record_type": "A",
            "target": target,
            "proxied": null,
            "publish": false,
            "details": { "lifecycle": "active", "tags": null, "notes": null, "not_applicable": [], "links": [] },
        }))
        .acting_as(user)
        .await
        .assert_valid(&[]);
}
