use app::actions::{apply_differences, read_servers, sync_accounts};
use app::graph::{DifferenceKind, Graph};
use app::models::{
    ComputeCategory, ComputeNode, HostType, Ip, Lifecycle, LinkedAccount, Relation, RelationType, ServerConnection,
    SshKey, SyncFailure, User,
};
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::{create, update};
use laravel::process::{self, Invocation, ProcessFake};
use laravel::testing::prelude::*;
use serde_json::Value;

const ANSWER: &str = "hostname VPS-1
cpus 2
memory 2048000
available 1024000
uptime 86400.51 1000.00
system Debian GNU/Linux 12 (bookworm)
virtualization kvm
address eth0 10.0.0.5/24
address docker0 172.17.0.1/16
disk udev 974576 0 /dev
disk /dev/vda1 40960000 10240000 /
disk /dev/vda15 129758 12484 /boot/efi
disk /dev/vdb 102400000 1024 /data
disk /dev/vdc 19568 19568 /mnt/settings
";

/// Answers like a server that identifies itself with this key.
fn ssh(host_key: &'static str) -> ProcessFake {
    process::fake().with("ssh *", move |process: &Invocation| {
        let option = |name: &str| {
            let mut arguments = process.arguments().iter().filter_map(|argument| argument.to_str());
            let argument = arguments.find_map(|argument| argument.strip_prefix(name));
            argument.unwrap_or_default().to_owned()
        };
        let path = option("-oUserKnownHostsFile=");
        let known = std::fs::read_to_string(&path).unwrap_or_default();

        match option("-oStrictHostKeyChecking=").as_str() {
            "accept-new" => std::fs::write(&path, host_key).expect("the file can be written"),
            _ if known == host_key => {}
            _ => {
                return process::result()
                    .exit_code(255)
                    .error_output("Host key verification failed.");
            }
        }

        process::result().output(ANSWER)
    })
}

fn refusing(reason: &'static str) -> ProcessFake {
    process::fake().with("ssh *", process::result().exit_code(255).error_output(reason))
}

fn connection(server: Option<u64>) -> Value {
    json!({ "compute_node_id": server, "host": "192.0.2.10", "port": 22, "username": "root" })
}

async fn specs(server: u64) -> laravel::Result<Value> {
    let graph = Graph::load().await?;
    let server = graph.find::<ComputeNode>(server).expect("the server exists");

    Ok(serde_json::to_value(graph.specs(server))?)
}

fn proxmox(resources: Value) -> HttpFake {
    client::fake()
        .with(
            "192.0.2.1:8006/api2/json/cluster/resources",
            move |request: &Request| {
                if request.has_header("authorization", "PVEAPIToken=layer8@pve!read=token") {
                    client::response().json(json!({ "data": resources }))
                } else {
                    client::response().status(401)
                }
            },
        )
        .with(
            "192.0.2.1:8006/api2/json/nodes/pve/qemu/101/agent/network-get-interfaces",
            json!({ "data": { "result": [
                { "name": "lo", "ip-addresses": [{ "ip-address": "127.0.0.1", "ip-address-type": "ipv4" }] },
                { "name": "eth0", "ip-addresses": [
                    { "ip-address": "10.0.0.8", "ip-address-type": "ipv4" },
                    { "ip-address": "fe80::1", "ip-address-type": "ipv6" },
                ] },
            ] } }),
        )
        .with(
            "192.0.2.1:8006/api2/json/nodes/pve/qemu/101/agent/get-osinfo",
            json!({ "data": { "result": { "pretty-name": "Ubuntu 24.04.1 LTS" } } }),
        )
        .with(
            "192.0.2.1:8006/api2/json/nodes/pve/lxc/102/interfaces",
            client::response().status(403),
        )
}

fn node() -> Value {
    json!({ "type": "node", "id": "node/pve", "node": "pve", "status": "online", "maxcpu": 16,
        "maxmem": 68719476736u64, "mem": 34359738368u64, "maxdisk": 100000000000u64, "disk": 25000000000u64, "uptime": 500 })
}

fn guests() -> Value {
    json!([
        node(),
        { "type": "qemu", "id": "qemu/101", "vmid": 101, "node": "pve", "name": "web", "status": "running", "template": 0,
            "maxcpu": 4, "maxmem": 8589934592u64, "mem": 4294967296u64, "maxdisk": 34359738368u64, "disk": 0, "uptime": 100 },
        { "type": "lxc", "id": "lxc/102", "vmid": 102, "node": "pve", "name": "web", "status": "running", "template": 0,
            "maxcpu": 1, "maxmem": 1073741824u64, "mem": 536870912u64, "maxdisk": 8589934592u64, "disk": 1073741824u64, "uptime": 100 },
        { "type": "qemu", "id": "qemu/900", "vmid": 900, "node": "pve", "name": "template", "status": "stopped", "template": 1 },
        { "type": "storage", "id": "storage/pve/local", "node": "pve", "maxdisk": 1 },
    ])
}

fn account(token: &str) -> Value {
    json!({ "source": "proxmox", "name": "Proxmox kantor", "address": "192.0.2.1", "token": token })
}

async fn apply_all() -> laravel::Result<()> {
    let differences = Graph::load().await?.compare().differences;
    let keys: Vec<_> = differences.into_iter().map(|difference| difference.key).collect();
    apply_differences(&keys).await?;

    Ok(())
}

async fn server(reference: &str) -> laravel::Result<ComputeNode> {
    ComputeNode::query()
        .filter(ComputeNode::provider_ref.eq(reference))
        .first_or_fail()
        .await
}

#[laravel::test]
async fn a_server_is_added_by_connecting_to_it(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let ssh = ssh("first");

    app.post("/server-connections")
        .json(connection(None))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    let server = ComputeNode::query().first_or_fail().await?;
    assert_eq!(server.name, "vps-1");
    assert_eq!(server.category, ComputeCategory::Host);
    assert_eq!(server.host_type, Some(HostType::Vps));
    assert_eq!(server.ownership, None);
    assert_eq!(server.recorded_public_ip(), Some("192.0.2.10"));
    assert_eq!(Ip::query().filter(Ip::address.eq("192.0.2.10")).count().await?, 1);

    let specs = specs(server.id).await?;
    assert_eq!(specs["source"], "SSH");
    assert_eq!(specs["cpus"], 2);
    assert_eq!(specs["memory"], 2048000 * 1024);
    assert_eq!(specs["memory_used"], 1024000 * 1024);
    assert_eq!(specs["system"], "Debian GNU/Linux 12 (bookworm)");
    assert_eq!(specs["addresses"], json!(["10.0.0.5"]));
    assert_eq!(
        specs["disks"],
        json!([
            { "mount": "/", "size": 40960000u64 * 1024, "used": 10240000u64 * 1024 },
            { "mount": "/data", "size": 102400000u64 * 1024, "used": 1024 * 1024 },
        ])
    );

    // Connecting to the same address again doesn't add it twice...
    app.post("/server-connections")
        .json(connection(None))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_eq!(ComputeNode::query().count().await?, 1);
    assert_eq!(ServerConnection::query().count().await?, 1);

    let private_key = SshKey::current().await?.decrypted()?;
    assert!(private_key.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----"));
    ssh.assert_ran_where(|process| {
        let arguments = process.arguments();

        arguments.iter().any(|argument| argument == "-lroot")
            && arguments.ends_with(&["--".into(), "192.0.2.10".into(), "sh".into()])
            && !process.command().contains("PRIVATE KEY")
    });

    Ok(())
}

#[laravel::test]
async fn servers_behind_one_address_are_told_apart_by_their_port(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _ssh = ssh("first");

    for port in [2201, 2202, 2201] {
        app.post("/server-connections")
            .json(json!({ "host": "192.0.2.10", "port": port, "username": "root" }))
            .acting_as(&user)
            .await
            .assert_valid(&[]);
    }

    assert_eq!(ComputeNode::query().count().await?, 2);
    assert_eq!(ServerConnection::query().count().await?, 2);

    Ok(())
}

#[laravel::test]
async fn a_server_from_proxmox_is_recognized_by_its_address(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _http = proxmox(guests());
    let _ssh = ssh("first");
    app.post("/linked-accounts")
        .json(account("layer8@pve!read=token"))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    apply_all().await?;
    let servers = ComputeNode::query().count().await?;

    app.post("/server-connections")
        .json(json!({ "host": "10.0.0.8", "port": 22, "username": "root" }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    assert_eq!(ComputeNode::query().count().await?, servers);
    let connection = ServerConnection::query().first_or_fail().await?;
    assert_eq!(connection.compute_node_id, server("qemu/101").await?.id);

    Ok(())
}

#[laravel::test]
async fn a_connected_server_is_recognized_when_proxmox_reports_it(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _http = proxmox(json!([node(), {
        "type": "qemu", "id": "qemu/101", "vmid": 101, "node": "pve", "name": "web", "status": "running", "template": 0,
        "maxcpu": 4, "maxmem": 8589934592u64, "maxdisk": 34359738368u64
    }]));
    let _ssh = process::fake().with(
        "ssh *",
        process::result().output(ANSWER.replace("10.0.0.5/24", "10.0.0.8/24")),
    );
    app.post("/server-connections")
        .json(json!({ "host": "vm.example.com", "port": 2201, "username": "root" }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    let connected = ComputeNode::query().first_or_fail().await?;

    app.post("/linked-accounts")
        .json(account("layer8@pve!read=token"))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    apply_all().await?;

    assert_eq!(server("qemu/101").await?.id, connected.id);

    Ok(())
}

#[laravel::test]
async fn a_server_that_refuses_the_key_is_not_connected(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    for (reason, field) in [
        ("root@192.0.2.10: Permission denied (publickey).", "username"),
        ("ssh: connect to host 192.0.2.10 port 22: Connection refused", "host"),
    ] {
        let _ssh = refusing(reason);

        app.post("/server-connections")
            .json(connection(None))
            .acting_as(&user)
            .await
            .assert_invalid(&[field]);
    }

    let mut option = connection(None);
    option["host"] = json!("-oProxyCommand=id");
    app.post("/server-connections")
        .json(option)
        .acting_as(&user)
        .await
        .assert_invalid(&["host"]);

    assert_eq!(ComputeNode::query().count().await?, 0);
    assert_eq!(ServerConnection::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn specs_survive_a_failure_and_a_change_of_the_server(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let server = create!(ComputeNode {
        name: "database",
        category: ComputeCategory::Host
    })
    .await?;

    {
        let _ssh = ssh("first");
        app.post("/server-connections")
            .json(connection(Some(server.id)))
            .acting_as(&user)
            .await
            .assert_valid(&[]);
        read_servers().await?;
        assert_eq!(ServerConnection::query().first_or_fail().await?.failure, None);
    }

    // Another server at the same address isn't given anything to run...
    let _ssh = ssh("second");
    read_servers().await?;
    let connection = ServerConnection::query().first_or_fail().await?;
    assert_eq!(connection.compute_node_id, server.id);
    assert_eq!(connection.failure, Some(SyncFailure::Untrusted));

    app.put(format!("/compute-nodes/{}", server.id))
        .json(json!({ "name": "database", "category": "host", "details": { "lifecycle": "active" } }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_eq!(specs(server.id).await?["cpus"], 2);

    app.delete(format!("/server-connections/{}", connection.id))
        .acting_as(&user)
        .await
        .assert_redirect();
    assert_eq!(specs(server.id).await?, Value::Null);

    Ok(())
}

#[laravel::test]
async fn a_decommissioned_server_is_left_alone(_app: Application) -> laravel::Result<()> {
    let server = create!(ComputeNode {
        name: "old",
        category: ComputeCategory::Host,
        lifecycle: Lifecycle::Decommissioned,
    })
    .await?;
    create!(ServerConnection {
        compute_node_id: server.id,
        host: "192.0.2.10",
        port: 22_u16,
        username: "root"
    })
    .await?;
    let ssh = ssh("first");

    read_servers().await?;

    ssh.assert_nothing_ran();

    Ok(())
}

#[laravel::test]
async fn proxmox_reports_its_nodes_and_what_runs_on_them(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    {
        let _http = proxmox(guests());
        app.post("/linked-accounts")
            .json(account("layer8@pve!read=token"))
            .acting_as(&user)
            .await
            .assert_valid(&[]);
        apply_all().await?;
        assert!(Graph::load().await?.compare().differences.is_empty());
    }

    let account = LinkedAccount::query().first_or_fail().await?;
    assert_eq!(account.address.as_deref(), Some("https://192.0.2.1:8006"));

    // Two servers may have the same name...
    let (pve, mut web, container) = (
        server("node/pve").await?,
        server("qemu/101").await?,
        server("lxc/102").await?,
    );
    assert_eq!(ComputeNode::query().count().await?, 3);
    assert_eq!(pve.host_type, Some(HostType::BareMetal));
    assert_eq!(web.host_type, Some(HostType::Vm));

    let graph = Graph::load().await?;
    for guest in [&web, &container] {
        let hosts: Vec<_> = graph.related(guest, RelationType::RunsOn).collect();
        assert_eq!(hosts, [(&pve).into()]);
    }

    let specs = specs(web.id).await?;
    assert_eq!(specs["source"], "Proxmox kantor");
    assert_eq!(specs["cpus"], 4);
    assert_eq!(specs["system"], "Ubuntu 24.04.1 LTS");
    assert_eq!(specs["addresses"], json!(["10.0.0.8"]));
    assert_eq!(
        specs["disks"],
        json!([{ "mount": null, "size": 34359738368u64, "used": null }])
    );

    // A new name in the inventory doesn't make it another server, and one that was moved or deleted is noticed...
    update!(web { name: "Toko" }).await?;
    let (mut second, mut guest) = (node(), guests()[1].clone());
    second["id"] = json!("node/pve2");
    second["node"] = json!("pve2");
    guest["node"] = json!("pve2");
    let _http = proxmox(json!([node(), second, guest]));
    sync_accounts().await?;

    let differences = Graph::load().await?.compare().differences;
    let found: Vec<_> = differences
        .iter()
        .map(|difference| (difference.kind, difference.label.as_str()))
        .collect();
    assert_eq!(
        found,
        [(DifferenceKind::Missing, "pve2"), (DifferenceKind::Gone, "web")]
    );

    apply_all().await?;
    apply_all().await?;
    let host = server("node/pve2").await?;
    let hosts = Relation::query()
        .filter(Relation::rel_type.eq(RelationType::RunsOn) & Relation::from_id.eq(web.id))
        .pluck(Relation::to_id)
        .await?;
    assert_eq!(hosts, [host.id]);
    assert_eq!(server("lxc/102").await?.lifecycle, Lifecycle::Decommissioned);

    Ok(())
}

/// A guest reports its own addresses, so whoever runs it can report anything, such as an option for `ssh`.
#[laravel::test]
async fn what_a_guest_reports_that_isnt_an_address_is_left_out(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let guests = json!([
        node(),
        { "type": "qemu", "id": "qemu/101", "vmid": 101, "node": "pve", "name": "web", "status": "running", "template": 0, "uptime": 100 },
        { "type": "lxc", "id": "lxc/102", "vmid": 102, "node": "pve", "name": "db", "status": "running", "template": 0, "uptime": 100 },
    ]);
    let _http = client::fake()
        .with("192.0.2.1:8006/api2/json/cluster/resources", json!({ "data": guests }))
        .with(
            "192.0.2.1:8006/api2/json/nodes/pve/qemu/101/agent/network-get-interfaces",
            json!({ "data": { "result": [
                { "name": "eth0", "ip-addresses": [
                    { "ip-address": "-oProxyCommand=touch layer8-pwned", "ip-address-type": "ipv4" },
                    { "ip-address": "10.0.0.300", "ip-address-type": "ipv4" },
                    { "ip-address": "10.0.0.8", "ip-address-type": "ipv4" },
                ] },
            ] } }),
        )
        .with(
            "192.0.2.1:8006/api2/json/nodes/pve/qemu/101/agent/get-osinfo",
            client::response().status(403),
        )
        .with(
            "192.0.2.1:8006/api2/json/nodes/pve/lxc/102/interfaces",
            json!({ "data": [
                { "name": "eth0", "inet": "-oProxyCommand=touch layer8-pwned/24" },
                { "name": "eth1", "inet": "10.0.0.9/24" },
            ] }),
        );
    app.post("/linked-accounts")
        .json(account("layer8@pve!read=token"))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    apply_all().await?;

    assert_eq!(
        specs(server("qemu/101").await?.id).await?["addresses"],
        json!(["10.0.0.8"])
    );
    assert_eq!(
        specs(server("lxc/102").await?.id).await?["addresses"],
        json!(["10.0.0.9"])
    );

    Ok(())
}

#[laravel::test]
async fn a_proxmox_token_must_work_where_it_is_used(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    {
        let _http = proxmox(json!([{ "type": "node", "id": "node/pve", "node": "pve", "status": "online" }]));

        for token in ["layer8@pve!read=wrong", "layer8@pve!read=token"] {
            app.post("/linked-accounts")
                .json(account(token))
                .acting_as(&user)
                .await
                .assert_invalid(&["token"]);
        }

        let mut elsewhere = account("layer8@pve!read=token");
        elsewhere["address"] = json!("http://192.0.2.1:8006");
        app.post("/linked-accounts")
            .json(elsewhere)
            .acting_as(&user)
            .await
            .assert_invalid(&["address"]);
    }

    let _http = proxmox(guests());
    app.post("/linked-accounts")
        .json(account("layer8@pve!read=token"))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    let id = LinkedAccount::query().first_or_fail().await?.id;

    app.put(format!("/linked-accounts/{id}"))
        .json(json!({ "name": "Proxmox kantor", "address": "https://203.0.113.9" }))
        .acting_as(&user)
        .await
        .assert_invalid(&["token"]);
    app.put(format!("/linked-accounts/{id}"))
        .json(json!({ "name": "Proxmox", "address": "https://192.0.2.1:8006" }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    Ok(())
}
