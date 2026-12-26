pub mod files;
pub mod test;

use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::invalid;
use laravel::{lang, task};
use serde_json::{Value, json};

use crate::actions::{rclone_installation, start_backup};
use crate::graph::{Graph, SelfBackupState};
use crate::http::handlers::backup_destinations::authorization;
use crate::http::inventory::toast;
use crate::models::{
    Backup, BackupDestination, BackupPlan, BackupStatus, ComputeNode, DataStore, EntityKey, Role, SelfBackup,
    ServerConnection, SshKey, User,
};
use crate::sources::{FoundStore, find_databases};
use crate::support::{credentials, rclone};

/// How many backups of a plan are listed.
const SHOWN: usize = 30;

/// How many backups of Layer8 itself are listed.
const SELF_SHOWN: u64 = 10;

#[laravel::input]
#[validate(authenticated)]
pub struct BackupInput {
    #[validate(exists(BackupPlan::id), label = "plan")]
    backup_plan_id: u64,
}

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let graph = Graph::load().await?;
    let backups = Backup::query().latest(Backup::started_at).get().await?;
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
                "engine": plan.engine,
                "backup_destination_id": plan.backup_destination_id,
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
                "backups": own.take(SHOWN).collect::<Vec<_>>(),
            })
        })
        .collect();
    let destinations = BackupDestination::query()
        .order_by(BackupDestination::name)
        .get()
        .await?;
    let new_host_keys: Vec<u64> = destinations
        .iter()
        .filter(|destination| destination.has_new_host_key())
        .map(|destination| destination.id)
        .collect();
    // Only admins install rclone, and why that failed can name folders of the server...
    let installation = match user.role {
        Role::Admin => rclone_installation().await?,
        Role::Editor | Role::Viewer => None,
    };

    Ok(inertia::render(
        "Backups/Index",
        props! {
            plans,
            destinations,
            new_host_keys,
            "has_servers" => !graph.connections.is_empty(),
            "google_callback" => laravel::url::to(authorization::GOOGLE_CALLBACK),
            "microsoft_callback" => laravel::url::to(authorization::MICROSOFT_CALLBACK),
            "rclone" => inertia::defer(rclone::version),
            "rclone_installation" => installation,
            ssh_key => inertia::optional(SshKey::current),
            found => inertia::optional(found),
            "directory" => graph.directory(),
            "self_backup" => if user.role == Role::Admin { Some(self_backup(&graph).await?) } else { None },
        },
    ))
}

/// The backups of Layer8 itself, which only admins see, like the storages that keep them.
async fn self_backup(graph: &Graph) -> laravel::Result<Value> {
    let backups = SelfBackup::query()
        .latest(SelfBackup::started_at)
        .limit(SELF_SHOWN)
        .get()
        .await?;
    let state = SelfBackupState::load().await?;
    let is_overdue = state.is_overdue(graph);
    let is_running = backups.first().is_some_and(SelfBackup::is_running);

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
    let graph = Graph::load().await?;
    let private_key = SshKey::current().await?.decrypted()?;
    let connections: Vec<ServerConnection> = ServerConnection::query().get().await?;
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
                plans.any(|plan| plan.compute_node_id == id && plan.place() == store.place)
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
