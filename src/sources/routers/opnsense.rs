use std::collections::HashSet;

use laravel::http::client::Error;
use laravel::task;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use super::{
    Addresses, Aliases, Fields, IpFamily, ObservedFirewallRule, ObservedGateway, Rule, filled_in, place_of, ports_of,
    text_of,
};
use crate::sources::own_server::OwnServer;
use crate::sources::server::without_prefix;
use crate::sources::{Access, Observation, ObserveError};

/// Asks for a whole list at once.
const EVERYTHING: (&str, &str) = ("rowCount", "-1");

#[derive(Deserialize)]
struct Rows<T> {
    #[serde(default = "Vec::new")]
    rows: Vec<T>,
}

/// A rule for incoming requests, in which `1` stands for yes.
#[derive(Default, Deserialize)]
#[serde(default)]
struct DestinationRule {
    disabled: String,
    nordr: String,
    interface: String,
    protocol: String,
    #[serde(rename = "source.network")]
    source: String,
    #[serde(rename = "source.not")]
    is_other_source: String,
    #[serde(rename = "destination.network")]
    destination: String,
    #[serde(rename = "destination.not")]
    is_other_destination: String,
    #[serde(rename = "destination.port", deserialize_with = "port")]
    ports: String,
    target: String,
    #[serde(rename = "local-port", deserialize_with = "port")]
    target_port: String,
    descr: String,
}

#[derive(Deserialize)]
struct Interface {
    #[serde(default)]
    identifier: String,
    #[serde(default)]
    ipv4: Vec<InterfaceAddress>,
}

#[derive(Deserialize)]
struct InterfaceAddress {
    ipaddr: String,
}

#[derive(Deserialize)]
struct Alias {
    name: String,
    #[serde(default)]
    content: String,
}

#[derive(Deserialize)]
struct System {
    #[serde(default)]
    name: String,
}

/// Where the requests of a rule come from or go to.
struct End {
    place: String,
    ports: String,
    /// Whether it's about every place but this one.
    is_other: bool,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let [key, secret] = access.parts()?;
    let router = OwnServer::reading(access, |api| api.basic_auth(key, secret));
    let everything = [(EVERYTHING.0, EVERYTHING.1.to_owned())];

    // Nothing else is asked before the router turned out to be trusted. Before 26.1, it can't tell which ports
    // it passes on...
    let rules: Result<Rows<DestinationRule>, _> = router.get("/api/firewall/d_nat/search_rule", &everything).await;
    let forwarding = match rules {
        Ok(answer) => Some(answer.rows),
        Err(ObserveError::Request(Error::Status(response))) if response.status() == 404 => None,
        Err(error) => return Err(error),
    };
    let (interfaces, system): (Rows<Interface>, System) = task::try_join!(
        router.get("/api/interfaces/overview/interfaces_info", &everything),
        router.get("/api/diagnostics/system/system_information", &[]),
    )?;
    let aliases: Vec<Alias> = router
        .get("/api/firewall/alias/search_item", &everything)
        .await
        .map(|answer: Rows<Alias>| answer.rows)
        .unwrap_or_default();

    let own = interfaces
        .rows
        .iter()
        .flat_map(|interface| {
            let addresses = interface.ipv4.iter();

            addresses.map(|address| (interface.identifier.clone(), without_prefix(&address.ipaddr)))
        })
        .collect();
    let addresses = Addresses::new(own, None, access).await;
    let aliases: Aliases = aliases
        .into_iter()
        .map(|alias| {
            let content = alias.content.split([',', '\n']).map(str::trim);

            (
                alias.name,
                content.filter(|part| !part.is_empty()).map(str::to_owned).collect(),
            )
        })
        .collect();

    let is_older = forwarding.is_none();
    let rules: Vec<DestinationRule> = forwarding
        .into_iter()
        .flatten()
        .filter(|rule| rule.disabled != "1" && rule.nordr != "1")
        .map(|rule| DestinationRule {
            source: other_than(place_of(&rule.source, &aliases), rule.is_other_source == "1"),
            destination: filled_in(&rule.destination, &aliases),
            ports: filled_in(&rule.ports, &aliases),
            target: filled_in(&rule.target, &aliases),
            target_port: filled_in(&rule.target_port, &aliases),
            protocol: rule.protocol.to_lowercase(),
            ..rule
        })
        .collect();
    let rules = rules.iter().map(|rule| rule.read(&addresses));
    let outside = addresses.outside(|interface| interface == "wan");
    let firewall = filter_at(&router, &outside, is_older).await.map(|filter| {
        let rules = filter.iter();

        rules
            .filter_map(|rule| firewall_rule(rule, &addresses, &aliases))
            .collect()
    });

    Ok(Observation {
        gateway: Some(ObservedGateway {
            hides_forwards: is_older,
            firewall,
            ..ObservedGateway::new(&system.name, &addresses, rules)
        }),
        ..Observation::default()
    })
}

/// The rules for what goes through these interfaces, in the order that they're checked, or `None` when the
/// router doesn't show all of them. It knows itself which floating rules and groups they're in, while the
/// names that it answers for them are made for people.
async fn filter_at(router: &OwnServer, interfaces: &[&str], is_older: bool) -> Option<Vec<Fields>> {
    let mut rules: Vec<Fields> = Vec::new();

    for interface in interfaces {
        let query = [
            (EVERYTHING.0, EVERYTHING.1.to_owned()),
            ("show_all", "1".to_owned()),
            ("interface", (*interface).to_owned()),
        ];
        let answer: Rows<Fields> = router.get("/api/firewall/filter/search_rule", &query).await.ok()?;
        rules.extend(answer.rows);
    }

    // Before 25.1, only the rules that were made for the API are listed here, so the others aren't known.
    // Otherwise there are always some that the router added by itself...
    if !rules.iter().any(|rule| rule.contains_key("legacy")) {
        return None;
    }

    // Before 26.1, a rule for every interface but this one was in the answer too, and one with a schedule only
    // during its hours, so it would keep coming and going...
    rules.retain(|rule| !is_older || !is_yes(&text_of(rule, "interfacenot")) && text_of(rule, "sched").is_empty());
    rules.sort_by_key(|rule| text_of(rule, "sort_order"));
    let mut seen = HashSet::new();
    rules.retain(|rule| seen.insert(id_of(rule)));

    Some(rules)
}

/// Reads a rule for new requests, and leaves out the ones that come from settings elsewhere.
fn firewall_rule(rule: &Fields, addresses: &Addresses, aliases: &Aliases) -> Option<ObservedFirewallRule> {
    let text = |key: &str| text_of(rule, key);
    // Only a rule that a person saved says when that was...
    let is_automatic = is_yes(&text("legacy")) && text("updated").is_empty();
    // Older versions write some words the way that their page shows them, such as `Pass`...
    let allows = match text("action").to_lowercase().as_str() {
        "pass" => true,
        "block" | "reject" => false,
        // Such as `match`, which only marks the requests...
        _ => return None,
    };

    if text("enabled") != "1" || is_automatic || text("direction").eq_ignore_ascii_case("out") {
        return None;
    }

    let (source, destination) = (End::of(rule, "source"), End::of(rule, "destination"));
    // Such as `(self)`, or `wanip` for the address of an interface...
    let is_for_router = destination.place == "(self)"
        || addresses
            .own
            .iter()
            .any(|(interface, _)| destination.place == format!("{interface}ip"));
    let checked = ["sched", "tagged", "icmptype", "icmp6type"].map(|key| (key, text(key)));
    let conditions = [("source_port", source.ports.clone())].into_iter().chain(checked);

    Some(ObservedFirewallRule {
        reference: Some(id_of(rule)).filter(|id| !id.is_empty())?,
        allows,
        family: IpFamily::of(&text("ipprotocol")),
        // Only a floating rule leaves this out when a later one can still decide...
        yields: match text("quick").as_str() {
            "" => is_yes(&text("floating")),
            quick => !is_yes(quick),
        },
        protocol: Some(text("protocol").to_lowercase())
            .filter(|protocol| protocol != "any")
            .unwrap_or_default(),
        ports: ports_of(&destination.ports, aliases),
        source: source.read(aliases),
        destination: if is_for_router {
            String::new()
        } else {
            destination.read(aliases)
        },
        is_for_router,
        conditions: conditions
            .filter(|(_, value)| !value.is_empty())
            .map(|(key, value)| format!("{key}={value}"))
            .collect(),
        note: text("description"),
    })
}

/// What stays the same when someone changes a rule. The ID of a rule on the older pages doesn't, because it's
/// made out of what the rule says, but the moment that it was made does.
fn id_of(rule: &Fields) -> String {
    let made = rule.get("created").and_then(Value::as_object);

    match made.map(|made| text_of(made, "time")) {
        Some(time) if !time.is_empty() => format!("created:{time}"),
        _ => text_of(rule, "uuid"),
    }
}

fn is_yes(text: &str) -> bool {
    ["1", "true", "yes"].contains(&text)
}

impl End {
    fn of(rule: &Fields, end: &str) -> Self {
        // Before 25.7, a rule can still have this the way that the settings do...
        if let Some(end) = rule.get(end).and_then(Value::as_object) {
            return Self {
                place: [text_of(end, "network"), text_of(end, "address")].concat(),
                ports: text_of(end, "port"),
                is_other: is_yes(&text_of(end, "not")),
            };
        }

        Self {
            place: text_of(rule, &format!("{end}_net")),
            ports: text_of(rule, &format!("{end}_port")),
            is_other: is_yes(&text_of(rule, &format!("{end}_not"))),
        }
    }

    fn read(&self, aliases: &Aliases) -> String {
        other_than(place_of(&self.place, aliases), self.is_other)
    }
}

/// Writes a place as `!…` when a rule is about every place but this one.
fn other_than(place: String, is_other: bool) -> String {
    if is_other && !place.is_empty() && !place.starts_with('!') {
        format!("!{place}")
    } else {
        place
    }
}

impl DestinationRule {
    fn read(&self, addresses: &Addresses) -> Rule<'_> {
        // Such as `wanip` for the address of an interface, or `lan` for the network that it's in...
        let named = addresses.own.iter().map(|(interface, _)| interface).find(|interface| {
            let rest = self.destination.strip_prefix(interface.as_str());

            matches!(rest, Some("" | "ip"))
        });
        let is_from = |interface: &str| {
            let is_named = self.interface.is_empty() || self.interface.split(',').any(|name| name == interface);

            is_named && named.is_none_or(|named| named == interface)
        };
        let is_address = self.destination.starts_with(|letter: char| letter.is_ascii_digit());
        let is_there = is_address && self.is_other_destination != "1";

        Rule {
            addresses: addresses.applying(is_from, is_there.then_some(&self.destination)),
            protocol: &self.protocol,
            source: self.source.clone(),
            ports: &self.ports,
            target: &self.target,
            target_ports: &self.target_port,
            is_shifted: true,
            note: &self.descr,
        }
    }
}

/// Reads a port that can also be a number, in the rules that OPNsense adds by itself.
fn port<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::String(port) => port,
        Value::Number(port) => port.to_string(),
        _ => String::new(),
    })
}
