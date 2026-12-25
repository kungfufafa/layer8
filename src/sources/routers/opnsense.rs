use laravel::task;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use super::{
    Addresses, Aliases, Fields, ObservedFirewallRule, ObservedGateway, Rule, filled_in, place_of, ports_of, text_of,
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

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let [key, secret] = access.parts()?;
    let router = OwnServer::reading(access, |api| api.basic_auth(key, secret));
    let everything = [(EVERYTHING.0, EVERYTHING.1.to_owned())];

    // Nothing else is asked before the router turned out to be trusted...
    let rules: Rows<DestinationRule> = router.get("/api/firewall/d_nat/search_rule", &everything).await?;
    let (interfaces, system): (Rows<Interface>, System) = task::try_join!(
        router.get("/api/interfaces/overview/interfaces_info", &everything),
        router.get("/api/diagnostics/system/system_information", &[]),
    )?;
    let aliases: Vec<Alias> = router
        .get("/api/firewall/alias/search_item", &everything)
        .await
        .map(|answer: Rows<Alias>| answer.rows)
        .unwrap_or_default();
    let filter: Option<Rows<Fields>> = router.get("/api/firewall/filter/search_rule", &everything).await.ok();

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

    let rules: Vec<DestinationRule> = rules
        .rows
        .into_iter()
        .filter(|rule| rule.disabled != "1" && rule.nordr != "1")
        .map(|rule| DestinationRule {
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
    // Before the rules of the pages for the interfaces were listed here too, along with automatic ones, only
    // the ones made for the API were, so the others aren't known...
    let filter = filter.filter(|answer| {
        let is_complete = |row: &Fields| row.contains_key("is_automatic") || row.contains_key("legacy");

        answer.rows.iter().any(is_complete)
    });
    let firewall = filter.map(|answer| {
        let rules = answer.rows.iter();

        rules
            .filter_map(|rule| firewall_rule(rule, &addresses, &aliases, &outside))
            .collect()
    });

    Ok(Observation {
        gateway: Some(ObservedGateway {
            firewall,
            ..ObservedGateway::new(&system.name, &addresses, rules)
        }),
        ..Observation::default()
    })
}

/// Reads a rule of an interface that faces the internet, and leaves out the others. Automatic rules come
/// from settings elsewhere, and floating ones are checked before the others in an order of their own.
fn firewall_rule(
    rule: &Fields,
    addresses: &Addresses,
    aliases: &Aliases,
    outside: &[&str],
) -> Option<ObservedFirewallRule> {
    let text = |key: &str| text_of(rule, key);
    let interface = text("interface");
    let is_floating = interface.is_empty() || interface.contains(',') || text("interfacenot") == "1";
    let is_automatic = ["true", "1"].contains(&text("is_automatic").as_str());
    let allows = match text("action").as_str() {
        "pass" => true,
        "block" | "reject" => false,
        // Such as `match`, which only marks the requests...
        _ => return None,
    };

    if text("enabled") != "1"
        || is_automatic
        || is_floating
        || text("direction") == "out"
        || text("ipprotocol") == "inet6"
        || !outside.contains(&interface.as_str())
    {
        return None;
    }

    let inverted = |place: String, is_not: &str| match is_not {
        "1" if !place.is_empty() && !place.starts_with('!') => format!("!{place}"),
        _ => place,
    };
    let destination = text("destination_net");
    // Such as `(self)`, or `wanip` for the address of an interface...
    let is_for_router = destination == "(self)"
        || addresses
            .own
            .iter()
            .any(|(interface, _)| destination == format!("{interface}ip"));
    let mut conditions: Vec<String> = ["source_port", "sched", "tagged"]
        .into_iter()
        .filter(|key| !text(key).is_empty())
        .map(|key| format!("{key}={}", text(key)))
        .collect();
    // Without it, a later rule that matches decides instead...
    if text("quick") == "0" {
        conditions.push("quick=0".to_owned());
    }

    Some(ObservedFirewallRule {
        reference: Some(text("uuid")).filter(|uuid| !uuid.is_empty())?,
        allows,
        protocol: Some(text("protocol").to_lowercase())
            .filter(|protocol| protocol != "any")
            .unwrap_or_default(),
        ports: ports_of(&text("destination_port"), aliases),
        source: inverted(place_of(&text("source_net"), aliases), &text("source_not")),
        destination: if is_for_router {
            String::new()
        } else {
            inverted(place_of(&destination, aliases), &text("destination_not"))
        },
        is_for_router,
        conditions,
        note: text("description"),
    })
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
