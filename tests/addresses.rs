use std::collections::HashMap;

use app::actions::{delete_entity, relate, restore_entity};
use app::graph::{Graph, ProblemCode, StepNote};
use app::models::{
    App, Change, ChangeAction, Client, ComputeCategory, ComputeNode, Deployment, DnsRecord, Environment, Hop,
    HopCategory, HopListener, HopRule, Ip, Lifecycle, Network, Project, RelationType, StackTemplate, Subdomain, User,
    Workload,
};
use app::sources::is_public;
use app::topology::build_topology;
use laravel::db::{self, col, values};
use laravel::model::{create, update};
use laravel::process;
use laravel::testing::prelude::*;

struct Place {
    network: Network,
    project: Project,
}

async fn place(name: &str) -> laravel::Result<Place> {
    let client = create!(Client { name }).await?;
    let project = create!(Project::factory() { client: &client }).await?;
    let network = create!(Network {
        name: format!("LAN {name}"),
        cidr: "10.0.0.0/24"
    })
    .await?;
    relate(&network, RelationType::BelongsToProject, &project).await?;

    Ok(Place { network, project })
}

fn ip(address: &str, network: Option<&Network>) -> serde_json::Value {
    json!({
        "address": address,
        "network_id": network.map(|network| network.id),
        "details": { "lifecycle": "active" },
    })
}

async fn website(host: &str, place: &Place, ip: &Ip) -> laravel::Result<(Subdomain, ComputeNode)> {
    let server = create!(ComputeNode {
        name: format!("server {host}"),
        category: ComputeCategory::Host
    })
    .await?;
    let hop = create!(Hop {
        name: format!("proxy {host}"),
        category: HopCategory::Proxy
    })
    .await?;
    relate(&hop, RelationType::RunsOn, &server).await?;
    let listener = create!(HopListener {
        hop: &hop,
        ip,
        port: 443u16
    })
    .await?;
    let app = create!(App { service_name: host }).await?;
    let deployment = create!(Deployment::factory() { app: &app }).await?;
    let workload = create!(Workload {
        deployment: &deployment,
        role: "web",
        listen_port: 8080u16
    })
    .await?;
    relate(&workload, RelationType::RunsOn, &server).await?;
    create!(HopRule {
        listener: &listener,
        match_host: host,
        target_workload: &workload,
        target_port: 8080u16
    })
    .await?;
    let subdomain = create!(Subdomain::factory() { hostname: host }).await?;
    relate(&subdomain, RelationType::BelongsToProject, &place.project).await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: &ip.address
    })
    .await?;

    Ok((subdomain, server))
}

#[laravel::test]
async fn two_clients_can_use_the_same_private_address(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);

    for (input, errors) in [
        (ip("10.0.0.5", Some(&first.network)), vec![]),
        (ip("10.0.0.5", Some(&second.network)), vec![]),
        (ip("10.0.0.5", Some(&first.network)), vec!["address"]),
        (ip("10.0.0.5", None), vec![]),
        (ip("10.0.0.5", None), vec!["address"]),
        (ip("203.0.113.5", Some(&first.network)), vec![]),
        (ip("203.0.113.5", Some(&second.network)), vec!["address"]),
        (ip("203.0.113.5", None), vec!["address"]),
    ] {
        let response = app.post("/ips").acting_as(&user).json(input.clone()).await;

        if errors.is_empty() {
            response.assert_valid(&[]);
        } else {
            response.assert_invalid(&errors);
        }
    }

    assert_eq!(Ip::query().filter(Ip::address.eq("10.0.0.5")).count().await?, 3);

    let mut moved = Ip::query()
        .filter(Ip::address.eq("10.0.0.5") & Ip::network_id.is_null())
        .first_or_fail()
        .await?;
    app.put(format!("/ips/{}", moved.id))
        .acting_as(&user)
        .json(ip("10.0.0.5", Some(&second.network)))
        .await
        .assert_invalid(&["address"]);

    // A save that goes around the form meets the same rule, and only an address whose place is still unknown
    // stays open...
    assert!(
        update!(moved {
            network_id: second.network.id
        })
        .await
        .is_err()
    );
    assert_eq!(Ip::find_or_fail(moved.id).await?.network_id, None);
    assert!(
        create!(Ip {
            address: "203.0.113.5",
            network: &second.network
        })
        .await
        .is_err()
    );
    assert_eq!(create!(Ip { address: "10.0.0.5" }).await?.client_scope, None);
    assert_eq!(Ip::query().filter(Ip::address.eq("203.0.113.5")).count().await?, 1);
    assert_in_place().await
}

fn ip_at(address: &str, network: Option<&Network>, projects: &[&Project]) -> serde_json::Value {
    let targets: Vec<_> = projects
        .iter()
        .map(|project| json!({ "entity_type": "project", "id": project.id }))
        .collect();
    let links = json!([{ "rel_type": "belongs_to_project", "targets": targets }]);

    json!({
        "address": address,
        "network_id": network.map(|network| network.id),
        "details": { "lifecycle": "active", "links": links },
    })
}

fn ip_in(address: &str, project: &Project) -> serde_json::Value {
    ip_at(address, None, &[project])
}

async fn the(address: &str) -> laravel::Result<Ip> {
    Ip::query()
        .filter(Ip::address.eq(address))
        .latest(Ip::id)
        .first_or_fail()
        .await
}

/// Every address is where its network, its projects, and their clients put it, or open while another one is
/// there.
async fn assert_in_place() -> laravel::Result<()> {
    let ips = Ip::query().get().await?;
    let clients: HashMap<u64, u64> = db::table("projects")
        .select(["id", "client_id"])
        .get()
        .await?
        .into_iter()
        .collect();
    let links: Vec<(u64, u64)> = db::table("relations")
        .select(["from_id", "to_id"])
        .filter(col("rel_type").eq("belongs_to_project") & col("from_type").eq("ip") & col("to_type").eq("project"))
        .get()
        .await?;
    let client_of = |id: u64| {
        links
            .iter()
            .filter(|(ip, _)| *ip == id)
            .filter_map(|(_, project)| clients.get(project))
            .min()
            .copied()
            .unwrap_or(0)
    };
    let placed: Vec<(&str, (u64, u64))> = ips
        .iter()
        .filter_map(|ip| Some((ip.address.as_str(), (ip.network_scope, ip.client_scope?))))
        .collect();

    for ip in &ips {
        let (id, address) = (ip.id, ip.address.as_str());
        let place = match ip.network_id {
            _ if is_public(address) => (0, 0),
            Some(network) => (network, 0),
            None => (0, client_of(id)),
        };

        match ip.client_scope {
            Some(client) => assert_eq!((ip.network_scope, client), place, "{address} #{id} is out of its place"),
            None => assert!(
                placed.contains(&(address, place)),
                "{address} #{id} is open while nothing is at {place:?}"
            ),
        }
    }

    Ok(())
}

#[laravel::test]
async fn every_kind_of_write_leaves_each_address_in_its_place(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);

    for input in [
        ip_in("10.0.0.9", &first.project),
        ip_at("10.0.0.8", Some(&first.network), &[&first.project]),
        ip_at("10.0.0.5", Some(&first.network), &[&first.project]),
        ip("10.0.0.7", None),
    ] {
        app.post("/ips").acting_as(&user).json(input).await.assert_valid(&[]);
        assert_in_place().await?;
    }

    app.put(format!("/ips/{}", the("10.0.0.8").await?.id))
        .acting_as(&user)
        .json(ip_in("10.0.0.8", &second.project))
        .await
        .assert_valid(&[]);
    assert_in_place().await?;

    let moved = the("10.0.0.9").await?;
    app.post("/project-assignments")
        .acting_as(&user)
        .json(json!({ "project_id": second.project.id, "entities": [{ "entity_type": "ip", "id": moved.id }] }))
        .await
        .assert_valid(&[]);
    assert_in_place().await?;

    let answer = "hostname vps-1\ncpus 2\nmemory 2048000\navailable 1024000\nuptime 86400.51 1000.00\nsystem Debian GNU/Linux 12 (bookworm)\nvirtualization kvm\ndisk /dev/vda1 40960000 10240000 /\n";
    let _ssh = process::fake().with("ssh *", process::result().output(answer));
    app.post("/server-connections")
        .acting_as(&user)
        .json(json!({ "host": "192.0.2.10", "port": 22, "username": "root" }))
        .await
        .assert_valid(&[]);
    assert_eq!(the("192.0.2.10").await?.client_scope, Some(0));
    assert_in_place().await?;

    let environment = create!(Environment::factory() { name: "Production" }).await?;
    let proxy = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy
    })
    .await?;
    let listener = create!(HopListener {
        hop: &proxy,
        ip: &the("10.0.0.5").await?,
        port: 443u16
    })
    .await?;
    let template = StackTemplate::query()
        .filter(StackTemplate::slug.eq("laravel-shared-nginx"))
        .first_or_fail()
        .await?;
    app.post(format!("/templates/{}/applications", template.id))
        .acting_as(&user)
        .json(json!({ "service_name": "app.example.com", "environment_id": environment.id, "listener_id": listener.id, "listen_port": 9000 }))
        .await
        .assert_valid(&[]);
    assert_in_place().await?;

    app.delete(format!("/ips/{}?force=true", the("10.0.0.7").await?.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_in_place().await?;
    let deletion = Change::query().latest(Change::id).first_or_fail().await?;
    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_in_place().await?;

    for page in [
        format!("/networks/{}?force=true", first.network.id),
        format!("/projects/{}?force=true", second.project.id),
        format!("/clients/{}?force=true", first.project.client_id),
    ] {
        app.delete(page).acting_as(&user).await.assert_valid(&[]);
        assert_in_place().await?;
    }
    assert!(Network::find(first.network.id).await?.is_none());
    assert!(Client::find(first.project.client_id).await?.is_none());
    let addresses: Vec<String> = Ip::query().order_by(Ip::address).pluck(Ip::address).await?;
    assert_eq!(
        addresses,
        ["10.0.0.5", "10.0.0.7", "10.0.0.8", "10.0.0.9", "192.0.2.10"]
    );

    Ok(())
}

#[laravel::test]
async fn an_address_changes_its_network_or_projects_in_one_save(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);
    for input in [
        ip_in("10.0.0.9", &first.project),
        ip_at("10.0.0.9", Some(&first.network), &[&first.project]),
        ip_in("10.0.0.5", &first.project),
    ] {
        app.post("/ips").acting_as(&user).json(input).await.assert_valid(&[]);
    }

    let networked = the("10.0.0.9").await?;
    app.put(format!("/ips/{}", networked.id))
        .acting_as(&user)
        .json(ip_in("10.0.0.9", &second.project))
        .await
        .assert_valid(&[]);
    let moved = Ip::find_or_fail(networked.id).await?;
    assert_eq!(
        (moved.network_id, moved.client_scope),
        (None, Some(second.project.client_id))
    );

    let unlinked = the("10.0.0.5").await?;
    app.put(format!("/ips/{}", unlinked.id))
        .acting_as(&user)
        .json(ip_at("10.0.0.9", None, &[]))
        .await
        .assert_valid(&[]);
    assert_eq!(Ip::find_or_fail(unlinked.id).await?.client_scope, Some(0));
    assert_in_place().await?;

    app.post("/ips")
        .acting_as(&user)
        .json(ip("10.0.0.9", None))
        .await
        .assert_invalid_messages(&[("address", "tanpa network dan tanpa klien")]);

    Ok(())
}

#[laravel::test]
async fn an_address_of_two_clients_is_saved_whatever_the_order_of_its_projects(
    app: Application,
) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);

    // Each one belongs at A, the first client of the two, where nothing is yet...
    for (address, projects) in [
        ("10.0.0.8", [&first.project, &second.project]),
        ("10.0.0.9", [&second.project, &first.project]),
    ] {
        app.post("/ips")
            .acting_as(&user)
            .json(ip_in(address, &second.project))
            .await
            .assert_valid(&[]);
        app.post("/ips")
            .acting_as(&user)
            .json(ip_at(address, None, &projects))
            .await
            .assert_valid(&[]);
        assert_eq!(the(address).await?.client_scope, Some(first.project.client_id));
    }

    assert_in_place().await
}

#[laravel::test]
async fn deleting_a_project_or_its_client_frees_their_addresses(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);
    let elsewhere = create!(Project::factory() {
        client_id: first.project.client_id
    })
    .await?;
    for input in [ip_in("10.0.0.9", &first.project), ip_in("10.0.0.8", &first.project)] {
        app.post("/ips").acting_as(&user).json(input).await.assert_valid(&[]);
    }
    let freed = the("10.0.0.9").await?;

    app.delete(format!("/projects/{}?force=true", first.project.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_eq!(Ip::find_or_fail(freed.id).await?.client_scope, Some(0));
    assert_in_place().await?;

    app.post("/ips")
        .acting_as(&user)
        .json(ip("10.0.0.9", None))
        .await
        .assert_invalid_messages(&[("address", "tanpa network dan tanpa klien")]);
    for input in [ip_in("10.0.0.9", &elsewhere), ip_in("10.0.0.8", &second.project)] {
        app.post("/ips").acting_as(&user).json(input).await.assert_valid(&[]);
    }
    app.put(format!("/projects/{}", second.project.id))
        .acting_as(&user)
        .json(json!({ "client_id": elsewhere.client_id, "name": second.project.name, "details": { "lifecycle": "active" } }))
        .await
        .assert_valid(&[]);
    assert_eq!(the("10.0.0.8").await?.client_scope, Some(elsewhere.client_id));
    assert_in_place().await?;

    app.delete(format!("/clients/{}?force=true", elsewhere.client_id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert!(Client::find(elsewhere.client_id).await?.is_none());
    assert_in_place().await?;

    // Both 10.0.0.9 are of nobody again, and only one of them can be...
    let open: Vec<Ip> = Ip::query()
        .filter(Ip::address.eq("10.0.0.9") & Ip::client_scope.is_null())
        .get()
        .await?;
    let [open] = &open[..] else {
        panic!("{} open addresses instead of 1", open.len());
    };
    assert_open_ones_are_reported().await?;
    app.put(format!("/ips/{}", open.id))
        .acting_as(&user)
        .json(ip(&open.address, None))
        .await
        .assert_invalid_messages(&[("address", "tanpa network dan tanpa klien")]);
    app.put(format!("/ips/{}", open.id))
        .acting_as(&user)
        .json(ip("10.0.0.7", None))
        .await
        .assert_valid(&[]);
    assert_in_place().await?;
    assert_open_ones_are_reported().await?;

    Ok(())
}

/// Every open address is reported as used twice, and nothing else is.
async fn assert_open_ones_are_reported() -> laravel::Result<()> {
    let graph = Graph::load().await?;
    let mut reported: Vec<u64> = graph
        .problems(&graph.paths())
        .into_iter()
        .filter(|problem| problem.code == ProblemCode::IpUsedTwice)
        .map(|problem| problem.entity.id)
        .collect();
    let mut open: Vec<u64> = Ip::query().filter(Ip::client_scope.is_null()).pluck(Ip::id).await?;
    reported.sort_unstable();
    open.sort_unstable();
    assert_eq!(reported, open);

    Ok(())
}

#[laravel::test]
async fn deleting_a_network_puts_its_addresses_at_their_client(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);
    app.post("/ips")
        .acting_as(&user)
        .json(ip_at("10.0.0.5", Some(&first.network), &[&first.project]))
        .await
        .assert_valid(&[]);
    let kept = the("10.0.0.5").await?;

    let deletion = delete_entity(&first.network, true).await?;
    assert_in_place().await?;
    app.post("/ips")
        .acting_as(&user)
        .json(ip_in("10.0.0.5", &first.project))
        .await
        .assert_invalid_messages(&[("address", "10.0.0.5 sudah dipakai tanpa network di A.")]);
    app.put(format!("/ips/{}", kept.id))
        .acting_as(&user)
        .json(ip_in("10.0.0.5", &first.project))
        .await
        .assert_valid(&[]);
    restore_entity(deletion).await?;
    app_has_scope(kept.id, first.network.id).await?;
    assert_in_place().await?;

    app.post("/ips")
        .acting_as(&user)
        .json(ip_at("10.0.0.6", Some(&first.network), &[]))
        .await
        .assert_valid(&[]);
    let deletion = delete_entity(&first.network, true).await?;
    app.put(format!("/ips/{}", the("10.0.0.6").await?.id))
        .acting_as(&user)
        .json(ip_in("10.0.0.5", &second.project))
        .await
        .assert_valid(&[]);
    assert_in_place().await?;

    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("restoration", "10.0.0.5 sudah dipakai di LAN A.")]);
    assert!(Network::find(first.network.id).await?.is_none());
    assert_in_place().await?;

    Ok(())
}

#[laravel::test]
async fn undoing_a_project_deletion_says_which_address_is_in_the_way(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let client = create!(Client { name: "Klien Alfa" }).await?;
    let portal = create!(Project::factory() { client: &client }).await?;
    let other = create!(Project::factory() { client: &client }).await?;
    app.post("/ips")
        .acting_as(&user)
        .json(ip_in("10.0.0.9", &portal))
        .await
        .assert_valid(&[]);
    let freed = the("10.0.0.9").await?;

    let deletion = delete_entity(&portal, true).await?;
    app.post("/ips")
        .acting_as(&user)
        .json(ip_in("10.0.0.9", &other))
        .await
        .assert_valid(&[]);
    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("restoration", "10.0.0.9 sudah dipakai tanpa network di Klien Alfa.")]);

    assert!(Project::find(portal.id).await?.is_none());
    assert_eq!(Ip::find_or_fail(freed.id).await?.client_scope, Some(0));
    assert_in_place().await
}

#[laravel::test]
async fn a_rollback_puts_an_address_back_in_its_network_unless_another_one_is_there(
    app: Application,
) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);
    app.post("/ips")
        .acting_as(&user)
        .json(ip("10.0.0.5", Some(&first.network)))
        .await
        .assert_valid(&[]);
    let address = the("10.0.0.5").await?;
    let move_to_second = async || {
        app.put(format!("/ips/{}", address.id))
            .acting_as(&user)
            .json(ip("10.0.0.5", Some(&second.network)))
            .await
            .assert_valid(&[]);
        Change::query().latest(Change::id).first_or_fail().await
    };

    let moved = move_to_second().await?;
    app.post(format!("/changes/{}/restoration", moved.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    app_has_scope(address.id, first.network.id).await?;
    assert_in_place().await?;

    let moved = move_to_second().await?;
    app.post("/ips")
        .acting_as(&user)
        .json(ip("10.0.0.5", Some(&first.network)))
        .await
        .assert_valid(&[]);
    app.post(format!("/changes/{}/restoration", moved.id))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("restoration", "10.0.0.5 sudah dipakai di LAN A.")]);

    assert_eq!(Ip::find_or_fail(address.id).await?.network_id, Some(second.network.id));
    app_has_scope(address.id, second.network.id).await?;
    assert_in_place().await
}

#[laravel::test]
async fn a_rollback_of_the_client_of_a_project_takes_its_addresses_along(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);
    let moving = create!(Project::factory() {
        client_id: first.project.client_id
    })
    .await?;
    app.post("/ips")
        .acting_as(&user)
        .json(ip_in("10.0.0.9", &moving))
        .await
        .assert_valid(&[]);
    let address = the("10.0.0.9").await?;

    app.put(format!("/projects/{}", moving.id))
        .acting_as(&user)
        .json(
            json!({ "client_id": second.project.client_id, "name": moving.name, "details": { "lifecycle": "active" } }),
        )
        .await
        .assert_valid(&[]);
    let moved = Change::query().latest(Change::id).first_or_fail().await?;
    app.post("/ips")
        .acting_as(&user)
        .json(ip_in("10.0.0.9", &first.project))
        .await
        .assert_valid(&[]);
    app.post(format!("/changes/{}/restoration", moved.id))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("restoration", "10.0.0.9 sudah dipakai tanpa network di A.")]);
    assert_eq!(
        Project::find_or_fail(moving.id).await?.client_id,
        second.project.client_id
    );
    assert_in_place().await?;

    app.delete(format!("/ips/{}?force=true", the("10.0.0.9").await?.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    app.post(format!("/changes/{}/restoration", moved.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert_eq!(
        Ip::find_or_fail(address.id).await?.client_scope,
        Some(first.project.client_id)
    );
    assert_in_place().await
}

#[laravel::test]
async fn a_rollback_of_an_address_and_its_project_onto_a_taken_place_says_which_one_is_there(
    app: Application,
) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);

    for (old, new, taken) in [
        ("10.0.0.5", "10.0.0.9", "10.0.0.5 sudah dipakai tanpa network di A."),
        ("203.0.113.5", "203.0.113.9", "203.0.113.5 sudah tercatat."),
    ] {
        app.post("/ips")
            .acting_as(&user)
            .json(ip_in(old, &first.project))
            .await
            .assert_valid(&[]);
        let address = the(old).await?;
        app.put(format!("/ips/{}", address.id))
            .acting_as(&user)
            .json(ip_in(new, &second.project))
            .await
            .assert_valid(&[]);
        let edit = Change::query().latest(Change::id).first_or_fail().await?;
        app.post("/ips")
            .acting_as(&user)
            .json(ip_in(old, &first.project))
            .await
            .assert_valid(&[]);

        app.post(format!("/changes/{}/restoration", edit.id))
            .acting_as(&user)
            .await
            .assert_invalid_messages(&[("restoration", taken)]);
        assert_eq!(Ip::find_or_fail(address.id).await?.address, new);
    }

    assert_in_place().await
}

#[laravel::test]
async fn a_rollback_of_an_address_and_its_project_onto_a_free_place_works(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);
    app.post("/ips")
        .acting_as(&user)
        .json(ip_at("10.0.0.5", Some(&first.network), &[&first.project]))
        .await
        .assert_valid(&[]);
    let address = the("10.0.0.5").await?;
    app.put(format!("/ips/{}", address.id))
        .acting_as(&user)
        .json(ip_at("10.0.0.9", Some(&second.network), &[&second.project]))
        .await
        .assert_valid(&[]);
    let edit = Change::query().latest(Change::id).first_or_fail().await?;
    app.post("/ips")
        .acting_as(&user)
        .json(ip("10.0.0.5", Some(&second.network)))
        .await
        .assert_valid(&[]);

    app.post(format!("/changes/{}/restoration", edit.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    let back = Ip::find_or_fail(address.id).await?;
    assert_eq!(
        (back.address.as_str(), back.network_id),
        ("10.0.0.5", Some(first.network.id))
    );
    assert_in_place().await
}

#[laravel::test]
async fn a_rollback_that_is_not_about_addresses_leaves_an_open_one_open(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let first = place("A").await?;
    let other = create!(Project::factory() {
        client_id: first.project.client_id
    })
    .await?;
    for input in [
        ip_in("10.0.0.9", &first.project),
        ip_at("10.0.0.9", Some(&first.network), &[&other]),
    ] {
        app.post("/ips").acting_as(&user).json(input).await.assert_valid(&[]);
    }
    let twin = the("10.0.0.9").await?;

    app.put(format!("/projects/{}", other.id))
        .acting_as(&user)
        .json(json!({ "client_id": other.client_id, "name": "portal-baru", "details": { "lifecycle": "active" } }))
        .await
        .assert_valid(&[]);
    let renamed = Change::query().latest(Change::id).first_or_fail().await?;
    app.put(format!("/ips/{}", twin.id))
        .acting_as(&user)
        .json(json!({
            "address": "10.0.0.9",
            "network_id": first.network.id,
            "details": { "lifecycle": "active", "notes": "dicek 27 Des" },
        }))
        .await
        .assert_valid(&[]);
    let noted = Change::query().latest(Change::id).first_or_fail().await?;
    delete_entity(&first.network, true).await?;
    assert_eq!(Ip::find_or_fail(twin.id).await?.client_scope, None);

    for change in [renamed, noted] {
        app.post(format!("/changes/{}/restoration", change.id))
            .acting_as(&user)
            .await
            .assert_valid(&[]);
    }
    assert_eq!(Project::find_or_fail(other.id).await?.name, other.name);
    let twin = Ip::find_or_fail(twin.id).await?;
    assert_eq!((twin.notes.as_str(), twin.client_scope), ("", None));
    assert_in_place().await
}

/// A sync records a change of each address it adds, so settling every address for each change made it cost the
/// changes times the addresses. One that a change can't move isn't even read...
#[laravel::test]
async fn a_change_settles_only_the_addresses_it_can_move(_app: Application) -> laravel::Result<()> {
    let first = place("A").await?;
    let untouched = create!(Ip { address: "10.0.0.9" }).await?;
    // As a write around the rules would leave it, so that it shows whether anything settled it...
    db::table("ips")
        .filter(col("id").eq(untouched.id))
        .update(values! { client_scope: first.project.client_id })
        .await?;

    for last in 1..=3 {
        let added = create!(Ip {
            address: format!("10.0.1.{last}")
        })
        .await?;
        relate(&added, RelationType::BelongsToProject, &first.project).await?;
        Change::record(&added, ChangeAction::Create, "added").await?;
    }
    Change::record(&first.project, ChangeAction::Update, "renamed").await?;
    assert_eq!(
        Ip::find_or_fail(untouched.id).await?.client_scope,
        Some(first.project.client_id)
    );

    Change::record(&untouched, ChangeAction::Update, "changed").await?;
    assert_eq!(Ip::find_or_fail(untouched.id).await?.client_scope, Some(0));

    Ok(())
}

fn app_of_its_own() -> Application {
    app::testing::on_own_database("saves_at_once", env!("CARGO_TARGET_TMPDIR"))
}

/// Both find the place free while neither has committed, so the unique index is what keeps the second one out,
/// and on SQLite the second one waits until the first is done.
#[laravel::test(app = app_of_its_own)]
async fn two_people_saving_the_same_address_at_once_record_it_once(app: Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force").await.assert_successful();
    let saved = tokio::sync::Notify::new();

    let first = db::transaction(async |_| {
        let ip = create!(Ip { address: "203.0.113.7" }).await?;
        saved.notify_one();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        Ok(ip)
    });
    let second = async {
        saved.notified().await;
        db::transaction(async |_| create!(Ip { address: "203.0.113.7" }).await).await
    };
    let (first, second) = tokio::join!(first, second);

    assert!(first.is_ok(), "{first:?}");
    assert!(second.is_err(), "both were saved");
    assert_eq!(Ip::query().filter(Ip::address.eq("203.0.113.7")).count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn alike_addresses_without_a_network_name_their_client(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);
    for input in [ip_in("10.0.0.9", &first.project), ip_in("10.0.0.9", &second.project)] {
        app.post("/ips").acting_as(&user).json(input).await.assert_valid(&[]);
    }
    let found = Ip::query().order_by(Ip::id).get().await?;
    let [at_first, at_second] = &found[..] else {
        panic!("{} addresses instead of 2", found.len());
    };

    let mut graph = Graph::load().await?;
    assert_eq!(graph.label(at_first.into()), "10.0.0.9 (A)");
    assert_eq!(graph.label(at_second.into()), "10.0.0.9 (B)");

    // Someone who only sees the first client doesn't learn of the other one...
    graph.ips.retain(|ip| ip.id != at_second.id);
    assert_eq!(graph.label(at_first.into()), "10.0.0.9");

    app.post("/ips")
        .acting_as(&user)
        .json(ip("10.0.0.9", None))
        .await
        .assert_valid(&[]);
    let graph = Graph::load().await?;
    assert_eq!(graph.label((&the("10.0.0.9").await?).into()), "10.0.0.9");
    assert_eq!(graph.label(at_first.into()), "10.0.0.9 (A)");

    Ok(())
}

#[laravel::test]
async fn each_client_can_use_a_private_address_once_without_a_network(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);
    let elsewhere = create!(Project::factory() {
        client_id: first.project.client_id
    })
    .await?;

    for input in [
        ip_in("10.0.0.9", &first.project),
        ip_in("10.0.0.9", &second.project),
        ip("10.0.0.9", None),
    ] {
        app.post("/ips").acting_as(&user).json(input).await.assert_valid(&[]);
    }
    let taken = "10.0.0.9 sudah dipakai tanpa network di A. Pilih network A untuk salah satunya.";
    app.post("/ips")
        .acting_as(&user)
        .json(ip_in("10.0.0.9", &elsewhere))
        .await
        .assert_invalid_messages(&[("address", taken)]);
    app.post("/ips")
        .acting_as(&user)
        .json(ip("10.0.0.9", None))
        .await
        .assert_invalid_messages(&[("address", "tanpa network dan tanpa klien")]);

    let found = Ip::query()
        .filter(Ip::address.eq("10.0.0.9"))
        .order_by(Ip::id)
        .get()
        .await?;
    let [at_first, at_second, _] = &found[..] else {
        panic!("{} addresses instead of 3", found.len());
    };
    app.put(format!("/ips/{}", at_second.id))
        .acting_as(&user)
        .json(ip_in("10.0.0.9", &elsewhere))
        .await
        .assert_invalid_messages(&[("address", taken)]);
    app.post("/project-assignments")
        .acting_as(&user)
        .json(json!({ "project_id": elsewhere.id, "entities": [{ "entity_type": "ip", "id": at_second.id }] }))
        .await
        .assert_invalid_messages(&[("relation", taken)]);
    app.put(format!("/projects/{}", second.project.id))
        .acting_as(&user)
        .json(json!({ "client_id": first.project.client_id, "name": second.project.name, "details": { "lifecycle": "active" } }))
        .await
        .assert_invalid_messages(&[("client_id", taken)]);
    assert!(
        relate(at_second, RelationType::BelongsToProject, &elsewhere)
            .await
            .is_err()
    );
    assert_eq!(
        Graph::load().await?.clients_of(at_second),
        [second.project.client_id].into()
    );

    let deletion = delete_entity(at_first, true).await?;
    app.post("/ips")
        .acting_as(&user)
        .json(ip_in("10.0.0.9", &elsewhere))
        .await
        .assert_valid(&[]);
    assert!(restore_entity(deletion).await.is_err());

    Ok(())
}

#[laravel::test]
async fn an_address_moves_to_another_client_with_its_project_in_one_save(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);
    for input in [ip_in("10.0.0.9", &first.project), ip_in("10.0.0.8", &first.project)] {
        app.post("/ips").acting_as(&user).json(input).await.assert_valid(&[]);
    }
    let moved = Ip::query().filter(Ip::address.eq("10.0.0.8")).first_or_fail().await?;

    app.put(format!("/ips/{}", moved.id))
        .acting_as(&user)
        .json(ip_in("10.0.0.9", &second.project))
        .await
        .assert_valid(&[]);
    let moved = Ip::find_or_fail(moved.id).await?;
    assert_eq!(
        (moved.address.as_str(), moved.client_scope),
        ("10.0.0.9", Some(second.project.client_id))
    );

    app.put(format!("/ips/{}", moved.id))
        .acting_as(&user)
        .json(ip_in("10.0.0.9", &first.project))
        .await
        .assert_invalid_messages(&[("address", "10.0.0.9 sudah dipakai tanpa network di A.")]);

    let deletion = delete_entity(&moved, true).await?;
    restore_entity(deletion).await?;
    assert_eq!(
        Ip::find_or_fail(moved.id).await?.client_scope,
        Some(second.project.client_id)
    );

    Ok(())
}

#[laravel::test]
async fn each_client_reaches_its_own_server_at_the_same_address(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);
    let ip_a = create!(Ip {
        address: "10.0.0.5",
        network: &first.network
    })
    .await?;
    let ip_b = create!(Ip {
        address: "10.0.0.5",
        network: &second.network
    })
    .await?;
    let (site_a, server_a) = website("app.a.example", &first, &ip_a).await?;
    let (site_b, server_b) = website("app.b.example", &second, &ip_b).await?;

    let graph = Graph::load().await?;
    let paths = graph.paths();
    let path_of = |subdomain: &Subdomain| paths.iter().find(|path| path.subdomain_id == subdomain.id);

    assert_eq!(
        path_of(&site_a).map(|path| path.servers.clone()),
        Some(vec![server_a.id])
    );
    assert_eq!(
        path_of(&site_b).map(|path| path.servers.clone()),
        Some(vec![server_b.id])
    );
    assert_eq!(graph.label((&ip_a).into()), "10.0.0.5 (LAN A)");
    assert_eq!(graph.label((&ip_b).into()), "10.0.0.5 (LAN B)");
    assert!(
        graph
            .problems(&paths)
            .iter()
            .all(|problem| problem.code != ProblemCode::DnsDangling)
    );

    let map = build_topology(&graph, &paths, &graph.problems(&paths), None);
    let title = |id: &str| map.item(id).map_or(id.to_owned(), |item| item.title.clone());
    let lines: Vec<String> = map
        .edges
        .iter()
        .filter(|edge| edge.is_request())
        .map(|edge| format!("{} -> {}", title(&edge.source), title(&edge.target)))
        .filter(|line| line.contains("10.0.0.5"))
        .collect();
    assert_eq!(
        lines,
        [
            "app.a.example -> 10.0.0.5 (LAN A)",
            "app.b.example -> 10.0.0.5 (LAN B)",
            "10.0.0.5 (LAN A) -> proxy app.a.example",
            "10.0.0.5 (LAN B) -> proxy app.b.example",
        ]
    );

    for page in ["/topology", "/ips", "/subdomains", "/problems"] {
        app.get(page).acting_as(&user).await.assert_ok();
    }

    // Nothing tells which of the two a hostname of nobody in particular means...
    let unknown = create!(Subdomain::factory() { hostname: "app.c.example" }).await?;
    create!(DnsRecord {
        subdomain: &unknown,
        record_type: "A",
        target: "10.0.0.5"
    })
    .await?;

    let graph = Graph::load().await?;
    let paths = graph.paths();
    let path = paths.iter().find(|path| path.subdomain_id == unknown.id);
    assert!(path.is_some_and(|path| path.has(StepNote::IpUnclear) && path.servers.is_empty()));
    let dangling: Vec<_> = graph
        .problems(&paths)
        .into_iter()
        .filter(|problem| problem.code == ProblemCode::DnsDangling)
        .map(|problem| problem.values["reason"].clone())
        .collect();
    assert_eq!(dangling, [json!("ip_unclear")]);

    Ok(())
}

#[laravel::test]
async fn the_only_address_there_is_is_the_one_a_record_means(_app: Application) -> laravel::Result<()> {
    let (hoster, customer) = (place("Hoster").await?, place("Customer").await?);
    let ip = create!(Ip {
        address: "10.0.0.5",
        network: &hoster.network
    })
    .await?;
    let subdomain = create!(Subdomain::factory() { hostname: "intranet.customer.example" }).await?;
    relate(&subdomain, RelationType::BelongsToProject, &customer.project).await?;
    let record = create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "10.0.0.5"
    })
    .await?;

    let graph = Graph::load().await?;
    assert_eq!(graph.ip_at("10.0.0.5", &record).map(|found| found.id), Some(ip.id));
    assert!(graph.edges_from((&record).into()).any(|edge| edge.to == (&ip).into()));
    assert!(
        graph
            .problems(&graph.paths())
            .iter()
            .all(|problem| problem.code != ProblemCode::DnsDangling)
    );

    Ok(())
}

#[laravel::test]
async fn a_router_passes_requests_to_the_only_server_at_that_address(_app: Application) -> laravel::Result<()> {
    let (hoster, customer) = (place("Hoster").await?, place("Customer").await?);
    let ip = create!(Ip { address: "192.0.2.10" }).await?;
    let router = create!(Hop {
        name: "router",
        category: HopCategory::Forwarding
    })
    .await?;
    let listener = create!(HopListener {
        hop: &router,
        ip: &ip,
        port: 443u16
    })
    .await?;
    create!(HopRule {
        listener: &listener,
        target_port: 443u16,
        attributes: json!({ "service": "tcp://10.0.0.5:443" })
    })
    .await?;
    let server = create!(ComputeNode {
        name: "shared-1",
        category: ComputeCategory::Host,
        attributes: json!({ "recorded_public_ip": "10.0.0.5" })
    })
    .await?;
    relate(&server, RelationType::BelongsToProject, &hoster.project).await?;
    let subdomain = create!(Subdomain::factory() { hostname: "shop.customer.example" }).await?;
    relate(&subdomain, RelationType::BelongsToProject, &customer.project).await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "192.0.2.10"
    })
    .await?;

    let graph = Graph::load().await?;
    let paths = graph.paths();
    let path = paths.iter().find(|path| path.subdomain_id == subdomain.id);
    assert_eq!(path.map(|path| path.servers.clone()), Some(vec![server.id]));

    Ok(())
}

#[laravel::test]
async fn an_address_in_use_wins_over_the_one_it_replaced(_app: Application) -> laravel::Result<()> {
    let old = place("A").await?;
    let new = create!(Network {
        name: "LAN A baru",
        cidr: "10.0.0.0/24"
    })
    .await?;
    relate(&new, RelationType::BelongsToProject, &old.project).await?;
    create!(Ip {
        address: "10.0.0.5",
        network: &old.network,
        lifecycle: Lifecycle::Decommissioned
    })
    .await?;
    let current = create!(Ip {
        address: "10.0.0.5",
        network: &new
    })
    .await?;
    let subdomain = create!(Subdomain::factory() { hostname: "intranet.a.example" }).await?;
    relate(&subdomain, RelationType::BelongsToProject, &old.project).await?;
    let record = create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "10.0.0.5"
    })
    .await?;

    let graph = Graph::load().await?;
    assert_eq!(graph.ip_at("10.0.0.5", &record).map(|found| found.id), Some(current.id));
    assert!(
        graph
            .problems(&graph.paths())
            .iter()
            .all(|problem| problem.code != ProblemCode::DnsDangling)
    );

    Ok(())
}

#[laravel::test]
async fn an_ipv4_address_written_as_ipv6_is_as_private_as_it_is(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);

    for network in [&first.network, &second.network] {
        app.post("/ips")
            .acting_as(&user)
            .json(ip("::ffff:10.0.0.5", Some(network)))
            .await
            .assert_valid(&[]);
    }

    Ok(())
}

#[laravel::test]
async fn a_restored_address_still_has_to_be_the_only_one_in_its_network(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (first, second) = (place("A").await?, place("B").await?);
    let ip_a = create!(Ip {
        address: "10.0.0.5",
        network: &first.network
    })
    .await?;
    let ip_b = create!(Ip {
        address: "10.0.0.5",
        network: &second.network
    })
    .await?;

    let deletion = delete_entity(&ip_b, true).await?;
    let third = place("C").await?;
    create!(Ip {
        address: "10.0.0.5",
        network: &third.network
    })
    .await?;
    restore_entity(deletion).await?;
    app_has_scope(ip_b.id, second.network.id).await?;

    let deletion = delete_entity(&ip_a, true).await?;
    let again = create!(Ip {
        address: "10.0.0.5",
        network: &first.network
    })
    .await?;
    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("restoration", "10.0.0.5 sudah dipakai di LAN A.")]);
    assert!(Ip::find(ip_a.id).await?.is_none());
    app_has_scope(again.id, first.network.id).await
}

#[laravel::test]
async fn an_address_is_back_in_its_network_when_that_is_restored(_app: Application) -> laravel::Result<()> {
    let first = place("A").await?;
    let ip = create!(Ip {
        address: "10.0.0.5",
        network: &first.network
    })
    .await?;

    let deletion = delete_entity(&first.network, true).await?;
    assert_eq!(Ip::find_or_fail(ip.id).await?.network_id, None);
    restore_entity(deletion).await?;

    let ip = Ip::find_or_fail(ip.id).await?;
    assert_eq!(
        (ip.network_id, ip.network_scope),
        (Some(first.network.id), first.network.id)
    );

    Ok(())
}

#[laravel::test]
async fn an_address_is_once_in_its_network_after_an_undo(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let first = place("A").await?;
    let address = create!(Ip {
        address: "10.0.0.5",
        network: &first.network
    })
    .await?;

    let deletion = delete_entity(&first.network, true).await?;
    app.put(format!("/ips/{}", address.id))
        .acting_as(&user)
        .json(json!({ "address": "10.0.0.5", "network_id": null, "exposure": "internal", "details": { "lifecycle": "active" } }))
        .await
        .assert_valid(&[]);
    restore_entity(deletion).await?;
    app_has_scope(address.id, first.network.id).await?;

    app.post("/ips")
        .acting_as(&user)
        .json(ip("10.0.0.5", Some(&first.network)))
        .await
        .assert_invalid(&["address"]);

    Ok(())
}

async fn app_has_scope(id: u64, scope: u64) -> laravel::Result<()> {
    let found: Option<u64> = db::table("ips").filter(col("id").eq(id)).value("network_scope").await?;
    assert_eq!(found, Some(scope));

    Ok(())
}
