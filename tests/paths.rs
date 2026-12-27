use app::actions::relate;
use app::graph::{Graph, Path, PathStatus, StepKind, StepNote};
use app::models::{
    Deployment, DnsRecord, Domain, EntityKey, EntityType, Hop, HopCategory, HopListener, HopRule, Ip, Provider,
    RelationType, Subdomain, Workload,
};
use app::seeders;
use laravel::model::create;
use laravel::testing::prelude::*;

async fn path_of(hostname: &str) -> laravel::Result<Path> {
    let graph = Graph::load().await?;
    let subdomain = graph.subdomain_named(hostname).expect("the subdomain exists");

    Ok(graph.path(subdomain))
}

fn kinds(path: &Path) -> Vec<StepKind> {
    path.steps.iter().map(|step| step.kind).collect()
}

fn notes(path: &Path) -> Vec<StepNote> {
    path.steps.iter().filter_map(|step| step.note).collect()
}

#[laravel::test]
async fn a_hostname_is_followed_from_dns_to_the_server(_app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;

    let path = path_of("api.example.com").await?;
    let labels: Vec<_> = path.steps.iter().map(|step| step.label.text.as_str()).collect();

    assert_eq!(path.status, PathStatus::Complete);
    assert_eq!(
        labels,
        [
            "192.0.2.10",
            "192.0.2.10",
            "fw-edge",
            "proxy-production",
            "api.example.com (Production) web",
            "vm-app-1",
            "hypervisor-1",
        ]
    );

    Ok(())
}

#[laravel::test]
async fn an_alias_takes_the_path_of_the_name_it_points_at(_app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;

    let path = path_of("docs.example.net").await?;

    assert_eq!(kinds(&path)[..3], [StepKind::Dns, StepKind::Dns, StepKind::Ip]);
    // The proxy has no rule for the alias itself, so visitors don't reach the site through it...
    assert_eq!(notes(&path), [StepNote::NoMatchingRule]);
    assert_eq!(path.status, PathStatus::Incomplete);

    Ok(())
}

#[laravel::test]
async fn a_path_tells_where_it_ends(_app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;

    let unknown_ip = path_of("old.example.net").await?;
    assert_eq!(unknown_ip.status, PathStatus::Error);
    assert_eq!(notes(&unknown_ip), [StepNote::IpNotInInventory]);

    let without_dns = path_of("shop.example.org").await?;
    assert_eq!(without_dns.status, PathStatus::NoDns);
    assert_eq!(notes(&without_dns), [StepNote::DnsUnknown, StepNote::RouteUnknown]);
    assert!(without_dns.workload_id.is_some());

    Ok(())
}

#[laravel::test]
async fn paths_that_go_in_circles_end(_app: Application) -> laravel::Result<()> {
    for (hostname, target) in [("a.example.com", "b.example.com"), ("b.example.com", "a.example.com")] {
        let subdomain = create!(Subdomain::factory() { hostname }).await?;
        create!(DnsRecord {
            subdomain: &subdomain,
            record_type: "CNAME",
            target
        })
        .await?;
    }

    let aliases = path_of("a.example.com").await?;
    assert_eq!(aliases.status, PathStatus::Error);
    assert_eq!(notes(&aliases), [StepNote::CnameLoop]);

    let subdomain = create!(Subdomain::factory() { hostname: "c.example.com" }).await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "192.0.2.10"
    })
    .await?;
    let ip = create!(Ip { address: "192.0.2.10" }).await?;
    let hop = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy
    })
    .await?;
    let listener = create!(HopListener {
        hop: &hop,
        ip: &ip,
        port: 443u16
    })
    .await?;
    create!(HopRule {
        listener: &listener,
        target_hop: &hop
    })
    .await?;

    assert_eq!(notes(&path_of("c.example.com").await?), [StepNote::HopLoop]);

    Ok(())
}

#[laravel::test]
async fn a_website_can_end_at_whoever_hosts_it(_app: Application) -> laravel::Result<()> {
    let provider = create!(Provider::factory() { name: "Contoh Hosting" }).await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    create!(Ip { address: "192.0.2.10" }).await?;

    for hostname in ["example.com", "www.example.com", "mail.example.com"] {
        let subdomain = create!(Subdomain::factory() { hostname, domain: &domain }).await?;
        create!(DnsRecord {
            subdomain: &subdomain,
            record_type: "A",
            target: "192.0.2.10"
        })
        .await?;
    }
    assert_eq!(notes(&path_of("example.com").await?), [StepNote::NoListener]);

    relate(&domain, RelationType::HostedAt, &provider).await?;

    for hostname in ["example.com", "www.example.com"] {
        let path = path_of(hostname).await?;
        assert_eq!(kinds(&path), [StepKind::Dns, StepKind::Ip, StepKind::Hosting]);
        assert_eq!(path.status, PathStatus::Complete);
    }
    assert_eq!(notes(&path_of("mail.example.com").await?), [StepNote::NoListener]);

    Ok(())
}

#[laravel::test]
async fn a_shared_address_leads_to_the_proxy_that_knows_the_host(_app: Application) -> laravel::Result<()> {
    let ip = create!(Ip { address: "192.0.2.10" }).await?;

    for (name, match_host) in [("proxy-1", "a.example.com"), ("proxy-2", "b.example.com")] {
        let subdomain = create!(Subdomain::factory() { hostname: match_host }).await?;
        create!(DnsRecord {
            subdomain: &subdomain,
            record_type: "A",
            target: "192.0.2.10"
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
            port: 80u16
        })
        .await?;
        create!(HopRule {
            listener: &listener,
            match_host
        })
        .await?;
    }

    for (hostname, proxy) in [("a.example.com", "proxy-1"), ("b.example.com", "proxy-2")] {
        assert_eq!(path_of(hostname).await?.steps[2].label.text, proxy);
    }

    Ok(())
}

#[laravel::test]
async fn a_router_decides_which_server_gets_the_requests(_app: Application) -> laravel::Result<()> {
    let mut proxies = Vec::new();

    // Both servers know the host, and were recorded with the address that they share...
    for (address, hostname) in [("192.0.2.10", "www.example.com"), ("192.0.2.20", "git.example.com")] {
        let ip = create!(Ip { address }).await?;
        let subdomain = create!(Subdomain::factory() { hostname }).await?;
        create!(DnsRecord {
            subdomain: &subdomain,
            record_type: "A",
            target: address
        })
        .await?;

        for name in ["old", "new"] {
            let proxy = create!(Hop {
                name: format!("{name} {hostname}"),
                category: HopCategory::Proxy
            })
            .await?;
            let listener = create!(HopListener {
                hop: &proxy,
                ip: &ip,
                port: 443u16
            })
            .await?;
            let deployment = Deployment::factory().create().await?;
            let workload = create!(Workload {
                deployment: &deployment,
                role: "web"
            })
            .await?;
            create!(HopRule {
                listener: &listener,
                match_host: hostname,
                target_workload: &workload,
                target_port: 8080u16
            })
            .await?;
            proxies.push(proxy);
        }
    }

    let mut routers = Vec::new();
    for (address, port, target) in [("192.0.2.10", 443u16, Some(&proxies[1])), ("192.0.2.20", 22u16, None)] {
        let ip = Ip::query().filter(Ip::address.eq(address)).first_or_fail().await?;
        let router = create!(Hop {
            name: format!("router {address}"),
            category: HopCategory::Forwarding
        })
        .await?;
        let listener = create!(HopListener {
            hop: &router,
            ip: &ip,
            port
        })
        .await?;
        create!(HopRule {
            listener: &listener,
            target_hop_id: target.map(|proxy| proxy.id),
            target_port: port,
            attributes: json!({ "service": format!("tcp://10.0.0.2:{port}") })
        })
        .await?;
        routers.push(router);
    }

    let path = path_of("www.example.com").await?;
    assert_eq!(path.steps[2].label.text, "router 192.0.2.10");
    assert_eq!(path.steps[3].label.text, "new www.example.com");
    assert!(path.reached.contains(&EntityKey::from(&routers[0])));
    assert!(!path.reached.contains(&EntityKey::from(&proxies[0])));

    // One that only passes SSH on has nothing to do with the website...
    let path = path_of("git.example.com").await?;
    assert_eq!(path.steps[2].label.text, "old git.example.com");
    assert!(!path.reached.contains(&EntityKey::from(&routers[1])));

    Ok(())
}

#[laravel::test]
async fn the_most_specific_rule_wins(_app: Application) -> laravel::Result<()> {
    let ip = create!(Ip { address: "192.0.2.10" }).await?;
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

    for (name, match_host) in [
        ("any", None),
        ("wildcard", Some("*.example.com")),
        ("exact", Some("app.example.com")),
    ] {
        let target = create!(Hop {
            name,
            category: HopCategory::Proxy
        })
        .await?;
        create!(HopRule {
            listener: &listener,
            match_host,
            target_hop: &target
        })
        .await?;
    }

    for (hostname, target) in [
        ("app.example.com", "exact"),
        ("other.example.com", "wildcard"),
        ("a.b.example.com", "any"),
        ("example.com", "any"),
    ] {
        let subdomain = create!(Subdomain::factory() { hostname }).await?;
        create!(DnsRecord {
            subdomain: &subdomain,
            record_type: "A",
            target: "192.0.2.10"
        })
        .await?;

        let path = path_of(hostname).await?;
        let hops: Vec<_> = path
            .steps
            .iter()
            .filter(|step| step.kind == StepKind::Hop && step.entity.is_some())
            .map(|step| step.label.text.as_str())
            .collect();

        assert_eq!(hops, ["proxy", target], "{hostname}");
    }

    Ok(())
}

#[laravel::test]
async fn a_subdomain_on_a_known_server_reaches_it_without_a_hop(_app: Application) -> laravel::Result<()> {
    use app::actions::relate;
    use app::models::{ComputeCategory, ComputeNode, RelationType, ServiceKind, Subscription};

    let server = create!(ComputeNode {
        name: "vps-1",
        category: ComputeCategory::Host,
        attributes: json!({ "recorded_public_ip": "203.0.113.10" }),
    })
    .await?;
    create!(Ip {
        address: "203.0.113.10"
    })
    .await?;
    let subscription = create!(Subscription {
        service_kind: ServiceKind::Vps,
        plan_name: "VPS 1",
        currency: "IDR",
    })
    .await?;
    relate(&subscription, RelationType::Covers, &server).await?;

    let subdomain = create!(Subdomain::factory() { hostname: "app.example.com" }).await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "203.0.113.10",
    })
    .await?;

    let graph = Graph::load().await?;
    let path = graph.path(graph.find::<Subdomain>(subdomain.id).expect("subdomain exists"));
    let trace = graph.trace(path.clone(), &graph.problems(std::slice::from_ref(&path)));

    assert_eq!(path.status, PathStatus::Complete);
    assert_eq!(kinds(&path), [StepKind::Dns, StepKind::Ip, StepKind::Server]);
    assert_eq!(path.servers, [server.id]);
    assert_eq!(trace.subscriptions, [EntityKey::from(&subscription)]);

    Ok(())
}

#[laravel::test]
async fn requests_are_followed_to_everything_they_are_spread_over(_app: Application) -> laravel::Result<()> {
    let subdomain = create!(Subdomain::factory() { hostname: "www.example.com" }).await?;
    let mut workloads = Vec::new();

    for address in ["192.0.2.1", "192.0.2.2"] {
        create!(DnsRecord {
            subdomain: &subdomain,
            record_type: "A",
            target: address
        })
        .await?;
        let ip = create!(Ip { address }).await?;
        let proxy = create!(Hop {
            name: address,
            category: HopCategory::Proxy
        })
        .await?;
        let listener = create!(HopListener {
            hop: &proxy,
            ip: &ip,
            port: 443u16
        })
        .await?;
        let deployment = Deployment::factory().create().await?;

        for (role, match_host) in [("web", Some("www.example.com")), ("fallback", None)] {
            let workload = create!(Workload {
                deployment: &deployment,
                role
            })
            .await?;
            create!(HopRule {
                listener: &listener,
                match_host,
                target_workload: &workload,
                target_port: 8080u16
            })
            .await?;
            workloads.push(EntityKey::from(&workload));
        }
    }

    let graph = Graph::load().await?;
    let path = graph.path(graph.find::<Subdomain>(subdomain.id).expect("the subdomain exists"));
    let reached: Vec<_> = path
        .reached
        .iter()
        .filter(|key| key.entity_type == EntityType::Workload)
        .copied()
        .collect();

    // Requests for a hostname with a rule of its own never get to the fallback...
    assert_eq!(reached, [workloads[0], workloads[2]]);
    assert_eq!(graph.trace(path, &[]).others, [workloads[2]]);

    Ok(())
}

#[laravel::test]
async fn a_wildcard_leads_to_the_names_below_it(_app: Application) -> laravel::Result<()> {
    let ip = create!(Ip { address: "192.0.2.10" }).await?;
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

    for (hostname, target) in [("*.example.com", "192.0.2.10"), ("old.example.com", "192.0.2.99")] {
        let subdomain = create!(Subdomain::factory() { hostname }).await?;
        create!(DnsRecord {
            subdomain: &subdomain,
            record_type: "A",
            target
        })
        .await?;
    }

    let mut workloads = Vec::new();
    // One that has DNS of its own leads elsewhere, and so does another domain...
    for match_host in [
        "shop.example.com",
        "api.eu.example.com",
        "old.example.com",
        "shop.example.org",
    ] {
        let deployment = Deployment::factory().create().await?;
        let workload = create!(Workload {
            deployment: &deployment
        })
        .await?;
        create!(HopRule {
            listener: &listener,
            match_host,
            target_workload: &workload,
            target_port: 8080u16
        })
        .await?;
        workloads.push(EntityKey::from(&workload));
    }

    let path = path_of("*.example.com").await?;
    let reached: Vec<_> = path
        .reached
        .iter()
        .filter(|key| key.entity_type == EntityType::Workload)
        .copied()
        .collect();
    assert_eq!(reached, workloads[..2]);
    assert_eq!(path.workload_id, Some(workloads[0].id));
    assert_eq!(notes(&path), [StepNote::ServerUnknown]);

    Ok(())
}
