use app::actions::{apply_differences, apply_safe_differences, sync_accounts};
use app::graph::{Difference, DifferenceKind, Graph, Path, PathStatus, ProblemCode, StepNote};
use app::models::{
    ComputeCategory, ComputeNode, DnsRecord, EntityType, Hop, HopCategory, HopListener, HopRule, Ip, Lifecycle,
    LinkedAccount, Policy, PolicyAttachment, ServerConnection, Source, Subdomain, SyncFailure, User,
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
    path.steps.iter().map(|step| step.label.text.as_str()).collect()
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
    mikrotik_besides(client::fake(), rules)
}

fn mikrotik_besides(answers: HttpFake, rules: serde_json::Value) -> HttpFake {
    answers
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
    opnsense_besides(client::fake())
}

/// An OPNsense that answers these requests differently.
fn opnsense_besides(answers: HttpFake) -> HttpFake {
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

    answers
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
            json!({ "total": 3, "rowCount": 3, "current": 1, "rows": [
                { "uuid": "1", "enabled": "1", "name": "web_server", "type": "host", "content": "192.168.1.20", "description": "" },
                { "uuid": "2", "enabled": "1", "name": "web_ports", "type": "port", "content": "80\n443", "description": "" },
                { "uuid": "3", "enabled": "1", "name": "kantor_net", "type": "network", "content": "198.51.100.0/24", "description": "" },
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
        path.steps.last().map(|step| step.label.text.as_str()),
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

/// What a pfSense answers, which writes what someone called an interface in capitals, but only in its status.
fn pfsense(wan: &str) -> HttpFake {
    pfsense_besides(client::fake(), wan)
}

/// A pfSense that answers these requests differently.
fn pfsense_besides(answers: HttpFake, wan: &str) -> HttpFake {
    let answer = |data: serde_json::Value| json!({ "code": 200, "status": "ok", "response_id": "SUCCESS", "message": "", "data": data });

    answers
        .with(
            "192.168.1.1/api/v2/firewall/nat/port_forwards",
            answer(json!([
                { "id": 0, "interface": "Internet", "ipprotocol": "inet", "protocol": "tcp/udp", "source": "any", "source_port": null, "destination": "Internet:ip", "destination_port": "https", "target": "192.168.1.20", "local_port": "8443", "disabled": false, "nordr": false, "nosync": false, "descr": "Situs", "natreflection": null, "associated_rule_id": "" },
                { "id": 1, "interface": "Internet", "ipprotocol": "inet", "protocol": "any", "source": "any", "source_port": null, "destination": "Internet:ip", "destination_port": null, "target": "server_dmz", "local_port": null, "disabled": false, "nordr": false, "nosync": false, "descr": "", "natreflection": null, "associated_rule_id": "" },
                { "id": 2, "interface": "Internet", "ipprotocol": "inet", "protocol": "tcp", "source": "any", "source_port": null, "destination": "Internet:ip", "destination_port": "22", "target": "192.168.1.20", "local_port": "22", "disabled": true, "nordr": false, "nosync": false, "descr": "", "natreflection": null, "associated_rule_id": "" },
                { "id": 3, "interface": "SEMUA_WAN", "ipprotocol": "inet", "protocol": "tcp", "source": "any", "source_port": null, "destination": "Internet:ip", "destination_port": "2222", "target": "192.168.1.20", "local_port": "22", "disabled": false, "nordr": false, "nosync": false, "descr": "", "natreflection": null, "associated_rule_id": "" },
            ])),
        )
        .with(
            "192.168.1.1/api/v2/status/interfaces",
            answer(json!([
                { "id": 0, "name": "wan", "descr": "INTERNET", "hwif": "igb0", "status": "up", "ipaddr": wan, "subnet": "255.255.255.0" },
                { "id": 1, "name": "lan", "descr": "LAN", "hwif": "igb1", "status": "up", "ipaddr": "192.168.1.1", "subnet": "255.255.255.0" },
                { "id": 2, "name": "opt1", "descr": "CADANGAN", "hwif": "igb2", "status": "no carrier", "ipaddr": "", "subnet": "" },
            ])),
        )
        .with(
            "192.168.1.1/api/v2/interface/groups",
            answer(json!([
                { "id": 0, "ifname": "SEMUA_WAN", "members": ["Internet", "Cadangan"], "descr": "" },
                { "id": 1, "ifname": "DALAM", "members": ["LAN"], "descr": "" },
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
            ("203.0.113.10:2222", "tcp://192.168.1.20:22"),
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
async fn a_pfsense_can_keep_its_groups_to_itself(_app: Application) -> laravel::Result<()> {
    link(Source::Pfsense, "kunci-api").await?;
    let groups = |status: u16| {
        let refusal = client::response()
            .status(status)
            .json(json!({ "code": status, "data": [] }));
        let answers = client::fake().with("192.168.1.1/api/v2/interface/groups", refusal);

        pfsense_besides(answers, "203.0.113.10")
    };
    let recorded = [
        ("203.0.113.10:*", "tcp://192.168.1.30"),
        ("203.0.113.10:443", "tcp://192.168.1.20:8443"),
        ("203.0.113.10:443", "udp://192.168.1.20:8443"),
    ];

    // Everything that isn't about a group is still known...
    {
        let _http = groups(403);
        sync().await?;
        assert_eq!(LinkedAccount::query().first_or_fail().await?.failure, None);
        assert_eq!(pairs(&open_ports().await?), recorded);
    }
    {
        let _http = pfsense("203.0.113.10");
        sync().await?;
        assert_eq!(open_ports().await?.len(), recorded.len() + 1);
    }

    // ...while an answer that got lost says nothing about them.
    let _http = groups(500);
    sync().await?;
    assert_eq!(open_ports().await?.len(), recorded.len() + 1);
    assert_eq!(describe(&differences().await?), []);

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
            ("*:2222", "tcp://192.168.1.20:22"),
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
    assert_eq!(HopListener::query().count().await?, 4);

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

/// The policies on the router that are in use, by name.
async fn firewall() -> laravel::Result<Vec<String>> {
    let graph = Graph::load().await?;
    let router = graph
        .hops
        .iter()
        .find(|hop| hop.category == HopCategory::Forwarding)
        .expect("the router is recorded");
    let mut names: Vec<String> = graph
        .attachments
        .iter()
        .filter(|attachment| attachment.target_type == EntityType::Hop && attachment.target_id == router.id)
        .filter_map(|attachment| graph.find::<Policy>(attachment.policy_id))
        .filter(|policy| policy.lifecycle == Lifecycle::Active)
        .map(|policy| policy.name.clone())
        .collect();
    names.sort();

    Ok(names)
}

async fn notes_of(name: &str) -> laravel::Result<String> {
    Ok(Policy::query()
        .filter(Policy::name.eq(name))
        .first_or_fail()
        .await?
        .notes)
}

/// Follows the firewall of a router while it's read again and again, changes, and can no longer be read.
/// The fake answers the rules, or refuses to when there are none.
async fn follow_firewall(
    fake: impl Fn(Option<serde_json::Value>) -> HttpFake,
    rules: serde_json::Value,
    recorded: &[&str],
    changed: serde_json::Value,
    gone: &[&str],
    kept: &[&str],
) -> laravel::Result<()> {
    {
        let _http = fake(Some(rules));
        sync().await?;
        assert_eq!(firewall().await?, recorded);

        // Nothing is left to say about it, however often it's asked...
        sync().await?;
        sync().await?;
        assert_eq!(describe(&differences().await?), []);
        assert_eq!(firewall().await?, recorded);
    }

    let router = Hop::query()
        .filter(Hop::category.eq(HopCategory::Forwarding))
        .first_or_fail()
        .await?;
    let by_hand = create!(Policy {
        name: "SSH hanya dari VPN",
        category: "firewall",
    })
    .await?;
    create!(PolicyAttachment {
        policy: &by_hand,
        target_type: EntityType::Hop,
        target_id: router.id,
    })
    .await?;

    {
        let _http = fake(Some(changed));
        sync().await?;

        // A rule that changed is followed, while one that is gone is left to a person...
        let found = differences().await?;
        let expected: Vec<_> = gone.iter().map(|name| (DifferenceKind::Gone, *name, None)).collect();
        assert_eq!(describe(&found), expected);
        assert_eq!(Policy::query().count().await?, recorded.len() as u64 + 1);

        let keys: Vec<_> = found.into_iter().map(|difference| difference.key).collect();
        assert_eq!(apply_differences(&keys).await?, gone.len());
        assert_eq!(firewall().await?, kept);
        assert_eq!(describe(&differences().await?), []);
    }

    // A router that may no longer show its rules still says which ports it opens...
    let ports = open_ports().await?;
    let _http = fake(None);
    sync().await?;
    assert_eq!(LinkedAccount::query().first_or_fail().await?.failure, None);
    assert_eq!(describe(&differences().await?), []);
    assert_eq!(firewall().await?, kept);
    assert_eq!(open_ports().await?, ports);
    assert!(!ports.is_empty());

    Ok(())
}

fn mikrotik_filter() -> serde_json::Value {
    let rule = |id: &str, chain: &str, action: &str, fields: serde_json::Value| {
        let mut rule = json!({
            ".id": id, "chain": chain, "action": action, "bytes": "0", "packets": "0", "disabled": "false",
            "dynamic": "false", "invalid": "false", "log": "false", "log-prefix": "",
        });
        for (key, value) in fields.as_object().expect("fields") {
            rule[key.as_str()] = value.clone();
        }
        rule
    };

    json!([
        rule(
            "*1",
            "input",
            "accept",
            json!({ "protocol": "icmp", "comment": "defconf: accept ICMP after RAW" })
        ),
        rule(
            "*2",
            "input",
            "accept",
            json!({ "connection-state": "established,related,untracked", "comment": "defconf: accept established,related,untracked" })
        ),
        rule(
            "*3",
            "input",
            "accept",
            json!({ "protocol": "tcp", "dst-port": "8291", "src-address": "198.51.100.0/24", "in-interface-list": "WAN", "comment": "WinBox kantor" })
        ),
        rule(
            "*4",
            "input",
            "drop",
            json!({ "in-interface-list": "!LAN", "comment": "defconf: drop all not coming from LAN" })
        ),
        rule(
            "*5",
            "forward",
            "fasttrack-connection",
            json!({ "connection-state": "established,related", "hw-offload": "true", "comment": "defconf: fasttrack" })
        ),
        rule(
            "*6",
            "forward",
            "accept",
            json!({ "connection-state": "established,related,untracked", "comment": "defconf: accept established,related,untracked" })
        ),
        rule(
            "*7",
            "forward",
            "drop",
            json!({ "connection-state": "invalid", "comment": "defconf: drop invalid" })
        ),
        rule(
            "*8",
            "forward",
            "accept",
            json!({ "protocol": "tcp", "dst-port": "22", "src-address-list": "kantor", "dst-address": "192.168.1.30", "in-interface-list": "WAN", "comment": "SSH dari kantor" })
        ),
        rule(
            "*9",
            "forward",
            "drop",
            json!({ "src-address": "203.0.113.200", "in-interface": "ether1", "connection-state": "new" })
        ),
        rule(
            "*A",
            "forward",
            "accept",
            json!({ "out-interface-list": "WAN", "comment": "Ke internet" })
        ),
        rule("*B", "forward", "accept", json!({ "in-interface-list": "LAN" })),
        rule(
            "*C",
            "forward",
            "accept",
            json!({ "protocol": "tcp", "dst-port": "3389", "disabled": "true" })
        ),
        rule(
            "*D",
            "input",
            "accept",
            json!({ "protocol": "udp", "dst-port": "53", "in-interface": "ether1", "time": "8h-17h,mon,tue,wed,thu,fri" })
        ),
        rule(
            "*E",
            "forward",
            "jump",
            json!({ "jump-target": "tamu", "in-interface-list": "WAN" })
        ),
        rule(
            "*F",
            "forward",
            "drop",
            json!({ "connection-state": "new", "connection-nat-state": "!dstnat", "in-interface-list": "WAN", "comment": "defconf: drop all from WAN not DSTNATed" })
        ),
        rule(
            "*10",
            "forward",
            "drop",
            json!({ "src-address-list": "no_forward_ipv4", "comment": "defconf: drop bad forward IPs" })
        ),
    ])
}

/// A list of its own, in which the IDs start over.
fn mikrotik_ipv6_filter() -> serde_json::Value {
    json!([
        {
            ".id": "*1", "chain": "forward", "action": "accept", "disabled": "false", "dynamic": "false",
            "connection-state": "established,related,untracked",
            "comment": "defconf: accept established,related,untracked",
        },
        {
            ".id": "*2", "chain": "forward", "action": "drop", "disabled": "false", "dynamic": "false",
            "protocol": "icmpv6", "hop-limit": "equal:1", "comment": "defconf: rfc4890 drop hop-limit=1",
        },
        {
            ".id": "*3", "chain": "forward", "action": "accept", "disabled": "false", "dynamic": "false",
            "protocol": "tcp", "dst-port": "443", "dst-address": "2001:db8::20/128", "in-interface-list": "WAN",
            "comment": "Situs",
        },
        {
            ".id": "*4", "chain": "forward", "action": "drop", "disabled": "false", "dynamic": "false",
            "in-interface-list": "!LAN", "comment": "defconf: drop everything else not coming from LAN",
        },
    ])
}

#[laravel::test]
async fn the_firewall_of_a_mikrotik_is_recorded_on_the_router(_app: Application) -> laravel::Result<()> {
    link(Source::Mikrotik, "layer8:rahasia").await?;
    let fake = |filter: Option<serde_json::Value>| match filter {
        Some(rules) => mikrotik(mikrotik_rules())
            .with("192.168.1.1/rest/ip/firewall/filter", rules)
            .with("192.168.1.1/rest/ipv6/firewall/filter", mikrotik_ipv6_filter()),
        None => mikrotik(mikrotik_rules()).with("192.168.1.1/rest/ip*/firewall/filter", 403),
    };
    let mut changed = mikrotik_filter();
    changed[2]["dst-port"] = json!("8728");
    changed[7]["disabled"] = json!("true");
    changed.as_array_mut().expect("rules").remove(8);

    follow_firewall(
        fake,
        mikrotik_filter(),
        &[
            "Router kantor #1: Izinkan tcp port 8291 dari 198.51.100.0/24 ke router ini",
            "Router kantor #2: Blokir semua dari mana saja ke router ini",
            "Router kantor #3: Izinkan tcp port 22 dari kantor ke 192.168.1.30",
            "Router kantor #4: Blokir semua dari 203.0.113.200 ke jaringan di belakangnya",
            "Router kantor #5: Izinkan udp port 53 dari mana saja ke router ini",
            "Router kantor #6: Blokir semua dari mana saja ke jaringan di belakangnya",
            "Router kantor #7: Izinkan tcp port 443 lewat IPv6 dari mana saja ke 2001:db8::20/128",
            "Router kantor #8: Blokir semua lewat IPv6 dari mana saja ke jaringan di belakangnya",
        ],
        changed,
        &[
            "Router kantor #3: Izinkan tcp port 22 dari kantor ke 192.168.1.30",
            "Router kantor #4: Blokir semua dari 203.0.113.200 ke jaringan di belakangnya",
        ],
        &[
            "Router kantor #1: Izinkan tcp port 8728 dari 198.51.100.0/24 ke router ini",
            "Router kantor #2: Blokir semua dari mana saja ke router ini",
            "Router kantor #3: Izinkan udp port 53 dari mana saja ke router ini",
            "Router kantor #4: Blokir semua dari mana saja ke jaringan di belakangnya",
            "Router kantor #5: Izinkan tcp port 443 lewat IPv6 dari mana saja ke 2001:db8::20/128",
            "Router kantor #6: Blokir semua lewat IPv6 dari mana saja ke jaringan di belakangnya",
            "SSH hanya dari VPN",
        ],
    )
    .await?;

    // What isn't put in words is still named, so the rule doesn't look as if it let in more...
    assert_eq!(
        notes_of("Router kantor #3: Izinkan udp port 53 dari mana saja ke router ini").await?,
        "Router memeriksa aturannya dari atas, dan aturan pertama yang cocok yang menentukan.\n\
         Cuma berlaku untuk IPv4.\n\
         Aturan ini juga memeriksa hal lain yang tidak dijabarkan di sini: time=8h-17h,mon,tue,wed,thu,fri"
    );
    assert_eq!(
        notes_of("Router kantor #1: Izinkan tcp port 8728 dari 198.51.100.0/24 ke router ini").await?,
        "Router memeriksa aturannya dari atas, dan aturan pertama yang cocok yang menentukan.\n\
         Cuma berlaku untuk IPv4.\n\
         Keterangan di router: WinBox kantor"
    );

    Ok(())
}

/// What an OPNsense answers about its interface that faces the internet, in the order that it checks them.
fn opnsense_filter() -> serde_json::Value {
    let filled = |mut rule: serde_json::Value, fields: serde_json::Value| {
        for (key, value) in fields.as_object().expect("fields") {
            rule[key.as_str()] = value.clone();
        }
        rule
    };
    let rule = |id: u8, action: &str, interface: &str, fields: serde_json::Value| {
        let rule = json!({
            "uuid": format!("2f0c7c1e-0000-4000-8000-00000000000{id}"), "enabled": "1", "sequence": "100",
            "sort_order": format!("400000.000010{id}"), "action": action, "%action": "Pass", "quick": "1",
            "interface": interface, "%interface": "Internet", "interfacenot": "0", "direction": "in",
            "%direction": "In", "ipprotocol": "inet", "%ipprotocol": "IPv4", "protocol": "any", "source_net": "any",
            "source_not": "0", "source_port": "", "destination_net": "any", "destination_not": "0",
            "destination_port": "", "icmptype": "", "icmp6type": "", "gateway": "", "log": "0", "description": "",
            "sched": "", "categories": "",
        });
        filled(rule, fields)
    };
    // The ones from before 26.1 name the interface the way that someone called it, and leave out more...
    // Their ID is made out of what they say, so only the moment that they were made stays the same...
    let older = |uuid: &str, action: &str, fields: serde_json::Value| {
        let rule = json!({
            "uuid": uuid, "enabled": "1", "sort_order": "400000.1000009", "action": action, "%action": "Pass",
            "interface": "Internet", "direction": "in", "%direction": "In", "ipprotocol": "inet",
            "%ipprotocol": "IPv4", "protocol": "", "%protocol": "", "statetype": "keep", "source_net": "any",
            "source_not": "0", "source_port": "", "destination_net": "any", "destination_not": "0",
            "destination_port": "", "description": "", "legacy": true, "is_automatic": false,
            "created": { "username": "root@192.168.1.5", "time": "1690000000.1234", "description": "made" },
            "updated": { "username": "root@192.168.1.5", "time": "1700000000.1", "description": "changed" },
        });
        filled(rule, fields)
    };
    let mut bogons = older(
        "02f4bab031b57d1e30553ce08e0ec131",
        "block",
        json!({ "source_net": "bogons", "description": "Block bogon IPv4 networks from Internet", "is_automatic": true }),
    );
    let own = bogons.as_object_mut().expect("rule");
    own.retain(|key, _| !["created", "updated"].contains(&key.as_str()));

    json!({ "total": 10, "rowCount": 10, "current": 1, "rows": [
        bogons,
        rule(1, "block", "wan,lan", json!({ "sort_order": "200000.0000100", "source_net": "198.51.100.66" })),
        rule(2, "pass", "wan", json!({ "sort_order": "200000.0000200", "direction": "out", "interfacenot": "0" })),
        rule(3, "block", "", json!({ "sort_order": "200000.0000300", "quick": "0", "ipprotocol": "inet46" })),
        rule(4, "block", "wan", json!({ "protocol": "TCP", "source_net": "kantor_net", "source_not": "1", "destination_net": "(self)", "destination_port": "https", "description": "Panel hanya dari kantor" })),
        rule(5, "pass", "wan", json!({ "protocol": "UDP", "destination_net": "wanip", "destination_port": "51820", "sched": "jam_kerja", "description": "WireGuard" })),
        rule(6, "pass", "wan", json!({ "ipprotocol": "inet6", "%ipprotocol": "IPv6", "protocol": "TCP", "destination_net": "2001:db8::20", "destination_port": "443" })),
        rule(7, "pass", "wan", json!({ "enabled": "0", "protocol": "TCP", "destination_port": "3389" })),
        older("8f14e45fceea167a5a36dedd4bea2543", "pass", json!({ "protocol": "tcp", "destination_net": "web_server", "destination_port": "web_ports", "description": "Situs" })),
        // This one says the same, and is a rule of its own...
        older("8f14e45fceea167a5a36dedd4bea2543", "pass", json!({ "sort_order": "400000.1000010", "protocol": "tcp", "destination_net": "web_server", "destination_port": "web_ports", "description": "Situs lagi", "created": { "username": "root@192.168.1.5", "time": "1690000100.5678" } })),
    ] })
}

const OPNSENSE_FILTER: &str = "192.168.1.1/api/firewall/filter/search_rule?*show_all=1*interface=wan*";

#[laravel::test]
async fn the_firewall_of_an_opnsense_is_recorded_on_the_router(_app: Application) -> laravel::Result<()> {
    link(Source::Opnsense, "kunci:rahasia").await?;
    let fake = |filter: Option<serde_json::Value>| match filter {
        Some(rules) => opnsense().with(OPNSENSE_FILTER, rules),
        None => opnsense().with(OPNSENSE_FILTER, 403),
    };
    let mut changed = opnsense_filter();
    changed["rows"][5]["enabled"] = json!("0");
    changed["rows"][8]["uuid"] = json!("45c48cce2e2d7fbdea1afc51c7c6ad26");
    changed["rows"][8]["destination_port"] = json!("8443");
    changed["rows"][8]["description"] = json!("Situs utama");
    changed["rows"].as_array_mut().expect("rules").remove(4);

    follow_firewall(
        fake,
        opnsense_filter(),
        &[
            "Router kantor #1: Blokir semua dari 198.51.100.66 ke jaringan di belakangnya",
            "Router kantor #2: Blokir semua dari mana saja ke jaringan di belakangnya",
            "Router kantor #3: Blokir tcp port 443 dari mana saja kecuali 198.51.100.0/24 ke router ini",
            "Router kantor #4: Izinkan udp port 51820 dari mana saja ke router ini",
            "Router kantor #5: Izinkan tcp port 443 lewat IPv6 dari mana saja ke 2001:db8::20",
            "Router kantor #6: Izinkan tcp port 80,443 dari mana saja ke 192.168.1.20",
            "Router kantor #7: Izinkan tcp port 80,443 dari mana saja ke 192.168.1.20",
        ],
        changed,
        &[
            "Router kantor #3: Blokir tcp port 443 dari mana saja kecuali 198.51.100.0/24 ke router ini",
            "Router kantor #4: Izinkan udp port 51820 dari mana saja ke router ini",
        ],
        &[
            "Router kantor #1: Blokir semua dari 198.51.100.66 ke jaringan di belakangnya",
            "Router kantor #2: Blokir semua dari mana saja ke jaringan di belakangnya",
            "Router kantor #3: Izinkan tcp port 443 lewat IPv6 dari mana saja ke 2001:db8::20",
            "Router kantor #4: Izinkan tcp port 8443 dari mana saja ke 192.168.1.20",
            "Router kantor #5: Izinkan tcp port 80,443 dari mana saja ke 192.168.1.20",
            "SSH hanya dari VPN",
        ],
    )
    .await?;
    assert_eq!(
        notes_of("Router kantor #4: Izinkan tcp port 8443 dari mana saja ke 192.168.1.20").await?,
        "Router memeriksa aturannya dari atas, dan aturan pertama yang cocok yang menentukan.\n\
         Cuma berlaku untuk IPv4.\n\
         Keterangan di router: Situs utama"
    );
    assert_eq!(
        notes_of("Router kantor #2: Blokir semua dari mana saja ke jaringan di belakangnya").await?,
        "Router memeriksa aturannya dari atas, dan aturan ini baru menentukan kalau tidak ada aturan sesudahnya \
         yang cocok."
    );

    Ok(())
}

/// Before 26.1, an OPNsense doesn't tell which ports it passes on, but it does tell about its firewall.
async fn follow_older_opnsense(rows: serde_json::Value, recorded: &[&str]) -> laravel::Result<()> {
    link(Source::Opnsense, "kunci:rahasia").await?;
    server_at("vm-web", "192.168.1.20").await?;
    {
        let _http = opnsense().with(OPNSENSE_FILTER, 403);
        sync().await?;
    }
    let ports = open_ports().await?;
    assert!(!ports.is_empty());

    let unknown = client::response()
        .status(404)
        .json(json!({ "errorMessage": "Endpoint not found" }));
    let _http = opnsense_besides(
        client::fake()
            .with("192.168.1.1/api/firewall/d_nat/search_rule?*", unknown)
            .with(
                OPNSENSE_FILTER,
                json!({ "total": 3, "rowCount": 3, "current": 1, "rows": rows }),
            ),
    );
    for _ in 0..2 {
        sync().await?;
        assert_eq!(LinkedAccount::query().first_or_fail().await?.failure, None);
        assert_eq!(firewall().await?, recorded);
        // What it can't tell isn't taken for gone...
        assert_eq!(open_ports().await?, ports);
        assert_eq!(describe(&differences().await?), []);
    }

    Ok(())
}

const OLDER_RULES: [&str; 2] = [
    "Router kantor #1: Blokir tcp port 22 dari mana saja ke router ini",
    "Router kantor #2: Izinkan tcp port 80,443 dari mana saja ke 192.168.1.20",
];

#[laravel::test]
async fn an_opnsense_from_before_26_1_still_shows_its_firewall(_app: Application) -> laravel::Result<()> {
    let floating = json!({
        "uuid": "2f0c7c1e-0000-4000-8000-000000000001", "enabled": "1", "sort_order": "200000.0000100",
        "action": "block", "%action": "Block", "quick": "1", "interface": "wan,lan", "%interface": "WAN,LAN",
        "interfacenot": "0", "direction": "in", "ipprotocol": "inet", "%ipprotocol": "IPv4", "protocol": "TCP",
        "source_net": "any", "source_not": "0", "source_port": "", "destination_net": "(self)",
        "destination_not": "0", "destination_port": "ssh", "description": "",
    });
    // This one is for every interface but the one to the internet, which is why it's in the answer there...
    let mut inverted = floating.clone();
    inverted["uuid"] = json!("2f0c7c1e-0000-4000-8000-000000000002");
    inverted["interface"] = json!("wan");
    inverted["interfacenot"] = json!("1");
    let from_page = json!({
        "uuid": "8f14e45fceea167a5a36dedd4bea2543", "enabled": "1", "sort_order": "400000.1000009",
        "action": "Pass", "interface": "WAN", "direction": "in", "ipprotocol": "IPv4", "protocol": "tcp",
        "source_net": "any", "source_not": "0", "source_port": "", "destination_net": "web_server",
        "destination_not": "0", "destination_port": "web_ports", "description": "Situs", "legacy": true,
        "is_automatic": false, "updated": { "username": "root@192.168.1.5", "time": "1700000000.1" },
    });
    // It's only in the answer during its hours...
    let mut scheduled = from_page.clone();
    scheduled["uuid"] = json!("c9f0f895fb98ab9159f51fd0297e236d");
    scheduled["sort_order"] = json!("400000.1000008");
    scheduled["sched"] = json!("jam_kerja");

    follow_older_opnsense(json!([floating, inverted, scheduled, from_page]), &OLDER_RULES).await
}

#[laravel::test]
async fn an_opnsense_from_before_25_7_still_shows_its_firewall(_app: Application) -> laravel::Result<()> {
    let floating = json!({
        "uuid": "2f0c7c1e-0000-4000-8000-000000000001", "enabled": "1", "sort_order": "200000.0000100",
        "action": "Block", "quick": "1", "interface": "WAN, LAN", "interfacenot": "0", "direction": "In",
        "ipprotocol": "IPv4", "protocol": "TCP", "source_net": "any", "source_not": "0", "source_port": "",
        "destination_net": "(self)", "destination_not": "0", "destination_port": "ssh", "description": "",
    });
    let from_page = json!({
        "uuid": "8f14e45fceea167a5a36dedd4bea2543", "enabled": "1", "sort_order": "400000.1000009",
        "action": "Pass", "interface": "WAN", "direction": "in", "ipprotocol": "IPv4", "protocol": "tcp",
        "source": { "any": "1" }, "destination": { "address": "web_server", "port": "web_ports" },
        "source_net": "", "source_port": "", "destination_net": "", "destination_port": "",
        "description": "Situs", "legacy": true,
        "updated": { "username": "root@192.168.1.5", "time": "1700000000.1" },
    });
    let mut automatic = from_page.clone();
    automatic["uuid"] = json!("02f4bab031b57d1e30553ce08e0ec131");
    automatic.as_object_mut().expect("rule").remove("updated");

    follow_older_opnsense(json!([automatic, floating, from_page]), &OLDER_RULES).await
}

#[laravel::test]
async fn an_opnsense_that_only_shows_some_rules_is_not_believed(_app: Application) -> laravel::Result<()> {
    let only_for_the_api = json!({
        "uuid": "2f0c7c1e-0000-4000-8000-000000000001", "enabled": "1", "sequence": "1", "action": "Block",
        "description": "",
    });

    follow_older_opnsense(json!([only_for_the_api]), &[]).await
}

fn pfsense_rules() -> Vec<serde_json::Value> {
    let rule = |tracker: u64, kind: &str, interfaces: &[&str], fields: serde_json::Value| {
        let mut rule = json!({
            "id": 0, "tracker": tracker, "type": kind, "interface": interfaces, "ipprotocol": "inet",
            "protocol": null, "icmptype": ["any"], "source": "any", "source_port": null, "destination": "any",
            "destination_port": null, "descr": "", "disabled": false, "log": false, "tag": null,
            "statetype": "keep state", "tcp_flags_any": false, "tcp_flags_out_of": null, "tcp_flags_set": null,
            "gateway": null, "sched": null, "dnpipe": null, "pdnpipe": null, "defaultqueue": null, "ackqueue": null,
            "floating": false, "quick": false, "direction": null, "associated_rule_id": null,
        });
        for (key, value) in fields.as_object().expect("fields") {
            rule[key.as_str()] = value.clone();
        }
        rule
    };
    vec![
        rule(
            1_700_000_001,
            "pass",
            &["Internet"],
            json!({ "protocol": "tcp/udp", "destination": "192.168.1.20", "destination_port": "8443", "descr": "NAT Situs", "associated_rule_id": "nat_5f0a1b2c3d4e5" }),
        ),
        rule(
            1_700_000_002,
            "block",
            &["Internet"],
            json!({ "protocol": "tcp", "source": "198.51.100.7", "destination": "Internet:ip", "destination_port": "22", "descr": "SSH ditutup" }),
        ),
        rule(
            1_700_000_003,
            "pass",
            &["Internet"],
            json!({ "protocol": "icmp", "icmptype": ["echoreq"], "destination": "(self)" }),
        ),
        rule(
            1_700_000_004,
            "pass",
            &["LAN"],
            json!({ "source": "LAN", "descr": "Default allow LAN to any rule" }),
        ),
        rule(
            1_700_000_005,
            "block",
            &["Internet", "LAN"],
            json!({ "floating": true, "quick": true, "direction": "in", "source": "198.51.100.66" }),
        ),
        rule(
            1_700_000_006,
            "pass",
            &["Internet"],
            json!({ "disabled": true, "protocol": "tcp", "destination_port": "3389" }),
        ),
        rule(
            1_700_000_007,
            "pass",
            &["Internet"],
            json!({ "ipprotocol": "inet6", "protocol": "tcp", "destination_port": "443" }),
        ),
        rule(
            1_700_000_008,
            "pass",
            &["SEMUA_WAN"],
            json!({ "floating": true, "direction": "any", "ipprotocol": "inet46", "protocol": "icmp" }),
        ),
        rule(
            1_700_000_009,
            "block",
            &["Internet"],
            json!({ "floating": true, "quick": true, "direction": "out" }),
        ),
        rule(
            1_700_000_010,
            "block",
            &["SEMUA_WAN"],
            json!({ "source": "198.51.100.77" }),
        ),
        rule(1_700_000_011, "pass", &["DALAM"], json!({ "source": "192.168.1.0/24" })),
        rule(
            1_700_000_012,
            "block",
            &["any"],
            json!({ "floating": true, "quick": true, "source": "198.51.100.88" }),
        ),
    ]
}

/// The IDs of pfSense are only the places in the list, unlike the tracker.
fn numbered(rules: Vec<serde_json::Value>) -> serde_json::Value {
    let rules = rules.into_iter().enumerate().map(|(id, mut rule)| {
        rule["id"] = json!(id);
        rule
    });

    json!(rules.collect::<Vec<_>>())
}

#[laravel::test]
async fn the_firewall_of_a_pfsense_is_recorded_on_the_router(_app: Application) -> laravel::Result<()> {
    link(Source::Pfsense, "kunci-api").await?;
    let answer = |data: serde_json::Value| json!({ "code": 200, "status": "ok", "response_id": "SUCCESS", "message": "", "data": data });
    let fake = |filter: Option<serde_json::Value>| {
        match filter {
        Some(rules) => pfsense("203.0.113.10").with("192.168.1.1/api/v2/firewall/rules", answer(rules)),
        None => pfsense("203.0.113.10").with(
            "192.168.1.1/api/v2/firewall/rules",
            client::response().status(403).json(json!({ "code": 403, "status": "forbidden", "response_id": "ENDPOINT_AUTHORIZATION_FAILED", "message": "", "data": [] })),
        ),
    }
    };
    let mut changed = pfsense_rules();
    changed[0]["destination_port"] = json!("9443");
    changed[2]["disabled"] = json!(true);
    changed.remove(1);

    follow_firewall(
        fake,
        numbered(pfsense_rules()),
        &[
            // Floating rules are checked first, and then the ones of groups, wherever they are in the list...
            "Router kantor #1: Blokir semua dari 198.51.100.66 ke jaringan di belakangnya",
            "Router kantor #2: Izinkan icmp dari mana saja ke jaringan di belakangnya",
            "Router kantor #3: Blokir semua dari 198.51.100.88 ke jaringan di belakangnya",
            "Router kantor #4: Blokir semua dari 198.51.100.77 ke jaringan di belakangnya",
            "Router kantor #5: Izinkan tcp/udp port 8443 dari mana saja ke 192.168.1.20",
            "Router kantor #6: Blokir tcp port 22 dari 198.51.100.7 ke router ini",
            "Router kantor #7: Izinkan icmp dari mana saja ke router ini",
            "Router kantor #8: Izinkan tcp port 443 lewat IPv6 dari mana saja ke jaringan di belakangnya",
        ],
        numbered(changed),
        &[
            "Router kantor #6: Blokir tcp port 22 dari 198.51.100.7 ke router ini",
            "Router kantor #7: Izinkan icmp dari mana saja ke router ini",
        ],
        &[
            "Router kantor #1: Blokir semua dari 198.51.100.66 ke jaringan di belakangnya",
            "Router kantor #2: Izinkan icmp dari mana saja ke jaringan di belakangnya",
            "Router kantor #3: Blokir semua dari 198.51.100.88 ke jaringan di belakangnya",
            "Router kantor #4: Blokir semua dari 198.51.100.77 ke jaringan di belakangnya",
            "Router kantor #5: Izinkan tcp/udp port 9443 dari mana saja ke 192.168.1.20",
            "Router kantor #6: Izinkan tcp port 443 lewat IPv6 dari mana saja ke jaringan di belakangnya",
            "SSH hanya dari VPN",
        ],
    )
    .await?;
    assert_eq!(
        notes_of("Router kantor #2: Izinkan icmp dari mana saja ke jaringan di belakangnya").await?,
        "Router memeriksa aturannya dari atas, dan aturan ini baru menentukan kalau tidak ada aturan sesudahnya \
         yang cocok."
    );

    Ok(())
}

/// The open ports that lead to a database, as far as those are a problem.
async fn open_databases() -> laravel::Result<Vec<String>> {
    let graph = Graph::load().await?;
    let problems = graph.problems(&graph.paths()).into_iter();

    Ok(problems
        .filter(|problem| problem.code == ProblemCode::DatabaseExposed)
        .map(|problem| problem.label)
        .collect())
}

#[laravel::test]
async fn a_database_is_only_open_when_a_router_lets_anyone_in(_app: Application) -> laravel::Result<()> {
    link(Source::Mikrotik, "layer8:rahasia").await?;
    let office = json!({ "src-address": "198.51.100.0/24" });
    let block = |fields: serde_json::Value| merged(json!({ "action": "drop", "in-interface-list": "WAN" }), fields);
    let accept = |fields: serde_json::Value| merged(json!({ "action": "accept" }), fields);

    for (name, from, filter, is_open) in [
        ("without a filter", json!({}), vec![], true),
        ("passed on from an office", office.clone(), vec![], false),
        (
            "passed on from everywhere",
            json!({ "src-address": "0.0.0.0/0" }),
            vec![],
            true,
        ),
        (
            "passed on from a list but for one address",
            json!({ "src-address": "!198.51.100.7", "src-address-list": "kantor" }),
            vec![],
            false,
        ),
        (
            "passed on from a list",
            json!({ "src-address-list": "kantor" }),
            vec![],
            false,
        ),
        (
            "passed on for all but a list",
            json!({ "src-address-list": "!blokir" }),
            vec![],
            true,
        ),
        (
            "passed on from a VPN",
            json!({ "ipsec-policy": "in,ipsec" }),
            vec![],
            false,
        ),
        (
            "passed on for all but a VPN",
            json!({ "ipsec-policy": "in,none" }),
            vec![],
            true,
        ),
        ("everything else blocked", json!({}), vec![block(json!({}))], false),
        (
            "the filter that a router comes with",
            json!({}),
            vec![block(json!({ "connection-nat-state": "!dstnat" }))],
            true,
        ),
        (
            "only let in when it was passed on",
            json!({}),
            vec![
                accept(json!({ "connection-nat-state": "dstnat", "in-interface-list": "WAN" })),
                block(json!({})),
            ],
            true,
        ),
        (
            "let in from an office",
            json!({}),
            vec![
                accept(merged(office.clone(), json!({ "protocol": "tcp", "dst-port": "5432" }))),
                block(json!({})),
            ],
            false,
        ),
        (
            "let in before the rest is blocked",
            json!({}),
            vec![
                accept(json!({ "protocol": "tcp", "dst-port": "5000-6000", "dst-address": "192.168.1.0/24" })),
                block(json!({})),
            ],
            true,
        ),
        (
            "someone else blocked",
            json!({}),
            vec![block(json!({ "src-address": "203.0.113.200" }))],
            true,
        ),
        (
            "another port blocked",
            json!({}),
            vec![block(json!({ "protocol": "tcp", "dst-port": "3306" }))],
            true,
        ),
        (
            "another server blocked",
            json!({}),
            vec![block(json!({ "dst-address": "192.168.1.30" }))],
            true,
        ),
        (
            "a list of servers blocked",
            json!({}),
            vec![block(json!({ "dst-address-list": "server" }))],
            false,
        ),
        (
            "let in for some and blocked for a list of servers",
            json!({}),
            vec![
                accept(json!({ "protocol": "tcp", "dst-port": "5432", "dst-address-list": "server" })),
                block(json!({ "src-address-list": "blokir" })),
            ],
            true,
        ),
    ] {
        let forward = json!({
            ".id": "*1", "action": "dst-nat", "chain": "dstnat", "dst-port": "15432", "in-interface-list": "WAN",
            "protocol": "tcp", "to-addresses": "192.168.1.20", "to-ports": "5432",
        });
        let filter: Vec<_> = filter
            .into_iter()
            .enumerate()
            .map(|(index, rule)| merged(rule, json!({ ".id": format!("*{index}"), "chain": "forward" })))
            .collect();
        let _http = mikrotik(json!([merged(forward, from)]))
            .with("192.168.1.1/rest/ip/firewall/filter", json!(filter))
            .with("192.168.1.1/rest/ipv6/firewall/filter", json!([]));
        sync().await?;

        let expected: &[&str] = if is_open { &["Router kantor :15432"] } else { &[] };
        assert_eq!(open_databases().await?, expected, "{name}");
    }

    Ok(())
}

fn merged(mut rule: serde_json::Value, fields: serde_json::Value) -> serde_json::Value {
    for (key, value) in fields.as_object().expect("fields") {
        rule[key.as_str()] = value.clone();
    }

    rule
}

#[laravel::test]
async fn a_router_without_a_public_address_or_a_filter_to_read_opens_nothing(_app: Application) -> laravel::Result<()> {
    link(Source::Mikrotik, "layer8:rahasia").await?;
    let forward = json!([{
        ".id": "*1", "action": "dst-nat", "chain": "dstnat", "dst-port": "5432", "in-interface": "ether1",
        "protocol": "tcp", "to-addresses": "192.168.1.20",
    }]);

    // The first one is of a provider that shares it among its customers, the other one of a modem...
    for wan in ["100.72.14.9/10", "192.168.100.2/24"] {
        let answers = client::fake().with(
            "192.168.1.1/rest/ip/address",
            json!([
                { ".id": "*1", "address": wan, "interface": "ether1" },
                { ".id": "*2", "address": "192.168.1.1/24", "interface": "bridge" },
            ]),
        );
        let _http = mikrotik_besides(answers.with("192.168.1.1/rest/ip/cloud", json!({})), forward.clone())
            .with("192.168.1.1/rest/ip/firewall/filter", json!([]))
            .with("192.168.1.1/rest/ipv6/firewall/filter", json!([]));
        sync().await?;
        assert!(open_databases().await?.is_empty(), "{wan}");
    }

    let _http = mikrotik(forward);
    sync().await?;
    assert!(open_databases().await?.is_empty(), "nobody may read the filter");

    Ok(())
}

#[laravel::test]
async fn a_port_that_opens_for_some_and_then_for_everyone_is_open(_app: Application) -> laravel::Result<()> {
    link(Source::Mikrotik, "layer8:rahasia").await?;
    let forward = |from: serde_json::Value| {
        let forward = json!({
            ".id": "*1", "action": "dst-nat", "chain": "dstnat", "dst-port": "5432", "in-interface-list": "WAN",
            "protocol": "tcp", "to-addresses": "192.168.1.20",
        });
        merged(forward, from)
    };
    let office = json!({ "src-address": "198.51.100.0/24" });
    // Everyone else gets to the website of another server...
    let website = json!({ "to-addresses": "192.168.1.30", "to-ports": "443" });
    let other_database = json!({ "to-addresses": "192.168.1.30" });

    for (rest, expected) in [
        (json!({}), &["Router kantor :5432"][..]),
        (website, &[]),
        (other_database, &["Router kantor :5432"]),
    ] {
        let _http = mikrotik(json!([forward(office.clone()), forward(rest)]))
            .with("192.168.1.1/rest/ip/firewall/filter", json!([]))
            .with("192.168.1.1/rest/ipv6/firewall/filter", json!([]));
        sync().await?;
        assert_eq!(open_databases().await?, expected);
    }

    Ok(())
}

#[laravel::test]
async fn an_opnsense_can_pass_a_database_on_for_some(_app: Application) -> laravel::Result<()> {
    link(Source::Opnsense, "kunci:rahasia").await?;
    let rule = |port: &str, source: &str, is_other: &str| {
        json!({
            "disabled": "0", "nordr": "0", "interface": "wan", "protocol": "tcp", "source.network": source,
            "source.not": is_other, "destination.network": "wanip", "destination.port": port, "destination.not": "0",
            "target": "192.168.1.20", "local-port": port, "descr": "",
        })
    };
    let rows = [
        rule("5432", "any", "0"),
        rule("3306", "kantor_net", "0"),
        rule("6379", "kantor_net", "1"),
        rule("27017", "kantor_luar", "0"),
    ];
    // The router doesn't tell what is in a list that it keeps up to date from elsewhere...
    let aliases = [
        json!({ "uuid": "3", "enabled": "1", "name": "kantor_net", "type": "network", "content": "198.51.100.0/24", "description": "" }),
        json!({ "uuid": "4", "enabled": "1", "name": "kantor_luar", "type": "external", "content": "", "description": "" }),
    ];
    let answers = client::fake()
        .with(
            "192.168.1.1/api/firewall/d_nat/search_rule?*",
            json!({ "total": 4, "rowCount": 4, "current": 1, "rows": rows }),
        )
        .with(
            "192.168.1.1/api/firewall/alias/search_item?*",
            json!({ "total": 2, "rowCount": 2, "current": 1, "rows": aliases }),
        )
        .with(OPNSENSE_FILTER, json!({ "rows": [{ "legacy": true }] }));
    let _http = opnsense_besides(answers);
    sync().await?;

    assert_eq!(open_databases().await?, ["Router kantor :5432", "Router kantor :6379"]);

    Ok(())
}

#[laravel::test]
async fn a_pfsense_can_pass_a_database_on_for_some(_app: Application) -> laravel::Result<()> {
    link(Source::Pfsense, "kunci").await?;
    let rule = |port: &str, source: &str| {
        json!({
            "interface": "Internet", "ipprotocol": "inet", "protocol": "tcp", "source": source,
            "destination": "Internet:ip", "destination_port": port, "target": "192.168.1.20", "local_port": port,
            "disabled": false, "nordr": false, "descr": "",
        })
    };
    let answers = client::fake().with(
        "192.168.1.1/api/v2/firewall/nat/port_forwards",
        json!({ "data": [rule("5432", "any"), rule("3306", "server_dmz"), rule("6379", "!server_dmz")] }),
    );
    let answers = answers.with("192.168.1.1/api/v2/firewall/rules", json!({ "data": [] }));
    let _http = pfsense_besides(answers, "203.0.113.10");
    sync().await?;

    assert_eq!(open_databases().await?, ["Router kantor :5432", "Router kantor :6379"]);

    Ok(())
}
