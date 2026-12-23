use std::collections::{BTreeMap, HashMap, HashSet};

use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::graph::Graph;
use crate::graph::billing::split_list;
use crate::models::{
    BillingCycle, ComputeNode, DnsRecord, Domain, EntityKey, EntityType, HostType, Lifecycle, LinkedAccount, Provider,
    RelationType, ServiceKind, Source, Subdomain, Subscription,
};
use crate::sources::{
    Observation, ObservedDomain, ObservedRecord, ObservedServer, ObservedSubscription, normalize_target,
};
use crate::support::zones;

/// How the inventory compares with what providers reported.
#[derive(Debug, Default)]
pub struct Comparison {
    pub differences: Vec<Difference>,
    /// The entities that a provider reported exactly as they were recorded.
    pub confirmed: BTreeMap<EntityKey, Confirmation>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Confirmation {
    /// The name of the account that reported it.
    pub source: String,
    pub at: Timestamp,
}

#[derive(Clone, Debug, Serialize)]
pub struct Difference {
    /// Stays the same until either side changes, so an ignored difference comes back when it does.
    pub key: String,
    pub account_id: u64,
    /// The name of the account that reported it.
    pub source: String,
    pub kind: DifferenceKind,
    pub entity_type: EntityType,
    pub entity: Option<EntityKey>,
    pub label: String,
    pub field: Option<&'static str>,
    pub recorded: Value,
    pub observed: Value,
    pub ignored_id: Option<u64>,
    #[serde(skip)]
    pub fix: Fix,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum DifferenceKind {
    /// The provider has it, but the inventory doesn't.
    Missing,
    Changed,
    /// The inventory has it, but the provider doesn't.
    Gone,
}

/// What makes the inventory agree with the provider.
#[derive(Clone, Debug)]
pub enum Fix {
    AddDomain(String),
    AddRecord(ObservedRecord),
    AddIp(String),
    AddServer(ObservedServer),
    AddSubscription(ObservedSubscription),
    SetDomainProvider(RelationType),
    SetNameservers(String),
    SetExpiry(Date),
    SetTarget(String),
    SetProxied(bool),
    SetAddress(String),
    SetProvider,
    SetHost(EntityKey),
    SetReference(String),
    SetAutoRenew(bool),
    SetPrice(Decimal, String),
    SetCycle(BillingCycle, Option<u16>),
    Cover(EntityKey),
    Delete,
    Decommission,
}

impl Graph {
    pub fn compare(&self) -> Comparison {
        let mut comparison = Comparison::default();
        let mut seen = HashSet::new();

        for account in &self.accounts {
            let Some(at) = account.synced_at else { continue };
            let mut comparing = Comparing {
                graph: self,
                account,
                provider: self.provider_of(account),
                differences: Vec::new(),
                recognized: HashSet::new(),
            };
            // Two accounts can have access to the same domain...
            let domains = account
                .observation
                .domains
                .iter()
                .filter(|domain| seen.insert((account.source, &domain.name)));
            comparing.compare(domains, &account.observation);

            comparison.differences.extend(comparing.differences);
            comparison
                .confirmed
                .extend(comparing.recognized.into_iter().map(|entity| {
                    let confirmation = Confirmation {
                        source: account.name.clone(),
                        at,
                    };
                    (entity, confirmation)
                }));
        }

        let differences = &mut comparison.differences;
        differences.sort_by(|a, b| {
            (a.entity_type, &a.label, a.kind, a.field, &a.key).cmp(&(b.entity_type, &b.label, b.kind, b.field, &b.key))
        });
        // Two providers can report the same, such as the nameservers of a domain...
        differences.dedup_by(|a, b| a.key == b.key);

        for difference in differences.iter() {
            if let Some(entity) = &difference.entity {
                comparison.confirmed.remove(entity);
            }
        }

        comparison
    }

    /// The provider in the inventory that stands for a linked account.
    pub fn provider_of(&self, account: &LinkedAccount) -> Option<&Provider> {
        match account.provider_id {
            Some(id) => self.find(id),
            None => self
                .unlinked_providers()
                .find(|provider| provider.name.eq_ignore_ascii_case(&account.name)),
        }
    }

    /// Finds the server that a provider reported. Its addresses come before its name, because people
    /// rename servers.
    pub fn observed_server(&self, account: &LinkedAccount, observed: &ObservedServer) -> Option<&ComputeNode> {
        let provider_id = self.provider_of(account).map(|provider| provider.id);
        let reference = observed.reference.as_ref();
        let is_from_here = |server: &ComputeNode| {
            provider_id.is_some() && server.provider_id == provider_id && server.provider_ref.is_some()
        };
        let mut servers = self
            .compute_nodes
            .iter()
            .filter(|server| server.lifecycle != Lifecycle::Decommissioned);

        servers
            .clone()
            .find(|server| is_from_here(server) && server.provider_ref.as_ref() == reference)
            .or_else(|| {
                let address = observed.address.as_deref()?;
                servers
                    .clone()
                    .find(|server| server.recorded_public_ip() == Some(address))
            })
            .or_else(|| {
                servers.clone().find(|server| {
                    let connection = self.connection(server).filter(|_| !is_from_here(server));
                    let mut own = connection.iter().flat_map(|connection| &connection.specs.addresses);

                    own.any(|address| observed.specs.addresses.contains(address))
                })
            })
            .or_else(|| {
                servers.find(|server| !is_from_here(server) && server.name.eq_ignore_ascii_case(&observed.name))
            })
    }

    /// Finds the provider that a new account is probably about, preferably by its own name.
    pub fn unlinked_provider(&self, source: Source, name: &str) -> Option<&Provider> {
        let source = source.name().to_lowercase();

        self.unlinked_providers()
            .find(|provider| provider.name.eq_ignore_ascii_case(name))
            .or_else(|| {
                self.unlinked_providers()
                    .find(|provider| provider.name.to_lowercase().contains(&source))
            })
    }

    fn unlinked_providers(&self) -> impl Iterator<Item = &Provider> {
        self.providers.iter().filter(|provider| {
            let is_linked = self
                .accounts
                .iter()
                .any(|account| account.provider_id == Some(provider.id));

            provider.lifecycle != Lifecycle::Decommissioned && !is_linked
        })
    }
}

struct Comparing<'a> {
    graph: &'a Graph,
    account: &'a LinkedAccount,
    provider: Option<&'a Provider>,
    differences: Vec<Difference>,
    recognized: HashSet<EntityKey>,
}

/// The records with one name and type.
#[derive(Default)]
struct RecordGroup<'a> {
    recorded: Vec<&'a DnsRecord>,
    observed: Vec<&'a ObservedRecord>,
}

impl<'a> Comparing<'a> {
    fn compare<'b>(&mut self, domains: impl Iterator<Item = &'b ObservedDomain>, observation: &Observation) {
        for domain in domains {
            self.compare_domain(domain);

            if let Some(records) = &domain.records {
                self.compare_records(&domain.name, records);
            }
        }

        let mut servers: HashMap<&str, EntityKey> = HashMap::new();
        let mut paid: HashMap<&str, EntityKey> = HashMap::new();

        for observed in &observation.servers {
            let Some(server) = self.compare_server(observed) else {
                continue;
            };

            if let Some(reference) = &observed.reference {
                servers.insert(reference, server);
            }

            if let Some(reference) = &observed.subscription_ref {
                paid.insert(reference, server);
            }
        }

        for observed in &observation.servers {
            let of = |reference: &Option<String>| servers.get(reference.as_deref()?).copied();

            if let (Some(server), Some(host)) = (of(&observed.reference), of(&observed.host)) {
                self.compare_host(server, host);
            }
        }

        for subscription in &observation.subscriptions {
            let covered = match &subscription.domain {
                Some(name) => self
                    .graph
                    .domains
                    .iter()
                    .find(|domain| domain.name == *name)
                    .map(EntityKey::from),
                None => paid.get(subscription.reference.as_str()).copied(),
            };
            self.compare_subscription(subscription, covered);
        }

        self.find_gone(observation);
    }

    fn compare_domain(&mut self, observed: &ObservedDomain) {
        let Some(domain) = self.graph.domains.iter().find(|domain| domain.name == observed.name) else {
            return self.missing(
                EntityType::Domain,
                &observed.name,
                Value::Null,
                Fix::AddDomain(observed.name.clone()),
            );
        };

        if domain.lifecycle == Lifecycle::Decommissioned {
            return;
        }

        if observed.is_registered {
            self.compare_domain_provider(domain, RelationType::RegisteredAt);
        }

        if observed.records.is_some() {
            self.compare_domain_provider(domain, RelationType::DnsHostedAt);
        }

        if let Some(expires_on) = observed.expires_on {
            let recorded = self
                .graph
                .domain_subscription(domain)
                .filter(|subscription| subscription.service_kind == ServiceKind::Domain)
                .and_then(|subscription| subscription.expires_on);

            self.field(
                domain,
                "expires_on",
                json!(recorded),
                json!(expires_on),
                Fix::SetExpiry(expires_on),
            );
        }

        if !observed.nameservers.is_empty() {
            let list = |mut nameservers: Vec<String>| {
                nameservers.sort();
                nameservers.join(", ")
            };
            let recorded = domain
                .nameservers
                .as_deref()
                .map(|nameservers| list(split_list(nameservers)));
            let nameservers = list(split_list(&observed.nameservers.join(",")));

            self.field(
                domain,
                "nameservers",
                json!(recorded),
                json!(nameservers),
                Fix::SetNameservers(nameservers),
            );
        }
    }

    fn compare_domain_provider(&mut self, domain: &Domain, role: RelationType) {
        let recorded = self
            .graph
            .related(domain, role)
            .find_map(|key| self.graph.find::<Provider>(key.id));

        self.field(
            domain,
            role.name(),
            json!(recorded.map(|provider| &provider.name)),
            self.provider_name(),
            Fix::SetDomainProvider(role),
        );
    }

    /// Compares all records of a zone. When a name has several records of one type, those with the
    /// same target belong together, and the others are paired up as changed.
    fn compare_records(&mut self, zone: &str, observed: &[ObservedRecord]) {
        let mut groups: BTreeMap<(&str, &str), RecordGroup> = BTreeMap::new();

        for record in &self.graph.dns_records {
            let Some(subdomain) = self.graph.find::<Subdomain>(record.subdomain_id) else {
                continue;
            };

            if zones::registrable_domain(&subdomain.hostname) == Some(zone)
                && matches!(record.record_type.as_str(), "A" | "AAAA" | "CNAME")
            {
                let group = groups.entry((&subdomain.hostname, &record.record_type)).or_default();
                group.recorded.push(record);
            }
        }

        for record in observed {
            if record.record_type != "CNAME" {
                self.compare_address(&record.target);
            }

            let group = groups.entry((&record.hostname, &record.record_type)).or_default();
            group.observed.push(record);
        }

        for RecordGroup {
            mut recorded,
            mut observed,
        } in groups.into_values()
        {
            recorded.retain(|record| {
                let target = normalize_target(&record.target);
                let Some(index) = observed.iter().position(|observed| observed.target == target) else {
                    return record.lifecycle != Lifecycle::Decommissioned;
                };

                self.compare_proxied(record, observed.remove(index));
                false
            });

            let mut recorded = recorded.into_iter();

            for observed in observed {
                match recorded.next() {
                    Some(record) => {
                        let target = Fix::SetTarget(observed.target.clone());
                        self.field(record, "target", json!(record.target), json!(observed.target), target);
                        self.compare_proxied(record, observed);
                    }
                    None => self.missing(
                        EntityType::DnsRecord,
                        &format!("{} {}", observed.hostname, observed.record_type),
                        json!(observed.target),
                        Fix::AddRecord(observed.clone()),
                    ),
                }
            }

            for record in recorded {
                if self.is_in_use(record) {
                    self.gone(record, json!(record.target), Fix::Delete);
                }
            }
        }
    }

    fn compare_proxied(&mut self, record: &DnsRecord, observed: &ObservedRecord) {
        let proxied = observed.proxied.unwrap_or_default();
        let is_known = observed.proxied.is_some() && (proxied || record.proxied.is_some());

        if is_known {
            self.field(
                record,
                "proxied",
                json!(record.proxied),
                json!(proxied),
                Fix::SetProxied(proxied),
            );
        } else {
            self.recognized.insert(record.into());
        }
    }

    /// A planned record isn't expected to be there yet.
    fn is_in_use(&self, record: &DnsRecord) -> bool {
        let is_in_use = |lifecycle| matches!(lifecycle, Lifecycle::Active | Lifecycle::Deprecated);
        let subdomain = self.graph.find::<Subdomain>(record.subdomain_id);

        is_in_use(record.lifecycle) && subdomain.is_some_and(|subdomain| is_in_use(subdomain.lifecycle))
    }

    fn compare_address(&mut self, address: &str) {
        if !self.graph.ips.iter().any(|ip| ip.address == address) {
            self.missing(EntityType::Ip, address, Value::Null, Fix::AddIp(address.to_owned()));
        }
    }

    fn compare_server(&mut self, observed: &ObservedServer) -> Option<EntityKey> {
        if let Some(address) = &observed.address {
            self.compare_address(address);
        }

        let Some(server) = self.graph.observed_server(self.account, observed) else {
            self.missing(
                EntityType::ComputeNode,
                &observed.name,
                json!(observed.address.as_ref().or(observed.reference.as_ref())),
                Fix::AddServer(observed.clone()),
            );
            return None;
        };

        if let Some(address) = &observed.address {
            self.field(
                server,
                "recorded_public_ip",
                json!(server.recorded_public_ip()),
                json!(address),
                Fix::SetAddress(address.clone()),
            );
        }
        self.compare_provider(server, server.provider_id);

        if let Some(reference) = &observed.reference {
            self.field(
                server,
                "provider_ref",
                json!(server.provider_ref),
                json!(reference),
                Fix::SetReference(reference.clone()),
            );
        }

        Some(server.into())
    }

    fn compare_host(&mut self, server: EntityKey, host: EntityKey) {
        let hosts: Vec<_> = self.graph.related(server, RelationType::RunsOn).collect();
        let recorded = hosts
            .iter()
            .find(|&&recorded| recorded == host)
            .or_else(|| hosts.first());

        self.field(
            server,
            RelationType::RunsOn.name(),
            json!(recorded.map(|&recorded| self.graph.label(recorded))),
            json!(self.graph.label(host)),
            Fix::SetHost(host),
        );
    }

    fn compare_subscription(&mut self, observed: &ObservedSubscription, covered: Option<EntityKey>) {
        let Some(subscription) = self.find_subscription(observed, covered) else {
            // The subscription of a domain is added along with the date on which it expires...
            if observed.service_kind != ServiceKind::Domain {
                self.missing(
                    EntityType::Subscription,
                    &observed.plan_name,
                    json!(observed.reference),
                    Fix::AddSubscription(observed.clone()),
                );
            }
            return;
        };

        self.compare_provider(subscription, subscription.provider_id);
        self.field(
            subscription,
            "provider_ref",
            json!(subscription.provider_ref),
            json!(observed.reference),
            Fix::SetReference(observed.reference.clone()),
        );
        self.field(
            subscription,
            "auto_renew",
            json!(subscription.auto_renew),
            json!(observed.auto_renew),
            Fix::SetAutoRenew(observed.auto_renew),
        );
        self.field(
            subscription,
            "price",
            json!(
                subscription
                    .price
                    .as_ref()
                    .map(|price| money(price, &subscription.currency))
            ),
            json!(money(&observed.price, &observed.currency)),
            Fix::SetPrice(observed.price.clone(), observed.currency.clone()),
        );

        // For a domain, the date on which it's billed can be earlier than the one on which it expires...
        if let Some(expires_on) = observed
            .expires_on
            .filter(|_| observed.service_kind != ServiceKind::Domain)
        {
            self.field(
                subscription,
                "expires_on",
                json!(subscription.expires_on),
                json!(expires_on),
                Fix::SetExpiry(expires_on),
            );
        }

        if let Some(cycle) = observed.billing_cycle {
            let months = |cycle: Option<BillingCycle>, months: Option<u16>| match cycle {
                Some(BillingCycle::MultiYear) => json!(months),
                cycle => json!(cycle),
            };

            self.field(
                subscription,
                "billing_cycle",
                months(subscription.billing_cycle, subscription.cycle_months),
                months(Some(cycle), observed.cycle_months),
                Fix::SetCycle(cycle, observed.cycle_months),
            );
        }

        if let Some(entity) = covered {
            let is_covered = self
                .graph
                .related(subscription, RelationType::Covers)
                .any(|covered| covered == entity);
            let name = json!(self.graph.label(entity));

            self.field(
                subscription,
                "covers",
                if is_covered { name.clone() } else { Value::Null },
                name,
                Fix::Cover(entity),
            );
        }
    }

    fn find_subscription(
        &self,
        observed: &ObservedSubscription,
        covered: Option<EntityKey>,
    ) -> Option<&'a Subscription> {
        let graph = self.graph;
        let is_for_domain = observed.service_kind == ServiceKind::Domain;

        graph
            .subscriptions
            .iter()
            .find(|subscription| subscription.provider_ref.as_ref() == Some(&observed.reference))
            .or_else(|| {
                graph
                    .subscriptions_covering(covered?)
                    .filter(|subscription| (subscription.service_kind == ServiceKind::Domain) == is_for_domain)
                    .find(|subscription| subscription.provider_ref.is_none())
            })
    }

    /// Finds what is still recorded at this provider, although it's no longer there.
    fn find_gone(&mut self, observation: &Observation) {
        let Some(provider) = self.provider else { return };
        let is_here = |provider_id: Option<u64>, lifecycle: Lifecycle| {
            provider_id == Some(provider.id) && matches!(lifecycle, Lifecycle::Active | Lifecycle::Deprecated)
        };

        let source = self.account.source;
        // Not everything that is recorded at a provider was once reported by it...
        let is_reported = |server: &ComputeNode| match source {
            Source::Hostinger => server.host_type == Some(HostType::Vps),
            Source::Proxmox => server.provider_ref.is_some(),
            Source::Cloudflare => false,
        };

        for server in &self.graph.compute_nodes {
            if is_here(server.provider_id, server.lifecycle)
                && is_reported(server)
                && !self.recognized.contains(&server.into())
            {
                let recorded = server.recorded_public_ip().or(server.provider_ref.as_deref());
                self.gone(server, json!(recorded), Fix::Decommission);
            }
        }

        if source != Source::Hostinger {
            return;
        }

        for subscription in &self.graph.subscriptions {
            let is_listed = observation
                .subscriptions
                .iter()
                .any(|observed| Some(&observed.reference) == subscription.provider_ref.as_ref());

            if is_here(subscription.provider_id, subscription.lifecycle)
                && subscription.provider_ref.is_some()
                && !is_listed
            {
                self.gone(subscription, json!(subscription.provider_ref), Fix::Decommission);
            }
        }
    }

    fn compare_provider(&mut self, entity: impl Into<EntityKey>, provider_id: Option<u64>) {
        let recorded = provider_id.and_then(|id| self.graph.find::<Provider>(id));

        self.field(
            entity,
            "provider_id",
            json!(recorded.map(|provider| &provider.name)),
            self.provider_name(),
            Fix::SetProvider,
        );
    }

    fn provider_name(&self) -> Value {
        json!(
            self.provider
                .map_or(self.account.name.as_str(), |provider| provider.name.as_str())
        )
    }

    fn field(&mut self, entity: impl Into<EntityKey>, field: &'static str, recorded: Value, observed: Value, fix: Fix) {
        let entity = entity.into();
        self.recognized.insert(entity);

        if recorded != observed {
            self.add(Difference {
                entity: Some(entity),
                field: Some(field),
                recorded,
                observed,
                ..self.difference(
                    DifferenceKind::Changed,
                    entity.entity_type,
                    self.graph.label(entity),
                    fix,
                )
            });
        }
    }

    fn missing(&mut self, entity_type: EntityType, label: &str, observed: Value, fix: Fix) {
        self.add(Difference {
            observed,
            ..self.difference(DifferenceKind::Missing, entity_type, label.to_owned(), fix)
        });
    }

    fn gone(&mut self, entity: impl Into<EntityKey>, recorded: Value, fix: Fix) {
        let entity = entity.into();

        self.add(Difference {
            entity: Some(entity),
            recorded,
            ..self.difference(DifferenceKind::Gone, entity.entity_type, self.graph.label(entity), fix)
        });
    }

    fn difference(&self, kind: DifferenceKind, entity_type: EntityType, label: String, fix: Fix) -> Difference {
        Difference {
            key: String::new(),
            account_id: self.account.id,
            source: self.account.name.clone(),
            kind,
            entity_type,
            entity: None,
            label,
            field: None,
            recorded: Value::Null,
            observed: Value::Null,
            ignored_id: None,
            fix,
        }
    }

    fn add(&mut self, mut difference: Difference) {
        difference.key = [
            difference.entity_type.name(),
            &difference.label,
            difference.field.unwrap_or_default(),
            &difference.recorded.to_string(),
            &difference.observed.to_string(),
        ]
        .join("|");
        difference.ignored_id = self.graph.ignored.get(&difference.key).copied();

        self.differences.push(difference);
    }
}

fn money(amount: &Decimal, currency: &str) -> String {
    format!("{currency} {}", amount.round(2).normalized())
}
