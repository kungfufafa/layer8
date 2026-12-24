use laravel::db::{self, Driver, Transaction};
use serde_json::json;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("relations", |table| {
            table.id();
            table.enumeration(
                "rel_type",
                [
                    "runs_on",
                    "binds_to",
                    "depends_on",
                    "assigned_to",
                    "owned_by",
                    "registered_at",
                    "dns_hosted_at",
                    "hosted_at",
                    "mail_at",
                    "covers",
                    "belongs_to_project",
                ],
            );
            table.enumeration("from_type", ENTITY_TYPES);
            table.big_integer("from_id");
            table.enumeration("to_type", ENTITY_TYPES);
            table.big_integer("to_id");
            table.jsonb("fields").default("{}");
            table.text("source").default("");
            table.date("last_verified").nullable();
            table
                .enumeration("lifecycle", ["planned", "active", "deprecated", "decommissioned"])
                .default("active");

            table.unique(["rel_type", "from_type", "from_id", "to_type", "to_id"]);
            table.index(["rel_type", "to_type", "to_id"]);
        })
        .await?;

    tx.schema()
        .create("field_meta", |table| {
            table.id();
            table.enumeration("entity_type", ENTITY_TYPES);
            table.big_integer("entity_id");
            table.string("field_group");
            table.string("field_name");
            table.enumeration("state", ["filled", "not_applicable", "unknown"]);
            table.text("source").default("");
            table.date("last_verified").nullable();

            table.unique(["entity_type", "entity_id", "field_group", "field_name"]);
        })
        .await?;

    tx.schema()
        .create("change_history", |table| {
            table.id();
            table.enumeration("entity_type", ENTITY_TYPES);
            table.big_integer("entity_id").nullable();
            table.enumeration(
                "action",
                [
                    "create",
                    "update",
                    "delete",
                    "restore",
                    "assign_project",
                    "apply_template",
                ],
            );
            table.text("summary");
            table.text("changed_by").default("");
            table.timestamp_tz("changed_at").use_current();
            table.jsonb("snapshot").nullable();
            table.timestamp_tz("restored_at").nullable();

            table.index(["entity_type", "entity_id"]);
        })
        .await?;

    tx.schema()
        .create("graph_kinds", |table| {
            table.id();
            table.string("category");
            table.string("kind");
            table.text("label");

            table.unique(["category", "kind"]);
        })
        .await?;

    tx.schema()
        .create("stack_templates", |table| {
            table.id();
            table.string("slug").unique();
            table.text("name");
            table.text("description").default("");
            table.jsonb("definition").default("{}");
        })
        .await?;

    tx.schema()
        .create("graph_settings", |table| {
            table.string("key").primary();
            table.text("value");
        })
        .await?;

    match tx.driver() {
        Driver::Postgres | Driver::Sqlite => {
            tx.query(
                "CREATE UNIQUE INDEX relations_one_provider_per_role_unique
                 ON relations (rel_type, from_type, from_id)
                 WHERE rel_type IN ('registered_at', 'dns_hosted_at', 'hosted_at', 'mail_at')",
            )
            .statement()
            .await?;
        }
        // MySQL and MariaDB have no partial indexes, but they let any number of rows be empty...
        Driver::MySql | Driver::MariaDb => {
            tx.schema()
                .alter("relations", |table| {
                    table
                        .string("provider_role")
                        .length(20)
                        .nullable()
                        .virtual_as(db::raw!(
                            "case when rel_type in ('registered_at', 'dns_hosted_at', 'hosted_at', 'mail_at') then rel_type end"
                        ))
                        .invisible();
                    table
                        .unique(["provider_role", "from_type", "from_id"])
                        .name("relations_one_provider_per_role_unique");
                })
                .await?;
        }
    }

    db::table("graph_settings")
        .insert([
            db::values! { key: "restore_test_max_days", value: "90" },
            db::values! { key: "domain_expiry_warn_days", value: "30" },
        ])
        .await?;

    let kinds = KINDS.iter().flat_map(|(category, kinds)| {
        kinds.iter().map(|(kind, label)| {
            db::values! { category: *category, kind: *kind, label: *label }
        })
    });
    db::table("graph_kinds").insert(kinds.collect::<Vec<_>>()).await?;

    db::table("stack_templates")
        .insert([
            db::values! {
                slug: "web-shared-hop",
                name: "Web di hop bersama",
                description: "Aplikasi web di belakang proxy yang sudah ada.",
                definition: json!({ "creates": ["web"] }),
            },
            db::values! {
                slug: "laravel-shared-nginx",
                name: "Laravel di Nginx bersama",
                description: "Aplikasi Laravel dengan web (PHP-FPM) dan worker antrean.",
                definition: json!({
                    "creates": ["web", "worker"],
                    "framework_kind": "laravel",
                    "runtime_kind": "php_fpm",
                }),
            },
        ])
        .await?;

    Ok(())
}

const ENTITY_TYPES: [&str; 24] = [
    "domain",
    "subdomain",
    "dns_record",
    "ip",
    "network",
    "hop",
    "hop_listener",
    "hop_rule",
    "certificate",
    "compute_node",
    "app",
    "deployment",
    "workload",
    "data_store",
    "data_resource",
    "external_service",
    "policy",
    "provider",
    "subscription",
    "client",
    "project",
    "environment",
    "team",
    "person",
];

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
            ("cdn", "CDN"),
            ("isp", "ISP"),
            ("email", "Email"),
            ("cloud", "Cloud"),
        ],
    ),
];
