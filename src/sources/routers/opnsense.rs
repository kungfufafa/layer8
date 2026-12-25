use laravel::task;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use super::{Addresses, Aliases, ObservedGateway, Rule, filled_in};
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

    Ok(Observation {
        gateway: Some(ObservedGateway::new(&system.name, &addresses, rules)),
        ..Observation::default()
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
