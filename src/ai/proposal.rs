//! Turns what an AI wrote into new items and changes, or tells it why that isn't possible.

use std::collections::HashMap;

use laravel::ai::Schema;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ai::agents::ProposedChange;
use crate::ai::briefing::describe_kind;
use crate::graph::{Draft, DraftValue, FieldKind, Graph, Link, Report, Reports, amount, link_of};
use crate::models::{EntityKey, EntityType, RelationType, SuggestedAction, Suggestion};
use crate::support::urls;

/// What the name of a new item begins with where another one points at it.
const NEW: &str = "new:";

/// Something that isn't in the inventory yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Schema)]
pub struct NewItem {
    /// A short name of your own that begins with "new:", such as new:mail-server. Other new items and
    /// changes can use it as a key.
    pub name: String,
    pub item_type: EntityType,
    pub values: Vec<NewValue>,
}

/// A field of a new item with its value, or a link with the key of the item that it leads to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Schema)]
pub struct NewValue {
    /// The name of one of the fields or links that this type of item has.
    pub field: String,
    pub value: String,
}

/// Why something that was proposed isn't possible.
#[derive(Clone, Debug, PartialEq)]
pub enum Rejection {
    NoSuchItem,
    NoSuchField(EntityType),
    ChangedElsewhere,
    WrongValue(FieldKind),
    WrongLink(Vec<EntityType>),
    Needed,
    NothingToChange,
    /// Something else in the same proposal gives the field another value.
    Contradiction,
    Reported(Box<Report>),
}

pub struct Proposal<'a> {
    graph: &'a Graph,
    reports: Reports,
    /// The new items by name, including the ones that turned out to exist.
    new: HashMap<String, Link>,
    pub suggestions: Vec<Suggestion>,
}

impl Rejection {
    pub fn explain(&self, graph: &Graph) -> String {
        match self {
            Self::NoSuchItem => {
                "There is no item with this key. What isn't in the inventory yet has to be one of the new items.".into()
            }
            Self::NoSuchField(entity_type) => {
                let fields = entity_type.new_fields().into_iter().map(|(name, _)| name);
                let links = entity_type.suggestible_relations().into_keys().map(|link| link.name());
                let names: Vec<&str> = fields.chain(links).collect();

                format!("This type of item only has: {}.", names.join(", "))
            }
            Self::ChangedElsewhere => {
                "DNS records are changed on their own page, because their provider has to know too. Link to it.".into()
            }
            Self::WrongValue(kind) => format!(
                "This isn't a value that it takes, which is: {}.",
                describe_kind(graph, kind)
            ),
            Self::WrongLink(types) => {
                let types: Vec<&str> = types.iter().map(|entity_type| entity_type.name()).collect();

                format!("This can only lead to: {}.", types.join(", "))
            }
            Self::Needed => "This can't be empty.".into(),
            Self::NothingToChange => "It already is like this.".into(),
            Self::Contradiction => "Another change here gives it a different value. Propose only the right one.".into(),
            Self::Reported(report) => format!(
                "{source} reports {value} for this, and the next sync would put that back. When that is wrong, it \
                 has to be changed at {source} itself.",
                source = report.source,
                value = report.value.value,
            ),
        }
    }
}

impl<'a> Proposal<'a> {
    /// Starts with the drafts that were proposed right before, because changes can still point at them.
    pub fn new(graph: &'a Graph, drafts: &[Draft]) -> Self {
        let mut proposal = Self {
            graph,
            reports: graph.compare().reports,
            new: HashMap::new(),
            suggestions: Vec::new(),
        };

        for draft in drafts {
            proposal.introduce(draft);
        }

        proposal
    }

    pub fn change(&mut self, change: &ProposedChange) -> Result<(), Rejection> {
        let entity = self.graph.key(&change.item).ok_or(Rejection::NoSuchItem)?;
        let field = change.field.trim();

        if entity.entity_type == EntityType::DnsRecord {
            return Err(Rejection::ChangedElsewhere);
        }

        let suggestion = Suggestion {
            entity,
            field: field.to_owned(),
            action: change.action,
            value: self.changed_value(entity, field, change)?,
        };

        if self.suggestions.contains(&suggestion) {
            return Ok(());
        }
        if self.graph.is_done(&suggestion) {
            return Err(Rejection::NothingToChange);
        }
        if let Some(report) = self.graph.objection(&self.reports, &suggestion) {
            return Err(Rejection::Reported(Box::new(report.clone())));
        }
        if self.suggestions.iter().any(|other| suggestion.replaces(other)) {
            return Err(Rejection::Contradiction);
        }

        self.suggestions.push(suggestion);

        Ok(())
    }

    /// Prepares new items, which can point at each other in any order. What can't be used of them is
    /// returned with the reason.
    pub fn add(&mut self, items: &[NewItem]) -> (Vec<Draft>, Vec<Value>) {
        let mut refused = Vec::new();
        let mut waiting: Vec<(&NewItem, Draft)> = Vec::new();

        for item in items {
            let draft = Draft {
                name: Some(plain_name(&item.name)),
                entity_type: item.item_type,
                values: Vec::new(),
            };

            if waiting.iter().any(|(_, other)| other.name == draft.name) {
                refused.push(json!({ "item": item.name, "reason": "Another new item has the same name." }));
                continue;
            }

            self.introduce(&Draft {
                values: item.values.iter().map(NewValue::as_written).collect(),
                ..draft.clone()
            });
            waiting.push((item, draft));
        }

        // What exists after all can be what another one is recognized by...
        loop {
            for (item, draft) in &mut waiting {
                draft.values = self.values_of(item).into_iter().filter_map(Result::ok).collect();
            }

            let known = waiting.len();
            waiting.retain(|(item, draft)| {
                let Some(key) = self.graph.find_same(draft) else {
                    return true;
                };
                self.new
                    .extend(draft.name.clone().map(|name| (name, Link::Existing(key))));
                refused.push(json!({
                    "item": item.name,
                    "reason": format!("This is in the inventory already, as {key}. What points at it now leads there."),
                }));

                false
            });

            if waiting.len() == known {
                break;
            }
        }

        for (item, draft) in &waiting {
            for (value, read) in item.values.iter().zip(self.values_of(item)) {
                if let Err(refusal) = read {
                    let reason = refusal.explain(self.graph);
                    refused.push(json!({ "item": item.name, "field": value.field, "reason": reason }));
                }
            }

            if let Some(field) = self.graph.unclear_place(draft) {
                let reason = "More than one in the inventory fits this. Ask which one is meant.";
                refused.push(json!({ "item": item.name, "field": field, "reason": reason }));
            }

            let fields = item.item_type.new_fields();
            let needed = fields.iter().filter(|(field, _)| item.item_type.needs_to_know(field));

            for (field, _) in needed.filter(|(field, _)| draft.values.iter().all(|value| value.field != *field)) {
                let reason = "It can't be saved without this. Ask what it is when you don't know.";
                refused.push(json!({ "item": item.name, "field": field, "reason": reason }));
            }
        }

        (waiting.into_iter().map(|(_, draft)| draft).collect(), refused)
    }

    /// Lets others point at a new item.
    fn introduce(&mut self, draft: &Draft) {
        let Some(name) = &draft.name else { return };
        let label = draft
            .values
            .iter()
            .find(|value| draft.entity_type.needs_to_know(&value.field) && link_of(&value.value).is_none())
            .and_then(|value| value.value.as_str())
            .unwrap_or(name);
        let link = Link::New {
            new: name.clone(),
            entity_type: draft.entity_type,
            label: label.to_owned(),
        };

        self.new.insert(name.clone(), link);
    }

    fn values_of(&self, item: &NewItem) -> Vec<Result<DraftValue, Rejection>> {
        item.values
            .iter()
            .map(|new| {
                let field = new.field.trim();

                Ok(DraftValue {
                    field: field.to_owned(),
                    value: self.read(item.item_type, field, &new.value)?,
                })
            })
            .collect()
    }

    fn changed_value(&self, entity: EntityKey, field: &str, change: &ProposedChange) -> Result<Value, Rejection> {
        let entity_type = entity.entity_type;
        let is_field = entity_type.suggestible_fields().iter().any(|(name, _)| *name == field);
        let is_link = entity_type
            .suggestible_relations()
            .keys()
            .any(|link| link.name() == field);
        let is_gap = change.action == SuggestedAction::NotApplicable && entity_type.gaps().contains(&field);

        if !is_field && !is_link && !is_gap {
            return Err(Rejection::NoSuchField(entity_type));
        }

        let is_cleared = match change.action {
            SuggestedAction::Set => false,
            SuggestedAction::Remove => is_field,
            SuggestedAction::NotApplicable => true,
        };

        if !is_cleared {
            let value = self.read(entity_type, field, &change.value)?;

            return match link_of(&value) {
                Some(Link::Existing(key)) if key == entity => Err(Rejection::NoSuchItem),
                _ => Ok(value),
            };
        }

        if entity_type.needs(field) {
            Err(Rejection::Needed)
        } else {
            Ok(Value::Null)
        }
    }

    /// Turns text into the value of a field, or into what a link leads to.
    fn read(&self, entity_type: EntityType, field: &str, text: &str) -> Result<Value, Rejection> {
        let text = text.trim();
        let link = |types: &[EntityType]| {
            let link = self.link(text).ok_or(Rejection::NoSuchItem)?;
            let (Link::Existing(EntityKey { entity_type, .. }) | Link::New { entity_type, .. }) = &link;

            if types.contains(entity_type) {
                Ok(json!(link))
            } else {
                Err(Rejection::WrongLink(types.to_vec()))
            }
        };

        if let Some(types) =
            RelationType::named(field).and_then(|link| entity_type.suggestible_relations().remove(&link))
        {
            return link(&types);
        }

        let mut fields = entity_type.new_fields().into_iter();
        let (_, kind) = fields
            .find(|(name, _)| *name == field)
            .ok_or(Rejection::NoSuchField(entity_type))?;
        let value = match &kind {
            FieldKind::Text => (!text.is_empty()).then(|| json!(text)),
            FieldKind::HttpLink => urls::parse_http_link(text).ok().map(|url| json!(url)),
            FieldKind::Number(range) => {
                let number = text.parse().ok().filter(|number| range.contains(number));

                number.map(|number| json!(number))
            }
            FieldKind::Amount => amount(text),
            FieldKind::Date => text.parse::<Date>().ok().map(|date| json!(date)),
            FieldKind::YesNo => text.parse::<bool>().ok().map(|answer| json!(answer)),
            FieldKind::Choice(choices) => choices.iter().any(|choice| choice == text).then(|| json!(text)),
            FieldKind::Kind(category) => (self.graph.known_kinds(category, text) == [text]).then(|| json!(text)),
            FieldKind::Kinds(category) => {
                let kinds = self.graph.known_kinds(category, text);

                (!kinds.is_empty()).then(|| json!(kinds.join(",")))
            }
            FieldKind::Entity(entity_type) => return link(&[*entity_type]),
        };

        value.ok_or(Rejection::WrongValue(kind))
    }

    fn link(&self, text: &str) -> Option<Link> {
        match text.strip_prefix(NEW) {
            Some(_) => self.new.get(&plain_name(text)).cloned(),
            None => self.graph.key(text).map(Link::Existing),
        }
    }
}

impl NewValue {
    fn as_written(&self) -> DraftValue {
        DraftValue {
            field: self.field.trim().to_owned(),
            value: json!(self.value.trim()),
        }
    }
}

fn plain_name(name: &str) -> String {
    let name = name.trim();

    name.strip_prefix(NEW).unwrap_or(name).to_lowercase()
}
