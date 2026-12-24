use laravel::model::{create, update};
use laravel::validation::invalid;
use laravel::{db, lang};
use serde_json::json;

use crate::actions::apply_differences::add_ip;
use crate::graph::Graph;
use crate::models::{
    Change, ChangeAction, ComputeCategory, ComputeNode, EntityKey, HostType, Ip, Lifecycle, Ownership,
    ServerConnection, SshKey, SyncFailure,
};
use crate::sources::{Reading, is_public, read_server};
use crate::support::ssh::Login;

/// Where a server can be entered over SSH, and which one it is if the inventory already has it.
#[derive(Debug)]
pub struct NewConnection {
    pub compute_node_id: Option<u64>,
    /// The provider of a server that isn't in the inventory yet.
    pub provider_id: Option<u64>,
    pub host: String,
    pub port: u16,
    pub username: String,
}

/// Keeps a connection after reading the server once, and adds the server if it's new. Whatever the
/// server identifies itself with this time is what it has to show from now on.
pub async fn connect_server(connection: &NewConnection) -> laravel::Result<Change> {
    let login = Login {
        host: connection.host.clone(),
        port: connection.port,
        username: connection.username.clone(),
        host_key: String::new(),
    };
    let private_key = SshKey::current().await?.decrypted()?;

    let reading = match read_server(&login, &private_key).await {
        Ok(reading) => reading,
        Err(failure) => {
            let field = if failure == SyncFailure::Unauthorized {
                "username"
            } else {
                "host"
            };
            invalid!(field.to_string() => explain(failure, &login));
        }
    };

    let change = db::transaction(async |_| {
        let (server, action) = match known_server(connection, &reading).await? {
            Some(server) => (server, ChangeAction::Update),
            None => (add_server(connection, &reading).await?, ChangeAction::Create),
        };

        ServerConnection::update_or_create(
            ServerConnection::compute_node_id.eq(server.id),
            create!(ServerConnection {
                host: &login.host,
                port: login.port,
                username: &login.username,
                host_key: &reading.host_key,
                specs: reading.specs.clone(),
                discovery: reading.discovery.clone(),
                read_at: laravel::now().timestamp(),
                failure: None,
                ..
            }),
        )
        .await?;

        let summary = lang::get!(":name was connected over SSH.", name = server.name);
        Change::record(&server, action, summary).await
    })
    .await?;

    Box::pin(crate::actions::apply_safe_differences()).await?;

    Ok(change)
}

/// Reads a server again, and keeps what was read before when that fails.
pub async fn read_connection(mut connection: ServerConnection, private_key: &str) -> laravel::Result<()> {
    match read_server(&connection.login(), private_key).await {
        Ok(reading) => {
            update!(connection {
                specs: reading.specs,
                discovery: reading.discovery,
                read_at: laravel::now().timestamp(),
                failure: None,
            })
            .await
        }
        Err(failure) => update!(connection { failure }).await,
    }
}

/// Finds the server that was entered. Several can share one address and differ by their port, so an
/// address only tells which one it is among those that aren't connected yet.
async fn known_server(connection: &NewConnection, reading: &Reading) -> laravel::Result<Option<ComputeNode>> {
    if let Some(id) = connection.compute_node_id {
        return Ok(Some(ComputeNode::find_or_fail(id).await?));
    }

    let graph = Graph::load().await?;
    let own_addresses = reading.specs.addresses.iter().filter(|address| is_public(address));
    let addresses: Vec<_> = own_addresses.chain([&connection.host]).collect();

    let is_connected = |server: &ComputeNode| {
        graph
            .connection(server)
            .is_some_and(|known| known.host.eq_ignore_ascii_case(&connection.host) && known.port == connection.port)
    };
    let has_address = |server: &ComputeNode| {
        let specs = graph.specs(server);
        let reported = specs.iter().flat_map(|known| &known.specs.addresses);

        reported
            .map(String::as_str)
            .chain(server.recorded_public_ip())
            .any(|address| addresses.iter().any(|own| *own == address))
    };
    let is_same_kind = |server: &ComputeNode| {
        server
            .host_type
            .is_none_or(|kind| (kind == HostType::BareMetal) == reading.is_physical)
    };

    let servers = || {
        let servers = graph.compute_nodes.iter();
        servers.filter(|server| server.lifecycle != Lifecycle::Decommissioned)
    };
    if let Some(server) = servers().find(|server| is_connected(server)) {
        return Ok(Some(server.clone()));
    }

    let mut candidates =
        servers().filter(|server| graph.connection(server).is_none() && is_same_kind(server) && has_address(server));
    let candidate = candidates.next().filter(|_| candidates.next().is_none());

    Ok(candidate.cloned())
}

async fn add_server(connection: &NewConnection, reading: &Reading) -> laravel::Result<ComputeNode> {
    let addresses = &reading.specs.addresses;
    let address = [&connection.host]
        .into_iter()
        .chain(addresses)
        .find(|address| is_public(address));
    let host_type = match address {
        _ if reading.is_physical => HostType::BareMetal,
        Some(_) => HostType::Vps,
        None => HostType::Vm,
    };

    if let Some(address) = address
        && !Ip::query().filter(Ip::address.eq(address)).exists().await?
    {
        let ip: EntityKey = add_ip(address).await?;
        let summary = lang::get!(
            ":name was added from :source.",
            name = address,
            source = reading.hostname
        );
        Change::record(ip, ChangeAction::Create, summary).await?;
    }

    create!(ComputeNode {
        name: &reading.hostname,
        category: ComputeCategory::Host,
        host_type,
        ownership: connection.provider_id.map(|_| Ownership::Paid),
        provider_id: connection.provider_id,
        attributes: match address {
            Some(address) => json!({ "recorded_public_ip": address }),
            None => json!({}),
        },
    })
    .await
}

fn explain(failure: SyncFailure, login: &Login) -> String {
    match failure {
        SyncFailure::Unauthorized => lang::get!(
            "The server doesn't let :username in yet. Run the command above on the server as :username, then try again.",
            username = login.username
        ),
        SyncFailure::Unreachable | SyncFailure::Untrusted => lang::get!(
            "No server answered SSH at :host on port :port.",
            host = login.host,
            port = login.port
        ),
        SyncFailure::Unexpected => lang::get!("Only Linux servers can be read."),
    }
}
