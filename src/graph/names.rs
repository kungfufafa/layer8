//! What a spreadsheet calls each item. A cell is linked only when every reading of it names the same
//! item: the literal label, a qualified name, a numbered name, a kind, and the same across the kinds
//! the column allows.

use std::collections::{BTreeSet, HashMap, HashSet};

use laravel::lang;
use serde_json::Value;

use crate::graph::{Column, Graph, cell_text};
use crate::models::{EntityKey, EntityType};

/// The fields of a form that say where an item belongs.
pub const PLACES: [&str; 6] = [
    "links.belongs_to_project",
    "client_id",
    "network_id",
    "links.runs_on",
    "links.covers",
    "ip_id",
];

const LONGEST_MARK: usize = 80;
const COMING: u64 = 1 << 63;

/// An item that a row of the file will add, so that a link can see it before that row is saved.
#[derive(Clone, Debug)]
pub struct Coming {
    pub line: usize,
    pub kind: EntityType,
    pub label: String,
    pub marks: Vec<String>,
}

/// The name of each item as a spreadsheet writes it, and the items that a name may mean.
#[derive(Clone)]
pub struct Names {
    written: HashMap<EntityKey, String>,
    numbered: HashSet<EntityKey>,
    items: Vec<Named>,
    place_words: Vec<String>,
}

#[derive(Clone)]
struct Named {
    key: EntityKey,
    label: String,
    marks: Vec<String>,
    kind: String,
    written: String,
    numbered: bool,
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
        let mut names = Names {
            written: HashMap::new(),
            numbered: HashSet::new(),
            items: Vec::new(),
            place_words: place_words(),
        };
        names.rebuild(self, &[]);
        names
    }
}

impl Names {
    fn rebuild(&mut self, graph: &Graph, coming: &[Coming]) {
        let mut items = Vec::new();
        for key in graph.keys() {
            items.push(Named {
                key,
                label: graph.label(key),
                marks: Vec::new(),
                kind: key.entity_type.label().to_lowercase(),
                written: String::new(),
                numbered: false,
            });
        }
        for pending in coming {
            items.push(Named {
                key: coming_key(pending.kind, pending.line),
                label: pending.label.clone(),
                marks: pending.marks.clone(),
                kind: pending.kind.label().to_lowercase(),
                written: String::new(),
                numbered: false,
            });
        }

        for _ in 0..8 {
            let before = self.written.clone();
            self.written.clear();
            for kind in EntityType::all() {
                self.name_kind(graph, coming, &mut items, kind);
            }
            if self.written == before && !before.is_empty() {
                break;
            }
        }

        self.tell_kinds_apart(&mut items);
        self.number_alike(&mut items);
        self.numbered = items.iter().filter(|item| item.numbered).map(|item| item.key).collect();
        self.items = items;
    }

    fn name_kind(&mut self, graph: &Graph, coming: &[Coming], items: &mut [Named], kind: EntityType) {
        let mut by_label: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, item) in items.iter().enumerate() {
            if item.key.entity_type == kind {
                by_label.entry(item.label.to_lowercase()).or_default().push(index);
            }
        }

        for group in by_label.into_values() {
            let marks: Vec<Vec<String>> = group
                .iter()
                .map(|index| marks_of(graph, coming, &self.written, &items[*index]))
                .collect();
            if group.len() == 1 {
                let index = group[0];
                items[index].marks = marks[0].clone();
                items[index].written = items[index].label.clone();
                self.written.insert(items[index].key, items[index].written.clone());
                continue;
            }
            let told = told_apart(&marks);
            for (offset, index) in group.into_iter().enumerate() {
                items[index].marks = marks[offset].clone();
                let mut name = items[index].label.clone();
                if !told[offset].is_empty() {
                    name = format!("{name} ({})", told[offset].join(", "));
                }
                items[index].written = name.clone();
                self.written.insert(items[index].key, name);
            }
        }
    }

    fn tell_kinds_apart(&mut self, items: &mut [Named]) {
        let mut by_label: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, item) in items.iter().enumerate() {
            by_label.entry(item.label.to_lowercase()).or_default().push(index);
        }
        for group in by_label.into_values() {
            let kinds: BTreeSet<_> = group.iter().map(|index| items[*index].key.entity_type).collect();
            if kinds.len() < 2 {
                continue;
            }
            for index in group {
                let kind = items[index].key.entity_type.label();
                items[index].written = format!("{} ({kind})", items[index].written);
                self.written.insert(items[index].key, items[index].written.clone());
            }
        }
    }

    fn number_alike(&mut self, items: &mut [Named]) {
        let mut by_written: HashMap<(EntityType, String), Vec<usize>> = HashMap::new();
        for (index, item) in items.iter().enumerate() {
            by_written
                .entry((item.key.entity_type, item.written.to_lowercase()))
                .or_default()
                .push(index);
        }
        for group in by_written.into_values() {
            if group.len() < 2 {
                continue;
            }
            let mut ordered = group;
            ordered.sort_by_key(|index| items[*index].key.id);
            for (number, index) in ordered.into_iter().enumerate() {
                items[index].written = format!("{} #{}", items[index].written, number + 1);
                items[index].numbered = true;
                self.written.insert(items[index].key, items[index].written.clone());
            }
        }
    }

    pub fn of(&self, graph: &Graph, key: EntityKey) -> String {
        self.written.get(&key).cloned().unwrap_or_else(|| graph.label(key))
    }

    /// Whether only a number tells this item apart from others with its label.
    pub fn is_numbered(&self, key: EntityKey) -> bool {
        self.numbered.contains(&key)
    }

    pub fn coming_line(key: EntityKey) -> Option<usize> {
        (key.id >= COMING).then(|| (key.id - COMING) as usize)
    }

    /// Names that also hold the items this file will add.
    pub fn with_coming(&self, graph: &Graph, coming: &[Coming]) -> Names {
        let mut names = self.clone();
        names.rebuild(graph, coming);
        names
    }

    /// Every item of these kinds that any reading of the cell can mean.
    pub fn find(&self, _graph: &Graph, entity_types: &[EntityType], name: &str) -> Found {
        let needle = name.trim().to_lowercase();
        if needle.is_empty() {
            return Found::Items(Vec::new());
        }

        let mut hits = Vec::new();
        let mut only_numbered = true;
        for item in &self.items {
            if !entity_types.contains(&item.key.entity_type) {
                continue;
            }
            let (fits, numbered) = fits(item, &needle, &self.place_words);
            if fits {
                hits.push(item.key);
                if !numbered {
                    only_numbered = false;
                }
            }
        }
        hits.sort();
        hits.dedup();

        if hits.len() == 1 && only_numbered {
            return Found::Numbered(Some(hits[0]));
        }
        if !hits.is_empty() {
            return Found::Items(hits);
        }

        match without_number(&needle) {
            Some(_) => Found::Numbered(None),
            None => Found::Items(Vec::new()),
        }
    }
}

fn coming_key(kind: EntityType, line: usize) -> EntityKey {
    kind.key(COMING + line as u64)
}

fn marks_of(graph: &Graph, coming: &[Coming], written: &HashMap<EntityKey, String>, item: &Named) -> Vec<String> {
    if let Some(line) = Names::coming_line(item.key) {
        return coming
            .iter()
            .find(|pending| pending.line == line && pending.kind == item.key.entity_type)
            .map(|pending| pending.marks.clone())
            .unwrap_or_default();
    }
    graph.marks(written, item.key)
}

impl Graph {
    fn marks(&self, written: &HashMap<EntityKey, String>, key: EntityKey) -> Vec<String> {
        let form = self.form_of(key);

        name_columns(key.entity_type)
            .iter()
            .filter_map(|column| {
                let text = match self.cell_naming(column, &form, &|linked| {
                    written.get(&linked).cloned().unwrap_or_else(|| self.label(linked))
                }) {
                    Value::Array(parts) => parts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
                    value => cell_text(column, &value),
                };
                let words = lang::get!(column.label);
                let mark = if text.is_empty() {
                    lang::get!(":column empty", column = words)
                } else {
                    format!("{words} {text}")
                };
                (mark.chars().count() <= LONGEST_MARK && !mark.contains('\n')).then_some(mark)
            })
            .collect()
    }
}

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

fn told_apart(marks: &[Vec<String>]) -> Vec<Vec<String>> {
    let mut said: Vec<Vec<String>> = vec![Vec::new(); marks.len()];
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
            let differ = group
                .iter()
                .map(|index| column[*index].to_lowercase())
                .collect::<BTreeSet<_>>()
                .len()
                > 1;
            if differ {
                for index in group {
                    said[index].push(column[index].clone());
                }
            }
        }
    }

    said
}

fn fits(item: &Named, needle: &str, place_words: &[String]) -> (bool, bool) {
    let label = item.label.to_lowercase();
    let written = item.written.to_lowercase();
    let numbered_written = item.numbered;

    if needle == label {
        return (true, false);
    }
    if needle == written {
        return (true, numbered_written);
    }
    if needle == format!("{label} ({})", item.kind) {
        return (true, false);
    }
    if item.numbered
        && let Some(base) = without_number(&written)
        && (needle == base || needle == format!("{base} ({})", item.kind))
    {
        return (true, false);
    }

    if qualified_fits(item, needle, place_words, &label) {
        return (true, false);
    }

    (false, false)
}

fn qualified_fits(item: &Named, needle: &str, place_words: &[String], label: &str) -> bool {
    for (head, said) in said_apart(needle) {
        let head_fits = head == label
            || head == item.written.to_lowercase()
            || (item.numbered && without_number(&item.written.to_lowercase()).is_some_and(|base| head == base));
        if !head_fits {
            continue;
        }
        if said == item.kind {
            return true;
        }
        if says_marks(said, &item.marks, place_words) {
            return true;
        }
        if let Some((marks, kind)) = said.rsplit_once(" (")
            && kind.trim_end_matches(')') == item.kind
            && says_marks(marks, &item.marks, place_words)
        {
            return true;
        }
    }
    false
}

fn says_marks(said: &str, marks: &[String], place_words: &[String]) -> bool {
    let forms: Vec<Vec<String>> = marks.iter().map(|mark| mark_forms(mark, place_words)).collect();
    says(said, &forms, 0)
}

fn says(said: &str, marks: &[Vec<String>], from: usize) -> bool {
    if said.is_empty() {
        return false;
    }
    marks.iter().enumerate().skip(from).any(|(index, forms)| {
        forms.iter().any(|form| {
            said.strip_prefix(form.as_str()).is_some_and(|rest| {
                rest.is_empty() || rest.strip_prefix(", ").is_some_and(|rest| says(rest, marks, index + 1))
            })
        })
    })
}

fn mark_forms(mark: &str, place_words: &[String]) -> Vec<String> {
    let mark = mark.to_lowercase();
    let mut forms = vec![mark.clone()];
    for word in place_words {
        if let Some(rest) = mark.strip_prefix(word).and_then(|rest| rest.strip_prefix(' '))
            && !rest.is_empty()
        {
            forms.push(rest.to_owned());
        }
    }
    forms
}

fn place_words() -> Vec<String> {
    let mut words = BTreeSet::new();
    for kind in EntityType::all() {
        for column in kind.form_columns() {
            if PLACES.contains(&column.field) {
                words.insert(lang::get!(column.label).to_lowercase());
            }
        }
    }
    words.into_iter().collect()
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

fn said_apart(name: &str) -> impl Iterator<Item = (&str, &str)> {
    let inner = name.strip_suffix(')');

    name.match_indices(" (").filter_map(move |(at, _)| {
        let said = inner?.get(at + 2..)?;
        Some((&name[..at], said))
    })
}

fn without_number(name: &str) -> Option<&str> {
    let (base, number) = name.rsplit_once(" #")?;

    (!number.is_empty() && number.chars().all(|digit| digit.is_ascii_digit())).then_some(base)
}
