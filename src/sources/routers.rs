//! Routers between the internet and a private network, which pass some ports on to a server inside, and
//! let in or block the rest.

pub(super) mod mikrotik;
pub(super) mod opnsense;
pub(super) mod pfsense;

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::{IpAddr, Ipv4Addr};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::sources::own_server::address_of;
use crate::sources::{Access, is_public};

/// The most ports of one rule that are worth listing. Longer ranges are for things like calls, where no
/// port leads to a service of its own.
const MOST_PORTS: usize = 20;

/// The ports that OPNsense and pfSense also know by name.
const PORT_NAMES: [(&str, u16); 11] = [
    ("domain", 53),
    ("ftp", 21),
    ("http", 80),
    ("https", 443),
    ("imap", 143),
    ("imaps", 993),
    ("pop3", 110),
    ("pop3s", 995),
    ("smtp", 25),
    ("ssh", 22),
    ("telnet", 23),
];

/// What a router does with requests from the internet.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObservedGateway {
    pub name: String,
    /// The public addresses that it's reached at.
    pub addresses: Vec<String>,
    pub forwards: Vec<ObservedForward>,
    /// Whether it can't tell which ports it passes on, so that nothing is known about those.
    pub hides_forwards: bool,
    /// How many rules don't lead one port to one server, such as a long range of ports.
    pub left_out: usize,
    /// What its firewall lets in from the internet or blocks, in the order that it checks that, or `None`
    /// when that couldn't be read.
    pub firewall: Option<Vec<ObservedFirewallRule>>,
}

/// A rule of the firewall for requests from the internet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedFirewallRule {
    /// The router's own ID for it, which stays the same when other rules come and go.
    pub reference: String,
    pub allows: bool,
    /// The only kind of address that it's about, or `None` for both.
    #[serde(default)]
    pub family: Option<IpFamily>,
    /// Whether a later rule that matches decides instead.
    #[serde(default)]
    pub yields: bool,
    /// Such as `tcp`, or nothing for every protocol.
    pub protocol: String,
    /// Such as `80,443` or `8000-8010`, or nothing for every port.
    pub ports: String,
    /// Such as `198.51.100.0/24`, or `!10.0.0.0/8` for everywhere else, or nothing for anywhere.
    pub source: String,
    /// Where in the network behind the router the requests go, written like the source.
    pub destination: String,
    /// Whether it's about requests for the router itself, rather than for the network behind it.
    pub is_for_router: bool,
    /// What else it checks, as the router writes it, which isn't put in words.
    pub conditions: Vec<String>,
    pub note: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IpFamily {
    Ipv4,
    Ipv6,
}

/// A port that is passed on to a server in the private network.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ObservedForward {
    /// The public address, or `None` when the router doesn't know what it is.
    pub address: Option<String>,
    /// `tcp` or `udp`, or nothing for all of them.
    pub protocol: String,
    /// `None` for every port.
    pub port: Option<u16>,
    pub target: String,
    pub target_port: Option<u16>,
    /// Who it's passed on for, written like the source of a firewall rule, or nothing for anyone.
    #[serde(default)]
    pub source: String,
    pub note: String,
}

/// The addresses of a router.
struct Addresses {
    /// Every address that it has, after the interface that it's on.
    own: Vec<(String, String)>,
    /// The address that the internet sees when another router is in front of this one.
    outside: Option<String>,
}

/// A rule for incoming requests, the same way for every kind of router.
struct Rule<'a> {
    /// The public addresses that it applies to, or `None` when it's only for the private network.
    addresses: Option<Vec<String>>,
    /// Such as `tcp`, or `tcp/udp`.
    protocol: &'a str,
    /// Who it's for, written like the source of a firewall rule.
    source: String,
    /// Such as `80,443` or `8000-8010`, or nothing for every port.
    ports: &'a str,
    target: &'a str,
    target_ports: &'a str,
    /// Whether the first port of a range goes to the target port, the second one to the port after it, and
    /// so on.
    is_shifted: bool,
    note: &'a str,
}

/// What a router calls lists of addresses or ports.
type Aliases = HashMap<String, Vec<String>>;

/// A rule of a firewall as the router answers it. Any property can be one more thing that the rule checks.
type Fields = Map<String, Value>;

impl IpFamily {
    /// Reads the one that OPNsense and pfSense write, which is something else for both of them.
    fn of(written: &str) -> Option<Self> {
        match written.to_lowercase().as_str() {
            "inet" | "ipv4" => Some(Self::Ipv4),
            "inet6" | "ipv6" => Some(Self::Ipv6),
            _ => None,
        }
    }
}

impl ObservedForward {
    /// Whether this is only for what doesn't need a connection, which websites do.
    pub fn is_udp(&self) -> bool {
        self.protocol == "udp"
    }

    /// Where the requests go, written like a tunnel does.
    pub fn service(&self) -> String {
        let scheme = if self.is_udp() { "udp" } else { "tcp" };

        match self.target_port {
            Some(port) => format!("{scheme}://{}:{port}", self.target),
            None => format!("{scheme}://{}", self.target),
        }
    }

    pub fn label(&self) -> String {
        let address = self.address.as_deref().unwrap_or("*");
        let port = self.port.map_or("*".to_owned(), |port| port.to_string());

        match self.protocol.as_str() {
            "" | "tcp" => format!("{address}:{port}"),
            protocol => format!("{address}:{port}/{protocol}"),
        }
    }
}

impl ObservedGateway {
    fn new<'a>(name: &str, addresses: &Addresses, rules: impl IntoIterator<Item = Rule<'a>>) -> Self {
        let mut gateway = Self {
            name: name.trim().to_lowercase(),
            ..Self::default()
        };
        let mut seen = BTreeMap::new();

        for rule in rules {
            let Some(public) = &rule.addresses else {
                continue;
            };
            let Some(forwards) = rule.forwards(public) else {
                gateway.left_out += 1;
                continue;
            };

            for forward in forwards {
                match seen.entry((forward.address.clone(), forward.is_udp(), forward.port)) {
                    Entry::Vacant(entry) => {
                        entry.insert(gateway.forwards.len());
                        gateway.forwards.push(forward);
                    }
                    // The first rule for a port wins, and a later one still passes on what the first one leaves out...
                    Entry::Occupied(entry) => {
                        let first = &mut gateway.forwards[*entry.get()];

                        if first.service() == forward.service() && !is_limited(&forward.source) {
                            first.source.clear();
                        }
                    }
                }
            }
        }

        let used = gateway.forwards.iter().filter_map(|forward| forward.address.clone());
        let found: BTreeSet<String> = addresses.public().into_iter().chain(used).collect();
        gateway.addresses = found.into_iter().collect();

        gateway
    }

    /// Whether requests from anywhere get to the server behind a port, rather than from some addresses only.
    /// The firewall decides after the port was passed on, so about the server and the port that it gets to.
    pub fn lets_anyone_in(&self, forward: &ObservedForward) -> bool {
        if is_limited(&forward.source) {
            return false;
        }
        // It isn't known who gets through one that Layer8 may not read...
        let Some(firewall) = &self.firewall else {
            return false;
        };
        let mut decided = None;
        let mut lets_some_in = false;

        for rule in firewall {
            let is_for_some = is_limited(&rule.source);

            match rule.is_about(forward) {
                Some(false) => continue,
                // What can't be read counts against the port being open...
                None if rule.allows && !is_for_some => continue,
                _ => {}
            }

            if is_for_some {
                // One that blocks some says nothing about the rest...
                lets_some_in |= rule.allows;
            } else if rule.yields {
                decided = Some(rule.allows);
            } else {
                return rule.allows;
            }
        }

        // Whoever lets some in on purpose keeps the rest out, also on a router that lets in what no rule is about...
        decided.unwrap_or(!lets_some_in)
    }
}

impl ObservedFirewallRule {
    /// Whether it's about the requests that a port is passed on with, or `None` when that can't be read.
    fn is_about(&self, forward: &ObservedForward) -> Option<bool> {
        let protocol = if forward.is_udp() { "udp" } else { "tcp" };
        let is_protocol = self.protocol.is_empty() || self.protocol.split('/').any(|named| named == protocol);
        // Another condition can leave these requests out, as `connection-nat-state=!dstnat` does...
        let is_met = |condition: &String| {
            condition == "connection-nat-state=dstnat" || condition.starts_with("connection-state=")
        };
        let is_partial =
            self.is_for_router || self.family == Some(IpFamily::Ipv6) || !self.conditions.iter().all(is_met);

        if is_partial || !is_protocol {
            return Some(false);
        }

        let is_port = match forward.target_port {
            _ if self.ports.is_empty() => Some(true),
            Some(port) => has_port(&self.ports, port),
            None => None,
        };

        match (is_port, is_in(&self.destination, &forward.target)) {
            (Some(false), _) | (_, Some(false)) => Some(false),
            (Some(true), Some(true)) => Some(true),
            _ => None,
        }
    }
}

impl Addresses {
    /// Without a public address of its own, a router can still be reached at the one that Layer8 asks it at.
    async fn new(own: Vec<(String, String)>, reported: Option<String>, access: &Access) -> Self {
        let has_public = own.iter().any(|(_, address)| is_public(address));
        // An address that many customers of a provider share can't be reached from outside at all...
        let is_shared = own.iter().any(|(_, address)| covers("100.64.0.0/10", address));
        let outside = match reported.filter(|address| is_public(address)) {
            _ if has_public || is_shared => None,
            Some(address) => Some(address),
            None => address_of(access).await,
        };

        Self { own, outside }
    }

    /// The interfaces that face the internet: the ones with a public address, or else the ones that the
    /// router calls so itself.
    fn outside(&self, is_called_so: impl Fn(&str) -> bool) -> Vec<&str> {
        let public: Vec<&str> = self
            .own
            .iter()
            .filter(|(_, address)| is_public(address))
            .map(|(interface, _)| interface.as_str())
            .collect();

        if !public.is_empty() {
            return public;
        }

        let own = self.own.iter().map(|(interface, _)| interface.as_str());
        own.filter(|interface| is_called_so(interface)).collect()
    }

    fn public(&self) -> Vec<String> {
        let own = self.own.iter().map(|(_, address)| address);

        own.filter(|address| is_public(address))
            .chain(&self.outside)
            .cloned()
            .collect()
    }

    /// The public addresses that a rule applies to, for requests that come in at these interfaces and are
    /// meant for these addresses. Finds nothing when only the private network can use it.
    fn applying(&self, is_from: impl Fn(&str) -> bool, destination: Option<&str>) -> Option<Vec<String>> {
        // This can also be one that a provider sends here without the router having it itself...
        if let Some(destination) = destination.filter(|address| is_public(address)) {
            return Some(vec![destination.to_owned()]);
        }

        let has_public = self.own.iter().any(|(_, address)| is_public(address));
        let applying: Vec<&String> = self
            .own
            .iter()
            .filter(|(interface, address)| {
                is_from(interface) && destination.is_none_or(|destination| covers(destination, address))
            })
            .map(|(_, address)| address)
            .collect();
        let public: Vec<String> = applying
            .iter()
            .filter(|address| is_public(address))
            .map(|address| (*address).clone())
            .collect();

        if !public.is_empty() {
            return Some(public);
        }

        (!has_public && !applying.is_empty()).then(|| self.outside.iter().cloned().collect())
    }
}

impl Rule<'_> {
    /// Returns `None` for a rule that says more than which port goes to which server.
    fn forwards(&self, addresses: &[String]) -> Option<Vec<ObservedForward>> {
        let target: Ipv4Addr = self.target.trim_end_matches("/32").parse().ok()?;
        let ports = numbers(self.ports)?;
        let target_ports = numbers(self.target_ports)?;
        let protocols = match self.protocol {
            "" | "any" | "all" => vec![""],
            "tcp" | "udp" => vec![self.protocol],
            "tcp/udp" => vec!["tcp", "udp"],
            // The other ones don't have ports...
            _ => return None,
        };
        let target_of = |index: usize| match (ports.get(index), target_ports.as_slice()) {
            (port, []) => port.copied(),
            (Some(port), [first]) if self.is_shifted => first.checked_add(port - ports[0]),
            (_, targets) => targets.get(index).or(targets.first()).copied(),
        };
        let pairs: Vec<(Option<u16>, Option<u16>)> = if ports.is_empty() {
            vec![(None, target_of(0))]
        } else {
            ports
                .iter()
                .enumerate()
                .map(|(index, port)| (Some(*port), target_of(index)))
                .collect()
        };
        let addresses: Vec<Option<String>> = if addresses.is_empty() {
            vec![None]
        } else {
            addresses.iter().cloned().map(Some).collect()
        };

        let mut forwards = Vec::new();
        for address in addresses {
            for protocol in &protocols {
                forwards.extend(pairs.iter().map(|&(port, target_port)| ObservedForward {
                    address: address.clone(),
                    protocol: (*protocol).to_owned(),
                    port,
                    target: target.to_string(),
                    target_port,
                    source: self.source.clone(),
                    note: self.note.trim().to_owned(),
                }));
            }
        }

        Some(forwards)
    }
}

/// Reads ports such as `80,443`, `8000-8010`, or `8000:8010`. Returns `None` for what isn't a port, and for
/// too many of them.
fn numbers(ports: &str) -> Option<Vec<u16>> {
    let mut numbers = Vec::new();

    for part in ports.split(',').map(str::trim).filter(|part| !part.is_empty()) {
        let (first, last) = part.split_once(['-', ':']).unwrap_or((part, part));
        let (first, last) = (number(first)?, number(last)?);

        if first > last || usize::from(last - first) >= MOST_PORTS {
            return None;
        }
        numbers.extend(first..=last);
    }

    (numbers.len() <= MOST_PORTS).then_some(numbers)
}

/// Writes ports such as `https` or `8000:8010` as `443` and `8000-8010`, after filling in the lists. What
/// isn't a port, such as a list that couldn't be read, stays as it's written.
fn ports_of(written: &str, aliases: &Aliases) -> String {
    let filled = filled_in(written.trim(), aliases);
    let parts = filled
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (first, last) = part.split_once(['-', ':']).unwrap_or((part, part));

            match (number(first), number(last)) {
                (Some(first), Some(last)) if first == last => first.to_string(),
                (Some(first), Some(last)) => format!("{first}-{last}"),
                _ => part.to_owned(),
            }
        });

    parts.collect::<Vec<_>>().join(",")
}

/// Whether a port is among ports such as `80,443` or `5000-6000`, or `None` when they name something else,
/// such as a list that couldn't be read.
fn has_port(ports: &str, port: u16) -> Option<bool> {
    let mut is_known = true;

    for part in ports.split(',').map(str::trim).filter(|part| !part.is_empty()) {
        let (first, last) = part.split_once('-').unwrap_or((part, part));

        match (number(first), number(last)) {
            (Some(first), Some(last)) if (first..=last).contains(&port) => return Some(true),
            (Some(_), Some(_)) => {}
            _ => is_known = false,
        }
    }

    is_known.then_some(false)
}

fn number(port: &str) -> Option<u16> {
    let port = port.trim();
    let named = PORT_NAMES.iter().find(|(name, _)| *name == port);

    named.map(|(_, number)| *number).or_else(|| port.parse().ok())
}

/// Whether an address is meant by a text such as `203.0.113.0/24`, `203.0.113.1-203.0.113.9`, or
/// `!203.0.113.5`.
fn covers(range: &str, address: &str) -> bool {
    if let Some(others) = range.strip_prefix('!') {
        return !covers(others, address);
    }

    let number = |address: &str| address.trim().parse::<Ipv4Addr>().ok().map(u32::from);
    let Some(address) = number(address) else {
        return false;
    };

    if let Some((first, last)) = range.split_once('-') {
        return number(first).is_some_and(|first| first <= address) && number(last).is_some_and(|last| address <= last);
    }

    let (network, bits) = range.split_once('/').unwrap_or((range, "32"));
    let bits = bits.parse::<u32>().unwrap_or(32).min(32);
    let mask = u32::MAX.checked_shl(32 - bits).unwrap_or(0);

    number(network).is_some_and(|network| network & mask == address & mask)
}

/// Whether an address is in a place such as `192.168.1.0/24,192.168.2.5`, or `!192.168.1.30` for everywhere
/// else. Returns `None` when the place names something else, such as a list that couldn't be read.
fn is_in(place: &str, address: &str) -> Option<bool> {
    if let Some(others) = place.strip_prefix('!') {
        return is_in(others, address).map(|is_in| !is_in);
    }
    if place.is_empty() {
        return Some(true);
    }

    let mut is_known = true;
    for part in place.split(',').map(str::trim).filter(|part| !part.is_empty()) {
        let (range, bits) = part.split_once('/').unwrap_or((part, "32"));
        let is_address = bits.parse::<u8>().is_ok() && range.split('-').all(|end| end.trim().parse::<IpAddr>().is_ok());

        if !is_address {
            is_known = false;
        } else if covers(part, address) {
            return Some(true);
        }
    }

    is_known.then_some(false)
}

/// Whether a source, written like the one of a firewall rule, is only some places rather than nearly anywhere.
fn is_limited(source: &str) -> bool {
    !source.is_empty() && !source.starts_with('!') && !source.split(',').any(|part| part.trim() == "0.0.0.0/0")
}

/// A property of a rule as text, which is empty when it isn't there.
fn text_of(fields: &Fields, key: &str) -> String {
    match fields.get(key) {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.trim().to_owned(),
        Some(Value::Array(items)) => {
            let items = items
                .iter()
                .map(|item| item.as_str().map_or_else(|| item.to_string(), str::to_owned));
            items.collect::<Vec<_>>().join(",")
        }
        Some(other) => other.to_string(),
    }
}

/// Where requests come from or go to, with the lists filled in, or nothing for anywhere.
fn place_of(written: &str, aliases: &Aliases) -> String {
    let written = written.trim();
    let (not, place) = written
        .strip_prefix('!')
        .map_or(("", written), |place| ("!", place.trim()));

    match place {
        "" | "any" => String::new(),
        place => format!("{not}{}", filled_in(place, aliases)),
    }
}

/// Fills in what a list stands for, which can hold other lists again. A list that the router doesn't tell the
/// content of keeps its name, rather than seem to stand for anywhere.
fn filled_in(name: &str, aliases: &Aliases) -> String {
    let mut text = name.to_owned();

    for _ in 0..3 {
        let parts = text.split(',').map(|part| match aliases.get(part) {
            Some(content) if !content.is_empty() => content.join(","),
            _ => part.to_owned(),
        });
        text = parts.collect::<Vec<_>>().join(",");
    }

    text
}
