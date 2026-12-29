//! The inventory as files, each with what the person sees and nothing else: one kind as CSV in the words of
//! its form, which a spreadsheet opens and the import reads again, or every item as JSON in the words of
//! `docs/api.md`.

use std::sync::Arc;

use laravel::http::Streamed;
use laravel::http::header::{CONTENT_DISPOSITION, HeaderValue};
use laravel::lang;
use laravel::prelude::*;
use serde_json::Value;

use crate::graph::{Column, Graph, Names, cell_text};
use crate::http::handlers::api;
use crate::models::{EntityKey, EntityType};
use crate::support::csv;

/// What the route names to export every kind at once.
const EVERYTHING: &str = "all";

pub async fn show(Params(export): Params<String>) -> laravel::Result<Response> {
    let graph = Arc::new(Graph::visible().await?);
    let today = laravel::now().date();

    if export == EVERYTHING {
        return Ok(attachment(
            json_of_everything(graph).content_type("application/json; charset=utf-8"),
            &format!("layer8-{today}.json"),
        ));
    }

    let entity_type = EntityType::all()
        .find(|entity_type| entity_type.name() == export)
        .ok_or_else(|| laravel::abort(404))?;

    Ok(attachment(
        csv_of(graph, entity_type).content_type("text/csv; charset=utf-8"),
        &format!("layer8-{}-{today}.csv", entity_type.name().replace('_', "-")),
    ))
}

fn csv_of(graph: Arc<Graph>, entity_type: EntityType) -> Streamed {
    Streamed::channel(async move |sender| {
        let columns = entity_type.form_columns();
        let header = columns.iter().map(|column| lang::get!(column.label));
        sender.send(format!("{}{}", csv::BOM, csv::row(header))).await?;
        let names = graph.names();

        for key in keys_of(&graph, entity_type) {
            let cells = cells_of(&graph, &names, key, &columns);
            let texts = columns.iter().zip(&cells).map(|(column, cell)| cell_text(column, cell));
            sender.send(csv::row(texts)).await?;
        }

        Ok(())
    })
}

fn json_of_everything(graph: Arc<Graph>) -> Streamed {
    Streamed::channel(async move |sender| {
        sender.send("[").await?;
        for (index, key) in graph.keys().enumerate() {
            let separator = if index == 0 { "" } else { "," };
            sender.send(format!("{separator}{}", api::item(&graph, key))).await?;
        }
        sender.send("]").await?;

        Ok(())
    })
}

fn keys_of(graph: &Graph, entity_type: EntityType) -> impl Iterator<Item = EntityKey> + use<'_> {
    graph
        .rows(entity_type)
        .iter()
        .filter_map(move |row| Some(entity_type.key(row["id"].as_u64()?)))
}

fn cells_of(graph: &Graph, names: &Names, key: EntityKey, columns: &[Column]) -> Vec<Value> {
    let form = graph.form_of(key);

    columns.iter().map(|column| graph.cell(names, column, &form)).collect()
}

fn attachment(body: Streamed, name: &str) -> Response {
    let mut response = body.into_response();
    let disposition = format!("attachment; filename=\"{name}\"");

    if let Ok(value) = HeaderValue::from_str(&disposition) {
        response.headers_mut().insert(CONTENT_DISPOSITION, value);
    }

    response
}
