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
    items: Vec<Named>,
    by_key: HashMap<EntityKey, usize>,
    by_name: HashMap<String, Vec<usize>>,
    mark_names: HashMap<EntityKey, String>,
    place_words: Vec<String>,
}

#[derive(Clone)]
struct Named {
    key: EntityKey,
    label: String,
    lower_label: String,
    marks: Option<Marks>,
    kind: String,
    written: String,
    lower_written: String,
    numbered: bool,
}

type Marks = Vec<Option<String>>;

impl Named {
    fn new(key: EntityKey, label: String, marks: Option<Marks>) -> Self {
        Self {
            key,
            lower_label: label.to_lowercase(),
            written: label.clone(),
            label,
            marks,
            kind: key.entity_type.label().to_lowercase(),
            lower_written: String::new(),
            numbered: false,
        }
    }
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
        Names::build(self, &[])
    }
}

impl Names {
    fn build(graph: &Graph, coming: &[Coming]) -> Self {
        let mut items: Vec<_> = graph
            .keys()
            .map(|key| Named::new(key, graph.label(key), None))
            .collect();
        items.extend(coming.iter().map(|pending| {
            let marks = pending
                .marks
                .iter()
                .map(|mark| (!mark.is_empty()).then(|| mark.clone()))
                .collect();
            Named::new(
                coming_key(pending.kind, pending.line),
                pending.label.clone(),
                Some(marks),
            )
        }));

        let mut by_kind_and_label: HashMap<_, Vec<_>> = HashMap::new();
        for (index, item) in items.iter().enumerate() {
            by_kind_and_label
                .entry((item.key.entity_type, item.lower_label.clone()))
                .or_default()
                .push(index);
        }
        let groups: Vec<_> = by_kind_and_label
            .into_values()
            .filter(|group| group.len() > 1)
            .collect();
        let mut mark_names: HashMap<_, _> = items.iter().map(|item| (item.key, item.written.clone())).collect();
        if !groups.is_empty() {
            for _ in 0..8 {
                let mut changed = false;
                for group in &groups {
                    let marks: Vec<_> = group
                        .iter()
                        .map(|&index| {
                            let item = &items[index];
                            if Self::coming_line(item.key).is_some() {
                                item.marks.clone().unwrap_or_default()
                            } else {
                                graph.marks(&mark_names, item.key)
                            }
                        })
                        .collect();
                    let told = told_apart(&marks);
                    for ((&index, marks), told) in group.iter().zip(marks).zip(told) {
                        let item = &mut items[index];
                        let name = if told.is_empty() {
                            item.label.clone()
                        } else {
                            format!("{} ({})", item.label, told.join(", "))
                        };
                        changed |= name != item.written;
                        item.written = name;
                        item.marks = Some(marks);
                    }
                }
                if !changed {
                    break;
                }
                for &index in groups.iter().flatten() {
                    let item = &items[index];
                    mark_names.insert(item.key, item.written.clone());
                }
            }
        }

        tell_kinds_apart(&mut items);
        number_alike(&mut items);

        let mut names = Self {
            items,
            by_key: HashMap::new(),
            by_name: HashMap::new(),
            mark_names,
            place_words: place_words(),
        };
        names.index_from(0);
        names
    }

    fn index_from(&mut self, start: usize) {
        for (index, item) in self.items.iter_mut().enumerate().skip(start) {
            self.by_key.insert(item.key, index);
            item.lower_written = item.written.to_lowercase();
            self.by_name.entry(item.lower_label.clone()).or_default().push(index);
            if item.lower_written != item.lower_label {
                self.by_name.entry(item.lower_written.clone()).or_default().push(index);
            }
            if item.numbered
                && let Some(base) = without_number(&item.lower_written)
                && base != item.lower_label
            {
                self.by_name.entry(base.to_owned()).or_default().push(index);
            }
        }
    }

    pub(crate) fn refresh(&mut self, graph: &Graph) {
        if let Some(added) = self.new_unique_labels(graph) {
            let start = self.items.len();
            self.mark_names
                .extend(added.iter().map(|item| (item.key, item.label.clone())));
            self.items.extend(added);
            self.index_from(start);
            return;
        }
        *self = graph.names();
    }

    fn new_unique_labels(&self, graph: &Graph) -> Option<Vec<Named>> {
        if self.by_name.len() != self.items.len() || self.items.iter().any(|item| item.label != item.written) {
            return None;
        }
        let mut existing = 0;
        let mut added = Vec::new();
        let mut labels = HashSet::new();
        for key in graph.keys() {
            let label = graph.label(key);
            if let Some(&index) = self.by_key.get(&key) {
                if self.items[index].label != label {
                    return None;
                }
                existing += 1;
            } else {
                let item = Named::new(key, label, None);
                if self.by_name.contains_key(&item.lower_label) || !labels.insert(item.lower_label.clone()) {
                    return None;
                }
                added.push(item);
            }
        }
        (existing == self.items.len()).then_some(added)
    }

    pub fn of(&self, graph: &Graph, key: EntityKey) -> String {
        self.by_key
            .get(&key)
            .map_or_else(|| graph.label(key), |&index| self.items[index].written.clone())
    }

    /// Whether only a number tells this item apart from others with its label.
    pub fn is_numbered(&self, key: EntityKey) -> bool {
        self.by_key.get(&key).is_some_and(|&index| self.items[index].numbered)
    }

    pub fn coming_line(key: EntityKey) -> Option<usize> {
        (key.id >= COMING).then(|| (key.id - COMING) as usize)
    }

    /// Names that also hold the items this file will add.
    pub fn with_coming(&self, graph: &Graph, coming: &[Coming]) -> Names {
        if coming.is_empty() {
            return self.clone();
        }
        Self::build(graph, coming)
    }

    /// Every item of these kinds that any reading of the cell can mean.
    pub fn find(&self, graph: &Graph, entity_types: &[EntityType], name: &str) -> Found {
        let needle = name.trim().to_lowercase();
        if needle.is_empty() {
            return Found::Items(Vec::new());
        }

        let mut candidates: Vec<_> = std::iter::once(needle.as_str())
            .chain(said_apart(&needle).map(|(label, _)| label))
            .filter_map(|label| self.by_name.get(label))
            .flatten()
            .copied()
            .collect();
        candidates.sort_unstable();
        candidates.dedup();

        let mut hits = Vec::new();
        let mut only_numbered = true;
        for index in candidates {
            let item = &self.items[index];
            if entity_types.contains(&item.key.entity_type)
                && let Some(numbered) = self.fits(graph, item, &needle)
            {
                hits.push(item.key);
                only_numbered &= numbered;
            }
        }
        hits.sort_unstable();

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

    fn fits(&self, graph: &Graph, item: &Named, needle: &str) -> Option<bool> {
        let base = item.numbered.then(|| without_number(&item.lower_written)).flatten();
        if needle == item.lower_label || base == Some(needle) {
            return Some(false);
        }
        if needle == item.lower_written {
            return Some(item.numbered);
        }

        let mut marks = None;
        for (head, said) in said_apart(needle) {
            if head != item.lower_label && head != item.lower_written && base != Some(head) {
                continue;
            }
            if said == item.kind {
                return Some(false);
            }
            let marks = item
                .marks
                .as_ref()
                .unwrap_or_else(|| marks.get_or_insert_with(|| graph.marks(&self.mark_names, item.key)));
            if says_marks(said, marks, &self.place_words) {
                return Some(false);
            }
            if let Some((marks_and_close, kind)) = said.rsplit_once(" (")
                && kind == item.kind
                && let Some(said_marks) = marks_and_close.strip_suffix(')')
                && says_marks(said_marks, marks, &self.place_words)
            {
                return Some(false);
            }
        }
        None
    }
}

fn tell_kinds_apart(items: &mut [Named]) {
    let mut by_name = HashMap::new();
    let mut qualified = HashSet::new();
    for (index, item) in items.iter().enumerate() {
        let written = item.written.to_lowercase();
        by_name
            .entry(item.lower_label.clone())
            .or_insert_with(Vec::new)
            .push(index);
        if written != item.lower_label {
            by_name.entry(written).or_insert_with(Vec::new).push(index);
        }
    }
    for group in by_name.into_values() {
        let first = items[group[0]].key.entity_type;
        if group.iter().any(|&index| items[index].key.entity_type != first) {
            qualified.extend(group);
        }
    }
    for index in qualified {
        let item = &mut items[index];
        let kind = item.key.entity_type.label();
        item.written = format!("{} ({kind})", item.written);
    }
}

fn number_alike(items: &mut [Named]) {
    let mut by_written: HashMap<_, Vec<_>> = HashMap::new();
    for (index, item) in items.iter().enumerate() {
        by_written
            .entry((item.key.entity_type, item.written.to_lowercase()))
            .or_default()
            .push(index);
    }
    for mut group in by_written.into_values().filter(|group| group.len() > 1) {
        group.sort_unstable_by_key(|&index| items[index].key.id);
        for (number, index) in group.into_iter().enumerate() {
            let item = &mut items[index];
            item.written = format!("{} #{}", item.written, number + 1);
            item.numbered = true;
        }
    }
}

fn coming_key(kind: EntityType, line: usize) -> EntityKey {
    kind.key(COMING + line as u64)
}

impl Graph {
    fn marks(&self, written: &HashMap<EntityKey, String>, key: EntityKey) -> Marks {
        let form = self.form_of(key);

        name_columns(key.entity_type)
            .iter()
            .map(|column| {
                let text = match self.cell_naming(column, &form, &|linked| {
                    written.get(&linked).cloned().unwrap_or_else(|| self.label(linked))
                }) {
                    Value::Array(parts) => parts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
                    value => cell_text(column, &value),
                };
                name_mark(column, &text)
            })
            .collect()
    }
}

pub(crate) fn name_columns(kind: EntityType) -> Vec<Column> {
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

pub(crate) fn name_mark(column: &Column, text: &str) -> Option<String> {
    let words = lang::get!(column.label);
    let mark = if text.is_empty() {
        lang::get!(":column empty", column = words)
    } else {
        format!("{words} {text}")
    };
    (mark.chars().count() <= LONGEST_MARK && !mark.contains('\n')).then_some(mark)
}

fn told_apart(marks: &[Marks]) -> Vec<Vec<String>> {
    let mut said: Vec<Vec<String>> = vec![Vec::new(); marks.len()];
    let alike = |said: &[Vec<String>]| -> Vec<Vec<usize>> {
        let mut groups: HashMap<Vec<String>, Vec<usize>> = HashMap::new();
        for (index, said) in said.iter().enumerate() {
            let lowercase = said.iter().map(|mark| mark.to_lowercase()).collect();
            groups.entry(lowercase).or_default().push(index);
        }
        groups.into_values().filter(|group| group.len() > 1).collect()
    };

    let columns = (0..marks.first().map_or(0, Vec::len)).filter_map(|column| {
        marks
            .iter()
            .map(|item| item.get(column)?.as_ref())
            .collect::<Option<Vec<_>>>()
    });

    for column in columns {
        let groups = alike(&said);
        if groups.is_empty() {
            break;
        }
        for group in groups {
            let first = column[group[0]].to_lowercase();
            if group.iter().any(|&index| column[index].to_lowercase() != first) {
                for index in group {
                    said[index].push(column[index].clone());
                }
            }
        }
    }

    said
}

fn says_marks(said: &str, marks: &Marks, place_words: &[String]) -> bool {
    let forms: Vec<Vec<String>> = marks
        .iter()
        .flatten()
        .map(|mark| mark_forms(mark, place_words))
        .collect();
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
