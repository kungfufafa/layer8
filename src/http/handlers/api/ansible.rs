use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use laravel::prelude::*;
use serde_json::{Map, Value, json};

use crate::graph::Graph;
use crate::http::handlers::api::{self, Params};
use crate::models::{Client, ComputeNode, EntityType, Environment, Lifecycle, Project};
use crate::rules::is_host_name;

/// The JSON that `ansible-inventory --list` prints, for Ansible's script inventory: every server in use,
/// in groups by client, project, environment, and category.
pub async fn index(request: Request) -> laravel::Result<Json<Value>> {
    let params = Params::of(&request, &["client"])?;
    let graph = api::graph(params.get("client")).await?;

    Ok(Json(inventory(&graph)))
}

fn inventory(graph: &Graph) -> Value {
    let mut servers = Vec::new();
    let mut without_address = Vec::new();
    for server in graph
        .compute_nodes
        .iter()
        .filter(|server| server.lifecycle != Lifecycle::Decommissioned)
    {
        match address_of(graph, server) {
            Some(address) => servers.push((server, address)),
            None => without_address.push(api::pointer(graph, server.into())),
        }
    }
    let hosts = unique(
        servers.iter().map(|(server, _)| (server.id, host_name(&server.name))),
        "--",
    );
    let clients = unique(
        graph
            .clients
            .iter()
            .map(|client| (client.id, group_name("client", &client.name))),
        "__",
    );
    let projects = unique(
        graph
            .projects
            .iter()
            .map(|project| (project.id, group_name("project", &project.name))),
        "__",
    );
    let environments = unique(
        graph
            .environments
            .iter()
            .map(|environment| (environment.id, group_name("environment", &environment.name))),
        "__",
    );

    let mut groups: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    let mut hostvars = Map::new();
    for (server, address) in servers {
        let host = hosts[&server.id].as_str();
        let of_projects: Vec<&Project> = graph
            .effective_projects(server)
            .ids
            .iter()
            .filter_map(|id| graph.find::<Project>(*id))
            .collect();
        let of_clients: BTreeSet<u64> = of_projects
            .iter()
            .map(|project| project.client_id)
            .filter(|id| graph.find::<Client>(*id).is_some())
            .collect();
        let environment = server
            .environment_id
            .filter(|id| graph.find::<Environment>(*id).is_some());
        let category = json!(server.category);

        let names = of_clients
            .iter()
            .map(|id| clients[id].clone())
            .chain(of_projects.iter().map(|project| projects[&project.id].clone()))
            .chain(environment.map(|id| environments[&id].clone()))
            .chain(category.as_str().map(|category| group_name("category", category).0));
        for name in names {
            groups.entry(name).or_default().insert(host);
        }

        let mut vars = Map::new();
        vars.insert("ansible_host".to_owned(), json!(address));
        if let Some(connection) = graph.connection(server) {
            vars.insert("ansible_port".to_owned(), json!(connection.port));
            vars.insert("ansible_user".to_owned(), json!(connection.username));
        }
        vars.insert("layer8_item".to_owned(), api::pointer(graph, server.into()));
        vars.insert("layer8_category".to_owned(), category);
        vars.insert("layer8_host_type".to_owned(), json!(server.host_type));
        vars.insert(
            "layer8_environment".to_owned(),
            environment.map_or(Value::Null, |id| api::pointer(graph, EntityType::Environment.key(id))),
        );
        vars.insert(
            "layer8_clients".to_owned(),
            json!(
                of_clients
                    .iter()
                    .map(|id| api::pointer(graph, EntityType::Client.key(*id)))
                    .collect::<Vec<_>>()
            ),
        );
        vars.insert(
            "layer8_projects".to_owned(),
            json!(
                of_projects
                    .iter()
                    .map(|project| api::pointer(graph, (*project).into()))
                    .collect::<Vec<_>>()
            ),
        );
        vars.insert("layer8_apps".to_owned(), json!(api::apps_on(graph, server)));
        vars.insert("layer8_addresses".to_owned(), json!(graph.known_addresses(server)));
        hostvars.insert(host.to_owned(), unsafe_texts(Value::Object(vars)));
    }

    let mut answer = Map::new();
    answer.insert("_meta".to_owned(), json!({ "hostvars": hostvars }));
    let children: Vec<&str> = ["ungrouped"]
        .into_iter()
        .chain(groups.keys().map(String::as_str))
        .collect();
    answer.insert(
        "all".to_owned(),
        json!({ "children": children, "vars": unsafe_texts(json!({ "layer8_without_address": without_address })) }),
    );
    for (group, hosts) in &groups {
        answer.insert(group.clone(), json!({ "hosts": hosts }));
    }

    Value::Object(answer)
}

/// Where Ansible reaches a server: how Layer8 itself does, or else the first address it is known at. A
/// machine can report anything as its address, also an option that `ssh` would follow on the computer of
/// whoever runs the playbook.
fn address_of<'a>(graph: &'a Graph, server: &'a ComputeNode) -> Option<&'a str> {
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

/// One name for each id. A name that two would share, that Ansible keeps for itself, or that has nothing
/// of its own left gets its id after `mark`, which no name that a person wrote can hold.
fn unique(names: impl Iterator<Item = (u64, (String, bool))>, mark: &str) -> BTreeMap<u64, String> {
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
fn host_name(name: &str) -> (String, bool) {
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

/// A group in the only letters that Ansible takes in one: `a` to `z`, digits, and single underscores.
fn group_name(prefix: &str, name: &str) -> (String, bool) {
    let lowered = name.to_lowercase();
    let words: Vec<&str> = lowered
        .split(|char: char| !char.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();

    match words.is_empty() {
        true => (prefix.to_owned(), true),
        false => (format!("{prefix}_{}", words.join("_")), false),
    }
}

/// Every text as one that Ansible must not read as a template, because people wrote them.
fn unsafe_texts(value: Value) -> Value {
    match value {
        Value::String(text) => json!({ "__ansible_unsafe": text }),
        Value::Array(values) => Value::Array(values.into_iter().map(unsafe_texts).collect()),
        Value::Object(object) => Value::Object(
            object
                .into_iter()
                .map(|(name, value)| (name, unsafe_texts(value)))
                .collect(),
        ),
        value => value,
    }
}
