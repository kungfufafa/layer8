use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::graph::{Graph, Windows};
use crate::http::inventory::toast;
use crate::models::{
    Change, ChangeAction, Clearance, Client, ComputeNode, EntityKey, EntityType, FieldChange, LONGEST_WINDOW_DAYS,
    Lifecycle, MaintenanceWindow, Project, Role, User,
};

/// How long a window that ended is still listed.
const ENDED_SHOWN_DAYS: i64 = 7;
/// How far ahead a window may start.
const FURTHEST_START_DAYS: i64 = 366;

#[laravel::input]
#[validate(authenticated)]
pub struct WindowInput {
    #[validate(exists(Client::id), label = "client")]
    client_id: Option<u64>,
    #[validate(exists(Project::id), label = "project")]
    project_id: Option<u64>,
    #[validate(exists(ComputeNode::id), label = "server")]
    compute_node_id: Option<u64>,
    /// Chosen instead of a client, project, or server.
    #[serde(default)]
    everything: bool,
    /// Left out to start now.
    starts_at: Option<Timestamp>,
    ends_at: Option<Timestamp>,
    #[validate(required, max_length(500), label = "reason")]
    reason: String,
    /// Where the person is, to count the days of a window and to tell its times in the history.
    #[validate(timezone)]
    timezone: Option<String>,
}

#[laravel::input]
#[validate(authenticated)]
pub struct ChangedWindowInput {
    /// Only a window that hasn't started may start at another time.
    starts_at: Option<Timestamp>,
    ends_at: Option<Timestamp>,
    #[validate(required, max_length(500), label = "reason")]
    reason: String,
    #[validate(timezone)]
    timezone: Option<String>,
}

#[laravel::query]
pub struct Ending {
    #[validate(timezone)]
    timezone: Option<String>,
}

pub async fn index(Authenticated(me): Authenticated<User>) -> laravel::Result<Page> {
    let graph = Graph::visible().await?;
    let whole = Graph::as_found().await?;
    let access = Clearance::current()?;
    let now = laravel::now().timestamp();
    let windows = Windows::ending_after(now - (ENDED_SHOWN_DAYS * 24).hours()).await?;
    let shown: Vec<Value> = windows
        .iter()
        .filter_map(|window| shown(&graph, &whole, &windows, &access, &me, window))
        .collect();

    Ok(inertia::render(
        "MaintenanceWindows/Index",
        props! {
            "windows" => shown,
            "targets" => targets(&graph, &access),
            "can_mute_everything" => access.role == Role::Admin,
            "longest_days" => LONGEST_WINDOW_DAYS,
            "directory" => graph.directory(),
        },
    ))
}

pub async fn store(
    Authenticated(me): Authenticated<User>,
    Valid(input): Valid<WindowInput>,
) -> laravel::Result<Redirect> {
    let target = target_of(&input)?;
    let graph = Graph::visible().await?;
    ensure_may_mute(&graph, &Clearance::current()?, target)?;
    let (now, zone) = (laravel::now().timestamp(), input.timezone.as_deref());
    let starts_at = input.starts_at.map_or(now, |starts_at| starts_at.max(now));
    let ends_at = check_times(starts_at, input.ends_at, now, zone)?;

    let window = create!(MaintenanceWindow {
        client_id: input.client_id,
        project_id: input.project_id,
        compute_node_id: input.compute_node_id,
        starts_at,
        ends_at,
        reason: input.reason.trim(),
        user_id: me.id,
        created_at: now,
    })
    .await?;
    let name = name_of(target).await?;
    let summary = match starts_at <= now {
        true => lang::get!(
            "A maintenance window for :name started, until :end.",
            name = name,
            end = moment(ends_at, zone)?
        ),
        false => lang::get!(
            "A maintenance window for :name was planned from :start until :end.",
            name = name,
            start = moment(starts_at, zone)?,
            end = moment(ends_at, zone)?
        ),
    };
    let reason = FieldChange::new("reason".to_owned(), Value::Null, json!(window.reason));
    Change::record_window(&window, ChangeAction::Create, summary, vec![reason]).await?;

    toast(&lang::get!("The maintenance window was saved."))
}

/// Moves the end of a window, and the start of one that hasn't started yet. Whoever changes it answers for it
/// from then on.
pub async fn update(
    Authenticated(me): Authenticated<User>,
    mut maintenance_window: MaintenanceWindow,
    Valid(input): Valid<ChangedWindowInput>,
) -> laravel::Result<Redirect> {
    let target = maintenance_window.target();
    ensure_may_mute(&Graph::visible().await?, &Clearance::current()?, target)?;
    let (now, zone) = (laravel::now().timestamp(), input.timezone.as_deref());
    ensure_not_over(&maintenance_window, now)?;
    let has_started = maintenance_window.starts_at <= now;
    let starts_at = match has_started {
        true => maintenance_window.starts_at,
        false => input
            .starts_at
            .map_or(maintenance_window.starts_at, |starts_at| starts_at.max(now)),
    };
    let ends_at = check_times(starts_at, input.ends_at, now, zone)?;
    let reason = input.reason.trim();
    let diff: Vec<FieldChange> = (reason != maintenance_window.reason)
        .then(|| FieldChange::new("reason".to_owned(), json!(maintenance_window.reason), json!(reason)))
        .into_iter()
        .collect();

    update!(maintenance_window {
        starts_at,
        ends_at,
        reason,
        user_id: me.id,
    })
    .await?;
    let name = name_of(target).await?;
    let summary = match has_started {
        true => lang::get!(
            "The maintenance window for :name now ends at :end.",
            name = name,
            end = moment(ends_at, zone)?
        ),
        false => lang::get!(
            "The maintenance window for :name now runs from :start until :end.",
            name = name,
            start = moment(starts_at, zone)?,
            end = moment(ends_at, zone)?
        ),
    };
    Change::record_window(&maintenance_window, ChangeAction::Update, summary, diff).await?;

    toast(&lang::get!("The maintenance window was saved."))
}

/// Ends a window that is open now, which stays listed, and takes back one that hasn't started.
pub async fn destroy(
    mut maintenance_window: MaintenanceWindow,
    Query(ending): Query<Ending>,
) -> laravel::Result<Redirect> {
    let target = maintenance_window.target();
    ensure_may_mute(&Graph::visible().await?, &Clearance::current()?, target)?;
    let now = laravel::now().timestamp();
    ensure_not_over(&maintenance_window, now)?;
    let name = name_of(target).await?;

    if maintenance_window.starts_at <= now {
        update!(maintenance_window { ends_at: now }).await?;
        let summary = lang::get!(
            "The maintenance window for :name was ended early, at :time.",
            name = name,
            time = moment(now, ending.timezone.as_deref())?
        );
        Change::record_window(&maintenance_window, ChangeAction::Update, summary, Vec::new()).await?;

        return toast(&lang::get!("The maintenance window was ended."));
    }

    let summary = lang::get!("The maintenance window for :name was taken back.", name = name);
    Change::record_window(&maintenance_window, ChangeAction::Delete, summary, Vec::new()).await?;
    maintenance_window.delete().await?;

    toast(&lang::get!("The maintenance window was taken back."))
}

/// A window as someone reads it, when they see what it's for or it mutes something that they see. Only who sees
/// what it's for reads its name, who answers for the window, and how much of it is muted; its reason, which is
/// free text, only who also sees every client or answers for it.
pub fn shown(
    graph: &Graph,
    whole: &Graph,
    windows: &Windows,
    access: &Clearance,
    me: &User,
    window: &MaintenanceWindow,
) -> Option<Value> {
    let target = window.target();
    let sees_target = target.is_none_or(|key| graph.row(key).is_some());

    if !sees_target {
        let mutes_what_they_see = graph.keys().any(|key| whole.covers(windows, window, Some(key)));

        return mutes_what_they_see.then(|| {
            json!({
                "id": window.id,
                "target": target.map(|key| json!({ "entity_type": key.entity_type, "id": null, "label": null })),
                "starts_at": window.starts_at,
                "ends_at": window.ends_at,
                "state": state_of(window),
                "reason": null,
                "author": null,
                "reach": null,
                "may_change": false,
            })
        });
    }
    let reads_reason = graph.sees_everything() || window.user_id == Some(me.id);

    Some(json!({
        "id": window.id,
        "target": target.map(|key| json!({ "entity_type": key.entity_type, "id": key.id, "label": graph.label(key) })),
        "starts_at": window.starts_at,
        "ends_at": window.ends_at,
        "state": state_of(window),
        "reason": reads_reason.then_some(&window.reason),
        "author": windows.author(window),
        "reach": whole.reach_of(windows, window),
        "may_change": may_mute(graph, access, target),
    }))
}

/// What someone may mute: what they may change, and everything only as an admin.
fn may_mute(graph: &Graph, access: &Clearance, target: Option<EntityKey>) -> bool {
    match target {
        _ if access.role == Role::Viewer => false,
        Some(key) => graph.may_change(key),
        None => access.role == Role::Admin,
    }
}

fn ensure_may_mute(graph: &Graph, access: &Clearance, target: Option<EntityKey>) -> laravel::Result<()> {
    if !may_mute(graph, access, target) {
        match target {
            Some(_) => invalid!(target => lang::get!("You may mute only what you may change.")),
            None => invalid!(target => lang::get!("Only admins mute everything.")),
        }
    }

    Ok(())
}

/// The client, project, or server that a new window is for, or nothing for everything.
fn target_of(input: &WindowInput) -> laravel::Result<Option<EntityKey>> {
    let chosen: Vec<EntityKey> = [
        (EntityType::Client, input.client_id),
        (EntityType::Project, input.project_id),
        (EntityType::ComputeNode, input.compute_node_id),
    ]
    .into_iter()
    .filter_map(|(entity_type, id)| Some(entity_type.key(id?)))
    .collect();

    match (&chosen[..], input.everything) {
        ([], true) => Ok(None),
        ([one], false) => Ok(Some(*one)),
        ([], false) => invalid!(target => lang::get!("Choose what the window is for.")),
        _ => invalid!(target => lang::get!("Choose one client, project, or server, or everything.")),
    }
}

/// The end of a window, which comes after its start and later than now, within the days that a window lasts
/// at most where the person is. It starts within a year.
fn check_times(
    starts_at: Timestamp,
    ends_at: Option<Timestamp>,
    now: Timestamp,
    zone: Option<&str>,
) -> laravel::Result<Timestamp> {
    if starts_at > now + (FURTHEST_START_DAYS * 24).hours() {
        invalid!(starts_at => lang::get!("A window starts within a year."));
    }
    let Some(ends_at) = ends_at else {
        invalid!(ends_at => lang::get!("Choose when it ends."));
    };
    if ends_at <= now {
        invalid!(ends_at => lang::get!("The end has to be in the future."));
    }
    if ends_at <= starts_at {
        invalid!(ends_at => lang::get!("The end has to come after the start."));
    }
    let latest = starts_at
        .in_tz(zone.unwrap_or("UTC"))?
        .checked_add(LONGEST_WINDOW_DAYS.days())?
        .timestamp();
    if ends_at > latest {
        invalid!(ends_at => lang::get!("A window lasts at most :days days.", days = LONGEST_WINDOW_DAYS));
    }

    Ok(ends_at)
}

fn ensure_not_over(window: &MaintenanceWindow, now: Timestamp) -> laravel::Result<()> {
    if window.ends_at <= now {
        invalid!(ends_at => lang::get!("This window is over already."));
    }

    Ok(())
}

/// What a window is for, by its name in the whole inventory, for the history.
async fn name_of(target: Option<EntityKey>) -> laravel::Result<String> {
    Ok(match target {
        Some(key) => Graph::as_found().await?.label(key),
        None => lang::get!("everything"),
    })
}

/// Whether a window is planned, open, or over when the server answers, which the page's clock only moves on from.
fn state_of(window: &MaintenanceWindow) -> &'static str {
    let now = laravel::now().timestamp();
    match (window.starts_at <= now, window.ends_at <= now) {
        (_, true) => "over",
        (true, false) => "open",
        (false, false) => "planned",
    }
}

/// A moment as the history tells it, where the person who made the change is.
fn moment(at: Timestamp, zone: Option<&str>) -> laravel::Result<String> {
    Ok(at
        .in_tz(zone.unwrap_or("UTC"))?
        .strftime("%d/%m/%Y %H.%M %Z")
        .to_string())
}

/// The clients, projects, and servers that someone may mute.
fn targets(graph: &Graph, access: &Clearance) -> Value {
    let listed = |keys: Vec<EntityKey>| -> Vec<Value> {
        keys.into_iter()
            .filter(|key| may_mute(graph, access, Some(*key)))
            .map(|key| json!({ "id": key.id, "label": graph.label(key) }))
            .collect()
    };

    json!({
        "client": listed(graph.clients.iter().map(EntityKey::from).collect()),
        "project": listed(graph.projects.iter().map(EntityKey::from).collect()),
        "compute_node": listed(
            graph
                .compute_nodes
                .iter()
                .filter(|server| server.lifecycle != Lifecycle::Decommissioned)
                .map(EntityKey::from)
                .collect()
        ),
    })
}
