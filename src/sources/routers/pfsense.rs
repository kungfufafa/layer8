use laravel::task;
use serde::Deserialize;

use super::{
    Addresses, Aliases, Fields, ObservedFirewallRule, ObservedGateway, Rule, filled_in, place_of, ports_of, text_of,
};
use crate::sources::own_server::OwnServer;
use crate::sources::{Access, Observation, ObserveError};

/// Every answer is wrapped in this.
#[derive(Deserialize)]
struct Answer<T> {
    data: T,
}

#[derive(Deserialize)]
struct PortForward {
    interface: String,
    protocol: Option<String>,
    destination: Option<String>,
    destination_port: Option<String>,
    target: String,
    local_port: Option<String>,
    #[serde(default)]
    disabled: bool,
    #[serde(default)]
    nordr: bool,
    descr: Option<String>,
}

#[derive(Deserialize)]
struct Interface {
    name: Option<String>,
    ipaddr: Option<String>,
}

#[derive(Deserialize)]
struct Alias {
    name: String,
    #[serde(default)]
    address: Vec<String>,
}

#[derive(Deserialize)]
struct Hostname {
    hostname: String,
    domain: Option<String>,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let router = OwnServer::reading(access, |api| api.header("x-api-key", access.token.clone()));

    // Nothing else is asked before the router turned out to be trusted...
    let rules: Answer<Vec<PortForward>> = router.get("/api/v2/firewall/nat/port_forwards", &[]).await?;
    let (interfaces, hostname): (Answer<Vec<Interface>>, Answer<Hostname>) = task::try_join!(
        router.get("/api/v2/status/interfaces", &[]),
        router.get("/api/v2/system/hostname", &[]),
    )?;
    let aliases: Vec<Alias> = router
        .get("/api/v2/firewall/aliases", &[])
        .await
        .map(|answer: Answer<Vec<Alias>>| answer.data)
        .unwrap_or_default();
    let filter: Option<Answer<Vec<Fields>>> = router.get("/api/v2/firewall/rules", &[]).await.ok();

    let own = interfaces
        .data
        .into_iter()
        .filter_map(|interface| Some((interface.name?, interface.ipaddr.filter(|address| !address.is_empty())?)))
        .collect();
    let addresses = Addresses::new(own, None, access).await;
    let aliases: Aliases = aliases.into_iter().map(|alias| (alias.name, alias.address)).collect();
    let name = [Some(hostname.data.hostname), hostname.data.domain];
    let name: Vec<String> = name.into_iter().flatten().filter(|part| !part.is_empty()).collect();

    let filled = |text: Option<String>| filled_in(&text.unwrap_or_default(), &aliases);
    let rules: Vec<ReadRule> = rules
        .data
        .into_iter()
        .filter(|rule| !rule.disabled && !rule.nordr)
        .map(|rule| ReadRule {
            interface: rule.interface,
            protocol: rule.protocol.unwrap_or_default(),
            destination: filled(rule.destination),
            ports: filled(rule.destination_port),
            target: filled(Some(rule.target)),
            target_port: filled(rule.local_port),
            note: rule.descr.unwrap_or_default(),
        })
        .collect();
    let rules = rules.iter().map(|rule| rule.read(&addresses));
    let outside = addresses.outside(|interface| interface == "wan");
    let firewall = filter.map(|answer| {
        let rules = answer.data.iter();

        rules
            .filter_map(|rule| firewall_rule(rule, &addresses, &aliases, &outside))
            .collect()
    });

    Ok(Observation {
        gateway: Some(ObservedGateway {
            firewall,
            ..ObservedGateway::new(&name.join("."), &addresses, rules)
        }),
        ..Observation::default()
    })
}

/// Reads a rule of an interface that faces the internet, and leaves out the others. Floating rules are
/// checked before the others in an order of their own.
fn firewall_rule(
    rule: &Fields,
    addresses: &Addresses,
    aliases: &Aliases,
    outside: &[&str],
) -> Option<ObservedFirewallRule> {
    let text = |key: &str| text_of(rule, key);
    let allows = match text("type").as_str() {
        "pass" => true,
        "block" | "reject" => false,
        _ => return None,
    };
    let interfaces = text("interface");
    let is_outside = interfaces.split(',').any(|interface| outside.contains(&interface));

    if text("disabled") == "true" || text("floating") == "true" || text("ipprotocol") == "inet6" || !is_outside {
        return None;
    }

    let destination = text("destination");
    // Such as `(self)`, or `wan:ip` for the address of an interface...
    let is_for_router = destination == "(self)"
        || destination
            .strip_suffix(":ip")
            .is_some_and(|named| addresses.own.iter().any(|(interface, _)| interface == named));
    let mut conditions: Vec<String> = ["source_port", "sched", "tcp_flags_set"]
        .into_iter()
        .filter(|key| !text(key).is_empty())
        .map(|key| format!("{key}={}", text(key)))
        .collect();
    let icmp_types = text("icmptype");
    if !["", "any"].contains(&icmp_types.as_str()) {
        conditions.push(format!("icmptype={icmp_types}"));
    }

    Some(ObservedFirewallRule {
        reference: Some(text("tracker")).filter(|tracker| !tracker.is_empty())?,
        allows,
        protocol: Some(text("protocol"))
            .filter(|protocol| protocol != "any")
            .unwrap_or_default(),
        ports: ports_of(&text("destination_port"), aliases),
        source: place_of(&text("source"), aliases),
        destination: if is_for_router {
            String::new()
        } else {
            place_of(&destination, aliases)
        },
        is_for_router,
        conditions,
        note: text("descr"),
    })
}

/// A rule after every alias in it was filled in.
struct ReadRule {
    interface: String,
    protocol: String,
    destination: String,
    ports: String,
    target: String,
    target_port: String,
    note: String,
}

impl ReadRule {
    fn read(&self, addresses: &Addresses) -> Rule<'_> {
        // Such as `wan:ip` for the address of an interface...
        let named = self.destination.strip_suffix(":ip");
        let is_from = |interface: &str| interface == self.interface && named.is_none_or(|named| named == interface);
        let is_address = self
            .destination
            .starts_with(|letter: char| letter.is_ascii_digit() || letter == '!');

        Rule {
            addresses: addresses.applying(is_from, is_address.then_some(&self.destination)),
            protocol: &self.protocol,
            ports: &self.ports,
            target: &self.target,
            target_ports: &self.target_port,
            is_shifted: true,
            note: &self.note,
        }
    }
}
