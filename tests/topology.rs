use std::collections::BTreeSet;

use app::actions::relate;
use app::graph::{Graph, ProblemCode};
use app::models::{
    App, Certificate, ComputeCategory, ComputeNode, DataResource, DataStore, Deployment, DnsRecord, Domain, EntityKey,
    EntityType, Exposure, ExternalService, Hop, HopCategory, HopListener, HopRule, HostType, Ip, Lifecycle, Network,
    Ownership, Project, Provider, RelationType, Subdomain, User, Workload,
};
use app::seeders;
use app::topology::{
    Focus, Selection, TopologyEdge, TopologyItem, TopologyKind, TopologyLayer, TopologyModel, View, build_topology,
    collapse_model, to_mermaid, view,
};
use laravel::db;
use laravel::model::{create, update};
use laravel::testing::prelude::*;

async fn map() -> laravel::Result<TopologyModel> {
    let graph = Graph::load().await?;
    let paths = graph.paths();

    Ok(build_topology(&graph, &paths, &graph.problems(&paths), None))
}

async fn look_at(selection: Selection) -> laravel::Result<View> {
    let graph = Graph::load().await?;
    let paths = graph.paths();

    Ok(view(&graph, &paths, &graph.problems(&paths), &selection))
}

async fn project(name: &str) -> laravel::Result<Selection> {
    let project = Project::query().filter(Project::name.eq(name)).first_or_fail().await?;

    Ok(Selection {
        scope: Some(EntityType::Project.key(project.id)),
        ..Selection::default()
    })
}

async fn subdomain(hostname: &str) -> laravel::Result<Focus> {
    let subdomain = Subdomain::query()
        .filter(Subdomain::hostname.eq(hostname))
        .first_or_fail()
        .await?;

    Ok(Focus::Subdomain(subdomain.id))
}

fn titles(model: &TopologyModel) -> Vec<&str> {
    model.items.iter().map(|item| item.title.as_str()).collect()
}

/// The titles of the items that are directly inside a group, by its ID or title.
fn inside<'a>(model: &'a TopologyModel, group: &str) -> Vec<&'a str> {
    model
        .items
        .iter()
        .filter(|item| {
            item.parent_id
                .as_deref()
                .is_some_and(|parent| parent == group || title(model, parent) == group)
        })
        .map(|item| item.title.as_str())
        .collect()
}

fn title<'a>(model: &'a TopologyModel, id: &'a str) -> &'a str {
    model.item(id).map_or(id, |item| &item.title)
}

fn id_of(model: &TopologyModel, layer: TopologyLayer, title: &str) -> String {
    let item = model
        .items
        .iter()
        .find(|item| item.layer == layer && item.title == title);

    item.expect("the item is on the map").id.clone()
}

fn describe(model: &TopologyModel, edge: &TopologyEdge) -> String {
    let arrow = if edge.is_request() { "->" } else { "..>" };
    let label = if edge.label.is_empty() {
        String::new()
    } else {
        format!(" [{}]", edge.label)
    };
    let problem = if edge.problem { " !" } else { "" };

    format!(
        "{} {arrow} {}{label}{problem}",
        title(model, &edge.source),
        title(model, &edge.target)
    )
}

fn lines(model: &TopologyModel) -> Vec<String> {
    model.edges.iter().map(|edge| describe(model, edge)).collect()
}

async fn host(name: &str) -> laravel::Result<ComputeNode> {
    create!(ComputeNode {
        name,
        category: ComputeCategory::Host
    })
    .await
}

async fn cluster(name: &str) -> laravel::Result<ComputeNode> {
    create!(ComputeNode {
        name,
        category: ComputeCategory::Cluster
    })
    .await
}

/// The titles of what is in focus together with a node.
async fn in_focus<'a>(model: &'a TopologyModel, node: &str) -> laravel::Result<Vec<&'a str>> {
    let focused = focused_items(model, node).await?;

    Ok(focused.into_iter().map(|item| item.title.as_str()).collect())
}

async fn focused_items<'a>(model: &'a TopologyModel, node: &str) -> laravel::Result<Vec<&'a TopologyItem>> {
    let focus = look_at(Selection {
        focus: Some(Focus::Node(node.to_owned())),
        ..Selection::default()
    })
    .await?
    .focus
    .unwrap_or_default();

    Ok(model.items.iter().filter(|item| focus.contains(&item.id)).collect())
}

/// The hostnames that are in focus together with something.
async fn hostnames_of(entity: impl Into<EntityKey>) -> laravel::Result<Vec<String>> {
    let entity = entity.into();
    let model = map().await?;
    let node = model
        .items
        .iter()
        .find(|item| item.entity_type == Some(entity.entity_type) && item.entity_id == Some(entity.id))
        .expect("the entity is on the map");
    let mut focused = focused_items(&model, &node.id).await?;
    focused.retain(|item| item.entity_type == Some(EntityType::DnsRecord));

    Ok(focused.into_iter().map(|item| item.title.clone()).collect())
}

/// Leads a hostname to an address, and from there to an app behind the proxy that listens at it.
async fn publish(hostname: &str, address: &Ip, listener: &HopListener, workload: &Workload) -> laravel::Result<()> {
    point(hostname, "A", &address.address).await?;
    create!(HopRule {
        listener,
        match_host: hostname,
        target_workload: workload,
        target_port: 8080u16
    })
    .await?;

    Ok(())
}

async fn point(hostname: &str, record_type: &str, target: &str) -> laravel::Result<()> {
    let subdomain = create!(Subdomain::factory() { hostname }).await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type,
        target
    })
    .await?;

    Ok(())
}

/// An app that runs on some servers, or somewhere unknown.
async fn service(service_name: &str, servers: &[&ComputeNode]) -> laravel::Result<(Deployment, Workload)> {
    let app = create!(App { service_name }).await?;
    let deployment = create!(Deployment::factory() { app: &app }).await?;
    let workload = create!(Workload {
        deployment: &deployment
    })
    .await?;

    for server in servers {
        relate(&workload, RelationType::RunsOn, *server).await?;
    }

    Ok((deployment, workload))
}

/// Writes a map down by its titles, because IDs differ from one test run to the next.
fn outline(model: &TopologyModel) -> String {
    fn add(model: &TopologyModel, parent: Option<&str>, depth: usize, outline: &mut Vec<String>) {
        for item in model.items.iter().filter(|item| item.parent_id.as_deref() == parent) {
            let count = item.count.map(|count| format!(" ({count})")).unwrap_or_default();
            let problem = if item.problem { " !" } else { "" };
            let scale = item.scale.as_ref().map(|scale| format!(" {scale}")).unwrap_or_default();
            let names = json!([item.layer, item.kind]);

            outline.push(format!(
                "{}{}{count}{scale} | {} | {}/{} | {} | {}{problem}",
                "  ".repeat(depth),
                item.title,
                item.subtitle,
                names[0].as_str().unwrap_or_default(),
                names[1].as_str().unwrap_or_default(),
                item.icon,
                item.project,
            ));
            add(model, Some(&item.id), depth + 1, outline);
        }
    }

    let mut outline = Vec::new();
    add(model, None, 0, &mut outline);
    outline.push(String::new());
    outline.extend(lines(model));

    outline.join("\n") + "\n"
}

#[laravel::test]
async fn the_map_follows_from_the_inventory(_app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;

    assert_eq!(outline(&map().await?), include_str!("snapshots/topology.txt"));

    Ok(())
}

#[laravel::test]
async fn closed_groups_take_over_the_lines_of_what_is_inside(_app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;

    let model = map().await?;
    let closed = collapse_model(&model, &BTreeSet::new(), &BTreeSet::new());

    assert_eq!(
        titles(&closed)[..6],
        [
            "Internet",
            "DNS",
            "Contoh ISP",
            "203.0.113.8",
            "Ruang server",
            "Contoh Cloud"
        ]
    );
    assert_eq!(
        lines(&closed)[..5],
        [
            "Internet -> DNS",
            "DNS -> Contoh ISP [A]",
            "DNS -> 203.0.113.8 [A]",
            "DNS -> Contoh ISP [CNAME]",
            "203.0.113.8 -> Contoh Cloud",
        ]
    );
    // Lines that start and end inside the same group are gone...
    assert_eq!(
        lines(&closed)[5..],
        [
            "Contoh ISP -> Ruang server [443]",
            "Ruang server ..> Data [memakai data]",
            "Contoh Cloud ..> Data [memakai data]",
            "Ruang server ..> Layanan luar [memakai layanan]",
        ]
    );

    let open = BTreeSet::from([
        id_of(&model, TopologyLayer::Compute, "Ruang server"),
        id_of(&model, TopologyLayer::Compute, "hypervisor-1"),
    ]);
    let opened = collapse_model(&model, &open, &BTreeSet::new());

    assert!(titles(&opened).contains(&"vm-app-1"));
    assert!(!titles(&opened).contains(&"proxy-production"));
    assert!(lines(&opened).contains(&"Contoh ISP -> vm-app-1 [443]".to_owned()));

    Ok(())
}

#[laravel::test]
async fn what_is_inside_a_hidden_layer_moves_out_of_it(_app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;

    let model = map().await?;
    let hidden = BTreeSet::from([TopologyLayer::Compute, TopologyLayer::Dns]);
    let visible = collapse_model(&model, &BTreeSet::new(), &hidden);

    assert!(!titles(&visible).contains(&"DNS"));
    assert!(!titles(&visible).contains(&"vm-app-1"));
    assert!(lines(&visible).contains(&"Contoh ISP -> proxy-production [443]".to_owned()));
    assert!(lines(&visible).contains(&"proxy-production -> www.example.com [10.0.0.11:443 → 8080]".to_owned()));
    assert!(visible.items.iter().all(|item| item.parent_id.is_none()));

    Ok(())
}

#[laravel::test]
async fn a_hostname_in_focus_opens_only_the_groups_on_its_way(_app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;

    let View { model, open, focus, .. } = look_at(Selection {
        focus: Some(subdomain("api.example.com").await?),
        reveal: true,
        ..Selection::default()
    })
    .await?;
    let focus = focus.expect("something is in focus");
    let in_focus: Vec<_> = model
        .items
        .iter()
        .filter(|item| focus.contains(&item.id))
        .map(|item| item.title.as_str())
        .collect();

    assert_eq!(
        in_focus,
        [
            "Internet",
            "DNS",
            "api.example.com",
            "Contoh ISP",
            "192.0.2.10",
            "fw-edge",
            "Ruang server",
            "hypervisor-1",
            "vm-app-1",
            "proxy-production",
            "api.example.com",
            "Data",
            "postgres-main",
            "api",
        ]
    );
    // What else is in those groups is left out, while the rest of the map stays...
    assert!(!titles(&model).contains(&"www.example.com"));
    assert!(titles(&model).contains(&"Contoh Cloud"));
    assert!(!titles(&model).contains(&"vps-staging"));
    assert!(titles(&model).contains(&"203.0.113.8"));
    assert_eq!(open.len(), 7);

    Ok(())
}

#[laravel::test]
async fn a_node_is_followed_both_ways(_app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;

    let model = map().await?;

    assert_eq!(
        in_focus(&model, &id_of(&model, TopologyLayer::Proxy, "proxy-staging")).await?,
        [
            "Internet",
            "DNS",
            "staging.example.com",
            "203.0.113.8",
            "Contoh Cloud",
            "vps-staging",
            "proxy-staging",
            "staging.example.com",
            "Data",
            "postgres-main",
            "portal_staging",
        ]
    );
    assert!(in_focus(&model, "nothing").await?.is_empty());

    Ok(())
}

#[laravel::test]
async fn only_the_hostnames_that_need_something_are_in_focus_with_it(_app: Application) -> laravel::Result<()> {
    let [front, back] = [host("vm-front").await?, host("vm-back").await?];
    let router = create!(Ip {
        address: "203.0.113.10",
        exposure: Exposure::Public
    })
    .await?;
    let spare = create!(Ip {
        address: "203.0.113.11",
        exposure: Exposure::Public
    })
    .await?;
    let proxy = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy
    })
    .await?;
    relate(&proxy, RelationType::RunsOn, &front).await?;
    let mut listeners = Vec::new();

    for ip in [&router, &spare] {
        listeners.push(
            create!(HopListener {
                hop: &proxy,
                ip,
                port: 443u16
            })
            .await?,
        );
    }

    let (shop, shop_web) = service("shop", &[&front]).await?;
    let (blog, blog_web) = service("blog", &[&back]).await?;
    let (stock, _) = service("stock", &[&back]).await?;
    publish("shop.example.com", &router, &listeners[0], &shop_web).await?;
    publish("blog.example.com", &spare, &listeners[1], &blog_web).await?;
    relate(&shop, RelationType::DependsOn, &stock).await?;

    let store = create!(DataStore {
        name: "postgres",
        kind: "postgresql"
    })
    .await?;
    let goods = create!(DataResource {
        store: &store,
        name: "goods",
        kind: "database"
    })
    .await?;
    relate(&stock, RelationType::BindsTo, &goods).await?;

    // A platform answers this one, without a rule that says so...
    let platform = create!(ComputeNode {
        name: "Vercel",
        category: ComputeCategory::ManagedPlatform
    })
    .await?;
    let (site, _) = service("www.example.com", &[&platform]).await?;
    point("www.example.com", "CNAME", "cname.vercel-dns.com").await?;

    let (shop_only, blog_only, both) = (
        vec!["shop.example.com"],
        vec!["blog.example.com"],
        vec!["blog.example.com", "shop.example.com"],
    );
    for (entity, expected) in [
        (EntityKey::from(&shop), &shop_only),
        ((&blog).into(), &blog_only),
        ((&stock).into(), &shop_only),
        ((&goods).into(), &shop_only),
        ((&store).into(), &shop_only),
        ((&router).into(), &shop_only),
        ((&spare).into(), &blog_only),
        ((&proxy).into(), &both),
        ((&front).into(), &both),
        ((&back).into(), &both),
        ((&site).into(), &vec!["www.example.com"]),
        ((&platform).into(), &vec!["www.example.com"]),
    ] {
        assert_eq!(&hostnames_of(entity).await?, expected, "{entity}");
    }

    // The proxy sends requests for the blog elsewhere, so nothing of the blog comes with the shop...
    let model = map().await?;
    let found = in_focus(&model, &format!("deploy-{}", shop.id)).await?;
    assert!(found.contains(&"proxy"));
    assert!(found.contains(&"203.0.113.10"));
    assert!(!found.contains(&"203.0.113.11"));
    assert!(!found.contains(&"blog"));
    let found = in_focus(&model, &format!("ip-{}", spare.id)).await?;
    assert!(found.contains(&"blog"));
    assert!(!found.contains(&"shop"));

    Ok(())
}

#[laravel::test]
async fn an_app_without_a_recorded_hostname_is_still_behind_its_proxy(_app: Application) -> laravel::Result<()> {
    let ip = create!(Ip {
        address: "203.0.113.10",
        exposure: Exposure::Public
    })
    .await?;
    let proxy = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy
    })
    .await?;
    let listener = create!(HopListener {
        hop: &proxy,
        ip: &ip,
        port: 443u16
    })
    .await?;
    let (_, blog_web) = service("blog", &[]).await?;
    let (shop, shop_web) = service("shop", &[]).await?;
    publish("blog.example.com", &ip, &listener, &blog_web).await?;
    create!(HopRule {
        listener: &listener,
        match_host: "shop.example.org",
        target_workload: &shop_web,
        target_port: 8080u16
    })
    .await?;

    let model = map().await?;
    let found = in_focus(&model, &format!("ip-{}", ip.id)).await?;
    assert!(found.contains(&"blog") && found.contains(&"shop"), "{found:?}");
    let mut found = in_focus(&model, &format!("deploy-{}", shop.id)).await?;
    found.sort_unstable();
    assert_eq!(found, ["203.0.113.10", "proxy", "shop"]);

    // The blog also has a name that isn't recorded, at another address of the same proxy...
    let spare = create!(Ip {
        address: "203.0.113.11",
        exposure: Exposure::Public
    })
    .await?;
    let other = create!(HopListener {
        hop: &proxy,
        ip: &spare,
        port: 443u16
    })
    .await?;
    create!(HopRule {
        listener: &other,
        match_host: "blog.example.org",
        target_workload: &blog_web,
        target_port: 8080u16
    })
    .await?;
    let model = map().await?;
    let mut found = in_focus(&model, &format!("ip-{}", spare.id)).await?;
    found.sort_unstable();
    assert_eq!(found, ["203.0.113.11", "blog", "proxy"]);

    Ok(())
}

#[laravel::test]
async fn a_rule_counts_unless_dns_is_known_to_lead_elsewhere(_app: Application) -> laravel::Result<()> {
    let mut entrances = Vec::new();
    for (name, address) in [("front", "203.0.113.10"), ("back", "203.0.113.20")] {
        let ip = create!(Ip {
            address,
            exposure: Exposure::Public
        })
        .await?;
        let hop = create!(Hop {
            name,
            category: HopCategory::Proxy
        })
        .await?;
        let listener = create!(HopListener {
            hop: &hop,
            ip: &ip,
            port: 443u16
        })
        .await?;
        entrances.push((ip, listener));
    }
    let [(front, at_front), (back, at_back)] = &entrances[..] else {
        unreachable!()
    };

    // The load balancer that this one goes through isn't in the inventory...
    point("shop.example.com", "CNAME", "lb.example.net").await?;
    point("*.example.org", "A", &front.address).await?;
    point("docs.example.com", "A", &front.address).await?;
    point("wiki.example.net", "A", &front.address).await?;
    for (match_host, listeners) in [
        ("shop.example.com", vec![at_back]),
        ("blog.example.org", vec![at_back]),
        ("docs.example.com", vec![at_front, at_back]),
        ("*.example.net", vec![at_front]),
        ("wiki.example.net", vec![at_back]),
    ] {
        let (_, workload) = service(match_host, &[]).await?;
        for listener in listeners {
            create!(HopRule {
                listener,
                match_host,
                target_workload: &workload,
                target_port: 8080u16
            })
            .await?;
        }
    }

    let model = map().await?;
    let mut found = in_focus(&model, &format!("ip-{}", back.id)).await?;
    found.sort_unstable();
    assert_eq!(found, ["203.0.113.20", "back", "blog.example.org", "shop.example.com"]);

    Ok(())
}

#[laravel::test]
async fn what_answers_at_a_server_can_be_anything_on_it(_app: Application) -> laravel::Result<()> {
    let nas = create!(ComputeNode {
        name: "nas",
        category: ComputeCategory::Host,
        attributes: json!({ "recorded_public_ip": "192.168.88.10" }),
    })
    .await?;
    service("files", &[&nas]).await?;
    service("photos", &[&nas]).await?;
    service("elsewhere", &[&host("vm-1").await?]).await?;
    let ip = create!(Ip { address: "203.0.113.8" }).await?;
    let router = create!(Hop {
        name: "Kantor",
        category: HopCategory::Forwarding,
        kind: "nat"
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
        attributes: json!({ "service": "tcp://192.168.88.10:443" }),
    })
    .await?;
    let model = map().await?;

    let found = look_at(Selection {
        focus: Some(Focus::Node(format!("hop-{}", router.id))),
        open: model
            .items
            .iter()
            .filter(|item| item.group)
            .map(|item| item.id.clone())
            .collect(),
        ..Selection::default()
    })
    .await?
    .model;

    assert_eq!(inside(&found, "nas"), ["files", "photos"]);
    assert_eq!(
        found
            .item(&format!("group-host-{}", nas.id))
            .and_then(|group| group.count),
        Some(2)
    );
    assert!(!titles(&found).contains(&"vm-1"));

    Ok(())
}

#[laravel::test]
async fn a_machine_stands_for_the_clusters_and_servers_on_it(_app: Application) -> laravel::Result<()> {
    let hypervisor = host("pve-1").await?;
    let [first, second] = [host("node-1").await?, host("node-2").await?];
    let k8s = cluster("k8s").await?;

    relate(&second, RelationType::RunsOn, &hypervisor).await?;
    for node in [&first, &second] {
        relate(&k8s, RelationType::RunsOn, node).await?;
    }

    service("app.example.com", &[&k8s]).await?;
    point("app.example.com", "CNAME", "lb.example.net").await?;

    for entity in [&k8s, &first, &second, &hypervisor] {
        assert_eq!(hostnames_of(entity).await?, ["app.example.com"], "{}", entity.name);
    }

    Ok(())
}

#[laravel::test]
async fn a_group_in_focus_stays_closed(_app: Application) -> laravel::Result<()> {
    let [server, other] = [host("vm-1").await?, host("vm-2").await?];
    let (app, _) = service("app.example.com", &[&server]).await?;
    let (login, _) = service("login", &[&other]).await?;
    relate(&app, RelationType::DependsOn, &login).await?;
    point("app.example.com", "CNAME", "lb.example.net").await?;
    point("www.example.org", "CNAME", "lb.example.net").await?;

    let found = look_at(Selection {
        focus: Some(Focus::Node(format!("group-host-{}", server.id))),
        reveal: true,
        ..Selection::default()
    })
    .await?;

    assert_eq!(inside(&found.model, "DNS"), ["app.example.com"]);
    assert_eq!(found.model.item("group-dns").and_then(|group| group.count), Some(1));
    assert_eq!(inside(&found.model, "vm-2"), ["login"]);
    assert!(titles(&found.model).contains(&"vm-1"));
    assert!(inside(&found.model, "vm-1").is_empty());
    assert_eq!(
        lines(&found.model),
        ["Internet -> app.example.com", "vm-1 -> login [memanggil]"]
    );

    Ok(())
}

#[laravel::test]
async fn a_closed_group_only_shows_what_is_in_focus(_app: Application) -> laravel::Result<()> {
    let [server, other] = [host("vm-1").await?, host("vm-2").await?];
    service("shop.example.com", &[&other]).await?;
    service("blog.example.com", &[&server]).await?;
    point("shop.example.com", "CNAME", "lb.example.net").await?;
    point("blog.example.com", "CNAME", "lb.example.net").await?;
    let blog = id_of(&map().await?, TopologyLayer::App, "blog.example.com");

    let found = look_at(Selection {
        focus: Some(Focus::Node(blog)),
        ..Selection::default()
    })
    .await?;
    let counts: Vec<_> = found
        .model
        .items
        .iter()
        .filter_map(|item| Some((item.title.as_str(), item.count?)))
        .collect();

    assert_eq!(counts, [("DNS", 1), ("LAN", 1)]);

    Ok(())
}

#[laravel::test]
async fn a_project_shows_what_its_requests_pass(_app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;

    let portal = look_at(project("Portal").await?).await?;
    // The firewall has no project of its own, but requests for the portal go through it...
    assert!(titles(&portal.model).contains(&"Contoh ISP"));
    assert!(!titles(&portal.model).contains(&"toko"));
    assert_eq!(portal.subdomains.len(), 5);

    let toko = look_at(project("Toko").await?).await?;
    assert_eq!(
        titles(&toko.model),
        ["Internet", "Ruang server", "Data", "Layanan luar"]
    );
    assert_eq!(toko.subdomains.len(), 1);

    let mut shop = Subdomain::query()
        .filter(Subdomain::hostname.eq("shop.example.org"))
        .first_or_fail()
        .await?;
    update!(shop {
        lifecycle: Lifecycle::Decommissioned
    })
    .await?;
    assert_eq!(look_at(project("Toko").await?).await?.subdomains, []);

    Ok(())
}

#[laravel::test]
async fn an_app_without_a_rule_gets_a_dashed_line(_app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;
    HopRule::query()
        .filter(HopRule::match_host.is_not_null())
        .delete()
        .await?;

    let model = map().await?;

    assert!(lines(&model).contains(&"proxy-production ..> www.example.com [rute ?] !".to_owned()));
    // Nobody has written down which hostnames the proxy answers...
    assert!(lines(&model).contains(&"fw-edge -> proxy-production [443] !".to_owned()));

    Ok(())
}

#[laravel::test]
async fn a_router_leads_to_the_server_behind_it(_app: Application) -> laravel::Result<()> {
    let ip = create!(Ip {
        address: "203.0.113.8",
        exposure: Exposure::Public
    })
    .await?;
    let server = create!(ComputeNode {
        name: "nas",
        category: ComputeCategory::Host,
        attributes: json!({ "recorded_public_ip": "192.168.88.10" }),
    })
    .await?;
    let router = create!(Hop {
        name: "Kantor",
        category: HopCategory::Forwarding,
        kind: "nat",
        managed_by: "mikrotik",
    })
    .await?;
    let listener = create!(HopListener {
        hop: &router,
        ip: &ip,
        port: 8443
    })
    .await?;
    create!(HopRule {
        listener: &listener,
        attributes: json!({ "service": "tcp://192.168.88.10:5001" }),
    })
    .await?;

    let model = map().await?;
    let nat = model
        .item(&format!("hop-{}", router.id))
        .expect("the router is on the map");

    assert_eq!(nat.icon, "simple-icons:mikrotik");
    assert_eq!(lines(&model), ["203.0.113.8 -> Kantor", "Kantor -> nas [5001]"]);
    assert!(model.item(&format!("group-host-{}", server.id)).is_some());

    Ok(())
}

#[laravel::test]
async fn a_cluster_is_next_to_the_servers_it_runs_on(_app: Application) -> laravel::Result<()> {
    let production = cluster("k8s-production").await?;
    let [first, second] = [host("node-1").await?, host("node-2").await?];
    let small = cluster("k3s-lab").await?;
    let lab = host("lab").await?;

    for (cluster, node) in [(&production, &first), (&production, &second), (&small, &lab)] {
        relate(cluster, RelationType::RunsOn, node).await?;
    }

    let model = map().await?;
    let item = |server: &ComputeNode| {
        model
            .item(&format!("group-host-{}", server.id))
            .expect("the server is on the map")
    };

    assert_eq!(item(&production).subtitle, "Cluster di 2 server");
    assert_eq!(item(&production).parent_id, item(&first).parent_id);
    assert_eq!(item(&small).parent_id.as_deref(), Some(item(&lab).id.as_str()));
    assert!(
        [&first, &second, &lab]
            .iter()
            .all(|node| item(node).kind == TopologyKind::Host)
    );

    Ok(())
}

#[laravel::test]
async fn a_server_is_reached_without_any_hop(_app: Application) -> laravel::Result<()> {
    let server = create!(ComputeNode {
        name: "vps-1",
        category: ComputeCategory::Host,
        host_type: HostType::Vps,
        attributes: json!({ "recorded_public_ip": "203.0.113.8" }),
    })
    .await?;
    create!(Ip { address: "203.0.113.8" }).await?;

    for (hostname, record_type, target) in [
        ("example.com", "A", "203.0.113.8"),
        ("www.example.com", "CNAME", "example.com"),
    ] {
        let subdomain = create!(Subdomain { hostname }).await?;
        create!(DnsRecord {
            subdomain: &subdomain,
            record_type,
            target
        })
        .await?;
    }

    let model = map().await?;

    assert_eq!(
        lines(&model),
        [
            "Internet -> example.com",
            "Internet -> www.example.com",
            "example.com -> 203.0.113.8 [A]",
            "www.example.com -> 203.0.113.8 [CNAME]",
            "203.0.113.8 -> vps-1",
        ]
    );
    let host = model
        .item(&format!("group-host-{}", server.id))
        .expect("the server is on the map");
    assert_eq!(host.parent_id.as_deref(), Some("group-cloud"));
    assert!(model.item("group-lan").is_none());

    Ok(())
}

#[laravel::test]
async fn servers_are_grouped_by_where_they_are(_app: Application) -> laravel::Result<()> {
    let provider = create!(Provider::factory() { name: "Contoh Cloud" }).await?;

    for (name, location) in [
        ("node-1", "ap-southeast-1a"),
        ("node-2", "ap-southeast-1b"),
        ("node-3", "ap-southeast-3a"),
    ] {
        create!(ComputeNode {
            name,
            category: ComputeCategory::Host,
            host_type: HostType::CloudInstance,
            provider: &provider,
            location,
        })
        .await?;
    }

    for (name, site) in [("rack-1", "DC 1"), ("rack-2", "dc-1"), ("rack-3", "DC 2")] {
        create!(ComputeNode {
            name,
            category: ComputeCategory::Host,
            host_type: HostType::BareMetal,
            site,
        })
        .await?;
    }

    for (name, cidr, address) in [
        ("Gudang", "10.0.1.0/24", "10.0.1.5"),
        ("Toko", "10.0.2.0/24", "10.0.2.5"),
    ] {
        create!(Network { name, cidr }).await?;
        let (_, mut workload) = service(name, &[&host(&format!("mini-{name}")).await?]).await?;
        update!(workload {
            listen_address: address
        })
        .await?;
    }

    let model = map().await?;
    let places: Vec<_> = model
        .items
        .iter()
        .filter(|item| item.parent_id.is_none() && item.layer == TopologyLayer::Compute)
        .map(|item| (item.title.as_str(), item.subtitle.as_str(), inside(&model, &item.id)))
        .collect();

    assert_eq!(
        places,
        [
            ("DC 1", "Server", vec!["rack-1", "rack-2"]),
            ("DC 2", "Server", vec!["rack-3"]),
            ("Gudang", "10.0.1.0/24", vec!["mini-Gudang"]),
            ("Toko", "10.0.2.0/24", vec!["mini-Toko"]),
            ("Contoh Cloud", "ap-southeast-1", vec!["node-1", "node-2"]),
            ("Contoh Cloud", "ap-southeast-3", vec!["node-3"]),
        ]
    );

    Ok(())
}

#[laravel::test]
async fn an_app_is_shown_on_every_server_it_runs_on(_app: Application) -> laravel::Result<()> {
    let [jakarta, surabaya] = [cluster("k8s-jakarta").await?, cluster("k8s-surabaya").await?];
    let edge = host("edge-1").await?;
    let proxy = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy
    })
    .await?;
    relate(&proxy, RelationType::RunsOn, &edge).await?;
    let listener = create!(HopListener {
        hop: &proxy,
        port: 443u16
    })
    .await?;
    let (_, mut dispatch) = service("dispatch", &[&jakarta, &surabaya]).await?;
    update!(dispatch {
        instance_count: 60,
        min_instances: 20,
        max_instances: 200
    })
    .await?;
    create!(HopRule {
        listener: &listener,
        match_host: "dispatch.example.com",
        target_workload: &dispatch,
        target_port: 8080u16
    })
    .await?;

    let model = map().await?;

    assert_eq!(inside(&model, "k8s-jakarta"), ["dispatch"]);
    assert_eq!(inside(&model, "k8s-surabaya"), ["dispatch"]);
    assert_eq!(
        lines(&model),
        ["proxy -> dispatch [:443 → 8080]", "proxy -> dispatch [:443 → 8080]"]
    );
    assert!(
        model
            .items
            .iter()
            .filter(|item| item.title == "dispatch")
            .all(|item| item.scale.as_deref() == Some("×60 (20–200) di 2 cluster"))
    );

    Ok(())
}

#[laravel::test]
async fn apps_are_connected_to_the_apps_and_services_they_call(_app: Application) -> laravel::Result<()> {
    let [first, second] = [host("vm-1").await?, host("vm-2").await?];
    let (order, _) = service("order", &[&first, &second]).await?;
    let (payment, _) = service("payment", &[&second]).await?;
    service("search", &[&first]).await?;
    let gateway = create!(ExternalService {
        name: "Contoh Pay",
        kind: "payment"
    })
    .await?;
    relate(&order, RelationType::DependsOn, &payment).await?;
    relate(&payment, RelationType::DependsOn, &gateway).await?;

    let model = map().await?;

    assert_eq!(
        lines(&model),
        [
            "order -> payment [memanggil]",
            "order -> payment [memanggil]",
            "payment ..> Contoh Pay [memakai layanan]",
        ]
    );
    assert_eq!(inside(&model, "Layanan luar"), ["Contoh Pay"]);

    // Everything that an app needs is in focus with it, also what it needs only through another app...
    let found = in_focus(&model, &format!("deploy-{}", order.id)).await?;
    assert!(found.contains(&"payment"));
    assert!(found.contains(&"Contoh Pay"));
    assert!(!found.contains(&"search"));

    let project = Project::factory().create().await?;
    relate(&order, RelationType::BelongsToProject, &project).await?;
    let scoped = look_at(Selection {
        scope: Some((&project).into()),
        open: model.items.iter().map(|item| item.id.clone()).collect(),
        ..Selection::default()
    })
    .await?;

    assert!(titles(&scoped.model).contains(&"payment"));
    assert!(!titles(&scoped.model).contains(&"search"));

    Ok(())
}

#[laravel::test]
async fn data_is_on_the_server_that_holds_it(_app: Application) -> laravel::Result<()> {
    let mut stores = Vec::new();

    for name in ["primary", "replica"] {
        let store = create!(DataStore {
            name,
            category: "database",
            kind: "postgres"
        })
        .await?;
        relate(&store, RelationType::RunsOn, &host(&format!("db-{name}")).await?).await?;
        stores.push(store);
    }

    relate(&stores[1], RelationType::ReplicaOf, &stores[0]).await?;
    create!(DataStore { name: "warehouse" }).await?;

    let model = map().await?;

    assert_eq!(inside(&model, "db-primary"), ["primary"]);
    assert_eq!(inside(&model, "db-replica"), ["replica"]);
    assert_eq!(inside(&model, "Data"), ["warehouse"]);
    assert_eq!(lines(&model), ["primary ..> replica [replikasi]"]);

    Ok(())
}

#[laravel::test]
async fn a_name_with_several_addresses_leads_to_all_of_them(_app: Application) -> laravel::Result<()> {
    for (hostname, record_type, target) in [
        ("lb.example.com", "A", "192.0.2.1"),
        ("lb.example.com", "A", "192.0.2.2"),
        ("www.example.com", "CNAME", "lb.example.com"),
    ] {
        let subdomain = Subdomain::query()
            .filter(Subdomain::hostname.eq(hostname))
            .first()
            .await?;
        let subdomain = match subdomain {
            Some(subdomain) => subdomain,
            None => create!(Subdomain { hostname }).await?,
        };
        create!(DnsRecord {
            subdomain: &subdomain,
            record_type,
            target
        })
        .await?;
    }
    for address in ["192.0.2.1", "192.0.2.2"] {
        create!(Ip { address }).await?;
    }

    let lines = lines(&map().await?);

    assert!(lines.contains(&"www.example.com -> 192.0.2.1 [CNAME]".to_owned()));
    assert!(lines.contains(&"www.example.com -> 192.0.2.2 [CNAME]".to_owned()));

    Ok(())
}

#[laravel::test]
async fn a_certificate_is_shown_once_for_every_hop(_app: Application) -> laravel::Result<()> {
    for name in ["proxy-1", "proxy-2"] {
        let hop = create!(Hop {
            name,
            category: HopCategory::Proxy
        })
        .await?;

        for port in [443u16, 8443] {
            let listener = create!(HopListener { hop: &hop, port }).await?;
            create!(Certificate {
                listener: &listener,
                hostnames: "*.example.com"
            })
            .await?;
        }
    }

    let model = map().await?;

    assert_eq!(
        titles(&model).iter().filter(|title| **title == "*.example.com").count(),
        2
    );

    Ok(())
}

#[laravel::test]
async fn servers_that_host_each_other_stay_on_the_map(_app: Application) -> laravel::Result<()> {
    let deployment = Deployment::factory().create().await?;
    let mut servers = Vec::new();

    for name in ["a", "b", "c"] {
        let server = host(name).await?;
        let workload = create!(Workload {
            deployment: &deployment
        })
        .await?;
        relate(&workload, RelationType::RunsOn, &server).await?;
        servers.push(server);
    }

    relate(&servers[0], RelationType::RunsOn, &servers[1]).await?;
    relate(&servers[1], RelationType::RunsOn, &servers[2]).await?;
    // Only an older version let the loop be closed...
    db::table("relations")
        .insert(db::values! {
            rel_type: "runs_on",
            from_type: "compute_node",
            from_id: servers[2].id,
            to_type: "compute_node",
            to_id: servers[0].id,
        })
        .await?;

    let model = map().await?;
    let parents: Vec<_> = model
        .items
        .iter()
        .filter_map(|item| Some((title(&model, item.parent_id.as_deref()?), item.id.as_str())))
        .collect();

    // A deployment on several servers is shown on each...
    assert_eq!(
        parents,
        [
            ("LAN", format!("group-host-{}", servers[0].id).as_str()),
            ("LAN", format!("group-host-{}", servers[1].id).as_str()),
            ("LAN", format!("group-host-{}", servers[2].id).as_str()),
            ("a", format!("deploy-{}", deployment.id).as_str()),
            ("b", format!("deploy-{}-{}", deployment.id, servers[1].id).as_str()),
            ("c", format!("deploy-{}-{}", deployment.id, servers[2].id).as_str()),
        ]
    );

    Ok(())
}

#[laravel::test]
async fn a_map_is_written_down_for_mermaid(_app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;

    let model = map().await?;
    let isp = id_of(&model, TopologyLayer::Nat, "Contoh ISP");
    let visible = collapse_model(&model, &BTreeSet::from([isp.clone()]), &BTreeSet::new());
    let mermaid = to_mermaid(&visible);

    assert!(to_mermaid(&model).contains(r"[example.com, \*.example.com, "));

    let id = |layer, title| id_of(&model, layer, title).replace('-', "_");
    let isp = isp.replace('-', "_");
    let nat = id(TopologyLayer::Nat, "fw-edge");
    let ip = id(TopologyLayer::Ip, "192.0.2.10");
    let site = id(TopologyLayer::Compute, "Ruang server");

    for line in [
        "architecture-beta".to_owned(),
        format!("    group {isp}(cloud)[Contoh ISP]"),
        "    service internet(internet)[Internet]".to_owned(),
        "    service group_dns(internet)[DNS]".to_owned(),
        format!("    service {nat}(server)[fw-edge] in {isp}"),
        format!("    service {site}(server)[Ruang server]"),
        "    service group_data(database)[Data]".to_owned(),
        "    service group_external(cloud)[Layanan luar]".to_owned(),
        "    internet:R --> L:group_dns".to_owned(),
        format!("    {ip}:R --> L:{nat}"),
        format!("    {nat}:R --> L:{site}"),
        format!("    {site}:R -- L:group_data"),
    ] {
        assert!(
            mermaid.lines().any(|other| other == line),
            "{line} is missing in {mermaid}"
        );
    }

    Ok(())
}

#[laravel::test]
async fn only_people_who_are_logged_in_see_the_map(app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;
    let user = User::factory().create().await?;
    let project = Project::query()
        .filter(Project::name.eq("Toko"))
        .first_or_fail()
        .await?;

    for path in ["/api/topology", "/api/topology/view", "/api/topology/mermaid"] {
        app.get(path)
            .header("accept", "application/json")
            .await
            .assert_unauthorized();
    }

    app.get("/topology").acting_as(&user).await.assert_ok();
    app.get("/api/topology")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_json(json!({ "items": [{ "id": "internet", "parentId": null, "entityType": null }] }))
        .assert_json_path("edges.0.kind", "request");
    app.get(format!("/api/topology?project=project:{}", project.id))
        .acting_as(&user)
        .await
        .assert_json_count_at("items", 10);
    app.get("/api/topology/view?open[]=group-dns&hidden[]=data")
        .acting_as(&user)
        .await
        .assert_json_path("open", json!(["group-dns"]))
        .assert_json_count_at("items", 12)
        .assert_json_count_at("subdomains", 6);
    app.get("/api/topology/mermaid")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_download("topologi.mmd");

    for unknown in ["project:0", "server:1", "nonsense"] {
        app.get(format!("/api/topology?project={unknown}"))
            .acting_as(&user)
            .await
            .assert_not_found();
    }

    Ok(())
}

#[laravel::test]
async fn a_closed_map_of_problems_keeps_the_groups_that_hold_them(_app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;

    let closed = look_at(Selection {
        problems_only: true,
        ..Selection::default()
    })
    .await?;

    assert!(!closed.model.items.is_empty());
    assert!(
        closed.model.items.iter().any(|item| item.group && item.problem),
        "{:?}",
        titles(&closed.model)
    );

    Ok(())
}

#[laravel::test]
async fn broken_paths_that_share_hops_keep_every_broken_hostname(_app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;

    let whole = map().await?;
    let open = look_at(Selection {
        open: whole
            .items
            .iter()
            .filter(|item| item.group)
            .map(|item| item.id.clone())
            .collect(),
        problems_only: true,
        ..Selection::default()
    })
    .await?;
    let names = titles(&open.model);

    assert!(names.contains(&"api.example.com"), "{names:?}");
    assert!(names.contains(&"docs.example.net"), "{names:?}");

    Ok(())
}

#[laravel::test]
async fn an_open_server_with_a_problem_keeps_the_hostnames_that_lead_to_it(_app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;

    let whole = map().await?;
    let open = look_at(Selection {
        open: BTreeSet::from([
            "group-dns".to_owned(),
            id_of(&whole, TopologyLayer::Compute, "Ruang server"),
            id_of(&whole, TopologyLayer::Compute, "hypervisor-1"),
            id_of(&whole, TopologyLayer::Compute, "vm-app-1"),
        ]),
        problems_only: true,
        ..Selection::default()
    })
    .await?;
    let names = titles(&open.model);

    assert!(names.contains(&"vm-app-1"), "{names:?}");
    assert!(names.contains(&"www.example.com"), "{names:?}");
    assert!(names.contains(&"api.example.com"), "{names:?}");

    Ok(())
}

#[laravel::test]
async fn mermaid_of_problems_is_the_filtered_map(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let ok_zone = create!(Domain { name: "ok.example" }).await?;
    let broken_zone = create!(Domain { name: "rusak.example" }).await?;
    create!(ComputeNode {
        name: "vps-ok",
        category: ComputeCategory::Host,
        host_type: HostType::Vps,
        ownership: Ownership::SelfOwned,
        attributes: json!({ "recorded_public_ip": "203.0.113.8" }),
    })
    .await?;
    create!(Ip { address: "203.0.113.8" }).await?;
    let ok = create!(Subdomain {
        hostname: "www.ok.example",
        domain: &ok_zone
    })
    .await?;
    create!(DnsRecord {
        subdomain: &ok,
        record_type: "A",
        target: "203.0.113.8"
    })
    .await?;
    let broken = create!(Subdomain {
        hostname: "www.rusak.example",
        domain: &broken_zone
    })
    .await?;
    create!(DnsRecord {
        subdomain: &broken,
        record_type: "A",
        target: "198.51.100.10"
    })
    .await?;
    let filtered = look_at(Selection {
        open: BTreeSet::from(["group-dns".to_owned()]),
        problems_only: true,
        ..Selection::default()
    })
    .await?;
    let mermaid = app
        .get("/api/topology/mermaid?open[]=group-dns&problems=1")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_download("topologi.mmd")
        .text();
    let whole = app
        .get("/api/topology/mermaid?open[]=group-dns")
        .acting_as(&user)
        .await
        .assert_ok()
        .text();

    assert_eq!(mermaid, to_mermaid(&filtered.model));
    assert_ne!(mermaid, whole);
    assert!(mermaid.contains("www.rusak.example"), "{mermaid}");
    assert!(!mermaid.contains("www.ok.example"), "{mermaid}");
    assert!(whole.contains("www.ok.example"), "{whole}");

    Ok(())
}

#[laravel::test]
async fn a_bad_rule_on_a_shared_proxy_keeps_only_the_broken_hostname(_app: Application) -> laravel::Result<()> {
    let ip = create!(Ip {
        address: "203.0.113.10",
        exposure: Exposure::Public
    })
    .await?;
    let hop = create!(Hop {
        name: "nginx-bersama",
        category: HopCategory::Proxy,
        kind: "nginx"
    })
    .await?;
    let listener = create!(HopListener {
        hop: &hop,
        ip: &ip,
        port: 443u16
    })
    .await?;
    let mut subdomains = Vec::new();
    for (host, listen_port) in [
        ("rusak.example.com", 3000u16),
        ("sehat1.example.com", 8080),
        ("sehat2.example.com", 8080),
    ] {
        let app = create!(App {
            service_name: host.split('.').next().unwrap_or_default()
        })
        .await?;
        let deployment = create!(Deployment::factory() { app: &app }).await?;
        let workload = create!(Workload {
            deployment: &deployment,
            listen_port
        })
        .await?;
        let subdomain = create!(Subdomain::factory() { hostname: host }).await?;
        create!(DnsRecord {
            subdomain: &subdomain,
            record_type: "A",
            target: "203.0.113.10"
        })
        .await?;
        create!(HopRule {
            listener: &listener,
            match_host: host,
            target_workload: &workload,
            target_port: 8080u16
        })
        .await?;
        subdomains.push(subdomain);
    }
    let (rusak, sehat1) = (&subdomains[0], &subdomains[1]);
    let open = BTreeSet::from(["group-dns".to_owned()]);
    let look_rule = |selection: Selection| async move {
        let graph = Graph::load().await?;
        let paths = graph.paths();
        let mut problems = graph.problems(&paths);
        problems.retain(|problem| problem.code == ProblemCode::PortMismatch);

        Ok::<_, laravel::Error>(view(&graph, &paths, &problems, &selection))
    };

    let filtered = look_rule(Selection {
        open: open.clone(),
        problems_only: true,
        ..Selection::default()
    })
    .await?;
    let hosts: Vec<_> = filtered
        .model
        .items
        .iter()
        .filter(|item| item.entity_type == Some(EntityType::DnsRecord))
        .map(|item| item.title.as_str())
        .collect();
    assert_eq!(hosts, ["rusak.example.com"]);

    let healthy_focus = look_rule(Selection {
        open: open.clone(),
        problems_only: true,
        focus: Some(Focus::Subdomain(sehat1.id)),
        reveal: true,
        ..Selection::default()
    })
    .await?;
    assert!(healthy_focus.focus.is_none());
    let focused_names = titles(&healthy_focus.model);
    assert!(focused_names.contains(&"Internet"), "{focused_names:?}");
    assert!(focused_names.contains(&"rusak.example.com"), "{focused_names:?}");
    assert!(focused_names.contains(&"nginx-bersama"), "{focused_names:?}");
    assert!(!focused_names.contains(&"sehat1.example.com"), "{focused_names:?}");

    let broken_focus = look_rule(Selection {
        open,
        problems_only: true,
        focus: Some(Focus::Subdomain(rusak.id)),
        reveal: true,
        ..Selection::default()
    })
    .await?;
    assert!(broken_focus.focus.is_some());
    assert!(titles(&broken_focus.model).contains(&"rusak.example.com"));

    Ok(())
}

#[laravel::test]
async fn healthy_focus_with_problems_filter_keeps_other_broken_hosts(_app: Application) -> laravel::Result<()> {
    let ok_zone = create!(Domain { name: "ok.example" }).await?;
    let broken_zone = create!(Domain { name: "rusak.example" }).await?;
    create!(ComputeNode {
        name: "vps-ok",
        category: ComputeCategory::Host,
        host_type: HostType::Vps,
        ownership: Ownership::SelfOwned,
        attributes: json!({ "recorded_public_ip": "203.0.113.8" }),
    })
    .await?;
    create!(Ip { address: "203.0.113.8" }).await?;
    let ok = create!(Subdomain {
        hostname: "www.ok.example",
        domain: &ok_zone
    })
    .await?;
    create!(DnsRecord {
        subdomain: &ok,
        record_type: "A",
        target: "203.0.113.8"
    })
    .await?;
    let broken = create!(Subdomain {
        hostname: "www.rusak.example",
        domain: &broken_zone
    })
    .await?;
    create!(DnsRecord {
        subdomain: &broken,
        record_type: "A",
        target: "198.51.100.10"
    })
    .await?;

    let view = look_at(Selection {
        open: BTreeSet::from(["group-dns".to_owned()]),
        problems_only: true,
        focus: Some(Focus::Subdomain(ok.id)),
        reveal: true,
        ..Selection::default()
    })
    .await?;

    assert!(view.focus.is_none());
    let names = titles(&view.model);
    assert!(names.contains(&"www.rusak.example"), "{names:?}");
    assert!(!names.contains(&"www.ok.example"), "{names:?}");

    Ok(())
}
