//! Compares the rules with which a router lets in or blocks requests from the internet, which are recorded
//! as policies on it.

use laravel::lang;

use super::edge::is_in_use;
use super::{Comparing, Fix};
use crate::graph::Said;
use crate::models::{EntityType, Hop, Policy};
use crate::sources::{IpFamily, ObservedFirewallRule};

/// The most letters in the name of a policy.
const MOST_LETTERS: usize = 255;

impl<'a> Comparing<'a> {
    pub(super) fn compare_firewall(&mut self, rules: &[ObservedFirewallRule], hop: &'a Hop) {
        let mut matched = Vec::new();

        for (index, rule) in rules.iter().enumerate() {
            let name = name_of(hop, index + 1, rule);
            let notes = details_of(rule);
            let Some(policy) = self.find_policy(&rule.reference) else {
                self.missing_in(
                    Some(hop.into()),
                    EntityType::Policy,
                    &name,
                    Said::read(notes.as_str()),
                    Fix::AddFirewallRule {
                        hop_id: hop.id,
                        reference: rule.reference.clone(),
                        name: name.clone(),
                        notes,
                    },
                );
                continue;
            };
            matched.push(policy.id);

            let fix = Fix::SetFirewallRule {
                name: name.clone(),
                notes: notes.clone(),
            };
            let recorded = |value: &str| Said::of(policy, value);
            self.field(policy, "name", recorded(&policy.name), Said::read(name), fix.clone());
            self.field(policy, "notes", recorded(&policy.notes), Said::read(notes), fix);
        }

        let gone: Vec<&Policy> = self
            .graph
            .policies
            .iter()
            .filter(|policy| self.is_read_here(policy) && !matched.contains(&policy.id))
            .collect();
        for policy in gone {
            self.gone(
                policy,
                Said::of(policy, policy.attributes["rule_id"].clone()),
                Fix::Decommission,
            );
        }
    }

    fn find_policy(&self, reference: &str) -> Option<&'a Policy> {
        let graph = self.graph;

        graph
            .policies
            .iter()
            .find(|policy| self.is_read_here(policy) && policy.attributes["rule_id"] == reference)
    }

    /// Whether the policy stands for a rule that this router reported, rather than one that someone wrote.
    fn is_read_here(&self, policy: &Policy) -> bool {
        is_in_use(policy.lifecycle)
            && policy.attributes["account_id"] == self.account.id
            && policy.attributes["rule_id"].is_string()
    }
}

/// What the rule does, with its place among the others, because the first one that matches decides.
fn name_of(hop: &Hop, position: usize, rule: &ObservedFirewallRule) -> String {
    let action = if rule.allows {
        lang::get!("Allow")
    } else {
        lang::get!("Block")
    };
    let what = match (rule.protocol.as_str(), rule.ports.as_str()) {
        ("", "") => lang::get!("everything"),
        (protocol, "") => protocol.to_owned(),
        ("", ports) => lang::get!("port :ports", ports = ports),
        (protocol, ports) => lang::get!(":protocol port :ports", protocol = protocol, ports = ports),
    };
    let what = match rule.family {
        Some(IpFamily::Ipv6) => lang::get!(":what over IPv6", what = what),
        _ => what,
    };
    let source = match rule.source.strip_prefix('!') {
        _ if rule.source.is_empty() => lang::get!("anywhere"),
        Some(others) => lang::get!("anywhere except :places", places = listed(others)),
        None => listed(&rule.source),
    };
    let destination = match rule.destination.strip_prefix('!') {
        _ if rule.is_for_router => lang::get!("this router"),
        _ if rule.destination.is_empty() => lang::get!("the network behind it"),
        Some(others) => lang::get!("the network behind it except :places", places = listed(others)),
        None => listed(&rule.destination),
    };
    let name = lang::get!(
        ":router #:position: :action :what from :source to :destination",
        router = hop.name,
        position = position,
        action = action,
        what = what,
        source = source,
        destination = destination
    );

    name.chars().take(MOST_LETTERS).collect()
}

fn details_of(rule: &ObservedFirewallRule) -> String {
    let mut lines = vec![if rule.yields {
        lang::get!("The router checks its rules from the top, and this one only decides when no later one matches.")
    } else {
        lang::get!("The router checks its rules from the top, and the first one that matches decides.")
    }];

    if rule.family == Some(IpFamily::Ipv4) {
        lines.push(lang::get!("It's only about IPv4."));
    }

    if !rule.note.is_empty() {
        lines.push(lang::get!("Comment on the router: :note", note = rule.note));
    }

    // Saying less than the rule does would make it look as if it let in more, or blocked more...
    if !rule.conditions.is_empty() {
        lines.push(lang::get!(
            "It also checks what isn't written out here: :conditions",
            conditions = rule.conditions.join(", ")
        ));
    }

    lines.join("\n")
}

fn listed(places: &str) -> String {
    places.replace(',', ", ")
}
