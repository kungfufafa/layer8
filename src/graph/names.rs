//! What a spreadsheet calls each item. A name says by itself which item it means: its label, and where items
//! of a kind share a label, what tells them apart in the words of their form, such as where they belong, a
//! port, or their status. Only items that nothing tells apart get a number, in the order in which they were
//! added, which a deletion or another installation changes, so an import takes a number only where it changes
//! nothing.

use std::collections::{BTreeSet, HashMap};

use laravel::lang;
use serde_json::Value;

use crate::graph::{Column, Graph, cell_text};
use crate::models::{EntityKey, EntityType};

/// The fields of a form that say where an item belongs. A name gives them first, without the words of their
/// column.
pub const PLACES: [&str; 6] = [
    "links.belongs_to_project",
    "client_id",
    "network_id",
    "links.runs_on",
    "links.covers",
    "ip_id",
];

/// The longest that one thing a name says besides the label may be.
const LONGEST_MARK: usize = 80;

/// The name of each item as a spreadsheet writes it, and the items that a name may mean.
pub struct Names {
    written: HashMap<EntityKey, String>,
    /// The written names that only a number tells apart, in lowercase.
    numbered: HashMap<(EntityType, String), EntityKey>,
    by_label: HashMap<(EntityType, String), Vec<EntityKey>>,
}

/// What a name means.
#[derive(Debug, PartialEq)]
pub enum Found {
    /// The items that it may mean, which are several when it doesn't say enough.
    Items(Vec<EntityKey>),
    /// An item by its number here, or none when this number tells nothing apart here.
    Numbered(Option<EntityKey>),
}

impl Graph {
    /// Each item by its label, and where items of a kind share one, what tells them apart.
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
        let mut numbered = HashMap::new();
        for keys in by_label.values() {
            if let [key] = keys.as_slice() {
                written.insert(*key, labels[key].clone());
                continue;
            }
            for (key, said, number) in self.told_apart(keys) {
                let mut name = labels[&key].clone();
                if !said.is_empty() {
                    name = format!("{name} ({})", said.join(", "));
                }
                if let Some(number) = number {
                    name = format!("{name} #{number}");
                    numbered.insert((key.entity_type, name.to_lowercase()), key);
                }
                written.insert(key, name);
            }
        }

        Names {
            written,
            numbered,
            by_label,
        }
    }

    /// What each of these items that share a label says besides it: the first things in which they differ,
    /// until each one is told apart, and a number for those that nothing tells apart.
    fn told_apart(&self, keys: &[EntityKey]) -> Vec<(EntityKey, Vec<String>, Option<usize>)> {
        let marks: Vec<Vec<Option<String>>> = keys.iter().map(|key| self.marks(*key)).collect();
        let mut said: Vec<Vec<String>> = vec![Vec::new(); keys.len()];
        let alike = |said: &[Vec<String>]| -> Vec<Vec<usize>> {
            let mut groups: HashMap<Vec<String>, Vec<usize>> = HashMap::new();
            for (index, said) in said.iter().enumerate() {
                let lowercase = said.iter().map(|mark| mark.to_lowercase()).collect();
                groups.entry(lowercase).or_default().push(index);
            }
            groups.into_values().filter(|group| group.len() > 1).collect()
        };

        let columns = (0..marks.first().map_or(0, Vec::len))
            .map(|column| marks.iter().map(|marks| marks[column].clone()).collect::<Vec<_>>());

        for column in columns {
            let groups = alike(&said);
            if groups.is_empty() {
                break;
            }
            for group in groups {
                let values: Option<Vec<&String>> = group.iter().map(|index| column[*index].as_ref()).collect();
                let differ = values.is_some_and(|values| {
                    values
                        .iter()
                        .map(|value| value.to_lowercase())
                        .collect::<BTreeSet<_>>()
                        .len()
                        > 1
                });
                if differ {
                    for index in group {
                        said[index].extend(column[index].clone());
                    }
                }
            }
        }

        let mut numbers = vec![None; keys.len()];
        for group in alike(&said) {
            for (number, index) in group.into_iter().enumerate() {
                numbers[index] = Some(number + 1);
            }
        }

        keys.iter()
            .zip(said)
            .zip(numbers)
            .map(|((key, said), number)| (*key, said, number))
            .collect()
    }

    /// Everything that a name may say of an item besides its label, in the order in which a name says it:
    /// where it belongs, the fields that make it what it is, its status, and the rest of its form. `None`
    /// for what is too long to be said in a name.
    fn marks(&self, key: EntityKey) -> Vec<Option<String>> {
        let form = self.form_of(key);

        name_columns(key.entity_type)
            .iter()
            .map(|column| {
                let text = match self.cell_naming(column, &form, &|key| self.label(key)) {
                    Value::Array(items) => items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
                    value => cell_text(column, &value),
                };
                let words = lang::get!(column.label);
                let mark = match (text.is_empty(), PLACES.contains(&column.field)) {
                    (true, _) => lang::get!(":column empty", column = words),
                    (false, true) => text,
                    (false, false) => format!("{words} {text}"),
                };
                (mark.chars().count() <= LONGEST_MARK && !mark.contains('\n')).then_some(mark)
            })
            .collect()
    }
}

/// The columns of a kind in the order in which a name tells its items apart.
fn name_columns(kind: EntityType) -> Vec<Column> {
    let rank = |column: &Column| match column.field {
        field if PLACES.contains(&field) => 0,
        field if kind.identity().contains(&field) => 1,
        "lifecycle" => 2,
        _ => 3,
    };
    let mut columns: Vec<Column> = kind
        .form_columns()
        .into_iter()
        .filter(|column| !matches!(column.field, "notes" | "tags"))
        .collect();
    columns.sort_by_key(rank);

    columns
}

impl Names {
    pub fn of(&self, graph: &Graph, key: EntityKey) -> String {
        self.written.get(&key).cloned().unwrap_or_else(|| graph.label(key))
    }

    /// Whether only a number tells this item apart from others with its label.
    pub fn is_numbered(&self, key: EntityKey) -> bool {
        self.numbered.values().any(|numbered| *numbered == key)
    }

    /// The items of these kinds that a name means: those with it as their label, or else those with its label
    /// of which all that it says besides is true.
    pub fn find(&self, graph: &Graph, entity_types: &[EntityType], name: &str) -> Found {
        let name = name.trim().to_lowercase();
        let labelled = |label: &str| -> Vec<EntityKey> {
            entity_types
                .iter()
                .flat_map(|entity_type| {
                    self.by_label
                        .get(&(*entity_type, label.to_owned()))
                        .into_iter()
                        .flatten()
                        .copied()
                })
                .collect()
        };
        if let Some(key) = entity_types
            .iter()
            .find_map(|entity_type| self.numbered.get(&(*entity_type, name.clone())))
        {
            return Found::Numbered(Some(*key));
        }
        let found = labelled(&name);
        if !found.is_empty() {
            return Found::Items(found);
        }

        let mut told: Vec<EntityKey> = Vec::new();
        for (label, said) in said_apart(&name) {
            for key in labelled(label) {
                let marks: Vec<String> = graph
                    .marks(key)
                    .into_iter()
                    .flatten()
                    .map(|mark| mark.to_lowercase())
                    .collect();
                if says(said, &marks) && !told.contains(&key) {
                    told.push(key);
                }
            }
        }
        if !told.is_empty() {
            return Found::Items(told);
        }

        match without_number(&name) {
            Some(base) if self.find(graph, entity_types, base) != Found::Items(Vec::new()) => Found::Numbered(None),
            _ => Found::Items(Vec::new()),
        }
    }
}

/// The labels that a name may begin with, in lowercase: the name itself, without its number, and without
/// what it says in parentheses.
pub fn labels_in(name: &str) -> Vec<String> {
    let name = name.trim().to_lowercase();
    let mut bases = vec![name.clone()];
    bases.extend(without_number(&name).map(str::to_owned));
    let mut labels = bases.clone();
    for base in &bases {
        labels.extend(said_apart(base).map(|(label, _)| label.to_owned()));
    }

    labels
}

/// Each way to read a name as a label with what it says besides in parentheses.
fn said_apart(name: &str) -> impl Iterator<Item = (&str, &str)> {
    let inner = name.strip_suffix(')');

    name.match_indices(" (").filter_map(move |(at, _)| {
        let said = inner?.get(at + 2..)?;
        Some((&name[..at], said))
    })
}

/// Whether what a name says besides its label is some of these marks, in their order.
fn says(said: &str, marks: &[String]) -> bool {
    !said.is_empty()
        && marks.iter().enumerate().any(|(index, mark)| {
            said.strip_prefix(mark.as_str()).is_some_and(|rest| {
                rest.is_empty()
                    || rest
                        .strip_prefix(", ")
                        .is_some_and(|rest| says(rest, &marks[index + 1..]))
            })
        })
}

/// A name without the number at its end, if it has one.
fn without_number(name: &str) -> Option<&str> {
    let (base, number) = name.rsplit_once(" #")?;

    (!number.is_empty() && number.chars().all(|digit| digit.is_ascii_digit())).then_some(base)
}
