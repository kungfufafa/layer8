//! How servers are named and reached in what other programs read.

use std::collections::BTreeMap;
use std::net::IpAddr;

use crate::graph::Graph;
use crate::models::ComputeNode;
use crate::rules::is_host_name;

/// Where a server is reached: how Layer8 itself does, or else the first address it is known at. A
/// machine can report anything as its address, also an option that `ssh` would follow on the computer of
/// whoever runs the playbook.
pub(super) fn address_of<'a>(graph: &'a Graph, server: &'a ComputeNode) -> Option<&'a str> {
    graph
        .connection(server)
        .map(|connection| connection.host.as_str())
        .filter(|host| !host.trim().is_empty())
        .or_else(|| {
            graph
                .known_addresses(server)
                .into_iter()
                .find(|address| address.parse::<IpAddr>().is_ok() || is_host_name(address))
        })
}

/// An IP address in its usual form, or a name of plain ASCII labels. Anything else could mean more than a
/// host to whoever reads it, such as a wildcard, or the `%` and `#` of an SSH config.
pub(super) fn plain_host(text: &str) -> Option<String> {
    if let Ok(address) = text.parse::<IpAddr>() {
        return Some(address.to_string());
    }
    let is_label = |label: &str| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    };

    (text.len() <= 253 && text.split('.').all(is_label)).then(|| text.to_owned())
}

/// One name for each id. A name that two would share, that Ansible keeps for itself, or that has nothing
/// of its own left gets its id after `mark`, which no name that a person wrote can hold.
pub(super) fn unique(names: impl Iterator<Item = (u64, (String, bool))>, mark: &str) -> BTreeMap<u64, String> {
    let names: Vec<(u64, (String, bool))> = names.collect();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, (name, _)) in &names {
        *counts.entry(name.as_str()).or_default() += 1;
    }

    names
        .iter()
        .map(|(id, (name, is_empty))| {
            let is_taken =
                *is_empty || counts[name.as_str()] > 1 || ["all", "ungrouped", "localhost"].contains(&name.as_str());
            match is_taken {
                true => (*id, format!("{name}{mark}{id}")),
                false => (*id, name.clone()),
            }
        })
        .collect()
}

/// A server's name as a host that Ansible's patterns can name: letters, digits, dots, and single dashes,
/// and never an underscore, which every group has.
pub(super) fn host_name(name: &str) -> (String, bool) {
    let mut host = String::new();
    let mut gap: Option<char> = None;
    for char in name.chars() {
        if char.is_ascii_alphanumeric() {
            if let Some(gap) = gap.take().filter(|_| !host.is_empty()) {
                host.push(gap);
            }
            host.push(char);
        } else {
            gap = match (gap, char) {
                (None | Some('.'), '.') => Some('.'),
                _ => Some('-'),
            };
        }
    }

    match host.is_empty() {
        true => ("server".to_owned(), true),
        false => (host, false),
    }
}
