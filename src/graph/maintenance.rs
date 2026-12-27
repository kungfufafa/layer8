//! What a maintenance window covers. It's read from the inventory at the moment Layer8 would speak, so that a
//! server that moves to another client during a window follows its new client from then on.

use std::collections::{BTreeMap, BTreeSet};

use laravel::time::Timestamp;

use crate::graph::{AdminProblem, Graph, Interruption, Problem};
use crate::models::{DataStore, EntityKey, EntityType, MaintenanceWindow, Subdomain};

/// Until when what a page lists is muted, by the key that the page knows it by. Coverage is read in the whole
/// inventory, so that what someone sees on a server that they don't see is marked too, without naming the server.
pub async fn muted_marks(
    problems: &[Problem],
    apart: &[AdminProblem],
    interruptions: &[Interruption<'_>],
) -> laravel::Result<BTreeMap<String, Timestamp>> {
    let now = laravel::now().timestamp();
    let windows = MaintenanceWindow::query()
        .filter(MaintenanceWindow::ends_at.gt(now))
        .get()
        .await?;
    if !windows.iter().any(|window| window.is_open_at(now)) {
        return Ok(BTreeMap::new());
    }

    let whole = Graph::as_found().await?;
    let keys = problems
        .iter()
        .map(|problem| problem.entity.to_string())
        .chain(apart.iter().map(|problem| problem.subject.clone()))
        .chain(interruptions.iter().map(Interruption::key));

    Ok(keys
        .filter_map(|key| {
            let until = whole.muted_until(&windows, whole.item_of(&key), now)?;

            Some((key, until))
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

    /// Whether a window covers an item, or what is outside of the inventory when there is none. A window for
    /// everything covers both.
    pub fn covers(&self, window: &MaintenanceWindow, item: Option<EntityKey>) -> bool {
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

    /// Whether everything that something is about is covered by a window that is open at that moment. What
    /// names no item is about everything.
    pub fn is_muted(&self, windows: &[MaintenanceWindow], items: &[Option<EntityKey>], at: Timestamp) -> bool {
        let open: Vec<&MaintenanceWindow> = windows.iter().filter(|window| window.is_open_at(at)).collect();

        match items {
            [] => open.iter().any(|window| window.target().is_none()),
            items => items
                .iter()
                .all(|item| open.iter().any(|window| self.covers(window, *item))),
        }
    }

    /// Until when an item stays muted: the end of the open windows that cover it, and of those that overlap or
    /// touch them in turn. Nothing when no window covers it now.
    pub fn muted_until(
        &self,
        windows: &[MaintenanceWindow],
        item: Option<EntityKey>,
        now: Timestamp,
    ) -> Option<Timestamp> {
        let covering: Vec<&MaintenanceWindow> = windows.iter().filter(|window| self.covers(window, item)).collect();
        let mut until = None;

        while let Some(end) = covering
            .iter()
            .filter(|window| window.is_open_at(until.unwrap_or(now)))
            .map(|window| window.ends_at)
            .max()
        {
            until = Some(end);
        }

        until
    }

    /// The servers that an item is on: a server itself, and for anything else every server that it runs on, a
    /// database the one it's backed up from, and an address the one it leads to, each with the machines that
    /// host it.
    fn servers_under(&self, item: EntityKey) -> BTreeSet<u64> {
        let nearest: Vec<EntityKey> = match item.entity_type {
            EntityType::ComputeNode => vec![item],
            EntityType::DataStore => self
                .find::<DataStore>(item.id)
                .map(|store| self.hosts_of_store(store).into_iter().map(EntityKey::from).collect())
                .unwrap_or_default(),
            EntityType::Subdomain => self
                .find::<Subdomain>(item.id)
                .map(|subdomain| self.servers_at_the_end_of(subdomain))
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

    fn servers_at_the_end_of(&self, subdomain: &Subdomain) -> Vec<EntityKey> {
        let path = self.path(subdomain);
        if !path.servers.is_empty() {
            return path.servers.iter().map(|id| EntityType::ComputeNode.key(*id)).collect();
        }

        path.address()
            .and_then(|address| self.server_near(address, subdomain))
            .map(EntityKey::from)
            .into_iter()
            .collect()
    }
}
