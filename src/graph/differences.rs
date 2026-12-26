mod balancers;
mod edge;
mod firewall;
mod gateway;
mod hosts;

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
    BillingCycle, ComputeNode, DataStore, Deployment, DnsRecord, Domain, EntityKey, EntityType, Environment,
    EnvironmentClass, Hop, HopCategory, HopListener, HostType, Ip, Lifecycle, LinkedAccount, Provider, RelationType,
    ServerConnection, ServiceKind, Source, Subdomain, Subscription, TlsMode, Workload,
};
use crate::sources::{
    Observation, ObservedBalancer, ObservedDomain, ObservedProgram, ObservedProxy, ObservedRecord, ObservedRule,
    ObservedServer, ObservedStore, ObservedSubscription, ObservedWorkload, ServerDiscovery, is_public,
    normalize_target, proves_ownership,
};
use crate::support::zones;

/// How the inventory compares with what providers reported.
#[derive(Debug, Default)]
pub struct Comparison {
    pub differences: Vec<Difference>,
    /// The entities that a provider reported exactly as they were recorded.
    pub confirmed: BTreeMap<EntityKey, Confirmation>,
    /// What sources say about fields, whether or not that is what was recorded.
    pub reports: Reports,
}

pub type Reports = HashMap<(EntityKey, &'static str), Report>;

#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// The name of the account or server.
    pub source: String,
    pub value: Value,
    pub naming: Naming,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Confirmation {
    /// The name of the account or server that reported it.
    pub source: String,
    pub at: Timestamp,
    #[serde(skip)]
    pub naming: Naming,
}

/// The items whose names a difference, report, or confirmation says as its source and its two sides,
/// so that whoever sees only part of the inventory is told each name only when they see the item.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Naming {
    pub source: Option<EntityKey>,
    pub recorded: Option<EntityKey>,
    pub observed: Option<EntityKey>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DifferenceOrigin {
    Account(u64),
    Server(u64),
}

#[derive(Clone, Debug, Serialize)]
pub struct Difference {
    /// Stays the same until either side changes, so an ignored difference comes back when it does.
    pub key: String,
    #[serde(skip)]
    pub origin: DifferenceOrigin,
    #[serde(skip)]
    pub parent: Option<EntityKey>,
    /// The name of the account or server that reported it.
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
    #[serde(skip)]
    pub naming: Naming,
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
    AddProxy {
        server_id: u64,
        name: String,
        tls_mode: Option<TlsMode>,
        config_location: Option<String>,
    },
    SetHopTlsMode(TlsMode),
    SetHopConfig(String),
    AddHopListener {
        hop_id: u64,
        ip_id: Option<u64>,
        port: Option<u16>,
        protocol: String,
        notes: String,
    },
    SetListenerIp(u64),
    AddHopRule {
        listener_id: u64,
        match_host: Option<String>,
        match_path: Option<String>,
        target: RuleTarget,
    },
    SetRuleTarget(RuleTarget),
    AddWorkload {
        server_id: u64,
        workload: Box<ObservedWorkload>,
        /// Whether the server itself reported it, and so also tells when it's gone.
        is_discovered: bool,
    },
    SetAppFramework(String),
    SetWorkloadRuntime(String),
    SetWorkloadListen {
        address: Option<String>,
        port: Option<u16>,
        socket: Option<String>,
    },
    BindData(EntityKey),
    AddDataStore {
        server_id: u64,
        name: String,
        kind: String,
        container: Option<String>,
    },
    AddDataResource {
        store_id: u64,
        name: String,
        kind: String,
    },
    /// Adds where the programs and data at a provider itself are, by its name.
    AddPlatform(String),
    /// Adds the hop that visitors come in at when a provider passes their requests on.
    AddEdge(String),
    AddTunnel {
        id: String,
        name: String,
    },
    SetTunnel(String),
    /// Adds a server to the ones that something already runs on.
    AddHost(EntityKey),
    /// Adds a router, by the name of its account.
    AddGateway(String),
    /// Records a rule of a router's firewall as a policy on it.
    AddFirewallRule {
        hop_id: u64,
        /// The router's own ID for the rule.
        reference: String,
        name: String,
        notes: String,
    },
    SetFirewallRule {
        name: String,
        notes: String,
    },
    /// Adds a load balancer, by what its provider calls it.
    AddBalancer {
        id: String,
        name: String,
    },
    /// Adds a server that is only known because a panel runs apps on it.
    AddPanelServer {
        reference: String,
        name: String,
        address: Option<String>,
        is_cluster: bool,
    },
    AddProgram {
        platform_id: u64,
        app: String,
        environment_id: Option<u64>,
        program: Box<ObservedProgram>,
    },
    DependOn(EntityKey),
    Delete,
    Decommission,
}

/// Where a rule sends requests.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuleTarget {
    pub hop_id: Option<u64>,
    pub workload_id: Option<u64>,
    pub port: Option<u16>,
    /// The address as a tunnel knows it.
    pub service: Option<String>,
}

impl Graph {
    pub fn compare(&self) -> Comparison {
        if let Some(comparison) = self.whole_comparison() {
            return comparison;
        }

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
                reports: HashMap::new(),
            };
            // Two accounts can have access to the same domain...
            let domains = account
                .observation
                .domains
                .iter()
                .filter(|domain| seen.insert((account.source, &domain.name)));
            comparing.compare(domains, &account.observation);

            comparison.differences.extend(comparing.differences);
            comparison.reports.extend(comparing.reports);
            comparison
                .confirmed
                .extend(comparing.recognized.into_iter().map(|entity| {
                    let confirmation = Confirmation {
                        source: account.name.clone(),
                        at,
                        naming: Naming::default(),
                    };
                    (entity, confirmation)
                }));
        }

        for connection in &self.connections {
            let Some(at) = connection.read_at.filter(|_| connection.discovery.scanned) else {
                continue;
            };
            let Some(server) = self
                .find::<ComputeNode>(connection.compute_node_id)
                .filter(|server| server.lifecycle != Lifecycle::Decommissioned)
            else {
                continue;
            };
            let mut comparing = ComparingServer::new(self, server, None, DifferenceOrigin::Server(connection.id));
            comparing.compare(&connection.discovery, &self.addresses_of(server, connection));
            // The server itself is what a connection reads first...
            comparing.recognized.insert(server.into());

            comparison.differences.extend(comparing.differences);
            comparison.reports.extend(comparing.reports);
            for entity in comparing.recognized {
                comparison.confirmed.entry(entity).or_insert_with(|| Confirmation {
                    source: server.name.clone(),
                    at,
                    naming: Naming {
                        source: Some(server.into()),
                        ..Naming::default()
                    },
                });
            }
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
    reports: Reports,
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
                self.compare_records(&domain.name, records, &observation.made_by_host);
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

        if let Some(edge) = &observation.edge {
            self.compare_edge(edge, &observation.domains);
        }

        if let Some(gateway) = &observation.gateway {
            self.compare_gateway(gateway);
        }

        for address in &observation.reserved_addresses {
            self.compare_address(address);
        }

        if let Some(balancers) = &observation.balancers {
            self.compare_balancers(balancers);
        }

        self.compare_hosts(&observation.hosts);

        self.find_gone(observation);
    }

    fn compare_domain(&mut self, observed: &ObservedDomain) {
        // Nobody registers a zone that a domain hands on, so it's no domain of its own. Its records are
        // still compared...
        if zones::registrable_domain(&observed.name) != Some(observed.name.as_str()) {
            return;
        }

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

        let renewal = self
            .graph
            .domain_subscription(domain)
            .filter(|subscription| subscription.service_kind == ServiceKind::Domain);

        if let Some(expires_on) = observed.expires_on {
            self.field(
                domain,
                "expires_on",
                json!(renewal.and_then(|subscription| subscription.expires_on)),
                json!(expires_on),
                Fix::SetExpiry(expires_on),
            );
        }

        // A domain only has a subscription once it is known when it expires...
        if let (Some(auto_renew), Some(renewal)) = (observed.auto_renew, renewal) {
            self.field(
                renewal,
                "auto_renew",
                json!(renewal.auto_renew),
                json!(auto_renew),
                Fix::SetAutoRenew(auto_renew),
            );
        }

        if !observed.nameservers.is_empty() {
            let list = |mut nameservers: Vec<String>| {
                nameservers.sort();
                nameservers.join(", ")
            };
            let recorded = domain.nameservers.as_deref().map(split_list);
            let nameservers = split_list(&observed.nameservers.join(","));
            // Hostinger only tells the first two of them...
            let recorded = recorded.map(|mut recorded| {
                if self.account.source == Source::Hostinger && nameservers.iter().all(|name| recorded.contains(name)) {
                    recorded.retain(|name| nameservers.contains(name));
                }
                list(recorded)
            });
            let nameservers = list(nameservers);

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
    /// same target belong together, and the others are paired up as changed. What the provider made for its
    /// own programs isn't compared, but it's still there.
    fn compare_records(&mut self, zone: &str, observed: &[ObservedRecord], made_by_host: &[ObservedRecord]) {
        let graph = self.graph;
        // What a zone still has below a part that it handed on is never asked for, so only the zone that
        // was handed that part tells about it...
        let is_here = |hostname: &str| graph.dns_zone_of(hostname) == Some(zone);
        let is_made_by_host = |hostname: &str, record_type: &str| {
            made_by_host
                .iter()
                .any(|made| (&*made.hostname, &*made.record_type) == (hostname, record_type))
        };
        let mut groups: BTreeMap<(&str, &str), RecordGroup> = BTreeMap::new();

        for record in &graph.dns_records {
            let Some(subdomain) = graph.find::<Subdomain>(record.subdomain_id) else {
                continue;
            };

            if is_here(&subdomain.hostname) && matches!(record.record_type.as_str(), "A" | "AAAA" | "CNAME") {
                let group = groups.entry((&subdomain.hostname, &record.record_type)).or_default();
                group.recorded.push(record);
            }
        }

        for record in observed.iter().filter(|record| is_here(&record.hostname)) {
            if record.record_type != "CNAME" && !self.is_answered_at_edge(record) {
                self.compare_address(&record.target);
            }

            let group = groups.entry((&record.hostname, &record.record_type)).or_default();
            group.observed.push(record);
        }

        for (
            (hostname, record_type),
            RecordGroup {
                mut recorded,
                mut observed,
            },
        ) in groups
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
                    None if proves_ownership(&observed.target) => {}
                    None => self.missing(
                        EntityType::DnsRecord,
                        &format!("{} {}", observed.hostname, observed.record_type),
                        json!(observed.target),
                        Fix::AddRecord(observed.clone()),
                    ),
                }
            }

            for record in recorded {
                if self.is_in_use(record) && !is_made_by_host(hostname, record_type) {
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
        match self.graph.ips.iter().find(|ip| ip.address == address) {
            Some(ip) => {
                self.recognized.insert(ip.into());
            }
            None => self.missing(EntityType::Ip, address, Value::Null, Fix::AddIp(address.to_owned())),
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

        self.naming(
            server,
            RelationType::RunsOn.name(),
            recorded.copied(),
            Some(host),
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
            self.naming(
                subscription,
                "covers",
                is_covered.then_some(entity),
                Some(entity),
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
        // Two providers can number what they rent out the same way...
        let is_elsewhere = |subscription: &Subscription| {
            graph.accounts.iter().any(|account| {
                account.provider_id.is_some()
                    && account.provider_id == subscription.provider_id
                    && account.provider_id != self.account.provider_id
            })
        };

        graph
            .subscriptions
            .iter()
            .find(|subscription| {
                subscription.provider_ref.as_ref() == Some(&observed.reference) && !is_elsewhere(subscription)
            })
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
            Source::Proxmox
            | Source::Digitalocean
            | Source::Vultr
            | Source::Linode
            | Source::Hetzner
            | Source::Contabo
            | Source::Idcloudhost => server.provider_ref.is_some(),
            Source::Cloudflare
            | Source::Cpanel
            | Source::Whm
            | Source::Namecheap
            | Source::Godaddy
            | Source::Porkbun
            | Source::Mikrotik
            | Source::Opnsense
            | Source::Pfsense
            | Source::Coolify
            | Source::Dokploy
            | Source::Portainer
            | Source::Kubernetes => false,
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

        if !source.lists_subscriptions() {
            return;
        }

        for subscription in &self.graph.subscriptions {
            let is_listed = observation
                .subscriptions
                .iter()
                .any(|observed| Some(&observed.reference) == subscription.provider_ref.as_ref());
            // What pays for a load balancer is only listed along with it...
            let is_unknown = observation.balancers.is_none()
                && subscription
                    .provider_ref
                    .as_deref()
                    .is_some_and(ObservedBalancer::pays_for_one);

            if is_here(subscription.provider_id, subscription.lifecycle)
                && subscription.provider_ref.is_some()
                && !is_listed
                && !is_unknown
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
        self.compared(entity.into(), field, (recorded, None), (observed, None), fix);
    }

    /// A field whose sides are other items, by their names.
    fn naming(
        &mut self,
        entity: impl Into<EntityKey>,
        field: &'static str,
        recorded: Option<EntityKey>,
        observed: Option<EntityKey>,
        fix: Fix,
    ) {
        let name = |key: Option<EntityKey>| json!(key.map(|key| self.graph.label(key)));
        self.compared(
            entity.into(),
            field,
            (name(recorded), recorded),
            (name(observed), observed),
            fix,
        );
    }

    fn compared(
        &mut self,
        entity: EntityKey,
        field: &'static str,
        (recorded, recorded_item): (Value, Option<EntityKey>),
        (observed, observed_item): (Value, Option<EntityKey>),
        fix: Fix,
    ) {
        self.recognized.insert(entity);
        self.report(entity, field, observed.clone(), observed_item);

        if recorded != observed {
            let difference = self.difference(
                DifferenceKind::Changed,
                entity.entity_type,
                self.graph.label(entity),
                fix,
            );
            self.add(Difference {
                entity: Some(entity),
                field: Some(field),
                recorded,
                observed,
                naming: Naming {
                    recorded: recorded_item,
                    observed: observed_item,
                    ..difference.naming
                },
                ..difference
            });
        }
    }

    fn report(&mut self, entity: EntityKey, field: &'static str, value: Value, item: Option<EntityKey>) {
        let source = self.account.name.clone();
        let naming = Naming {
            observed: item,
            ..Naming::default()
        };
        self.reports.insert((entity, field), Report { source, value, naming });
    }

    fn missing(&mut self, entity_type: EntityType, label: &str, observed: Value, fix: Fix) {
        self.missing_in(None, entity_type, label, observed, fix);
    }

    fn missing_in(
        &mut self,
        parent: Option<EntityKey>,
        entity_type: EntityType,
        label: &str,
        observed: Value,
        fix: Fix,
    ) {
        self.add(Difference {
            parent,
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
            origin: DifferenceOrigin::Account(self.account.id),
            parent: None,
            naming: Naming::default(),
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
        difference.key = difference_key(&difference);
        difference.ignored_id = self.graph.ignored.get(&difference.key).copied();

        self.differences.push(difference);
    }
}

/// The programs that can be told apart by the name of a proxy.
const PROXY_PROGRAMS: [&str; 5] = ["nginx", "caddy", "apache", "haproxy", "traefik"];

/// Compares what runs on a server with what the server itself or a panel says about it.
struct ComparingServer<'a> {
    graph: &'a Graph,
    server: &'a ComputeNode,
    /// The account of the panel, or `None` when the server says it itself.
    panel: Option<&'a LinkedAccount>,
    origin: DifferenceOrigin,
    differences: Vec<Difference>,
    recognized: HashSet<EntityKey>,
    reports: Reports,
}

impl Graph {
    /// The addresses that visitors can find the proxies of a server at, with the likeliest one first.
    fn addresses_of(&self, server: &ComputeNode, connection: &ServerConnection) -> Vec<String> {
        let mut addresses = Vec::new();
        let mut push = |address: &str| {
            let trimmed = address.trim();
            if !trimmed.is_empty() && !addresses.iter().any(|existing: &String| existing == trimmed) {
                addresses.push(trimmed.to_owned());
            }
        };

        if let Some(public) = server.recorded_public_ip() {
            push(public);
        } else if let Some(public) = connection.specs.addresses.iter().find(|address| is_public(address)) {
            push(public);
        } else if connection.host.parse::<std::net::IpAddr>().is_ok() {
            push(&connection.host);
        } else if let Some(first) = connection.specs.addresses.first() {
            push(first);
        }

        for address in &connection.specs.addresses {
            let is_dns_target = self
                .dns_records
                .iter()
                .any(|record| record.lifecycle != Lifecycle::Decommissioned && record.target == *address);
            if is_dns_target {
                push(address);
            }
        }

        addresses
    }

    /// Whether something was added because of what a panel said, or the server itself without one. Only
    /// then does it also know when it's gone. What an unlinked panel said is up to the one that comes after.
    fn was_added_by(&self, panel: Option<&LinkedAccount>, attributes: &Value) -> bool {
        let account_id = attributes["account_id"].as_u64();
        let is_own = match (panel, account_id) {
            (Some(panel), Some(id)) => id == panel.id || !self.accounts.iter().any(|account| account.id == id),
            (None, None) => true,
            _ => false,
        };

        attributes["discovered"] == true && is_own
    }
}

impl<'a> ComparingServer<'a> {
    fn new(
        graph: &'a Graph,
        server: &'a ComputeNode,
        panel: Option<&'a LinkedAccount>,
        origin: DifferenceOrigin,
    ) -> Self {
        Self {
            graph,
            server,
            panel,
            origin,
            differences: Vec::new(),
            recognized: HashSet::new(),
            reports: HashMap::new(),
        }
    }

    fn compare(&mut self, discovery: &ServerDiscovery, listener_ips: &[String]) {
        if !discovery.proxies.is_empty() {
            for address in listener_ips {
                match self.graph.ips.iter().find(|ip| ip.address == *address) {
                    Some(ip) => {
                        self.recognized.insert(ip.into());
                    }
                    None => self.missing(EntityType::Ip, None, address, Value::Null, Fix::AddIp(address.clone())),
                }
            }
        }

        let server_stores = self.compare_stores(&discovery.stores);
        self.compare_workloads(&discovery.workloads, &server_stores);

        // Without a proxy, a server can't tell which apps it has...
        if self.panel.is_none() && !discovery.proxies.is_empty() {
            self.find_gone_workloads(&discovery.workloads);
        }

        for proxy in &discovery.proxies {
            self.compare_proxy(proxy, listener_ips);
        }
    }

    /// What the source of this is called.
    fn source(&self) -> &'a str {
        self.panel.map_or(&self.server.name, |panel| &panel.name)
    }

    /// A server that reads itself is an item, whose name a part says only when it sees it.
    fn naming_of_source(&self) -> Naming {
        Naming {
            source: self.panel.is_none().then(|| self.server.into()),
            ..Naming::default()
        }
    }

    fn compare_stores(&mut self, stores: &[ObservedStore]) -> Vec<u64> {
        let panel = self.panel;
        let mut server_store_ids = Vec::new();

        for observed in stores {
            let expected_name = store_name(&self.server.name, &observed.kind, observed.label().map(without_task));
            let matched = self.find_store(observed, &expected_name);

            let Some(store) = matched else {
                self.missing(
                    EntityType::DataStore,
                    None,
                    &expected_name,
                    json!(observed.kind),
                    Fix::AddDataStore {
                        server_id: self.server.id,
                        name: expected_name.clone(),
                        kind: observed.kind.clone(),
                        container: observed.container.clone(),
                    },
                );
                continue;
            };

            server_store_ids.push(store.id);
            self.recognized.insert(store.into());

            for res in &observed.resources {
                let existing = self.graph.data_resources.iter().find(|resource| {
                    resource.store_id == store.id
                        && resource.lifecycle != Lifecycle::Decommissioned
                        && resource.name.eq_ignore_ascii_case(&res.name)
                });

                match existing {
                    Some(resource) => {
                        self.recognized.insert(resource.into());
                    }
                    None => self.missing(
                        EntityType::DataResource,
                        Some(store.into()),
                        &format!("{} / {}", store.name, res.name),
                        json!(res.kind),
                        Fix::AddDataResource {
                            store_id: store.id,
                            name: res.name.clone(),
                            kind: res.kind.clone(),
                        },
                    ),
                }
            }

            if !observed.resources.is_empty() {
                for resource in self.graph.data_resources.iter().filter(|resource| {
                    resource.store_id == store.id
                        && matches!(resource.lifecycle, Lifecycle::Active | Lifecycle::Deprecated)
                        && self.graph.was_added_by(panel, &resource.attributes)
                }) {
                    let still_exists = observed
                        .resources
                        .iter()
                        .any(|res| res.name.eq_ignore_ascii_case(&resource.name));
                    if !still_exists {
                        self.gone(resource, json!(resource.name), Fix::Decommission);
                    }
                }
            }
        }

        // Also include stores that were already recorded on this server...
        for store in &self.graph.data_stores {
            if store.lifecycle == Lifecycle::Decommissioned || server_store_ids.contains(&store.id) {
                continue;
            }
            if self.is_on_server(store) {
                server_store_ids.push(store.id);
            }
        }

        server_store_ids
    }

    fn is_on_server(&self, store: &DataStore) -> bool {
        let hosts = self.graph.hosts_of_store(store);

        hosts.iter().any(|host| host.id == self.server.id)
    }

    fn find_store(&self, observed: &ObservedStore, expected_name: &str) -> Option<&'a DataStore> {
        let by_plan = self.graph.backup_plans.iter().find_map(|plan| {
            let matches_engine = match observed.kind.as_str() {
                "postgresql" => plan.engine == crate::models::Engine::Postgres,
                "mysql" | "mariadb" => plan.engine == crate::models::Engine::Mysql,
                _ => false,
            };
            (plan.compute_node_id == self.server.id && plan.container == observed.container && matches_engine)
                .then(|| self.graph.find::<DataStore>(plan.data_store_id))
                .flatten()
                .filter(|store| store.lifecycle != Lifecycle::Decommissioned)
        });

        by_plan
            .or_else(|| {
                self.graph.data_stores.iter().find(|store| {
                    store.lifecycle != Lifecycle::Decommissioned
                        && self.is_on_server(store)
                        && is_same_store(store, observed)
                })
            })
            .or_else(|| {
                self.graph.data_stores.iter().find(|store| {
                    let is_other = store.attributes["container"].is_string() && !is_same_store(store, observed);

                    store.lifecycle != Lifecycle::Decommissioned
                        && store.name.eq_ignore_ascii_case(expected_name)
                        && !is_other
                })
            })
    }

    fn compare_workloads(&mut self, workloads: &[ObservedWorkload], server_stores: &[u64]) {
        for observed in workloads {
            let Some((app, deployment, workload)) = self.find_workload(&observed.service_name) else {
                if self.is_retired(&observed.service_name) {
                    continue;
                }

                self.missing(
                    EntityType::Workload,
                    None,
                    &observed.service_name,
                    json!(describe_listen(observed)),
                    Fix::AddWorkload {
                        server_id: self.server.id,
                        workload: Box::new(observed.clone()),
                        is_discovered: true,
                    },
                );
                continue;
            };

            self.recognized.insert(app.into());
            self.recognized.insert(deployment.into());
            self.recognized.insert(workload.into());

            if let Some(framework) = &observed.framework_kind {
                self.field(
                    app,
                    "framework_kind",
                    json!(app.framework_kind),
                    json!(framework),
                    Fix::SetAppFramework(framework.clone()),
                );
            }

            // A panel only knows that an app is in a container, and not what runs in there...
            let is_known = self.panel.is_some() && !workload.runtime_kind.is_empty();

            if !observed.runtime_kind.is_empty() && !is_known {
                self.field(
                    workload,
                    "runtime_kind",
                    json!(workload.runtime_kind),
                    json!(observed.runtime_kind),
                    Fix::SetWorkloadRuntime(observed.runtime_kind.clone()),
                );
            }

            if observed.listen_port.is_some() || observed.socket.is_some() {
                let mut listens = vec![("listen_port", json!(workload.listen_port), json!(observed.listen_port))];
                if observed.socket.is_some() {
                    listens.insert(0, ("socket", json!(workload.socket), json!(observed.socket)));
                }
                if observed.listen_address.is_some() {
                    listens.push((
                        "listen_address",
                        json!(workload.listen_address),
                        json!(observed.listen_address),
                    ));
                }

                for (field, _, value) in &listens {
                    self.report(workload.into(), field, value.clone(), None);
                }

                // All of it is corrected at once...
                if let Some((field, recorded, value)) =
                    listens.into_iter().find(|(_, recorded, value)| recorded != value)
                {
                    self.field(
                        workload,
                        field,
                        recorded,
                        value,
                        Fix::SetWorkloadListen {
                            address: observed.listen_address.clone(),
                            port: observed.listen_port,
                            socket: observed.socket.clone(),
                        },
                    );
                }
            }

            let hosts: Vec<_> = self.graph.related(workload, RelationType::RunsOn).collect();
            if !hosts.contains(&EntityKey::from(self.server)) {
                self.naming(
                    workload,
                    RelationType::RunsOn.name(),
                    hosts.first().copied(),
                    Some(self.server.into()),
                    Fix::SetHost(self.server.into()),
                );
            }

            let existing_data = self.graph.data_of(workload);
            for db_name in &observed.databases {
                let Some(resource) = self.graph.data_resources.iter().find(|resource| {
                    server_stores.contains(&resource.store_id)
                        && resource.lifecycle != Lifecycle::Decommissioned
                        && resource.name.eq_ignore_ascii_case(db_name)
                }) else {
                    continue;
                };
                let key = EntityKey::from(resource);
                if !existing_data.contains(&key) {
                    self.naming(
                        deployment,
                        RelationType::BindsTo.name(),
                        None,
                        Some(key),
                        Fix::BindData(key),
                    );
                }
            }
        }
    }

    fn find_gone_workloads(&mut self, workloads: &[ObservedWorkload]) {
        let panel = self.panel;

        for workload in self.graph.workloads.iter().filter(|workload| {
            matches!(workload.lifecycle, Lifecycle::Active | Lifecycle::Deprecated)
                && self.graph.was_added_by(panel, &workload.attributes)
        }) {
            let hosts: Vec<_> = self.graph.related(workload, RelationType::RunsOn).collect();
            if hosts != [EntityKey::from(self.server)] {
                continue;
            }
            let Some(app) = self
                .graph
                .find::<Deployment>(workload.deployment_id)
                .and_then(|deployment| self.graph.find::<crate::models::App>(deployment.app_id))
            else {
                continue;
            };
            let still_present = workloads
                .iter()
                .any(|observed| observed.service_name.eq_ignore_ascii_case(&app.service_name));
            if !still_present {
                self.gone(workload, json!(app.service_name), Fix::Decommission);
            }
        }
    }

    fn compare_proxy(&mut self, proxy: &ObservedProxy, listener_ips: &[String]) {
        let expected_name = format!("{} ({})", proxy.program, self.server.name);
        let Some(hop) = self.find_proxy(proxy) else {
            self.missing(
                EntityType::Hop,
                None,
                &expected_name,
                json!(proxy.program),
                Fix::AddProxy {
                    server_id: self.server.id,
                    name: expected_name.clone(),
                    tls_mode: proxy.terminates_tls.then_some(TlsMode::Terminate),
                    config_location: proxy.config_location.clone(),
                },
            );
            return;
        };

        self.recognized.insert(hop.into());

        if proxy.terminates_tls && hop.tls_mode.is_none() {
            self.field(
                hop,
                "tls_mode",
                Value::Null,
                json!(TlsMode::Terminate),
                Fix::SetHopTlsMode(TlsMode::Terminate),
            );
        }

        if let Some(location) = &proxy.config_location
            && hop.config_location.is_none()
        {
            self.field(
                hop,
                "config_location",
                Value::Null,
                json!(location),
                Fix::SetHopConfig(location.clone()),
            );
        }

        let ips: Vec<&Ip> = listener_ips
            .iter()
            .filter_map(|address| self.graph.ip_at(address, self.server))
            .filter(|ip| ip.lifecycle != Lifecycle::Decommissioned)
            .collect();

        for ip in &ips {
            for &port in &proxy.ports {
                let exact = self.graph.listeners.iter().find(|listener| {
                    listener.hop_id == hop.id
                        && listener.lifecycle == Lifecycle::Active
                        && listener.ip_id == Some(ip.id)
                        && listener.port == Some(port)
                });
                if let Some(listener) = exact {
                    self.recognized.insert(listener.into());
                    continue;
                }

                let without_ip = self.graph.listeners.iter().find(|listener| {
                    listener.hop_id == hop.id
                        && listener.lifecycle == Lifecycle::Active
                        && listener.ip_id.is_none()
                        && listener.port == Some(port)
                });
                if let Some(listener) = without_ip {
                    self.field(
                        listener,
                        "ip_id",
                        Value::Null,
                        json!(ip.address),
                        Fix::SetListenerIp(ip.id),
                    );
                } else {
                    self.missing(
                        EntityType::HopListener,
                        Some(hop.into()),
                        &format!("{}:{port}", ip.address),
                        json!(hop.name),
                        Fix::AddHopListener {
                            hop_id: hop.id,
                            ip_id: Some(ip.id),
                            port: Some(port),
                            protocol: "tcp".to_owned(),
                            notes: String::new(),
                        },
                    );
                }
            }
        }

        let Some(primary_ip) = ips.first() else { return };
        let primary_listeners: Vec<&HopListener> = self
            .graph
            .listeners
            .iter()
            .filter(|listener| {
                listener.hop_id == hop.id
                    && listener.lifecycle == Lifecycle::Active
                    && listener.ip_id == Some(primary_ip.id)
            })
            .collect();
        let mut matched_rules = HashSet::new();

        for observed in &proxy.rules {
            let Some(listener) = primary_listeners
                .iter()
                .copied()
                .find(|listener| listener.port == Some(observed.listener_port))
            else {
                continue;
            };
            let target_workload_id = observed
                .target_service
                .as_deref()
                .or(observed.match_host.as_deref())
                .and_then(|name| self.find_workload(name))
                .map(|(_, _, workload)| workload.id);
            let existing = self.graph.rules.iter().find(|rule| {
                rule.listener_id == listener.id
                    && rule.lifecycle == Lifecycle::Active
                    && same_optional_host(rule.match_host.as_deref(), observed.match_host.as_deref())
                    && rule.match_path == observed.match_path
            });

            match existing {
                None => self.missing(
                    EntityType::HopRule,
                    Some(listener.into()),
                    &rule_label(observed),
                    json!(observed.target_port),
                    Fix::AddHopRule {
                        listener_id: listener.id,
                        match_host: observed.match_host.clone(),
                        match_path: observed.match_path.clone(),
                        target: RuleTarget {
                            workload_id: target_workload_id,
                            port: observed.target_port,
                            ..RuleTarget::default()
                        },
                    },
                ),
                Some(rule) => {
                    matched_rules.insert(rule.id);
                    let port_changed = observed.target_port.is_some() && rule.target_port != observed.target_port;
                    let workload_changed =
                        target_workload_id.is_some() && rule.target_workload_id != target_workload_id;

                    let expected = target_workload_id.map(|id| EntityType::Workload.key(id));
                    let target = RuleTarget {
                        hop_id: rule.target_hop_id,
                        workload_id: target_workload_id.or(rule.target_workload_id),
                        port: observed.target_port.or(rule.target_port),
                        service: None,
                    };

                    if observed.target_port.is_some() {
                        self.report(rule.into(), "target_port", json!(observed.target_port), None);
                    }
                    if let Some(expected) = expected {
                        let name = json!(self.graph.label(expected));
                        self.report(rule.into(), "target_workload_id", name, Some(expected));
                    }

                    if port_changed {
                        self.field(
                            rule,
                            "target_port",
                            json!(rule.target_port),
                            json!(observed.target_port),
                            Fix::SetRuleTarget(target),
                        );
                    } else if workload_changed {
                        self.naming(
                            rule,
                            "target_workload_id",
                            rule.target_workload_id.map(|id| EntityType::Workload.key(id)),
                            expected,
                            Fix::SetRuleTarget(target),
                        );
                    } else {
                        self.recognized.insert(rule.into());
                    }
                }
            }
        }

        // The rules of a panel can also be gone along with everything else at its proxy...
        if self.panel.is_some() {
            return;
        }

        for listener in primary_listeners {
            for rule in self.graph.rules.iter().filter(|rule| {
                rule.listener_id == listener.id
                    && matches!(rule.lifecycle, Lifecycle::Active | Lifecycle::Deprecated)
                    && !matched_rules.contains(&rule.id)
                    && (hop.managed_by.as_deref() == Some("ssh") || rule.attributes["discovered"] == true)
            }) {
                self.gone(rule, json!(rule.target_port), Fix::Decommission);
            }
        }
    }

    fn find_proxy(&self, proxy: &ObservedProxy) -> Option<&'a Hop> {
        let on_server: Vec<&Hop> = self
            .graph
            .hops
            .iter()
            .filter(|hop| {
                hop.lifecycle != Lifecycle::Decommissioned
                    && hop.category == HopCategory::Proxy
                    && self
                        .graph
                        .related(*hop, RelationType::RunsOn)
                        .any(|key| key == EntityKey::from(self.server))
            })
            .collect();
        let needle = proxy.program.to_lowercase();

        // A name that someone gave says nothing about the program, but the name of another program does...
        let is_other = |hop: &Hop| {
            let name = hop.name.to_lowercase();

            PROXY_PROGRAMS
                .iter()
                .any(|program| *program != needle && name.contains(program))
        };

        on_server
            .iter()
            .copied()
            .find(|hop| hop.name.to_lowercase().contains(&needle))
            .or_else(|| (on_server.len() == 1 && !is_other(on_server[0])).then(|| on_server[0]))
    }

    fn find_workload(&self, service_name: &str) -> Option<(&'a crate::models::App, &'a Deployment, &'a Workload)> {
        let app = self.graph.apps.iter().find(|app| {
            app.lifecycle != Lifecycle::Decommissioned && app.service_name.eq_ignore_ascii_case(service_name)
        })?;
        let preferred_env = self.target_environment_id();
        let server_key = EntityKey::from(self.server);

        let mut candidates: Vec<(&Deployment, &Workload)> = self
            .graph
            .deployments
            .iter()
            .filter(|deployment| deployment.app_id == app.id && deployment.lifecycle != Lifecycle::Decommissioned)
            .flat_map(|deployment| {
                self.graph
                    .workloads_of(deployment)
                    .filter(|workload| workload.lifecycle != Lifecycle::Decommissioned && workload.role == "web")
                    .map(move |workload| (deployment, workload))
            })
            .filter(|(_, workload)| {
                let hosts: Vec<_> = self.graph.related(*workload, RelationType::RunsOn).collect();
                hosts.is_empty() || hosts.contains(&server_key)
            })
            .collect();

        candidates.sort_by_key(|(deployment, workload)| {
            let on_server = self
                .graph
                .related(*workload, RelationType::RunsOn)
                .any(|key| key == server_key);
            let same_env = preferred_env.is_some_and(|env| deployment.environment_id == env);
            (!on_server, !same_env, workload.id)
        });

        let (deployment, workload) = candidates.into_iter().next()?;
        Some((app, deployment, workload))
    }

    /// Whether someone retired the app that a workload would be added to, which has the last word on it.
    fn is_retired(&self, service_name: &str) -> bool {
        let Some(app) = self.graph.apps.iter().find(|app| app.service_name == service_name) else {
            return false;
        };
        let environment_id = self.target_environment_id();
        let deployment = self
            .graph
            .deployments
            .iter()
            .find(|deployment| deployment.app_id == app.id && Some(deployment.environment_id) == environment_id);

        app.lifecycle == Lifecycle::Decommissioned
            || deployment.is_some_and(|deployment| deployment.lifecycle == Lifecycle::Decommissioned)
    }

    fn target_environment_id(&self) -> Option<u64> {
        self.server
            .environment_id
            .or_else(|| {
                self.graph
                    .environments
                    .iter()
                    .find(|env| env.class == EnvironmentClass::Prod)
                    .map(|env: &Environment| env.id)
            })
            .or_else(|| self.graph.environments.first().map(|env| env.id))
    }

    fn field(&mut self, entity: impl Into<EntityKey>, field: &'static str, recorded: Value, observed: Value, fix: Fix) {
        self.compared(entity.into(), field, (recorded, None), (observed, None), fix);
    }

    /// A field whose sides are other items, by their names.
    fn naming(
        &mut self,
        entity: impl Into<EntityKey>,
        field: &'static str,
        recorded: Option<EntityKey>,
        observed: Option<EntityKey>,
        fix: Fix,
    ) {
        let name = |key: Option<EntityKey>| json!(key.map(|key| self.graph.label(key)));
        self.compared(
            entity.into(),
            field,
            (name(recorded), recorded),
            (name(observed), observed),
            fix,
        );
    }

    fn compared(
        &mut self,
        entity: EntityKey,
        field: &'static str,
        (recorded, recorded_item): (Value, Option<EntityKey>),
        (observed, observed_item): (Value, Option<EntityKey>),
        fix: Fix,
    ) {
        self.recognized.insert(entity);
        self.report(entity, field, observed.clone(), observed_item);

        if recorded != observed {
            let difference = self.difference(
                DifferenceKind::Changed,
                entity.entity_type,
                self.graph.label(entity),
                fix,
            );
            self.add(Difference {
                entity: Some(entity),
                field: Some(field),
                recorded,
                observed,
                naming: Naming {
                    recorded: recorded_item,
                    observed: observed_item,
                    ..difference.naming
                },
                ..difference
            });
        }
    }

    fn report(&mut self, entity: EntityKey, field: &'static str, value: Value, item: Option<EntityKey>) {
        let source = self.source().to_owned();
        let naming = Naming {
            observed: item,
            ..self.naming_of_source()
        };
        self.reports.insert((entity, field), Report { source, value, naming });
    }

    fn missing(&mut self, entity_type: EntityType, parent: Option<EntityKey>, label: &str, observed: Value, fix: Fix) {
        self.add(Difference {
            parent,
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
            origin: self.origin,
            parent: None,
            naming: self.naming_of_source(),
            source: self.source().to_owned(),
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
        difference.key = difference_key(&difference);
        difference.ignored_id = self.graph.ignored.get(&difference.key).copied();

        self.differences.push(difference);
    }
}

pub(super) fn difference_key(difference: &Difference) -> String {
    [
        difference.entity_type.name(),
        &difference.label,
        difference.field.unwrap_or_default(),
        &difference.recorded.to_string(),
        &difference.observed.to_string(),
    ]
    .join("|")
}

/// The name of a container without the number and ID that Docker Swarm puts behind the one of its service,
/// which are different after every update.
fn without_task(container: &str) -> &str {
    let mut parts = container.rsplitn(3, '.');

    match (parts.next(), parts.next(), parts.next()) {
        (Some(id), Some(number), Some(service))
            if id.len() == 25
                && id.chars().all(|letter| letter.is_ascii_alphanumeric())
                && number.parse::<u32>().is_ok() =>
        {
            service
        }
        _ => container,
    }
}

pub(super) fn is_same_store(store: &DataStore, observed: &ObservedStore) -> bool {
    let recorded = store.attributes["container"].as_str().map(without_task);

    store.kind == observed.kind && recorded == observed.container.as_deref().map(without_task)
}

fn store_name(server: &str, kind: &str, container: Option<&str>) -> String {
    match container {
        Some(container) => format!("{container} ({server})"),
        None => {
            let label = match kind {
                "postgresql" => "PostgreSQL",
                "mariadb" => "MariaDB",
                "mysql" => "MySQL",
                "redis" => "Redis",
                "r2" => "R2",
                "d1" => "D1",
                "workers_kv" => "KV",
                "queues" => "Queues",
                other => other,
            };
            format!("{label} ({server})")
        }
    }
}

fn describe_listen(workload: &ObservedWorkload) -> String {
    if let Some(socket) = &workload.socket {
        socket.clone()
    } else if let Some(port) = workload.listen_port {
        format!(":{port}")
    } else {
        workload.runtime_kind.clone()
    }
}

fn rule_label(rule: &ObservedRule) -> String {
    let host = rule.match_host.as_deref().unwrap_or("*");
    match &rule.match_path {
        Some(path) => format!("{host}{path}"),
        None => host.to_owned(),
    }
}

fn same_optional_host(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        (None, None) => true,
        _ => false,
    }
}

fn money(amount: &Decimal, currency: &str) -> String {
    format!("{currency} {}", amount.round(2).normalized())
}
