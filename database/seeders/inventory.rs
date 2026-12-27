use laravel::db::seeder;
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::time::ToSpan;
use laravel::time::civil::Date;
use serde_json::json;

use crate::actions::{parent_domain, relate};
use crate::models::{
    App, BillingCycle, Certificate, Client, ComputeCategory, ComputeNode, DataResource, DataStore, Deployment,
    DnsRecord, Domain, EntityType, Environment, EnvironmentClass, Exposure, ExternalService, FieldMeta, FieldState,
    Hop, HopCategory, HopListener, HopRule, HostType, Ip, Lifecycle, Network, Ownership, Person, Policy,
    PolicyAttachment, Project, Provider, RelationType, ServiceKind, Subdomain, Subscription, Team, TlsMode, Workload,
};

// Only reserved example domains and documentation IP ranges belong here, because the repository
// is public...
#[seeder]
pub async fn inventory() -> laravel::Result<()> {
    if Domain::query().filter(Domain::name.eq("example.net")).exists().await? {
        return Ok(());
    }

    let production = Environment::first_or_create(
        Environment::name.eq("Production"),
        create!(Environment {
            class: EnvironmentClass::Prod,
            ..
        }),
    )
    .await?;
    let staging = Environment::first_or_create(
        Environment::name.eq("Staging"),
        create!(Environment {
            class: EnvironmentClass::Nonprod,
            ..
        }),
    )
    .await?;

    let platform = create!(Team { name: "Platform" }).await?;
    let operator = create!(Person {
        name: "Operator Contoh"
    })
    .await?;
    let client = create!(Client {
        name: "Klien Contoh",
        contact_pic: "Admin Klien"
    })
    .await?;
    let portal = create!(Project {
        client: &client,
        name: "Portal"
    })
    .await?;
    let shop = create!(Project {
        client: &client,
        name: "Toko"
    })
    .await?;

    let registrar = create!(Provider {
        name: "Contoh Registrar",
        category: "provider",
        kind: "registrar",
        kinds: "registrar,dns_host",
        manage_url: "https://panel.example.com",
        ns_hint: "ns.example.com",
    })
    .await?;
    let hosting = create!(Provider {
        name: "Contoh Cloud",
        category: "provider",
        kind: "cloud",
        kinds: "cloud",
        manage_url: "https://cloud.example.com",
    })
    .await?;
    let isp = create!(Provider {
        name: "Contoh ISP",
        category: "provider",
        kind: "isp",
        kinds: "isp"
    })
    .await?;

    let public = create!(Network {
        name: "Publik",
        cidr: "192.0.2.0/24"
    })
    .await?;
    let internal = create!(Network {
        name: "LAN server",
        cidr: "10.0.0.0/24",
        gateway: "10.0.0.1"
    })
    .await?;

    for network in [&public, &internal] {
        relate(network, RelationType::BelongsToProject, &portal).await?;
    }

    let edge_ip = create!(Ip {
        address: "192.0.2.10",
        network: &public,
        exposure: Exposure::Public
    })
    .await?;
    let proxy_ip = create!(Ip {
        address: "10.0.0.11",
        network: &internal,
        exposure: Exposure::Internal
    })
    .await?;
    let staging_ip = create!(Ip {
        address: "203.0.113.8",
        exposure: Exposure::Public
    })
    .await?;

    let hypervisor = create!(ComputeNode {
        name: "hypervisor-1",
        category: ComputeCategory::Host,
        kind: "hypervisor",
        environment: &production,
        host_type: HostType::BareMetal,
        site: "Ruang server",
        ownership: Ownership::SelfOwned,
    })
    .await?;
    let app_server = create!(ComputeNode {
        name: "vm-app-1",
        category: ComputeCategory::Host,
        kind: "app",
        environment: &production,
        host_type: HostType::Vm,
        site: "Ruang server",
    })
    .await?;
    let staging_server = create!(ComputeNode {
        name: "vps-staging",
        category: ComputeCategory::Host,
        kind: "app",
        environment: &staging,
        host_type: HostType::Vps,
        provider: &hosting,
        ownership: Ownership::Paid,
        attributes: json!({ "recorded_public_ip": "203.0.113.8" }),
    })
    .await?;
    relate(&app_server, RelationType::RunsOn, &hypervisor).await?;
    relate(&hypervisor, RelationType::BelongsToProject, &portal).await?;
    relate(&staging_server, RelationType::BelongsToProject, &portal).await?;

    let database = create!(DataStore {
        name: "postgres-main",
        kind: "postgresql",
        backup_schedule: "Setiap hari 02.00",
        backup_target: "Object storage",
        last_restore_test: days_from_now(-120)?,
    })
    .await?;
    relate(&database, RelationType::BelongsToProject, &portal).await?;

    let payments = create!(ExternalService {
        name: "Contoh Pay",
        kind: "payment"
    })
    .await?;
    relate(&payments, RelationType::BelongsToProject, &shop).await?;

    let mut workloads = Vec::new();

    for (service_name, tier, project, environment, server, port, schema) in [
        ("www.example.com", 2, &portal, &production, &app_server, 8080, "portal"),
        ("api.example.com", 1, &portal, &production, &app_server, 9000, "api"),
        ("shop.example.org", 2, &shop, &production, &app_server, 8090, "toko"),
        (
            "staging.example.com",
            3,
            &portal,
            &staging,
            &staging_server,
            8080,
            "portal_staging",
        ),
    ] {
        let app = create!(App {
            service_name,
            tier,
            framework_kind: "laravel"
        })
        .await?;
        let deployment = create!(Deployment {
            app: &app,
            environment,
            deployment_environment_name: &environment.name,
        })
        .await?;
        let workload = create!(Workload {
            deployment: &deployment,
            role: "web",
            runtime_category: "runtime",
            runtime_kind: "php_fpm",
            listen_address: "127.0.0.1",
            listen_port: port,
            instance_count: 2u32,
        })
        .await?;
        let resource = create!(DataResource {
            store: &database,
            name: schema,
            kind: "database"
        })
        .await?;

        relate(&workload, RelationType::RunsOn, server).await?;
        relate(&deployment, RelationType::BindsTo, &resource).await?;
        relate(&deployment, RelationType::OwnedBy, &platform).await?;
        relate(&deployment, RelationType::AssignedTo, &operator).await?;
        relate(&app, RelationType::BelongsToProject, project).await?;

        if service_name == "shop.example.org" {
            relate(&deployment, RelationType::DependsOn, &payments).await?;
        }

        workloads.push((service_name, workload));
    }

    let firewall = create!(Hop {
        name: "fw-edge",
        category: HopCategory::Forwarding,
        kind: "nat"
    })
    .await?;
    let proxy = create!(Hop {
        name: "proxy-production",
        category: HopCategory::Proxy,
        kind: "reverse_proxy",
        tls_mode: TlsMode::Terminate,
        config_location: "/etc/nginx/sites-enabled",
    })
    .await?;
    let staging_proxy = create!(Hop {
        name: "proxy-staging",
        category: HopCategory::Proxy,
        kind: "reverse_proxy",
        tls_mode: TlsMode::Terminate,
    })
    .await?;
    relate(&proxy, RelationType::RunsOn, &app_server).await?;
    relate(&staging_proxy, RelationType::RunsOn, &staging_server).await?;

    let edge = create!(HopListener {
        hop: &firewall,
        ip: &edge_ip,
        port: 443u16
    })
    .await?;
    let production_https = create!(HopListener {
        hop: &proxy,
        ip: &proxy_ip,
        port: 443u16
    })
    .await?;
    let staging_https = create!(HopListener {
        hop: &staging_proxy,
        ip: &staging_ip,
        port: 443u16
    })
    .await?;

    create!(HopRule {
        listener: &edge,
        target_hop: &proxy,
        target_port: 443u16
    })
    .await?;

    for (match_host, workload) in &workloads {
        let listener = if *match_host == "staging.example.com" {
            &staging_https
        } else {
            &production_https
        };

        create!(HopRule {
            listener,
            match_host: *match_host,
            target_workload: workload,
            target_port: workload.listen_port,
        })
        .await?;
    }

    for (listener, hostnames) in [
        (
            &production_https,
            "example.com, *.example.com, *.example.net, *.example.org",
        ),
        (&staging_https, "staging.example.com"),
    ] {
        create!(Certificate {
            listener,
            hostnames,
            issuer: "Let's Encrypt",
            auto_renew: true
        })
        .await?;
    }

    let firewall_policy = create!(Policy {
        name: "Akses SSH hanya dari VPN",
        category: "firewall"
    })
    .await?;
    create!(PolicyAttachment {
        policy: &firewall_policy,
        target_type: EntityType::ComputeNode,
        target_id: app_server.id,
    })
    .await?;

    for (hostname, lifecycle, tags, notes, target) in [
        (
            "www.example.com",
            Lifecycle::Active,
            "web, publik",
            "Situs utama.",
            Some(("A", "192.0.2.10")),
        ),
        (
            "api.example.com",
            Lifecycle::Active,
            "api",
            "",
            Some(("A", "192.0.2.10")),
        ),
        (
            "staging.example.com",
            Lifecycle::Active,
            "web",
            "",
            Some(("A", "203.0.113.8")),
        ),
        (
            "docs.example.net",
            Lifecycle::Active,
            "",
            "",
            Some(("CNAME", "www.example.com")),
        ),
        (
            "old.example.net",
            Lifecycle::Deprecated,
            "",
            "Pindah ke docs.example.net.",
            Some(("A", "198.51.100.24")),
        ),
        ("shop.example.org", Lifecycle::Planned, "web", "DNS belum dibuat.", None),
    ] {
        let domain_id = parent_domain(hostname, &[]).await?.map(|domain| domain.id);
        let subdomain = create!(Subdomain {
            hostname,
            domain_id,
            lifecycle,
            tags,
            notes
        })
        .await?;

        if let Some((record_type, target)) = target {
            create!(DnsRecord {
                subdomain: &subdomain,
                record_type,
                target
            })
            .await?;
        }
    }

    for (name, project, days, auto_renew) in [
        ("example.com", &portal, 200, Some(true)),
        ("example.net", &portal, 21, None),
        ("example.org", &shop, 75, Some(false)),
    ] {
        let Some(domain) = parent_domain(name, &[]).await? else {
            continue;
        };
        let subscription = create!(Subscription {
            provider: &registrar,
            service_kind: ServiceKind::Domain,
            plan_name: format!("Domain {name}"),
            billing_cycle: BillingCycle::Yearly,
            price: Decimal::from(250_000),
            expires_on: days_from_now(days)?,
            auto_renew,
            renewal_url: "https://panel.example.com/domains",
        })
        .await?;

        relate(&subscription, RelationType::Covers, &domain).await?;
        relate(&domain, RelationType::BelongsToProject, project).await?;
        relate(&domain, RelationType::RegisteredAt, &registrar).await?;
        relate(&domain, RelationType::DnsHostedAt, &registrar).await?;
        FieldMeta::mark(&domain, "care", "mail_at", FieldState::NotApplicable).await?;
    }

    let server_plan = create!(Subscription {
        provider: &hosting,
        service_kind: ServiceKind::Vps,
        plan_name: "VPS 4 GB",
        billing_cycle: BillingCycle::Monthly,
        price: Decimal::from(180_000),
        expires_on: days_from_now(5)?,
        auto_renew: true,
        renewal_url: "https://cloud.example.com/billing",
    })
    .await?;
    relate(&server_plan, RelationType::Covers, &staging_server).await?;

    let internet = create!(Subscription {
        provider: &isp,
        service_kind: ServiceKind::IspLink,
        plan_name: "Internet kantor 200 Mbps",
        billing_cycle: BillingCycle::Monthly,
        price: Decimal::from(1_500_000),
        expires_on: days_from_now(48)?,
        auto_renew: true,
    })
    .await?;
    relate(&internet, RelationType::Covers, &public).await?;
    relate(&internet, RelationType::BelongsToProject, &portal).await?;
    relate(&internet, RelationType::BelongsToProject, &shop).await?;

    Ok(())
}

fn days_from_now(days: i32) -> laravel::Result<Date> {
    Ok(laravel::now().date().checked_add(days.days())?)
}
