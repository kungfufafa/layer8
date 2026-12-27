use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::{Schedule, add_paths_plan, add_volume_plan};
use crate::http::handlers::backup_plans::ScheduleInput;
use crate::http::inventory::toast;
use crate::models::{ComputeNode, ServerConnection};
use crate::rules::{LeaveOutPattern, ServerPath, VolumeName};

#[laravel::input]
#[validate(authenticated)]
pub struct FilePlanInput {
    #[validate(exists(ComputeNode::id), label = "server")]
    compute_node_id: u64,
    /// Folders and files by their full paths, or none for a volume.
    #[validate(max_items(20), distinct, each(required, max_length(1024), ServerPath).label("path"))]
    paths: Vec<String>,
    #[validate(max_items(50), each(required, max_length(255), LeaveOutPattern).label("pattern"))]
    leave_out: Vec<String>,
    #[validate(max_length(255), VolumeName)]
    volume: Option<String>,
    schedule: ScheduleInput,
}

/// Starts backing up folders and files of a server, or one of its Docker volumes, with the first backup right
/// away.
pub async fn store(Valid(input): Valid<FilePlanInput>) -> laravel::Result<Redirect> {
    let server = ComputeNode::find_or_fail(input.compute_node_id).await?;
    let is_connected = ServerConnection::query()
        .filter(ServerConnection::compute_node_id.eq(server.id))
        .exists()
        .await?;

    if !is_connected {
        invalid!(compute_node_id => lang::get!(":name isn't connected over SSH.", name = server.name));
    }

    let schedule = Schedule::from(input.schedule);
    let paths: Vec<String> = input.paths.iter().map(|path| one_spelling(path)).collect();
    let known = || lang::get!("These are backed up on :server already.", server = server.name);

    match (input.volume, paths.is_empty()) {
        (Some(_), false) => invalid!(volume => lang::get!("Back up folders or a volume, not both at once.")),
        (None, true) => invalid!(paths => lang::get!("Enter at least one folder or file, or a volume.")),
        (Some(volume), true) => {
            if add_volume_plan(server.id, volume, &schedule).await?.is_none() {
                invalid!(volume => known());
            }
        }
        (None, false) => {
            if let Some(inner) = nested(&paths) {
                invalid!(paths => lang::get!(":path is inside another path of this plan already.", path = inner));
            }

            if add_paths_plan(server.id, paths, input.leave_out, &schedule)
                .await?
                .is_none()
            {
                invalid!(paths => known());
            }
        }
    }

    toast(&lang::get!("The first backup was started."))
}

/// A path with one slash between its parts and none at its end, which names the same folder.
fn one_spelling(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();

    format!("/{}", parts.join("/"))
}

/// A path that another one holds, or names again, which would be in the archive twice.
fn nested(paths: &[String]) -> Option<&str> {
    paths.iter().enumerate().find_map(|(at, inner)| {
        let is_held = paths.iter().enumerate().any(|(other, outer)| {
            let is_inside = inner
                .strip_prefix(outer.as_str())
                .is_some_and(|rest| rest.starts_with('/'));

            other != at && (inner == outer || outer == "/" || is_inside)
        });

        is_held.then_some(inner.as_str())
    })
}
