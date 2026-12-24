use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use laravel::prelude::*;
use laravel::time::Timestamp;
use serde_json::{Map, Value, json};

use crate::graph::{Difference, FieldKind, Graph, Path, Problem};
use crate::models::{ComputeNode, Domain, EntityKey, EntityType, Finding, Lifecycle};

/// What an AI has no use for, or has no business knowing.
const WITHHELD: [&str; 10] = [
    "id",
    "slug",
    "lifecycle",
    "attributes",
    "access_how",
    "payment_method",
    "renewal_url",
    "manage_url",
    "provider_ref",
    "contact_pic",
];

/// The fields that every type of item has.
const SHARED: [&str; 3] = ["lifecycle", "notes", "tags"];

/// Describes the whole inventory to an AI, together with what is already known to be wrong with it.
pub fn brief(graph: &Graph, edited: &HashMap<EntityKey, Timestamp>, dismissed: &[Finding]) -> String {
    let paths = graph.paths();
    let comparison = graph.compare();
    let mut text = format!("Today is {}.\n", graph.today);

    section(
        &mut text,
        &format!(
            "Fields and links that a change may use, by type (every type also has notes, tags, and lifecycle: {})",
            json!(Lifecycle::VARIANTS)
        ),
        EntityType::all()
            .filter(|entity_type| !entity_type.suggestible_fields().is_empty())
            .map(|entity_type| {
                let mut fields = describe_fields(graph, &entity_type.suggestible_fields());
                fields.retain(|name, _| !SHARED.contains(&name.as_str()));

                json!({ "type": entity_type, "fields": fields, "links": entity_type.suggestible_relations() })
            }),
    );
    section(
        &mut text,
        "Items (they are active unless their lifecycle says otherwise, sizes are in bytes)",
        graph.keys().filter_map(|key| {
            let mut item = describe(graph, key)?;

            if let Some(confirmation) = comparison.confirmed.get(&key) {
                item.insert("confirmed_by_provider".to_owned(), json!(confirmation.source));
            }
            if let Some(at) = edited.get(&key) {
                item.insert("last_edited".to_owned(), json!(at.strftime("%Y-%m-%d").to_string()));
            }

            Some(Value::Object(item))
        }),
    );
    section(&mut text, "The way that requests take", paths.iter().map(describe_path));
    section(
        &mut text,
        "Known problems",
        graph.problems(&paths).iter().map(describe_problem),
    );
    section(
        &mut text,
        "Differences with what providers and servers report",
        comparison
            .differences
            .iter()
            .filter(|difference| difference.ignored_id.is_none())
            .map(describe_difference),
    );
    section(
        &mut text,
        "Findings that the owner dismissed",
        dismissed
            .iter()
            .map(|finding| json!({ "title": finding.title, "items": names(&finding.entities.0) })),
    );

    text
}

/// Adds one line of JSON for everything in a list.
fn section(text: &mut String, title: &str, lines: impl IntoIterator<Item = Value>) {
    let _ = write!(text, "\n## {title}\n");

    for line in lines {
        let _ = writeln!(text, "{line}");
    }
}

pub fn describe_fields(graph: &Graph, fields: &[(&str, FieldKind)]) -> Map<String, Value> {
    fields
        .iter()
        .map(|(name, kind)| ((*name).to_owned(), describe_kind(graph, kind)))
        .collect()
}

fn describe_kind(graph: &Graph, kind: &FieldKind) -> Value {
    match kind {
        FieldKind::Text => json!("text"),
        FieldKind::Number(range) => json!(format!("number from {} to {}", range.start(), range.end())),
        FieldKind::Amount => json!("amount without a currency, such as 150000"),
        FieldKind::Date => json!("date, such as 2027-01-31"),
        FieldKind::YesNo => json!("true or false"),
        FieldKind::Choice(choices) => json!(choices),
        FieldKind::Kind(category) => graph
            .kinds
            .iter()
            .filter(|known| known.category == *category)
            .map(|known| known.kind.as_str())
            .collect(),
        FieldKind::Entity(entity_type) => json!(format!("key of {}", entity_type.name())),
    }
}

/// Everything that an AI may know about an item by itself.
pub fn describe(graph: &Graph, key: EntityKey) -> Option<Map<String, Value>> {
    let row = graph.row(key)?.as_object()?;
    let label = json!(graph.label(key));
    let mut item = Map::from_iter([("key".to_owned(), json!(key.to_string()))]);

    for (field, value) in row {
        if !is_blank(value) && !field.ends_with("_id") && !WITHHELD.contains(&field.as_str()) {
            item.insert(field.clone(), value.clone());
        }
    }

    if !item.values().any(|value| value == &label) {
        item.insert("label".to_owned(), label);
    }

    if graph.lifecycle(key) != Some("active") {
        item.insert("lifecycle".to_owned(), row["lifecycle"].clone());
    }
    if let Some(address) = row["attributes"].get("recorded_public_ip") {
        item.insert("recorded_public_ip".to_owned(), address.clone());
    }

    let mut links: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for edge in graph.edges_from(key).filter(|edge| !item.contains_key(edge.via)) {
        links.entry(edge.via).or_default().push(edge.to.to_string());
    }
    item.extend(
        links
            .into_iter()
            .map(|(via, targets)| (via.to_owned(), json!(targets.join(", ")))),
    );

    let not_applicable = graph.not_applicable(key);
    if !not_applicable.is_empty() {
        item.insert("not_applicable".to_owned(), json!(not_applicable));
    }

    match key.entity_type {
        EntityType::ComputeNode => {
            let server = graph.find::<ComputeNode>(key.id);

            if let Some(known) = server.and_then(|server| graph.specs(server)) {
                item.insert("specs".to_owned(), json!(known.specs));
            }
        }
        EntityType::Domain => {
            let domain = graph.find::<Domain>(key.id);

            if let Some(route) = domain.and_then(|domain| graph.mail_route(domain)) {
                item.insert(
                    "email".to_owned(),
                    json!({ "arrives_at": route.arrivals, "read_at": route.mailbox, "is_detour": route.is_detour }),
                );
            }
        }
        _ => {}
    }

    Some(item)
}

pub fn describe_path(path: &Path) -> Value {
    let steps: Vec<String> = path
        .steps
        .iter()
        .map(|step| {
            let detail = step.detail.as_deref().map(|detail| format!(" ({detail})"));
            let note = step.note.map(|note| format!(" [{}]", json!(note)));

            format!(
                "{} {}{}{}",
                json!(step.kind),
                step.label,
                detail.unwrap_or_default(),
                note.unwrap_or_default()
            )
            .replace('"', "")
        })
        .collect();

    json!({
        "item": EntityType::Subdomain.key(path.subdomain_id).to_string(),
        "host": path.host,
        "status": path.status,
        "steps": steps.join(" > "),
    })
}

pub fn describe_problem(problem: &Problem) -> Value {
    json!({
        "code": problem.code,
        "severity": problem.severity,
        "item": problem.entity.to_string(),
        "name": problem.label,
        "host": problem.host,
        "about": problem.values,
    })
}

pub fn describe_difference(difference: &Difference) -> Value {
    json!({
        "kind": difference.kind,
        "type": difference.entity_type,
        "item": difference.entity.map(|key| key.to_string()),
        "name": difference.label,
        "field": difference.field,
        "recorded": difference.recorded,
        "reported": difference.observed,
        "by": difference.source,
    })
}

fn names(keys: &[EntityKey]) -> Vec<String> {
    keys.iter().map(EntityKey::to_string).collect()
}

fn is_blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(list) => list.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    }
}
