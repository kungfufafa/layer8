//! What an AI can look up while it chats, and what it can propose.

use std::collections::BTreeMap;

use laravel::ai::{self, Schema};
use laravel::numeric::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ai::agents::{Assistant, ProposedChange};
use crate::ai::briefing::{describe, describe_difference, describe_fields, describe_path, describe_problem};
use crate::graph::{Coverage, Graph, Path};
use crate::models::{
    Change, ComputeNode, DataStore, Domain, EntityKey, EntityType, Evaluation, EvaluationStatus, Finding, Monitor,
    MonitorStatus, Outage, RelationType, Subscription,
};

/// How much of a long list an AI gets to read at once.
const MOST: usize = 100;

/// When at most this many items are found, everything about them is told right away.
const FEW: usize = 8;

/// How many changes and outages an AI can look back at.
const REMEMBERED: u64 = 50;

/// A field of a new item with its value, or a link with the key of the item that it leads to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Schema)]
pub struct NewValue {
    /// The name of one of the fields or links that this type of item has.
    pub field: String,
    pub value: String,
}

/// See which page the person has open right now, which item is open on it, and what day it is.
#[ai::tool]
pub async fn get_current_page(assistant: &Assistant) -> Value {
    let paths = assistant.graph().paths();

    json!({
        "today": assistant.graph().today,
        "page": assistant.page,
        "open_item": assistant.item.and_then(|key| look_at(assistant, key, &paths)),
    })
}

/// Get a summary of the whole inventory: how many items of every type there are, how the hosts, monitors,
/// and problems are doing, and what everything costs per month.
#[ai::tool]
pub async fn get_overview(assistant: &Assistant) -> Value {
    let graph = &assistant.graph();
    let paths = graph.paths();
    let problems = graph.problems(&paths);
    let differences = graph.compare().differences;
    let targets = graph.targets();

    json!({
        "today": graph.today,
        "items": count(graph.keys().map(|key| key.entity_type)),
        "hosts": count(paths.iter().map(|path| path.status)),
        "problems": count(problems.iter().map(|problem| problem.severity)),
        "differences_with_providers": differences.iter().filter(|difference| difference.ignored_id.is_none()).count(),
        "monitors": count(targets.iter().map(|target| target.monitor.status)),
        "cost_per_month": monthly_total(graph),
    })
}

/// Search the inventory for items by name, address, provider, or anything else that is recorded about
/// them or that they're linked to. Leave both parameters empty to list everything.
#[ai::tool]
pub async fn find_items(
    assistant: &Assistant,
    /// Only items of this type.
    item_type: Option<EntityType>,
    /// Words that all have to occur, such as a part of a name or an IP address.
    text: Option<String>,
) -> Value {
    let graph = &assistant.graph();
    let words: Vec<String> = text
        .unwrap_or_default()
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let found: Vec<EntityKey> = graph
        .keys()
        .filter(|key| item_type.is_none_or(|item_type| key.entity_type == item_type))
        .filter(|key| words.is_empty() || mentions(graph, *key, &words))
        .collect();

    if found.len() <= FEW {
        let items: Vec<Value> = found
            .iter()
            .filter_map(|key| Some(Value::Object(describe(graph, *key)?)))
            .collect();

        return json!({ "total": found.len(), "items": items });
    }

    let items: Vec<Value> = found
        .iter()
        .take(MOST)
        .map(|key| {
            json!({
                "key": key.to_string(),
                "name": graph.label(*key),
                "lifecycle": graph.lifecycle(*key).filter(|lifecycle| *lifecycle != "active"),
            })
        })
        .collect();

    json!({ "total": found.len(), "items": items })
}

/// Look closely at items: everything that is recorded, what they're linked to in both directions, which
/// hosts go through them, what they cost, how they're doing, and what is wrong with them.
#[ai::tool]
pub async fn look_at_items(
    assistant: &Assistant,
    /// The keys of the items, such as compute_node:3.
    #[validate(min_items(1), max_items(10))]
    keys: Vec<String>,
) -> Vec<Value> {
    let paths = assistant.graph().paths();
    let look = |text: &String| {
        let item = assistant
            .graph()
            .key(text)
            .and_then(|key| look_at(assistant, key, &paths));

        item.unwrap_or_else(|| json!({ "key": text, "error": "There is no item with this key." }))
    };

    keys.iter().map(look).collect()
}

/// List hosts with the way that their requests take, from DNS to the server, and whether that is complete.
#[ai::tool]
pub async fn list_hosts(
    assistant: &Assistant,
    /// Only hosts whose name or way contains this, such as a domain or the name of a server.
    text: Option<String>,
) -> Value {
    let text = text.unwrap_or_default().trim().to_lowercase();
    let mut hosts: Vec<Value> = assistant.graph().paths().iter().map(describe_path).collect();
    hosts.retain(|host| host.to_string().to_lowercase().contains(&text));

    shorten(hosts)
}

/// List what is wrong or risky right now: problems that Layer8 found, differences between the inventory
/// and what providers and servers report, and the open findings of the latest evaluation.
#[ai::tool]
pub async fn list_problems(assistant: &Assistant) -> laravel::Result<Value> {
    let graph = &assistant.graph();
    let mut problems = graph.problems(&graph.paths());
    problems.sort_by_key(|problem| problem.severity);

    let differences = graph.compare().differences;
    let open = differences.iter().filter(|difference| difference.ignored_id.is_none());
    let evaluation = Evaluation::query()
        .filter(Evaluation::status.eq(EvaluationStatus::Succeeded))
        .latest(Evaluation::started_at)
        .latest(Evaluation::id)
        .first()
        .await?;
    let findings = match &evaluation {
        Some(evaluation) => {
            Finding::query()
                .filter(Finding::evaluation_id.eq(evaluation.id) & Finding::dismissed_at.is_null())
                .order_by(Finding::id)
                .get()
                .await?
        }
        None => Vec::new(),
    };

    Ok(json!({
        "problems": shorten(problems.iter().map(describe_problem).collect()),
        "differences": shorten(open.map(describe_difference).collect()),
        "evaluated_at": evaluation.and_then(|evaluation| assistant.time(evaluation.started_at)),
        "findings": findings
            .iter()
            .map(|finding| {
                json!({
                    "severity": finding.severity,
                    "title": finding.title,
                    "explanation": finding.explanation,
                    "items": finding.entities.0.iter().map(EntityKey::to_string).collect::<Vec<_>>(),
                })
            })
            .collect::<Vec<_>>(),
    }))
}

/// List all subscriptions with their price, when they expire, and what they pay for, together with the
/// costs per month in total, per project, and per client.
#[ai::tool]
pub async fn list_costs(assistant: &Assistant) -> Value {
    let graph = &assistant.graph();
    let mut subscriptions: Vec<&Subscription> = graph.running_subscriptions().collect();
    subscriptions.sort_by_key(|subscription| (subscription.expires_on.is_none(), subscription.expires_on));

    let projects = graph.projects.iter().map(|project| {
        json!({ "item": EntityKey::from(project).to_string(), "name": project.name, "cost": graph.project_cost(project.id) })
    });
    let clients = graph.clients.iter().map(|client| {
        json!({ "item": EntityKey::from(client).to_string(), "name": client.name, "cost": graph.client_cost(client.id) })
    });

    json!({
        "today": graph.today,
        "total_per_month": monthly_total(graph),
        "projects": projects.collect::<Vec<_>>(),
        "clients": clients.collect::<Vec<_>>(),
        "subscriptions": shorten(subscriptions.into_iter().map(|subscription| bill(graph, subscription)).collect()),
    })
}

/// List everything that is checked every minute, with whether it's up or down, and the latest outages.
#[ai::tool]
pub async fn list_monitors(assistant: &Assistant) -> laravel::Result<Value> {
    let graph = assistant.graph();
    let targets = graph.targets();
    let name_of = |monitor_id| {
        let target = targets.iter().find(|target| target.monitor.id == monitor_id);

        target.map(|target| target.name.as_str())
    };
    let outages = Outage::query()
        .latest(Outage::started_at)
        .limit(REMEMBERED)
        .get()
        .await?;
    let mut monitors: Vec<Value> = targets
        .iter()
        .map(|target| {
            let mut monitor = health(assistant, target.monitor);
            monitor["name"] = json!(target.name);
            monitor["item"] = json!(target.entity.map(|key| key.to_string()));

            monitor
        })
        .collect();
    monitors.sort_by_key(|monitor| monitor["status"] != json!(MonitorStatus::Down));

    Ok(json!({
        "monitors": shorten(monitors),
        "outages": outages
            .iter()
            .filter_map(|outage| {
                Some(json!({
                    "name": name_of(outage.monitor_id)?,
                    "reason": outage.reason,
                    "from": assistant.time(outage.started_at),
                    "until": outage.ended_at.and_then(|at| assistant.time(at)),
                }))
            })
            .collect::<Vec<_>>(),
    }))
}

/// List all data stores with how they're backed up, how the latest backup went, and when one was last
/// restored to try it out.
#[ai::tool]
pub async fn list_backups(assistant: &Assistant) -> Value {
    shorten(
        assistant
            .graph()
            .data_stores
            .iter()
            .map(|store| back_up(assistant, store))
            .collect(),
    )
}

/// List the latest changes to the inventory, with who made them.
#[ai::tool]
pub async fn list_changes(
    assistant: &Assistant,
    /// The key of an item, to list only its own changes.
    item: Option<String>,
) -> laravel::Result<Value> {
    let mut query = Change::query();

    if let Some(text) = item {
        let Some(key) = assistant.graph().key(&text) else {
            return Err(no_item(&text));
        };
        query = query.filter(Change::entity_type.eq(key.entity_type) & Change::entity_id.eq(key.id));
    }

    let changes = query
        .latest(Change::changed_at)
        .latest(Change::id)
        .limit(REMEMBERED)
        .get()
        .await?;

    Ok(changes
        .iter()
        .map(|change| {
            json!({ "at": assistant.time(change.changed_at), "by": change.changed_by, "what": change.summary })
        })
        .collect())
}

/// List the fields and links that items of a type have, with what each of them takes. Do this before
/// proposing a change or a new item.
#[ai::tool]
pub async fn list_fields(assistant: &Assistant, item_type: EntityType) -> Value {
    let fields = item_type.new_fields();
    let required = fields.iter().filter(|(name, _)| item_type.needs(name));

    json!({
        "required": required.map(|(name, _)| *name).collect::<Vec<_>>(),
        "fields": describe_fields(&assistant.graph(), &fields),
        "links": item_type.suggestible_relations(),
    })
}

/// Propose changes to items that exist. Nothing is saved: the person sees each change with a button to
/// apply it.
#[ai::tool]
pub async fn propose_changes(
    assistant: &Assistant,
    #[validate(min_items(1), max_items(50))] changes: Vec<ProposedChange>,
) -> Value {
    let graph = &assistant.graph();
    let mut proposed = Vec::new();
    let mut refused = Vec::new();

    for change in changes {
        let key = graph.key(&change.item);
        let suggestion = key.and_then(|key| graph.suggest(key, &change.field, change.action, &change.value));

        match (key, suggestion) {
            (_, Some(suggestion)) if proposed.contains(&suggestion) => {}
            (_, Some(suggestion)) => proposed.push(suggestion),
            (None, _) => refused.push(json!({ "change": change, "reason": "There is no item with this key." })),
            (Some(_), None) => refused.push(json!({
                "change": change,
                "reason": "It already is like this, or this type of item has no such field, or not with this value.",
            })),
        }
    }

    json!({ "proposed": proposed, "refused": refused })
}

/// Prepare the form of a new item. Nothing is saved: the person gets a button that opens the form with
/// these values filled in.
#[ai::tool]
pub async fn propose_item(
    assistant: &Assistant,
    item_type: EntityType,
    #[validate(min_items(1), max_items(50))] values: Vec<NewValue>,
) -> Value {
    let given = values.iter().map(|new| (new.field.as_str(), new.value.as_str()));
    let draft = assistant.graph().draft(item_type, given);
    let is_used = |field: &str| draft.values.iter().any(|value| value.field == field);
    let refused: Vec<&str> = values
        .iter()
        .map(|new| new.field.as_str())
        .filter(|field| !is_used(field))
        .collect();

    json!({ "draft": draft, "refused_fields": refused })
}

fn look_at(assistant: &Assistant, key: EntityKey, paths: &[Path]) -> Option<Value> {
    let graph = &assistant.graph();
    let mut item = describe(graph, key)?;
    let connections = graph.connections(key);
    let linked = |is_outgoing| -> Vec<Value> {
        connections
            .iter()
            .filter(|connection| connection.outgoing == is_outgoing)
            .take(MOST)
            .map(|connection| {
                let other = connection.entity;

                json!({ "via": connection.via, "item": other.to_string(), "name": graph.label(other) })
            })
            .collect()
    };
    let is_on_the_way = |path: &&Path| {
        path.reached.contains(&key) || (key.entity_type == EntityType::ComputeNode && path.servers.contains(&key.id))
    };
    let projects = graph.effective_projects(key).ids;

    item.insert("points_at".to_owned(), json!(linked(true)));
    item.insert("pointed_at_by".to_owned(), json!(linked(false)));
    item.insert(
        "projects".to_owned(),
        projects
            .iter()
            .map(|id| graph.label(EntityType::Project.key(*id)))
            .collect(),
    );
    item.insert(
        "hosts_that_use_it".to_owned(),
        paths
            .iter()
            .filter(is_on_the_way)
            .map(|path| path.host.as_str())
            .collect(),
    );
    item.insert(
        "problems".to_owned(),
        graph
            .problems(paths)
            .iter()
            .filter(|problem| problem.entity == key)
            .map(describe_problem)
            .collect(),
    );

    if let Some(monitor) = graph.monitor_of(key) {
        item.insert("monitor".to_owned(), health(assistant, monitor));
    }

    let more = match key.entity_type {
        EntityType::Subdomain => paths
            .iter()
            .find(|path| path.subdomain_id == key.id)
            .map(|path| ("way", describe_path(path))),
        EntityType::Domain => graph.find::<Domain>(key.id).map(|domain| {
            let care = graph.domain_care(domain);
            let registration = json!({
                "registrar": care.registrar,
                "registered_on": care.registered_on,
                "dns_at": care.dns_host,
                "expires_on": care.expires_on,
                "days_left": care.expires_on.map(|date| graph.days_left(date)),
                "auto_renew": care.auto_renew,
                "price_per_year": graph.domain_price(domain),
                "nameservers_match_dns_host": care.nameservers_match,
            });

            ("registration", registration)
        }),
        EntityType::Subscription => graph
            .find::<Subscription>(key.id)
            .map(|subscription| ("billing", bill(graph, subscription))),
        EntityType::ComputeNode => graph.find::<ComputeNode>(key.id).map(|server| {
            let coverage = match graph.coverage(server) {
                Coverage::SelfOwned => "their own machine",
                Coverage::Covered => "a subscription of its own",
                Coverage::Inherited => "whatever pays for the server that it runs on",
                Coverage::Unknown => "unknown",
            };

            ("paid_by", json!(coverage))
        }),
        EntityType::DataStore => graph
            .find::<DataStore>(key.id)
            .map(|store| ("backups", back_up(assistant, store))),
        EntityType::Project => Some(("cost", json!(graph.project_cost(key.id)))),
        EntityType::Client => Some(("cost", json!(graph.client_cost(key.id)))),
        _ => None,
    };
    item.extend(more.map(|(name, value)| (name.to_owned(), value)));

    Some(Value::Object(item))
}

/// Whether everything that is said about an item, or the names of what it points at, contain these words.
fn mentions(graph: &Graph, key: EntityKey, words: &[String]) -> bool {
    let mut text = graph.label(key);

    if let Some(item) = describe(graph, key) {
        text.push_str(&Value::Object(item).to_string());
    }
    for edge in graph.edges_from(key) {
        text.push(' ');
        text.push_str(&graph.label(edge.to));
    }

    let text = text.to_lowercase();

    words.iter().all(|word| text.contains(word))
}

fn health(assistant: &Assistant, monitor: &Monitor) -> Value {
    json!({
        "status": monitor.status,
        "is_paused": monitor.is_paused,
        "since": monitor.changed_at.and_then(|at| assistant.time(at)),
        "failure": monitor.failure,
        "response_ms": monitor.response_ms,
        "certificate_expires_at": monitor.certificate_expires_at.and_then(|at| assistant.time(at)),
    })
}

fn bill(graph: &Graph, subscription: &Subscription) -> Value {
    let key = EntityKey::from(subscription);
    let billing = graph.billing(subscription);
    let name = |key: EntityKey| graph.label(key);

    json!({
        "item": key.to_string(),
        "name": subscription.plan_name,
        "provider": subscription.provider_id.map(|id| name(EntityType::Provider.key(id))),
        "kind": subscription.service_kind,
        "price": subscription.price,
        "currency": subscription.currency,
        "cycle": subscription.billing_cycle,
        "per_month": billing.monthly,
        "expires_on": subscription.expires_on,
        "days_left": billing.days_left,
        "auto_renew": subscription.auto_renew,
        "pays_for": graph.related(key, RelationType::Covers).map(name).collect::<Vec<_>>(),
        "projects": billing
            .shares
            .iter()
            .map(|share| name(EntityType::Project.key(share.project_id)))
            .collect::<Vec<_>>(),
    })
}

fn back_up(assistant: &Assistant, store: &DataStore) -> Value {
    let graph = &assistant.graph();
    let plans = graph.backup_plans.iter().filter(|plan| plan.data_store_id == store.id);
    let plans: Vec<Value> = plans
        .map(|plan| {
            let finished = graph
                .finished_backups
                .iter()
                .find(|backup| backup.backup_plan_id == plan.id);
            let tested = graph
                .tested_backups
                .iter()
                .find(|backup| backup.backup_plan_id == plan.id);

            json!({
                "schedule": plan.schedule(),
                "keeps_days": plan.keep_days,
                "latest": finished.map(|backup| json!({
                    "status": backup.status,
                    "at": assistant.time(backup.started_at),
                    "failure": backup.failure,
                })),
                "latest_restore_test": tested.map(|backup| json!({
                    "at": backup.tested_at.and_then(|at| assistant.time(at)),
                    "failure": backup.test_failure,
                })),
            })
        })
        .collect();

    json!({
        "item": EntityKey::from(store).to_string(),
        "name": store.name,
        "made_by_layer8": plans,
        "recorded_schedule": store.backup_schedule,
        "recorded_target": store.backup_target,
        "recorded_restore_test": store.last_restore_test,
    })
}

fn monthly_total(graph: &Graph) -> BTreeMap<&str, Decimal> {
    let mut total: BTreeMap<&str, Decimal> = BTreeMap::new();

    for subscription in graph.running_subscriptions() {
        if let Some(price) = subscription.monthly_price() {
            *total.entry(&subscription.currency).or_default() += price;
        }
    }

    total
        .into_iter()
        .map(|(currency, sum)| (currency, sum.round(2)))
        .collect()
}

fn count(values: impl Iterator<Item: Serialize>) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();

    for value in values {
        *counts
            .entry(json!(value).as_str().unwrap_or_default().to_owned())
            .or_default() += 1;
    }

    counts
}

fn shorten(mut list: Vec<Value>) -> Value {
    let total = list.len();
    list.truncate(MOST);

    json!({ "total": total, "shown": list })
}

fn no_item(key: &str) -> laravel::Error {
    laravel::abort_with(404, format!("There is no item {key}."))
}
