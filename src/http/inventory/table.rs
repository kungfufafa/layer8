//! The table of an inventory page: which items it lists, in which order, and one page of them at a time.
//!
//! The page used to receive every item and sort and filter them itself, so these rules are the ones it had:
//! the search, filters, sorts, and columns of `resources/js/pages/Inventory/Index.tsx`, and the sort values and
//! sort functions of its columns, which were those of TanStack Table.

use std::cmp::{Ordering, Reverse};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use icu_collator::options::CollatorOptions;
use icu_collator::preferences::CollationNumericOrdering;
use icu_collator::{Collator, CollatorBorrowed, CollatorPreferences};
use icu_locale_core::locale;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::graph::{Graph, Path, Problem, ProblemCode, Severity};
use crate::models::{EntityKey, EntityType};

const PAGE_SIZES: [u64; 3] = [25, 50, 100];
const LIFECYCLES: [&str; 4] = ["planned", "active", "deprecated", "decommissioned"];
/// The kinds that every client shares, which a client or project in scope never hides.
const SHARED: [EntityType; 3] = [EntityType::Environment, EntityType::Team, EntityType::Person];

/// `localeCompare(other, 'id', { numeric: true })` of a browser, which ordered the names.
static NAMES: LazyLock<CollatorBorrowed<'static>> = LazyLock::new(|| {
    let mut preferences = CollatorPreferences::from(&locale!("id"));
    preferences.numeric_ordering = Some(CollationNumericOrdering::True);

    Collator::try_new(preferences, CollatorOptions::default()).expect("the collation of Indonesian is built in")
});

/// `localeCompare(other)` without options, which ordered the dates that things end on.
static WORDS: LazyLock<CollatorBorrowed<'static>> = LazyLock::new(|| {
    Collator::try_new(CollatorPreferences::from(&locale!("id")), CollatorOptions::default())
        .expect("the collation of Indonesian is built in")
});

/// Which items an inventory page lists, in which order, and which page of them, as its address says.
#[laravel::query]
#[derive(Clone, Debug, Serialize)]
pub struct Table {
    /// Words that the name, the tags, or the notes of an item contain.
    #[validate(max_length(255))]
    pub q: Option<String>,
    /// The lifecycles that are listed, separated by commas. Every one when it's missing.
    #[validate(max_length(100))]
    pub status: Option<String>,
    /// Only the items that a problem is about, or that one lies along the path of.
    #[default]
    pub problems: bool,
    #[default]
    pub sort: Sort,
    /// A column that orders the items before `sort` does.
    #[validate(max_length(80))]
    pub column: Option<String>,
    #[default]
    pub desc: bool,
    #[default = 1]
    #[validate(min_value(1))]
    pub page: u64,
    #[default = 50]
    pub per_page: u64,
    /// The open item, which the page shows also when it's on another page or filtered out.
    pub item: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    Name,
    Newest,
    Lifecycle,
    Expiry,
}

/// What a column orders an item by, as its accessor gave it to the table.
#[derive(Clone, Debug, PartialEq)]
enum Cell {
    Text(String),
    Number(f64),
}

impl Table {
    pub fn per_page(&self) -> u64 {
        if PAGE_SIZES.contains(&self.per_page) {
            self.per_page
        } else {
            50
        }
    }

    /// The page that is shown of this many items: the last one when the address asks for a page past it.
    pub fn page_in(&self, total: usize) -> u64 {
        self.page.clamp(1, (total as u64).div_ceil(self.per_page()).max(1))
    }

    /// The items of one kind that the table lists, in its order.
    pub fn listed(
        &self,
        graph: &Graph,
        entity_type: EntityType,
        scope: Option<&Scope>,
        paths: &[Path],
        problems: &[Problem],
    ) -> Vec<EntityKey> {
        let words = self.q.as_deref().map(trimmed).unwrap_or_default().to_lowercase();
        let troubled = self.problems.then(|| troubled(entity_type, paths, problems));

        let mut keys: Vec<EntityKey> = graph
            .keys()
            .filter(|key| key.entity_type == entity_type)
            .filter(|key| {
                let Some(row) = graph.row(*key) else { return false };
                let lifecycle = row["lifecycle"].as_str().unwrap_or_default();

                self.shows(lifecycle)
                    && troubled.as_ref().is_none_or(|troubled| troubled.contains(key))
                    && (words.is_empty()
                        || [graph.label(*key).as_str(), text(&row["tags"]), text(&row["notes"])]
                            .iter()
                            .any(|value| value.to_lowercase().contains(&words)))
                    && scope.is_none_or(|scope| scope.includes(graph, *key))
            })
            .collect();

        self.sort_by_menu(graph, &mut keys, paths, problems);
        if let Some(source) = self
            .column
            .as_deref()
            .and_then(|column| Source::of(entity_type, column))
        {
            let cells = source.cells(graph, &keys, paths, problems);
            keys = column_order(&cells, self.desc)
                .into_iter()
                .map(|index| keys[index])
                .collect();
        }

        keys
    }

    fn shows(&self, lifecycle: &str) -> bool {
        LIFECYCLES.contains(&lifecycle)
            && self
                .status
                .as_ref()
                .is_none_or(|status| status.split(',').any(|shown| shown == lifecycle))
    }

    fn sort_by_menu(&self, graph: &Graph, keys: &mut [EntityKey], paths: &[Path], problems: &[Problem]) {
        match self.sort {
            Sort::Name => {
                let labels: HashMap<EntityKey, String> = keys.iter().map(|key| (*key, graph.label(*key))).collect();
                keys.sort_by(|a, b| NAMES.compare(&labels[a], &labels[b]));
            }
            Sort::Newest => keys.sort_by_key(|key| Reverse(key.id)),
            Sort::Lifecycle => keys.sort_by_key(|key| lifecycle_order(graph, *key)),
            Sort::Expiry => {
                let ends: HashMap<EntityKey, String> = keys
                    .iter()
                    .map(|key| (*key, ends_on(graph, *key, paths, problems)))
                    .collect();
                keys.sort_by(|a, b| WORDS.compare(&ends[a], &ends[b]));
            }
        }
    }
}

/// The rows of a column in the order that TanStack Table sorted them by these cells: by the function that the
/// first ten rows chose, and by the order before for cells that are alike.
fn column_order(cells: &[Cell], desc: bool) -> Vec<usize> {
    let compare = sort_function(cells.iter().take(10));
    let mut order: Vec<usize> = (0..cells.len()).collect();
    order.sort_by(|&a, &b| {
        let by_cells = compare(&cells[a], &cells[b]);

        if desc { by_cells.reverse() } else { by_cells }.then(a.cmp(&b))
    });

    order
}

/// A client or project that the person chose to see alone, as `useScope` finds it in the directory.
pub struct Scope {
    pub key: EntityKey,
    /// The client that is listed of the clients.
    client: Option<u64>,
    projects: HashSet<u64>,
}

impl Scope {
    /// The scope that `useScope` keeps as `client:3` or `project:5`, if the person sees or may pick it.
    pub fn of(graph: &Graph, scope: &str) -> Option<Self> {
        let (entity_type, id) = scope.split_once(':')?;
        let id: u64 = id.parse().ok()?;
        let clients: Vec<(u64, u64)> = graph
            .projects
            .iter()
            .map(|project| (project.id, project.client_id))
            .chain(
                graph
                    .offered()
                    .iter()
                    .filter(|listing| listing.entity_type == EntityType::Project)
                    .filter_map(|listing| Some((listing.id, listing.client_id?))),
            )
            .collect();

        match entity_type {
            "client" if graph.listed_label(EntityType::Client.key(id)).is_some() => Some(Self {
                key: EntityType::Client.key(id),
                client: Some(id),
                projects: clients
                    .iter()
                    .filter(|(_, client)| *client == id)
                    .map(|(project, _)| *project)
                    .collect(),
            }),
            "project" if graph.listed_label(EntityType::Project.key(id)).is_some() => Some(Self {
                key: EntityType::Project.key(id),
                client: clients
                    .iter()
                    .find(|(project, _)| *project == id)
                    .map(|(_, client)| *client),
                projects: HashSet::from([id]),
            }),
            _ => None,
        }
    }

    fn includes(&self, graph: &Graph, key: EntityKey) -> bool {
        if SHARED.contains(&key.entity_type) {
            return true;
        }
        if key.entity_type == EntityType::Client {
            return Some(key.id) == self.client;
        }

        graph
            .effective_projects(key)
            .ids
            .iter()
            .any(|project| self.projects.contains(project))
    }
}

/// The items that a problem is about, and the subdomains whose trace tells a problem of something else.
fn troubled(entity_type: EntityType, paths: &[Path], problems: &[Problem]) -> HashSet<EntityKey> {
    let mut troubled: HashSet<EntityKey> = problems
        .iter()
        .filter(|problem| problem.entity.entity_type == entity_type)
        .map(|problem| problem.entity)
        .collect();
    if entity_type != EntityType::Subdomain {
        return troubled;
    }

    let mut by_host: HashMap<&str, Vec<(usize, &Problem)>> = HashMap::new();
    let mut tunnels = Vec::new();
    for (index, problem) in problems.iter().enumerate() {
        if problem.severity == Severity::Info {
            continue;
        }
        if let Some(host) = problem.host() {
            by_host.entry(host).or_default().push((index, problem));
        }
        if problem.code == ProblemCode::TunnelDown {
            tunnels.push((index, problem));
        }
    }

    let mut traced = HashSet::new();
    for path in paths {
        if !traced.insert(path.subdomain_id) {
            continue;
        }
        let mut found: Vec<(usize, &Problem)> = by_host.get(path.host.as_str()).cloned().unwrap_or_default();
        for &(index, problem) in &tunnels {
            if problem.host() != Some(path.host.as_str()) && path.reached.contains(&problem.entity) {
                found.push((index, problem));
            }
        }
        found.sort_by_key(|(index, _)| *index);
        if found
            .into_iter()
            .take(8)
            .any(|(_, problem)| problem.entity.entity_type != EntityType::Subdomain)
        {
            troubled.insert(EntityType::Subdomain.key(path.subdomain_id));
        }
    }

    troubled
}

/// Where a column takes its value from, which is what `columnsOf` in `attributes.tsx` read.
enum Source {
    Name,
    Lifecycle,
    Tags,
    Text(&'static str),
    Number(&'static str),
    YesNo(&'static str),
    Choice(&'static str, &'static [(&'static str, &'static str)]),
    Item(&'static str, EntityType),
    /// What a form of several kinds keeps nothing of in the table, such as what a provider offers.
    Nothing,
    Projects,
    Links(&'static str),
    Protects,
    /// A field that the item's facts hold rather than the item itself.
    Fact(&'static str, &'static str),
    Domain,
    Monitor,
    PathStatus,
    Specs,
    Coverage,
    Cost,
}

const EXPOSURES: &[(&str, &str)] = &[("public", "Publik"), ("internal", "Internal"), ("partner", "Partner")];
const TLS_MODES: &[(&str, &str)] = &[
    ("terminate", "Dibuka di sini (terminate)"),
    ("passthrough", "Diteruskan apa adanya (passthrough)"),
    ("reencrypt", "Dibuka lalu dienkripsi lagi (reencrypt)"),
];
const CLASSES: &[(&str, &str)] = &[("prod", "Produksi"), ("nonprod", "Bukan produksi")];
const HOST_TYPES: &[(&str, &str)] = &[
    ("vps", "VPS"),
    ("vm", "VM"),
    ("bare_metal", "Server fisik"),
    ("cloud_instance", "Instance cloud"),
    ("container_host", "Host container"),
];
const TIERS: &[(&str, &str)] = &[
    ("1", "Tier 1 (paling penting)"),
    ("2", "Tier 2"),
    ("3", "Tier 3"),
    ("4", "Tier 4"),
    ("5", "Tier 5"),
];
const COVERAGES: &[(&str, &str)] = &[
    ("self_owned", "Milik sendiri"),
    ("covered", "Ada langganan"),
    ("inherited", "Ikut server induk"),
    ("unknown", "Belum ada langganan"),
];

impl Source {
    fn of(entity_type: EntityType, column: &str) -> Option<Self> {
        use EntityType as T;
        use Source::{Choice, Item, Links, Number, Text};

        Some(match (entity_type, column) {
            (_, "name") => Self::Name,
            (_, "lifecycle") => Self::Lifecycle,
            (_, "tags") => Self::Tags,
            (
                T::Domain | T::Subdomain | T::Network | T::Ip | T::ComputeNode | T::App | T::ExternalService,
                "belongs_to_project",
            ) => Self::Projects,
            (T::Domain, "registered_at") => Links("registered_at"),
            (T::Domain, "dns_hosted_at") => Links("dns_hosted_at"),
            (T::Domain, "renewal.expires_on") => Self::Fact("care", "expires_on"),
            (T::Subdomain, "monitor") => Self::Monitor,
            (T::Subdomain, "domain_id") => Self::Domain,
            (T::Subdomain, "path") => Self::PathStatus,
            (T::DnsRecord, "subdomain_id") => Item("subdomain_id", T::Subdomain),
            (T::DnsRecord, "record_type") => Text("record_type"),
            (T::DnsRecord, "target") => Text("target"),
            (T::Network, "cidr") => Text("cidr"),
            (T::Network, "gateway") => Text("gateway"),
            (T::Ip, "network_id") => Item("network_id", T::Network),
            (T::Ip, "exposure") => Choice("exposure", EXPOSURES),
            (T::Hop, "kind") => Text("kind"),
            (T::Hop, "tls_mode") => Choice("tls_mode", TLS_MODES),
            (T::Hop | T::Workload | T::DataStore, "runs_on") => Links("runs_on"),
            (T::HopListener, "hop_id") => Item("hop_id", T::Hop),
            (T::HopListener, "ip_id") => Item("ip_id", T::Ip),
            (T::HopListener, "port") => Number("port"),
            (T::HopRule, "match_host") => Text("match_host"),
            (T::HopRule, "target_workload_id") => Item("target_workload_id", T::Workload),
            (T::HopRule, "target_hop_id") => Item("target_hop_id", T::Hop),
            (T::HopRule, "target_port") => Number("target_port"),
            (T::Certificate, "listener_id") => Item("listener_id", T::HopListener),
            (T::Certificate, "issuer") => Text("issuer"),
            (T::Certificate, "auto_renew") => Self::YesNo("auto_renew"),
            (T::Certificate, "expires_at") => Text("expires_at"),
            (T::Environment, "class") => Choice("class", CLASSES),
            (T::ComputeNode, "host_type") => Choice("host_type", HOST_TYPES),
            (T::ComputeNode, "specs") => Self::Specs,
            (T::ComputeNode | T::Deployment, "environment_id") => Item("environment_id", T::Environment),
            (T::ComputeNode, "coverage") => Self::Coverage,
            (T::App, "framework_kind") => Text("framework_kind"),
            (T::App, "tier") => Choice("tier", TIERS),
            (T::Deployment, "owned_by") => Links("owned_by"),
            (T::Deployment, "assigned_to") => Links("assigned_to"),
            (T::Workload, "runtime_kind") => Text("runtime_kind"),
            (T::Workload, "listen_port") => Number("listen_port"),
            (T::DataStore | T::DataResource | T::ExternalService, "kind") => Text("kind"),
            (T::DataStore, "backup_schedule") => Text("backup_schedule"),
            (T::DataStore, "last_restore_test") => Text("last_restore_test"),
            (T::DataResource, "store_id") => Item("store_id", T::DataStore),
            (T::Policy, "category") => Text("category"),
            (T::Policy, "targets") => Self::Protects,
            (T::Provider, "kinds") => Self::Nothing,
            (T::Provider, "account_label") => Text("account_label"),
            (T::Subscription, "provider_id") => Item("provider_id", T::Provider),
            (T::Subscription, "covers") => Links("covers"),
            (T::Subscription, "price") => Number("price"),
            (T::Subscription, "expires_on") => Text("expires_on"),
            (T::Client, "contact_pic") => Text("contact_pic"),
            (T::Client | T::Project, "cost") => Self::Cost,
            (T::Project, "client_id") => Item("client_id", T::Client),
            (T::Person, "active") => Self::YesNo("active"),
            _ => return None,
        })
    }

    /// What the column orders each of these items by.
    fn cells(&self, graph: &Graph, keys: &[EntityKey], paths: &[Path], problems: &[Problem]) -> Vec<Cell> {
        let mut statuses: HashMap<u64, &Path> = HashMap::new();
        for path in paths {
            statuses.entry(path.subdomain_id).or_insert(path);
        }

        keys.iter()
            .map(|key| self.cell(graph, *key, &statuses, paths, problems))
            .collect()
    }

    fn cell(
        &self,
        graph: &Graph,
        key: EntityKey,
        statuses: &HashMap<u64, &Path>,
        paths: &[Path],
        problems: &[Problem],
    ) -> Cell {
        let values = graph.row(key).cloned().unwrap_or_default();
        let label = |key: EntityKey| graph.listed_label(key).unwrap_or_default();
        let labels = |keys: Vec<EntityKey>| {
            Cell::Text(
                keys.into_iter()
                    .map(label)
                    .filter(|label| !label.is_empty())
                    .collect::<Vec<_>>()
                    .join(", "),
            )
        };

        match self {
            Self::Name => Cell::Text(graph.label(key)),
            Self::Lifecycle => Cell::Number(lifecycle_order(graph, key) as f64),
            Self::Tags => Cell::Text(text(&values["tags"]).to_owned()),
            Self::Text(field) => Cell::Text(text_of(&values[*field])),
            Self::Number(field) => match &values[*field] {
                value if is_blank(value) => Cell::Number(-1.0),
                value => Cell::Number(number_of(value)),
            },
            Self::YesNo(field) => match &values[*field] {
                value if is_blank(value) => Cell::Text(String::new()),
                value => Cell::Text(if is_truthy(value) { "1" } else { "0" }.to_owned()),
            },
            Self::Choice(field, choices) => {
                let value = text_of(&values[*field]);
                let shown = choices
                    .iter()
                    .find(|(choice, _)| *choice == value)
                    .map(|(_, label)| (*label).to_owned());

                Cell::Text(if value.is_empty() {
                    value
                } else {
                    shown.unwrap_or(value)
                })
            }
            Self::Item(field, entity_type) => match values[*field].as_u64() {
                Some(id) => Cell::Text(label(entity_type.key(id))),
                None => Cell::Text(String::new()),
            },
            Self::Nothing => Cell::Text(String::new()),
            Self::Projects => labels(
                graph
                    .effective_projects(key)
                    .ids
                    .into_iter()
                    .map(|id| EntityType::Project.key(id))
                    .collect(),
            ),
            Self::Links(rel) => labels(
                graph
                    .edges_from(key)
                    .filter(|edge| edge.via == *rel)
                    .map(|edge| edge.to)
                    .collect(),
            ),
            Self::Protects => labels(
                graph
                    .connections(key)
                    .into_iter()
                    .filter(|connection| connection.via == "protects" && connection.outgoing)
                    .map(|connection| connection.entity)
                    .collect(),
            ),
            Self::Fact(group, field) => Cell::Text(text_of(&graph.facts(key, paths, problems)[*group][*field])),
            Self::Domain => match values["domain_id"].as_u64() {
                Some(id) => Cell::Text(label(EntityType::Domain.key(id))),
                None => Cell::Text(String::new()),
            },
            Self::Monitor => {
                let status = graph
                    .monitor_of(key)
                    .map(|monitor| serde_json::to_value(monitor.status).unwrap_or_default());
                let order = match status.as_ref().and_then(Value::as_str) {
                    Some("down") => 0.0,
                    Some("pending") => 1.0,
                    Some("up") => 2.0,
                    _ => 9.0,
                };

                Cell::Number(order)
            }
            Self::PathStatus => {
                let status = statuses
                    .get(&key.id)
                    .map(|path| serde_json::to_value(path.status).unwrap_or_default());
                let order = match status.as_ref().and_then(Value::as_str) {
                    Some("error") => 0.0,
                    Some("incomplete") => 1.0,
                    Some("no_dns") => 2.0,
                    Some("complete") => 3.0,
                    _ => 9.0,
                };

                Cell::Number(order)
            }
            Self::Specs => {
                let facts = graph.facts(key, paths, problems);
                let part = |name: &str| facts["specs"][name].as_f64().unwrap_or(0.0);

                Cell::Number(part("memory") + part("cpus"))
            }
            Self::Coverage => {
                let facts = graph.facts(key, paths, problems);
                let coverage = facts["coverage"].as_str().unwrap_or_default();
                let shown = COVERAGES
                    .iter()
                    .find(|(choice, _)| *choice == coverage)
                    .map(|(_, label)| *label);

                Cell::Text(shown.unwrap_or_default().to_owned())
            }
            Self::Cost => {
                let facts = graph.facts(key, paths, problems);
                let monthly = facts["cost"]["monthly"].as_object().cloned().unwrap_or_default();

                Cell::Number(monthly.values().map(number_of).sum())
            }
        }
    }
}

/// The function that TanStack Table chose for a column by the first ten rows that it was given: one that
/// splits words from numbers when a text has a digit, one for texts otherwise, and one for numbers.
fn sort_function<'a>(first: impl Iterator<Item = &'a Cell>) -> fn(&Cell, &Cell) -> Ordering {
    let mut has_text = false;
    for cell in first {
        if let Cell::Text(text) = cell {
            has_text = true;
            if text.chars().any(|character| character.is_ascii_digit()) {
                return |a, b| compare_chunks(&lowercase(a), &lowercase(b));
            }
        }
    }

    if has_text {
        |a, b| units(&lowercase(a)).cmp(&units(&lowercase(b)))
    } else {
        compare_basic
    }
}

fn lowercase(cell: &Cell) -> String {
    match cell {
        Cell::Text(text) => text.to_lowercase(),
        Cell::Number(number) if number.is_finite() => js_number(*number),
        Cell::Number(_) => String::new(),
    }
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// `sortFn_basic`: values as they are, with what isn't a number last.
fn compare_basic(a: &Cell, b: &Cell) -> Ordering {
    match (a, b) {
        (Cell::Number(a), Cell::Number(b)) => match a.partial_cmp(b) {
            Some(order) => order,
            None if a.is_nan() && b.is_nan() => Ordering::Equal,
            None if a.is_nan() => Ordering::Greater,
            None => Ordering::Less,
        },
        (Cell::Text(a), Cell::Text(b)) => units(a).cmp(&units(b)),
        (Cell::Number(_), Cell::Text(_)) => Ordering::Less,
        (Cell::Text(_), Cell::Number(_)) => Ordering::Greater,
    }
}

/// `compareChunks` of TanStack Table, on UTF-16 code units: runs of digits compare as numbers and the rest
/// unit by unit, with a word that starts where the other has a number going first.
fn compare_chunks(a: &str, b: &str) -> Ordering {
    let (a, b) = (units(a), units(b));
    let is_digit = |unit: u16| (48..=57).contains(&unit);
    let (mut ai, mut bi) = (0, 0);

    while ai < a.len() && bi < b.len() {
        let (ac, bc) = (a[ai], b[bi]);
        if !is_digit(ac) {
            if ac != bc {
                if is_digit(bc) {
                    return if ai > 0 { Ordering::Greater } else { Ordering::Less };
                }
                return ac.cmp(&bc);
            }
            ai += 1;
            bi += 1;
            continue;
        }
        if !is_digit(bc) {
            return if ai > 0 { Ordering::Less } else { Ordering::Greater };
        }
        let (a_start, b_start) = (ai, bi);
        while ai < a.len() && is_digit(a[ai]) {
            ai += 1;
        }
        while bi < b.len() && is_digit(b[bi]) {
            bi += 1;
        }
        let a_digits = trim_zeros(&a[a_start..ai]);
        let b_digits = trim_zeros(&b[b_start..bi]);
        let order = a_digits.len().cmp(&b_digits.len()).then_with(|| a_digits.cmp(b_digits));
        if order != Ordering::Equal {
            return order;
        }
    }

    remaining_chunks(&a, ai).cmp(&remaining_chunks(&b, bi))
}

fn trim_zeros(digits: &[u16]) -> &[u16] {
    let start = digits.iter().position(|&digit| digit != 48).unwrap_or(digits.len());

    &digits[start..]
}

/// `countRemainingChunks`: how many runs of digits and of the rest follow, or 1 when the next one only goes on.
fn remaining_chunks(text: &[u16], index: usize) -> usize {
    let is_digit = |unit: u16| (48..=57).contains(&unit);
    let mut count = 0;
    let mut was_digit = (index > 0).then(|| is_digit(text[index - 1]));
    for &unit in &text[index..] {
        let digit = Some(is_digit(unit));
        if digit != was_digit {
            count += 1;
        } else if count == 0 {
            return 1;
        }
        was_digit = digit;
    }

    count
}

fn lifecycle_order(graph: &Graph, key: EntityKey) -> i64 {
    let lifecycle = graph
        .row(key)
        .and_then(|row| row["lifecycle"].as_str())
        .unwrap_or_default();

    LIFECYCLES
        .iter()
        .position(|known| *known == lifecycle)
        .map_or(-1, |position| position as i64)
}

/// When an item ends, as the page sorted it: its domain's renewal, its own date, or never.
fn ends_on(graph: &Graph, key: EntityKey, paths: &[Path], problems: &[Problem]) -> String {
    let facts = graph.facts(key, paths, problems);
    let values = graph.row(key).cloned().unwrap_or_default();

    [&facts["care"]["expires_on"], &values["expires_on"]]
        .into_iter()
        .find(|value| !value.is_null())
        .map_or_else(|| "9999".to_owned(), text_of)
}

/// `String.prototype.trim`, which also takes a byte order mark away but not a next line.
fn trimmed(text: &str) -> &str {
    text.trim_matches(|character: char| character == '\u{feff}' || (character.is_whitespace() && character != '\u{85}'))
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// `textOf`: a value as text, and nothing for what isn't one value.
fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.as_f64().map(js_number).unwrap_or_default(),
        Value::Bool(value) => value.to_string(),
        Value::Null | Value::Array(_) | Value::Object(_) => String::new(),
    }
}

fn number_of(value: &Value) -> f64 {
    match value {
        Value::Number(number) => number.as_f64().unwrap_or(f64::NAN),
        Value::String(text) if text.trim().is_empty() => 0.0,
        Value::String(text) => text.trim().parse().unwrap_or(f64::NAN),
        Value::Bool(value) => f64::from(u8::from(*value)),
        Value::Null => 0.0,
        Value::Array(_) | Value::Object(_) => f64::NAN,
    }
}

fn is_blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(values) => values.is_empty(),
        _ => false,
    }
}

fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64().is_some_and(|number| number != 0.0 && !number.is_nan()),
        Value::String(text) => !text.is_empty(),
        Value::Null => false,
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// A number written as JavaScript writes it, which is what the page compared when it compared numbers as text.
fn js_number(number: f64) -> String {
    if number.fract() == 0.0 && number.abs() < 1e21 {
        format!("{number:.0}")
    } else {
        number.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Orders {
        names: Vec<String>,
        sorted_names: Vec<usize>,
        dates: Vec<String>,
        sorted_dates: Vec<usize>,
        columns: Vec<ColumnCase>,
    }

    #[derive(Deserialize)]
    struct ColumnCase {
        name: String,
        cells: Vec<Value>,
        asc: Vec<usize>,
        desc: Vec<usize>,
    }

    fn sorted(values: &[String], collator: &CollatorBorrowed) -> Vec<usize> {
        let mut order: Vec<usize> = (0..values.len()).collect();
        order.sort_by(|&a, &b| collator.compare(&values[a], &values[b]));

        order
    }

    /// The browser wrote the file, in `resources/js/components/ui/data-table.test.tsx`.
    #[test]
    fn items_are_listed_in_the_orders_of_the_browser() {
        let orders = std::fs::read_to_string("tests/snapshots/table_orders.json").expect("the orders of the browser");
        let orders: Orders = serde_json::from_str(&orders).expect("orders");

        assert_eq!(sorted(&orders.names, &NAMES), orders.sorted_names);
        assert_eq!(sorted(&orders.dates, &WORDS), orders.sorted_dates);
        for case in orders.columns {
            let cells: Vec<Cell> = case
                .cells
                .iter()
                .map(|cell| match cell {
                    Value::Number(number) => Cell::Number(number.as_f64().expect("a number")),
                    text => Cell::Text(text.as_str().expect("a text").to_owned()),
                })
                .collect();

            assert_eq!(column_order(&cells, false), case.asc, "{} going up", case.name);
            assert_eq!(column_order(&cells, true), case.desc, "{} going down", case.name);
        }
    }
}
