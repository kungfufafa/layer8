//! Somebody who runs Layer8 as it was at fbbf5d94, the oldest version that this test upgrades from, with something
//! in every table, upgrades and loses nothing. The migrations of that commit build its schema. Every other
//! migration is newer, and the test picks it up by itself from `database/migrations`.
//!
//! A change needs something here in four cases. A migration that means to change a value of an old column names it
//! in `CHANGED` with why. A new column or table that a migration fills from old rows gets an assertion of its own
//! about what it holds, as `assert_makers_found` has for the makers of old links. A route that isn't a page for
//! people, such as a download, a login elsewhere, or what Prometheus reads, goes in `NOT_PAGES`. And a page whose
//! parameter is the id of a new table needs its row: every page is visited by itself with the id 1 for each
//! parameter, but only the old tables are filled, so that row is added right after the upgrade, before the pages
//! are visited. Migrations whose names share their first 13 characters, such as `2026_12_26_15`, form a group that
//! runs in its own order, but in any order with other groups, because pull requests can be merged in any order.

use std::collections::{BTreeMap, BTreeSet};

use app::models::{AlertSending, ApiToken, Outage, Role, User};
use laravel::ai::Message;
use laravel::crypt;
use laravel::db::{self, AssertSqlSafe, Connection, Driver, Values, col, values};
use laravel::hash;
use laravel::model::Model;
use laravel::numeric::Decimal;
use laravel::prelude::StatusCode;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The migrations of fbbf5d94, unchanged since.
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

/// The SHA-256 of the migrations in `BEFORE` one after the other. An installation that ran one never runs it again,
/// so a change to it reaches a fresh install only: a newer migration makes the change instead.
const BEFORE_SHA256: &str = "d7d5094a55ba2765a040cd48de541bbfc531badc992a9e04f61ae89f27410f9c";

/// The columns from before whose values a newer migration means to change.
const CHANGED: [(&str, &str, &str); 4] = [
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
    (
        "backup_plans",
        "engine",
        "2026_12_27_110003 moves the engine of each plan into its source",
    ),
    (
        "backup_plans",
        "container",
        "2026_12_27_110003 moves the container of each plan into its source",
    ),
];

/// Routes that show no page to somebody signed in: the setup that is gone once there is an account, and the ones
/// that hand over to another service, send a file, tell an upload which names are taken, or show a file that only
/// whoever read it has.
const NOT_PAGES: [&str; 16] = [
    "/setup",
    "/calendar.ics",
    "/{fallback}",
    "/api/{fallback}",
    "/_workflow/resume",
    "/metrics",
    "/backup-destinations/{backup_destination}/authorization",
    "/backup-destinations/{backup_destination}/files",
    "/backup-destinations/{backup_destination}/names",
    "/backup-destinations/{backup_destination}/size",
    "/backup-destinations/{backup_destination}/folders",
    "/auth/google/callback",
    "/auth/microsoft/callback",
    "/exports/{export}",
    "/imports/{import}",
    "/backups/{backup}/files/{file}",
];

/// The items of fbbf5d94, as links and history name them, with their tables.
const ITEMS: [(&str, &str); 24] = [
    ("domain", "domains"),
    ("subdomain", "subdomains"),
    ("dns_record", "dns_records"),
    ("ip", "ips"),
    ("network", "networks"),
    ("hop", "hops"),
    ("hop_listener", "hop_listeners"),
    ("hop_rule", "hop_rules"),
    ("certificate", "certificates"),
    ("compute_node", "compute_nodes"),
    ("app", "apps"),
    ("deployment", "deployments"),
    ("workload", "workloads"),
    ("data_store", "data_stores"),
    ("data_resource", "data_resources"),
    ("external_service", "external_services"),
    ("policy", "policies"),
    ("provider", "provider_accounts"),
    ("subscription", "subscriptions"),
    ("client", "clients"),
    ("project", "projects"),
    ("environment", "environments"),
    ("team", "teams"),
    ("person", "people"),
];

const LIFECYCLES: [&str; 4] = ["planned", "active", "deprecated", "decommissioned"];

const FAILURES: [&str; 4] = ["unauthorized", "unreachable", "untrusted", "unexpected"];

const SOURCES: [&str; 21] = [
    "cloudflare",
    "contabo",
    "coolify",
    "cpanel",
    "digitalocean",
    "dokploy",
    "godaddy",
    "hetzner",
    "hostinger",
    "idcloudhost",
    "kubernetes",
    "linode",
    "mikrotik",
    "namecheap",
    "opnsense",
    "pfsense",
    "porkbun",
    "portainer",
    "proxmox",
    "vultr",
    "whm",
];

/// The values that each enum column of fbbf5d94 allows, apart from the lifecycle of each item and the columns
/// that name an item's type, which `old_enums` adds. On SQLite the test reads them from the schema and fails when
/// this list is wrong.
const OLD_ENUMS: [(&str, &str, &[&str]); 25] = [
    ("environments", "class", &["prod", "nonprod"]),
    (
        "subscriptions",
        "service_kind",
        &[
            "cdn",
            "domain",
            "vps",
            "shared_hosting",
            "cloud_account",
            "cloud_resource",
            "dedicated",
            "colocation",
            "email",
            "certificate",
            "license",
            "isp_link",
            "other",
        ],
    ),
    (
        "subscriptions",
        "billing_cycle",
        &[
            "yearly",
            "monthly",
            "quarterly",
            "multi_year",
            "usage_based",
            "free",
            "one_time",
        ],
    ),
    ("ips", "exposure", &["internal", "partner", "public"]),
    ("compute_nodes", "category", &["host", "cluster", "managed_platform"]),
    (
        "compute_nodes",
        "host_type",
        &["vps", "vm", "bare_metal", "cloud_instance", "container_host"],
    ),
    ("compute_nodes", "ownership", &["paid", "self_owned"]),
    ("hops", "category", &["proxy", "forwarding"]),
    ("hops", "tls_mode", &["terminate", "passthrough", "reencrypt"]),
    (
        "relations",
        "rel_type",
        &[
            "runs_on",
            "replica_of",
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
    ),
    ("field_meta", "state", &["filled", "not_applicable", "unknown"]),
    (
        "change_history",
        "action",
        &[
            "create",
            "update",
            "delete",
            "restore",
            "assign_project",
            "apply_template",
        ],
    ),
    ("linked_accounts", "source", &SOURCES),
    ("linked_accounts", "failure", &FAILURES),
    ("server_connections", "failure", &FAILURES),
    ("backup_destinations", "kind", &["drive", "s3", "sftp", "ftp", "other"]),
    ("backup_plans", "engine", &["postgres", "mysql"]),
    ("backup_plans", "frequency", &["daily", "hourly", "weekly"]),
    ("backups", "status", &["succeeded", "running", "failed"]),
    ("monitors", "status", &["up", "down", "pending"]),
    (
        "ai_connections",
        "provider",
        &["anthropic", "gemini", "openai_compatible"],
    ),
    ("evaluations", "status", &["succeeded", "running", "failed"]),
    (
        "findings",
        "category",
        &["missing_data", "wrong_data", "structure", "advice"],
    ),
    ("findings", "severity", &["warning", "error", "info"]),
    ("users", "role", &["admin", "editor", "viewer"]),
];

/// The types that the schema of fbbf5d94 allowed in links but that its `RelationType::allows` never linked from,
/// or to.
const NEVER_LINKED: [(&str, &[&str]); 2] = [
    ("from_type", &["client", "project", "environment", "team", "person"]),
    (
        "to_type",
        &[
            "subdomain",
            "dns_record",
            "ip",
            "hop",
            "hop_listener",
            "hop_rule",
            "app",
            "workload",
            "policy",
            "subscription",
            "client",
            "environment",
        ],
    ),
];

/// The text columns that fbbf5d94 let hold more than 255 characters, apart from the notes of each item, which
/// `long_texts` adds: what its forms took up to 500 to 20000 characters of, and what it wrote from elsewhere or
/// put together itself. It kept the others to 255 or less, such as names and tags.
const LONG_TEXTS: [(&str, &str); 34] = [
    ("provider_accounts", "manage_url"),
    ("provider_accounts", "access_how"),
    ("subscriptions", "renewal_url"),
    ("domains", "nameservers"),
    ("certificates", "hostnames"),
    ("change_history", "summary"),
    ("linked_accounts", "token"),
    ("ssh_keys", "private_key"),
    ("server_connections", "host_key"),
    ("backup_destinations", "config"),
    ("backup_destinations", "folder"),
    ("backup_destinations", "failure"),
    ("backups", "failure"),
    ("backups", "test_failure"),
    ("monitors", "address"),
    ("monitors", "failure"),
    ("outages", "reason"),
    ("notification_channels", "down_message"),
    ("notification_channels", "up_message"),
    ("notification_channels", "certificate_message"),
    ("notification_channels", "problem_message"),
    ("notification_channels", "failure"),
    ("evaluations", "summary"),
    ("evaluations", "failure"),
    ("findings", "explanation"),
    ("agent_conversation_messages", "content"),
    ("agent_conversation_messages", "payload"),
    ("users", "two_factor_recovery_codes"),
    ("sessions", "payload"),
    ("jobs", "payload"),
    ("failed_jobs", "payload"),
    ("failed_jobs", "error"),
    ("cache", "value"),
    ("job_batches", "options"),
];

/// The admin's recovery codes, as fbbf5d94 showed them once.
const RECOVERY_CODES: [&str; 8] = [
    "k3m9p-2x7qa",
    "b8c4d-n6r2t",
    "w5h1j-q9z3m",
    "e7f2g-x4c8v",
    "r1t6y-u3i9o",
    "p0a5s-d2f7g",
    "h8j4k-l1z6x",
    "c3v9b-n5m2q",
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

fn assert_before_unchanged() {
    let mut sources = Sha256::new();
    for name in BEFORE {
        let source = std::fs::read_to_string(format!("database/migrations/{name}.rs")).expect("the migration");
        sources.update(source.replace('\r', ""));
    }
    let sum: String = sources.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(
        sum, BEFORE_SHA256,
        "a migration of fbbf5d94 changed, so an upgrade misses the change"
    );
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

fn old_enums() -> Vec<(&'static str, &'static str, Vec<&'static str>)> {
    let types: Vec<&str> = ITEMS.iter().map(|(item, _)| *item).collect();
    let named_types = [
        ("policy_attachments", "target_type"),
        ("relations", "from_type"),
        ("relations", "to_type"),
        ("field_meta", "entity_type"),
        ("change_history", "entity_type"),
    ];
    let lifecycles = ITEMS.iter().map(|(_, table)| *table).chain(["relations"]);

    OLD_ENUMS
        .iter()
        .map(|(table, column, values)| (*table, *column, values.to_vec()))
        .chain(named_types.map(|(table, column)| (table, column, types.clone())))
        .chain(lifecycles.map(|table| (table, "lifecycle", LIFECYCLES.to_vec())))
        .collect()
}

/// The values that `OLD_ENUMS` lists for a column.
fn allowed(table: &str, column: &str) -> &'static [&'static str] {
    OLD_ENUMS
        .iter()
        .find(|(listed, name, _)| *listed == table && *name == column)
        .map(|(_, _, values)| *values)
        .expect("an enum column of fbbf5d94")
}

fn long_texts() -> impl Iterator<Item = (&'static str, &'static str)> {
    ITEMS.iter().map(|(_, table)| (*table, "notes")).chain(LONG_TEXTS)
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

fn pick<'a>(values: &[&'a str], n: usize) -> &'a str {
    values[n % values.len()]
}

fn slugged(name: &str) -> String {
    name.to_lowercase().replace([' ', '.'], "-")
}

/// A text longer than a column of 255 characters holds, as notes, messages and errors could be.
fn long(start: &str) -> String {
    format!(
        "{start} {}",
        "Rinciannya dicatat lengkap di sini supaya siapa pun yang membaca nanti paham. ".repeat(4)
    )
}

/// The recovery codes as fbbf5d94 kept them: a JSON list of their hashes.
fn recovery_hashes() -> String {
    let hashes: Vec<String> = RECOVERY_CODES
        .iter()
        .map(|code| {
            let code: String = code.chars().filter(char::is_ascii_alphanumeric).collect();
            Sha256::digest(code.as_bytes())
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect()
        })
        .collect();

    serde_json::to_string(&hashes).expect("the hashes")
}

async fn add(table: &str, row: Values) -> laravel::Result<u64> {
    let id = db::table(table).insert_get_id(row, "id").await?;

    Ok(u64::try_from(id).expect("an id"))
}

/// Adds an item and as many more of its kind as `count` asks, at least one in each lifecycle, and returns their
/// ids with the item first. The others carry long notes, as fbbf5d94 took 5000 characters there.
async fn items(table: &str, count: usize, row: impl Fn(usize) -> Values) -> laravel::Result<Vec<u64>> {
    let mut ids = Vec::new();
    for n in 0..count.max(LIFECYCLES.len()) {
        let mut values = row(n).set("lifecycle", pick(&LIFECYCLES, n + 1));
        if n > 0 {
            values = values.set("notes", long("Catatan"));
        }
        ids.push(add(table, values).await?);
    }

    Ok(ids)
}

/// The password and the secrets as they are stored. Sealing a value again gives other text, so a second filling
/// takes what the first one sealed...
#[derive(Clone)]
struct Sealed {
    password: String,
    values: BTreeMap<String, String>,
}

impl Sealed {
    async fn new() -> laravel::Result<Self> {
        Ok(Self {
            password: hash::make("password").await?.as_str().to_owned(),
            values: BTreeMap::new(),
        })
    }

    fn seal(&mut self, value: &str) -> laravel::Result<String> {
        if let Some(sealed) = self.values.get(value) {
            return Ok(sealed.clone());
        }
        let sealed = crypt::encrypt_string(value)?;
        self.values.insert(value.to_owned(), sealed.clone());

        Ok(sealed)
    }
}

/// What the rows say that is checked after the upgrade.
struct Installed {
    sealed: Sealed,
    users: [u64; 3],
    conversation: &'static str,
    deletion: u64,
    bulk_deletion: u64,
    history: Vec<(u64, &'static str)>,
    secrets: Vec<(&'static str, u64, &'static str, String)>,
    synced_link: u64,
    named_link: u64,
    account_link: u64,
    own_link: u64,
    orphan_link: u64,
    server: u64,
    account: u64,
    scopes: Vec<(u64, u64, u64)>,
}

impl Installed {
    async fn secret(
        &mut self,
        table: &'static str,
        column: &'static str,
        value: &str,
        row: Values,
    ) -> laravel::Result<u64> {
        let id = add(table, row.set(column, self.sealed.seal(value)?)).await?;
        self.secrets.push((table, id, column, value.to_owned()));

        Ok(id)
    }
}

/// A small company as fbbf5d94 wrote it down: what it runs and how, what synced, what was backed up and watched,
/// who works with it, and what they did. Every value of every enum column has a row, and every long text column
/// a text of more than 255 characters.
async fn fill(sealed: Sealed) -> laravel::Result<Installed> {
    let mut installed = Installed {
        sealed,
        users: [0; 3],
        conversation: "6f1c7a52-3d1e-4b8a-9f2e-0c4d5e6f7a8b",
        deletion: 0,
        bulk_deletion: 0,
        history: Vec::new(),
        secrets: Vec::new(),
        synced_link: 0,
        named_link: 0,
        account_link: 0,
        own_link: 0,
        orphan_link: 0,
        server: 0,
        account: 0,
        scopes: Vec::new(),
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
            two_factor_recovery_codes: recovery_hashes(),
            two_factor_used_step: 59_012_345,
        })
        .await?;
    installed
        .secrets
        .push(("users", users[0], "two_factor_secret", "JBSWY3DPEHPK3PXP".to_owned()));

    db::table("sessions")
        .insert(values! {
            id: "pX3kq9Wv2LmN8rT5yB7cD1fG4hJ6", user_id: users[0], ip_address: "192.0.2.50",
            user_agent: "Mozilla/5.0 (X11; Linux x86_64)", last_activity: at("2026-12-25T10:00:00Z"),
            payload: format!("eyJfdG9rZW4iOiJhYmMiLCJ1cmwiOiIvIn0={}", "QUJDREVGR0hJSktMTU5PUA==".repeat(12)),
        })
        .await?;
    db::table("cache")
        .insert(values! {
            key: "layer8:topology", expiration: at("2026-12-25T11:00:00Z"),
            value: format!("{{\"nodes\":[{}]}}", ["{\"id\":\"compute_node:1\",\"label\":\"vps-1\"}"; 8].join(",")),
        })
        .await?;
    db::table("cache_locks")
        .insert(values! { key: "layer8:sync", owner: "worker-1", expiration: at("2026-12-25T11:00:00Z") })
        .await?;
    add(
        "jobs",
        values! {
            queue: "default", attempts: 0, available_at: at("2026-12-25T10:00:00Z"),
            created_at: at("2026-12-25T10:00:00Z"),
            payload: format!("{{\"job\":\"check_monitors\",\"data\":{{\"monitors\":[{}]}}}}", vec!["1"; 150].join(",")),
        },
    )
    .await?;
    add(
        "failed_jobs",
        values! {
            job_id: "0b6f6c3e-7d2a-4c1b-9e8f-1a2b3c4d5e6f", connection: "database", queue: "default",
            payload: format!("{{\"job\":\"sync_accounts\",\"data\":{{\"accounts\":[{}]}}}}", vec!["2"; 150].join(",")),
            error: long("timed out after 120 seconds while reading the zones of example.com."),
            failed_at: at("2026-12-24T03:00:00Z"),
        },
    )
    .await?;
    db::table("job_batches")
        .insert(values! {
            id: "9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d", name: "sync", total_jobs: 2, pending_jobs: 0, failed_jobs: 0,
            options: format!("{{\"then\":[{}]}}", vec!["\"notify_admins\""; 20].join(",")),
            created_at: at("2026-12-24T03:00:00Z"), finished_at: at("2026-12-24T03:01:00Z"),
        })
        .await?;
    db::table("job_batch_jobs")
        .insert(values! {
            batch_id: "9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d", job_id: "0b6f6c3e-7d2a-4c1b-9e8f-1a2b3c4d5e6f",
            status: "failed",
        })
        .await?;

    let environments = items("environments", 4, |n| {
        let name = ["production", "staging", "development", "testing"][n];
        values! { slug: name, name: name, class: pick(&["prod", "nonprod"], n) }
    })
    .await?;
    let teams = items("teams", 4, |n| {
        let name = ["Tim Infra", "Tim Aplikasi", "Tim Data", "Tim Arsip"][n];
        values! { slug: slugged(name), name: name }
    })
    .await?;
    let people = items("people", 4, |n| {
        let name = ["Budi Santoso", "Ani Wijaya", "Citra Lestari", "Dodi Pratama"][n];
        values! { slug: slugged(name), name: name, tags: "noc", active: n != 3 }
    })
    .await?;
    let providers = items("provider_accounts", 4, |n| {
        let (name, category, kind) = [
            ("Cloudflare Toko", "dns", "cloudflare"),
            ("Hetzner Kantor", "hosting", "hetzner"),
            ("Niagahoster", "hosting", "niagahoster"),
            ("Biznet", "isp", "biznet"),
        ][n];
        values! {
            slug: slugged(name), name: name, category: category, kind: kind, account_label: "toko@example.com",
            manage_url: format!("https://portal.example.net/{kind}?{}", "bagian=layanan&".repeat(20 * (n % 2))),
            access_how: long("Masuk lewat portal dengan akun bersama, kodenya dikirim ke ponsel NOC."),
        }
    })
    .await?;
    let clients = items("clients", 4, |n| {
        let (name, contact) = [
            ("Toko Maju", "Budi"),
            ("Klinik Sehat", "Ani"),
            ("Sekolah Cerdas", "Citra"),
            ("Koperasi Makmur", "Dodi"),
        ][n];
        values! { slug: slugged(name), name: name, contact_pic: contact }
    })
    .await?;
    let projects = items("projects", 4, |n| {
        let name = ["Toko Online", "Rekam Medis", "Portal Siswa", "Simpan Pinjam"][n];
        values! { slug: slugged(name), client_id: clients[n], name: name }
    })
    .await?;
    let subscriptions = items("subscriptions", 13, |n| {
        let kind = allowed("subscriptions", "service_kind")[n];
        let cycle = pick(allowed("subscriptions", "billing_cycle"), n);
        let row = values! {
            slug: format!("langganan-{}", slugged(kind)), provider_id: providers[n % 4], service_kind: kind,
            plan_name: if n == 0 { "Pro".to_owned() } else { format!("Paket {kind}") }, billing_cycle: cycle,
            starts_on: on("2026-01-01"), price: Decimal::from(375_000), expires_on: on("2027-01-01"), auto_renew: true,
            renewal_url: format!("https://billing.example.net/renew?{}", "item=langganan&".repeat(20 * (n % 2))),
        };
        let row = match cycle {
            "monthly" => row.set("cycle_months", 1),
            "quarterly" => row.set("cycle_months", 3),
            "yearly" => row.set("cycle_months", 12),
            "multi_year" => row.set("cycle_months", 24),
            _ => row,
        };
        if n == 0 {
            row.set("notes", "Bayar pakai kartu kantor")
        } else {
            row
        }
    })
    .await?;
    let networks = items("networks", 4, |n| {
        let (name, cidr, gateway, vlan) = [
            ("LAN Kantor", "10.0.0.0/24", "10.0.0.1", "10"),
            ("DMZ", "10.0.1.0/24", "10.0.1.1", "20"),
            ("VPN", "10.8.0.0/24", "10.8.0.1", "30"),
            ("Gudang", "192.168.10.0/24", "192.168.10.1", "40"),
        ][n];
        values! { slug: slugged(name), name: name, cidr: cidr, gateway: gateway, vlan: vlan }
    })
    .await?;
    let ips = items("ips", 4, |n| {
        let address = format!("10.0.0.{}", 5 + n);
        values! {
            slug: address.replace('.', "-"), address: address, network_id: networks[0],
            exposure: pick(&["internal", "partner"], n),
        }
    })
    .await?;
    let private = ips[0];
    let public = add(
        "ips",
        values! { slug: "203-0-113-10", address: "203.0.113.10", exposure: "public" },
    )
    .await?;
    let loose = add(
        "ips",
        values! { slug: "192-168-5-20", address: "192.168.5.20", exposure: "internal" },
    )
    .await?;
    installed.scopes.extend(ips.iter().map(|&ip| (ip, networks[0], 0)));
    installed.scopes.extend([(public, 0, 0), (loose, 0, clients[1])]);
    let servers = items("compute_nodes", 5, |n| {
        let name = format!("vps-{}", n + 1);
        values! {
            slug: name.as_str(), name: name.as_str(), category: pick(allowed("compute_nodes", "category"), n),
            host_type: pick(allowed("compute_nodes", "host_type"), n),
            ownership: pick(allowed("compute_nodes", "ownership"), n), environment_id: environments[0],
            provider_id: providers[0],
            provider_ref: format!("srv-{}", 123 + n), location: "Jakarta",
            attributes: json!({ "cpus": 2, "memory_mb": 2048 }),
        }
    })
    .await?;
    let server = servers[0];
    installed.server = server;
    let apps = items("apps", 4, |n| {
        let (name, framework) = [
            ("toko", "laravel"),
            ("rekam-medis", "django"),
            ("portal-siswa", "nextjs"),
            ("kasir", "go"),
        ][n];
        values! { slug: name, service_name: name, framework_kind: framework, tier: [1, 2, 3, 4][n] }
    })
    .await?;
    let deployments = items("deployments", 4, |n| {
        let app = ["toko", "rekam-medis", "portal-siswa", "kasir"][n];
        values! {
            slug: format!("{app}-production"), app_id: apps[n], environment_id: environments[0],
            location: format!("/srv/{app}"),
        }
    })
    .await?;
    let workloads = items("workloads", 4, |n| {
        let slug = ["toko-web", "rekam-medis-worker", "portal-siswa-web", "kasir-scheduler"][n];
        let row = values! {
            slug: slug, deployment_id: deployments[n], role: pick(&["web", "worker", "web", "scheduler"], n),
            runtime_kind: pick(&["php-fpm", "gunicorn", "node", "go"], n), listen_port: [8080, 8081, 8082, 8083][n],
        };
        if n == 0 {
            row.set("min_instances", 1).set("max_instances", 3)
        } else {
            row
        }
    })
    .await?;
    let workload = workloads[0];
    let domains = items("domains", 4, |n| {
        let name = ["example.com", "example.net", "example.org", "contoh.example"][n];
        let nameservers: Vec<String> = (1..=if n == 3 { 40 } else { 2 })
            .map(|number| format!("ns{number}.example.net"))
            .collect();
        values! { slug: slugged(name), name: name, nameservers: nameservers.join(", ") }
    })
    .await?;
    let domain = domains[0];
    let subdomains = items("subdomains", 4, |n| {
        let hostname = [
            "www.example.com",
            "api.example.com",
            "mail.example.com",
            "shop.example.com",
        ][n];
        values! { slug: slugged(hostname), hostname: hostname, domain_id: domain }
    })
    .await?;
    let subdomain = subdomains[0];
    items("dns_records", 4, |n| {
        let (name, record_type, target) = [
            ("www.example.com", "A", "203.0.113.10"),
            ("api.example.com", "CNAME", "www.example.com"),
            ("mail.example.com", "MX", "10 mx.example.net"),
            ("shop.example.com", "TXT", "v=spf1 -all"),
        ][n];
        values! {
            slug: format!("{}-{}", slugged(name), record_type.to_lowercase()),
            subdomain_id: subdomains[n], record_type: record_type, target: target, proxied: n == 0,
        }
    })
    .await?;
    let hops = items("hops", 4, |n| {
        let name = ["nginx", "haproxy", "traefik", "caddy"][n];
        values! {
            slug: format!("{name}-vps-1"), name: name, category: pick(allowed("hops", "category"), n), kind: name,
            tls_mode: pick(allowed("hops", "tls_mode"), n),
        }
    })
    .await?;
    let hop = hops[0];
    let listeners = items("hop_listeners", 4, |n| {
        let port = [443, 80, 8443, 5432][n];
        let name = ["nginx", "haproxy", "traefik", "caddy"][n];
        values! { slug: format!("{name}-vps-1-{port}"), hop_id: hops[n], ip_id: public, port: port }
    })
    .await?;
    items("hop_rules", 4, |n| {
        let host = [
            "www.example.com",
            "api.example.com",
            "mail.example.com",
            "shop.example.com",
        ][n];
        values! {
            slug: slugged(host), listener_id: listeners[n], match_host: host, target_workload_id: workloads[n],
            target_port: [8080, 8081, 8082, 8083][n],
        }
    })
    .await?;
    items("certificates", 4, |n| {
        let hostnames: Vec<String> = if n == 3 {
            (1..=30).map(|number| format!("app{number}.example.com")).collect()
        } else {
            vec![["www.example.com", "api.example.com", "mail.example.com"][n].to_owned()]
        };
        values! {
            slug: format!("sertifikat-{}", n + 1), listener_id: listeners[n], hostnames: hostnames.join(", "),
            issuer: "Let's Encrypt", auto_renew: true,
        }
    })
    .await?;
    let stores = items("data_stores", 4, |n| {
        let (name, kind) = [
            ("postgres", "postgres"),
            ("mysql", "mysql"),
            ("postgres-replica", "postgres"),
            ("redis", "redis"),
        ][n];
        let row = values! { slug: format!("{name}-vps-1"), name: name, kind: kind };
        if n == 0 {
            row.set("backup_schedule", "daily")
                .set("last_restore_test", on("2026-12-01"))
        } else {
            row
        }
    })
    .await?;
    let store = stores[0];
    let resources = items("data_resources", 4, |n| {
        let (name, kind) = [
            ("toko", "database"),
            ("kasir", "database"),
            ("toko", "database"),
            ("sesi", "cache"),
        ][n];
        values! { slug: format!("{name}-{}", n + 1), store_id: stores[n], name: name, kind: kind }
    })
    .await?;
    let services = items("external_services", 4, |n| {
        let (name, kind) = [
            ("Midtrans", "payment"),
            ("Xendit", "payment"),
            ("Mailgun", "email"),
            ("Sentry", "monitoring"),
        ][n];
        values! { slug: slugged(name), name: name, kind: kind }
    })
    .await?;
    let policies = items("policies", 4, |n| {
        let (name, category) = [
            ("Backup harian", "backup"),
            ("Akses SSH", "access"),
            ("Rotasi kunci", "security"),
            ("Retensi log", "logging"),
        ][n];
        values! { slug: slugged(name), name: name, category: category }
    })
    .await?;
    for (item, _) in ITEMS {
        add(
            "policy_attachments",
            values! { policy_id: policies[0], target_type: item, target_id: 1 },
        )
        .await?;
    }

    // A sync made the first link, and the history of where it starts still says which one. The second and third
    // name their sync, the fourth names an account that was removed since, and a person made the last one...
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
            ("subscription", subscriptions[0]),
            ("compute_node", server),
            "Cloudflare Toko",
        ),
        (
            &mut installed.orphan_link,
            "runs_on",
            ("data_store", stores[1]),
            ("compute_node", server),
            "Akun Lama",
        ),
        (
            &mut installed.own_link,
            "belongs_to_project",
            ("ip", private),
            ("project", projects[0]),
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
            rel_type: "registered_at", from_type: "domain", from_id: domain, to_type: "provider", to_id: providers[0],
            fields: json!({ "dns_url": "https://dash.cloudflare.com" }),
        },
    )
    .await?;
    let project_of = [
        ("subdomain", subdomain),
        ("dns_record", 1),
        ("network", networks[0]),
        ("hop_listener", listeners[0]),
        ("hop_rule", 1),
        ("certificate", 1),
        ("app", apps[0]),
        ("data_resource", resources[0]),
        ("external_service", services[0]),
        ("policy", policies[0]),
        ("provider", providers[0]),
    ]
    .map(|(item, id)| ("belongs_to_project", (item, id), ("project", projects[0]), "active"));
    for (rel_type, (from_type, from_id), (to_type, to_id), lifecycle) in [
        ("runs_on", ("data_store", store), ("compute_node", server), "active"),
        (
            "runs_on",
            ("compute_node", servers[1]),
            ("compute_node", server),
            "active",
        ),
        (
            "replica_of",
            ("data_store", stores[2]),
            ("data_store", store),
            "planned",
        ),
        (
            "binds_to",
            ("workload", workload),
            ("data_resource", resources[0]),
            "active",
        ),
        (
            "depends_on",
            ("deployment", deployments[0]),
            ("deployment", deployments[1]),
            "active",
        ),
        (
            "depends_on",
            ("deployment", deployments[0]),
            ("external_service", services[0]),
            "active",
        ),
        (
            "assigned_to",
            ("deployment", deployments[0]),
            ("person", people[0]),
            "deprecated",
        ),
        ("owned_by", ("deployment", deployments[0]), ("team", teams[0]), "active"),
        (
            "dns_hosted_at",
            ("domain", domain),
            ("provider", providers[0]),
            "active",
        ),
        ("hosted_at", ("domain", domain), ("provider", providers[1]), "active"),
        (
            "mail_at",
            ("domain", domain),
            ("provider", providers[0]),
            "decommissioned",
        ),
        (
            "covers",
            ("subscription", subscriptions[0]),
            ("domain", domain),
            "active",
        ),
        (
            "covers",
            ("subscription", subscriptions[0]),
            ("network", networks[0]),
            "active",
        ),
        (
            "covers",
            ("subscription", subscriptions[0]),
            ("certificate", 1),
            "active",
        ),
        ("belongs_to_project", ("ip", loose), ("project", projects[1]), "active"),
    ]
    .into_iter()
    .chain(project_of)
    {
        add(
            "relations",
            values! {
                rel_type: rel_type, from_type: from_type, from_id: from_id, to_type: to_type, to_id: to_id,
                lifecycle: lifecycle,
            },
        )
        .await?;
    }
    add(
        "field_meta",
        values! {
            entity_type: "compute_node", entity_id: server, field_group: "general", field_name: "location",
            state: "filled", source: "Budi Santoso", last_verified: on("2026-12-22"),
        },
    )
    .await?;
    for (n, (item, _)) in ITEMS.iter().enumerate() {
        add(
            "field_meta",
            values! {
                entity_type: *item, entity_id: 1, field_group: "general", field_name: "notes",
                state: pick(allowed("field_meta", "state"), n), source: "Budi Santoso",
            },
        )
        .await?;
    }

    let team_of = |id: u64, slug: &str, name: &str| {
        json!(["team", {
            "id": id, "slug": slug, "name": name, "lifecycle": "active", "tags": "", "notes": "", "attributes": {},
        }])
    };
    let snapshot = |entities: Vec<Value>| {
        json!({
            "entities": entities, "relations": [], "field_meta": [], "policy_attachments": [], "detached": [],
        })
    };
    for (entity_type, entity_id, action, summary, changed_by, changed_at) in [
        (
            "compute_node",
            server,
            "create",
            "vps-1 ditambahkan.",
            "Rina Admin",
            "2026-12-23T10:00:00Z",
        ),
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
            apps[0],
            "apply_template",
            "toko dibuat dari template Web di belakang proxy.",
            "Rina Admin",
            "2026-12-24T09:30:00Z",
        ),
        (
            "team",
            teams[0],
            "restore",
            "Tim Infra dipulihkan.",
            "Rina Admin",
            "2026-12-24T10:30:00Z",
        ),
        (
            "workload",
            999,
            "create",
            "antrean ditambahkan dari vps-lama.",
            "",
            "2026-12-20T07:00:00Z",
        ),
        (
            "workload",
            999,
            "delete",
            "antrean ikut terhapus bersama vps-lama.",
            "Rina Admin",
            "2026-12-22T07:00:00Z",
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
    for (item, table) in ITEMS {
        let slug: Option<String> = db::table(table).filter(col("id").eq(1)).value("slug").await?;
        let id = add(
            "change_history",
            values! {
                entity_type: item, entity_id: 1, action: "update", changed_by: "Dedi Editor",
                summary: format!("Perubahan {} disimpan.", slug.unwrap_or_default()),
                changed_at: by_default("2026-12-24T12:00:00Z")?,
            },
        )
        .await?;
        installed.history.push((id, "2026-12-24T12:00:00Z"));
    }
    let gone_server = json!(["compute_node", {
        "id": 998, "slug": "vps-lama", "name": "vps-lama", "category": "host", "kind": "",
        "environment_id": environments[0],
        "host_type": "vps", "provider_id": providers[1], "provider_ref": null, "location": "Jakarta", "site": null,
        "ownership": "paid", "lifecycle": "decommissioned", "tags": "", "notes": "", "attributes": {},
    }]);
    let gone_workload = json!(["workload", {
        "id": 999, "slug": "antrean", "deployment_id": deployments[0], "role": "worker", "runtime_category": "",
        "runtime_kind": "", "listen_address": null, "listen_port": null, "socket": null, "instance_count": null,
        "min_instances": null, "max_instances": null, "lifecycle": "active", "tags": "", "notes": "", "attributes": {},
    }]);
    for (id, entity_type, entity_id, summary, changed_at, entities, restored_at) in [
        (
            &mut installed.deletion,
            "team",
            1000,
            "Tim Lama dihapus.".to_owned(),
            "2026-12-24T10:00:00Z",
            vec![team_of(1000, "tim-lama", "Tim Lama")],
            None,
        ),
        (
            &mut 0,
            "team",
            teams[0],
            "Tim Infra dihapus.".to_owned(),
            "2026-12-24T10:20:00Z",
            vec![team_of(teams[0], "tim-infra", "Tim Infra")],
            Some("2026-12-24T10:30:00Z"),
        ),
        (
            &mut 0,
            "compute_node",
            998,
            "vps-lama dihapus.".to_owned(),
            "2026-12-22T07:00:00Z",
            vec![gone_server, gone_workload],
            None,
        ),
    ] {
        let row = values! {
            entity_type: entity_type, entity_id: entity_id, action: "delete", summary: summary,
            changed_by: "Rina Admin", changed_at: by_default(changed_at)?, snapshot: snapshot(entities),
        };
        let row = match restored_at {
            Some(restored_at) => row.set("restored_at", at(restored_at)),
            None => row,
        };
        *id = add("change_history", row).await?;
        installed.history.push((*id, changed_at));
    }

    // Twelve teams deleted at once leave no single item in the history, a summary longer than 255 characters,
    // and the link, the field note and the policy that went with them...
    let names: Vec<String> = (1..=12)
        .map(|number| format!("Tim Operasional Gudang Wilayah {number}"))
        .collect();
    installed.bulk_deletion = add(
        "change_history",
        values! {
            entity_type: "team", action: "delete", changed_by: "Rina Admin",
            summary: format!("12 item dihapus: {}.", names.join(", ")),
            changed_at: by_default("2026-12-24T11:00:00Z")?,
            snapshot: json!({
                "entities": names
                    .iter()
                    .zip(1001_u64..)
                    .map(|(name, id)| team_of(id, &slugged(name), name))
                    .collect::<Vec<_>>(),
                "relations": [{
                    "id": 900, "rel_type": "owned_by", "from_type": "deployment", "from_id": deployments[1],
                    "to_type": "team", "to_id": 1001, "fields": {}, "source": "", "last_verified": "2026-12-24",
                    "lifecycle": "active",
                }],
                "field_meta": [{
                    "id": 900, "entity_type": "team", "entity_id": 1001, "field_group": "general", "field_name": "name",
                    "state": "filled", "source": "Rina Admin", "last_verified": "2026-12-22",
                }],
                "policy_attachments": [
                    { "id": 900, "policy_id": policies[0], "target_type": "team", "target_id": 1002 },
                ],
                "detached": [],
            }),
        },
    )
    .await?;
    installed
        .history
        .push((installed.bulk_deletion, "2026-12-24T11:00:00Z"));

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
    let long_token = format!(
        "eyJhbGciOiJSUzI1NiJ9.{}.c2lnbmF0dXJl",
        "eyJzdWIiOiJsYXllcjgifQ".repeat(16)
    );
    for (n, source) in SOURCES
        .iter()
        .filter(|source| !["cloudflare", "proxmox"].contains(source))
        .enumerate()
    {
        let token = if *source == "kubernetes" {
            long_token.as_str()
        } else {
            "token-rahasia"
        };
        let row = values! { source: *source, name: format!("Akun {source}"), synced_at: at("2026-12-25T02:00:00Z") };
        let row = match FAILURES.get(n) {
            Some(failure) => row.set("failure", *failure),
            None => row,
        };
        installed.secret("linked_accounts", "token", token, row).await?;
    }
    add(
        "ignored_differences",
        values! { key: "cloudflare:example.com:mail.example.com" },
    )
    .await?;
    installed
        .secret(
            "ssh_keys",
            "private_key",
            &format!(
                "-----BEGIN OPENSSH PRIVATE KEY-----\n{}\n-----END OPENSSH PRIVATE KEY-----\n",
                "b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW\n".repeat(5)
            ),
            values! { name: "layer8", public_key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI layer8" },
        )
        .await?;
    for (n, compute_node_id) in servers.iter().enumerate() {
        let row = values! {
            compute_node_id: *compute_node_id, host: format!("203.0.113.{}", 10 + n), port: 22, username: "root",
            read_at: at("2026-12-25T02:00:00Z"),
            host_key: format!("ssh-rsa {}", "AAAAB3NzaC1yc2EAAAADAQABAAABgQC7".repeat(if n == 0 { 1 } else { 12 })),
            specs: json!({
                "cpus": 2, "memory": 2_147_483_648_u64, "system": "Ubuntu 24.04", "addresses": ["203.0.113.10"],
                "disks": [{ "mount": "/", "size": 42_949_672_960_u64, "used": 10_737_418_240_u64 }],
            }),
            discovery: json!({ "scanned": true }),
        };
        let row = match n.checked_sub(1).and_then(|failure| FAILURES.get(failure)) {
            Some(failure) => row.set("failure", *failure),
            None => row,
        };
        add("server_connections", row).await?;
    }
    let rclone = format!(
        "[layer8]\ntype = drive\nscope = drive.file\n\
        token = {{\"access_token\":\"{}\",\"expiry\":\"2026-12-25T11:00:00Z\"}}\n",
        "ya29.a0AfB_byC".repeat(20)
    );
    let destination = installed
        .secret(
            "backup_destinations",
            "config",
            &rclone,
            values! { name: "Drive kantor", kind: "drive", folder: "layer8", checked_at: at("2026-12-25T01:00:00Z") },
        )
        .await?;
    for kind in ["s3", "sftp", "ftp", "other"] {
        let row = values! {
            name: format!("Penyimpanan {kind}"), kind: kind, settings: json!({ "host": "files.example.com" }),
            folder: format!("cadangan/{}", "arsip-bulanan/".repeat(20)),
            failure: long("connection refused by files.example.com."), checked_at: at("2026-12-25T01:00:00Z"),
        };
        installed
            .secret(
                "backup_destinations",
                "config",
                &format!("[layer8]\ntype = {kind}\nhost = files.example.com\n"),
                row,
            )
            .await?;
    }
    let plan = add(
        "backup_plans",
        values! {
            data_store_id: store, compute_node_id: server, backup_destination_id: destination, engine: "postgres",
            container: "postgres", frequency: "daily", hour: 2, timezone: "Asia/Jakarta", keep_days: 14,
        },
    )
    .await?;
    for (data_store_id, engine, frequency) in [(stores[1], "mysql", "hourly"), (stores[2], "postgres", "weekly")] {
        add(
            "backup_plans",
            values! {
                data_store_id: data_store_id, compute_node_id: server, backup_destination_id: destination,
                engine: engine, container: engine, frequency: frequency, hour: 3, timezone: "Asia/Jakarta",
                keep_days: 7,
            },
        )
        .await?;
    }
    add(
        "backups",
        values! {
            backup_plan_id: plan, backup_destination_id: destination, status: "succeeded",
            files: json!([{ "database": "toko", "path": "vps-1/toko-2026-12-25.sql.gz", "size": 1024 }]),
            started_at: at("2026-12-25T19:00:00Z"), finished_at: at("2026-12-25T19:02:00Z"),
            tested_at: at("2026-12-25T19:05:00Z"), test_failure: long("the restored database has no table orders."),
        },
    )
    .await?;
    add(
        "backups",
        values! {
            backup_plan_id: plan, backup_destination_id: destination, status: "failed",
            failure: long("pg_dump: error: connection to server failed."), started_at: at("2026-12-24T19:00:00Z"),
            finished_at: at("2026-12-24T19:01:00Z"),
        },
    )
    .await?;
    add(
        "backups",
        values! {
            backup_plan_id: plan, backup_destination_id: destination, status: "running",
            started_at: at("2026-12-26T19:00:00Z"),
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
        "monitors",
        values! {
            compute_node_id: server, name: "vps-1", status: "down", failing_since: at("2026-12-25T09:00:00Z"),
            address: format!("https://vps-1.example.com/health?{}", "cek=lengkap&".repeat(30)),
            failure: long("timed out after 10 seconds."), checked_at: at("2026-12-25T10:00:00Z"),
        },
    )
    .await?;
    add(
        "monitors",
        values! { data_store_id: store, name: "postgres", address: "tcp://10.0.0.5:5432", status: "pending" },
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
            monitor_id: monitor, reason: long("timeout"), started_at: at("2026-12-24T04:50:00Z"),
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
                down_message: long("🔴 {nama} mati."), up_message: long("🟢 {nama} hidup lagi."),
                certificate_message: long("🔒 Sertifikat {nama} habis."), problem_message: long("🟠 {nama}: {alasan}"),
                sent_at: at("2026-12-24T05:00:00Z"), failure: long("Forbidden: bot was kicked from the group chat."),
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
    installed
        .secret(
            "ai_connections",
            "api_key",
            "gemini-rahasia",
            values! { name: "Gemini", provider: "gemini", model: "gemini-2.5-flash" },
        )
        .await?;
    add(
        "ai_connections",
        values! { name: "Lokal", provider: "openai_compatible", base_url: "http://10.0.0.9:11434/v1", model: "llama3" },
    )
    .await?;
    let evaluation = add(
        "evaluations",
        values! {
            ai_connection_id: ai, model: "claude-sonnet-5-6", status: "succeeded",
            summary: long("Satu server tanpa backup."),
            input_tokens: 12_000, output_tokens: 800, started_at: at("2026-12-22T01:00:00Z"),
            finished_at: at("2026-12-22T01:02:00Z"),
        },
    )
    .await?;
    add(
        "evaluations",
        values! {
            ai_connection_id: ai, model: "claude-sonnet-5-6", status: "failed", failure: long("overloaded_error"),
            started_at: at("2026-12-21T01:00:00Z"), finished_at: at("2026-12-21T01:00:30Z"),
        },
    )
    .await?;
    add(
        "evaluations",
        values! {
            ai_connection_id: ai, model: "claude-sonnet-5-6", status: "running", started_at: at("2026-12-26T01:00:00Z"),
        },
    )
    .await?;
    for n in 0..4 {
        add(
            "findings",
            values! {
                evaluation_id: evaluation, category: allowed("findings", "category")[n],
                severity: pick(allowed("findings", "severity"), n),
                title: format!("Temuan {}", n + 1), explanation: long("vps-1 belum punya lokasi."),
                entities: json!([{ "entity_type": "compute_node", "id": server }]),
            },
        )
        .await?;
    }
    db::table("agent_conversations")
        .insert(values! {
            id: installed.conversation, participant_type: User::META.morph, participant_id: users[0].to_string(),
            title: "Server mana yang menjalankan toko?", created_at: at("2026-12-25T04:00:00Z"),
            updated_at: at("2026-12-25T04:01:00Z"),
        })
        .await?;
    for (role, message) in [
        ("user", Message::user("Server mana yang menjalankan toko?")),
        ("assistant", Message::assistant(long("toko berjalan di vps-1."))),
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

/// On SQLite each table's definition holds the values that its enum columns allow, so `OLD_ENUMS` can't miss
/// one there. The other databases run the same migrations.
async fn assert_old_enums_listed() -> laravel::Result<()> {
    let connection = db::default_connection()?;
    if connection.driver() != Driver::Sqlite {
        return Ok(());
    }

    let mut found = BTreeSet::new();
    for row in connection
        .query("select name, sql from sqlite_master where type = 'table'")
        .select()
        .await?
    {
        let (table, definition): (String, String) = (row.try_get(0)?, row.try_get(1)?);
        for check in definition.split("check (`").skip(1) {
            let (column, rest) = check.split_once("` in (").expect("the values of an enum");
            let mut values: Vec<String> = rest
                .split_once("))")
                .expect("the end of the values")
                .0
                .split(", ")
                .map(|value| value.trim_matches('\'').to_owned())
                .collect();
            values.sort();
            found.insert((table.clone(), column.to_owned(), values));
        }
    }
    let listed: BTreeSet<_> = old_enums()
        .into_iter()
        .map(|(table, column, values)| {
            let mut values: Vec<String> = values.into_iter().map(str::to_owned).collect();
            values.sort();
            (table.to_owned(), column.to_owned(), values)
        })
        .collect();
    assert_eq!(listed, found);

    Ok(())
}

/// Each value that an enum column of fbbf5d94 allowed has a row, so a migration that lists the values again
/// can't leave one out.
fn assert_every_value_held(before: &BTreeMap<String, Rows>) {
    for (table, column, values) in old_enums() {
        let held: BTreeSet<&str> = before[table]
            .values()
            .filter_map(|row| row[column].as_deref())
            .collect();
        let never = NEVER_LINKED
            .iter()
            .filter(|(linked, _)| table == "relations" && *linked == column)
            .flat_map(|(_, values)| values.iter());
        let wanted: BTreeSet<&str> = values
            .into_iter()
            .filter(|value| !never.clone().any(|never| never == value))
            .collect();

        let missing: Vec<&&str> = wanted.difference(&held).collect();
        assert!(missing.is_empty(), "give {table}.{column} a row for {missing:?}");
    }
}

fn assert_long_texts_held(before: &BTreeMap<String, Rows>) {
    for (table, column) in long_texts() {
        assert!(
            before[table]
                .values()
                .any(|row| row[column].as_deref().is_some_and(|text| text.chars().count() > 255)),
            "give {table}.{column} a text of more than 255 characters"
        );
    }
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
        (installed.orphan_link, "Akun Lama", (None, None)),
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

async fn assert_scopes_found(installed: &Installed) -> laravel::Result<()> {
    for &(ip, network, client) in &installed.scopes {
        let found: Option<(u64, Option<u64>)> = db::table("ips")
            .select(["network_scope", "client_scope"])
            .filter(col("id").eq(ip))
            .first()
            .await?;
        assert_eq!(found, Some((network, Some(client))), "address #{ip}");
    }

    Ok(())
}

/// Google Drive only ever let fbbf5d94 see the files it made itself.
async fn assert_destinations_narrow() -> laravel::Result<()> {
    let access: Vec<String> = db::table("backup_destinations").pluck("access").await?;
    assert!(access.iter().all(|access| access == "backups_only"), "{access:?}");

    Ok(())
}

/// fbbf5d94 only knew Telegram, so its channels stay Telegram channels with nothing else to read.
async fn assert_channels_on_telegram() -> laravel::Result<()> {
    let kinds: Vec<String> = db::table("notification_channels").pluck("kind").await?;
    assert!(
        !kinds.is_empty() && kinds.iter().all(|kind| kind == "telegram"),
        "{kinds:?}"
    );
    let settings = db::table("notification_channels")
        .filter(col("settings").is_not_null())
        .count()
        .await?;
    assert_eq!(settings, 0);

    Ok(())
}

async fn assert_ended_outages_from_before_leave_no_sending() -> laravel::Result<()> {
    assert!(Outage::query().exists().await?);
    assert_eq!(
        Outage::query()
            .filter(Outage::ended_at.is_not_null() & Outage::is_end_announced.eq(true))
            .count()
            .await?,
        Outage::query().count().await?
    );
    assert_eq!(AlertSending::query().count().await?, 0);

    Ok(())
}

/// The storages, plans, and backups from before stay unencrypted and without a second copy until an admin
/// chooses one.
async fn assert_nothing_encrypted_or_copied() -> laravel::Result<()> {
    for (table, column) in [
        ("backup_destinations", "encryption_key_id"),
        ("backups", "encryption_key_id"),
        ("backup_plans", "copy_destination_id"),
        ("self_backup_plans", "copy_destination_id"),
        ("self_backups", "encryption_key_id"),
    ] {
        let set: Vec<u64> = db::table(table).filter(col(column).is_not_null()).pluck("id").await?;
        assert!(set.is_empty(), "{table}.{column} is set for {set:?}");
    }
    for table in ["backup_keys", "backup_copies"] {
        assert_eq!(db::table(table).count().await?, 0, "{table}");
    }

    Ok(())
}

/// Every plan from before backs up the databases of the engine and the container that it had.
async fn assert_sources_found(before: &BTreeMap<String, Rows>) -> laravel::Result<()> {
    let sources: BTreeMap<u64, Value> = db::table("backup_plans")
        .select(["id", "source"])
        .get::<(u64, Value)>()
        .await?
        .into_iter()
        .collect();

    assert_eq!(sources.len(), before["backup_plans"].len());
    for (id, plan) in &before["backup_plans"] {
        let wanted = json!({ "kind": "database", "engine": plan["engine"], "container": plan["container"] });
        assert_eq!(sources[&id.parse::<u64>()?], wanted, "backup_plans #{id}");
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
        assert_eq!(&crypt::decrypt_string(&stored)?, value, "{table}.{column}");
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

/// What each page answers someone: its status and what it shows. `/api/v1` answers a token of theirs instead of
/// their login, the inventory on one page, and Terraform asks for one item.
async fn answers(
    app: &Application,
    user: &User,
    conversation: &str,
) -> laravel::Result<BTreeMap<String, (StatusCode, String)>> {
    let mut answers = BTreeMap::new();
    for route in app
        .routes()
        .iter()
        .filter(|route| route.methods.iter().any(|method| method == "GET"))
        .filter(|route| !NOT_PAGES.contains(&route.uri.as_str()))
    {
        let mut uri = filled(&route.uri, conversation);
        if uri == "/api/v1/terraform" {
            uri.push_str("?kind=client&id=1");
        }
        if uri == "/api/v1/inventory" {
            uri.push_str("?per_page=1000");
        }
        let response = if uri.starts_with("/api/v1/") {
            let (token, value) = ApiToken::issue(user, "upgrade", None, None).await?;
            let response = app.get(&uri).token(&value).await;
            token.delete().await?;
            response
        } else {
            app.get(&uri).acting_as(user).await
        };
        answers.insert(uri, (response.status(), response.text()));
    }

    Ok(answers)
}

/// Each page answers each role without an error, and refuses the admin none. Each of them still finds what they
/// found at fbbf5d94, where every role saw every item: all of them on Beranda, and every client and server on
/// the pages of their tables, by name. Returns what the pages showed the admin.
async fn assert_pages_answer(
    app: &Application,
    installed: &Installed,
) -> laravel::Result<BTreeMap<String, (StatusCode, String)>> {
    let mut items = 0;
    for (_, table) in ITEMS {
        items += db::table(table).count().await?;
    }
    let seen = [
        ("/", "directory", items, "Toko Maju"),
        ("/", "directory", items, "vps-1"),
        (
            "/clients",
            "items.data",
            db::table("clients").count().await?,
            "Toko Maju",
        ),
        (
            "/compute-nodes",
            "items.data",
            db::table("compute_nodes").count().await?,
            "vps-1",
        ),
    ];
    let mut shown = BTreeMap::new();

    for id in installed.users {
        let user = User::find_or_fail(id).await?;
        let answers = answers(app, &user, installed.conversation).await?;
        for (uri, (status, _)) in &answers {
            let answered = status.is_success() || status.is_redirection();
            assert!(
                !status.is_server_error() && (answered || user.role != Role::Admin),
                "{uri} answered {status} for {:?}",
                user.role
            );
        }

        for (uri, prop, count, name) in seen {
            let listed = listed(app, &user, uri, prop).await;
            assert_eq!(listed.len() as u64, count, "{:?} sees all of {uri}", user.role);
            assert!(
                listed.iter().any(|item| item["label"] == name),
                "{:?} finds {name} on {uri}",
                user.role
            );
        }

        if user.role == Role::Admin {
            shown = answers;
        }
    }

    Ok(shown)
}

/// What a page lists in a prop, from every page of its table.
async fn listed(app: &Application, user: &User, uri: &str, prop: &str) -> Vec<Value> {
    let mut listed = Vec::new();
    let mut page = 1;

    loop {
        let props = app
            .get(format!("{uri}?page={page}&per_page=25"))
            .acting_as(user)
            .await
            .assert_ok()
            .assert_inertia();
        listed.extend(props.prop(prop).and_then(Value::as_array).cloned().unwrap_or_default());
        if page >= props.prop("items.last_page").and_then(Value::as_u64).unwrap_or(1) {
            return listed;
        }
        page += 1;
    }
}

/// The people from before still sign in with their password, and the admin also with a recovery code.
async fn assert_signing_in(app: &Application, installed: &Installed) -> laravel::Result<()> {
    for id in installed.users {
        let user = User::find_or_fail(id).await?;
        let logged_in = app
            .post("/login")
            .json(json!({ "email": user.email, "password": "password" }))
            .await;
        if user.role != Role::Admin {
            logged_in.assert_redirect_to("/").assert_authenticated_as(&user);
            continue;
        }

        logged_in.assert_redirect_to("/two-factor-challenge");
        app.post("/two-factor-challenge")
            .with_cookies_from(&logged_in)
            .json(json!({ "recovery_code": RECOVERY_CODES[0] }))
            .await
            .assert_redirect_to("/")
            .assert_authenticated_as(&user);
    }

    Ok(())
}

#[laravel::test(app = app_of_its_own)]
async fn an_old_installation_upgrades_without_losing_anything(app: Application) -> laravel::Result<()> {
    assert_before_unchanged();
    install_before(&app).await?;
    let installed = fill(Sealed::new().await?).await?;
    assert_old_enums_listed().await?;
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
    assert_every_value_held(&before);
    assert_long_texts_held(&before);

    app.command("migrate --force").await.assert_successful();
    let migrated = everything().await?;
    assert_kept(&before, &migrated);
    assert_makers_found(&installed).await?;
    assert_scopes_found(&installed).await?;
    assert_destinations_narrow().await?;
    assert_channels_on_telegram().await?;
    assert_ended_outages_from_before_leave_no_sending().await?;
    assert_nothing_encrypted_or_copied().await?;
    assert_sources_found(&before).await?;
    assert_secrets_open(&installed).await?;
    assert_history_times(&installed).await?;
    let shown = assert_pages_answer(&app, &installed).await?;
    assert_signing_in(&app, &installed).await?;

    // As after a run that stopped halfway, where the table `migrations` lost what ran...
    let answered = everything().await?;
    forget(&newer()).await?;
    app.command("migrate --force").await.assert_successful();
    assert_same(&everything().await?, &answered);
    let admin = User::find_or_fail(installed.users[0]).await?;
    assert_eq!(answers(&app, &admin, installed.conversation).await?, shown);

    // A group of migrations can run after newer ones, when its pull request is merged later. Each group, from
    // the last one to the first, runs by itself on the same rows, so the framework has to run the ones with
    // older names too...
    install_before(&app).await?;
    let installed = fill(installed.sealed).await?;
    let newer = newer();
    let mut groups: Vec<&str> = newer.iter().map(|name| &name[..13]).collect();
    groups.dedup();
    let mut waiting = newer.clone();
    for group in groups.into_iter().rev() {
        waiting.retain(|name| !name.starts_with(group));
        pretend_ran(&waiting).await?;
        app.command("migrate --force").await.assert_successful();
        forget(&waiting).await?;
    }
    let ran: Vec<String> = db::table("migrations").pluck("migration").await?;
    assert!(newer.iter().all(|name| ran.contains(name)), "{ran:?}");
    assert_same(&everything().await?, &migrated);

    let admin = User::find_or_fail(installed.users[0]).await?;
    for deletion in [installed.deletion, installed.bulk_deletion] {
        app.post(format!("/changes/{deletion}/restoration"))
            .acting_as(&admin)
            .await
            .assert_valid(&[]);
    }
    app.assert_database_has("teams", json!({ "id": 1000, "name": "Tim Lama" }))
        .await;
    app.assert_database_has(
        "teams",
        json!({ "id": 1012, "name": "Tim Operasional Gudang Wilayah 12" }),
    )
    .await;
    app.assert_database_has("relations", json!({ "id": 900, "to_id": 1001 }))
        .await;
    app.assert_database_has("field_meta", json!({ "id": 900, "entity_id": 1001 }))
        .await;
    app.assert_database_has("policy_attachments", json!({ "id": 900, "target_id": 1002 }))
        .await;

    Ok(())
}

fn app_from_before_keys_and_copies() -> Application {
    app::testing::on_own_database("before_keys_and_copies", env!("CARGO_TARGET_TMPDIR"))
}

/// Layer8's own backups came before encryption and second copies. Those that it made then stay where they are,
/// unencrypted, without a copy, and the schedule copies nowhere until an admin chooses a second storage.
#[laravel::test(app = app_from_before_keys_and_copies)]
async fn layer8s_own_backups_from_before_stay_plain_and_uncopied(app: Application) -> laravel::Result<()> {
    let keys_and_copies: Vec<String> = newer()
        .into_iter()
        .filter(|name| ("2026_12_27_110000".."2026_12_27_110003").contains(&name.as_str()))
        .collect();
    assert_eq!(keys_and_copies.len(), 3, "{keys_and_copies:?}");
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
    pretend_ran(&keys_and_copies).await?;
    app.command("migrate --force").await.assert_successful();
    forget(&keys_and_copies).await?;

    let storage = add(
        "backup_destinations",
        values! {
            name: "Drive kantor", kind: "drive", config: crypt::encrypt_string("[layer8]\ntype = drive\n")?,
            folder: "layer8", access: "backups_only", checked_at: at("2026-12-26T01:00:00Z"),
        },
    )
    .await?;
    add(
        "self_backup_plans",
        values! { backup_destination_id: storage, frequency: "daily", hour: 2, timezone: "Asia/Jakarta", keep_days: 14 },
    )
    .await?;
    let backup = add(
        "self_backups",
        values! {
            backup_destination_id: storage, status: "succeeded", path: "layer8/layer8-20261226T190000Z-1a2b3c4d5e6f-k3x9q2.sql.gz",
            size: 2048, key_fingerprint: "1a2b3c4d5e6f", started_at: at("2026-12-26T19:00:00Z"),
            finished_at: at("2026-12-26T19:01:00Z"),
        },
    )
    .await?;

    app.command("migrate --force").await.assert_successful();
    let plans: Vec<(u64, Option<u64>)> = db::table("self_backup_plans")
        .select(["backup_destination_id", "copy_destination_id"])
        .get()
        .await?;
    assert_eq!(plans, [(storage, None)]);
    let backups: Vec<(u64, u64, Option<u64>)> = db::table("self_backups")
        .select(["id", "backup_destination_id", "encryption_key_id"])
        .get()
        .await?;
    assert_eq!(backups, [(backup, storage, None)]);
    assert_nothing_encrypted_or_copied().await?;

    Ok(())
}
