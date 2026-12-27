//! Compares the load balancers of a cloud, which spread the requests to a port over several servers.

use std::collections::HashSet;

use serde_json::json;

use super::edge::is_in_use;
use super::{Comparing, Fix};
use crate::graph::Said;
use crate::models::{EntityType, Hop, HopListener, HopRule, Ip, Lifecycle};
use crate::sources::{BalancedPort, Destination, ObservedBalancer, ObservedIngress};

impl<'a> Comparing<'a> {
    pub(super) fn compare_balancers(&mut self, balancers: &[ObservedBalancer]) {
        for balancer in balancers {
            for address in &balancer.addresses {
                self.compare_address(address);
            }

            match self.find_balancer(balancer) {
                Some(hop) => self.compare_balancer(balancer, hop),
                None => self.missing(
                    EntityType::Hop,
                    &balancer.name,
                    Said::fixed(self.graph.name_of_kind("hop", "load_balancer")),
                    Fix::AddBalancer {
                        id: balancer.id.clone(),
                        name: balancer.name.clone(),
                    },
                ),
            }
        }

        for hop in &self.graph.hops {
            if let Some(id) = hop.load_balancer_id()
                && hop.attributes["account_id"] == self.account.id
                && is_in_use(hop.lifecycle)
                && !balancers.iter().any(|balancer| balancer.id == id)
            {
                self.gone(hop, Said::of(hop, id), Fix::Decommission);
            }
        }
    }

    /// Finds the load balancer by its ID at this account, or else one that someone recorded by hand and that
    /// has the same name or a port open at one of its addresses.
    fn find_balancer(&self, balancer: &ObservedBalancer) -> Option<&'a Hop> {
        let graph = self.graph;
        let balancers = graph
            .hops
            .iter()
            .filter(|hop| hop.is_load_balancer() && hop.lifecycle != Lifecycle::Decommissioned);
        let mut unclaimed = balancers.clone().filter(|hop| hop.load_balancer_id().is_none());
        let is_reached_there = |hop: &Hop| {
            graph
                .active_listeners_of(hop.into())
                .iter()
                .filter_map(|listener| graph.find::<Ip>(listener.ip_id?))
                .any(|ip| balancer.addresses.contains(&ip.address))
        };

        balancers
            .clone()
            .find(|hop| hop.attributes["account_id"] == self.account.id && hop.load_balancer_id() == Some(&balancer.id))
            .or_else(|| {
                unclaimed
                    .clone()
                    .find(|hop| hop.name.eq_ignore_ascii_case(&balancer.name))
            })
            .or_else(|| unclaimed.find(|hop| is_reached_there(hop)))
    }

    /// Every port has a listener at each address, with a rule for every server behind it.
    fn compare_balancer(&mut self, balancer: &ObservedBalancer, hop: &'a Hop) {
        self.recognized.insert(hop.into());
        let mut matched = HashSet::new();
        let addresses: Vec<Option<&str>> = if balancer.addresses.is_empty() {
            vec![None]
        } else {
            balancer
                .addresses
                .iter()
                .map(|address| Some(address.as_str()))
                .collect()
        };

        for port in &balancer.ports {
            for &address in &addresses {
                let ip = address.and_then(|address| self.graph.ip_at(address, hop));

                // The address itself is added first...
                if address.is_some() && ip.is_none() {
                    continue;
                }

                match self.balanced_listener(port, ip, hop, &matched) {
                    Some(listener) => {
                        matched.insert(listener.id);
                        self.recognized.insert(listener.into());
                        self.compare_targets(port, hop, listener);
                    }
                    None => self.missing_in(
                        Some(hop.into()),
                        EntityType::HopListener,
                        &format!("{}:{}", address.unwrap_or("*"), port.port),
                        Said::read(port.protocol.as_str()),
                        Fix::AddHopListener {
                            hop_id: hop.id,
                            ip_id: ip.map(|ip| ip.id),
                            port: Some(port.port),
                            protocol: port.protocol.clone(),
                            notes: String::new(),
                        },
                    ),
                }
            }
        }

        for listener in &self.graph.listeners {
            if listener.hop_id == hop.id
                && is_in_use(listener.lifecycle)
                && listener.attributes["discovered"] == true
                && !matched.contains(&listener.id)
            {
                self.gone(listener, Said::of(listener, json!(listener.port)), Fix::Decommission);
            }
        }
    }

    fn balanced_listener(
        &self,
        port: &BalancedPort,
        ip: Option<&Ip>,
        hop: &Hop,
        matched: &HashSet<u64>,
    ) -> Option<&'a HopListener> {
        self.graph.listeners.iter().find(|listener| {
            listener.hop_id == hop.id
                && is_in_use(listener.lifecycle)
                && !matched.contains(&listener.id)
                && listener.port == Some(port.port)
                && listener.ip_id == ip.map(|ip| ip.id)
                && listener.protocol.eq_ignore_ascii_case("udp") == port.is_udp()
        })
    }

    /// Every server gets a rule of its own, which tells the address and port that requests go to there.
    fn compare_targets(&mut self, port: &BalancedPort, hop: &'a Hop, listener: &'a HopListener) {
        let mut matched = HashSet::new();

        for service in &port.targets {
            let rule = self.balanced_rule(listener, service);
            matched.extend(rule.map(|rule| rule.id));
            let observed = ObservedIngress {
                hostname: None,
                path: None,
                service: service.clone(),
            };
            self.compare_ingress(&observed, None, &Destination::of(service), &[], (hop, listener, rule));
        }

        self.find_gone_rules(listener, &matched);
    }

    fn balanced_rule(&self, listener: &HopListener, service: &str) -> Option<&'a HopRule> {
        self.graph.rules.iter().find(|rule| {
            rule.listener_id == listener.id
                && rule.lifecycle == Lifecycle::Active
                && rule.match_host.is_none()
                && rule.match_path.is_none()
                && rule.service() == Some(service)
        })
    }
}
