//! Somebody who runs Layer8 as it was before the swarm, at fbbf5d94, with something in every table, upgrades
//! and loses nothing. The migrations of that commit build its schema. Every other migration is newer, and the
//! test picks it up by itself from `database/migrations`.
//!
//! A later track has nothing to do here unless its migrations change what was there before: a value of an old
//! column that one of them means to change goes in `CHANGED` with why. A new table needs no row, since only the
//! old ones are filled, and a new page is visited by itself. One that leaves Layer8, such as a download or a login
//! elsewhere, goes in `NOT_PAGES`. A track is the first 13 characters of a migration's name, such as
//! `2026_12_26_15`, and its migrations are run in their own order but in any order with those of other tracks.

use std::collections::BTreeMap;

use app::models::{Role, User};
use laravel::ai::Message;
use laravel::crypt;
use laravel::db::{self, AssertSqlSafe, Connection, Driver, Values, col, values};
use laravel::hash;
use laravel::model::Model;
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::Date;

/// The migrations of fbbf5d94. None of them changed since.
const BEFORE: [&str; 30] = [
    "0001_01_01_000000_create_users_table",
    "0001_01_01_000001_create_sessions_table",
    "0001_01_01_000002_create_cache_table",
    "0001_01_01_000003_create_jobs_table",
    "2026_12_23_105001_create_ownership_tables",
    "2026_12_23_105008_create_network_and_compute_tables",
    "2026_12_23_105013_create_application_tables",
    "2026_12_23_105017_create_dns_tables",
    "2026_12_23_105021_create_hop_tables",
    "2026_12_23_105025_create_data_tables",
    "2026_12_23_105028_create_graph_tables",
    "2026_12_23_130000_create_linked_accounts_table",
    "2026_12_23_210000_add_server_specs_and_access",
    "2026_12_23_220000_create_backups_tables",
    "2026_12_24_100000_create_monitoring_tables",
    "2026_12_24_120000_add_server_discovery",
    "2026_12_24_150000_add_scaling_and_replicas",
    "2026_12_24_180000_create_mail_checks_table",
    "2026_12_24_200000_create_evaluations_tables",
    "2026_12_24_210000_create_agent_conversations_tables",
    "2026_12_25_100000_add_cpanel_accounts",
    "2026_12_25_100001_create_zone_checks_table",
    "2026_12_25_100002_create_zone_edits_table",
    "2026_12_25_100003_add_cloudflare_kinds",
    "2026_12_25_100004_add_more_sources",
    "2026_12_25_110000_add_problem_message",
    "2026_12_25_110001_create_announcements_table",
    "2026_12_25_140000_add_role_to_users",
    "2026_12_25_150000_add_two_factor_to_users",
    "2026_12_25_160000_create_heartbeats_table",
];

/// The columns from before whose values a newer migration means to change.
const CHANGED: [(&str, &str, &str); 2] = [
    (
        "relations",
        "source",
        "2026_12_26_160002 names the sync that made an old link, as the history of where it starts tells",
    ),
    (
        "change_history",
        "changed_at",
        "2026_12_26_160000 writes the old times on SQLite the way the app binds them",
    ),
];

/// Routes that show no page to somebody signed in: the setup that is gone once there is an account, and the ones
/// that hand over to another service or send a file.
const NOT_PAGES: [&str; 8] = [
    "/setup",
    "/{fallback}",
    "/api/{fallback}",
    "/_workflow/resume",
    "/backup-destinations/{backup_destination}/authorization",
    "/auth/google/callback",
    "/auth/microsoft/callback",
    "/backups/{backup}/files/{file}",
];

fn app_of_its_own() -> Application {
    app::testing::on_own_database("upgrade_with_rows", env!("CARGO_TARGET_TMPDIR"))
}

/// The migrations that came after fbbf5d94, in the order of their names.
fn newer() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir("database/migrations")
        .expect("the migrations can be listed")
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension()? == "rs").then(|| path.file_stem()?.to_str().map(str::to_owned))?
        })
        .filter(|name| !BEFORE.contains(&name.as_str()))
        .collect();
    names.sort();

    names
}

async fn pretend_ran(migrations: &[String]) -> laravel::Result<()> {
    for migration in migrations {
        db::table("migrations")
            .insert(values! { migration: migration.as_str(), batch: 1 })
            .await?;
    }

    Ok(())
}

async fn forget(migrations: &[String]) -> laravel::Result<()> {
    db::table("migrations")
        .filter(col("migration").is_in(migrations))
        .delete()
        .await?;

    Ok(())
}

/// An empty database where only the migrations of fbbf5d94 ran: the newer ones are written down as if they
/// had, so that `migrate` passes them, and then struck out again.
async fn install_before(app: &Application) -> laravel::Result<()> {
    app.command("migrate:fresh --force --schema-only")
        .await
        .assert_successful();
    db::default_connection()?
        .schema()
        .create("migrations", |table| {
            table.increments("id");
            table.string("migration");
            table.integer("batch");
        })
        .await?;
    pretend_ran(&newer()).await?;
    app.command("migrate --force").await.assert_successful();

    forget(&newer()).await
}

fn at(time: &str) -> Timestamp {
    time.parse().expect("a time")
}

/// A time as the database wrote it by itself, since fbbf5d94 left `changed_at` of the history to its default.
/// SQLite writes text without a zone there...
fn by_default(time: &str) -> laravel::Result<db::Value<'static>> {
    Ok(match db::default_connection()?.driver() {
        Driver::Sqlite => db::Value::Text(Some(time.replace('T', " ").replace('Z', "").into())),
        _ => db::Value::Timestamp(Some(at(time))),
    })
}

fn on(date: &str) -> Date {
    date.parse().expect("a date")
}

async fn add(table: &str, row: Values) -> laravel::Result<u64> {
    let id = db::table(table).insert_get_id(row, "id").await?;

    Ok(u64::try_from(id).expect("an id"))
}

/// The password and the secrets as they are stored. Sealing a value again gives other text, so a second filling
/// takes what the first one sealed...
#[derive(Clone)]
struct Sealed {
    password: String,
    values: BTreeMap<&'static str, String>,
}

impl Sealed {
    async fn new() -> laravel::Result<Self> {
        Ok(Self {
            password: hash::make("password").await?.as_str().to_owned(),
            values: BTreeMap::new(),
        })
    }

    fn seal(&mut self, value: &'static str) -> laravel::Result<String> {
        if let Some(sealed) = self.values.get(value) {
            return Ok(sealed.clone());
        }
        let sealed = crypt::encrypt_string(value)?;
        self.values.insert(value, sealed.clone());

        Ok(sealed)
    }
}

/// What the rows say that is checked after the upgrade.
struct Installed {
    sealed: Sealed,
    users: [u64; 3],
    conversation: &'static str,
    deletion: u64,
    history: Vec<(u64, &'static str)>,
    secrets: Vec<(&'static str, u64, &'static str, &'static str)>,
    synced_link: u64,
    named_link: u64,
    account_link: u64,
    own_link: u64,
    server: u64,
    account: u64,
}

impl Installed {
    async fn secret(
        &mut self,
        table: &'static str,
        column: &'static str,
        value: &'static str,
        row: Values,
    ) -> laravel::Result<u64> {
        let id = add(table, row.set(column, self.sealed.seal(value)?)).await?;
        self.secrets.push((table, id, column, value));

        Ok(id)
    }
}

/// A small company as fbbf5d94 wrote it down: what it runs and how, what synced, what was backed up and watched,
/// who works with it, and what they did.
async fn fill(sealed: Sealed) -> laravel::Result<Installed> {
    let mut installed = Installed {
        sealed,
        users: [0; 3],
        conversation: "6f1c7a52-3d1e-4b8a-9f2e-0c4d5e6f7a8b",
        deletion: 0,
        history: Vec::new(),
        secrets: Vec::new(),
        synced_link: 0,
        named_link: 0,
        account_link: 0,
        own_link: 0,
        server: 0,
        account: 0,
    };
    for (user, (name, email, role)) in installed.users.iter_mut().zip([
        ("Rina Admin", "rina@example.com", "admin"),
        ("Dedi Editor", "dedi@example.com", "editor"),
        ("Sari Viewer", "sari@example.com", "viewer"),
    ]) {
        *user = add(
            "users",
            values! {
                name: name, email: email, password: installed.sealed.password.as_str(), role: role,
                created_at: at("2026-12-20T08:00:00Z"), updated_at: at("2026-12-20T08:00:00Z"),
            },
        )
        .await?;
    }
    let users = installed.users;
    db::table("users")
        .filter(col("id").eq(users[0]))
        .update(values! {
            two_factor_secret: installed.sealed.seal("JBSWY3DPEHPK3PXP")?,
            two_factor_confirmed_at: at("2026-12-21T09:00:00Z"),
            two_factor_recovery_codes: "4f9c2e\n8a1b7d",
            two_factor_used_step: 59_012_345,
        })
        .await?;
    installed
        .secrets
        .push(("users", users[0], "two_factor_secret", "JBSWY3DPEHPK3PXP"));

    db::table("sessions")
        .insert(values! {
            id: "pX3kq9Wv2LmN8rT5yB7cD1fG4hJ6", user_id: users[0], ip_address: "192.0.2.50",
            user_agent: "Mozilla/5.0", payload: "eyJfdG9rZW4iOiJhYmMifQ==", last_activity: at("2026-12-25T10:00:00Z"),
        })
        .await?;
    db::table("cache")
        .insert(values! { key: "layer8:topology", value: "{}", expiration: at("2026-12-25T11:00:00Z") })
        .await?;
    db::table("cache_locks")
        .insert(values! { key: "layer8:sync", owner: "worker-1", expiration: at("2026-12-25T11:00:00Z") })
        .await?;
    add(
        "jobs",
        values! {
            queue: "default", payload: r#"{"job":"check_monitors"}"#, attempts: 0,
            available_at: at("2026-12-25T10:00:00Z"), created_at: at("2026-12-25T10:00:00Z"),
        },
    )
    .await?;
    add(
        "failed_jobs",
        values! {
            job_id: "0b6f6c3e-7d2a-4c1b-9e8f-1a2b3c4d5e6f", connection: "database", queue: "default",
            payload: r#"{"job":"sync_accounts"}"#, error: "timed out", failed_at: at("2026-12-24T03:00:00Z"),
        },
    )
    .await?;
    db::table("job_batches")
        .insert(values! {
            id: "9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d", name: "sync", total_jobs: 2, pending_jobs: 0, failed_jobs: 0,
            options: "{}", created_at: at("2026-12-24T03:00:00Z"), finished_at: at("2026-12-24T03:01:00Z"),
        })
        .await?;
    db::table("job_batch_jobs")
        .insert(values! {
            batch_id: "9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d", job_id: "0b6f6c3e-7d2a-4c1b-9e8f-1a2b3c4d5e6f",
            status: "failed",
        })
        .await?;

    let environment = add(
        "environments",
        values! { slug: "production", name: "production", class: "prod" },
    )
    .await?;
    let team = add("teams", values! { slug: "tim-infra", name: "Tim Infra" }).await?;
    add(
        "teams",
        values! { slug: "tim-arsip", name: "Tim Arsip", lifecycle: "deprecated" },
    )
    .await?;
    add(
        "people",
        values! { slug: "budi-santoso", name: "Budi Santoso", tags: "noc" },
    )
    .await?;
    let provider = add(
        "provider_accounts",
        values! {
            slug: "cloudflare-toko", name: "Cloudflare Toko", category: "dns", kind: "cloudflare",
            account_label: "toko@example.com",
        },
    )
    .await?;
    let client = add(
        "clients",
        values! { slug: "toko-maju", name: "Toko Maju", contact_pic: "Budi" },
    )
    .await?;
    let project = add(
        "projects",
        values! { slug: "toko-online", client_id: client, name: "Toko Online" },
    )
    .await?;
    let subscription = add(
        "subscriptions",
        values! {
            slug: "cloudflare-pro", provider_id: provider, service_kind: "cdn", plan_name: "Pro",
            starts_on: on("2026-01-01"), billing_cycle: "yearly", cycle_months: 12, price: Decimal::from(375_000),
            expires_on: on("2027-01-01"), auto_renew: true, notes: "Bayar pakai kartu kantor",
        },
    )
    .await?;
    let network = add(
        "networks",
        values! { slug: "lan-kantor", name: "LAN Kantor", cidr: "10.0.0.0/24", gateway: "10.0.0.1", vlan: "10" },
    )
    .await?;
    let private = add(
        "ips",
        values! { slug: "10-0-0-5", address: "10.0.0.5", network_id: network, exposure: "internal" },
    )
    .await?;
    let public = add(
        "ips",
        values! { slug: "203-0-113-10", address: "203.0.113.10", exposure: "public" },
    )
    .await?;
    let server = add(
        "compute_nodes",
        values! {
            slug: "vps-1", name: "vps-1", category: "host", host_type: "vps", environment_id: environment,
            provider_id: provider, provider_ref: "srv-123", ownership: "paid", location: "Jakarta",
            attributes: json!({ "cpus": 2, "memory_mb": 2048 }),
        },
    )
    .await?;
    installed.server = server;
    let app = add(
        "apps",
        values! { slug: "toko", service_name: "toko", framework_kind: "laravel", tier: 1 },
    )
    .await?;
    let deployment = add(
        "deployments",
        values! { slug: "toko-production", app_id: app, environment_id: environment, location: "/srv/toko" },
    )
    .await?;
    let workload = add(
        "workloads",
        values! {
            slug: "toko-web", deployment_id: deployment, role: "web", runtime_kind: "php-fpm", listen_port: 8080,
            min_instances: 1, max_instances: 3,
        },
    )
    .await?;
    let domain = add(
        "domains",
        values! { slug: "example-com", name: "example.com", nameservers: "ns1.example.net" },
    )
    .await?;
    let subdomain = add(
        "subdomains",
        values! { slug: "www-example-com", hostname: "www.example.com", domain_id: domain },
    )
    .await?;
    add(
        "dns_records",
        values! {
            slug: "www-example-com-a", subdomain_id: subdomain, record_type: "A", target: "203.0.113.10", proxied: true,
        },
    )
    .await?;
    let hop = add(
        "hops",
        values! { slug: "nginx-vps-1", name: "nginx", category: "proxy", kind: "nginx", tls_mode: "terminate" },
    )
    .await?;
    let listener = add(
        "hop_listeners",
        values! { slug: "nginx-vps-1-443", hop_id: hop, ip_id: public, port: 443 },
    )
    .await?;
    add(
        "hop_rules",
        values! {
            slug: "www-example-com", listener_id: listener, match_host: "www.example.com",
            target_workload_id: workload, target_port: 8080,
        },
    )
    .await?;
    add(
        "certificates",
        values! {
            slug: "www-example-com", listener_id: listener, hostnames: "www.example.com", issuer: "Let's Encrypt",
            auto_renew: true,
        },
    )
    .await?;
    let store = add(
        "data_stores",
        values! {
            slug: "postgres-vps-1", name: "postgres", kind: "postgres", backup_schedule: "daily",
            last_restore_test: on("2026-12-01"),
        },
    )
    .await?;
    add(
        "data_resources",
        values! { slug: "toko-db", store_id: store, name: "toko", kind: "database" },
    )
    .await?;
    add(
        "external_services",
        values! { slug: "midtrans", name: "Midtrans", kind: "payment" },
    )
    .await?;
    let policy = add(
        "policies",
        values! { slug: "backup-harian", name: "Backup harian", category: "backup" },
    )
    .await?;
    add(
        "policy_attachments",
        values! { policy_id: policy, target_type: "data_store", target_id: store },
    )
    .await?;

    // A sync made the first link, and the history of where it starts still says which one. The second and third
    // name their sync, and a person made the last two...
    for (link, rel_type, (from_type, from_id), (to_type, to_id), source) in [
        (
            &mut installed.synced_link,
            "runs_on",
            ("workload", workload),
            ("compute_node", server),
            "",
        ),
        (
            &mut installed.named_link,
            "runs_on",
            ("hop", hop),
            ("compute_node", server),
            "vps-1",
        ),
        (
            &mut installed.account_link,
            "covers",
            ("subscription", subscription),
            ("compute_node", server),
            "Cloudflare Toko",
        ),
        (
            &mut installed.own_link,
            "belongs_to_project",
            ("ip", private),
            ("project", project),
            "",
        ),
    ] {
        *link = add(
            "relations",
            values! {
                rel_type: rel_type, from_type: from_type, from_id: from_id, to_type: to_type, to_id: to_id,
                source: source, last_verified: on("2026-12-24"),
            },
        )
        .await?;
    }
    add(
        "relations",
        values! {
            rel_type: "registered_at", from_type: "domain", from_id: domain, to_type: "provider", to_id: provider,
            fields: json!({ "dns_url": "https://dash.cloudflare.com" }),
        },
    )
    .await?;
    add(
        "field_meta",
        values! {
            entity_type: "compute_node", entity_id: server, field_group: "general", field_name: "location",
            state: "filled", source: "Budi Santoso", last_verified: on("2026-12-22"),
        },
    )
    .await?;

    let team_of = |id: u64, slug: &str, name: &str| {
        json!({
            "entities": [["team", {
                "id": id, "slug": slug, "name": name, "lifecycle": "active", "tags": "", "notes": "", "attributes": {},
            }]],
            "relations": [],
            "field_meta": [],
            "policy_attachments": [],
            "detached": [],
        })
    };
    for (entity_type, entity_id, action, summary, changed_by, changed_at) in [
        (
            "workload",
            workload,
            "create",
            "toko-web ditambahkan dari vps-1.",
            "",
            "2026-12-23T11:00:00Z",
        ),
        (
            "compute_node",
            server,
            "create",
            "vps-1 ditambahkan.",
            "Rina Admin",
            "2026-12-23T10:00:00Z",
        ),
        (
            "compute_node",
            server,
            "update",
            "Perubahan vps-1 disimpan.",
            "Dedi Editor",
            "2026-12-23T12:00:00Z",
        ),
        (
            "ip",
            private,
            "assign_project",
            "10.0.0.5 dipindahkan ke Toko Online.",
            "Dedi Editor",
            "2026-12-24T09:00:00Z",
        ),
        (
            "app",
            app,
            "apply_template",
            "toko dibuat dari template Web di belakang proxy.",
            "Rina Admin",
            "2026-12-24T09:30:00Z",
        ),
        (
            "team",
            team,
            "restore",
            "Tim Infra dipulihkan.",
            "Rina Admin",
            "2026-12-24T10:30:00Z",
        ),
    ] {
        let id = add(
            "change_history",
            values! {
                entity_type: entity_type, entity_id: entity_id, action: action, summary: summary,
                changed_by: changed_by, changed_at: by_default(changed_at)?,
            },
        )
        .await?;
        installed.history.push((id, changed_at));
    }
    installed.deletion = add(
        "change_history",
        values! {
            entity_type: "team", entity_id: 1000, action: "delete", summary: "Tim Lama dihapus.",
            changed_by: "Rina Admin", changed_at: by_default("2026-12-24T10:00:00Z")?,
            snapshot: team_of(1000, "tim-lama", "Tim Lama"),
        },
    )
    .await?;
    installed.history.push((installed.deletion, "2026-12-24T10:00:00Z"));
    let restored = add(
        "change_history",
        values! {
            entity_type: "team", entity_id: team, action: "delete", summary: "Tim Infra dihapus.",
            changed_by: "Rina Admin", changed_at: by_default("2026-12-24T10:20:00Z")?,
            restored_at: at("2026-12-24T10:30:00Z"), snapshot: team_of(team, "tim-infra", "Tim Infra"),
        },
    )
    .await?;
    installed.history.push((restored, "2026-12-24T10:20:00Z"));

    installed.account = installed
        .secret(
            "linked_accounts",
            "token",
            "cf-token-rahasia",
            values! {
                source: "cloudflare", name: "Cloudflare Toko", observation: json!({ "domains": [{
                    "name": "example.com", "is_registered": true, "expires_on": "2027-03-01",
                    "nameservers": ["ns1.example.net"], "records": null,
                }] }),
                synced_at: at("2026-12-25T02:00:00Z"),
            },
        )
        .await?;
    installed
        .secret(
            "linked_accounts",
            "token",
            "pve-token-rahasia",
            values! {
                source: "proxmox", name: "Proxmox Kantor", address: "https://10.0.0.2:8006", fingerprint: "AA:BB:CC",
                failure: "unreachable",
            },
        )
        .await?;
    add(
        "ignored_differences",
        values! { key: "cloudflare:example.com:mail.example.com" },
    )
    .await?;
    installed
        .secret(
            "ssh_keys",
            "private_key",
            "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAA\n-----END OPENSSH PRIVATE KEY-----\n",
            values! { name: "layer8", public_key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI layer8" },
        )
        .await?;
    add(
        "server_connections",
        values! {
            compute_node_id: server, host: "203.0.113.10", port: 22, username: "root",
            host_key: "ssh-ed25519 AAAAC3Nza", read_at: at("2026-12-25T02:00:00Z"),
            specs: json!({
                "cpus": 2, "memory": 2_147_483_648_u64, "system": "Ubuntu 24.04", "addresses": ["203.0.113.10"],
                "disks": [{ "mount": "/", "size": 42_949_672_960_u64, "used": 10_737_418_240_u64 }],
            }),
            discovery: json!({ "scanned": true }),
        },
    )
    .await?;
    let destination = installed
        .secret(
            "backup_destinations",
            "config",
            "[layer8]\ntype = drive\nscope = drive.file\n",
            values! { name: "Drive kantor", kind: "drive", folder: "layer8", checked_at: at("2026-12-25T01:00:00Z") },
        )
        .await?;
    let plan = add(
        "backup_plans",
        values! {
            data_store_id: store, compute_node_id: server, backup_destination_id: destination, engine: "postgres",
            container: "postgres", frequency: "daily", hour: 2, timezone: "Asia/Jakarta", keep_days: 14,
        },
    )
    .await?;
    add(
        "backups",
        values! {
            backup_plan_id: plan, backup_destination_id: destination, status: "succeeded",
            files: json!([{ "database": "toko", "path": "vps-1/toko-2026-12-25.sql.gz", "size": 1024 }]),
            started_at: at("2026-12-25T19:00:00Z"), finished_at: at("2026-12-25T19:02:00Z"),
            tested_at: at("2026-12-25T19:05:00Z"),
        },
    )
    .await?;
    let monitor = add(
        "monitors",
        values! {
            subdomain_id: subdomain, name: "www", address: "https://www.example.com", status: "up", usual_status: 200,
            changed_at: at("2026-12-24T05:00:00Z"), checked_at: at("2026-12-25T10:00:00Z"), response_ms: 120,
            certificate_expires_at: at("2027-02-01T00:00:00Z"),
        },
    )
    .await?;
    add(
        "monitor_hours",
        values! { monitor_id: monitor, hour: at("2026-12-25T09:00:00Z"), checks: 60, failures: 1, response_ms: 7200 },
    )
    .await?;
    add(
        "outages",
        values! {
            monitor_id: monitor, reason: "timeout", started_at: at("2026-12-24T04:50:00Z"),
            ended_at: at("2026-12-24T05:00:00Z"), is_announced: true, is_end_announced: true,
        },
    )
    .await?;
    installed
        .secret(
            "notification_channels",
            "token",
            "123456:telegram-rahasia",
            values! {
                name: "Grup NOC", chat_id: "-1001234567890", chat_name: "NOC Toko Maju", timezone: "Asia/Jakarta",
                down_message: "🔴 {nama} mati", up_message: "🟢 {nama} hidup lagi",
                certificate_message: "🔒 {nama}", sent_at: at("2026-12-24T05:00:00Z"),
            },
        )
        .await?;
    add(
        "mail_checks",
        values! {
            domain_id: domain, checked_at: at("2026-12-25T03:00:00Z"),
            records: json!({
                "nameservers": ["ns1.example.net"], "dmarc": "v=DMARC1; p=none",
                "servers": [{ "host": "mx.example.net", "addresses": ["198.51.100.25"] }],
            }),
        },
    )
    .await?;
    let ai = installed
        .secret(
            "ai_connections",
            "api_key",
            "sk-ant-rahasia",
            values! { name: "Claude", provider: "anthropic", model: "claude-sonnet-5-6", runs_weekly: true },
        )
        .await?;
    let evaluation = add(
        "evaluations",
        values! {
            ai_connection_id: ai, model: "claude-sonnet-5-6", status: "succeeded", summary: "Satu server tanpa backup.",
            input_tokens: 12_000, output_tokens: 800, started_at: at("2026-12-22T01:00:00Z"),
            finished_at: at("2026-12-22T01:02:00Z"),
        },
    )
    .await?;
    add(
        "findings",
        values! {
            evaluation_id: evaluation, category: "missing_data", severity: "warning", title: "Lokasi belum dicatat",
            explanation: "vps-1 belum punya lokasi.",
            entities: json!([{ "entity_type": "compute_node", "id": server }]),
        },
    )
    .await?;
    db::table("agent_conversations")
        .insert(values! {
            id: installed.conversation, participant_type: User::META.morph, participant_id: users[0].to_string(),
            title: "Server mana yang menjalankan toko?", created_at: at("2026-12-25T04:00:00Z"),
            updated_at: at("2026-12-25T04:01:00Z"),
        })
        .await?;
    for (role, message) in [
        ("user", Message::user("Server mana yang menjalankan toko?")),
        ("assistant", Message::assistant("toko berjalan di vps-1.")),
    ] {
        add(
            "agent_conversation_messages",
            values! {
                conversation_id: installed.conversation, agent: "Assistant", role: role, status: "completed",
                content: message.text(), payload: serde_json::to_string(&message)?,
                created_at: at("2026-12-25T04:01:00Z"),
            },
        )
        .await?;
    }
    add(
        "zone_checks",
        values! { domain_id: domain, records: json!([]), dead_ends: json!([]), checked_at: at("2026-12-25T03:00:00Z") },
    )
    .await?;
    add(
        "zone_edits",
        values! {
            domain_id: domain, added: json!([{ "type": "TXT", "name": "example.com", "content": "v=spf1 -all" }]),
            changed_by: "Rina Admin", changed_at: at("2026-12-24T08:00:00Z"),
        },
    )
    .await?;
    add("announcements", values! { subject: "monitor:1", stage: "down" }).await?;
    add(
        "heartbeats",
        values! {
            process: "scheduler", running_since: at("2026-12-25T00:00:00Z"), beat_at: at("2026-12-25T10:00:00Z"),
        },
    )
    .await?;

    Ok(installed)
}

type Rows = BTreeMap<String, BTreeMap<String, Option<String>>>;

/// Every row of every table, by its primary key, with each value as text. Text doesn't change when a migration
/// only changes the type of a column.
async fn everything() -> laravel::Result<BTreeMap<String, Rows>> {
    let connection = db::default_connection()?;
    let mut tables = BTreeMap::new();

    for table in connection.schema().tables().await? {
        let rows = rows(&connection, &table.name).await?;
        tables.insert(table.name, rows);
    }

    Ok(tables)
}

async fn rows(connection: &Connection, table: &str) -> laravel::Result<Rows> {
    let columns: Vec<String> = connection
        .schema()
        .columns(table)
        .await?
        .into_iter()
        .map(|column| column.name)
        .collect();
    let key = connection
        .schema()
        .indexes(table)
        .await?
        .into_iter()
        .find(|index| index.primary)
        .map_or_else(|| columns.clone(), |index| index.columns);
    let (quote, text) = match connection.driver() {
        Driver::MySql | Driver::MariaDb => ('`', "char"),
        _ => ('"', "text"),
    };
    let named: Vec<String> = columns
        .iter()
        .map(|column| format!("cast({quote}{column}{quote} as {text}) as {quote}{column}{quote}"))
        .collect();
    let sql = format!("select {} from {quote}{table}{quote}", named.join(", "));

    connection
        .query(AssertSqlSafe(sql))
        .select()
        .await?
        .iter()
        .map(|row| {
            let values: BTreeMap<String, Option<String>> = columns
                .iter()
                .enumerate()
                .map(|(index, column)| Ok((column.clone(), row.try_get(index)?)))
                .collect::<laravel::Result<_>>()?;
            let id: Vec<String> = key
                .iter()
                .map(|column| values[column].clone().unwrap_or_default())
                .collect();

            Ok((id.join("/"), values))
        })
        .collect()
}

/// Every row from before is still there with its id, and every value it had, unless `CHANGED` names it.
fn assert_kept(before: &BTreeMap<String, Rows>, after: &BTreeMap<String, Rows>) {
    for (table, rows) in before {
        let kept = after.get(table).unwrap_or_else(|| panic!("the table {table} is gone"));

        for (id, values) in rows {
            let now = kept.get(id).unwrap_or_else(|| panic!("{table} #{id} is gone"));

            for (column, value) in values {
                if CHANGED
                    .iter()
                    .any(|(changed, name, _)| changed == table && name == column)
                {
                    continue;
                }
                assert_eq!(now.get(column), Some(value), "{table} #{id} {column}");
            }
        }
    }
}

/// Both hold the same tables with the same rows, apart from the record of what ran.
fn assert_same(left: &BTreeMap<String, Rows>, right: &BTreeMap<String, Rows>) {
    assert_eq!(left.keys().collect::<Vec<_>>(), right.keys().collect::<Vec<_>>());
    for (table, rows) in left {
        if table != "migrations" {
            assert_eq!(rows, &right[table], "{table}");
        }
    }
}

async fn assert_makers_found(installed: &Installed) -> laravel::Result<()> {
    let connection: u64 = db::table("server_connections")
        .filter(col("compute_node_id").eq(installed.server))
        .value("id")
        .await?
        .expect("a connection");

    for (link, source, maker) in [
        (installed.synced_link, "vps-1", (None, Some(connection))),
        (installed.named_link, "vps-1", (None, Some(connection))),
        (
            installed.account_link,
            "Cloudflare Toko",
            (Some(installed.account), None),
        ),
        (installed.own_link, "", (None, None)),
    ] {
        let found: Option<(String, Option<u64>, Option<u64>)> = db::table("relations")
            .select(["source", "account_id", "connection_id"])
            .filter(col("id").eq(link))
            .first()
            .await?;
        assert_eq!(found, Some((source.to_owned(), maker.0, maker.1)), "link #{link}");
    }

    Ok(())
}

async fn assert_secrets_open(installed: &Installed) -> laravel::Result<()> {
    for (table, id, column, value) in &installed.secrets {
        let stored: String = db::table(*table)
            .filter(col("id").eq(*id))
            .value(*column)
            .await?
            .expect("the secret");
        assert_eq!(crypt::decrypt_string(&stored)?, *value, "{table}.{column}");
    }

    Ok(())
}

async fn assert_history_times(installed: &Installed) -> laravel::Result<()> {
    for (id, time) in &installed.history {
        let read: Option<Timestamp> = db::table("change_history")
            .filter(col("id").eq(*id))
            .value("changed_at")
            .await?;
        assert_eq!(read, Some(at(time)), "change #{id}");
    }

    Ok(())
}

/// The route with each parameter filled in: every table's first row has the id 1, and the chat its own one.
fn filled(route: &str, conversation: &str) -> String {
    route
        .split('/')
        .map(|part| match part {
            "{conversation}" => conversation,
            _ if part.starts_with('{') => "1",
            _ => part,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Each page answers each role: an admin may see every one, and nobody meets an error.
async fn assert_pages_answer(app: &Application, installed: &Installed) -> laravel::Result<()> {
    let pages: Vec<String> = app
        .routes()
        .iter()
        .filter(|route| route.methods.iter().any(|method| method == "GET"))
        .map(|route| route.uri.clone())
        .filter(|uri| !NOT_PAGES.contains(&uri.as_str()))
        .collect();

    for id in installed.users {
        let user = User::find_or_fail(id).await?;

        for page in &pages {
            let uri = filled(page, installed.conversation);
            let status = app.get(&uri).acting_as(&user).await.status();
            let answered = status.is_success() || status.is_redirection();

            assert!(
                !status.is_server_error() && (answered || user.role != Role::Admin),
                "{uri} answered {status} for {:?}",
                user.role
            );
        }
    }

    Ok(())
}

#[laravel::test(app = app_of_its_own)]
async fn an_installation_from_before_the_swarm_upgrades_without_losing_anything(
    app: Application,
) -> laravel::Result<()> {
    install_before(&app).await?;
    let installed = fill(Sealed::new().await?).await?;
    let before = everything().await?;
    let empty: Vec<&String> = before
        .iter()
        .filter(|(_, rows)| rows.is_empty())
        .map(|(table, _)| table)
        .collect();
    assert!(
        empty.is_empty(),
        "give these tables a row as fbbf5d94 wrote it: {empty:?}"
    );

    app.command("migrate --force").await.assert_successful();
    let migrated = everything().await?;
    assert_kept(&before, &migrated);
    assert_makers_found(&installed).await?;
    assert_secrets_open(&installed).await?;
    assert_history_times(&installed).await?;
    assert_pages_answer(&app, &installed).await?;

    // As after a run that stopped halfway, where the table `migrations` lost what ran...
    let answered = everything().await?;
    forget(&newer()).await?;
    app.command("migrate --force").await.assert_successful();
    assert_same(&everything().await?, &answered);

    // A track's migrations can run after those of a later one, as when its pull request is merged later. Each
    // track, from the last one to the first, runs by itself on the same rows, so the framework has to run the
    // ones with older names too...
    install_before(&app).await?;
    let installed = fill(installed.sealed).await?;
    let newer = newer();
    let mut tracks: Vec<&str> = newer.iter().map(|name| &name[..13]).collect();
    tracks.dedup();
    let mut waiting = newer.clone();
    for track in tracks.into_iter().rev() {
        waiting.retain(|name| !name.starts_with(track));
        pretend_ran(&waiting).await?;
        app.command("migrate --force").await.assert_successful();
        forget(&waiting).await?;
    }
    let ran: Vec<String> = db::table("migrations").pluck("migration").await?;
    assert!(newer.iter().all(|name| ran.contains(name)), "{ran:?}");
    assert_same(&everything().await?, &migrated);

    app.post(format!("/changes/{}/restoration", installed.deletion))
        .acting_as(&User::find_or_fail(installed.users[0]).await?)
        .await
        .assert_valid(&[]);
    app.assert_database_has("teams", json!({ "id": 1000, "name": "Tim Lama" }))
        .await;

    Ok(())
}
