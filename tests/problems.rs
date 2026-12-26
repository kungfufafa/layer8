use app::actions::relate;
use app::graph::{Coverage, Graph, ProblemCode, Severity};
use app::models::{
    App, Certificate, ComputeCategory, ComputeNode, DataResource, DataStore, Deployment, DnsRecord, Domain,
    Environment, EnvironmentClass, Exposure, FieldMeta, FieldState, Hop, HopCategory, HopListener, HopRule, HostType,
    Ip, Lifecycle, Network, Person, Project, Provider, Relation, RelationType, ServerConnection, Subdomain,
    Subscription, Team, TlsMode, User, Workload,
};
use app::seeders;
use app::sources::Specs;
use laravel::db;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use serde_json::Value;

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
            (ProblemCode::SpofHost, "api.example.com (Production) web"),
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

#[laravel::test]
async fn a_database_that_anyone_can_reach_is_reported(_app: Application) -> laravel::Result<()> {
    let public = create!(Ip {
        address: "203.0.113.10"
    })
    .await?;
    let inside = create!(Ip { address: "10.0.0.10" }).await?;
    let partner = create!(Ip {
        address: "203.0.113.20",
        exposure: Exposure::Partner
    })
    .await?;
    let (router, proxy) = (HopCategory::Forwarding, HopCategory::Proxy);

    for (name, category, ip, port, target_port, protocol, is_open) in [
        ("fw", router, &public, 5432u16, None, "tcp", true),
        ("fw-other-port", router, &public, 15432, Some(5432u16), "tcp", true),
        ("fw-web", router, &public, 5433, Some(8080), "tcp", false),
        (
            "fw-web-at-a-database-port",
            router,
            &public,
            3306,
            Some(80),
            "tcp",
            false,
        ),
        ("fw-udp", router, &public, 11211, None, "udp", false),
        ("fw-inside", router, &inside, 5432, None, "tcp", false),
        ("fw-partner", router, &partner, 5432, None, "tcp", false),
        ("haproxy", proxy, &public, 6379, None, "tcp", true),
        // How an app is reached says nothing about what it is...
        ("nginx", proxy, &public, 443, Some(9200), "https", false),
    ] {
        let hop = create!(Hop { name, category }).await?;
        let listener = create!(HopListener {
            hop: &hop,
            ip,
            port,
            protocol
        })
        .await?;
        create!(HopRule {
            listener: &listener,
            target_port
        })
        .await?;

        let label = format!("{name} :{port}");
        assert_eq!(has(ProblemCode::DatabaseExposed, &label).await?, is_open, "{name}");
        assert!(!is_open || !has(ProblemCode::HopUnused, name).await?, "{name}");

        FieldMeta::mark(&listener, "general", "public_access", FieldState::NotApplicable).await?;
        assert!(!has(ProblemCode::DatabaseExposed, &label).await?, "{name}");
    }

    Ok(())
}

/// A tier 1 app in production that a rule leads to, on these servers.
async fn critical_app(
    host: &str,
    listener: &HopListener,
    servers: &[&ComputeNode],
) -> laravel::Result<(Workload, HopRule)> {
    let app = create!(App {
        service_name: host,
        tier: 1
    })
    .await?;
    let deployment = create!(Deployment::factory() { app: &app }).await?;
    let workload = create!(Workload {
        deployment: &deployment,
        role: "web",
        listen_port: 8080u16
    })
    .await?;
    for server in servers {
        relate(&workload, RelationType::RunsOn, *server).await?;
    }
    let rule = create!(HopRule {
        listener,
        match_host: host,
        target_workload: &workload,
        target_port: 8080u16
    })
    .await?;

    Ok((workload, rule))
}

async fn host_at(hostname: &str, address: &str) -> laravel::Result<Subdomain> {
    let subdomain = create!(Subdomain::factory() { hostname }).await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: address
    })
    .await?;

    Ok(subdomain)
}

async fn machine(name: &str) -> laravel::Result<ComputeNode> {
    create!(ComputeNode {
        name,
        category: ComputeCategory::Host,
        host_type: HostType::Vm
    })
    .await
}

#[laravel::test]
async fn the_only_way_to_apps_that_dont_stop_together_is_reported(_app: Application) -> laravel::Result<()> {
    let ip = create!(Ip {
        address: "203.0.113.10"
    })
    .await?;
    let mut firewall = create!(Hop {
        name: "fw",
        category: HopCategory::Forwarding,
        kind: "firewall"
    })
    .await?;
    let https = create!(HopListener {
        hop: &firewall,
        ip: &ip,
        port: 443u16
    })
    .await?;
    let (first, second) = (machine("vm-1").await?, machine("vm-2").await?);
    let is_reported = async || has(ProblemCode::SpofHop, "fw").await;

    host_at("bank.example.com", "203.0.113.10").await?;
    critical_app("bank.example.com", &https, &[&first]).await?;
    assert!(
        !is_reported().await?,
        "one app on one server stops with that server anyway"
    );

    host_at("pay.example.com", "203.0.113.10").await?;
    let (pay, _) = critical_app("pay.example.com", &https, &[&second]).await?;
    assert!(is_reported().await?);

    // What it's recorded to run on tells whether another machine takes over...
    let (left, right) = (machine("fw-1").await?, machine("fw-2").await?);
    let on_left = relate(&firewall, RelationType::RunsOn, &left).await?;
    assert!(is_reported().await?);
    let on_right = relate(&firewall, RelationType::RunsOn, &right).await?;
    assert!(!is_reported().await?);
    on_left.delete().await?;
    on_right.delete().await?;

    update!(firewall {
        lifecycle: Lifecycle::Decommissioned
    })
    .await?;
    assert!(!is_reported().await?);
    update!(firewall {
        lifecycle: Lifecycle::Active
    })
    .await?;

    let hypervisor = machine("pve").await?;
    let first_guest = relate(&first, RelationType::RunsOn, &hypervisor).await?;
    let second_guest = relate(&second, RelationType::RunsOn, &hypervisor).await?;
    assert!(!is_reported().await?, "both servers are on one machine");
    first_guest.delete().await?;
    second_guest.delete().await?;
    assert!(is_reported().await?);

    // A second firewall at an address of its own keeps both apps reachable...
    let other_ip = create!(Ip {
        address: "198.51.100.10"
    })
    .await?;
    let other = create!(Hop {
        name: "fw-backup",
        category: HopCategory::Forwarding,
        kind: "firewall"
    })
    .await?;
    let other_https = create!(HopListener {
        hop: &other,
        ip: &other_ip,
        port: 443u16
    })
    .await?;
    create!(HopRule {
        listener: &other_https,
        match_host: "pay.example.com",
        target_workload: &pay,
        target_port: 8080u16
    })
    .await?;
    let subdomain = Subdomain::query()
        .filter(Subdomain::hostname.eq("pay.example.com"))
        .first_or_fail()
        .await?;
    let mut second_record = create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "198.51.100.10"
    })
    .await?;
    assert!(!is_reported().await?);

    // Where this one leads isn't known, so it may be another way in too...
    update!(second_record {
        target: "198.51.100.99"
    })
    .await?;
    assert!(!is_reported().await?);
    second_record.delete().await?;
    assert!(is_reported().await?);

    // So may another hostname of one of the apps...
    host_at("pay-alt.example.com", "198.51.100.10").await?;
    let alternative = create!(HopRule {
        listener: &other_https,
        match_host: "pay-alt.example.com",
        target_workload: &pay,
        target_port: 8080u16
    })
    .await?;
    assert!(!is_reported().await?);
    alternative.delete().await?;
    assert!(is_reported().await?);

    // One that a cloud runs is more than one machine...
    update!(firewall { kind: "load_balancer" }).await?;
    assert!(!is_reported().await?);
    update!(firewall { kind: "firewall" }).await?;
    assert!(is_reported().await?);

    FieldMeta::mark(&firewall, "general", "standby", FieldState::NotApplicable).await?;
    assert!(!is_reported().await?);

    Ok(())
}

#[laravel::test]
async fn a_single_proxy_is_only_known_from_its_server(_app: Application) -> laravel::Result<()> {
    let ip = create!(Ip {
        address: "203.0.113.10"
    })
    .await?;
    let proxy = create!(Hop {
        name: "haproxy",
        category: HopCategory::Proxy
    })
    .await?;
    let https = create!(HopListener {
        hop: &proxy,
        ip: &ip,
        port: 443u16
    })
    .await?;
    let (first, second) = (machine("vm-1").await?, machine("vm-2").await?);
    host_at("bank.example.com", "203.0.113.10").await?;
    critical_app("bank.example.com", &https, &[&first, &second]).await?;
    assert!(!has(ProblemCode::SpofHop, "haproxy").await?);

    let on_first = relate(&proxy, RelationType::RunsOn, &first).await?;
    assert!(has(ProblemCode::SpofHop, "haproxy").await?);
    on_first.delete().await?;

    let cluster = create!(ComputeNode {
        name: "k8s",
        category: ComputeCategory::Cluster
    })
    .await?;
    relate(&proxy, RelationType::RunsOn, &cluster).await?;
    assert!(!has(ProblemCode::SpofHop, "haproxy").await?);

    Ok(())
}

#[laravel::test]
async fn instances_that_stop_together_are_reported(_app: Application) -> laravel::Result<()> {
    let hop = create!(Hop {
        name: "nginx",
        category: HopCategory::Proxy
    })
    .await?;
    let listener = create!(HopListener { hop: &hop }).await?;
    let (first, second) = (machine("vm-1").await?, machine("vm-2").await?);
    let (mut workload, _) = critical_app("bank.example.com", &listener, &[&first]).await?;
    let severity = async || -> laravel::Result<Option<(Severity, String, Option<u64>)>> {
        let graph = Graph::load().await?;
        let found = graph.problems(&graph.paths());
        let found = found.iter().find(|problem| problem.code == ProblemCode::SpofHost);

        Ok(found.map(|problem| {
            (
                problem.severity,
                problem.values["server"].as_str().unwrap_or_default().to_owned(),
                problem.values.get("instances").and_then(Value::as_u64),
            )
        }))
    };
    let one_at = |server: &str| Some((Severity::Info, server.to_owned(), None));
    let all_at = |server: &str, instances| Some((Severity::Warning, server.to_owned(), Some(instances)));

    assert_eq!(severity().await?, one_at("vm-1"));
    update!(workload { instance_count: 3 }).await?;
    assert_eq!(severity().await?, all_at("vm-1", 3));

    let on_second = relate(&workload, RelationType::RunsOn, &second).await?;
    assert_eq!(severity().await?, None);

    let hypervisor = machine("pve").await?;
    relate(&first, RelationType::RunsOn, &hypervisor).await?;
    relate(&second, RelationType::RunsOn, &hypervisor).await?;
    assert_eq!(severity().await?, all_at("pve", 3));
    on_second.delete().await?;

    // A cluster starts a server elsewhere when the machine below it stops...
    update!(workload { instance_count: 1 }).await?;
    assert_eq!(severity().await?, one_at("vm-1"));
    let on_hypervisor = relate(&workload, RelationType::RunsOn, &hypervisor).await?;
    assert_eq!(
        severity().await?,
        one_at("pve"),
        "the server on it is the same instance"
    );
    on_hypervisor.delete().await?;
    let mut hypervisor = hypervisor;
    update!(hypervisor {
        category: ComputeCategory::Cluster
    })
    .await?;
    assert_eq!(severity().await?, None);

    Ok(())
}

#[laravel::test]
async fn a_backup_next_to_its_database_is_reported(_app: Application) -> laravel::Result<()> {
    let server = create!(ComputeNode {
        name: "vps-klinik",
        category: ComputeCategory::Host,
        attributes: json!({ "recorded_public_ip": "203.0.113.10" })
    })
    .await?;
    let (other, hypervisor) = (machine("VM Arsip").await?, machine("pve").await?);
    let mut store = create!(DataStore { name: "mysql-klinik" }).await?;
    relate(&store, RelationType::RunsOn, &server).await?;

    for (target, is_reported) in [
        ("vps-klinik", true),
        ("VPS-Klinik:/var/backups", true),
        ("di server vps-klinik", true),
        ("root@203.0.113.10:/backup", true),
        ("sftp://203.0.113.10/backup", true),
        ("/var/backups/mysql", true),
        ("Folder /backup di server yang sama", true),
        ("disk lokal", true),
        (r"D:\Backup", true),
        ("vps-klinik, disalin ke S3", false),
        ("lokal dan Google Drive", false),
        ("/mnt/nas/mysql", false),
        ("NAS kantor", false),
        ("s3://klinik-backup/mysql", false),
        ("VM Arsip", false),
        ("vps-klinik-2", false),
        ("Google Drive", false),
        (r"Z:\Backup", false),
        ("server backup", false),
    ] {
        update!(store { backup_target: target }).await?;

        assert_eq!(
            has(ProblemCode::BackupSameServer, "mysql-klinik").await?,
            is_reported,
            "{target}"
        );
    }

    // Two servers on one machine are lost together...
    update!(store {
        backup_target: "VM Arsip"
    })
    .await?;
    relate(&server, RelationType::RunsOn, &hypervisor).await?;
    relate(&other, RelationType::RunsOn, &hypervisor).await?;
    assert!(has(ProblemCode::BackupSameServer, "mysql-klinik").await?);

    // The disks of a cluster that starts them elsewhere aren't in that machine...
    let cluster = create!(ComputeNode {
        name: "pve-cluster",
        category: ComputeCategory::Cluster
    })
    .await?;
    let in_cluster = relate(&hypervisor, RelationType::RunsOn, &cluster).await?;
    assert!(!has(ProblemCode::BackupSameServer, "mysql-klinik").await?);
    in_cluster.delete().await?;

    // Nobody misses what is only tried out...
    let resource = create!(DataResource {
        store: &store,
        name: "klinik",
        kind: "database"
    })
    .await?;
    let staging = create!(Environment::factory() { class: EnvironmentClass::Nonprod }).await?;
    let deployment = create!(Deployment::factory() { environment: &staging }).await?;
    relate(&deployment, RelationType::BindsTo, &resource).await?;
    assert!(!has(ProblemCode::BackupSameServer, "mysql-klinik").await?);

    Ok(())
}

#[laravel::test]
async fn a_backup_behind_the_same_router_may_be_elsewhere(_app: Application) -> laravel::Result<()> {
    let server = machine("server").await?;
    let specs = Specs {
        addresses: vec!["192.168.1.20".to_owned()],
        ..Specs::default()
    };
    let mut connection = create!(ServerConnection {
        compute_node_id: server.id,
        host: "203.0.113.10",
        port: 2201u16,
        username: "root",
        host_key: "",
        specs: &specs
    })
    .await?;
    let mut store = create!(DataStore { name: "mysql" }).await?;
    relate(&store, RelationType::RunsOn, &server).await?;

    for (target, is_reported) in [
        ("sftp://203.0.113.10:2201/backup", true),
        ("sftp://203.0.113.10:2202/backup", false),
        ("root@203.0.113.10:/backup", false),
        // The name of the server is a word that says nothing here...
        ("backup server", false),
        ("server yang sama", true),
    ] {
        update!(store { backup_target: target }).await?;
        assert_eq!(
            has(ProblemCode::BackupSameServer, "mysql").await?,
            is_reported,
            "{target}"
        );
    }

    // Without what the server says itself, only a router that is recorded tells...
    update!(connection {
        specs: Specs::default()
    })
    .await?;
    update!(store {
        backup_target: "root@203.0.113.10:/backup"
    })
    .await?;
    assert!(has(ProblemCode::BackupSameServer, "mysql").await?);
    let ip = create!(Ip {
        address: "203.0.113.10"
    })
    .await?;
    let router = create!(Hop {
        name: "mikrotik",
        category: HopCategory::Forwarding,
        kind: "nat"
    })
    .await?;
    create!(HopListener { hop: &router, ip: &ip }).await?;
    assert!(!has(ProblemCode::BackupSameServer, "mysql").await?);

    Ok(())
}

#[laravel::test]
async fn a_way_in_is_only_single_when_nothing_else_may_lead_there(_app: Application) -> laravel::Result<()> {
    let ip = create!(Ip {
        address: "203.0.113.10"
    })
    .await?;
    let firewall = create!(Hop {
        name: "fw",
        category: HopCategory::Forwarding,
        kind: "firewall"
    })
    .await?;
    let https = create!(HopListener {
        hop: &firewall,
        ip: &ip,
        port: 443u16
    })
    .await?;
    let (first, second, third) = (machine("vm-1").await?, machine("vm-2").await?, machine("vm-3").await?);
    let single_way = async || -> laravel::Result<Option<(u64, String)>> {
        let graph = Graph::load().await?;
        let found = graph.problems(&graph.paths());
        let found = found.iter().find(|problem| problem.code == ProblemCode::SpofHop);

        Ok(found.map(|problem| {
            (
                problem.values["count"].as_u64().unwrap_or_default(),
                problem.values["apps"].as_str().unwrap_or_default().to_owned(),
            )
        }))
    };

    host_at("pay.example.com", "203.0.113.10").await?;
    critical_app("pay.example.com", &https, &[&second]).await?;
    let bank = host_at("bank.example.com", "203.0.113.10").await?;
    critical_app("bank.example.com", &https, &[&first]).await?;
    create!(DnsRecord {
        subdomain: &bank,
        record_type: "AAAA",
        target: "2001:db8::10"
    })
    .await?;
    assert_eq!(single_way().await?, None, "the other address may lead elsewhere");
    let v6 = create!(Ip {
        address: "2001:db8::10"
    })
    .await?;
    create!(HopListener {
        hop: &firewall,
        ip: &v6,
        port: 443u16
    })
    .await?;
    let expected = Some((2, "bank.example.com, pay.example.com".to_owned()));
    assert_eq!(single_way().await?, expected);

    // An alias goes the same way...
    let www = create!(Subdomain::factory() {
        hostname: "www.bank.example.com"
    })
    .await?;
    create!(DnsRecord {
        subdomain: &www,
        record_type: "CNAME",
        target: "bank.example.com"
    })
    .await?;
    assert_eq!(single_way().await?, expected);

    // An app that no route is known to lead to only shares the name of the host...
    host_at("shop.example.com", "203.0.113.10").await?;
    let shop = create!(App {
        service_name: "shop.example.com",
        tier: 1
    })
    .await?;
    let deployment = create!(Deployment::factory() { app: &shop }).await?;
    let workload = create!(Workload {
        deployment: &deployment,
        role: "web"
    })
    .await?;
    relate(&workload, RelationType::RunsOn, &third).await?;
    assert_eq!(single_way().await?, expected);

    // A server that is turned off takes nothing over...
    let (left, mut right) = (machine("fw-1").await?, machine("fw-2").await?);
    relate(&firewall, RelationType::RunsOn, &left).await?;
    relate(&firewall, RelationType::RunsOn, &right).await?;
    assert_eq!(single_way().await?, None);
    update!(right {
        lifecycle: Lifecycle::Decommissioned
    })
    .await?;
    assert_eq!(single_way().await?, expected);

    // The other one of a pair at the same address may take the requests, wherever it sends them...
    let twin = create!(Hop {
        name: "fw-standby",
        category: HopCategory::Forwarding,
        kind: "firewall"
    })
    .await?;
    let standby = create!(HopListener {
        hop: &twin,
        ip: &ip,
        port: 443u16
    })
    .await?;
    assert_eq!(single_way().await?, None);
    create!(HopRule {
        listener: &standby,
        match_host: "other.example.com"
    })
    .await?;
    assert_eq!(single_way().await?, expected);

    Ok(())
}

#[laravel::test]
async fn a_copy_of_the_data_elsewhere_keeps_it(_app: Application) -> laravel::Result<()> {
    let (server, other) = (machine("db-1").await?, machine("db-2").await?);
    let primary = create!(DataStore {
        name: "mysql",
        backup_target: "/var/backups"
    })
    .await?;
    relate(&primary, RelationType::RunsOn, &server).await?;
    assert!(has(ProblemCode::BackupSameServer, "mysql").await?);

    let replica = create!(DataStore { name: "mysql-replica" }).await?;
    relate(&replica, RelationType::ReplicaOf, &primary).await?;
    assert!(
        !has(ProblemCode::BackupSameServer, "mysql").await?,
        "it isn't known where the copy runs"
    );

    let mut on_same = relate(&replica, RelationType::RunsOn, &server).await?;
    assert!(has(ProblemCode::BackupSameServer, "mysql").await?);
    update!(on_same { to_id: other.id }).await?;
    assert!(!has(ProblemCode::BackupSameServer, "mysql").await?);

    Ok(())
}
