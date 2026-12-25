use app::actions::relate;
use app::graph::{Coverage, Graph, ProblemCode, Severity};
use app::models::{
    App, Certificate, ComputeCategory, ComputeNode, DataResource, DataStore, Deployment, DnsRecord, Domain,
    Environment, EnvironmentClass, Exposure, FieldMeta, FieldState, Hop, HopCategory, HopListener, HopRule, HostType,
    Ip, Lifecycle, Network, Person, Project, Provider, Relation, RelationType, Subdomain, Subscription, Team, TlsMode,
    User, Workload,
};
use app::seeders;
use laravel::db;
use laravel::model::{create, update};
use laravel::testing::prelude::*;

async fn problems() -> laravel::Result<Vec<(ProblemCode, String)>> {
    let graph = Graph::load().await?;

    Ok(graph
        .problems(&graph.paths())
        .into_iter()
        .map(|problem| (problem.code, problem.label))
        .collect())
}

async fn has(code: ProblemCode, label: &str) -> laravel::Result<bool> {
    Ok(problems().await?.contains(&(code, label.to_owned())))
}

async fn count(code: ProblemCode) -> laravel::Result<usize> {
    Ok(problems().await?.iter().filter(|(found, _)| *found == code).count())
}

#[laravel::test]
async fn the_sample_inventory_shows_its_known_problems(app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;

    let found = problems().await?;
    let found: Vec<_> = found.iter().map(|(code, label)| (*code, label.as_str())).collect();

    assert_eq!(
        found,
        [
            (ProblemCode::DnsDangling, "old.example.net A"),
            (ProblemCode::SubscriptionExpiry, "Domain example.net"),
            (ProblemCode::SubscriptionAutoRenew, "Domain example.net"),
            (ProblemCode::PathIncomplete, "docs.example.net"),
            (ProblemCode::RestoreStale, "postgres-main"),
            (ProblemCode::Tier1SinglePic, "api.example.com (Production)"),
            (ProblemCode::SubscriptionSplitMissing, "Internet kantor 200 Mbps"),
            (ProblemCode::ProjectMissing, "Contoh Cloud"),
            (ProblemCode::ProjectMissing, "Contoh ISP"),
            (ProblemCode::ProjectMissing, "Contoh Registrar"),
        ]
    );

    let user = User::factory().create().await?;
    app.get("/problems")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Problems/Index")
        .equals("problems.0.severity", "error");

    Ok(())
}

#[laravel::test]
async fn dns_that_leads_nowhere_is_reported(_app: Application) -> laravel::Result<()> {
    let subdomain = create!(Subdomain::factory() { hostname: "app.example.com" }).await?;
    let mut record = create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "192.0.2.10"
    })
    .await?;

    assert!(has(ProblemCode::DnsDangling, "app.example.com A").await?);
    assert!(has(ProblemCode::DnsWithoutZone, "app.example.com A").await?);
    assert!(has(ProblemCode::SubdomainOrphan, "app.example.com").await?);

    create!(Ip { address: "192.0.2.10" }).await?;
    assert!(!has(ProblemCode::DnsDangling, "app.example.com A").await?);

    // Only names below a domain of their own should be known, while others can lead anywhere...
    create!(Domain::factory() { name: "example.com" }).await?;
    update!(record {
        record_type: "CNAME",
        target: "shops.example.net"
    })
    .await?;
    assert!(!has(ProblemCode::DnsDangling, "app.example.com CNAME").await?);

    update!(record {
        record_type: "CNAME",
        target: "gone.example.com"
    })
    .await?;
    assert!(has(ProblemCode::DnsDangling, "app.example.com CNAME").await?);

    Ok(())
}

#[laravel::test]
async fn an_address_outside_its_network_is_reported(_app: Application) -> laravel::Result<()> {
    for (address, cidr, is_outside) in [
        ("10.0.1.5", "10.0.0.0/24", true),
        ("10.0.0.5", "10.0.0.0/24", false),
        ("2001:db8::5", "2001:db8::/32", false),
        ("2001:db9::5", "2001:db8::/32", true),
    ] {
        let network = create!(Network { name: cidr, cidr }).await?;
        create!(Ip {
            address,
            network: &network
        })
        .await?;

        assert_eq!(has(ProblemCode::IpOutsideCidr, address).await?, is_outside, "{address}");
    }

    Ok(())
}

#[laravel::test]
async fn data_and_servers_shared_with_production_are_reported(_app: Application) -> laravel::Result<()> {
    let store = create!(DataStore { name: "postgres" }).await?;
    let resource = create!(DataResource {
        store: &store,
        name: "portal",
        kind: "database"
    })
    .await?;
    let server = create!(ComputeNode {
        name: "vm-1",
        category: ComputeCategory::Host
    })
    .await?;

    for class in [EnvironmentClass::Prod, EnvironmentClass::Nonprod] {
        assert!(!has(ProblemCode::SharedData, "postgres / portal").await?);
        assert!(!has(ProblemCode::SharedHost, "vm-1").await?);

        let environment = create!(Environment::factory() { class }).await?;
        let deployment = create!(Deployment::factory() { environment: &environment }).await?;
        let workload = create!(Workload {
            deployment: &deployment
        })
        .await?;
        relate(&deployment, RelationType::BindsTo, &resource).await?;
        relate(&workload, RelationType::RunsOn, &server).await?;
    }

    assert!(has(ProblemCode::SharedData, "postgres / portal").await?);
    assert!(has(ProblemCode::SharedHost, "vm-1").await?);
    assert!(has(ProblemCode::BackupPolicyMissing, "postgres").await?);

    Ok(())
}

#[laravel::test]
async fn a_critical_app_depending_on_a_weaker_one_is_reported(_app: Application) -> laravel::Result<()> {
    let team = create!(Team { name: "Platform" }).await?;
    let production = create!(Environment::factory() { name: "Production" }).await?;
    let mut deployments = Vec::new();

    for (service_name, tier) in [("api", 1), ("report", 2)] {
        let app = create!(App { service_name, tier }).await?;
        let deployment = create!(Deployment {
            app: &app,
            environment: &production
        })
        .await?;
        relate(&deployment, RelationType::OwnedBy, &team).await?;
        deployments.push(deployment);
    }

    let mut relation: Relation = relate(&deployments[0], RelationType::DependsOn, &deployments[1]).await?;
    assert!(!has(ProblemCode::TierInversion, "api (Production)").await?);

    update!(relation {
        fields: json!({ "strength": "hard" })
    })
    .await?;
    assert!(has(ProblemCode::TierInversion, "api (Production)").await?);

    Ok(())
}

#[laravel::test]
async fn people_who_left_are_reported(_app: Application) -> laravel::Result<()> {
    let app = create!(App { service_name: "api" }).await?;
    let production = create!(Environment::factory() { name: "Production" }).await?;
    let deployment = create!(Deployment {
        app: &app,
        environment: &production
    })
    .await?;
    let person = create!(Person {
        name: "Rani",
        active: false
    })
    .await?;
    relate(&deployment, RelationType::AssignedTo, &person).await?;

    assert!(has(ProblemCode::PicInactive, "api (Production)").await?);

    Ok(())
}

#[laravel::test]
async fn using_something_that_is_gone_is_reported(_app: Application) -> laravel::Result<()> {
    let provider = create!(Provider::factory() { name: "Registrar", lifecycle: Lifecycle::Decommissioned }).await?;
    let mut domain = create!(Domain::factory() { name: "example.com" }).await?;
    relate(&domain, RelationType::RegisteredAt, &provider).await?;

    assert!(has(ProblemCode::RefsDecommissioned, "example.com").await?);

    update!(domain {
        lifecycle: Lifecycle::Decommissioned
    })
    .await?;
    assert!(problems().await?.is_empty());

    Ok(())
}

#[laravel::test]
async fn nameservers_are_compared_with_the_dns_host(_app: Application) -> laravel::Result<()> {
    let provider = create!(Provider::factory() { name: "Cloudflare" }).await?;
    let mut domain = create!(Domain::factory() {
        name: "example.com",
        nameservers: "NS1.Hosting.example, ns2.hosting.example.",
    })
    .await?;
    relate(&domain, RelationType::DnsHostedAt, &provider).await?;

    assert!(has(ProblemCode::DomainNsMismatch, "example.com").await?);

    update!(domain {
        nameservers: "ada.ns.cloudflare.com ben.ns.cloudflare.com"
    })
    .await?;
    assert!(!has(ProblemCode::DomainNsMismatch, "example.com").await?);

    let mut provider = provider;
    update!(provider {
        ns_hint: "ns1.hosting.example, .ns.cloudflare.com"
    })
    .await?;
    assert!(!has(ProblemCode::DomainNsMismatch, "example.com").await?);

    update!(domain {
        nameservers: "ns1.hosting.example, ns3.hosting.example"
    })
    .await?;
    assert!(has(ProblemCode::DomainNsMismatch, "example.com").await?);

    Ok(())
}

#[laravel::test]
async fn servers_behind_one_router_can_listen_at_the_same_address(_app: Application) -> laravel::Result<()> {
    let ip = create!(Ip { address: "192.0.2.10" }).await?;
    let mut hops = Vec::new();

    for name in ["proxy-1", "proxy-2"] {
        let hop = create!(Hop {
            name,
            category: HopCategory::Proxy
        })
        .await?;
        create!(HopListener {
            hop: &hop,
            ip: &ip,
            port: 80u16
        })
        .await?;
        hops.push(hop);
    }
    assert_eq!(count(ProblemCode::ListenerConflict).await?, 1);

    for hop in &hops {
        let server = create!(ComputeNode {
            name: &hop.name,
            category: ComputeCategory::Host
        })
        .await?;
        relate(hop, RelationType::RunsOn, &server).await?;
    }
    assert_eq!(count(ProblemCode::ListenerConflict).await?, 0);

    // The router itself has the port open too, but there can only be one...
    for (name, conflicts) in [("router-1", 0), ("router-2", 1)] {
        let router = create!(Hop {
            name,
            category: HopCategory::Forwarding
        })
        .await?;
        create!(HopListener {
            hop: &router,
            ip: &ip,
            port: 80u16
        })
        .await?;
        assert_eq!(count(ProblemCode::ListenerConflict).await?, conflicts, "{name}");
    }

    Ok(())
}

#[laravel::test]
async fn a_proof_of_ownership_leads_nowhere(_app: Application) -> laravel::Result<()> {
    let subdomain = create!(Subdomain::factory() { hostname: "abc123.example.com" }).await?;
    let mut record = create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "CNAME",
        target: "gv-abc.dv.googlehosted.com"
    })
    .await?;
    assert_eq!(count(ProblemCode::DnsDangling).await?, 0);

    create!(Domain::factory() { name: "example.net" }).await?;
    update!(record {
        target: "www.example.net"
    })
    .await?;
    assert_eq!(count(ProblemCode::DnsDangling).await?, 1);

    Ok(())
}

#[laravel::test]
async fn a_website_without_a_server_leads_nowhere_on_purpose(_app: Application) -> laravel::Result<()> {
    let subdomain = create!(Subdomain::factory() { hostname: "api.example.com" }).await?;
    let mut record = create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "AAAA",
        target: "100::",
        proxied: true
    })
    .await?;
    assert_eq!(count(ProblemCode::DnsDangling).await?, 0);

    // Without Cloudflare in front of it, nobody answers...
    update!(record { proxied: false }).await?;
    assert_eq!(count(ProblemCode::DnsDangling).await?, 1);

    Ok(())
}

#[laravel::test]
async fn a_field_that_does_not_apply_is_not_missing(_app: Application) -> laravel::Result<()> {
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    assert!(has(ProblemCode::DomainRegistrarUnknown, "example.com").await?);

    FieldMeta::mark(&domain, "general", "registered_at", FieldState::NotApplicable).await?;
    assert!(!has(ProblemCode::DomainRegistrarUnknown, "example.com").await?);

    Ok(())
}

#[laravel::test]
async fn expiring_subscriptions_get_more_urgent(app: Application) -> laravel::Result<()> {
    let mut subscription = create!(Subscription {
        service_kind: app::models::ServiceKind::Vps,
        plan_name: "VPS"
    })
    .await?;
    let user = User::factory().create().await?;

    for (days, code, severity) in [
        (-1, ProblemCode::SubscriptionExpiryPast, Severity::Error),
        (7, ProblemCode::SubscriptionExpiryCritical, Severity::Error),
        (30, ProblemCode::SubscriptionExpiry, Severity::Warning),
    ] {
        let expires_on = laravel::now().date().checked_add(laravel::time::ToSpan::days(days))?;
        update!(subscription { expires_on }).await?;

        let graph = Graph::load().await?;
        let problems = graph.problems(&graph.paths());
        let problem = problems.iter().find(|problem| problem.code == code);

        assert_eq!(problem.map(|problem| problem.severity), Some(severity), "{days}");
    }

    app.put("/settings")
        .json(json!({ "domain_expiry_warn_days": 14, "restore_test_max_days": 90 }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert!(!has(ProblemCode::SubscriptionExpiry, "VPS").await?);

    Ok(())
}

#[laravel::test]
async fn a_subscription_that_renews_by_itself_only_matters_when_it_did_not(_app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;
    let mut subscription = Subscription::query()
        .filter(Subscription::plan_name.eq("Domain example.com"))
        .first_or_fail()
        .await?;

    for (auto_renew, days, is_told) in [(false, 5, true), (true, 5, false), (true, 0, false), (true, -1, true)] {
        let expires_on = laravel::now().date().checked_add(laravel::time::ToSpan::days(days))?;
        update!(subscription { auto_renew, expires_on }).await?;

        let found = problems().await?;
        let is_expiring = found.iter().any(|(code, label)| {
            matches!(
                code,
                ProblemCode::SubscriptionExpiryCritical | ProblemCode::SubscriptionExpiryPast
            ) && label == "Domain example.com"
        });
        let is_risky = found
            .iter()
            .any(|(code, _)| *code == ProblemCode::ProdSubscriptionExpiring);

        assert_eq!((is_expiring, is_risky), (is_told, is_told), "{auto_renew} {days}");
    }

    Ok(())
}

#[laravel::test]
async fn a_server_on_a_covered_machine_is_covered_too(_app: Application) -> laravel::Result<()> {
    let [host, guest] = [
        create!(ComputeNode {
            name: "host",
            category: ComputeCategory::Host
        })
        .await?,
        create!(ComputeNode {
            name: "guest",
            category: ComputeCategory::Host
        })
        .await?,
    ];
    relate(&guest, RelationType::RunsOn, &host).await?;
    assert_eq!(Graph::load().await?.coverage(&guest), Coverage::Unknown);

    let subscription = create!(Subscription {
        service_kind: app::models::ServiceKind::Dedicated,
        plan_name: "Server"
    })
    .await?;
    relate(&subscription, RelationType::Covers, &host).await?;

    let graph = Graph::load().await?;
    assert_eq!(graph.coverage(&host), Coverage::Covered);
    assert_eq!(graph.coverage(&guest), Coverage::Inherited);
    assert_eq!(db::table("relations").count().await?, 2);

    Ok(())
}

#[laravel::test]
async fn adaptive_rules_avoid_false_warnings_when_details_are_incomplete(_app: Application) -> laravel::Result<()> {
    let project = Project::factory().create().await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    relate(&domain, RelationType::BelongsToProject, &project).await?;

    let server = create!(ComputeNode {
        name: "vps-1",
        category: ComputeCategory::Host,
        attributes: json!({ "recorded_public_ip": "203.0.113.10" }),
    })
    .await?;
    relate(&server, RelationType::BelongsToProject, &project).await?;
    create!(Ip {
        address: "203.0.113.10"
    })
    .await?;

    let direct_sub = create!(Subdomain::factory() { hostname: "direct.example.com", domain: &domain }).await?;
    create!(DnsRecord {
        subdomain: &direct_sub,
        record_type: "A",
        target: "203.0.113.10",
    })
    .await?;

    // External IP with no hop and no server -> PathIncomplete at Info...
    create!(Ip {
        address: "198.51.100.5"
    })
    .await?;
    let ext_sub = create!(Subdomain::factory() { hostname: "ext.example.com", domain: &domain }).await?;
    create!(DnsRecord {
        subdomain: &ext_sub,
        record_type: "A",
        target: "198.51.100.5",
    })
    .await?;

    // IP with a hop that has no matching rule -> PathIncomplete stays Warning...
    let hop_ip = create!(Ip {
        address: "198.51.100.6"
    })
    .await?;
    let hop = create!(Hop {
        name: "edge",
        category: HopCategory::Proxy,
    })
    .await?;
    create!(HopListener {
        hop: &hop,
        ip: &hop_ip,
        port: 443u16,
    })
    .await?;
    let proxied_sub = create!(Subdomain::factory() { hostname: "unrouted.example.com", domain: &domain }).await?;
    create!(DnsRecord {
        subdomain: &proxied_sub,
        record_type: "A",
        target: "198.51.100.6",
        proxied: true,
    })
    .await?;

    // App and DataStore inherit projects; empty teams/people don't spam ProfileOwner/ProfilePic...
    let app_model = create!(App {
        service_name: "direct.example.com",
        tier: 1
    })
    .await?;
    let prod = create!(Environment::factory() { class: EnvironmentClass::Prod }).await?;
    let deployment = create!(Deployment {
        app: &app_model,
        environment: &prod,
    })
    .await?;
    let store = create!(DataStore {
        name: "postgres-vps",
        attributes: json!({ "server_id": server.id }),
    })
    .await?;

    let graph = Graph::load().await?;
    let problems = graph.problems(&graph.paths());

    assert!(
        !problems
            .iter()
            .any(|p| p.code == ProblemCode::PathIncomplete && p.host.as_deref() == Some("direct.example.com"))
    );
    let ext_problem = problems
        .iter()
        .find(|p| p.code == ProblemCode::PathIncomplete && p.host.as_deref() == Some("ext.example.com"))
        .expect("ext has PathIncomplete");
    assert_eq!(ext_problem.severity, Severity::Info);

    let unrouted_problem = problems
        .iter()
        .find(|p| p.code == ProblemCode::PathIncomplete && p.host.as_deref() == Some("unrouted.example.com"))
        .expect("unrouted has PathIncomplete");
    assert_eq!(unrouted_problem.severity, Severity::Warning);

    // Cloudflare proxied satisfies TLS termination...
    assert!(
        !problems
            .iter()
            .any(|p| p.code == ProblemCode::TlsTerminationUnknown && p.host.as_deref() == Some("unrouted.example.com"))
    );

    // Empty teams/people stay quiet...
    assert!(!problems.iter().any(
        |p| matches!(p.code, ProblemCode::ProfileOwner | ProblemCode::ProfilePic) && p.entity == (&deployment).into()
    ));

    // Project inheritance from Domain -> App and ComputeNode -> DataStore...
    assert!(graph.effective_projects(&app_model).ids.contains(&project.id));
    assert!(graph.effective_projects(&store).ids.contains(&project.id));

    Ok(())
}

#[laravel::test]
async fn spreading_requests_is_not_a_contradiction(_app: Application) -> laravel::Result<()> {
    let hop = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy
    })
    .await?;
    let shop = create!(App { service_name: "shop" }).await?;
    let blog = create!(App { service_name: "blog" }).await?;
    let mut workloads = Vec::new();

    for app in [&shop, &shop, &blog] {
        let deployment = create!(Deployment::factory() { app }).await?;
        workloads.push(
            create!(Workload {
                deployment: &deployment
            })
            .await?,
        );
    }

    // Two copies of an app share requests, but two apps can't both answer them, and a rule doesn't count twice...
    for (port, targets, duplicates) in [(443u16, [0, 1], 0), (8443, [0, 2], 1), (9443, [0, 0], 2)] {
        let listener = create!(HopListener { hop: &hop, port }).await?;

        for target in targets {
            create!(HopRule {
                listener: &listener,
                match_host: "shop.example.com",
                target_workload: &workloads[target],
                target_port: 8080u16
            })
            .await?;
        }

        assert_eq!(count(ProblemCode::DuplicateMatch).await?, duplicates, "{port}");
    }

    Ok(())
}

#[laravel::test]
async fn an_app_that_another_one_calls_is_in_use(_app: Application) -> laravel::Result<()> {
    let production = create!(Environment::factory() {
        name: "Production",
        class: EnvironmentClass::Prod
    })
    .await?;
    let mut deployments = Vec::new();

    for service_name in ["order", "payment"] {
        let app = create!(App { service_name }).await?;
        let deployment = create!(Deployment {
            app: &app,
            environment: &production
        })
        .await?;
        create!(Workload {
            deployment: &deployment,
            role: "web"
        })
        .await?;
        deployments.push(deployment);
    }

    assert_eq!(count(ProblemCode::ProdWorkloadUnused).await?, 2);

    relate(&deployments[0], RelationType::DependsOn, &deployments[1]).await?;
    assert_eq!(count(ProblemCode::ProdWorkloadUnused).await?, 1);
    assert!(has(ProblemCode::ProdWorkloadUnused, "order (Production) web").await?);

    Ok(())
}

#[laravel::test]
async fn a_cluster_is_not_treated_as_a_single_machine(_app: Application) -> laravel::Result<()> {
    let app = create!(App {
        service_name: "api",
        tier: 1
    })
    .await?;
    let production = create!(Environment::factory() { class: EnvironmentClass::Prod }).await?;
    let deployment = create!(Deployment {
        app: &app,
        environment: &production
    })
    .await?;

    for (name, category, host_type, expected) in [
        ("vm-1", ComputeCategory::Host, Some(HostType::Vm), [1, 2, 0]),
        ("vm-2", ComputeCategory::Host, None, [2, 4, 1]),
        ("k8s", ComputeCategory::Cluster, None, [2, 4, 1]),
    ] {
        let server = create!(ComputeNode {
            name,
            category,
            host_type
        })
        .await?;

        for role in ["web", "admin"] {
            let workload = create!(Workload {
                deployment: &deployment,
                role,
                listen_address: "127.0.0.1",
                listen_port: 8080u16
            })
            .await?;
            relate(&workload, RelationType::RunsOn, &server).await?;
        }

        let found = [
            count(ProblemCode::ListenConflict).await?,
            count(ProblemCode::SpofHost).await?,
            count(ProblemCode::ComputeTypeUnknown).await?,
        ];
        assert_eq!(found, expected, "{name}");
    }

    let mut workload = Workload::query().first_or_fail().await?;
    update!(workload {
        instance_count: 1,
        max_instances: 10
    })
    .await?;
    assert_eq!(count(ProblemCode::SpofInstance).await?, 1);

    update!(workload { min_instances: 2 }).await?;
    assert_eq!(count(ProblemCode::SpofInstance).await?, 0);

    Ok(())
}

#[laravel::test]
async fn a_replica_needs_no_backup_of_its_own(_app: Application) -> laravel::Result<()> {
    let production = create!(Environment::factory() { class: EnvironmentClass::Prod }).await?;
    let deployment = create!(Deployment::factory() { environment: &production }).await?;
    let mut stores = Vec::new();

    for name in ["primary", "replica"] {
        let store = create!(DataStore { name }).await?;
        let resource = create!(DataResource {
            store: &store,
            name: "shop",
            kind: "database"
        })
        .await?;
        relate(&deployment, RelationType::BindsTo, &resource).await?;
        stores.push(store);
    }

    relate(&stores[1], RelationType::ReplicaOf, &stores[0]).await?;

    assert!(has(ProblemCode::BackupPolicyMissing, "primary").await?);
    assert!(!has(ProblemCode::BackupPolicyMissing, "replica").await?);

    Ok(())
}

#[laravel::test]
async fn data_that_may_get_lost_needs_no_backup(_app: Application) -> laravel::Result<()> {
    let deployment = Deployment::factory().create().await?;

    for (kind, resource_kind, needs_backup) in [
        ("redis", "cache", false),
        ("redis", "queue", false),
        ("redis", "database", true),
        ("memcached", "database", false),
        ("rabbitmq", "database", false),
        ("kafka", "queue", false),
        ("postgresql", "database", true),
        ("object_storage", "bucket", true),
    ] {
        let name = format!("{kind} with {resource_kind}");
        let store = create!(DataStore { name: &name, kind }).await?;
        let resource = create!(DataResource {
            store: &store,
            name: "main",
            kind: resource_kind
        })
        .await?;
        relate(&deployment, RelationType::BindsTo, &resource).await?;

        assert_eq!(
            has(ProblemCode::BackupPolicyMissing, &name).await?,
            needs_backup,
            "{name}"
        );
    }

    Ok(())
}

#[laravel::test]
async fn only_production_has_to_keep_running(_app: Application) -> laravel::Result<()> {
    let app = create!(App {
        service_name: "api",
        tier: 1
    })
    .await?;
    let server = create!(ComputeNode {
        name: "vm-1",
        category: ComputeCategory::Host
    })
    .await?;
    let person = create!(Person { name: "Rina" }).await?;

    for (class, expected) in [(EnvironmentClass::Nonprod, 0), (EnvironmentClass::Prod, 1)] {
        let environment = create!(Environment::factory() { class }).await?;
        let deployment = create!(Deployment {
            app: &app,
            environment: &environment
        })
        .await?;
        let workload = create!(Workload {
            deployment: &deployment,
            instance_count: 1
        })
        .await?;
        relate(&workload, RelationType::RunsOn, &server).await?;
        relate(&deployment, RelationType::AssignedTo, &person).await?;

        for code in [
            ProblemCode::SpofInstance,
            ProblemCode::SpofHost,
            ProblemCode::Tier1SinglePic,
        ] {
            assert_eq!(count(code).await?, expected, "{code:?} in {class:?}");
        }
    }

    Ok(())
}

#[laravel::test]
async fn a_client_without_teams_of_its_own_isnt_told_to_pick_one(_app: Application) -> laravel::Result<()> {
    let team = create!(Team { name: "Platform" }).await?;
    let mut deployments = Vec::new();

    for service_name in ["owned", "forgotten", "elsewhere"] {
        let app = create!(App { service_name }).await?;
        let deployment = create!(Deployment::factory() { app: &app }).await?;
        deployments.push(deployment);
    }

    let [bank, warung] = [Project::factory().create().await?, Project::factory().create().await?];
    relate(&deployments[0], RelationType::BelongsToProject, &bank).await?;
    relate(&deployments[1], RelationType::BelongsToProject, &bank).await?;
    relate(&deployments[2], RelationType::BelongsToProject, &warung).await?;

    // Nobody picked one yet, so anyone still can...
    assert_eq!(count(ProblemCode::ProfileOwner).await?, 3);

    relate(&deployments[0], RelationType::OwnedBy, &team).await?;
    let found = problems().await?;
    let found: Vec<_> = found
        .iter()
        .filter(|(code, _)| *code == ProblemCode::ProfileOwner)
        .map(|(_, label)| label.split(' ').next())
        .collect();
    assert_eq!(found, [Some("forgotten")]);

    Ok(())
}

#[laravel::test]
async fn a_certificate_is_only_paid_for_once(_app: Application) -> laravel::Result<()> {
    let hop = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy
    })
    .await?;
    let install = async |port: u16, hostnames: &str, issuer: &str| {
        let listener = create!(HopListener { hop: &hop, port }).await?;

        create!(Certificate {
            listener: &listener,
            hostnames,
            issuer
        })
        .await
    };

    for (port, issuer) in [
        (443, "Let's Encrypt"),
        (444, "Amazon RSA 2048 M02"),
        (445, "Google Trust Services"),
        (446, "Cloudflare Inc ECC CA-3"),
        (447, "cPanel, Inc. Certification Authority"),
    ] {
        install(port, "example.org", issuer).await?;
        assert_eq!(count(ProblemCode::PaidWithoutSubscription).await?, 0, "{issuer}");
    }

    let bought = install(8443, "*.example.com, example.com", "DigiCert").await?;
    install(9443, "example.com, *.example.com", "digicert").await?;
    install(10443, "example.net", "DigiCert").await?;
    assert_eq!(count(ProblemCode::PaidWithoutSubscription).await?, 3);

    let subscription = create!(Subscription {
        service_kind: app::models::ServiceKind::Certificate,
        plan_name: "Wildcard"
    })
    .await?;
    relate(&subscription, RelationType::Covers, &bought).await?;
    assert_eq!(count(ProblemCode::PaidWithoutSubscription).await?, 1);

    Ok(())
}

#[laravel::test]
async fn a_platform_knows_itself_where_an_app_listens(_app: Application) -> laravel::Result<()> {
    for (name, category, is_told) in [
        ("Vercel", ComputeCategory::ManagedPlatform, false),
        ("vm-1", ComputeCategory::Host, true),
        ("k8s", ComputeCategory::Cluster, true),
    ] {
        let server = create!(ComputeNode { name, category }).await?;
        let app = create!(App { service_name: name }).await?;
        let deployment = create!(Deployment::factory() { app: &app }).await?;
        let workload = create!(Workload {
            deployment: &deployment,
            role: "web"
        })
        .await?;
        relate(&workload, RelationType::RunsOn, &server).await?;

        let is_listed = problems()
            .await?
            .iter()
            .any(|(code, label)| *code == ProblemCode::ProfileListen && label.starts_with(name));
        assert_eq!(is_listed, is_told, "{name}");
    }

    Ok(())
}

#[laravel::test]
async fn requests_need_no_encryption_inside_one_server(_app: Application) -> laravel::Result<()> {
    let mut servers = Vec::new();
    for (name, category) in [
        ("pve-1", ComputeCategory::Host),
        ("vm-1", ComputeCategory::Host),
        ("vm-2", ComputeCategory::Host),
        ("k8s", ComputeCategory::Cluster),
        ("vm-3", ComputeCategory::Host),
    ] {
        servers.push(create!(ComputeNode { name, category }).await?);
    }
    let [machine, vm, other_vm, cluster, guest] = [0, 1, 2, 3, 4].map(|index| &servers[index]);
    for (guest, host) in [
        (vm, machine),
        (other_vm, machine),
        (cluster, vm),
        (cluster, other_vm),
        (guest, cluster),
    ] {
        relate(guest, RelationType::RunsOn, host).await?;
    }

    let mut hops = Vec::new();
    for (name, server, targets, port) in [
        ("same VM", vm, vec![vm], 80u16),
        ("its own machine", vm, vec![machine], 80),
        ("next VM", vm, vec![other_vm], 80),
        ("also the next VM", vm, vec![vm, other_vm], 80),
        ("next VM with HTTPS", vm, vec![other_vm], 443),
        // The network inside a cluster is its own, but not the one of the servers that it's spread over...
        ("same cluster", cluster, vec![cluster], 80),
        ("out of the cluster", cluster, vec![vm], 80),
        ("out of a VM in the cluster", guest, vec![vm], 80),
    ] {
        let hop = create!(Hop {
            name,
            category: HopCategory::Proxy,
            tls_mode: TlsMode::Terminate
        })
        .await?;
        relate(&hop, RelationType::RunsOn, server).await?;
        let listener = create!(HopListener {
            hop: &hop,
            port: 443u16
        })
        .await?;
        let deployment = Deployment::factory().create().await?;
        let workload = create!(Workload {
            deployment: &deployment
        })
        .await?;
        for target in targets {
            relate(&workload, RelationType::RunsOn, target).await?;
        }
        create!(HopRule {
            listener: &listener,
            match_host: "app.example.com",
            target_workload: &workload,
            target_port: port
        })
        .await?;
        hops.push(hop);
    }

    let found = problems().await?;
    let reported: Vec<_> = found
        .iter()
        .filter(|(code, _)| *code == ProblemCode::HttpAfterTls)
        .map(|(_, label)| label.as_str())
        .collect();
    assert_eq!(
        reported,
        [
            "also the next VM",
            "next VM",
            "out of a VM in the cluster",
            "out of the cluster"
        ]
    );

    // Someone looked at it, and the network between them is their own...
    FieldMeta::mark(&hops[2], "general", "encryption", FieldState::NotApplicable).await?;
    assert_eq!(count(ProblemCode::HttpAfterTls).await?, 3);

    Ok(())
}

#[laravel::test]
async fn a_wildcard_only_needs_what_the_names_below_it_have(_app: Application) -> laravel::Result<()> {
    let ip = create!(Ip {
        address: "203.0.113.10",
        exposure: Exposure::Public
    })
    .await?;
    let hop = create!(Hop {
        name: "traefik",
        category: HopCategory::Proxy,
        tls_mode: TlsMode::Terminate
    })
    .await?;
    let listener = create!(HopListener {
        hop: &hop,
        ip: &ip,
        port: 443u16
    })
    .await?;
    for match_host in ["shop.example.com", "blog.example.com"] {
        let deployment = Deployment::factory().create().await?;
        let workload = create!(Workload {
            deployment: &deployment,
            role: "web"
        })
        .await?;
        create!(HopRule {
            listener: &listener,
            match_host,
            target_workload: &workload,
            target_port: 8080u16
        })
        .await?;
    }
    let subdomain = create!(Subdomain::factory() { hostname: "*.example.com" }).await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "203.0.113.10"
    })
    .await?;

    assert_eq!(count(ProblemCode::PathIncomplete).await?, 0);
    assert_eq!(count(ProblemCode::ProdWorkloadUnused).await?, 0);

    for (hostnames, expected) in [
        ("shop.example.com, blog.example.com", 0),
        ("*.example.com", 0),
        ("shop.example.com", 1),
        ("old.example.com", 1),
    ] {
        let certificate = create!(Certificate {
            listener: &listener,
            hostnames,
            issuer: "Let's Encrypt",
            auto_renew: true
        })
        .await?;
        assert_eq!(count(ProblemCode::CertHostname).await?, expected, "{hostnames}");
        certificate.delete().await?;
    }

    Ok(())
}

#[laravel::test]
async fn an_app_can_do_without_a_hostname(_app: Application) -> laravel::Result<()> {
    let deployment = Deployment::factory().create().await?;
    let workload = create!(Workload {
        deployment: &deployment,
        role: "web"
    })
    .await?;
    assert_eq!(count(ProblemCode::ProdWorkloadUnused).await?, 1);

    FieldMeta::mark(&workload, "general", "subdomain", FieldState::NotApplicable).await?;
    assert_eq!(count(ProblemCode::ProdWorkloadUnused).await?, 0);

    Ok(())
}
