//! The whole inventory in memory, which paths, inherited projects, costs, and problems are derived
//! from.

mod access;
mod addresses;
mod billing;
mod certificates;
mod columns;
mod differences;
mod edge;
mod excerpt;
mod exposure;
mod facts;
mod fields;
mod history;
mod interruptions;
mod labels;
mod mail;
mod maintenance;
mod monitoring;
mod names;
mod paths;
mod problems;
mod projects;
mod renewals;
mod resilience;
mod said;
mod suggestions;
mod trace;
mod zones;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::pin::Pin;
use std::sync::Arc;

use laravel::db;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::{
    App, Backup, BackupCopy, BackupPlan, BackupStatus, Certificate, Change, Check, Child, Client, ComputeNode,
    DataResource, DataStore, Deployment, DnsRecord, Domain, EntityKey, EntityType, Environment, ExternalService,
    FieldMeta, FieldState, GraphKind, GraphSetting, Heartbeat, Hop, HopListener, HopRule, IgnoredDifference, Ip,
    Lifecycle, LinkedAccount, MailCheck, Monitor, Network, Person, Policy, PolicyAttachment, Project, Provider,
    Relation, RelationType, ServerConnection, Subdomain, Subscription, Team, Workload, ZoneCheck, for_each_entity,
};

pub use access::{Scope, ensure_within_access, out_of_reach, unseen, way_told, with_graph_as_found};
pub use billing::{Coverage, DomainCare, Ending, ExpiryBucket, ProjectCost, SubscriptionBilling, split_list};
pub use certificates::CertificateExpiry;
pub use columns::{Cell, Column, LINK_EXTRA, cell_text, fill, value_in};
pub use differences::{
    Comparison, Confirmation, Difference, DifferenceKind, DifferenceOrigin, Fix, Report, Reports, RuleTarget,
};
pub use excerpt::Excerpt;
pub use facts::{Connection, Listing};
pub use fields::{RENEWAL_FIELDS, diff, key_of, parent_of, unnamed};
pub use history::History;
pub use interruptions::{Interruption, Part};
pub use mail::MailRoute;
pub use maintenance::{Reach, Windows, muted_marks};
pub use monitoring::Target;
pub use names::{Coming, Found, Names, PLACES, labels_in};
pub(crate) use names::{name_columns, name_mark};
pub use paths::{Path, PathStatus, Step, StepKind, StepNote, StepStatus};
pub use problems::{
    AdminProblem, Problem, ProblemCode, SelfBackupState, Severity, Values, admin_problems, storage_problems, way_up,
};
pub use projects::EffectiveProjects;
pub use renewals::Renewals;
pub use said::{Said, Source, Words};
pub use suggestions::{CheckedDraft, CheckedSuggestion, Draft, DraftValue, FieldKind, Link, amount, link_of};
pub use trace::{Trace, findings};
pub use zones::{IssueKind, ZoneIssue, ZoneReview};

pub trait Entity: Sized + 'static {
    const TYPE: EntityType;

    fn id(&self) -> u64;

    fn all(graph: &Graph) -> &[Self];
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationalLinks {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runbook_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incident_url: Option<String>,
}

/// One entity pointing at another, through a foreign key, a relation, or a matching address.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Edge {
    pub from: EntityKey,
    pub to: EntityKey,
    pub via: &'static str,
}

impl Edge {
    /// Whether this is how a child belongs to its parent. The same column can link other kinds of children too.
    pub fn is_from(&self, child: &Child) -> bool {
        self.from.entity_type == child.entity_type && self.via == child.foreign_key
    }

    /// Whether this only follows from a matching address, which nothing stores.
    pub fn is_derived(&self) -> bool {
        self.via == MATCHING_ADDRESS
    }
}

const MATCHING_ADDRESS: &str = "target";

macro_rules! graph {
    ($($model:ident: $list:ident),* $(,)?) => {
        #[derive(Clone, Default)]
        pub struct Graph {
            $(pub $list: Vec<$model>,)*
            pub relations: Vec<Relation>,
            pub kinds: Vec<GraphKind>,
            pub field_meta: Vec<FieldMeta>,
            pub attachments: Vec<PolicyAttachment>,
            pub accounts: Vec<LinkedAccount>,
            pub connections: Vec<ServerConnection>,
            pub heartbeats: Vec<Heartbeat>,
            pub backup_plans: Vec<BackupPlan>,
            /// The name of every backup destination and what may be shown of its settings, by its id.
            pub backup_destinations: HashMap<u64, (String, Value)>,
            pub running_backups: Vec<Backup>,
            /// The latest backup of every plan that is over.
            pub finished_backups: Vec<Backup>,
            /// The latest backup of every plan that was tried out.
            pub tested_backups: Vec<Backup>,
            /// The latest second copy of every plan that is over.
            pub finished_copies: Vec<BackupCopy>,
            pub monitors: Vec<Monitor>,
            pub mail_checks: Vec<MailCheck>,
            pub zone_checks: Vec<ZoneCheck>,
            pub ignored: HashMap<String, u64>,
            pub today: Date,
            pub expiry_warn_days: i64,
            pub restore_test_max_days: i64,
            pub checks: HashMap<EntityKey, Check>,
            /// When what only people vouch for was changed last. Only `load_with_ages` reads it,
            /// since only the stale check needs it.
            pub last_changes: Option<HashMap<EntityKey, Timestamp>>,
            /// What was entered by hand is to be checked again after this many days.
            pub verification_max_days: i64,
            /// Nothing could be checked before this day.
            pub verification_started_on: Date,
            rows: HashMap<EntityType, Vec<Value>>,
            edges: Vec<Edge>,
            outgoing: HashMap<EntityKey, Vec<usize>>,
            incoming: HashMap<EntityKey, Vec<usize>>,
            /// The ids of the addresses that have each value, and of the subdomain that each name leads to.
            addresses: HashMap<String, Vec<u64>>,
            hostnames: HashMap<String, u64>,
            /// The first monitor of each part of the inventory.
            monitor_at: HashMap<EntityKey, usize>,
            /// What a graph that only holds what one person sees knows besides.
            limited: Option<Arc<access::Limited>>,
        }

        impl Graph {
            /// Boxed, so that every caller keeps only a pointer to this large future on its stack.
            pub fn load() -> Pin<Box<dyn Future<Output = laravel::Result<Self>> + Send>> {
                Box::pin(Self::read())
            }

            /// Also reads what the stale check needs, for where problems are worked out.
            pub fn load_with_ages() -> Pin<Box<dyn Future<Output = laravel::Result<Self>> + Send>> {
                Box::pin(async {
                    let mut graph = Self::read().await?;
                    graph.last_changes = Some(Change::latest_of(&graph.aged_by_changes()).await?);

                    Ok(graph)
                })
            }

            /// When an entity was made, unless that was before the app kept track. Every kind keeps it, so
            /// what a form or a sync makes along the way counts from then without a history row of its own.
            pub fn made_at(&self, entity: EntityKey) -> Option<Timestamp> {
                match entity.entity_type {
                    $(EntityType::$model => self.find::<$model>(entity.id)?.created_at,)*
                }
            }

            async fn read() -> laravel::Result<Self> {
                $(let $list = $model::query().order_by($model::id).get().await?;)*
                let mut rows = HashMap::new();
                $(rows.insert(EntityType::$model, $list.iter().map(serde_json::to_value).collect::<Result<_, _>>()?);)*

                let relations = Relation::query()
                    .filter(Relation::lifecycle.eq(Lifecycle::Active))
                    .order_by(Relation::id)
                    .get()
                    .await?;

                let mut graph = Self {
                    $($list,)*
                    relations,
                    kinds: GraphKind::query().order_by(GraphKind::id).get().await?,
                    field_meta: FieldMeta::query().get().await?,
                    attachments: PolicyAttachment::query().order_by(PolicyAttachment::id).get().await?,
                    accounts: LinkedAccount::query().order_by(LinkedAccount::id).get().await?,
                    connections: ServerConnection::query().get().await?,
                    heartbeats: Heartbeat::query().get().await?,
                    backup_plans: BackupPlan::query().order_by(BackupPlan::id).get().await?,
                    backup_destinations: db::table("backup_destinations")
                        .select(["id", "name", "settings"])
                        .get::<(u64, String, db::Json<Value>)>()
                        .await?
                        .into_iter()
                        .map(|(id, name, settings)| (id, (name, settings.0)))
                        .collect(),
                    running_backups: Backup::query()
                        .filter(Backup::status.eq(BackupStatus::Running))
                        .get()
                        .await?,
                    finished_backups: Backup::latest_finished().await?,
                    tested_backups: Backup::latest_tested().await?,
                    finished_copies: BackupCopy::latest_finished().await?,
                    monitors: Monitor::query().order_by(Monitor::id).get().await?,
                    mail_checks: MailCheck::query().get().await?,
                    zone_checks: ZoneCheck::query().get().await?,
                    ignored: IgnoredDifference::query()
                        .get()
                        .await?
                        .into_iter()
                        .map(|ignored| (ignored.key, ignored.id))
                        .collect(),
                    today: laravel::now().date(),
                    expiry_warn_days: GraphSetting::days("domain_expiry_warn_days", 30).await?,
                    restore_test_max_days: GraphSetting::days("restore_test_max_days", 90).await?,
                    checks: Change::latest_checks().await?,
                    last_changes: None,
                    verification_max_days: GraphSetting::days("verification_max_days", 90).await?,
                    verification_started_on: GraphSetting::date("verification_started_on")
                        .await?
                        .unwrap_or_else(|| laravel::now().date()),
                    rows,
                    edges: Vec::new(),
                    outgoing: HashMap::new(),
                    incoming: HashMap::new(),
                    addresses: HashMap::new(),
                    hostnames: HashMap::new(),
                    monitor_at: HashMap::new(),
                    limited: None,
                };
                graph.connect();

                Ok(graph)
            }

            /// Adds the rows of these items, which every lookup expects to be in the order of their ids.
            async fn read_items(&mut self, items: &BTreeMap<EntityType, Vec<u64>>) -> laravel::Result<()> {
                $(if let Some(ids) = items.get(&EntityType::$model) {
                    self.$list.extend($model::query().filter($model::id.is_in(ids)).get().await?);
                    self.$list.sort_by_key(|model| model.id);
                    let rows = self.$list.iter().map(serde_json::to_value).collect::<Result<_, _>>()?;
                    self.rows.insert(EntityType::$model, rows);
                })*

                Ok(())
            }

            /// Keeps only these entities, and forgets how everything was connected.
            fn retain_entities(&mut self, keep: &HashSet<EntityKey>) {
                $(self.$list.retain(|model| keep.contains(&EntityKey::from(model)));)*
                for (entity_type, rows) in &mut self.rows {
                    rows.retain(|row| row["id"].as_u64().is_some_and(|id| keep.contains(&entity_type.key(id))));
                }
                self.edges.clear();
                self.outgoing.clear();
                self.incoming.clear();
            }
        }

        $(
            impl Entity for $model {
                const TYPE: EntityType = EntityType::$model;

                fn id(&self) -> u64 {
                    self.id
                }

                fn all(graph: &Graph) -> &[Self] {
                    &graph.$list
                }
            }
        )*
    };
}

for_each_entity!(graph);

impl Graph {
    pub fn find<E: Entity>(&self, id: u64) -> Option<&E> {
        let all = E::all(self);

        all.binary_search_by_key(&id, E::id).ok().map(|index| &all[index])
    }

    pub fn keys(&self) -> impl Iterator<Item = EntityKey> + '_ {
        EntityType::all().flat_map(|entity_type| {
            self.rows(entity_type)
                .iter()
                .filter_map(move |row| Some(entity_type.key(row["id"].as_u64()?)))
        })
    }

    pub fn rows(&self, entity_type: EntityType) -> &[Value] {
        self.rows.get(&entity_type).map_or(&[], Vec::as_slice)
    }

    pub fn row(&self, key: EntityKey) -> Option<&Value> {
        let rows = self.rows(key.entity_type);
        let index = rows
            .binary_search_by_key(&Some(key.id), |row| row["id"].as_u64())
            .ok()?;

        Some(&rows[index])
    }

    pub fn lifecycle(&self, key: EntityKey) -> Option<&str> {
        self.row(key)?["lifecycle"].as_str()
    }

    pub fn operational_links(&self, key: EntityKey) -> OperationalLinks {
        let (runbook_url, incident_url) = match key.entity_type {
            EntityType::Domain => self
                .find::<Domain>(key.id)
                .map(|item| (item.runbook_url.clone(), item.incident_url.clone()))
                .unwrap_or_default(),
            EntityType::Subdomain => self
                .find::<Subdomain>(key.id)
                .map(|item| (item.runbook_url.clone(), item.incident_url.clone()))
                .unwrap_or_default(),
            EntityType::ComputeNode => self
                .find::<ComputeNode>(key.id)
                .map(|item| (item.runbook_url.clone(), item.incident_url.clone()))
                .unwrap_or_default(),
            EntityType::App => self
                .find::<App>(key.id)
                .map(|item| (item.runbook_url.clone(), item.incident_url.clone()))
                .unwrap_or_default(),
            EntityType::Workload => self
                .find::<Workload>(key.id)
                .map(|item| (item.runbook_url.clone(), item.incident_url.clone()))
                .unwrap_or_default(),
            EntityType::DataStore => self
                .find::<DataStore>(key.id)
                .map(|item| (item.runbook_url.clone(), item.incident_url.clone()))
                .unwrap_or_default(),
            EntityType::Hop => self
                .find::<Hop>(key.id)
                .map(|item| (item.runbook_url.clone(), item.incident_url.clone()))
                .unwrap_or_default(),
            _ => (None, None),
        };

        OperationalLinks {
            runbook_url,
            incident_url,
        }
    }

    pub fn edges_from(&self, key: EntityKey) -> impl Iterator<Item = &Edge> {
        self.outgoing
            .get(&key)
            .into_iter()
            .flatten()
            .map(|&index| &self.edges[index])
    }

    pub fn edges_to(&self, key: EntityKey) -> impl Iterator<Item = &Edge> {
        self.incoming
            .get(&key)
            .into_iter()
            .flatten()
            .map(|&index| &self.edges[index])
    }

    pub fn edges_of(&self, entity_type: EntityType) -> Vec<Edge> {
        self.edges
            .iter()
            .filter(|edge| edge.from.entity_type == entity_type || edge.to.entity_type == entity_type)
            .copied()
            .collect()
    }

    /// The entities that `from` is related to.
    pub fn related(&self, from: impl Into<EntityKey>, rel_type: RelationType) -> impl Iterator<Item = EntityKey> {
        self.edges_from(from.into())
            .filter(move |edge| edge.via == rel_type.name())
            .map(|edge| edge.to)
    }

    /// The entities that are related to `to`.
    pub fn relating(&self, to: impl Into<EntityKey>, rel_type: RelationType) -> impl Iterator<Item = EntityKey> {
        self.edges_to(to.into())
            .filter(move |edge| edge.via == rel_type.name())
            .map(|edge| edge.from)
    }

    pub fn relation(&self, from: impl Into<EntityKey>, rel_type: RelationType, to: EntityKey) -> Option<&Relation> {
        let from = from.into();

        self.relations
            .iter()
            .find(|relation| relation.rel_type == rel_type && relation.from_key() == from && relation.to_key() == to)
    }

    /// The states that were recorded for an entity's fields, or that follow from its other fields.
    pub fn field_states(&self, key: EntityKey) -> HashMap<&str, FieldState> {
        let mut states: HashMap<&str, FieldState> = self
            .field_meta
            .iter()
            .filter(|meta| meta.entity_type == key.entity_type && meta.entity_id == key.id)
            .map(|meta| (meta.field_name.as_str(), meta.state))
            .collect();

        if key.entity_type == EntityType::Subscription
            && self
                .find::<Subscription>(key.id)
                .is_some_and(Subscription::skips_expiry)
        {
            states.insert("expires_on", FieldState::NotApplicable);
        }

        states
    }

    fn connect(&mut self) {
        self.addresses.clear();
        for ip in &self.ips {
            self.addresses.entry(ip.address.clone()).or_default().push(ip.id);
        }
        self.hostnames.clear();
        for subdomain in &self.subdomains {
            self.hostnames
                .entry(subdomain.hostname.to_ascii_lowercase())
                .or_insert(subdomain.id);
        }
        self.monitor_at.clear();
        for (index, monitor) in self.monitors.iter().enumerate() {
            if let Some(entity) = monitor.entity() {
                self.monitor_at.entry(entity).or_insert(index);
            }
        }

        for parent in EntityType::all() {
            for child in parent.children() {
                for row in self.rows.get(&child.entity_type).into_iter().flatten() {
                    if let (Some(id), Some(parent_id)) = (row["id"].as_u64(), row[child.foreign_key].as_u64()) {
                        self.edges.push(Edge {
                            from: child.entity_type.key(id),
                            to: parent.key(parent_id),
                            via: child.foreign_key,
                        });
                    }
                }
            }
        }

        self.edges.extend(self.relations.iter().map(|relation| Edge {
            from: relation.from_key(),
            to: relation.to_key(),
            via: relation.rel_type.name(),
        }));

        self.edges.extend(self.attachments.iter().map(|attachment| Edge {
            from: attachment.policy_key(),
            to: attachment.target_key(),
            via: "protects",
        }));

        self.index(0);

        // Which address a record means depends on the projects of both, which the edges above tell...
        let targets: Vec<Edge> = self
            .dns_records
            .iter()
            .filter_map(|record| {
                let ip = self.ip_at(&record.target, record)?;

                Some(Edge {
                    from: record.into(),
                    to: ip.into(),
                    via: MATCHING_ADDRESS,
                })
            })
            .collect();
        let start = self.edges.len();
        self.edges.extend(targets);
        self.index(start);
    }

    fn index(&mut self, start: usize) {
        for (index, edge) in self.edges.iter().enumerate().skip(start) {
            self.outgoing.entry(edge.from).or_default().push(index);
            self.incoming.entry(edge.to).or_default().push(index);
        }
    }
}
