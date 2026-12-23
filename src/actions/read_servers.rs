use laravel::task;

use crate::actions::connect_server::read_connection;
use crate::models::{ComputeNode, Lifecycle, ServerConnection, SshKey};

/// Asks every connected server that is still in use what it has.
pub async fn read_servers() -> laravel::Result<()> {
    let servers: Vec<u64> = ComputeNode::query()
        .filter(ComputeNode::lifecycle.ne(Lifecycle::Decommissioned))
        .pluck(ComputeNode::id)
        .await?;
    let connections = ServerConnection::query()
        .filter(ServerConnection::compute_node_id.is_in(servers))
        .order_by(ServerConnection::id)
        .get()
        .await?;

    if connections.is_empty() {
        return Ok(());
    }

    let private_key = SshKey::current().await?.decrypted()?;
    task::map(connections, 4, async |connection| {
        read_connection(connection, &private_key).await
    })
    .await?;

    Ok(())
}
