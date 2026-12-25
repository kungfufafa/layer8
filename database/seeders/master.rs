use laravel::db::seeder;
use laravel::model::{create, row};
use serde_json::json;

use crate::models::{Environment, EnvironmentClass, GraphKind, GraphSetting, StackTemplate};

/// Generic DevOps reference data. Safe to run more than once.
#[seeder(without_events)]
pub async fn master() -> laravel::Result<()> {
    seed_kinds().await?;
    seed_settings().await?;
    seed_templates().await?;
    seed_environments().await?;

    Ok(())
}

async fn seed_kinds() -> laravel::Result<()> {
    let rows = KINDS.iter().flat_map(|(category, kinds)| {
        kinds.iter().map(|(kind, label)| {
            row!(GraphKind {
                category: *category,
                kind: *kind,
                label: *label,
            })
        })
    });

    GraphKind::upsert(rows, [GraphKind::category, GraphKind::kind], [GraphKind::label]).await?;

    Ok(())
}

async fn seed_settings() -> laravel::Result<()> {
    for (key, value) in [
        ("restore_test_max_days", "90"),
        ("domain_expiry_warn_days", "30"),
        ("auto_apply_sync", "true"),
    ] {
        GraphSetting::first_or_create(GraphSetting::key.eq(key), create!(GraphSetting { value, .. })).await?;
    }

    Ok(())
}

async fn seed_templates() -> laravel::Result<()> {
    StackTemplate::first_or_create(
        StackTemplate::slug.eq("web-shared-hop"),
        create!(StackTemplate {
            slug: "web-shared-hop",
            name: "Web di hop bersama",
            description: "Aplikasi web di belakang proxy yang sudah ada.",
            definition: json!({ "creates": ["web"] }),
            ..
        }),
    )
    .await?;

    StackTemplate::first_or_create(
        StackTemplate::slug.eq("laravel-shared-nginx"),
        create!(StackTemplate {
            slug: "laravel-shared-nginx",
            name: "Laravel di Nginx bersama",
            description: "Aplikasi Laravel dengan web (PHP-FPM) dan worker antrean.",
            definition: json!({
                "creates": ["web", "worker"],
                "framework_kind": "laravel",
                "runtime_kind": "php_fpm",
            }),
            ..
        }),
    )
    .await?;

    Ok(())
}

async fn seed_environments() -> laravel::Result<()> {
    for (name, class) in [
        ("Production", EnvironmentClass::Prod),
        ("Staging", EnvironmentClass::Nonprod),
        ("Development", EnvironmentClass::Nonprod),
    ] {
        Environment::first_or_create(Environment::name.eq(name), create!(Environment { class, .. })).await?;
    }

    Ok(())
}

const KINDS: [(&str, &[(&str, &str)]); 9] = [
    (
        "hop",
        &[
            ("nat", "NAT"),
            ("firewall", "Firewall"),
            ("reverse_proxy", "Reverse proxy"),
            ("load_balancer", "Load balancer"),
            ("cdn", "CDN"),
            ("ingress", "Ingress"),
            ("tunnel", "Tunnel"),
            ("api_gateway", "API gateway"),
        ],
    ),
    (
        "compute",
        &[
            ("app", "Server aplikasi"),
            ("database", "Server database"),
            ("proxy", "Server proxy"),
            ("hypervisor", "Hypervisor"),
            ("kubernetes", "Kubernetes"),
            ("cpanel", "cPanel"),
            ("paas", "PaaS"),
            ("mail", "Server email"),
            ("storage", "Server penyimpanan"),
            ("dns", "Server DNS"),
        ],
    ),
    (
        "framework",
        &[
            ("laravel", "Laravel"),
            ("codeigniter", "CodeIgniter"),
            ("wordpress", "WordPress"),
            ("nextjs", "Next.js"),
            ("express", "Express"),
            ("django", "Django"),
            ("static", "Situs statis"),
            ("rails", "Ruby on Rails"),
            ("nestjs", "NestJS"),
            ("flask", "Flask"),
            ("fastapi", "FastAPI"),
            ("spring", "Spring"),
            ("nuxt", "Nuxt"),
        ],
    ),
    (
        "runtime",
        &[
            ("php_fpm", "PHP-FPM"),
            ("php_apache", "PHP di Apache"),
            ("nodejs", "Node.js"),
            ("python", "Python"),
            ("java", "Java"),
            ("dotnet", ".NET"),
            ("go", "Go"),
            ("rust", "Rust"),
            ("docker", "Docker"),
            ("ruby", "Ruby"),
            ("bun", "Bun"),
            ("elixir", "Elixir"),
            ("cloudflare_worker", "Cloudflare Workers"),
            ("cloudflare_pages", "Cloudflare Pages"),
        ],
    ),
    (
        "data_store",
        &[
            ("postgresql", "PostgreSQL"),
            ("mysql", "MySQL"),
            ("mariadb", "MariaDB"),
            ("sqlserver", "SQL Server"),
            ("mongodb", "MongoDB"),
            ("redis", "Redis"),
            ("object_storage", "Object storage"),
            ("sqlite", "SQLite"),
            ("memcached", "Memcached"),
            ("elasticsearch", "Elasticsearch"),
            ("rabbitmq", "RabbitMQ"),
            ("kafka", "Kafka"),
            ("clickhouse", "ClickHouse"),
            ("r2", "Cloudflare R2"),
            ("d1", "Cloudflare D1"),
            ("workers_kv", "Cloudflare KV"),
            ("queues", "Cloudflare Queues"),
        ],
    ),
    (
        "data_resource",
        &[
            ("database", "Database"),
            ("schema", "Schema"),
            ("bucket", "Bucket"),
            ("cache", "Cache"),
            ("queue", "Antrean"),
            ("kv_namespace", "Namespace KV"),
        ],
    ),
    (
        "external_service",
        &[
            ("payment", "Pembayaran"),
            ("email", "Email"),
            ("sms", "SMS / WhatsApp"),
            ("maps", "Peta"),
            ("sso", "Login (SSO)"),
            ("monitoring", "Monitoring"),
            ("api", "API lain"),
        ],
    ),
    (
        "policy",
        &[
            ("firewall", "Firewall"),
            ("waf", "WAF"),
            ("vpn", "VPN"),
            ("backup", "Backup"),
            ("access", "Akses"),
        ],
    ),
    (
        "provider",
        &[
            ("registrar", "Registrar"),
            ("dns_host", "DNS host"),
            ("web_hosting", "Hosting"),
            ("vps", "VPS"),
            ("cdn", "CDN"),
            ("isp", "ISP"),
            ("email", "Email"),
            ("cloud", "Cloud"),
        ],
    ),
];
