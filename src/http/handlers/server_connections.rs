use laravel::lang;
use laravel::prelude::*;

use crate::actions::{NewConnection, connect_server};
use crate::http::inventory::{toast, toast_of};
use crate::models::{ComputeNode, Provider, ServerConnection};

#[laravel::input]
#[validate(authenticated)]
pub struct ServerConnectionInput {
    #[validate(exists(ComputeNode::id), label = "server")]
    compute_node_id: Option<u64>,
    #[validate(exists(Provider::id), label = "provider")]
    provider_id: Option<u64>,
    #[validate(max_length(255), regex(r"\A[A-Za-z0-9][A-Za-z0-9.:_-]*\z"), label = "address")]
    host: String,
    #[validate(
        min_value(1).message("Enter a port between 1 and 65535."),
        invalid = "Enter a port between 1 and 65535."
    )]
    port: u16,
    #[validate(max_length(64), regex(r"\A[A-Za-z_][A-Za-z0-9_.-]*\z"), label = "username")]
    username: String,
}

pub async fn store(Valid(input): Valid<ServerConnectionInput>) -> laravel::Result<Redirect> {
    let change = connect_server(&NewConnection {
        compute_node_id: input.compute_node_id,
        provider_id: input.provider_id,
        host: input.host,
        port: input.port,
        username: input.username,
    })
    .await?;

    toast_of(change).await
}

pub async fn destroy(server_connection: ServerConnection) -> laravel::Result<Redirect> {
    let name = ComputeNode::find_or_fail(server_connection.compute_node_id).await?.name;
    server_connection.delete().await?;

    toast(&lang::get!(":name was disconnected.", name = name))
}
