use std::collections::HashMap;

use laravel::http::client::Error;
use laravel::task;
use serde::Deserialize;

use super::{
    Addresses, Aliases, Fields, IpFamily, ObservedFirewallRule, ObservedGateway, Rule, filled_in, place_of, ports_of,
    text_of,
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
    source: Option<String>,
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
    /// What someone called it, in capitals.
    descr: Option<String>,
    /// The device that it's on.
    hwif: Option<String>,
    ipaddr: Option<String>,
}

/// Several interfaces that a rule can be about at once.
#[derive(Deserialize)]
struct Group {
    ifname: String,
    members: Vec<String>,
}

struct Names {
    /// The interfaces by everything that a rule can call them. It's a setting which of these that is, and
    /// unless someone changed it, it's the description.
    interfaces: HashMap<String, String>,
    /// The interfaces in every group.
    groups: HashMap<String, Vec<String>>,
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
    // A key that may not see the groups still tells about everything else...
    let groups: Result<Answer<Vec<Group>>, _> = router.get("/api/v2/interface/groups", &[]).await;
    let groups = match groups {
        Ok(answer) => answer.data,
        Err(ObserveError::Request(Error::Status(response))) if response.status() == 403 || response.status() == 404 => {
            Vec::new()
        }
        Err(error) => return Err(error),
    };
    let aliases: Vec<Alias> = router
        .get("/api/v2/firewall/aliases", &[])
        .await
        .map(|answer: Answer<Vec<Alias>>| answer.data)
        .unwrap_or_default();
    let filter: Option<Answer<Vec<Fields>>> = router.get("/api/v2/firewall/rules", &[]).await.ok();

    let names = Names::new(&interfaces.data, groups);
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
            interfaces: names.interfaces(&rule.interface).map(str::to_owned).collect(),
            protocol: rule.protocol.unwrap_or_default(),
            source: place_of(&rule.source.unwrap_or_default(), &aliases),
            destination: names.destination(&filled(rule.destination)),
            ports: filled(rule.destination_port),
            target: filled(Some(rule.target)),
            target_port: filled(rule.local_port),
            note: rule.descr.unwrap_or_default(),
        })
        .collect();
    let rules = rules.iter().map(|rule| rule.read(&addresses));
    let outside = addresses.outside(|interface| interface == "wan");
    let firewall = filter.map(|answer| {
        let mut rules = answer.data;
        // Floating rules are checked first, and then the ones of groups, wherever they are in the list...
        rules.sort_by_key(|rule| match names.groups.get(&text_of(rule, "interface")) {
            _ if is_floating(rule) => 0,
            Some(_) => 1,
            None => 2,
        });

        rules
            .iter()
            .filter_map(|rule| firewall_rule(rule, &names, &addresses, &aliases, &outside))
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

fn is_floating(rule: &Fields) -> bool {
    text_of(rule, "floating") == "true"
}

/// Reads a rule for requests that come in at an interface that faces the internet, and leaves out the others.
fn firewall_rule(
    rule: &Fields,
    names: &Names,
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
    let is_outside = interfaces
        .split(',')
        .any(|called| called == "any" || names.interfaces(called).any(|interface| outside.contains(&interface)));
    let is_floating = is_floating(rule);

    if text("disabled") == "true" || !is_outside || is_floating && text("direction") == "out" {
        return None;
    }

    let destination = names.destination(&text("destination"));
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
        family: IpFamily::of(&text("ipprotocol")),
        yields: is_floating && text("quick") != "true",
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

impl Names {
    fn new(interfaces: &[Interface], groups: Vec<Group>) -> Self {
        let mut names = Self {
            interfaces: HashMap::new(),
            groups: HashMap::new(),
        };

        for interface in interfaces {
            let Some(name) = &interface.name else {
                continue;
            };
            let called = [&interface.name, &interface.descr, &interface.hwif];

            for called in called.into_iter().flatten() {
                names.interfaces.entry(called.clone()).or_insert_with(|| name.clone());
            }
        }
        for group in groups {
            let members = group.members.iter().map(|called| names.interface(called).to_owned());
            let members = members.collect();
            names.groups.insert(group.ifname, members);
        }

        names
    }

    fn interface<'a>(&'a self, called: &'a str) -> &'a str {
        let named = self.interfaces.get(called);

        named
            .or_else(|| self.interfaces.get(&called.to_ascii_uppercase()))
            .map_or(called, String::as_str)
    }

    /// Every interface that a rule is about when it has this one, which can also be a group.
    fn interfaces<'a>(&'a self, called: &'a str) -> impl Iterator<Item = &'a str> {
        let members = self.groups.get(called);
        let only = members.is_none().then(|| self.interface(called));

        members.into_iter().flatten().map(String::as_str).chain(only)
    }

    /// Where requests go, which can be the address of an interface, such as `WAN:ip`.
    fn destination(&self, written: &str) -> String {
        match written.strip_suffix(":ip") {
            Some(called) => format!("{}:ip", self.interface(called)),
            None => written.to_owned(),
        }
    }
}

/// A rule after every alias in it was filled in.
struct ReadRule {
    interfaces: Vec<String>,
    protocol: String,
    source: String,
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
        let is_from = |interface: &str| {
            self.interfaces.iter().any(|from| from == interface) && named.is_none_or(|named| named == interface)
        };
        let is_address = self
            .destination
            .starts_with(|letter: char| letter.is_ascii_digit() || letter == '!');

        Rule {
            addresses: addresses.applying(is_from, is_address.then_some(&self.destination)),
            protocol: &self.protocol,
            source: self.source.clone(),
            ports: &self.ports,
            target: &self.target,
            target_ports: &self.target_port,
            is_shifted: true,
            note: &self.note,
        }
    }
}
