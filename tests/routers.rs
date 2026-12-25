use app::actions::{apply_differences, apply_safe_differences, sync_accounts};
use app::graph::{Difference, DifferenceKind, Graph, Path, PathStatus, ProblemCode, StepNote};
use app::models::{
    ComputeCategory, ComputeNode, DnsRecord, Hop, HopCategory, HopListener, HopRule, Ip, Lifecycle, LinkedAccount,
    ServerConnection, Source, Subdomain, SyncFailure, User,
};
use laravel::crypt;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::{create, update};
use laravel::process;
use laravel::testing::prelude::*;

/// A server in the private network, whose proxy listens on its own address.
const WEB_SERVER: &str = "hostname vm-web
cpus 2
memory 4096000
available 2048000
uptime 86400.00 1000.00
system Debian GNU/Linux 12
virtualization kvm
address eth0 192.168.1.20/24
disk /dev/vda1 80000000 20000000 /
---layer8-discovery---
===listeners===
LISTEN 0      511    127.0.0.1:3000     0.0.0.0:*         users:((\"node\",pid=101,fd=18))
proc\t101\tnode\t/usr/bin/node\t/var/www/web
===nginx===
>>>source:/etc/nginx
http {
    server {
        listen 443 ssl;
        server_name web.example.com;
        location / {
            proxy_pass http://127.0.0.1:3000;
        }
    }
}
===approots===
approot\t/var/www/web\tnextjs\t
===databases===
";

async fn link(source: Source, token: &str) -> laravel::Result<LinkedAccount> {
    create!(LinkedAccount::factory() {
        source,
        name: "Router kantor",
        token: crypt::encrypt_string(token)?,
        address: "https://192.168.1.1",
    })
    .await
}

async fn sync() -> laravel::Result<()> {
    sync_accounts().await?;
    apply_safe_differences().await?;

    Ok(())
}

async fn differences() -> laravel::Result<Vec<Difference>> {
    Ok(Graph::load().await?.compare().differences)
}

fn describe(differences: &[Difference]) -> Vec<(DifferenceKind, &str, Option<&str>)> {
    differences
        .iter()
        .map(|difference| (difference.kind, difference.label.as_str(), difference.field))
        .collect()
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
    path.steps.iter().map(|step| step.label.as_str()).collect()
}

/// A server that can be entered at an address in the private network, but that wasn't read yet.
async fn server_at(name: &str, host: &str) -> laravel::Result<ComputeNode> {
    let server = create!(ComputeNode {
        name,
        category: ComputeCategory::Host,
    })
    .await?;
    create!(ServerConnection {
        compute_node_id: server.id,
        host,
        port: 22u16,
        username: "root",
    })
    .await?;

    Ok(server)
}

async fn connect_web_server(app: &Application) -> laravel::Result<()> {
    let _ssh = process::fake().with("ssh *", process::result().output(WEB_SERVER));

    app.post("/server-connections")
        .json(json!({ "host": "192.168.1.20", "port": 22, "username": "root" }))
        .acting_as(&User::factory().create().await?)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    Ok(())
}

/// Every open port of the router, with where it leads.
async fn open_ports() -> laravel::Result<Vec<(String, String)>> {
    let graph = Graph::load().await?;
    let mut ports: Vec<_> = graph
        .listeners
        .iter()
        .filter(|listener| listener.lifecycle == Lifecycle::Active)
        .filter(|listener| {
            graph
                .find::<Hop>(listener.hop_id)
                .is_some_and(|hop| hop.category == HopCategory::Forwarding)
        })
        .map(|listener| {
            let ip = listener.ip_id.and_then(|id| graph.find::<Ip>(id));
            let address = ip.map_or("*", |ip| ip.address.as_str());
            let port = listener.port.map_or("*".to_owned(), |port| port.to_string());
            let mut rules = graph
                .rules
                .iter()
                .filter(|rule| rule.listener_id == listener.id && rule.lifecycle == Lifecycle::Active);
            let service = rules.next().and_then(HopRule::service).unwrap_or_default();
            assert!(rules.next().is_none(), "{address}:{port} has a single rule");

            (format!("{address}:{port}"), service.to_owned())
        })
        .collect();
    ports.sort();

    Ok(ports)
}

fn pairs(ports: &[(String, String)]) -> Vec<(&str, &str)> {
    ports
        .iter()
        .map(|(port, service)| (port.as_str(), service.as_str()))
        .collect()
}

fn mikrotik(rules: serde_json::Value) -> HttpFake {
    client::fake()
        .with("192.168.1.1/rest/system/identity", json!({ "name": "MikroTik" }))
        .with("192.168.1.1/rest/ip/firewall/nat", rules)
        .with(
            "192.168.1.1/rest/ip/address",
            json!([
                { ".id": "*1", "actual-interface": "ether1", "address": "203.0.113.10/30", "disabled": "false", "dynamic": "false", "interface": "ether1", "invalid": "false", "network": "203.0.113.8", "slave": "false", "vrf": "main" },
                { ".id": "*2", "actual-interface": "bridge", "address": "192.168.1.1/24", "disabled": "false", "dynamic": "false", "interface": "bridge", "invalid": "false", "network": "192.168.1.0", "slave": "false", "vrf": "main" },
                { ".id": "*3", "actual-interface": "ether1", "address": "203.0.113.99/30", "disabled": "true", "dynamic": "false", "interface": "ether1", "invalid": "false", "network": "203.0.113.96", "slave": "false", "vrf": "main" },
            ]),
        )
        .with(
            "192.168.1.1/rest/interface/list/member",
            json!([
                { ".id": "*1", "disabled": "false", "dynamic": "false", "interface": "ether1", "list": "WAN" },
                { ".id": "*2", "disabled": "false", "dynamic": "false", "interface": "bridge", "list": "LAN" },
            ]),
        )
        .with(
            "192.168.1.1/rest/ip/cloud",
            json!({ "ddns-enabled": "auto", "public-address": "203.0.113.10", "update-time": "true" }),
        )
}

/// What a router in an office does, of which only the first three rules are open ports for a server.
fn mikrotik_rules() -> serde_json::Value {
    json!([
        { ".id": "*1", "action": "dst-nat", "bytes": "0", "chain": "dstnat", "comment": "Website", "disabled": "false", "dst-port": "80,443", "dynamic": "false", "in-interface-list": "WAN", "invalid": "false", "log": "false", "protocol": "tcp", "to-addresses": "192.168.1.20" },
        { ".id": "*2", "action": "dst-nat", "bytes": "0", "chain": "dstnat", "disabled": "false", "dst-address": "203.0.113.10", "dst-port": "2222", "dynamic": "false", "invalid": "false", "protocol": "tcp", "to-addresses": "192.168.1.30", "to-ports": "22" },
        { ".id": "*3", "action": "dst-nat", "bytes": "0", "chain": "dstnat", "disabled": "false", "dst-port": "443", "in-interface": "ether1", "invalid": "false", "protocol": "udp", "to-addresses": "192.168.1.20" },
        { ".id": "*4", "action": "dst-nat", "bytes": "0", "chain": "dstnat", "comment": "Telepon", "disabled": "false", "dst-port": "10000-20000", "in-interface": "ether1", "invalid": "false", "protocol": "udp", "to-addresses": "192.168.1.40" },
        { ".id": "*5", "action": "dst-nat", "bytes": "0", "chain": "dstnat", "disabled": "false", "in-interface": "ether1", "invalid": "false", "protocol": "gre", "to-addresses": "192.168.1.40" },
        { ".id": "*6", "action": "dst-nat", "bytes": "0", "chain": "dstnat", "disabled": "true", "dst-port": "3389", "in-interface": "ether1", "invalid": "false", "protocol": "tcp", "to-addresses": "192.168.1.50" },
        { ".id": "*7", "action": "dst-nat", "bytes": "0", "chain": "dstnat", "disabled": "false", "dst-port": "8080", "in-interface-list": "!WAN", "invalid": "false", "protocol": "tcp", "to-addresses": "192.168.1.60" },
        { ".id": "*8", "action": "dst-nat", "bytes": "0", "chain": "dstnat", "disabled": "false", "dst-address": "192.168.1.1", "dst-port": "5432", "invalid": "false", "protocol": "tcp", "to-addresses": "192.168.1.60" },
        { ".id": "*9", "action": "masquerade", "bytes": "0", "chain": "srcnat", "disabled": "false", "invalid": "false", "out-interface-list": "WAN" },
        { ".id": "*A", "action": "dst-nat", "bytes": "0", "chain": "dstnat", "comment": "Never gets a request", "disabled": "false", "dst-port": "443", "in-interface": "ether1", "invalid": "false", "to-addresses": "192.168.1.70" },
    ])
}

#[laravel::test]
async fn the_open_ports_of_a_mikrotik_lead_to_the_servers_behind_it(app: Application) -> laravel::Result<()> {
    let account = link(Source::Mikrotik, "layer8:rahasia:dengan-titik-dua").await?;
    connect_web_server(&app).await?;
    point("web.example.com", "203.0.113.10").await?;
    let http = mikrotik(mikrotik_rules());

    sync().await?;

    let router = Hop::query()
        .filter(Hop::category.eq(HopCategory::Forwarding))
        .first_or_fail()
        .await?;
    assert_eq!(router.name, "Router kantor");
    assert_eq!(router.managed_by.as_deref(), Some("mikrotik"));
    assert_eq!(router.attributes["account_id"], account.id);
    assert_eq!(
        pairs(&open_ports().await?),
        [
            ("203.0.113.10:2222", "tcp://192.168.1.30:22"),
            ("203.0.113.10:443", "tcp://192.168.1.20:443"),
            ("203.0.113.10:443", "udp://192.168.1.20:443"),
            ("203.0.113.10:80", "tcp://192.168.1.20:80"),
        ]
    );
    assert_eq!(
        HopListener::query()
            .filter(HopListener::notes.eq("Website"))
            .count()
            .await?,
        2
    );

    // Nothing is left to say about it, however often it's asked...
    sync().await?;
    assert_eq!(describe(&differences().await?), []);

    let path = path_of("web.example.com").await?;
    assert_eq!(
        labels(&path),
        [
            "203.0.113.10",
            "203.0.113.10",
            "Router kantor",
            "nginx (vm-web)",
            "web.example.com (Production) web",
            "vm-web",
        ]
    );
    assert_eq!(path.status, PathStatus::Complete);

    let gateway = LinkedAccount::find_or_fail(account.id).await?.observation.gateway;
    assert_eq!(gateway.expect("the router was read").left_out, 2);
    http.assert_sent(|request| {
        request.has_header("authorization", "Basic bGF5ZXI4OnJhaGFzaWE6ZGVuZ2FuLXRpdGlrLWR1YQ==")
    });

    Ok(())
}

#[laravel::test]
async fn a_port_that_was_closed_is_reported(_app: Application) -> laravel::Result<()> {
    link(Source::Mikrotik, "layer8:rahasia").await?;
    {
        let _http = mikrotik(mikrotik_rules());
        sync().await?;
    }

    let mut rules = mikrotik_rules();
    rules[0]["to-addresses"] = json!("192.168.1.21");
    let rules = json!([rules[0]]);
    let _http = mikrotik(rules);
    sync().await?;

    // A port that leads elsewhere is only changed, while closing one is left to a person...
    let found = differences().await?;
    assert_eq!(
        describe(&found),
        [
            (DifferenceKind::Gone, "Router kantor :2222", None),
            (DifferenceKind::Gone, "Router kantor :443", None),
        ]
    );

    let keys: Vec<_> = found.into_iter().map(|difference| difference.key).collect();
    assert_eq!(apply_differences(&keys).await?, 2);
    assert_eq!(
        pairs(&open_ports().await?),
        [
            ("203.0.113.10:443", "tcp://192.168.1.21:443"),
            ("203.0.113.10:80", "tcp://192.168.1.21:80"),
        ]
    );
    let left = HopRule::query()
        .filter(HopRule::lifecycle.eq(Lifecycle::Active))
        .count()
        .await?;
    assert_eq!(left, 2);
    assert_eq!(describe(&differences().await?), []);

    Ok(())
}

#[laravel::test]
async fn a_router_that_someone_recorded_is_recognized(_app: Application) -> laravel::Result<()> {
    link(Source::Mikrotik, "layer8:rahasia").await?;
    let server = server_at("vm-web", "192.168.1.20").await?;
    let ip = create!(Ip {
        address: "203.0.113.10"
    })
    .await?;
    let router = create!(Hop {
        name: "fw-edge",
        category: HopCategory::Forwarding,
        kind: "nat",
    })
    .await?;
    let proxy = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy,
    })
    .await?;
    app::actions::relate(&proxy, app::models::RelationType::RunsOn, &server).await?;
    let https = create!(HopListener {
        hop: &router,
        ip: &ip,
        port: 443u16,
        protocol: "https",
    })
    .await?;
    let rule = create!(HopRule {
        listener: &https,
        target_hop: &proxy,
        target_port: 443u16,
    })
    .await?;
    let by_hand = create!(HopListener {
        hop: &router,
        ip: &ip,
        port: 8443u16,
    })
    .await?;
    let _http = mikrotik(json!([mikrotik_rules()[0]]));

    sync().await?;

    assert_eq!(Hop::query().count().await?, 2);
    assert_eq!(
        pairs(&open_ports().await?),
        [
            ("203.0.113.10:443", "tcp://192.168.1.20:443"),
            ("203.0.113.10:80", "tcp://192.168.1.20:80"),
            ("203.0.113.10:8443", ""),
        ]
    );
    // What they picked themselves is kept, and so is a port that the router doesn't tell about...
    let rule = HopRule::find_or_fail(rule.id).await?;
    assert_eq!(rule.target_hop_id, Some(proxy.id));
    let by_hand = HopListener::find_or_fail(by_hand.id).await?;
    assert_eq!(by_hand.lifecycle, Lifecycle::Active);
    assert_eq!(describe(&differences().await?), []);

    Ok(())
}

fn opnsense() -> HttpFake {
    let rule = |interface: &str, network: &str, port: &str, target: &str, target_port: &str| {
        json!({
            "uuid": "7e6a1f0c-0000-4000-8000-000000000001", "sequence": "1", "disabled": "0", "nordr": "0",
            "interface": interface, "ipprotocol": "inet", "protocol": "tcp", "%protocol": "TCP",
            "source.network": "any", "source.port": "", "source.not": "0",
            "destination.network": network, "destination.port": port, "destination.not": "0",
            "target": target, "local-port": target_port, "natreflection": "", "descr": "Situs",
            "category_colors": [], "alias_meta_target": [],
        })
    };
    let mut off = rule("wan", "wanip", "9000", "192.168.1.20", "9000");
    off["disabled"] = json!("1");
    // This one belongs to the router itself, to keep someone from locking themselves out...
    let mut automatic = rule("lan", "(self)", "443", "", "");
    automatic["nordr"] = json!("1");
    automatic["destination.port"] = json!(443);
    automatic["is_automatic"] = json!(true);

    client::fake()
        .with(
            "192.168.1.1/api/firewall/d_nat/search_rule?*",
            json!({ "total": 5, "rowCount": 5, "current": 1, "rows": [
                rule("wan", "wanip", "web_ports", "web_server", "web_ports"),
                rule("wan", "198.51.100.7", "8000-8002", "192.168.1.30", "3000"),
                rule("lan", "lanip", "5432", "192.168.1.30", "5432"),
                off,
                automatic,
            ] }),
        )
        .with(
            "192.168.1.1/api/interfaces/overview/interfaces_info?*",
            json!({ "total": 3, "rowCount": 3, "current": 1, "rows": [
                { "device": "igc0", "identifier": "wan", "description": "WAN", "status": "up", "link_type": "static", "addr4": "203.0.113.10/30", "ipv4": [{ "ipaddr": "203.0.113.10/30" }], "gateways": ["203.0.113.9"] },
                { "device": "igc1", "identifier": "lan", "description": "LAN", "status": "up", "link_type": "static", "addr4": "192.168.1.1/24", "ipv4": [{ "ipaddr": "192.168.1.1/24" }], "gateways": [] },
                { "device": "enc0", "identifier": "", "description": "Unassigned Interface", "status": "down" },
            ] }),
        )
        .with(
            "192.168.1.1/api/diagnostics/system/system_information",
            json!({ "name": "fw-kantor.example.com", "versions": ["OPNsense 26.7"], "updates": "" }),
        )
        .with(
            "192.168.1.1/api/firewall/alias/search_item?*",
            json!({ "total": 2, "rowCount": 2, "current": 1, "rows": [
                { "uuid": "1", "enabled": "1", "name": "web_server", "type": "host", "content": "192.168.1.20", "description": "" },
                { "uuid": "2", "enabled": "1", "name": "web_ports", "type": "port", "content": "80\n443", "description": "" },
            ] }),
        )
}

#[laravel::test]
async fn the_lists_of_an_opnsense_are_filled_in(_app: Application) -> laravel::Result<()> {
    link(Source::Opnsense, "kunci:rahasia").await?;
    let server = server_at("vm-web", "192.168.1.20").await?;
    point("web.example.com", "203.0.113.10").await?;
    point("staging.example.com", "198.51.100.7").await?;
    let _http = opnsense();

    sync().await?;

    let mut opened = open_ports().await?;
    opened.sort();
    assert_eq!(
        pairs(&opened),
        [
            ("198.51.100.7:8000", "tcp://192.168.1.30:3000"),
            ("198.51.100.7:8001", "tcp://192.168.1.30:3001"),
            ("198.51.100.7:8002", "tcp://192.168.1.30:3002"),
            ("203.0.113.10:443", "tcp://192.168.1.20:443"),
            ("203.0.113.10:80", "tcp://192.168.1.20:80"),
        ]
    );
    assert_eq!(describe(&differences().await?), []);

    // It isn't known what listens on the server, but it's certain that the requests get there...
    let path = path_of("web.example.com").await?;
    assert_eq!(
        labels(&path),
        ["203.0.113.10", "203.0.113.10", "Router kantor", "vm-web"]
    );
    assert_eq!(path.servers, [server.id]);
    assert_eq!(path.status, PathStatus::Complete);

    let path = path_of("staging.example.com").await?;
    assert_eq!(
        path.steps.last().map(|step| step.label.as_str()),
        Some("192.168.1.30:3000")
    );
    assert!(path.has(StepNote::ForwardTargetUnknown));
    assert_eq!(path.status, PathStatus::Incomplete);

    // An office opens many ports that no hostname leads to...
    let graph = Graph::load().await?;
    let problems = graph.problems(&graph.paths());
    assert!(!problems.iter().any(|problem| problem.code == ProblemCode::HopUnused));

    Ok(())
}

fn pfsense(wan: &str) -> HttpFake {
    let answer = |data: serde_json::Value| json!({ "code": 200, "status": "ok", "response_id": "SUCCESS", "message": "", "data": data });

    client::fake()
        .with(
            "192.168.1.1/api/v2/firewall/nat/port_forwards",
            answer(json!([
                { "id": 0, "interface": "wan", "ipprotocol": "inet", "protocol": "tcp/udp", "source": "any", "source_port": null, "destination": "wan:ip", "destination_port": "https", "target": "192.168.1.20", "local_port": "8443", "disabled": false, "nordr": false, "nosync": false, "descr": "Situs", "natreflection": null, "associated_rule_id": "" },
                { "id": 1, "interface": "wan", "ipprotocol": "inet", "protocol": "any", "source": "any", "source_port": null, "destination": "wan:ip", "destination_port": null, "target": "server_dmz", "local_port": null, "disabled": false, "nordr": false, "nosync": false, "descr": "", "natreflection": null, "associated_rule_id": "" },
                { "id": 2, "interface": "wan", "ipprotocol": "inet", "protocol": "tcp", "source": "any", "source_port": null, "destination": "wan:ip", "destination_port": "22", "target": "192.168.1.20", "local_port": "22", "disabled": true, "nordr": false, "nosync": false, "descr": "", "natreflection": null, "associated_rule_id": "" },
            ])),
        )
        .with(
            "192.168.1.1/api/v2/status/interfaces",
            answer(json!([
                { "id": 0, "name": "wan", "descr": "WAN", "hwif": "igb0", "status": "up", "ipaddr": wan, "subnet": "255.255.255.0" },
                { "id": 1, "name": "lan", "descr": "LAN", "hwif": "igb1", "status": "up", "ipaddr": "192.168.1.1", "subnet": "255.255.255.0" },
                { "id": 2, "name": "opt1", "descr": "CADANGAN", "hwif": "igb2", "status": "no carrier", "ipaddr": "", "subnet": "" },
            ])),
        )
        .with(
            "192.168.1.1/api/v2/system/hostname",
            answer(json!({ "hostname": "fw", "domain": "kantor.example" })),
        )
        .with(
            "192.168.1.1/api/v2/firewall/aliases",
            answer(json!([{ "id": 0, "name": "server_dmz", "type": "host", "descr": "", "address": ["192.168.1.30"], "detail": [""] }])),
        )
}

#[laravel::test]
async fn a_pfsense_can_pass_every_other_port_on_to_one_server(_app: Application) -> laravel::Result<()> {
    link(Source::Pfsense, "kunci-api").await?;
    server_at("vm-web", "192.168.1.20").await?;
    server_at("vm-dmz", "192.168.1.30").await?;
    point("web.example.com", "203.0.113.10").await?;
    let http = pfsense("203.0.113.10");

    sync().await?;

    assert_eq!(
        pairs(&open_ports().await?),
        [
            ("203.0.113.10:*", "tcp://192.168.1.30"),
            ("203.0.113.10:443", "tcp://192.168.1.20:8443"),
            ("203.0.113.10:443", "udp://192.168.1.20:8443"),
        ]
    );
    assert_eq!(describe(&differences().await?), []);
    assert_eq!(
        labels(&path_of("web.example.com").await?),
        ["203.0.113.10", "203.0.113.10", "Router kantor", "vm-web"]
    );
    http.assert_sent(|request| request.has_header("x-api-key", "kunci-api"));

    Ok(())
}

#[laravel::test]
async fn a_router_behind_another_one_does_not_know_its_address(_app: Application) -> laravel::Result<()> {
    link(Source::Pfsense, "kunci-api").await?;
    let _http = pfsense("10.0.0.2");

    sync().await?;

    assert_eq!(
        pairs(&open_ports().await?),
        [
            ("*:*", "tcp://192.168.1.30"),
            ("*:443", "tcp://192.168.1.20:8443"),
            ("*:443", "udp://192.168.1.20:8443"),
        ]
    );
    assert_eq!(describe(&differences().await?), []);

    // Someone who does know it can fill it in...
    let ip = create!(Ip {
        address: "203.0.113.10"
    })
    .await?;
    for mut listener in HopListener::query().get().await? {
        update!(listener { ip_id: ip.id }).await?;
    }
    sync().await?;
    assert_eq!(describe(&differences().await?), []);
    assert_eq!(HopListener::query().count().await?, 3);

    Ok(())
}

#[laravel::test]
async fn a_router_only_answers_with_the_right_password(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let refusing = |request: &Request| match request.header("authorization") {
        Some("Basic bGF5ZXI4OnJhaGFzaWE=") => client::response().json(json!({ "name": "MikroTik" })),
        _ => client::response()
            .status(401)
            .json(json!({ "error": 401, "message": "Unauthorized" })),
    };
    let input = |token: &str| json!({ "source": "mikrotik", "name": "Router kantor", "address": "192.168.1.1", "token": token });

    {
        let _http = client::fake().with("192.168.1.1/rest/*", refusing);
        // One without a password can't be right, and isn't even tried...
        for token in ["layer8:salah", "layer8"] {
            app.post("/linked-accounts")
                .json(input(token))
                .acting_as(&user)
                .await
                .assert_invalid(&["token"]);
        }
    }
    assert_eq!(LinkedAccount::query().count().await?, 0);

    {
        let _http = mikrotik(mikrotik_rules());
        app.post("/linked-accounts")
            .json(input("layer8:rahasia"))
            .acting_as(&user)
            .await
            .assert_redirect()
            .assert_valid(&[]);
    }
    let _http = client::fake().with("192.168.1.1/rest/*", refusing);
    let mut account = LinkedAccount::query().first_or_fail().await?;
    update!(account {
        token: crypt::encrypt_string("layer8:salah")?
    })
    .await?;
    let before = differences().await?.len();
    sync_accounts().await?;

    let account = LinkedAccount::query().first_or_fail().await?;
    assert_eq!(account.failure, Some(SyncFailure::Unauthorized));
    assert_eq!(account.address.as_deref(), Some("https://192.168.1.1"));
    assert_eq!(differences().await?.len(), before);

    Ok(())
}
