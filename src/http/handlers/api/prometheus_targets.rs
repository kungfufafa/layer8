use std::collections::BTreeMap;

use laravel::prelude::*;
use serde::Serialize;
use url::Url;

use super::hosts::plain_host;
use crate::graph::{Graph, Target};
use crate::http::handlers::api::{self, Params};
use crate::sources::Probe;
use crate::support::urls;

/// A group as `file_sd_configs` and `http_sd_configs` of Prometheus take it, whose labels are all texts.
#[derive(Serialize)]
pub struct Group {
    targets: [String; 1],
    labels: BTreeMap<&'static str, String>,
}

/// Everything that is watched and has a host and port, one group each.
pub async fn index(request: Request) -> laravel::Result<Json<Vec<Group>>> {
    let params = Params::of(&request, &["client"])?;
    let graph = api::graph(params.get("client")).await?;

    Ok(Json(groups(&graph)))
}

fn groups(graph: &Graph) -> Vec<Group> {
    let mut targets = graph.targets();
    targets.retain(|target| !target.monitor.is_paused);
    targets.sort_by_key(|target| target.monitor.id);

    targets.iter().filter_map(group).collect()
}

fn group(target: &Target<'_>) -> Option<Group> {
    let (kind, address) = match &target.probe {
        Probe::Site(url) => ("site", of_site(url)?),
        Probe::Host { name, .. } => ("host", join(name, 443)?),
        Probe::Port(address) => {
            let (host, port) = address.rsplit_once(':')?;
            let bare = host.strip_prefix('[').and_then(|host| host.strip_suffix(']'));
            ("port", join(bare.unwrap_or(host), port.parse().ok()?)?)
        }
        Probe::Database(..) => return None,
    };

    let mut labels = BTreeMap::from([
        ("layer8_monitor_id", target.monitor.id.to_string()),
        ("layer8_kind", kind.to_owned()),
    ]);
    if let Some(item) = target.entity {
        labels.insert("layer8_entity_type", item.entity_type.name().to_owned());
        labels.insert("layer8_entity_id", item.id.to_string());
    }

    Some(Group {
        targets: [address],
        labels,
    })
}

/// Only the host and port, because a path or query may hold a secret.
fn of_site(address: &str) -> Option<String> {
    let url = Url::parse(&urls::parse_http_link(address).ok()?).ok()?;
    let host = url.host_str()?;
    let bare = host.strip_prefix('[').and_then(|host| host.strip_suffix(']'));

    join(bare.unwrap_or(host), url.port_or_known_default()?)
}

fn join(host: &str, port: u16) -> Option<String> {
    let host = plain_host(host).filter(|_| port != 0)?;

    Some(match host.contains(':') {
        true => format!("[{host}]:{port}"),
        false => format!("{host}:{port}"),
    })
}
