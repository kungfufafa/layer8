//! What a spreadsheet calls each item. Every name in an export points at one item, and an import finds that
//! item again, here or in another installation that was filled from the same files.

use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

use crate::graph::{Graph, cell_text};
use crate::models::{EntityKey, EntityType};

/// The fields of a form that say where an item belongs, which tell apart the items that share a name.
pub const PLACES: [&str; 6] = [
    "links.belongs_to_project",
    "client_id",
    "network_id",
    "links.runs_on",
    "links.covers",
    "ip_id",
];

/// The name of each item as a spreadsheet writes it, and the items that a name may mean.
pub struct Names {
    written: HashMap<EntityKey, String>,
    by_written: HashMap<(EntityType, String), Vec<EntityKey>>,
    by_label: HashMap<(EntityType, String), Vec<EntityKey>>,
}

impl Graph {
    /// Each item by its label. Items of one kind that share a label get where they belong besides, and those
    /// that this doesn't tell apart a number, in the order in which they were added.
    pub fn names(&self) -> Names {
        let mut by_label: HashMap<(EntityType, String), Vec<EntityKey>> = HashMap::new();
        let mut labels = HashMap::new();
        for key in self.keys() {
            let label = self.label(key);
            by_label
                .entry((key.entity_type, label.to_lowercase()))
                .or_default()
                .push(key);
            labels.insert(key, label);
        }

        let mut written = HashMap::new();
        let groups: BTreeMap<_, _> = by_label.iter().collect();
        for ((_, shared_label), keys) in groups {
            if let [key] = keys.as_slice() {
                written.insert(*key, labels[key].clone());
                continue;
            }
            let placed: Vec<(EntityKey, String)> = keys
                .iter()
                .map(|key| {
                    let label = &labels[key];
                    let place = self.place(*key);
                    match place.is_empty() || label.contains(&place) {
                        true => (*key, label.clone()),
                        false => (*key, format!("{label} ({place})")),
                    }
                })
                .collect();
            let mut counts: HashMap<String, usize> = HashMap::new();
            for (_, name) in &placed {
                *counts.entry(name.to_lowercase()).or_default() += 1;
            }
            let mut numbers: HashMap<String, usize> = HashMap::new();
            for (key, name) in placed {
                let lowercase = name.to_lowercase();
                let name = if counts[&lowercase] > 1 || lowercase == *shared_label {
                    let number = numbers.entry(lowercase).or_default();
                    *number += 1;
                    format!("{name} #{number}")
                } else {
                    name
                };
                written.insert(key, name);
            }
        }

        let mut by_written: HashMap<(EntityType, String), Vec<EntityKey>> = HashMap::new();
        for (key, name) in &written {
            by_written
                .entry((key.entity_type, name.to_lowercase()))
                .or_default()
                .push(*key);
        }

        Names {
            written,
            by_written,
            by_label,
        }
    }

    /// Where an item belongs, as its form says it: its project, client, network, servers, what it is for, or
    /// the address of a listener.
    pub fn place(&self, key: EntityKey) -> String {
        let form = self.form_of(key);

        key.entity_type
            .form_columns()
            .iter()
            .filter(|column| PLACES.contains(&column.field))
            .map(|column| match self.cell_naming(column, &form, &|key| self.label(key)) {
                Value::Array(items) => items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
                value => cell_text(column, &value),
            })
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

impl Names {
    pub fn of(&self, graph: &Graph, key: EntityKey) -> String {
        self.written.get(&key).cloned().unwrap_or_else(|| graph.label(key))
    }

    /// The items of these kinds that a name means: the one written so, or else every one with that label.
    pub fn find(&self, entity_types: &[EntityType], name: &str) -> Vec<EntityKey> {
        let name = name.to_lowercase();
        let found = |index: &HashMap<(EntityType, String), Vec<EntityKey>>| -> Vec<EntityKey> {
            entity_types
                .iter()
                .flat_map(|entity_type| index.get(&(*entity_type, name.clone())).into_iter().flatten().copied())
                .collect()
        };

        match found(&self.by_written) {
            written if written.is_empty() => found(&self.by_label),
            written => written,
        }
    }
}
