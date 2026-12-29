//! What every kind of item has in a spreadsheet: one column for each field of its form, in the words of
//! the form, with links given by name.

use laravel::lang;
use serde_json::{Map, Value, json};

use crate::graph::{Graph, Names, key_of};
use crate::models::{EntityKey, EntityType, RelationType};

/// One field of a form as a column, with the English words that `lang/id.json` turns into those of the
/// form.
#[derive(Clone, Copy, Debug)]
pub struct Column {
    /// Where the form sends the value: a field, a field of a group such as `renewal.price`, or
    /// `links.<relation>` and `targets` for what it links to.
    pub field: &'static str,
    pub label: &'static str,
    pub cell: Cell,
    /// What the form begins with for a new item.
    pub initial: Option<&'static str>,
}

/// How a column writes the value of its field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cell {
    Text,
    Number,
    Amount,
    Date,
    YesNo,
    /// The values of the form with the words that it shows for them.
    Choice(&'static [(&'static str, &'static str)]),
    /// One of the kinds that people keep a list of, by its name.
    Kind(&'static str),
    /// Several of those kinds.
    Kinds(&'static str),
    Item(EntityType),
    /// Items of these kinds, one per line. A link to a project can carry its share, a link to what a
    /// deployment depends on whether it's needed, and a link to where DNS is managed its address.
    Items(&'static [EntityType]),
}

pub const LIFECYCLES: &[(&str, &str)] = &[
    ("planned", "Planned"),
    ("active", "Active"),
    ("deprecated", "Being phased out"),
    ("decommissioned", "Phased out"),
];
const RECORD_TYPES: &[(&str, &str)] = &[
    ("A", "A"),
    ("AAAA", "AAAA"),
    ("CNAME", "CNAME"),
    ("MX", "MX"),
    ("TXT", "TXT"),
    ("NS", "NS"),
    ("SRV", "SRV"),
    ("CAA", "CAA"),
];
const EXPOSURES: &[(&str, &str)] = &[("public", "Public"), ("internal", "Internal"), ("partner", "Partner")];
const HOP_CATEGORIES: &[(&str, &str)] = &[("forwarding", "Forwarder (NAT, firewall)"), ("proxy", "Proxy")];
const TLS_MODES: &[(&str, &str)] = &[
    ("terminate", "Opened here (terminate)"),
    ("passthrough", "Passed on as it is (passthrough)"),
    ("reencrypt", "Opened, then encrypted again (reencrypt)"),
];
const PROTOCOLS: &[(&str, &str)] = &[("tcp", "TCP"), ("udp", "UDP")];
const CLASSES: &[(&str, &str)] = &[("prod", "Production"), ("nonprod", "Not production")];
const COMPUTE_CATEGORIES: &[(&str, &str)] = &[
    ("host", "Server"),
    ("cluster", "Cluster"),
    ("managed_platform", "Managed platform"),
];
const HOST_TYPES: &[(&str, &str)] = &[
    ("vps", "VPS"),
    ("vm", "VM"),
    ("bare_metal", "Physical server"),
    ("cloud_instance", "Cloud instance"),
    ("container_host", "Container host"),
];
const OWNERSHIPS: &[(&str, &str)] = &[("paid", "Rented"), ("self_owned", "Own")];
const TIERS: &[(&str, &str)] = &[
    ("1", "Tier 1 (most important)"),
    ("2", "Tier 2"),
    ("3", "Tier 3"),
    ("4", "Tier 4"),
    ("5", "Tier 5"),
];
const ROLES: &[(&str, &str)] = &[("web", "Web"), ("worker", "Worker"), ("scheduler", "Scheduler")];
const SERVICE_KINDS: &[(&str, &str)] = &[
    ("domain", "Domain"),
    ("vps", "VPS"),
    ("shared_hosting", "Shared hosting"),
    ("cloud_account", "Cloud account"),
    ("cloud_resource", "Cloud resource"),
    ("dedicated", "Dedicated server"),
    ("colocation", "Colocation"),
    ("cdn", "CDN"),
    ("email", "Email"),
    ("certificate", "Certificate"),
    ("license", "License"),
    ("isp_link", "Internet (ISP)"),
    ("other", "Other"),
];
const BILLING_CYCLES: &[(&str, &str)] = &[
    ("monthly", "Monthly"),
    ("quarterly", "Every 3 months"),
    ("yearly", "Yearly"),
    ("multi_year", "Several years"),
    ("usage_based", "By usage"),
    ("free", "Free"),
    ("one_time", "Paid once"),
];
const ACTIVE: &[(&str, &str)] = &[("true", "Active"), ("false", "Not active")];

const fn column(field: &'static str, label: &'static str, cell: Cell) -> Column {
    Column {
        field,
        label,
        cell,
        initial: None,
    }
}

const fn starting(field: &'static str, label: &'static str, cell: Cell, initial: &'static str) -> Column {
    Column {
        field,
        label,
        cell,
        initial: Some(initial),
    }
}

const fn link(rel: &'static str, label: &'static str, to: &'static [EntityType]) -> Column {
    column(rel, label, Cell::Items(to))
}

const fn name() -> Column {
    column("name", "Name", Cell::Text)
}

const PROJECT: Column = link("links.belongs_to_project", "Project", &[EntityType::Project]);
const RUNS_ON: Column = link("links.runs_on", "Runs on", &[EntityType::ComputeNode]);
const USES_DATA: Column = link("links.binds_to", "Uses data", &[EntityType::DataResource]);

impl EntityType {
    /// The columns of the form of this kind, in its order, and then what every kind has.
    pub fn form_columns(self) -> Vec<Column> {
        use Cell::{Amount, Choice, Date, Item, Items, Kind, Kinds, Number, Text, YesNo};
        use EntityType as T;

        let mut columns = match self {
            Self::Domain => vec![
                column("name", "Domain", Text),
                column("renewal.starts_on", "Registered since", Date),
                column("renewal.expires_on", "Expires on", Date),
                column("renewal.auto_renew", "Renews by itself", YesNo),
                column("renewal.price", "Price per year (IDR)", Amount),
                column("renewal.renewal_url", "Renewal link", Text),
                column("nameservers", "Nameservers", Text),
                column("owner", "Account owner", Text),
                column("auto_renew_method", "How it renews", Text),
                column("runbook_url", "Runbook link", Text),
                column("incident_url", "Incident link", Text),
                link("links.registered_at", "Registrar", &[T::Provider]),
                link("links.dns_hosted_at", "DNS is managed at", &[T::Provider]),
                link("links.hosted_at", "Hosting", &[T::Provider]),
                link("links.mail_at", "Mailbox at", &[T::Provider]),
                PROJECT,
            ],
            Self::Subdomain => vec![
                column("hostname", "Subdomain", Text),
                column("runbook_url", "Runbook link", Text),
                column("incident_url", "Incident link", Text),
                PROJECT,
            ],
            Self::DnsRecord => vec![
                column("subdomain_id", "Subdomain", Item(T::Subdomain)),
                starting("record_type", "Type", Choice(RECORD_TYPES), "A"),
                column("target", "Target", Text),
                column("proxied", "Through the Cloudflare proxy", YesNo),
            ],
            Self::Network => vec![
                name(),
                column("cidr", "CIDR", Text),
                column("gateway", "Gateway", Text),
                column("vlan", "VLAN", Text),
                PROJECT,
            ],
            Self::Ip => vec![
                column("address", "Address", Text),
                column("network_id", "Network", Item(T::Network)),
                column("exposure", "Reachable from", Choice(EXPOSURES)),
                PROJECT,
            ],
            Self::Hop => vec![
                name(),
                starting("category", "Category", Choice(HOP_CATEGORIES), "proxy"),
                column("kind", "Type", Kind("hop")),
                column("tls_mode", "HTTPS", Choice(TLS_MODES)),
                column("config_location", "Configuration location", Text),
                column("managed_by", "Managed by", Text),
                column("runbook_url", "Runbook link", Text),
                column("incident_url", "Incident link", Text),
                RUNS_ON,
                PROJECT,
            ],
            Self::HopListener => vec![
                column("hop_id", "Hop", Item(T::Hop)),
                column("ip_id", "IP", Item(T::Ip)),
                column("port", "Port", Number),
                starting("protocol", "Protocol", Choice(PROTOCOLS), "tcp"),
            ],
            Self::HopRule => vec![
                column("listener_id", "Listener", Item(T::HopListener)),
                column("match_host", "For host", Text),
                column("match_path", "For path", Text),
                column("target_workload_id", "Forward to workload", Item(T::Workload)),
                column("target_hop_id", "Forward to hop", Item(T::Hop)),
                column("target_port", "Target port", Number),
            ],
            Self::Certificate => vec![
                column("listener_id", "Listener", Item(T::HopListener)),
                column("hostnames", "For host", Text),
                column("issuer", "Issuer", Text),
                column("auto_renew", "Renews by itself", YesNo),
                column("auto_renew_method", "How it renews", Text),
                column("expires_at", "Expires on", Date),
                PROJECT,
            ],
            Self::Environment => vec![name(), starting("class", "Class", Choice(CLASSES), "nonprod")],
            Self::ComputeNode => vec![
                name(),
                starting("category", "Category", Choice(COMPUTE_CATEGORIES), "host"),
                column("kind", "Function", Kind("compute")),
                column("host_type", "Host type", Choice(HOST_TYPES)),
                column("environment_id", "Environment", Item(T::Environment)),
                column("ownership", "Ownership", Choice(OWNERSHIPS)),
                column("provider_id", "Provider", Item(T::Provider)),
                column("provider_ref", "ID at the provider", Text),
                column("site", "Own location", Text),
                column("location", "Provider region", Text),
                column("recorded_public_ip", "Public IP", Text),
                column("runbook_url", "Runbook link", Text),
                column("incident_url", "Incident link", Text),
                link("links.runs_on", "Runs on", &[T::ComputeNode]),
                PROJECT,
            ],
            Self::App => vec![
                column("service_name", "Service name", Text),
                column("tier", "Tier", Choice(TIERS)),
                column("framework_kind", "Framework", Kind("framework")),
                column("service_version", "Version", Text),
                column("runbook_url", "Runbook link", Text),
                column("incident_url", "Incident link", Text),
                PROJECT,
            ],
            Self::Deployment => vec![
                column("app_id", "App", Item(T::App)),
                column("environment_id", "Environment", Item(T::Environment)),
                column("location", "Location", Text),
                link("links.owned_by", "Owning team", &[T::Team]),
                link("links.assigned_to", "Person in charge", &[T::Person]),
                USES_DATA,
                link("links.depends_on", "Depends on", &[T::Deployment, T::ExternalService]),
                PROJECT,
            ],
            Self::Workload => vec![
                column("deployment_id", "Deployment", Item(T::Deployment)),
                starting("role", "Role", Choice(ROLES), "web"),
                column("runtime_kind", "Runtime", Kind("runtime")),
                column("listen_port", "Port", Number),
                column("listen_address", "Listen address", Text),
                column("socket", "Socket", Text),
                column("instance_count", "Number of instances", Number),
                column("min_instances", "Fewest instances", Number),
                column("max_instances", "Most instances", Number),
                column("runbook_url", "Runbook link", Text),
                column("incident_url", "Incident link", Text),
                RUNS_ON,
                USES_DATA,
                PROJECT,
            ],
            Self::DataStore => vec![
                name(),
                column("kind", "Type", Kind("data_store")),
                column("backup_schedule", "Backup schedule", Text),
                column("backup_target", "Kept at", Text),
                column("last_restore_test", "Last restore test", Date),
                column("runbook_url", "Runbook link", Text),
                column("incident_url", "Incident link", Text),
                RUNS_ON,
                link("links.replica_of", "Replica of", &[T::DataStore]),
                PROJECT,
            ],
            Self::DataResource => vec![
                column("store_id", "Data store", Item(T::DataStore)),
                name(),
                starting("kind", "Type", Kind("data_resource"), "database"),
                PROJECT,
            ],
            Self::ExternalService => vec![name(), column("kind", "Type", Kind("external_service")), PROJECT],
            Self::Policy => vec![
                name(),
                starting("category", "Category", Kind("policy"), "firewall"),
                column(
                    "targets",
                    "Attached to",
                    Items(&[T::ComputeNode, T::Hop, T::Network, T::DataStore, T::App]),
                ),
                PROJECT,
            ],
            Self::Provider => vec![
                name(),
                column("kinds", "Provides", Kinds("provider")),
                column("account_label", "Account", Text),
                column("manage_url", "Panel link", Text),
                column("access_how", "How to get in", Text),
                column("ns_hint", "Nameserver ending", Text),
                PROJECT,
            ],
            Self::Subscription => vec![
                column("plan_name", "Plan name", Text),
                starting("service_kind", "Service type", Choice(SERVICE_KINDS), "other"),
                column("provider_id", "Provider", Item(T::Provider)),
                column("billing_cycle", "Billing cycle", Choice(BILLING_CYCLES)),
                column("cycle_months", "Cycle length (months)", Number),
                column("price", "Price per cycle", Amount),
                starting("currency", "Currency", Text, "IDR"),
                column("starts_on", "Starts on", Date),
                column("expires_on", "Expires on", Date),
                column("auto_renew", "Renews by itself", YesNo),
                column("renewal_url", "Renewal link", Text),
                column("payment_method", "Payment method", Text),
                column("provider_ref", "Customer number", Text),
                column("owner", "Person responsible", Text),
                link(
                    "links.covers",
                    "For",
                    &[
                        T::Domain,
                        T::ComputeNode,
                        T::Network,
                        T::Certificate,
                        T::ExternalService,
                        T::Provider,
                    ],
                ),
                PROJECT,
            ],
            Self::Client => vec![name(), column("contact_pic", "Contact", Text)],
            Self::Project => vec![column("client_id", "Client", Item(T::Client)), name()],
            Self::Team => vec![name()],
            Self::Person => vec![name(), starting("active", "Active", Choice(ACTIVE), "true")],
        };

        columns.extend([
            starting("lifecycle", "Status", Choice(LIFECYCLES), "active"),
            column("tags", "Tags", Text),
            column("notes", "Notes", Text),
        ]);

        columns
    }
}

impl EntityType {
    /// The kinds in an order that imports each one after the kinds its columns point at, as far as they
    /// don't point at each other.
    pub fn import_order() -> Vec<&'static str> {
        let targets = |kind: Self| -> Vec<Self> {
            kind.form_columns()
                .iter()
                .flat_map(|column| match column.cell {
                    Cell::Item(target) => vec![target],
                    Cell::Items(targets) => targets.to_vec(),
                    _ => Vec::new(),
                })
                .filter(|target| *target != kind)
                .collect()
        };
        let mut left: Vec<(Self, Vec<Self>)> = Self::all().map(|kind| (kind, targets(kind))).collect();
        let mut order = Vec::new();

        while !left.is_empty() {
            let ready = left
                .iter()
                .position(|(_, targets)| targets.iter().all(|target| order.contains(target)))
                .unwrap_or(0);
            order.push(left.remove(ready).0);
        }

        order.into_iter().map(Self::name).collect()
    }
}

impl Column {
    /// The relation that this column links with, if it does.
    pub fn relation(&self) -> Option<RelationType> {
        RelationType::named(self.field.strip_prefix("links.")?)
    }
}

impl EntityType {
    /// What the form of a new item of this kind begins with.
    pub fn blank_form(self) -> Map<String, Value> {
        let mut form = empty_form(json!([]));

        for column in self.form_columns() {
            let initial = match (column.relation(), column.initial) {
                (Some(_), _) => json!([]),
                (None, Some("true")) => json!(true),
                (None, initial) => json!(initial),
            };
            fill(&mut form, &column, initial);
        }

        form
    }
}

impl Graph {
    /// What the edit form of an item begins with, in the shape that it sends: its fields, its group of
    /// renewal fields, what a policy is attached to, and its details with every link.
    pub fn form_of(&self, key: EntityKey) -> Map<String, Value> {
        let fields = self.fields(key);
        let value = |name: &str| fields.get(name).cloned().unwrap_or(Value::Null);
        let mut form = empty_form(json!(value("not_applicable").as_array().cloned().unwrap_or_default()));

        for column in key.entity_type.form_columns() {
            let current = match column.field {
                _ if column.relation().is_some() => json!(value(column.field).as_array().cloned().unwrap_or_default()),
                "targets" => json!(value("protects").as_array().cloned().unwrap_or_default()),
                "kinds" => json!(kinds_in(value("kinds").as_str().unwrap_or_default())),
                "recorded_public_ip" => value("attributes.recorded_public_ip"),
                field => match key_of(&value(field)) {
                    Some(target) => json!(target.id),
                    None => value(field),
                },
            };
            fill(&mut form, &column, current);
        }

        form
    }
}

impl Graph {
    /// What a column says about an item whose form holds `form`: a text, a number, yes or no, or the names
    /// that `names` writes for what it links to.
    pub fn cell(&self, names: &Names, column: &Column, form: &Map<String, Value>) -> Value {
        self.cell_naming(column, form, &|key| names.of(self, key))
    }

    pub(super) fn cell_naming(
        &self,
        column: &Column,
        form: &Map<String, Value>,
        name: &dyn Fn(EntityKey) -> String,
    ) -> Value {
        let value = value_in(form, column);

        match column.cell {
            _ if value.is_null() || value == "" => Value::Null,
            Cell::Choice(choices) => {
                let given = text_of(&value);
                choices
                    .iter()
                    .find(|(choice, _)| *choice == given)
                    .map_or(value, |(_, word)| json!(lang::get!(word)))
            }
            Cell::Kind(category) => json!(self.name_of_kind(category, &text_of(&value))),
            Cell::Kinds(category) => {
                let kinds = value.as_array().into_iter().flatten().map(text_of);
                json!(kinds.map(|kind| self.name_of_kind(category, &kind)).collect::<Vec<_>>())
            }
            Cell::Item(entity_type) => match value.as_u64() {
                Some(id) => json!(name(entity_type.key(id))),
                None => Value::Null,
            },
            Cell::Items(_) => {
                let targets = value.as_array().into_iter().flatten();
                json!(targets.filter_map(|target| link_text(target, name)).collect::<Vec<_>>())
            }
            Cell::Text | Cell::Number | Cell::Amount | Cell::Date | Cell::YesNo => value,
        }
    }
}

/// The name of what a link leads to, with what the link carries besides: a share, whether it's needed, or the
/// address where DNS is managed.
fn link_text(target: &Value, name: &dyn Fn(EntityKey) -> String) -> Option<String> {
    let name = name(key_of(target)?);
    let extra = match (&target["share_pct"], &target["strength"], &target["dns_url"]) {
        (share, _, _) if !share.is_null() => Some(format!("{}%", text_of(share))),
        (_, strength, _) if strength == "hard" => Some(lang::get!("needed")),
        (_, _, url) if url.is_string() => Some(text_of(url)),
        _ => None,
    };

    Some(match extra {
        Some(extra) => format!("{name}{LINK_EXTRA}{extra}"),
        None => name,
    })
}

/// What every form keeps with the links, apart from its own fields.
const DETAILS: [&str; 3] = ["lifecycle", "tags", "notes"];

/// What separates the name of what a link leads to from what the link carries besides.
pub const LINK_EXTRA: &str = " = ";

/// A cell as a spreadsheet holds it: several names one per line, and several kinds with commas.
pub fn cell_text(column: &Column, value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(true) => lang::get!("Yes"),
        Value::Bool(false) => lang::get!("No"),
        Value::Array(items) => {
            let separator = if matches!(column.cell, Cell::Items(_)) {
                "\n"
            } else {
                ", "
            };
            items.iter().map(text_of).collect::<Vec<_>>().join(separator)
        }
        value => text_of(value),
    }
}

/// Gives a column's field a value in the form, where the form sends it.
pub fn fill(form: &mut Map<String, Value>, column: &Column, value: Value) {
    if let Some(rel_type) = column.relation() {
        let links = &mut form["details"]["links"];
        let given = links
            .as_array_mut()
            .into_iter()
            .flatten()
            .find(|links| links["rel_type"] == json!(rel_type));
        match given {
            Some(links) => links["targets"] = value,
            None => {
                if let Some(links) = links.as_array_mut() {
                    links.push(json!({ "rel_type": rel_type, "targets": value }));
                }
            }
        }
        return;
    }

    match column.field.split_once('.') {
        Some((group, name)) => {
            let group = form.entry(group).or_insert_with(|| json!({}));
            group[name] = value;
        }
        None if DETAILS.contains(&column.field) => {
            let is_blank = column.field != "lifecycle" && value == "";
            form["details"][column.field] = if is_blank { Value::Null } else { value };
        }
        None => {
            form.insert(column.field.to_owned(), value);
        }
    }
}

fn empty_form(not_applicable: Value) -> Map<String, Value> {
    let details = json!({
        "lifecycle": null,
        "tags": null,
        "notes": null,
        "not_applicable": not_applicable,
        "links": [],
    });

    Map::from_iter([("details".to_owned(), details)])
}

pub fn value_in(form: &Map<String, Value>, column: &Column) -> Value {
    let details = form.get("details").unwrap_or(&Value::Null);

    if let Some(rel_type) = column.relation() {
        let links = details["links"].as_array().into_iter().flatten();
        let mut links = links.filter(|links| links["rel_type"] == json!(rel_type));

        return links.next().map_or(Value::Null, |links| links["targets"].clone());
    }

    match column.field.split_once('.') {
        Some((group, name)) => form.get(group).map_or(Value::Null, |group| group[name].clone()),
        None if DETAILS.contains(&column.field) => details[column.field].clone(),
        None => form.get(column.field).cloned().unwrap_or(Value::Null),
    }
}

fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        value => value.to_string(),
    }
}

fn kinds_in(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|kind| !kind.is_empty())
        .map(str::to_owned)
        .collect()
}
