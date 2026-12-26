use std::collections::HashMap;

use laravel::task;
use serde::Deserialize;
use serde_json::Value;

use super::{
    Addresses, Aliases, Fields, IpFamily, ObservedFirewallRule, ObservedGateway, Rule, is_limited, place_of, ports_of,
    text_of,
};
use crate::sources::own_server::OwnServer;
use crate::sources::server::without_prefix;
use crate::sources::{Access, Observation, ObserveError};

/// The interfaces in every list of them.
type Lists<'a> = HashMap<&'a str, Vec<&'a str>>;

/// What a rule of the filter holds besides what it checks.
const NOT_CHECKED: [&str; 13] = [
    ".id",
    ".nextid",
    "comment",
    "disabled",
    "dynamic",
    "invalid",
    "bytes",
    "packets",
    "log",
    "log-prefix",
    "reject-with",
    "jump-target",
    "place-before",
];

/// What else a rule can ask of requests, which only some from the internet have, such as those of a VPN.
const MARKS: [&str; 5] = [
    "ipsec-policy",
    "connection-mark",
    "packet-mark",
    "routing-mark",
    "src-mac-address",
];

/// A rule of the firewall. RouterOS writes everything as text, and leaves out what isn't filled in.
#[derive(Default, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
struct NatRule {
    chain: String,
    action: String,
    protocol: String,
    src_address: String,
    src_address_list: String,
    dst_address: Option<String>,
    dst_address_list: Option<String>,
    dst_address_type: Option<String>,
    dst_port: String,
    to_addresses: String,
    to_ports: String,
    in_interface: Option<String>,
    in_interface_list: Option<String>,
    disabled: String,
    invalid: String,
    comment: String,
    #[serde(flatten)]
    others: Fields,
}

#[derive(Deserialize)]
struct Address {
    address: String,
    interface: String,
    #[serde(default)]
    disabled: String,
}

#[derive(Deserialize)]
struct Member {
    interface: String,
    list: String,
}

#[derive(Deserialize)]
struct Identity {
    name: String,
}

#[derive(Default, Deserialize)]
struct Cloud {
    #[serde(rename = "public-address")]
    public_address: Option<String>,
}

pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let [user, password] = access.parts()?;
    let router = OwnServer::reading(access, |api| api.basic_auth(user, password));

    // Nothing else is asked before the router turned out to be trusted...
    let identity: Identity = router.get("/rest/system/identity", &[]).await?;
    let (rules, addresses): (Vec<NatRule>, Vec<Address>) = task::try_join!(
        router.get("/rest/ip/firewall/nat", &[]),
        router.get("/rest/ip/address", &[]),
    )?;
    let members: Vec<Member> = router.get("/rest/interface/list/member", &[]).await.unwrap_or_default();
    let cloud: Cloud = router.get("/rest/ip/cloud", &[]).await.unwrap_or_default();
    let filters: Option<(Vec<Fields>, Vec<Fields>)> = task::try_join!(
        router.get("/rest/ip/firewall/filter", &[]),
        router.get("/rest/ipv6/firewall/filter", &[]),
    )
    .ok();

    let own = addresses
        .into_iter()
        .filter(|address| address.disabled != "true")
        .map(|address| (address.interface, without_prefix(&address.address)))
        .collect();
    let addresses = Addresses::new(own, cloud.public_address, access).await;
    let mut lists: Lists = HashMap::new();
    for member in &members {
        lists.entry(&member.list).or_default().push(&member.interface);
    }

    let rules = rules
        .iter()
        .filter(|rule| rule.is_used())
        .map(|rule| rule.read(&addresses, &lists));
    let outside = addresses.outside(|interface| lists.get("WAN").is_some_and(|wan| wan.contains(&interface)));
    let firewall = filters.map(|(ipv4, ipv6)| {
        let read = |family, rules: &[Fields]| -> Vec<ObservedFirewallRule> {
            let rules = rules.iter();

            rules
                .filter_map(|rule| firewall_rule(rule, family, &addresses, &lists, &outside))
                .collect()
        };

        [read(IpFamily::Ipv4, &ipv4), read(IpFamily::Ipv6, &ipv6)].concat()
    });

    Ok(Observation {
        gateway: Some(ObservedGateway {
            firewall,
            ..ObservedGateway::new(&identity.name, &addresses, rules)
        }),
        ..Observation::default()
    })
}

/// Reads a rule that decides about new requests from the internet, and leaves out the others.
fn firewall_rule(
    rule: &Fields,
    family: IpFamily,
    addresses: &Addresses,
    lists: &Lists,
    outside: &[&str],
) -> Option<ObservedFirewallRule> {
    let text = |key: &str| text_of(rule, key);
    let is_for_router = match text("chain").as_str() {
        "input" => true,
        "forward" => false,
        // A chain of its own is only checked when another rule jumps there...
        _ => return None,
    };
    let allows = match text("action").as_str() {
        "accept" => true,
        "drop" | "reject" | "tarpit" => false,
        // Such as `jump` or `log`, after which the next rules still decide...
        _ => return None,
    };
    // Dynamic rules are added by the router's own services, not by people...
    let is_off = ["disabled", "invalid", "dynamic"].iter().any(|key| text(key) == "true");
    let is_partial = ["src-address-list", "dst-address-list", "protocol"]
        .iter()
        .any(|key| !text(key).is_empty());
    // The default configuration has rules for answers, broken packets, and lists of bad addresses, of which
    // only the ones that block the rest say something about what gets in...
    let is_default = text("comment").starts_with("defconf:") && (allows || is_partial);

    let states = text("connection-state");
    // These are only about connections that are already there, such as `established,related`...
    let is_for_new = states.is_empty() || states.starts_with('!') || states.split(',').any(|state| state == "new");
    let choice = |key: &str| rule.get(key).and_then(Value::as_str);
    let is_from = chooses(choice("in-interface"), choice("in-interface-list"), addresses, lists);
    let is_to = chooses(choice("out-interface"), choice("out-interface-list"), addresses, lists);
    let has_out = choice("out-interface").is_some() || choice("out-interface-list").is_some();
    let is_going_out = has_out
        && outside.iter().any(|interface| is_to(interface))
        && !addresses
            .own
            .iter()
            .any(|(interface, _)| !outside.contains(&interface.as_str()) && is_to(interface));

    if is_off || is_default || !is_for_new || is_going_out || !outside.iter().any(|interface| is_from(interface)) {
        return None;
    }

    let mut conditions = Vec::new();
    // Layer8 doesn't read what is in a list of addresses, so its name stands for it, as long as nothing
    // else is said about the address...
    let mut place = |address_key: &str, list_key: &str| {
        let (address, list) = (text(address_key), text(list_key));
        if address.is_empty() {
            return place_of(&list, &Aliases::new());
        }
        if !list.is_empty() {
            conditions.push(format!("{list_key}={list}"));
        }

        place_of(&address, &Aliases::new())
    };
    let source = place("src-address", "src-address-list");
    let destination = place("dst-address", "dst-address-list");
    let handled = [
        "chain",
        "action",
        "protocol",
        "dst-port",
        "src-address",
        "src-address-list",
        "dst-address",
        "dst-address-list",
        "in-interface",
        "in-interface-list",
    ];
    conditions.extend(
        rule.keys()
            .filter(|key| !handled.contains(&key.as_str()) && !NOT_CHECKED.contains(&key.as_str()))
            .filter(|key| !(key.as_str() == "connection-state" && states == "new"))
            .map(|key| format!("{key}={}", text(key))),
    );

    let id = Some(text(".id")).filter(|id| !id.is_empty())?;

    Some(ObservedFirewallRule {
        // Each list counts its own rules...
        reference: match family {
            IpFamily::Ipv4 => id,
            IpFamily::Ipv6 => format!("ipv6:{id}"),
        },
        allows,
        family: Some(family),
        yields: false,
        protocol: text("protocol"),
        ports: ports_of(&text("dst-port"), &Aliases::new()),
        source,
        destination: if is_for_router { String::new() } else { destination },
        is_for_router,
        conditions,
        note: text("comment"),
    })
}

/// Whether requests through an interface are chosen by its name or by a list that it's in, such as `ether1`
/// or `!LAN`.
fn chooses<'a>(
    name: Option<&'a str>,
    list: Option<&'a str>,
    addresses: &'a Addresses,
    lists: &'a Lists,
) -> impl Fn(&str) -> bool + 'a {
    move |interface: &str| {
        let is_named = name.is_none_or(|name| {
            // The address can be on something that this is only a part of...
            let is_known = |name: &str| addresses.own.iter().any(|(own, _)| own == name);

            !is_known(name.trim_start_matches('!')) || is_chosen(name, |name| name == interface)
        });
        let is_listed = list.is_none_or(|list| {
            let is_known = |list: &str| lists.contains_key(list);

            !is_known(list.trim_start_matches('!')) || is_chosen(list, |list| lists[list].contains(&interface))
        });

        is_named && is_listed
    }
}

impl NatRule {
    fn is_used(&self) -> bool {
        matches!(self.action.as_str(), "dst-nat" | "netmap")
            && self.chain != "srcnat"
            && self.disabled != "true"
            && self.invalid != "true"
    }

    fn read(&self, addresses: &Addresses, lists: &Lists) -> Rule<'_> {
        let is_from = chooses(
            self.in_interface.as_deref(),
            self.in_interface_list.as_deref(),
            addresses,
            lists,
        );
        // A list of addresses can hold anything, and mostly holds the public ones...
        let is_vague = self.dst_address_list.is_some() || self.dst_address_type.is_some();
        let destination = self.dst_address.as_deref().filter(|_| !is_vague);
        let marks = MARKS.iter().map(|key| text_of(&self.others, key));
        let sources: Vec<String> = [self.src_address.clone(), self.src_address_list.clone()]
            .into_iter()
            .chain(marks.filter(|mark| !["in,none", "no-mark"].contains(&mark.as_str())))
            .map(|source| place_of(&source, &Aliases::new()))
            .filter(|source| !source.is_empty())
            .collect();
        // All of them have to hold, so one that only lets some in says who it's for...
        let source = sources.iter().find(|source| is_limited(source)).or(sources.first());

        Rule {
            addresses: addresses.applying(is_from, destination.map(|address| address.trim_end_matches("/32"))),
            protocol: &self.protocol,
            source: source.cloned().unwrap_or_default(),
            ports: &self.dst_port,
            target: &self.to_addresses,
            target_ports: &self.to_ports,
            is_shifted: false,
            note: &self.comment,
        }
    }
}

/// Reads a choice such as `ether1`, or `!ether1` for everything else.
fn is_chosen(choice: &str, is_it: impl Fn(&str) -> bool) -> bool {
    match choice.strip_prefix('!') {
        Some(other) => !is_it(other),
        None => is_it(choice),
    }
}
