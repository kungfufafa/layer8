use laravel::lang;
use laravel::model::update;
use laravel::prelude::*;

use crate::actions::{Schedule, add_backup_plan, describe_plan, remove_backup_plan};
use crate::http::inventory::toast;
use crate::models::{BackupDestination, BackupPlan, ComputeNode, DataStore, Engine, Frequency};
use crate::rules::{ElsewhereThan, KnownTimezone};
use crate::sources::Place;

#[laravel::input]
#[validate(authenticated)]
pub struct NewPlansInput {
    #[validate(min_items(1), max_items(100), label = "database")]
    stores: Vec<StoreInput>,
    schedule: ScheduleInput,
}

#[laravel::input]
pub struct StoreInput {
    #[validate(exists(ComputeNode::id), label = "server")]
    compute_node_id: u64,
    engine: Engine,
    #[validate(max_length(255))]
    container: Option<String>,
    /// What the inventory calls this kind of data store.
    #[validate(max_length(100))]
    kind: String,
}

#[laravel::input]
#[validate(authenticated)]
pub struct ScheduleInput {
    #[validate(exists(BackupDestination::id), label = "destination")]
    backup_destination_id: u64,
    #[validate(
        bail,
        exists(BackupDestination::id),
        different(backup_destination_id).message("The second storage has to differ from the first."),
        ElsewhereThan("backup_destination_id"),
        label = "second storage"
    )]
    copy_destination_id: Option<u64>,
    frequency: Frequency,
    #[validate(min_value(0), max_value(23), label = "hour")]
    hour: i8,
    #[validate(max_length(64), KnownTimezone)]
    timezone: String,
    #[validate(min_value(1), max_value(3650), label = "days")]
    keep_days: i64,
    tests_restores: bool,
}

/// Starts backing up what was chosen, with the first backup right away.
pub async fn store(Valid(input): Valid<NewPlansInput>) -> laravel::Result<Redirect> {
    let schedule = Schedule::from(input.schedule);

    for store in input.stores {
        let place = Place {
            engine: store.engine,
            container: store.container,
        };
        add_backup_plan(store.compute_node_id, &place, &store.kind, &schedule).await?;
    }

    toast(&lang::get!("The first backup was started."))
}

pub async fn update(mut backup_plan: BackupPlan, Valid(input): Valid<ScheduleInput>) -> laravel::Result<Redirect> {
    let schedule = Schedule::from(input);

    update!(backup_plan {
        backup_destination_id: schedule.backup_destination_id,
        copy_destination_id: schedule.copy_destination_id,
        frequency: schedule.frequency,
        hour: schedule.hour,
        timezone: schedule.timezone,
        keep_days: schedule.keep_days,
        tests_restores: schedule.tests_restores,
    })
    .await?;
    describe_plan(&backup_plan).await?;
    let store = DataStore::find_or_fail(backup_plan.data_store_id).await?;

    toast(&lang::get!(":name was updated.", name = store.name))
}

pub async fn destroy(backup_plan: BackupPlan) -> laravel::Result<Redirect> {
    let store = remove_backup_plan(backup_plan).await?;

    toast(&lang::get!(":name isn't backed up anymore.", name = store.name))
}

impl From<ScheduleInput> for Schedule {
    fn from(input: ScheduleInput) -> Self {
        Self {
            backup_destination_id: input.backup_destination_id,
            copy_destination_id: input.copy_destination_id,
            frequency: input.frequency,
            hour: input.hour,
            timezone: input.timezone,
            keep_days: input.keep_days,
            tests_restores: input.tests_restores,
        }
    }
}
