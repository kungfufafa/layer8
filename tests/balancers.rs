use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};

use app::actions::{apply_differences, sync_accounts};
use app::graph::{DifferenceKind, Graph, Path, PathStatus};
use app::models::{ComputeNode, DnsRecord, EntityKey, Ip, LinkedAccount, Source, Subdomain};
use laravel::crypt;
use laravel::http::client::{self, FakeResponse, HttpFake, Request};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::Value;

type Items = Arc<Mutex<Vec<Value>>>;

/// What a cloud has right now, and how it answers when asked for its load balancers.
#[derive(Clone, Default)]
struct Cloud {
    servers: Items,
    balancers: Items,
    reserved: Items,
    status: Arc<AtomicU16>,
}

/// How one provider writes what the walk through the tests needs. Servers are numbered 1, 2, and 3.
struct Provider {
    source: Source,
    token: &'static str,
    server: fn(&str, &str, &str) -> Value,
    /// The load balancer `front` at 192.0.2.80, which passes HTTPS on as HTTP to these servers.
    balancer: fn(&[&str]) -> Value,
    reserved: fn(&str, Option<&str>) -> Value,
    fake: fn(&Cloud) -> HttpFake,
    /// What it says that the load balancer costs, if it does.
    plan: Option<&'static str>,
    /// How its listeners on port 443 are called, one for every address of the load balancer.
    listeners: &'static [&'static str],
}

fn now(items: &Items) -> Vec<Value> {
    items.lock().expect("nothing failed").clone()
}

fn set(items: &Items, values: Vec<Value>) {
    *items.lock().expect("nothing failed") = values;
}

/// Everything on one page, in the way of a provider.
fn list(
    items: &Items,
    page: impl Fn(Vec<Value>) -> Value + Send + Sync + 'static,
) -> impl Fn(&Request) -> Value + Send + Sync + 'static {
    let items = items.clone();

    move |_| page(now(&items))
}

/// The load balancers, unless the cloud refuses to tell or fails.
fn balancers(
    cloud: &Cloud,
    page: impl Fn(Vec<Value>) -> Value + Send + Sync + 'static,
) -> impl Fn(&Request) -> FakeResponse + Send + Sync + 'static {
    let cloud = cloud.clone();

    move |_| match cloud.status.load(Ordering::Relaxed) {
        0 | 200 => client::response().json(page(now(&cloud.balancers))),
        status => client::response().status(status).json(json!({ "error": "not now" })),
    }
}

async fn link(source: Source, token: &str) -> laravel::Result<LinkedAccount> {
    let account = create!(LinkedAccount::factory() {
        source,
        name: source.name(),
        token: crypt::encrypt_string(token)?,
    })
    .await?;
    sync_accounts().await?;

    LinkedAccount::find_or_fail(account.id).await
}

async fn differences() -> laravel::Result<Vec<(DifferenceKind, String)>> {
    let differences = Graph::load().await?.compare().differences;
    let mut found: Vec<_> = differences
        .into_iter()
        .map(|difference| (difference.kind, difference.label))
        .collect();
    found.sort();

    Ok(found)
}

async fn apply_all() -> laravel::Result<()> {
    let differences = Graph::load().await?.compare().differences;
    let keys: Vec<_> = differences.into_iter().map(|difference| difference.key).collect();
    apply_differences(&keys).await?;

    Ok(())
}

async fn point(hostname: &str, address: &str) -> laravel::Result<()> {
    let subdomain = create!(Subdomain::factory() { hostname }).await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: address,
    })
    .await?;

    Ok(())
}

async fn path_of(hostname: &str) -> laravel::Result<Path> {
    let graph = Graph::load().await?;
    let subdomain = graph.subdomain_named(hostname).expect("the subdomain exists");

    Ok(graph.path(subdomain))
}

fn labels(path: &Path) -> Vec<&str> {
    path.steps.iter().map(|step| step.label.text.as_str()).collect()
}

async fn server(name: &str) -> laravel::Result<EntityKey> {
    let server = ComputeNode::query()
        .filter(ComputeNode::name.eq(name))
        .first_or_fail()
        .await?;

    Ok((&server).into())
}

async fn failure_of(source: Source) -> laravel::Result<bool> {
    let account = LinkedAccount::query()
        .filter(LinkedAccount::source.eq(source))
        .first_or_fail()
        .await?;

    Ok(account.failure.is_some())
}

fn found(kind: DifferenceKind, label: &str) -> (DifferenceKind, String) {
    (kind, label.to_owned())
}

/// Follows a subdomain through a load balancer and another through a reserved address, while the load
/// balancer changes at the provider, can't be read for a while, and is removed in the end.
async fn walk_through(provider: Provider) -> laravel::Result<()> {
    let cloud = Cloud::default();
    set(
        &cloud.servers,
        vec![
            (provider.server)("1", "web-1", "192.0.2.11"),
            (provider.server)("2", "web-2", "192.0.2.12"),
            (provider.server)("3", "web-3", "192.0.2.13"),
        ],
    );
    set(&cloud.balancers, vec![(provider.balancer)(&["1", "2"])]);
    set(
        &cloud.reserved,
        vec![
            (provider.reserved)("192.0.2.90", Some("3")),
            (provider.reserved)("192.0.2.91", None),
        ],
    );
    let _http = (provider.fake)(&cloud);
    let account = link(provider.source, provider.token).await?;
    assert_eq!(account.failure, None);

    apply_all().await?;
    assert_eq!(differences().await?, []);
    point("app.example.com", "192.0.2.80").await?;
    point("ip.example.com", "192.0.2.90").await?;

    let path = path_of("app.example.com").await?;
    assert_eq!(labels(&path), ["192.0.2.80", "192.0.2.80", "front", "web-1"]);
    assert_eq!(path.status, PathStatus::Complete);
    assert!(path.reached.contains(&server("web-2").await?));
    assert!(!path.reached.contains(&server("web-3").await?));

    let path = path_of("ip.example.com").await?;
    assert_eq!(labels(&path), ["192.0.2.90", "192.0.2.90", "web-3"]);
    // One that no server has is still known as an address...
    assert!(Ip::query().filter(Ip::address.eq("192.0.2.91")).exists().await?);

    for _ in 0..2 {
        sync_accounts().await?;
        assert_eq!(differences().await?, []);
    }

    set(&cloud.balancers, vec![(provider.balancer)(&["1", "3"])]);
    sync_accounts().await?;
    let mut changed: Vec<_> = provider
        .listeners
        .iter()
        .flat_map(|listener| {
            [
                found(DifferenceKind::Missing, listener),
                found(DifferenceKind::Gone, &format!("* @ {listener}")),
            ]
        })
        .collect();
    changed.sort();
    assert_eq!(differences().await?, changed);
    apply_all().await?;
    assert_eq!(differences().await?, []);
    let path = path_of("app.example.com").await?;
    assert!(path.reached.contains(&server("web-3").await?));
    assert!(!path.reached.contains(&server("web-2").await?));

    // A token that may not see them doesn't make them look gone, and the rest is read as always...
    for status in [401, 403] {
        cloud.status.store(status, Ordering::Relaxed);
        sync_accounts().await?;
        assert!(!failure_of(provider.source).await?);
        assert_eq!(differences().await?, []);
    }

    // Neither does a provider that fails for a while...
    cloud.status.store(503, Ordering::Relaxed);
    sync_accounts().await?;
    assert!(failure_of(provider.source).await?);
    assert_eq!(differences().await?, []);

    cloud.status.store(200, Ordering::Relaxed);
    set(&cloud.balancers, Vec::new());
    sync_accounts().await?;
    let mut gone = vec![found(DifferenceKind::Gone, "front")];
    gone.extend(provider.plan.map(|plan| found(DifferenceKind::Gone, plan)));
    gone.sort();
    assert_eq!(differences().await?, gone);

    Ok(())
}

#[laravel::test]
async fn load_balancers_and_reserved_ips_at_digitalocean_are_followed(_app: Application) -> laravel::Result<()> {
    walk_through(Provider {
        source: Source::Digitalocean,
        token: "dop_v1_token",
        server: |id, name, address| {
            json!({
                "id": id.parse::<u64>().expect("a number"), "name": name, "status": "active", "memory": 1024,
                "vcpus": 1, "disk": 25, "size": { "slug": "s-1vcpu-1gb", "price_monthly": 6.0 },
                "networks": { "v4": [{ "ip_address": address, "type": "public" }] },
                // The second one is only behind the load balancer by its tag...
                "tags": if id == "2" { json!(["pool"]) } else { json!([]) },
            })
        },
        balancer: |targets| {
            let ids: Vec<u64> = targets
                .iter()
                .filter(|id| **id != "2")
                .map(|id| id.parse().expect("a number"))
                .collect();

            json!({
                "id": "4de7ac8b-495b-4884-9a69-1050c6793cd6", "name": "front", "ip": "192.0.2.80",
                "ipv6": "2001:db8::80",
                "status": "active", "droplet_ids": ids,
                "tag": if targets.contains(&"2") { "pool" } else { "" },
                "forwarding_rules": [{ "entry_protocol": "https", "entry_port": 443, "target_protocol": "http",
                    "target_port": 80, "certificate_id": "c-1" }],
            })
        },
        reserved: |address, droplet| {
            json!({
                "ip": address, "region": { "slug": "nyc3" }, "locked": false,
                "droplet": droplet.map(|id| json!({ "id": id.parse::<u64>().expect("a number"), "name": "web" })),
            })
        },
        fake: |cloud| {
            let page = |key: &'static str| move |items: Vec<Value>| json!({ key: items, "links": {}, "meta": {} });

            client::fake()
                .with(
                    "api.digitalocean.com/v2/droplets?*",
                    list(&cloud.servers, page("droplets")),
                )
                .with(
                    "api.digitalocean.com/v2/domains?*",
                    json!({ "domains": [], "links": {} }),
                )
                .with(
                    "api.digitalocean.com/v2/load_balancers?*",
                    balancers(cloud, page("load_balancers")),
                )
                .with(
                    "api.digitalocean.com/v2/reserved_ips?*",
                    list(&cloud.reserved, page("reserved_ips")),
                )
        },
        plan: None,
        listeners: &["front 192.0.2.80:443", "front [2001:db8::80]:443"],
    })
    .await
}

#[laravel::test]
async fn load_balancers_and_reserved_ips_at_vultr_are_followed(_app: Application) -> laravel::Result<()> {
    walk_through(Provider {
        source: Source::Vultr,
        token: "token",
        server: |id, name, address| {
            json!({
                "id": format!("i-{id}"), "label": name, "os": "Debian 12 x64", "ram": 1024, "disk": 25,
                "vcpu_count": 1, "plan": "vc2-1c-1gb", "main_ip": address, "internal_ip": "",
                "status": "active", "power_status": "running",
            })
        },
        balancer: |targets| {
            let ids: Vec<String> = targets.iter().map(|id| format!("i-{id}")).collect();

            json!({
                "id": "lb-1", "label": "front", "status": "active", "ipv4": "192.0.2.80", "ipv6": "",
                "instances": ids,
                "forwarding_rules": [{ "id": "r-1", "frontend_protocol": "https", "frontend_port": 443,
                    "backend_protocol": "http", "backend_port": 80 }],
            })
        },
        reserved: |address, instance| {
            json!({
                "id": format!("r-{address}"), "region": "ewr", "ip_type": "v4", "subnet": address, "subnet_size": 32,
                "label": "", "instance_id": instance.map_or(String::new(), |id| format!("i-{id}")),
            })
        },
        fake: |cloud| {
            let page = |key: &'static str| {
                move |items: Vec<Value>| json!({ key: items, "meta": { "total": 1, "links": { "next": "", "prev": "" } } })
            };

            client::fake()
                .with(
                    "api.vultr.com/v2/instances?*",
                    list(&cloud.servers, page("instances")),
                )
                .with("api.vultr.com/v2/bare-metals?*", page("bare_metals")(Vec::new()))
                .with("api.vultr.com/v2/plans?*", page("plans")(Vec::new()))
                .with("api.vultr.com/v2/plans-metal?*", page("plans_metal")(Vec::new()))
                .with("api.vultr.com/v2/domains?*", page("domains")(Vec::new()))
                .with(
                    "api.vultr.com/v2/load-balancers?*",
                    balancers(cloud, page("load_balancers")),
                )
                .with(
                    "api.vultr.com/v2/reserved-ips?*",
                    list(&cloud.reserved, page("reserved_ips")),
                )
        },
        plan: None,
        listeners: &["front :443"],
    })
    .await
}

#[laravel::test]
async fn nodebalancers_and_reserved_ips_at_linode_are_followed(_app: Application) -> laravel::Result<()> {
    walk_through(Provider {
        source: Source::Linode,
        token: "token",
        server: |id, name, address| {
            json!({
                "id": id.parse::<u64>().expect("a number"), "label": name, "status": "running",
                "type": "g6-nanode-1", "region": "us-east", "image": "linode/debian12",
                "ipv4": [address, format!("192.168.130.{id}")],
                "specs": { "vcpus": 1, "memory": 1024, "disk": 25600 },
            })
        },
        // Its backends are only known by their private addresses...
        balancer: |targets| {
            let nodes: Vec<Value> = targets
                .iter()
                .map(|id| json!({ "id": id, "address": format!("192.168.130.{id}:80"), "mode": "accept" }))
                .collect();

            json!({
                "id": 7, "label": "front", "region": "us-east", "ipv4": "192.0.2.80", "ipv6": null,
                "nodes": nodes,
            })
        },
        reserved: |address, linode| {
            json!({
                "address": address, "public": true, "reserved": true, "type": "ipv4", "region": "us-east",
                "linode_id": linode.map(|id| id.parse::<u64>().expect("a number")),
                "assigned_entity": linode.map(|id| json!({
                    "id": id.parse::<u64>().expect("a number"), "type": "linode", "label": "web",
                    "url": format!("/v4/linode/instances/{id}"),
                })),
            })
        },
        fake: |cloud| {
            let page = |items: Vec<Value>| json!({ "data": items, "page": 1, "pages": 1, "results": 1 });
            let nodes = {
                let balancers = cloud.balancers.clone();
                move |_: &Request| {
                    let found = now(&balancers);
                    let nodes = found.first().map(|balancer| balancer["nodes"].clone());

                    json!({ "data": nodes.unwrap_or(json!([])), "page": 1, "pages": 1 })
                }
            };

            client::fake()
                .with("api.linode.com/v4/linode/instances?*", list(&cloud.servers, page))
                .with("api.linode.com/v4/linode/types?*", page(Vec::new()))
                .with("api.linode.com/v4/domains?*", page(Vec::new()))
                .with("api.linode.com/v4/nodebalancers?*", balancers(cloud, page))
                .with(
                    "api.linode.com/v4/nodebalancers/7/configs?*",
                    page(vec![
                        json!({ "id": 10, "port": 443, "protocol": "https", "nodebalancer_id": 7 }),
                    ]),
                )
                .with("api.linode.com/v4/nodebalancers/7/configs/10/nodes?*", nodes)
                .with(
                    "api.linode.com/v4/networking/reserved/ips?*",
                    list(&cloud.reserved, page),
                )
        },
        plan: None,
        listeners: &["front :443"],
    })
    .await
}

#[laravel::test]
async fn load_balancers_and_floating_ips_at_hetzner_are_followed(_app: Application) -> laravel::Result<()> {
    walk_through(Provider {
        source: Source::Hetzner,
        token: "token",
        server: |id, name, address| {
            json!({
                "id": id.parse::<u64>().expect("a number"), "name": name, "status": "running",
                "public_net": { "ipv4": { "id": 1, "ip": address }, "ipv6": null },
                "private_net": [{ "network": 4711, "ip": format!("10.0.0.{id}") }],
                "server_type": { "id": 1, "name": "cx22", "cores": 2, "memory": 4.0, "disk": 40, "prices": [] },
                "location": { "id": 1, "name": "fsn1" },
                "image": { "id": 1, "description": "Ubuntu 24.04" },
            })
        },
        // The first server is a target of its own, the others are found by their label...
        balancer: |targets| {
            let target = |id: &str| json!({ "type": "server", "server": { "id": id.parse::<u64>().expect("a number") } });
            let labelled: Vec<Value> = targets[1..].iter().map(|id| target(id)).collect();

            json!({
                "id": 5, "name": "front",
                "public_net": { "enabled": true, "ipv4": { "id": null, "ip": "192.0.2.80" }, "ipv6": { "id": null, "ip": null } },
                "private_net": [], "location": { "id": 1, "name": "fsn1" },
                "load_balancer_type": { "id": 1, "name": "lb11", "prices": [
                    { "location": "fsn1", "price_monthly": { "net": "5.3900", "gross": "6.4141000000000000" } },
                ] },
                "services": [{ "protocol": "https", "listen_port": 443, "destination_port": 80, "proxyprotocol": false,
                    "http": { "certificates": [1], "redirect_http": false, "sticky_sessions": false } }],
                "targets": [
                    target(targets[0]),
                    { "type": "label_selector", "label_selector": { "selector": "role=web" }, "targets": labelled },
                ],
                "algorithm": { "type": "round_robin" },
            })
        },
        reserved: |address, server| {
            json!({
                "id": 1, "ip": address, "type": "ipv4", "blocked": false,
                "server": server.map(|id| id.parse::<u64>().expect("a number")),
            })
        },
        fake: |cloud| {
            let page = |key: &'static str| {
                move |items: Vec<Value>| json!({ key: items, "meta": { "pagination": { "page": 1, "next_page": null } } })
            };

            client::fake()
                .with(
                    "api.hetzner.cloud/v1/servers?*",
                    list(&cloud.servers, page("servers")),
                )
                .with("api.hetzner.cloud/v1/zones?*", page("zones")(Vec::new()))
                .with(
                    "api.hetzner.cloud/v1/pricing",
                    json!({ "pricing": { "currency": "EUR", "vat_rate": "19.00" } }),
                )
                .with(
                    "api.hetzner.cloud/v1/load_balancers?*",
                    balancers(cloud, page("load_balancers")),
                )
                .with(
                    "api.hetzner.cloud/v1/floating_ips?*",
                    list(&cloud.reserved, page("floating_ips")),
                )
        },
        plan: Some("LB11 (front)"),
        listeners: &["front :443"],
    })
    .await
}

#[laravel::test]
async fn load_balancers_and_floating_ips_at_idcloudhost_are_followed(_app: Application) -> laravel::Result<()> {
    walk_through(Provider {
        source: Source::Idcloudhost,
        token: "key",
        server: |id, name, address| {
            json!({
                "uuid": format!("vm-{id}"), "name": name, "status": "running", "vcpu": 1, "memory": 1024,
                "storage": [{ "id": 1, "size": 20 }], "os_name": "ubuntu", "os_version": "24.04",
                "private_ipv4": format!("10.8.0.{id}"),
                // Only here, so that the floating addresses can be told...
                "public": address,
            })
        },
        balancer: |targets| {
            let targets: Vec<Value> = targets
                .iter()
                .map(|id| {
                    json!({ "target_uuid": format!("vm-{id}"), "target_type": "vm",
                        "target_ip_address": format!("10.8.0.{id}") })
                })
                .collect();

            json!({
                "uuid": "lb-1", "display_name": "front", "network_uuid": "n-1", "private_address": "10.8.0.80",
                "is_deleted": false,
                "forwarding_rules": [{ "uuid": "r-1", "protocol": "TCP", "source_port": 443, "target_port": 80 }],
                "targets": targets,
            })
        },
        reserved: |address, vm| {
            json!({ "address": address, "assigned_to": vm.map(|id| format!("vm-{id}")), "is_deleted": false })
        },
        // Every public address is a floating one there, also those of the servers and the load balancer...
        fake: |cloud| {
            let addresses = {
                let cloud = cloud.clone();
                move |_: &Request| {
                    let own = now(&cloud.servers).into_iter().map(|server| {
                        json!({ "address": server["public"], "assigned_to": server["uuid"], "is_deleted": false })
                    });
                    let balanced = now(&cloud.balancers).into_iter().map(|balancer| {
                        json!({ "address": "192.0.2.80", "assigned_to": balancer["uuid"], "is_deleted": false })
                    });

                    json!(own.chain(balanced).chain(now(&cloud.reserved)).collect::<Vec<_>>())
                }
            };

            client::fake()
                .with(
                    "api.idcloudhost.com/v1/config/locations",
                    json!([{ "slug": "jkt01", "display_name": "SouthJKT-a" }]),
                )
                .with("*/v1/jkt01/user-resource/vm/list", list(&cloud.servers, |items| json!(items)))
                .with("*/v1/jkt01/network/ip_addresses", addresses)
                // One that was removed stays in the list...
                .with(
                    "*/v1/jkt01/network/load_balancers",
                    balancers(cloud, |mut items| {
                        if let Some(mut removed) = items.first().cloned() {
                            removed["uuid"] = json!("lb-0");
                            removed["private_address"] = json!("10.8.0.79");
                            removed["is_deleted"] = json!(true);
                            items.push(removed);
                        }
                        json!(items)
                    }),
                )
        },
        plan: None,
        listeners: &["front 10.8.0.80:443", "front 192.0.2.80:443"],
    })
    .await
}

#[laravel::test]
async fn vips_at_contabo_lead_to_their_server(_app: Application) -> laravel::Result<()> {
    let instance = |id: u64, name: &str, address: &str| {
        json!({
            "instanceId": id, "name": name, "displayName": "", "status": "running", "cpuCores": 4, "ramMb": 8192.0,
            "diskMb": 204800.0, "osType": "Linux", "additionalIps": [],
            "ipConfig": { "v4": { "ip": address, "gateway": "192.0.2.1", "netmaskCidr": 24 } },
        })
    };
    let vip = |address: &str, instance: Option<u64>| {
        json!({
            "vipId": format!("v-{address}"), "dataCenter": "EU 1", "region": "EU", "ipVersion": "v4",
            "type": "floating", "resourceType": if instance.is_some() { "instances" } else { "null" },
            "resourceId": instance.map(|id| id.to_string()),
            "v4": { "ip": address, "gateway": "192.0.2.1", "netmaskCidr": 32 },
        })
    };
    let page = |items: Value| json!({ "data": items, "_pagination": { "page": 1, "totalPages": 1 } });
    let _http = client::fake()
        .with(
            "auth.contabo.com/*",
            json!({ "access_token": "short-lived", "expires_in": 300 }),
        )
        .with(
            "api.contabo.com/v1/compute/instances?*",
            page(json!([
                instance(100, "web-1", "192.0.2.11"),
                instance(101, "web-2", "192.0.2.12")
            ])),
        )
        .with("api.contabo.com/v1/domains?*", page(json!([])))
        .with("api.contabo.com/v1/dns/zones?*", page(json!([])))
        .with(
            "api.contabo.com/v1/vips?*",
            page(json!([vip("192.0.2.90", Some(101)), vip("192.0.2.91", None)])),
        );
    let account = link(Source::Contabo, "INT-1:client-secret:me@example.org:pass:word").await?;
    assert_eq!(account.failure, None);
    apply_all().await?;
    assert_eq!(differences().await?, []);

    point("ip.example.com", "192.0.2.90").await?;
    let path = path_of("ip.example.com").await?;
    assert_eq!(labels(&path), ["192.0.2.90", "192.0.2.90", "web-2"]);
    assert!(Ip::query().filter(Ip::address.eq("192.0.2.91")).exists().await?);

    sync_accounts().await?;
    assert_eq!(differences().await?, []);

    Ok(())
}
