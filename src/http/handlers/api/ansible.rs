use std::collections::{BTreeMap, BTreeSet};

use laravel::prelude::*;
use serde_json::{Map, Value, json};

use crate::graph::Graph;
use crate::http::handlers::api::{self, ClientFilter};
use crate::models::{Client, ComputeNode, Environment, Lifecycle, Project};

/// The JSON that `ansible-inventory --list` prints, for Ansible's script inventory: every server in use,
/// in groups by client, project, environment, and category.
pub async fn index(Query(filter): Query<ClientFilter>) -> laravel::Result<Json<Value>> {
    let graph = api::graph(filter.client.as_deref()).await?;

    Ok(Json(inventory(&graph)))
}

fn inventory(graph: &Graph) -> Value {
    let servers: Vec<&ComputeNode> = graph
        .compute_nodes
        .iter()
        .filter(|server| server.lifecycle != Lifecycle::Decommissioned)
        .collect();
    let hosts = unique(servers.iter().map(|server| (server.id, host_name(&server.name))));
    let clients = unique(
        graph
            .clients
            .iter()
            .map(|client| (client.id, group_name("client", &client.name))),
    );
    let projects = unique(
        graph
            .projects
            .iter()
            .map(|project| (project.id, group_name("project", &project.name))),
    );
    let environments = unique(
        graph
            .environments
            .iter()
            .map(|environment| (environment.id, group_name("environment", &environment.name))),
    );

    let mut groups: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    let mut hostvars = Map::new();
    for server in servers {
        let host = hosts[&server.id].as_str();
        let of_projects: Vec<&Project> = graph
            .effective_projects(server)
            .ids
            .iter()
            .filter_map(|id| graph.find::<Project>(*id))
            .collect();
        let of_clients: BTreeMap<u64, &Client> = of_projects
            .iter()
            .filter_map(|project| graph.find::<Client>(project.client_id))
            .map(|client| (client.id, client))
            .collect();
        let environment = server.environment_id.and_then(|id| graph.find::<Environment>(id));
        let category = json!(server.category);

        let names = of_clients
            .keys()
            .map(|id| clients[id].clone())
            .chain(of_projects.iter().map(|project| projects[&project.id].clone()))
            .chain(environment.map(|environment| environments[&environment.id].clone()))
            .chain(category.as_str().map(|category| group_name("category", category)));
        for name in names {
            groups.entry(name).or_default().insert(host);
        }

        let mut vars = Map::new();
        let connection = graph.connection(server);
        if let Some(address) = connection
            .map(|connection| connection.host.as_str())
            .or(server.recorded_public_ip())
        {
            vars.insert("ansible_host".to_owned(), json!(address));
        }
        if let Some(connection) = connection {
            vars.insert("ansible_port".to_owned(), json!(connection.port));
            vars.insert("ansible_user".to_owned(), json!(connection.username));
        }
        vars.insert("layer8_id".to_owned(), json!(server.id));
        vars.insert("layer8_name".to_owned(), json!(server.name));
        vars.insert("layer8_category".to_owned(), category);
        vars.insert("layer8_host_type".to_owned(), json!(server.host_type));
        vars.insert(
            "layer8_environment".to_owned(),
            json!(environment.map(|environment| &environment.name)),
        );
        vars.insert(
            "layer8_clients".to_owned(),
            json!(of_clients.values().map(|client| &client.name).collect::<Vec<_>>()),
        );
        vars.insert(
            "layer8_projects".to_owned(),
            json!(of_projects.iter().map(|project| &project.name).collect::<Vec<_>>()),
        );
        hostvars.insert(host.to_owned(), Value::Object(vars));
    }

    let mut answer = Map::new();
    answer.insert("_meta".to_owned(), json!({ "hostvars": hostvars }));
    let children: Vec<&str> = ["ungrouped"]
        .into_iter()
        .chain(groups.keys().map(String::as_str))
        .collect();
    answer.insert("all".to_owned(), json!({ "children": children }));
    for (group, hosts) in &groups {
        answer.insert(group.clone(), json!({ "hosts": hosts }));
    }

    Value::Object(answer)
}

/// A name for each id, with the id added where two of them would be called the same, so that both stay.
fn unique(names: impl Iterator<Item = (u64, String)>) -> BTreeMap<u64, String> {
    let names: Vec<(u64, String)> = names.collect();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, name) in &names {
        *counts.entry(name.as_str()).or_default() += 1;
    }

    names
        .iter()
        .map(|(id, name)| match counts[name.as_str()] {
            1 => (*id, name.clone()),
            _ => (*id, format!("{name}_{id}")),
        })
        .collect()
}

/// A server's name as a host that Ansible's patterns can name, without spaces or other signs.
fn host_name(name: &str) -> String {
    let host: String = name
        .trim()
        .chars()
        .map(
            |char| match char.is_ascii_alphanumeric() || matches!(char, '.' | '-' | '_') {
                true => char,
                false => '-',
            },
        )
        .collect();

    match host.is_empty() {
        true => "server".to_owned(),
        false => host,
    }
}

/// A group in the only letters that Ansible takes in one: `a` to `z`, digits, and `_`.
fn group_name(prefix: &str, name: &str) -> String {
    let lowered = name.to_lowercase();
    let words: Vec<&str> = lowered
        .split(|char: char| !char.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();

    match words.is_empty() {
        true => prefix.to_owned(),
        false => format!("{prefix}_{}", words.join("_")),
    }
}
