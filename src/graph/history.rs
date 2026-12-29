//! Whose the history of an item is.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use laravel::db::{self, AssertSqlSafe, Condition};

use crate::actions::snapshot::Snapshot;
use crate::models::{Change, Clearance, EntityKey, EntityType, Role, SubjectType};

/// The columns that name an item by itself, without what it belongs to.
const OWN_NAMES: [&str; 5] = ["name", "hostname", "address", "service_name", "plan_name"];

/// Whose the history of an item is. It belongs to whoever has the item now, and once the item is gone, to
/// whoever had it in the deletion in force: the latest that took it and wasn't undone. Nothing else gives
/// anybody a row. The row of a deletion of several at once is theirs when everything it took is.
pub struct History {
    /// The rows that the person reads, or `None` for every one.
    rows: Option<Condition>,
    /// The own names of the gone items of theirs, as their deletion in force kept them.
    names: HashMap<EntityKey, String>,
}

/// A deletion as it bears on whose history is whose.
struct Deletion {
    id: u64,
    is_bulk: bool,
    /// Not undone, so what it took stays the history of whoever had it then, unless it came back.
    is_in_force: bool,
    snapshot: Snapshot,
}

impl History {
    /// The history of someone who has every item.
    pub(super) fn whole(access: &Clearance) -> Self {
        Self {
            rows: seen_by(access, None),
            names: HashMap::new(),
        }
    }

    /// The history of someone with limits, who sees the visible items of the inventory but not the hidden
    /// ones, and keeps the history of a gone item that was within their projects when it was deleted.
    pub(super) async fn of(
        access: &Clearance,
        visible: HashSet<EntityKey>,
        hidden: &HashSet<EntityKey>,
        projects: &BTreeSet<u64>,
    ) -> laravel::Result<Self> {
        let deletions = deletions().await?;
        let mut in_force: HashMap<EntityKey, &Snapshot> = HashMap::new();
        for deletion in deletions.iter().filter(|deletion| deletion.is_in_force) {
            for key in deletion.snapshot.keys() {
                in_force.insert(key, &deletion.snapshot);
            }
        }

        let mut theirs = visible;
        let mut names = HashMap::new();
        for (key, snapshot) in in_force {
            if theirs.contains(&key) || hidden.contains(&key) || !snapshot.was_within(key, projects) {
                continue;
            }
            theirs.insert(key);
            if let Some(name) = own_name(snapshot, key) {
                names.insert(key, name);
            }
        }
        let bulk: Vec<u64> = deletions
            .iter()
            .filter(|deletion| deletion.is_bulk && deletion.snapshot.keys().all(|key| theirs.contains(&key)))
            .map(|deletion| deletion.id)
            .collect();

        Ok(Self {
            rows: seen_by(access, Some(rows_of(&theirs, bulk))),
            names,
        })
    }

    pub fn rows(&self) -> Option<Condition> {
        self.rows.clone()
    }

    pub fn names(&self) -> &HashMap<EntityKey, String> {
        &self.names
    }
}

/// Every deletion that kept what it took, oldest first.
async fn deletions() -> laravel::Result<Vec<Deletion>> {
    Change::query()
        .filter(Change::snapshot.is_not_null())
        .order_by(Change::id)
        .get()
        .await?
        .into_iter()
        .map(|deletion| {
            Ok(Deletion {
                id: deletion.id,
                is_bulk: deletion.entity_id.is_none(),
                is_in_force: deletion.restored_at.is_none(),
                snapshot: serde_json::from_value(deletion.snapshot.unwrap_or_default())?,
            })
        })
        .collect()
}

fn own_name(snapshot: &Snapshot, key: EntityKey) -> Option<String> {
    let (_, row) = snapshot.rows().find(|(taken, _)| *taken == key)?;

    OWN_NAMES
        .iter()
        .find_map(|field| row[*field].as_str())
        .map(str::to_owned)
}

/// The rows about these items, and the deletions of several at once that took only these.
fn rows_of(items: &HashSet<EntityKey>, bulk: Vec<u64>) -> Condition {
    let mut ids: BTreeMap<EntityType, Vec<u64>> = BTreeMap::new();
    for key in items {
        ids.entry(key.entity_type).or_default().push(key.id);
    }

    ids.into_iter().fold(listed("id", &bulk), |seen, (entity_type, ids)| {
        seen | (Change::entity_type.eq(entity_type) & listed("entity_id", &ids))
    })
}

/// A column that holds one of these ids. They are written into the statement instead of bound, because
/// someone may see more items than a statement binds values: 32,766 on SQLite and 65,535 on the others.
fn listed(column: &str, ids: &[u64]) -> Condition {
    if ids.is_empty() {
        return Change::id.is_in(Vec::<u64>::new());
    }
    let ids: Vec<String> = ids.iter().map(u64::to_string).collect();

    db::raw!(AssertSqlSafe(format!("change_history.{column} in ({})", ids.join(",")))).into()
}

/// What someone reads of the history besides the items: a storage once it was given to them, and
/// what happened to people only as an admin.
fn seen_by(access: &Clearance, items: Option<Condition>) -> Option<Condition> {
    if access.role == Role::Admin {
        return None;
    }
    let storages: Vec<u64> = access.storages.keys().copied().collect();
    let given = Change::subject_type.eq(SubjectType::Storage) & Change::subject_id.is_in(storages);

    Some(items.unwrap_or_else(|| Change::entity_type.is_not_null()) | given)
}
