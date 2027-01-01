//! What an AI can look up while it chats, and what it can propose.

use std::collections::BTreeMap;

use laravel::ai;
use serde::Serialize;
use serde_json::{Value, json};

use crate::ai::agents::{Assistant, ProposedChange};
use crate::ai::briefing::{
    describe, describe_admin_problem, describe_difference, describe_fields, describe_path, describe_problem,
    describe_zone, explain_problem,
};
use crate::ai::proposal::{NewItem, Proposal};
use crate::graph::{Coverage, Graph, Path, ProjectCost, admin_problems};
use crate::models::{
    Change, ComputeNode, DataStore, Domain, EntityKey, EntityType, Evaluation, EvaluationStatus, Finding, Monitor,
    MonitorStatus, Outage, RelationType, Role, Subscription,
};

/// How much of a long list an AI gets to read at once.
const MOST: usize = 100;

/// When at most this many items are found, everything about them is told right away.
const FEW: usize = 30;

/// How many changes and outages an AI can look back at.
const REMEMBERED: u64 = 50;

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
        "cost": sum_up(&graph.total_cost()),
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
    #[validate(min_items(1), max_items(30))]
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
/// and what providers and servers report, and the open findings of the latest evaluation. For an admin,
/// also what is wrong apart from the inventory: Layer8's own backups, and the places for backups that can't
/// be reached or are nearly full.
#[ai::tool]
pub async fn list_problems(assistant: &Assistant) -> laravel::Result<Value> {
    let graph = &assistant.graph();
    let mut problems = graph.problems(&graph.paths());
    problems.sort_by_key(|problem| problem.severity);
    let apart = match assistant.access.role {
        Role::Admin => admin_problems(graph).await?,
        Role::Editor | Role::Viewer => Vec::new(),
    };

    let differences = graph.compare().differences;
    let open = differences.iter().filter(|difference| difference.ignored_id.is_none());
    // The findings of an evaluation are about the whole inventory at once...
    let evaluation = match graph.sees_everything() {
        true => {
            Evaluation::query()
                .filter(Evaluation::status.eq(EvaluationStatus::Succeeded))
                .latest(Evaluation::started_at)
                .latest(Evaluation::id)
                .first()
                .await?
        }
        false => None,
    };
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

    let codes = problems.iter().map(|problem| problem.code);
    let meanings: BTreeMap<String, &str> = codes
        .chain(apart.iter().map(|problem| problem.code))
        .filter_map(|code| Some((json!(code).as_str()?.to_owned(), explain_problem(code)?)))
        .collect();

    Ok(json!({
        "what_problems_mean": meanings,
        "problems": shorten(problems.iter().map(describe_problem).collect()),
        "admin_problems": apart.iter().map(describe_admin_problem).collect::<Vec<_>>(),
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

/// Read the DNS of domains, with what every record is for, which ones contradict each other, and which ones
/// are left over. Without a changed_at_account, only the usual names were looked up in public DNS. A
/// place called server is a mail server of their own, such as the one of their hosting. The person
/// carries the clean-up out on /zone-checks?domain= with the number of the domain, where it can be undone.
#[ai::tool]
pub async fn review_dns(
    assistant: &Assistant,
    /// Registered domains such as example.com.
    #[validate(min_items(1), max_items(5))]
    domains: Vec<String>,
) -> Vec<Value> {
    let graph = &assistant.graph();
    let paths = graph.paths();

    domains
        .iter()
        .map(|name| {
            let name = name.trim().trim_end_matches('.').to_lowercase();
            let Some(domain) = graph.domains.iter().find(|domain| domain.name == name) else {
                return json!({ "name": name, "failure": "This domain isn't in the inventory." });
            };

            match graph.review_zone(domain, None, &paths) {
                Some(review) => describe_zone(domain, &review),
                None => json!({ "name": name, "failure": "Its DNS wasn't read yet. That's done on /zone-checks." }),
            }
        })
        .collect()
}

/// List all subscriptions with their price, when they expire, and what they pay for, together with the
/// costs per month in total, per project, and per client. Those in unpriced aren't in the amounts, because
/// their price or billing cycle isn't filled in.
#[ai::tool]
pub async fn list_costs(assistant: &Assistant) -> Value {
    let graph = &assistant.graph();
    let mut subscriptions: Vec<&Subscription> = graph.running_subscriptions().collect();
    subscriptions.sort_by_key(|subscription| (subscription.expires_on.is_none(), subscription.expires_on));

    let projects = graph.projects.iter().map(|project| {
        json!({ "item": EntityKey::from(project).to_string(), "name": project.name, "cost": sum_up(&graph.project_cost(project.id)) })
    });
    let clients = graph.clients.iter().map(|client| {
        json!({ "item": EntityKey::from(client).to_string(), "name": client.name, "cost": sum_up(&graph.client_cost(client.id)) })
    });

    json!({
        "today": graph.today,
        "total": sum_up(&graph.total_cost()),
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
        .filter(Outage::monitor_id.is_in(targets.iter().map(|target| target.monitor.id)))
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
            if let Some(key) = target.entity.or_else(|| graph.watched_by(target.monitor)) {
                let links = graph.operational_links(key);
                if let Some(url) = links.runbook_url {
                    monitor["runbook_url"] = json!(url);
                }
                if let Some(url) = links.incident_url {
                    monitor["incident_url"] = json!(url);
                }
            }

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

    let graph = assistant.graph();
    let seen = graph.history(&assistant.access).await?;
    let changes = query
        .filter(seen.rows())
        .latest(Change::changed_at)
        .latest(Change::id)
        .limit(REMEMBERED)
        .get()
        .await?;

    Ok(changes
        .into_iter()
        .map(|change| graph.told(change, seen.names(), &assistant.access))
        .map(|change| {
            json!({ "at": assistant.time(change.changed_at), "by": change.changed_by, "what": change.summary })
        })
        .collect())
}

/// List the fields and links that items of these types have, with what each of them takes. Do this before
/// proposing changes or new items.
#[ai::tool]
pub async fn list_fields(
    assistant: &Assistant,
    #[validate(min_items(1), max_items(24))] item_types: Vec<EntityType>,
) -> BTreeMap<EntityType, Value> {
    let describe = |item_type: EntityType| {
        let fields = item_type.new_fields();
        let needed = fields.iter().filter(|(name, _)| item_type.needs_to_know(name));
        let links = item_type.suggestible_relations().into_iter().map(
            |(link, targets)| json!({ "name": link, "leads_to": targets, "can_have_several": !link.is_exclusive() }),
        );

        json!({
            "needed_for_a_new_one": needed.map(|(name, _)| *name).collect::<Vec<_>>(),
            "fields": describe_fields(&assistant.graph(), &fields),
            "links": links.collect::<Vec<_>>(),
            "can_also_be_not_applicable": item_type.gaps(),
        })
    };

    item_types
        .into_iter()
        .map(|item_type| (item_type, describe(item_type)))
        .collect()
}

/// Propose new items and changes to items that exist, all together. Nothing is saved: the person sees them
/// under your answer, with a button for each and one for everything at once. Tells you what was refused and
/// why, so that you can correct just that part with another call.
#[ai::tool]
pub async fn propose_changes(
    assistant: &Assistant,
    /// Items that aren't in the inventory yet. They can point at each other.
    #[validate(max_items(100))]
    new_items: Option<Vec<NewItem>>,
    /// Changes to items that are in the inventory. They can point at new items.
    #[validate(max_items(100))]
    changes: Option<Vec<ProposedChange>>,
) -> Value {
    let graph = &assistant.graph();
    let mut proposal = Proposal::new(graph, &assistant.drafts());
    let (drafts, mut refused) = proposal.add(&new_items.unwrap_or_default());

    for change in changes.unwrap_or_default() {
        if let Err(rejection) = proposal.change(&change) {
            refused.push(json!({ "change": change, "reason": rejection.explain(graph) }));
        }
    }

    assistant.remember(&drafts);

    json!({ "new_items": drafts, "proposed": proposal.suggestions, "refused": refused })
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
        EntityType::Project => Some(("cost", sum_up(&graph.project_cost(key.id)))),
        EntityType::Client => Some(("cost", sum_up(&graph.client_cost(key.id)))),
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

fn sum_up(cost: &ProjectCost) -> Value {
    let monthly: BTreeMap<_, _> = cost
        .monthly
        .iter()
        .map(|(currency, sum)| (currency, sum.round(2)))
        .collect();
    let unpriced = cost
        .unpriced
        .iter()
        .map(|id| EntityType::Subscription.key(*id).to_string());

    json!({
        "monthly": monthly,
        "unpriced": unpriced.collect::<Vec<_>>(),
        "nearest_expiry": cost.nearest_expiry,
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
