use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::graph::Graph;
use crate::models::{
    BillingCycle, ComputeCategory, Domain, EntityKey, EntityType, EnvironmentClass, Exposure, HopCategory, HostType,
    Lifecycle, Ownership, RelationType, ServiceKind, SuggestedAction, Suggestion, TlsMode,
};

/// What a field holds, and so what may be suggested for it.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldKind {
    Text,
    Number(RangeInclusive<u16>),
    Amount,
    Date,
    YesNo,
    Choice(Vec<String>),
    /// One of the kinds that people keep a list of themselves.
    Kind(&'static str),
    Entity(EntityType),
}

/// A suggestion next to what is recorded right now.
#[derive(Debug, Serialize)]
pub struct CheckedSuggestion<'a> {
    #[serde(flatten)]
    pub suggestion: &'a Suggestion,
    pub current: Value,
    pub is_done: bool,
}

/// What the form of a new entity starts with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    pub entity_type: EntityType,
    pub values: Vec<DraftValue>,
}

/// A field with its value, or a relation with the entity that it leads to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DraftValue {
    pub field: String,
    pub value: Value,
}

impl EntityType {
    /// The fields that an AI may suggest another value for. DNS records aren't here, because those are
    /// changed at their provider.
    pub fn suggestible_fields(self) -> Vec<(&'static str, FieldKind)> {
        use FieldKind::{Amount, Date, Entity, Kind, Number, Text, YesNo};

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
            ],
            Self::Subdomain => vec![("hostname", Text)],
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
            ],
            Self::App => vec![
                ("service_name", Text),
                ("tier", Number(1..=5)),
                ("framework_kind", Kind("framework")),
                ("service_version", Text),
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
            ],
            Self::DataStore => vec![
                ("name", Text),
                ("kind", Kind("data_store")),
                ("backup_schedule", Text),
                ("backup_target", Text),
                ("last_restore_test", Date),
            ],
            Self::DataResource => vec![
                ("store_id", Entity(Self::DataStore)),
                ("name", Text),
                ("kind", Kind("data_resource")),
            ],
            Self::ExternalService => vec![("name", Text), ("kind", Kind("external_service"))],
            Self::Policy => vec![("name", Text), ("category", Kind("policy"))],
            Self::Provider => vec![("name", Text), ("account_label", Text), ("ns_hint", Text)],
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
            "name" | "hostname" | "hostnames" | "service_name" | "plan_name" | "category" | "class" | "role"
            | "service_kind" | "lifecycle" | "address" | "protocol" | "currency" | "record_type" | "target" => true,
            "subdomain_id" | "hop_id" | "listener_id" | "app_id" | "deployment_id" | "store_id" | "client_id" => true,
            "environment_id" => self == Self::Deployment,
            _ => false,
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
    /// Turns what an AI wrote into a suggestion, or `None` when it isn't possible or changes nothing.
    pub fn suggest(&self, entity: EntityKey, field: &str, action: SuggestedAction, value: &str) -> Option<Suggestion> {
        self.row(entity)?;
        let suggestion = Suggestion {
            entity,
            field: field.to_owned(),
            action,
            value: self.suggested_value(entity, field, action, value.trim())?,
        };

        (!self.is_done(&suggestion)).then_some(suggestion)
    }

    /// `None` when the entity, or what it would be linked to, is gone.
    pub fn check<'a>(&self, suggestion: &'a Suggestion) -> Option<CheckedSuggestion<'a>> {
        self.row(suggestion.entity)?;

        if let Some(target) = target_of(&suggestion.value) {
            self.row(target)?;
        }

        Some(CheckedSuggestion {
            suggestion,
            current: self.current_value(suggestion),
            is_done: self.is_done(suggestion),
        })
    }

    /// Starts a new entity with what an AI wrote, without the fields that it can't have.
    pub fn draft<'a>(&self, entity_type: EntityType, values: impl Iterator<Item = (&'a str, &'a str)>) -> Draft {
        let fields = entity_type.new_fields();
        let values = values.filter_map(|(field, value)| {
            Some(DraftValue {
                field: field.to_owned(),
                value: self.read_value(entity_type, &fields, field, value.trim())?,
            })
        });

        Draft {
            entity_type,
            values: values.collect(),
        }
    }

    fn suggested_value(&self, entity: EntityKey, field: &str, action: SuggestedAction, value: &str) -> Option<Value> {
        let fields = entity.entity_type.suggestible_fields();

        if action == SuggestedAction::Remove && fields.iter().any(|(name, _)| *name == field) {
            return (!entity.entity_type.needs(field)).then_some(Value::Null);
        }

        self.read_value(entity.entity_type, &fields, field, value)
            .filter(|value| target_of(value) != Some(entity))
    }

    /// Turns text into the value of a field, or into the target of a relation.
    fn read_value(
        &self,
        entity_type: EntityType,
        fields: &[(&str, FieldKind)],
        field: &str,
        value: &str,
    ) -> Option<Value> {
        let mut relations = entity_type.suggestible_relations().into_iter();

        if let Some((_, targets)) = relations.find(|(rel_type, _)| rel_type.name() == field) {
            let target = self.key(value)?;

            return targets.contains(&target.entity_type).then(|| json!(target));
        }

        let (_, kind) = fields.iter().find(|(name, _)| *name == field)?;

        match kind {
            FieldKind::Text => (!value.is_empty()).then(|| json!(value)),
            FieldKind::Number(range) => {
                let number = value.parse().ok()?;

                range.contains(&number).then(|| json!(number))
            }
            FieldKind::Amount => amount(value),
            FieldKind::Date => value.parse::<Date>().ok().map(|date| json!(date)),
            FieldKind::YesNo => value.parse::<bool>().ok().map(|answer| json!(answer)),
            FieldKind::Choice(choices) => choices.iter().any(|choice| choice == value).then(|| json!(value)),
            FieldKind::Kind(category) => self
                .kinds
                .iter()
                .any(|known| known.category == *category && known.kind == value)
                .then(|| json!(value)),
            FieldKind::Entity(entity_type) => {
                let target = self.key(value)?;

                (target.entity_type == *entity_type).then(|| json!(target))
            }
        }
    }

    /// Reads a key such as `domain:3`, if there is such an entity.
    pub fn key(&self, text: &str) -> Option<EntityKey> {
        let (name, id) = text.trim().split_once(':')?;
        let entity_type = EntityType::all().find(|entity_type| entity_type.name() == name)?;
        let key = entity_type.key(id.parse().ok()?);

        self.row(key).map(|_| key)
    }

    fn is_done(&self, suggestion: &Suggestion) -> bool {
        let is_set = match (relation_named(&suggestion.field), target_of(&suggestion.value)) {
            (Some(rel_type), Some(target)) => self.related(suggestion.entity, rel_type).any(|key| key == target),
            _ if suggestion.action == SuggestedAction::Remove => !matches!(self.current_value(suggestion), Value::Null),
            _ => self.current_value(suggestion) == suggestion.value,
        };

        is_set == (suggestion.action == SuggestedAction::Set)
    }

    /// What is recorded now, or the first of several links.
    fn current_value(&self, suggestion: &Suggestion) -> Value {
        if let Some(rel_type) = relation_named(&suggestion.field) {
            return json!(self.related(suggestion.entity, rel_type).next());
        }

        let Some(row) = self.row(suggestion.entity) else {
            return Value::Null;
        };
        let field = suggestion.field.as_str();
        let value = match field.strip_prefix("renewal.") {
            Some(name) => self.renewal(suggestion.entity)[name].take(),
            None => row.get(field).unwrap_or(&row["attributes"][field]).clone(),
        };

        if value.as_str().is_some_and(str::is_empty) {
            return Value::Null;
        }

        let fields = suggestion.entity.entity_type.suggestible_fields();
        let kind = fields
            .into_iter()
            .find(|(name, _)| *name == field)
            .map(|(_, kind)| kind);

        match (kind, value.as_u64(), value.as_str()) {
            (Some(FieldKind::Entity(entity_type)), Some(id), _) => json!(entity_type.key(id)),
            (Some(FieldKind::Amount), _, Some(text)) => amount(text).unwrap_or(value),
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
fn amount(text: &str) -> Option<Value> {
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

fn relation_named(name: &str) -> Option<RelationType> {
    RelationType::VARIANTS
        .iter()
        .copied()
        .find(|rel_type| rel_type.name() == name)
}

fn target_of(value: &Value) -> Option<EntityKey> {
    serde_json::from_value(value.clone()).ok()
}
