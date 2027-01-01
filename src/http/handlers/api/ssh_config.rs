use std::sync::LazyLock;

use laravel::http::header::CONTENT_TYPE;
use laravel::prelude::*;
use regex::Regex;

use super::hosts::{address_of, host_name, plain_host, unique};
use crate::graph::Graph;
use crate::http::handlers::api::{self, Params};
use crate::models::{ComputeNode, Lifecycle};

static USERNAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Za-z_][A-Za-z0-9_.-]*\z").expect("the pattern is valid"));

/// Every server in use as a `Host` of an SSH config, without any key.
pub async fn index(request: Request) -> laravel::Result<Response> {
    let params = Params::of(&request, &["client"])?;
    let graph = api::graph(params.get("client")).await?;

    Ok(([(CONTENT_TYPE, "text/plain; charset=utf-8")], config(&graph)).into_response())
}

fn config(graph: &Graph) -> String {
    let servers: Vec<(&ComputeNode, String)> = graph
        .compute_nodes
        .iter()
        .filter(|server| server.lifecycle != Lifecycle::Decommissioned)
        .filter_map(|server| Some((server, settings(graph, server)?)))
        .collect();
    let aliases = unique(
        servers.iter().map(|(server, _)| {
            let (name, is_empty) = host_name(&server.name);
            (server.id, (name.to_ascii_lowercase(), is_empty))
        }),
        "--",
    );
    let mut entries: Vec<String> = servers
        .iter()
        .map(|(server, settings)| format!("Host {}\n{settings}", aliases[&server.id]))
        .collect();
    entries.sort();

    entries.join("\n")
}

/// How `ssh` gets into a server. One whose address, account, or port can't be written as it is has none,
/// because `ssh` reads more into such a value than whoever wrote it may decide.
fn settings(graph: &Graph, server: &ComputeNode) -> Option<String> {
    let host = plain_host(address_of(graph, server)?)?;
    let Some(connection) = graph.connection(server) else {
        return Some(format!("    HostName {host}\n"));
    };
    let (port, username) = (connection.port, connection.username.as_str());

    (port != 0 && USERNAME.is_match(username))
        .then(|| format!("    HostName {host}\n    Port {port}\n    User {username}\n"))
}
