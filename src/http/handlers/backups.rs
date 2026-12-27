pub mod files;
pub mod restores;
pub mod test;

use std::collections::BTreeMap;

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::invalid;
use laravel::{lang, task};
use serde_json::{Value, json};

use crate::actions::{rclone_installation, removals, start_backup};
use crate::graph::{Graph, SelfBackupState};
use crate::http::handlers::backup_destinations::authorization;
use crate::http::inventory::toast;
use crate::models::{
    Backup, BackupCopy, BackupDestination, BackupKey, BackupPlan, BackupStatus, Clearance, ComputeNode, DataStore,
    EntityKey, FileRestore, Role, SelfBackup, SshKey,
};
use crate::sources::{FoundStore, find_databases};
use crate::support::{credentials, rclone};

/// How many backups of a plan are listed.
const SHOWN: usize = 30;

/// How many backups of Layer8 itself are listed.
const SELF_SHOWN: u64 = 10;

/// How many restores of a backup of files are listed.
const RESTORES_SHOWN: usize = 5;

#[laravel::input]
#[validate(authenticated)]
pub struct BackupInput {
    #[validate(exists(BackupPlan::id), label = "plan")]
    backup_plan_id: u64,
}

pub async fn index() -> laravel::Result<Page> {
    let graph = Graph::visible().await?;
    let access = Clearance::current()?;
    let mut backups = Backup::query().latest(Backup::started_at).get().await?;
    for backup in &mut backups {
        if !access.may_view_storage(backup.backup_destination_id) {
            backup.hide_failures();
        }
    }
    let copies = copies(&access).await?;
    // Only admins restore, and a restore can name a server that someone else doesn't see...
    let is_admin = access.role == Role::Admin;
    let restores = match is_admin {
        true => FileRestore::query().latest(FileRestore::started_at).get().await?,
        false => Vec::new(),
    };
    let plans: Vec<Value> = graph
        .backup_plans
        .iter()
        .map(|plan| {
            let own = backups.iter().filter(|backup| backup.backup_plan_id == plan.id);
            let store = graph.find::<DataStore>(plan.data_store_id);
            let server = graph.find::<ComputeNode>(plan.compute_node_id);

            json!({
                "id": plan.id,
                "name": store.map(|store| &store.name),
                "kind": store.map(|store| &store.kind),
                "store": store.map(EntityKey::from),
                "server": server.map(|server| &server.name),
                "source": plan.source,
                "backup_destination_id": plan.backup_destination_id,
                "copy_destination_id": plan.copy_destination_id,
                "frequency": plan.frequency,
                "hour": plan.hour,
                "timezone": plan.timezone,
                "keep_days": plan.keep_days,
                "tests_restores": plan.tests_restores,
                "is_overdue": graph.is_overdue(plan),
                "last_succeeded_at": own
                    .clone()
                    .find(|backup| backup.status == BackupStatus::Succeeded)
                    .map(|backup| backup.started_at),
                "backups": own
                    .take(SHOWN)
                    .map(|backup| {
                        let mut shown = with_copy(backup, copies.iter().find(|copy| copy.backup_id == Some(backup.id)));
                        shown["restores"] = restores_of(&graph, &restores, backup.id);
                        shown
                    })
                    .collect::<Vec<_>>(),
            })
        })
        .collect();
    let mut destinations = BackupDestination::query()
        .order_by(BackupDestination::name)
        .get()
        .await?;
    destinations.retain(|destination| access.may_view_storage(destination.id));
    // Only admins accept a server's new key and install rclone, and why that failed can name folders of
    // the server...
    let new_host_keys: Vec<u64> = destinations
        .iter()
        .filter(|destination| is_admin && destination.has_new_host_key())
        .map(|destination| destination.id)
        .collect();
    let installation = match is_admin {
        true => rclone_installation().await?,
        false => None,
    };

    Ok(inertia::render(
        "Backups/Index",
        props! {
            plans,
            destinations,
            new_host_keys,
            "servers" => connected_servers(&graph),
            "google_callback" => laravel::url::to(authorization::GOOGLE_CALLBACK),
            "microsoft_callback" => laravel::url::to(authorization::MICROSOFT_CALLBACK),
            "rclone" => inertia::defer(rclone::version),
            "rclone_installation" => installation,
            ssh_key => inertia::optional(SshKey::current),
            found => inertia::optional(found),
            "directory" => graph.directory(),
            "self_backup" => if is_admin { Some(self_backup(&graph).await?) } else { None },
            "removals" => if is_admin { Some(removals().await?) } else { None },
            "keys" => if is_admin { Some(keys().await?) } else { None },
        },
    ))
}

/// How many keys each storage keeps, the names of the removed storages whose keys are kept, and the
/// fingerprint of each key, which tells which one opens a backup.
async fn keys() -> laravel::Result<Value> {
    let mut counts: BTreeMap<u64, usize> = BTreeMap::new();
    let mut removed: Vec<String> = Vec::new();
    let mut fingerprints: BTreeMap<u64, String> = BTreeMap::new();

    for key in BackupKey::query().get().await? {
        fingerprints.insert(key.id, key.fingerprint);
        match key.storage_name {
            Some(name) if !removed.contains(&name) => removed.push(name),
            Some(_) => {}
            None => *counts.entry(key.backup_destination_id).or_default() += 1,
        }
    }

    Ok(json!({ "counts": counts, "removed": removed, "fingerprints": fingerprints }))
}

/// The copies of backups, with why one failed for whoever may see its storage.
async fn copies(access: &Clearance) -> laravel::Result<Vec<BackupCopy>> {
    let mut copies = BackupCopy::query().get().await?;
    for copy in &mut copies {
        if !access.may_view_storage(copy.backup_destination_id) {
            copy.hide_failure();
        }
    }

    Ok(copies)
}

/// The latest restores of a backup, each with the name of the server that it went to.
fn restores_of(graph: &Graph, restores: &[FileRestore], backup_id: u64) -> Value {
    let restores: Vec<Value> = restores
        .iter()
        .filter(|restore| restore.backup_id == backup_id)
        .take(RESTORES_SHOWN)
        .map(|restore| {
            let mut shown = json!(restore);
            shown["server"] = json!(
                graph
                    .find::<ComputeNode>(restore.compute_node_id)
                    .map(|server| &server.name)
            );
            shown
        })
        .collect();

    json!(restores)
}

/// The servers that Layer8 can reach over SSH, by name, which is where files are backed up from and restored to.
fn connected_servers(graph: &Graph) -> Vec<Value> {
    let mut servers: Vec<Value> = graph
        .connections
        .iter()
        .filter_map(|connection| graph.find::<ComputeNode>(connection.compute_node_id))
        .map(|server| json!({ "id": server.id, "name": server.name }))
        .collect();
    servers.sort_by(|left, right| left["name"].as_str().cmp(&right["name"].as_str()));

    servers
}

fn with_copy(backup: &impl serde::Serialize, copy: Option<&BackupCopy>) -> Value {
    let mut backup = json!(backup);
    backup["copy"] = json!(copy);

    backup
}

/// The backups of Layer8 itself, which only admins see, like the storages that keep them.
async fn self_backup(graph: &Graph) -> laravel::Result<Value> {
    let backups = SelfBackup::query()
        .latest(SelfBackup::started_at)
        .limit(SELF_SHOWN)
        .get()
        .await?;
    let copies = BackupCopy::query()
        .filter(BackupCopy::self_backup_id.is_not_null())
        .get()
        .await?;
    let backups: Vec<Value> = backups
        .iter()
        .map(|backup| {
            with_copy(
                backup,
                copies.iter().find(|copy| copy.self_backup_id == Some(backup.id)),
            )
        })
        .collect();
    let state = SelfBackupState::load().await?;
    let is_overdue = state.is_overdue(graph);
    let is_running = SelfBackup::latest().await?.is_some_and(|backup| backup.is_running());

    Ok(json!({
        "plan": state.plan,
        "backups": backups,
        "is_running": is_running,
        "is_overdue": is_overdue,
        "key_fingerprint": credentials::current_fingerprint()?,
    }))
}

/// Backs up right now, whatever the schedule says.
pub async fn store(Valid(input): Valid<BackupInput>) -> laravel::Result<Redirect> {
    let plan = BackupPlan::find_or_fail(input.backup_plan_id).await?;

    if !start_backup(&plan).await? {
        invalid!(backup_plan_id => lang::get!("This backup is already running."));
    }

    toast(&lang::get!("The backup was started."))
}

/// The databases on every connected server, with whether they're backed up already.
async fn found() -> laravel::Result<Vec<Value>> {
    let graph = Graph::visible().await?;
    let private_key = SshKey::current().await?.decrypted()?;
    let connections = graph.connections.clone();
    let found = task::map(connections, 4, async |connection| -> laravel::Result<_> {
        let found = find_databases(&connection.login(), &private_key).await;

        Ok((connection.compute_node_id, found))
    })
    .await?;

    Ok(found
        .into_iter()
        .map(|(id, found)| {
            let server = graph.find::<ComputeNode>(id).map(|server| &server.name);
            let is_planned = |store: &FoundStore| {
                let mut plans = graph.backup_plans.iter();
                plans.any(|plan| plan.compute_node_id == id && plan.place() == Some(&store.place))
            };

            match found {
                Ok(stores) => {
                    let stores: Vec<Value> = stores
                        .iter()
                        .map(|store| {
                            json!({
                                "engine": store.place.engine,
                                "container": store.place.container,
                                "kind": store.kind(),
                                "version": store.version,
                                "databases": store.databases,
                                "is_planned": is_planned(store),
                            })
                        })
                        .collect();
                    json!({ "compute_node_id": id, "server": server, "stores": stores })
                }
                Err(failure) => json!({ "compute_node_id": id, "server": server, "stores": [], "failure": failure }),
            }
        })
        .collect())
}
