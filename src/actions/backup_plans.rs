use laravel::model::{create, update};
use laravel::{db, lang};

use crate::actions::back_up::start_backup;
use crate::models::{
    BackupDestination, BackupPlan, BackupSource, Change, ChangeAction, ComputeNode, DataStore, Engine, Frequency,
};
use crate::sources::Place;

/// When backups are made, and where and how long they're kept.
#[derive(Clone, Debug)]
pub struct Schedule {
    pub backup_destination_id: u64,
    /// Where every backup that succeeded is copied to.
    pub copy_destination_id: Option<u64>,
    pub frequency: Frequency,
    pub hour: i8,
    pub timezone: String,
    pub keep_days: i64,
    pub tests_restores: bool,
}

/// Starts backing up the databases at a place, and adds them to the inventory. Returns `None` when
/// they're already backed up.
pub async fn add_backup_plan(
    compute_node_id: u64,
    place: &Place,
    kind: &str,
    schedule: &Schedule,
) -> laravel::Result<Option<BackupPlan>> {
    let server = ComputeNode::find_or_fail(compute_node_id).await?.name;
    let name = match (&place.container, place.engine) {
        (Some(container), _) => format!("{container} ({server})"),
        (None, Engine::Mysql) if kind == "mariadb" => format!("MariaDB ({server})"),
        (None, engine) => format!("{} ({server})", engine.name()),
    };

    add_plan(
        compute_node_id,
        BackupSource::Database(place.clone()),
        &name,
        kind,
        schedule,
    )
    .await
}

/// Starts backing up folders and files of a server, which the inventory shows as a data store of the server.
/// Returns `None` when they're already backed up.
pub async fn add_paths_plan(
    compute_node_id: u64,
    paths: Vec<String>,
    leave_out: Vec<String>,
    schedule: &Schedule,
) -> laravel::Result<Option<BackupPlan>> {
    let server = ComputeNode::find_or_fail(compute_node_id).await?.name;
    let first = paths.first().map_or("/", String::as_str);
    let name = match paths.len() {
        0 | 1 => format!("{first} ({server})"),
        count => format!("{first} +{} ({server})", count - 1),
    };
    let source = BackupSource::Paths { paths, leave_out };

    add_plan(compute_node_id, source, &name, "files", schedule).await
}

/// Starts backing up a Docker volume of a server. Returns `None` when it's already backed up.
pub async fn add_volume_plan(
    compute_node_id: u64,
    volume: String,
    schedule: &Schedule,
) -> laravel::Result<Option<BackupPlan>> {
    let server = ComputeNode::find_or_fail(compute_node_id).await?.name;
    let name = format!("{volume} ({server})");
    let source = BackupSource::Volume { name: volume };

    add_plan(compute_node_id, source, &name, "docker_volume", schedule).await
}

/// Starts backing up what a source names on a server, with the first backup right away.
async fn add_plan(
    compute_node_id: u64,
    source: BackupSource,
    name: &str,
    kind: &str,
    schedule: &Schedule,
) -> laravel::Result<Option<BackupPlan>> {
    let plan = db::transaction(async |_| {
        let is_known = BackupPlan::query()
            .filter(BackupPlan::compute_node_id.eq(compute_node_id))
            .get()
            .await?
            .iter()
            .any(|plan| plan.source == source);

        if is_known {
            return laravel::Result::Ok(None);
        }

        let store = data_store(compute_node_id, name, kind).await?;
        let plan = create!(BackupPlan {
            data_store_id: store.id,
            compute_node_id,
            backup_destination_id: schedule.backup_destination_id,
            copy_destination_id: schedule.copy_destination_id,
            source: source.clone(),
            frequency: schedule.frequency,
            hour: schedule.hour,
            timezone: &schedule.timezone,
            keep_days: schedule.keep_days,
            tests_restores: schedule.tests_restores,
        })
        .await?;
        describe_plan(&plan).await?;

        Ok(Some(plan))
    })
    .await?;

    if let Some(plan) = &plan {
        start_backup(plan).await?;
    }

    Ok(plan)
}

/// Shows a plan in the inventory, where backups can also be written down by hand.
pub async fn describe_plan(plan: &BackupPlan) -> laravel::Result<()> {
    let destination = BackupDestination::find_or_fail(plan.backup_destination_id).await?;
    let mut store = DataStore::find_or_fail(plan.data_store_id).await?;

    update!(store {
        backup_schedule: plan.schedule(),
        backup_target: destination.name,
    })
    .await
}

/// Stops backing up. What was already kept stays where it is.
pub async fn remove_backup_plan(plan: BackupPlan) -> laravel::Result<DataStore> {
    db::transaction(async |_| {
        let mut store = DataStore::find_or_fail(plan.data_store_id).await?;
        plan.delete().await?;
        update!(store {
            backup_schedule: None,
            backup_target: None
        })
        .await?;

        Ok(store)
    })
    .await
}

/// Finds the data store of a plan, which someone may have written down before, or adds it.
async fn data_store(compute_node_id: u64, name: &str, kind: &str) -> laravel::Result<DataStore> {
    let server = ComputeNode::find_or_fail(compute_node_id).await?.name;
    let planned: Vec<u64> = BackupPlan::query().pluck(BackupPlan::data_store_id).await?;
    let known = DataStore::query()
        .filter(DataStore::name.eq(name))
        .filter(DataStore::kind.eq(kind))
        .filter(DataStore::id.is_not_in(planned))
        .first()
        .await?;

    if let Some(store) = known {
        return Ok(store);
    }

    // Two plans of one path tell themselves apart by the number of the later one...
    let taken: Vec<String> = DataStore::query()
        .filter(DataStore::name.like(format!("{name}%")))
        .pluck(DataStore::name)
        .await?;
    let name = (1..)
        .map(|nth| match nth {
            1 => name.to_owned(),
            nth => format!("{name} #{nth}"),
        })
        .find(|name| !taken.contains(name))
        .unwrap_or_default();

    let store = create!(DataStore { name: &name, kind }).await?;
    let summary = lang::get!(":name was added from :source.", name = &name, source = server);
    Change::record(&store, ChangeAction::Create, summary).await?;

    Ok(store)
}
