use std::collections::{BTreeMap, HashMap};
use std::ops::RangeInclusive;

use laravel::numeric::Decimal;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::graph::Graph;
use crate::graph::billing::split_list;
use crate::graph::differences::{Report, Reports};
use crate::models::{
    BillingCycle, ComputeCategory, Domain, EntityKey, EntityType, EnvironmentClass, Exposure, HopCategory, HostType,
    Lifecycle, Ownership, RelationType, ServiceKind, SuggestedAction, Suggestion, TlsMode,
};

/// What a field holds, and so what may be suggested for it.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldKind {
    Text,
    HttpLink,
    Number(RangeInclusive<u16>),
    Amount,
    Date,
    YesNo,
    Choice(Vec<String>),
    /// One of the kinds that people keep a list of themselves.
    Kind(&'static str),
    /// Several of those kinds.
    Kinds(&'static str),
    Entity(EntityType),
}

/// A suggestion next to what is recorded right now.
#[derive(Debug, Serialize)]
pub struct CheckedSuggestion {
    #[serde(flatten)]
    pub suggestion: Suggestion,
    pub current: Value,
    pub is_done: bool,
}

/// What the form of a new entity starts with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    /// What others point at it with, for as long as it isn't saved.
    pub name: Option<String>,
    pub entity_type: EntityType,
    pub values: Vec<DraftValue>,
}

/// A field with its value, or a relation with the entity that it leads to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DraftValue {
    pub field: String,
    pub value: Value,
}

/// A draft with what became of it.
#[derive(Debug, Serialize)]
pub struct CheckedDraft {
    #[serde(flatten)]
    pub draft: Draft,
    pub saved: Option<EntityKey>,
    /// Whether it's also added at a provider, which someone has to decide about in the form.
    pub is_published: bool,
}

/// What a field or relation leads to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Link {
    Existing(EntityKey),
    /// A new entity that isn't saved yet.
    New {
        new: String,
        entity_type: EntityType,
        label: String,
    },
}

impl EntityType {
    /// The fields that an AI may suggest another value for. DNS records aren't here, because those are
    /// changed at their provider.
    pub fn suggestible_fields(self) -> Vec<(&'static str, FieldKind)> {
        use FieldKind::{Amount, Date, Entity, HttpLink, Kind, Number, Text, YesNo};

        const PORTS: RangeInclusive<u16> = 1..=u16::MAX;

        let mut fields = match self {
            Self::DnsRecord => return Vec::new(),
            Self::Domain => vec![
                ("renewal.starts_on", Date),
                ("renewal.expires_on", Date),
                ("renewal.auto_renew", YesNo),
                ("renewal.price", Amount),
                ("nameservers", Text),
                ("owner", Text),
                ("auto_renew_method", Text),
                ("runbook_url", HttpLink),
                ("incident_url", HttpLink),
            ],
            Self::Subdomain => vec![
                ("hostname", Text),
                ("runbook_url", HttpLink),
                ("incident_url", HttpLink),
            ],
            Self::Network => vec![("name", Text), ("cidr", Text), ("gateway", Text), ("vlan", Text)],
            Self::Ip => vec![
                ("address", Text),
                ("network_id", Entity(Self::Network)),
                ("exposure", choice::<Exposure>()),
            ],
            Self::Hop => vec![
                ("name", Text),
                ("category", choice::<HopCategory>()),
                ("kind", Kind("hop")),
                ("tls_mode", choice::<TlsMode>()),
                ("config_location", Text),
                ("managed_by", Text),
                ("runbook_url", HttpLink),
                ("incident_url", HttpLink),
            ],
            Self::HopListener => vec![
                ("hop_id", Entity(Self::Hop)),
                ("ip_id", Entity(Self::Ip)),
                ("port", Number(PORTS)),
                ("protocol", one_of(["tcp", "udp"])),
            ],
            Self::HopRule => vec![
                ("listener_id", Entity(Self::HopListener)),
                ("match_host", Text),
                ("match_path", Text),
                ("target_workload_id", Entity(Self::Workload)),
                ("target_hop_id", Entity(Self::Hop)),
                ("target_port", Number(PORTS)),
            ],
            Self::Certificate => vec![
                ("listener_id", Entity(Self::HopListener)),
                ("hostnames", Text),
                ("issuer", Text),
                ("auto_renew", YesNo),
                ("auto_renew_method", Text),
            ],
            Self::ComputeNode => vec![
                ("name", Text),
                ("category", choice::<ComputeCategory>()),
                ("kind", Kind("compute")),
                ("host_type", choice::<HostType>()),
                ("environment_id", Entity(Self::Environment)),
                ("ownership", choice::<Ownership>()),
                ("provider_id", Entity(Self::Provider)),
                ("location", Text),
                ("site", Text),
                ("recorded_public_ip", Text),
                ("runbook_url", HttpLink),
                ("incident_url", HttpLink),
            ],
            Self::App => vec![
                ("service_name", Text),
                ("tier", Number(1..=5)),
                ("framework_kind", Kind("framework")),
                ("service_version", Text),
                ("runbook_url", HttpLink),
                ("incident_url", HttpLink),
            ],
            Self::Deployment => vec![
                ("app_id", Entity(Self::App)),
                ("environment_id", Entity(Self::Environment)),
                ("location", Text),
            ],
            Self::Workload => vec![
                ("deployment_id", Entity(Self::Deployment)),
                ("role", one_of(["web", "worker", "scheduler"])),
                ("runtime_kind", Kind("runtime")),
                ("listen_port", Number(PORTS)),
                ("listen_address", Text),
                ("socket", Text),
                ("instance_count", Number(0..=u16::MAX)),
                ("min_instances", Number(0..=u16::MAX)),
                ("max_instances", Number(0..=u16::MAX)),
                ("runbook_url", HttpLink),
                ("incident_url", HttpLink),
            ],
            Self::DataStore => vec![
                ("name", Text),
                ("kind", Kind("data_store")),
                ("backup_schedule", Text),
                ("backup_target", Text),
                ("last_restore_test", Date),
                ("runbook_url", HttpLink),
                ("incident_url", HttpLink),
            ],
            Self::DataResource => vec![
                ("store_id", Entity(Self::DataStore)),
                ("name", Text),
                ("kind", Kind("data_resource")),
            ],
            Self::ExternalService => vec![("name", Text), ("kind", Kind("external_service"))],
            Self::Policy => vec![("name", Text), ("category", Kind("policy"))],
            Self::Provider => vec![
                ("name", Text),
                ("kinds", FieldKind::Kinds("provider")),
                ("account_label", Text),
                ("ns_hint", Text),
            ],
            Self::Subscription => vec![
                ("provider_id", Entity(Self::Provider)),
                ("service_kind", choice::<ServiceKind>()),
                ("plan_name", Text),
                ("billing_cycle", choice::<BillingCycle>()),
                ("cycle_months", Number(1..=600)),
                ("price", Amount),
                ("currency", Text),
                ("starts_on", Date),
                ("expires_on", Date),
                ("auto_renew", YesNo),
                ("owner", Text),
            ],
            Self::Client | Self::Team | Self::Person => vec![("name", Text)],
            Self::Project => vec![("name", Text), ("client_id", Entity(Self::Client))],
            Self::Environment => vec![("name", Text), ("class", choice::<EnvironmentClass>())],
        };
        fields.extend([("lifecycle", choice::<Lifecycle>()), ("notes", Text), ("tags", Text)]);

        fields
    }

    /// The fields that an AI may fill in for a new one.
    pub fn new_fields(self) -> Vec<(&'static str, FieldKind)> {
        let mut fields = match self {
            Self::Domain => vec![("name", FieldKind::Text)],
            Self::DnsRecord => vec![
                ("subdomain_id", FieldKind::Entity(Self::Subdomain)),
                (
                    "record_type",
                    one_of(["A", "AAAA", "CNAME", "MX", "TXT", "NS", "SRV", "CAA"]),
                ),
                ("target", FieldKind::Text),
                ("proxied", FieldKind::YesNo),
            ],
            _ => Vec::new(),
        };
        fields.extend(self.suggestible_fields());

        fields
    }

    /// Whether a field can't be left empty.
    pub fn needs(self, field: &str) -> bool {
        match field {
            "category" | "class" | "role" | "service_kind" | "lifecycle" | "protocol" | "currency" | "record_type" => {
                true
            }
            _ => self.needs_to_know(field),
        }
    }

    /// Whether a field can't be left empty, and the form has nothing to begin with either.
    pub fn needs_to_know(self, field: &str) -> bool {
        match field {
            "name" | "hostname" | "hostnames" | "service_name" | "plan_name" | "address" | "target" => true,
            "subdomain_id" | "hop_id" | "listener_id" | "app_id" | "deployment_id" | "store_id" | "client_id" => true,
            "environment_id" => self == Self::Deployment,
            _ => false,
        }
    }

    /// What tells an entity apart from others of its type.
    pub fn identity(self) -> &'static [&'static str] {
        match self {
            Self::Subdomain => &["hostname"],
            Self::DnsRecord => &["subdomain_id", "record_type", "target"],
            Self::Ip => &["address"],
            Self::HopListener => &["hop_id", "ip_id", "port"],
            Self::HopRule => &["listener_id", "match_host", "match_path"],
            Self::Certificate => &["listener_id", "hostnames"],
            Self::App => &["service_name"],
            Self::Deployment => &["app_id", "environment_id", "location"],
            Self::Workload => &["deployment_id", "role", "listen_port"],
            Self::DataResource => &["store_id", "name"],
            Self::Subscription => &["plan_name", "provider_id"],
            _ => &["name"],
        }
    }

    /// Whether its form refuses a second entity with the same identity, so that the identity alone finds an
    /// entity wherever it belongs.
    pub fn is_one_of_a_name(self) -> bool {
        matches!(self, Self::Domain | Self::Subdomain | Self::Environment)
    }

    /// What tells apart the ones that share an identity, which only has to be given when several do.
    fn place(self) -> Option<&'static str> {
        (self == Self::Ip).then_some("network_id")
    }

    /// What isn't a field or relation of this type, but can still be marked as not applicable.
    pub fn gaps(self) -> &'static [&'static str] {
        match self {
            Self::Domain | Self::Certificate | Self::Provider => &["covers"],
            Self::ComputeNode => &["covers", "site"],
            Self::Deployment => &["workloads"],
            Self::Hop => &["encryption", "standby"],
            Self::HopListener | Self::DataStore => &["public_access"],
            Self::Workload => &["subdomain"],
            _ => &[],
        }
    }

    /// The relations that can start here, with what they can lead to.
    pub fn suggestible_relations(self) -> BTreeMap<RelationType, Vec<Self>> {
        if self == Self::DnsRecord {
            return BTreeMap::new();
        }

        // These always follow the project of their hop...
        let has_project = !matches!(self, Self::HopListener | Self::HopRule);

        RelationType::VARIANTS
            .iter()
            .filter(|&&rel_type| has_project || rel_type != RelationType::BelongsToProject)
            .map(|&rel_type| (rel_type, Self::all().filter(|&to| rel_type.allows(self, to)).collect()))
            .filter(|(_, targets): &(_, Vec<_>)| !targets.is_empty())
            .collect()
    }
}

impl Graph {
    /// `None` when the entity, or what it would be linked to, is gone.
    pub fn check(&self, suggestion: Suggestion) -> Option<CheckedSuggestion> {
        self.row(suggestion.entity)?;

        if let Some(Link::Existing(target)) = link_of(&suggestion.value) {
            self.row(target)?;
        }

        Some(CheckedSuggestion {
            current: self.current_value(suggestion.entity, &suggestion.field),
            is_done: self.is_done(&suggestion),
            suggestion,
        })
    }

    /// Finds out which drafts were saved in the meantime, and makes the others and the suggestions point
    /// at those.
    pub fn check_drafts(&self, mut drafts: Vec<Draft>, suggestions: &mut [Suggestion]) -> Vec<CheckedDraft> {
        let mut saved: Vec<Option<EntityKey>> = vec![None; drafts.len()];

        // Each round can find the ones that point at what was found in the round before...
        loop {
            let mut found = false;

            for index in 0..drafts.len() {
                if saved[index].is_some() {
                    continue;
                }
                let Some(key) = self.find_same(&drafts[index]) else {
                    continue;
                };
                saved[index] = Some(key);
                found = true;

                if let Some(name) = drafts[index].name.clone() {
                    let values = drafts.iter_mut().flat_map(|draft| &mut draft.values);
                    let values = values.map(|value| &mut value.value);

                    for value in values.chain(suggestions.iter_mut().map(|suggestion| &mut suggestion.value)) {
                        if matches!(link_of(value), Some(Link::New { new, .. }) if new == name) {
                            *value = json!(key);
                        }
                    }
                }
            }

            if !found {
                break;
            }
        }

        drafts
            .into_iter()
            .zip(saved)
            .map(|(draft, saved)| CheckedDraft {
                is_published: self.is_published(&draft),
                draft,
                saved,
            })
            .collect()
    }

    /// The entity that a draft describes, if it's in the inventory.
    pub fn find_same(&self, draft: &Draft) -> Option<EntityKey> {
        if self.unclear_place(draft).is_some() {
            return None;
        }

        self.all_same(draft).next()
    }

    /// The field that a draft has to give, because several entities fit it without that, such as the
    /// network of an address that several networks have.
    pub fn unclear_place(&self, draft: &Draft) -> Option<&'static str> {
        let place = draft.entity_type.place()?;
        let is_given = draft.values.iter().any(|value| value.field == place);

        (!is_given && self.all_same(draft).nth(1).is_some()).then_some(place)
    }

    fn all_same<'a>(&'a self, draft: &'a Draft) -> impl Iterator<Item = EntityKey> + 'a {
        let given = move |field: &str| draft.values.iter().find(|value| value.field == field);
        let place = draft.entity_type.place().filter(|place| given(place).is_some());
        let identity: Vec<&str> = draft.entity_type.identity().iter().copied().chain(place).collect();
        let is_known = identity.iter().any(|field| given(field).is_some());

        self.keys()
            .filter(move |key| is_known && key.entity_type == draft.entity_type && !self.is_decommissioned(*key))
            .filter(move |key| {
                let is_same = identity.iter().all(|field| {
                    let current = self.current_value(*key, field);

                    given(field).map_or(current.is_null(), |given| is_same_value(&given.value, &current))
                });
                // The same plan can be bought several times...
                let mut covered = draft.values.iter().filter(|value| value.field == "covers");

                is_same
                    && covered.all(|value| match link_of(&value.value) {
                        Some(Link::Existing(target)) => {
                            self.related(*key, RelationType::Covers).any(|key| key == target)
                        }
                        _ => false,
                    })
            })
    }

    /// Whether a new DNS record belongs to a zone that is read from a linked provider.
    fn is_published(&self, draft: &Draft) -> bool {
        let subdomain = draft.values.iter().find(|value| value.field == "subdomain_id");
        let host = subdomain.and_then(|value| match link_of(&value.value)? {
            Link::Existing(key) => Some(self.label(key)),
            Link::New { label, .. } => Some(label),
        });

        host.is_some_and(|host| self.dns_zone_of(&host).is_some())
    }

    /// What a source reports that goes against a suggestion. It would undo the change at the next sync.
    pub fn objection<'a>(&self, reports: &'a Reports, suggestion: &'a Suggestion) -> Option<&'a Report> {
        let Suggestion {
            entity, field, value, ..
        } = suggestion;
        let report = self.report_on(reports, *entity, field)?;
        let proposed = match link_of(value) {
            Some(Link::Existing(key)) => json!(self.label(key)),
            Some(Link::New { label, .. }) => json!(label),
            None => value.clone(),
        };
        let agrees = match RelationType::named(field) {
            Some(relation) if !relation.is_exclusive() => {
                suggestion.action == SuggestedAction::Set || proposed != report.value.value
            }
            _ if field == "nameservers" => {
                let list = |value: &Value| split_list(value.as_str().unwrap_or_default());
                let proposed = list(&proposed);

                list(&report.value.value)
                    .iter()
                    .all(|nameserver| proposed.contains(nameserver))
            }
            _ => proposed == report.value.value,
        };

        (!agrees).then_some(report)
    }

    /// What a source says about a field. The renewal of a domain is kept with its subscription, and the
    /// other way around for when it expires.
    fn report_on<'a>(&self, reports: &'a Reports, entity: EntityKey, field: &'a str) -> Option<&'a Report> {
        let find = |entity, field| reported(reports, entity, field);

        if let Some(name) = field.strip_prefix("renewal.") {
            let domain = self.find::<Domain>(entity.id)?;

            return find(entity, name).or_else(|| find(self.domain_subscription(domain)?.into(), name));
        }

        match (entity.entity_type, field) {
            (EntityType::Subscription, "currency") => find(entity, "price"),
            (EntityType::Subscription, "cycle_months") => find(entity, "billing_cycle"),
            (EntityType::Subscription, "expires_on") => find(entity, field).or_else(|| {
                let mut covered = self.related(entity, RelationType::Covers);

                covered.find_map(|key| find(key, field))
            }),
            _ => find(entity, field),
        }
    }

    /// Reads a key such as `domain:3`, if there is such an entity.
    pub fn key(&self, text: &str) -> Option<EntityKey> {
        let (name, id) = text.trim().split_once(':')?;
        let entity_type = EntityType::all().find(|entity_type| entity_type.name() == name)?;
        let key = entity_type.key(id.parse().ok()?);

        self.row(key).map(|_| key)
    }

    pub fn is_done(&self, suggestion: &Suggestion) -> bool {
        let Suggestion {
            entity,
            field,
            action,
            value,
        } = suggestion;
        let is_set = match (RelationType::named(field), link_of(value)) {
            _ if *action == SuggestedAction::NotApplicable => {
                return self.not_applicable(*entity).contains(mark_of(field));
            }
            (Some(rel_type), Some(Link::Existing(target))) => self.related(*entity, rel_type).any(|key| key == target),
            _ if *action == SuggestedAction::Remove => !self.current_value(*entity, field).is_null(),
            _ => self.current_value(*entity, field) == *value,
        };

        is_set == (*action == SuggestedAction::Set)
    }

    /// Lists kinds in the order in which everyone knows them, without the unknown ones.
    pub fn known_kinds(&self, category: &str, text: &str) -> Vec<&str> {
        let given = split_list(text);

        self.kinds
            .iter()
            .filter(|known| known.category == category && given.contains(&known.kind))
            .map(|known| known.kind.as_str())
            .collect()
    }

    /// What is recorded now, or the first of several links.
    pub fn current_value(&self, entity: EntityKey, field: &str) -> Value {
        if let Some(rel_type) = RelationType::named(field) {
            return json!(self.related(entity, rel_type).next());
        }

        let Some(row) = self.row(entity) else {
            return Value::Null;
        };
        let value = match field.strip_prefix("renewal.") {
            Some(name) => self.renewal(entity)[name].take(),
            None => row.get(field).unwrap_or(&row["attributes"][field]).clone(),
        };

        if value.as_str().is_some_and(str::is_empty) {
            return Value::Null;
        }

        let fields = entity.entity_type.new_fields();
        let kind = fields
            .into_iter()
            .find(|(name, _)| *name == field)
            .map(|(_, kind)| kind);

        match (kind, value.as_u64(), value.as_str()) {
            (Some(FieldKind::Entity(entity_type)), Some(id), _) => json!(entity_type.key(id)),
            (Some(FieldKind::Amount), _, Some(text)) => amount(text).unwrap_or(value),
            (Some(FieldKind::Kinds(category)), _, Some(text)) => json!(self.known_kinds(category, text).join(",")),
            _ => value,
        }
    }

    /// What is recorded about the registration of a domain, which is kept with its subscription.
    fn renewal(&self, domain: EntityKey) -> Value {
        self.find::<Domain>(domain.id).map_or(Value::Null, |domain| {
            let care = self.domain_care(domain);

            json!({
                "starts_on": care.registered_on,
                "expires_on": care.expires_on,
                "auto_renew": care.auto_renew,
                "price": self.domain_price(domain),
            })
        })
    }
}

/// An amount of money, always written the same way.
pub fn amount(text: &str) -> Option<Value> {
    let amount = text.parse::<Decimal>().ok()?;

    (amount >= Decimal::from(0)).then(|| json!(amount.round(2).normalized()))
}

fn one_of<const N: usize>(choices: [&str; N]) -> FieldKind {
    FieldKind::Choice(choices.map(str::to_owned).into())
}

fn choice<T: Enum + Serialize>() -> FieldKind {
    let name = |choice| Some(json!(choice).as_str()?.to_owned());

    FieldKind::Choice(T::VARIANTS.iter().filter_map(name).collect())
}

fn reported<'a>(reports: &'a Reports, entity: EntityKey, field: &'a str) -> Option<&'a Report> {
    let reports: &'a HashMap<(EntityKey, &str), Report> = reports;

    reports.get(&(entity, field))
}

/// The name under which a field is marked as not applicable.
fn mark_of(field: &str) -> &str {
    field.rsplit('.').next().unwrap_or(field)
}

fn is_same_value(a: &Value, b: &Value) -> bool {
    match (a.as_str(), b.as_str()) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => a == b,
    }
}

pub fn link_of(value: &Value) -> Option<Link> {
    serde_json::from_value(value.clone()).ok()
}
