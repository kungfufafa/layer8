//! Compares which ports a router passes on to servers in the private network behind it.

use std::collections::HashSet;

use serde_json::json;

use super::edge::is_in_use;
use super::{Comparing, Fix};
use crate::graph::Said;
use crate::models::{EntityType, Hop, HopCategory, HopListener, Ip, Lifecycle};
use crate::sources::{Destination, ObservedForward, ObservedGateway, ObservedIngress};

impl<'a> Comparing<'a> {
    pub(super) fn compare_gateway(&mut self, gateway: &ObservedGateway) {
        for address in &gateway.addresses {
            self.compare_address(address);
        }

        let Some(hop) = self.find_gateway(gateway) else {
            return self.missing(
                EntityType::Hop,
                &self.account.name,
                Said::fixed(self.graph.name_of_kind("hop", "nat")),
                Fix::AddGateway(self.account.name.clone()),
            );
        };
        self.recognized.insert(hop.into());
        let mut matched = HashSet::new();

        for forward in &gateway.forwards {
            let listener = self.compare_forward(forward, hop, &matched);
            matched.extend(listener.map(|listener| listener.id));
        }

        for listener in &self.graph.listeners {
            if listener.hop_id == hop.id
                && is_in_use(listener.lifecycle)
                && !gateway.hides_forwards
                && listener.attributes["discovered"] == true
                && !matched.contains(&listener.id)
            {
                self.gone(listener, Said::of(listener, json!(listener.port)), Fix::Decommission);
            }
        }

        // When they couldn't be read, nothing is known about the ones that were recorded either...
        if let Some(rules) = &gateway.firewall {
            self.compare_firewall(rules, hop);
        }
    }

    /// Finds the router by its account, or else one that someone recorded by hand and that has the same
    /// name or a port open at the same address.
    fn find_gateway(&self, gateway: &ObservedGateway) -> Option<&'a Hop> {
        let graph = self.graph;
        let names = [&self.account.name, &gateway.name];
        let routers = graph
            .hops
            .iter()
            .filter(|hop| hop.category == HopCategory::Forwarding && hop.lifecycle != Lifecycle::Decommissioned);
        let mut unclaimed = routers.clone().filter(|hop| hop.attributes["account_id"].is_null());
        let is_reached_there = |hop: &Hop| {
            graph
                .active_listeners_of(hop.into())
                .iter()
                .filter_map(|listener| graph.find::<Ip>(listener.ip_id?))
                .any(|ip| gateway.addresses.contains(&ip.address))
        };

        routers
            .clone()
            .find(|hop| hop.attributes["account_id"] == self.account.id)
            .or_else(|| {
                unclaimed
                    .clone()
                    .find(|hop| names.iter().any(|name| name.eq_ignore_ascii_case(&hop.name)))
            })
            .or_else(|| unclaimed.find(|hop| is_reached_there(hop)))
    }

    /// Returns the open port in the inventory, which leads to a single server.
    fn compare_forward(
        &mut self,
        forward: &ObservedForward,
        hop: &'a Hop,
        matched: &HashSet<u64>,
    ) -> Option<&'a HopListener> {
        let ip = forward
            .address
            .as_ref()
            .and_then(|address| self.graph.ip_at(address, hop));
        let listener = self.find_listener(forward, ip, hop, matched);

        // The address itself is added first...
        if ip.is_none() && forward.address.is_some() {
            return listener;
        }

        let service = forward.service();
        let Some(listener) = listener else {
            self.missing_in(
                Some(hop.into()),
                EntityType::HopListener,
                &forward.label(),
                Said::read(service.as_str()),
                Fix::AddHopListener {
                    hop_id: hop.id,
                    ip_id: ip.map(|ip| ip.id),
                    port: forward.port,
                    protocol: forward.protocol.clone(),
                    notes: forward.note.clone(),
                },
            );
            return None;
        };

        match ip.filter(|_| listener.ip_id.is_none()) {
            Some(ip) => self.field(
                listener,
                "ip_id",
                Said::of(listener, json!(listener.ip_id)),
                Said::of(ip, ip.address.as_str()),
                Fix::SetListenerIp(ip.id),
            ),
            None => {
                self.recognized.insert(listener.into());
            }
        }

        let destination = Destination::of(&service);
        let observed = ObservedIngress {
            hostname: None,
            path: None,
            service,
        };
        let rule = self.rule_for(listener, None, None);
        self.compare_ingress(&observed, None, &destination, &[], (hop, listener, rule));

        Some(listener)
    }

    /// Finds the port at the same address, or else one of which the address isn't known on either side.
    fn find_listener(
        &self,
        forward: &ObservedForward,
        ip: Option<&Ip>,
        hop: &Hop,
        matched: &HashSet<u64>,
    ) -> Option<&'a HopListener> {
        let ip_id = ip.map(|ip| ip.id);
        let mut listeners = self.graph.listeners.iter().filter(|listener| {
            listener.hop_id == hop.id
                && is_in_use(listener.lifecycle)
                && !matched.contains(&listener.id)
                && listener.port == forward.port
                // Someone who recorded it by hand may have written what the port is for, such as `https`...
                && listener.protocol.eq_ignore_ascii_case("udp") == forward.is_udp()
        });

        listeners
            .clone()
            .find(|listener| listener.ip_id == ip_id)
            .or_else(|| listeners.find(|listener| listener.ip_id.is_none() || ip_id.is_none()))
    }
}
