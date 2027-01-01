//! What scripts, Ansible, and Terraform read with a token: the inventory as the token may see it, in
//! the shape that `docs/api.md` describes, which only changes with the version in the path.

pub mod ansible;
mod hosts;
pub mod inventory;
mod item;
pub mod problems;
pub mod prometheus_targets;
pub mod renewals;
pub mod ssh_config;
pub mod terraform;
pub mod topology;

use std::collections::{BTreeMap, BTreeSet};

use laravel::lang;
use laravel::prelude::*;
use laravel::validation::{InvalidInput, invalid};
use url::form_urlencoded;

pub use item::{apps_on, item, list, money, pointer, relation_name};

use crate::graph::Graph;
use crate::models::{Clearance, Client, EntityType};

/// The parameters of a request: only those that its answer takes, each once and filled in, so that a
/// mistake in a script is refused instead of read as no filter at all.
pub struct Params(BTreeMap<String, String>);

impl Params {
    pub fn of(request: &Request, known: &[&str]) -> laravel::Result<Self> {
        let mut params = BTreeMap::new();
        let mut errors = InvalidInput::new();
        for (name, value) in form_urlencoded::parse(request.uri().query().unwrap_or_default().as_bytes()) {
            if !known.contains(&name.as_ref()) {
                errors.add(name.to_string(), lang::get!("Layer8 doesn't know this parameter."));
            } else if value.trim().is_empty() {
                errors.add(name.to_string(), lang::get!("Fill this in, or leave it out."));
            } else if params.insert(name.to_string(), value.into_owned()).is_some() {
                errors.add(name.to_string(), lang::get!("Give this only once."));
            }
        }
        if !errors.is_empty() {
            return Err(errors.into());
        }

        Ok(Self(params))
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }
}

/// The inventory as the token may read it, of one client when the request names one. A client that
/// it doesn't see answers like one that doesn't exist.
pub async fn graph(client: Option<&str>) -> laravel::Result<Graph> {
    let Some(client) = client else {
        return Graph::load_for(&Clearance::current()?).await;
    };
    let Ok(client) = client.parse::<u64>() else {
        invalid!(client => lang::get!("Give the id of a client."));
    };
    // No database keeps an id this large, and binding one fails on SQLite.
    laravel::abort_if(i64::try_from(client).is_err(), 404)?;
    let access = Clearance::current()?.narrowed_to(&BTreeSet::from([client])).await?;
    access.remember();

    let graph = Graph::load_for(&access).await?;
    graph.find::<Client>(client).or_abort(404)?;

    Ok(graph)
}

pub fn kind_named(name: &str) -> laravel::Result<EntityType> {
    match EntityType::all().find(|kind| kind.name() == name) {
        Some(kind) => Ok(kind),
        None => invalid!(kind => lang::get!("This kind of item doesn't exist.")),
    }
}
