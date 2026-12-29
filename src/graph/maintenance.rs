//! What a maintenance window mutes. It's read from the inventory and from who answers for the window at the moment
//! Layer8 would speak, so that a server that moves to another client during a window follows its new client from
//! then on, and a window never mutes what its author may not change.

use std::collections::{BTreeSet, HashMap};

use laravel::time::Timestamp;
use serde::Serialize;

use crate::actions::alerted_listed;
use crate::graph::{AdminProblem, Graph, Interruption, Problem, ProblemCode};
use crate::models::{Clearance, DataStore, EntityKey, EntityType, MaintenanceWindow, Role, Subdomain, User};

/// Maintenance windows, each with whoever answers for it: the person who made it or changed it last, with the
/// access that they have now.
pub struct Windows {
    windows: Vec<MaintenanceWindow>,
    answerers: HashMap<u64, Answerer>,
}

struct Answerer {
    name: String,
    access: Clearance,
}

/// How much of what a window is for it mutes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    Whole,
    /// Not what whoever answers for it may not change, such as the site of another client on its server.
    Part,
    /// Nothing, as whoever answered for it is gone or may change none of it.
    Nothing,
}

impl Windows {
    /// The windows that end after a moment.
    pub async fn ending_after(at: Timestamp) -> laravel::Result<Self> {
        let windows = MaintenanceWindow::query()
            .filter(MaintenanceWindow::ends_at.gt(at))
            .order_by(MaintenanceWindow::starts_at)
            .order_by(MaintenanceWindow::id)
            .get()
            .await?;

        Self::answered(windows).await
    }

    /// The windows that are open at a moment.
    pub async fn open_at(at: Timestamp) -> laravel::Result<Self> {
        Self::answered(MaintenanceWindow::open_at(at).await?).await
    }

    async fn answered(windows: Vec<MaintenanceWindow>) -> laravel::Result<Self> {
        let ids: BTreeSet<u64> = windows.iter().filter_map(|window| window.user_id).collect();
        let mut answerers = HashMap::new();
        if !ids.is_empty() {
            for user in User::query().filter(User::id.is_in(ids)).get().await? {
                let access = Clearance::of(&user).await?;
                answerers.insert(
                    user.id,
                    Answerer {
                        name: user.name,
                        access,
                    },
                );
            }
        }

        Ok(Self { windows, answerers })
    }

    pub fn iter(&self) -> std::slice::Iter<'_, MaintenanceWindow> {
        self.windows.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    /// The name of whoever answers for a window, while they are there.
    pub fn author(&self, window: &MaintenanceWindow) -> Option<&str> {
        Some(self.answerers.get(&window.user_id?)?.name.as_str())
    }

    fn access(&self, window: &MaintenanceWindow) -> Option<&Clearance> {
        Some(&self.answerers.get(&window.user_id?)?.access)
    }
}

/// Until when something that a page lists stays muted, for what Layer8 alerts about.
#[derive(Debug, Serialize)]
pub struct MutedMark {
    /// What the page lists it by, such as `subscription:3`, `backup_destination:2`, or `process:worker`.
    pub subject: String,
    /// The problem, since an item may have problems that are never alerted beside one that is.
    pub code: Option<ProblemCode>,
    pub until: Timestamp,
}

/// The marks of what a page lists that a window mutes now. A problem of an item goes by the item itself, and
/// what isn't one by what alerts remember it by. Coverage is read in the whole inventory, so that what someone
/// sees on a server that they don't see is marked too, without naming the server.
pub async fn muted_marks(
    problems: &[Problem],
    apart: &[AdminProblem],
    interruptions: &[Interruption<'_>],
) -> laravel::Result<Vec<MutedMark>> {
    let now = laravel::now().timestamp();
    let windows = Windows::ending_after(now).await?;
    if !windows.iter().any(|window| window.is_open_at(now)) {
        return Ok(Vec::new());
    }

    let whole = Graph::as_found().await?;
    let alerted = alerted_listed(&whole).await?;
    let listed = problems
        .iter()
        .filter(|problem| alerted.contains(&(problem.entity.to_string(), Some(problem.code))))
        .map(|problem| (problem.entity.to_string(), Some(problem.code), Some(problem.entity)))
        .chain(
            apart
                .iter()
                .filter(|problem| alerted.contains(&(problem.subject.clone(), Some(problem.code))))
                .map(|problem| {
                    let item = whole.item_of(&problem.subject);
                    (problem.subject.clone(), Some(problem.code), item)
                }),
        )
        .chain(interruptions.iter().map(|interruption| {
            let key = interruption.key();
            let item = whole.item_of(&key);
            (key, None, item)
        }));

    Ok(listed
        .filter_map(|(subject, code, item)| {
            let until = whole.muted_until(&windows, item, now)?;

            Some(MutedMark { subject, code, until })
        })
        .collect())
}

impl Graph {
    /// The item of the inventory that something told is about, from the key of an alert's item such as
    /// `data_store:5`, `monitor:3`, or `server_connection:2`, which names the server that can't be read. What is
    /// outside of the inventory, such as a storage or Layer8 itself, has none.
    pub fn item_of(&self, key: &str) -> Option<EntityKey> {
        let mut parts = key.split(':');
        let (name, id) = (parts.next()?, parts.next()?.parse::<u64>().ok()?);
        let item = match name {
            "monitor" => self
                .monitors
                .iter()
                .find(|monitor| monitor.id == id)
                .and_then(|monitor| self.watched_by(monitor)),
            "server_connection" => Some(EntityType::ComputeNode.key(id)),
            _ => EntityType::all()
                .find(|entity_type| entity_type.name() == name)
                .map(|entity_type| entity_type.key(id)),
        };

        item.filter(|key| self.row(*key).is_some())
    }

    /// Whether a window mutes an item, or what is outside of the inventory when there is none: what the window is
    /// for covers it, and whoever answers for the window may change it. An admin answers for all that a window is
    /// for, also what other clients use, and for what is outside of the inventory.
    pub fn covers(&self, windows: &Windows, window: &MaintenanceWindow, item: Option<EntityKey>) -> bool {
        self.reaches(window, item) && self.answering(windows.access(window))(item)
    }

    /// How much of what a window is for it mutes.
    pub fn reach_of(&self, windows: &Windows, window: &MaintenanceWindow) -> Reach {
        let answers_for = self.answering(windows.access(window));
        if answers_for(None) {
            return Reach::Whole;
        }

        let (muted, left): (Vec<EntityKey>, Vec<EntityKey>) = self
            .keys()
            .filter(|key| self.reaches(window, Some(*key)))
            .partition(|key| answers_for(Some(*key)));
        // A window for everything covers what is outside of the inventory too, which only an admin answers for.
        let is_whole = left.is_empty() && window.target().is_some();
        match (is_whole, muted.is_empty()) {
            (true, _) => Reach::Whole,
            (false, false) => Reach::Part,
            (false, true) => Reach::Nothing,
        }
    }

    /// Whether everything that something is about is muted by a window that is open at that moment. What names
    /// no item is about everything.
    pub fn is_muted(&self, windows: &Windows, items: &[Option<EntityKey>], at: Timestamp) -> bool {
        let open: Vec<&MaintenanceWindow> = windows.iter().filter(|window| window.is_open_at(at)).collect();

        match items {
            [] => open.iter().any(|window| self.covers(windows, window, None)),
            items => items
                .iter()
                .all(|item| open.iter().any(|window| self.covers(windows, window, *item))),
        }
    }

    /// Until when an item stays muted: the end of the open windows that mute it, and of those that overlap or
    /// touch them in turn. Nothing when no window mutes it now.
    pub fn muted_until(&self, windows: &Windows, item: Option<EntityKey>, now: Timestamp) -> Option<Timestamp> {
        let muting: Vec<&MaintenanceWindow> = windows
            .iter()
            .filter(|window| self.covers(windows, window, item))
            .collect();
        let mut until = None;

        while let Some(end) = muting
            .iter()
            .filter(|window| window.is_open_at(until.unwrap_or(now)))
            .map(|window| window.ends_at)
            .max()
        {
            until = Some(end);
        }

        until
    }

    /// Whether what a window is for covers an item, whoever answers for it. A window for everything covers what
    /// is outside of the inventory too.
    fn reaches(&self, window: &MaintenanceWindow, item: Option<EntityKey>) -> bool {
        let Some(target) = window.target() else {
            return true;
        };
        let Some(item) = item else {
            return false;
        };

        match target.entity_type {
            EntityType::Client => self.clients_of(item).contains(&target.id),
            EntityType::Project => self.effective_projects(item).ids.contains(&target.id),
            EntityType::ComputeNode => self.servers_under(item).contains(&target.id),
            _ => false,
        }
    }

    /// Whether someone may mute an item, or what is outside of the inventory when there is none: an admin
    /// anything, an editor what they may change, and a viewer or someone who is gone nothing.
    fn answering(&self, access: Option<&Clearance>) -> impl Fn(Option<EntityKey>) -> bool + '_ {
        let role = access.map(|access| access.role);
        let scope = access
            .and_then(|access| access.limits.as_ref())
            .map(|limits| self.scope(limits));

        move |item| match (role, &scope, item) {
            (Some(Role::Admin), _, _) => true,
            (Some(Role::Editor), None, Some(_)) => true,
            (Some(Role::Editor), Some(scope), Some(item)) => scope.may_change(item),
            _ => false,
        }
    }

    /// The servers that an item goes down with: a server itself; a database the servers that it runs on or is
    /// backed up from; a site every server that its visitors pass through; anything else every server that it runs
    /// on. Each comes with the machines that host it.
    fn servers_under(&self, item: EntityKey) -> BTreeSet<u64> {
        let nearest: Vec<EntityKey> = match item.entity_type {
            EntityType::ComputeNode => vec![item],
            EntityType::DataStore => self
                .find::<DataStore>(item.id)
                .map(|store| self.servers_of_store(store))
                .unwrap_or_default(),
            EntityType::Subdomain => self
                .find::<Subdomain>(item.id)
                .map(|subdomain| self.servers_on_the_way(subdomain))
                .unwrap_or_default(),
            _ => self.hosts_of(item).into_iter().map(EntityKey::from).collect(),
        };

        nearest
            .into_iter()
            .flat_map(|server| {
                std::iter::once(server.id).chain(self.servers_of(server).into_iter().map(|host| host.id))
            })
            .collect()
    }

    fn servers_of_store(&self, store: &DataStore) -> Vec<EntityKey> {
        let backed_up_from = self
            .backup_plans
            .iter()
            .filter(|plan| plan.data_store_id == store.id)
            .map(|plan| EntityType::ComputeNode.key(plan.compute_node_id));

        self.hosts_of_store(store)
            .into_iter()
            .map(EntityKey::from)
            .chain(backed_up_from)
            .collect()
    }

    fn servers_on_the_way(&self, subdomain: &Subdomain) -> Vec<EntityKey> {
        let path = self.path(subdomain);
        let mut servers: BTreeSet<EntityKey> = path.servers.iter().map(|id| EntityType::ComputeNode.key(*id)).collect();
        if servers.is_empty() {
            servers.extend(
                path.address()
                    .and_then(|address| self.server_near(address, subdomain))
                    .map(EntityKey::from),
            );
        }
        for key in &path.reached {
            match key.entity_type {
                EntityType::ComputeNode => {
                    servers.insert(*key);
                }
                _ => servers.extend(self.hosts_of(*key).into_iter().map(EntityKey::from)),
            }
        }

        servers.into_iter().collect()
    }
}
