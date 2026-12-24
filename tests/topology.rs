use std::collections::BTreeSet;

use app::graph::Graph;
use app::models::{
    ComputeCategory, ComputeNode, Deployment, DnsRecord, EntityType, HopRule, HostType, Ip, Lifecycle, Project,
    Subdomain, User, Workload,
};
use app::seeders;
use app::topology::{
    Focus, Selection, TopologyEdge, TopologyLayer, TopologyModel, View, build_topology, collapse_model, path_through,
    to_mermaid, view,
};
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

/// Writes a map down by its titles, because IDs differ from one test run to the next.
fn outline(model: &TopologyModel) -> String {
    fn add(model: &TopologyModel, parent: Option<&str>, depth: usize, outline: &mut Vec<String>) {
        for item in model.items.iter().filter(|item| item.parent_id.as_deref() == parent) {
            let count = item.count.map(|count| format!(" ({count})")).unwrap_or_default();
            let problem = if item.problem { " !" } else { "" };
            let names = json!([item.layer, item.kind]);

            outline.push(format!(
                "{}{}{count} | {} | {}/{} | {} | {}{problem}",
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
            "LAN server",
            "Cloud / VPS"
        ]
    );
    assert_eq!(
        lines(&closed)[..5],
        [
            "Internet -> DNS",
            "LAN server ..> portal [memakai data]",
            "LAN server ..> api [memakai data]",
            "LAN server ..> toko [memakai data]",
            "Cloud / VPS ..> portal_staging [memakai data]",
        ]
    );
    // Lines that start and end inside the same group are gone...
    assert_eq!(
        lines(&closed)[5..],
        [
            "DNS -> Contoh ISP [A]",
            "DNS -> 203.0.113.8 [A]",
            "DNS -> Contoh ISP [CNAME]",
            "203.0.113.8 -> Cloud / VPS",
            "Contoh ISP -> LAN server [443]",
        ]
    );

    let open = BTreeSet::from([
        "group-lan".to_owned(),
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
            "LAN server",
            "hypervisor-1",
            "vm-app-1",
            "proxy-production",
            "api.example.com",
        ]
    );
    // What else is in those groups is left out, while the rest of the map stays...
    assert!(!titles(&model).contains(&"www.example.com"));
    assert!(titles(&model).contains(&"Cloud / VPS"));
    assert!(!titles(&model).contains(&"vps-staging"));
    assert!(titles(&model).contains(&"203.0.113.8"));
    assert_eq!(open.len(), 5);

    Ok(())
}

#[laravel::test]
async fn a_node_is_followed_both_ways(_app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;

    let model = map().await?;
    let path = path_through(&model, &id_of(&model, TopologyLayer::Proxy, "proxy-staging"));
    let on_path: Vec<_> = model
        .items
        .iter()
        .filter(|item| path.contains(&item.id))
        .map(|item| item.title.as_str())
        .collect();

    assert_eq!(
        on_path,
        [
            "Internet",
            "DNS",
            "staging.example.com",
            "203.0.113.8",
            "Cloud / VPS",
            "vps-staging",
            "proxy-staging",
            "staging.example.com",
        ]
    );
    assert!(path_through(&model, "nothing").is_empty());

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
    assert_eq!(titles(&toko.model), ["Internet", "LAN", "toko"]);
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
async fn servers_that_host_each_other_stay_on_the_map(_app: Application) -> laravel::Result<()> {
    use app::actions::relate;
    use app::models::RelationType;

    let deployment = Deployment::factory().create().await?;
    let mut servers = Vec::new();

    for name in ["a", "b", "c"] {
        let server = create!(ComputeNode {
            name,
            category: ComputeCategory::Host
        })
        .await?;
        let workload = create!(Workload {
            deployment: &deployment
        })
        .await?;
        relate(&workload, RelationType::RunsOn, &server).await?;
        servers.push(server);
    }

    for (guest, host) in [(0, 1), (1, 2), (2, 0)] {
        relate(&servers[guest], RelationType::RunsOn, &servers[host]).await?;
    }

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
    let database = id(TopologyLayer::Data, "portal");

    for line in [
        "architecture-beta".to_owned(),
        format!("    group {isp}(cloud)[Contoh ISP]"),
        "    service internet(internet)[Internet]".to_owned(),
        "    service group_dns(internet)[DNS]".to_owned(),
        format!("    service {nat}(server)[fw-edge] in {isp}"),
        format!("    service {database}(database)[portal]"),
        "    internet:R --> L:group_dns".to_owned(),
        format!("    {ip}:R --> L:{nat}"),
        format!("    {nat}:R --> L:group_lan"),
        format!("    group_lan:R -- L:{database}"),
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
        .assert_json_count_at("items", 6);
    app.get("/api/topology/view?open[]=group-dns&hidden[]=data")
        .acting_as(&user)
        .await
        .assert_json_path("open", json!(["group-dns"]))
        .assert_json_count_at("items", 11)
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
