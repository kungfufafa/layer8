use std::collections::HashMap;

use laravel::task;
use serde::Deserialize;

use super::{Addresses, ObservedGateway, Rule};
use crate::sources::own_server::OwnServer;
use crate::sources::server::without_prefix;
use crate::sources::{Access, Observation, ObserveError};

/// A rule of the firewall. RouterOS writes everything as text, and leaves out what isn't filled in.
#[derive(Default, Deserialize)]
#[serde(rename_all = "kebab-case", default)]
struct NatRule {
    chain: String,
    action: String,
    protocol: String,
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

    let own = addresses
        .into_iter()
        .filter(|address| address.disabled != "true")
        .map(|address| (address.interface, without_prefix(&address.address)))
        .collect();
    let addresses = Addresses::new(own, cloud.public_address, access).await;
    let mut lists: HashMap<&str, Vec<&str>> = HashMap::new();
    for member in &members {
        lists.entry(&member.list).or_default().push(&member.interface);
    }

    let rules = rules
        .iter()
        .filter(|rule| rule.is_used())
        .map(|rule| rule.read(&addresses, &lists));

    Ok(Observation {
        gateway: Some(ObservedGateway::new(&identity.name, &addresses, rules)),
        ..Observation::default()
    })
}

impl NatRule {
    fn is_used(&self) -> bool {
        matches!(self.action.as_str(), "dst-nat" | "netmap")
            && self.chain != "srcnat"
            && self.disabled != "true"
            && self.invalid != "true"
    }

    fn read(&self, addresses: &Addresses, lists: &HashMap<&str, Vec<&str>>) -> Rule<'_> {
        let is_from = |interface: &str| {
            let is_named = self.in_interface.as_deref().is_none_or(|name| {
                // The address can be on something that this is only a part of...
                let is_known = |name: &str| addresses.own.iter().any(|(own, _)| own == name);

                !is_known(name.trim_start_matches('!')) || is_chosen(name, |name| name == interface)
            });
            let is_listed = self.in_interface_list.as_deref().is_none_or(|list| {
                let is_known = |list: &str| lists.contains_key(list);

                !is_known(list.trim_start_matches('!')) || is_chosen(list, |list| lists[list].contains(&interface))
            });

            is_named && is_listed
        };
        // A list of addresses can hold anything, and mostly holds the public ones...
        let is_vague = self.dst_address_list.is_some() || self.dst_address_type.is_some();
        let destination = self.dst_address.as_deref().filter(|_| !is_vague);

        Rule {
            addresses: addresses.applying(is_from, destination.map(|address| address.trim_end_matches("/32"))),
            protocol: &self.protocol,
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
