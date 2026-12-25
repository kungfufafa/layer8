use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::{Map, Value, json};

use crate::actions::start_evaluation;
use crate::ai::default_model;
use crate::graph::{CheckedSuggestion, Graph};
use crate::http::inventory::{changeable, toast};
use crate::models::{AiConnection, AiProvider, Evaluation, EvaluationStatus, Finding};

/// How many evaluations can be looked back at.
const SHOWN: u64 = 20;

#[laravel::query]
pub struct EvaluationQuery {
    /// The evaluation to show instead of the latest one with an answer.
    evaluation: Option<u64>,
}

#[laravel::input]
#[validate(authenticated)]
pub struct EvaluationInput {
    #[validate(exists(AiConnection::id), label = "connection")]
    ai_connection_id: u64,
}

pub async fn index(Query(query): Query<EvaluationQuery>) -> laravel::Result<Page> {
    let evaluations = Evaluation::query()
        .latest(Evaluation::started_at)
        .latest(Evaluation::id)
        .limit(SHOWN)
        .get()
        .await?;
    let shown = evaluations.iter().find(|evaluation| match query.evaluation {
        Some(id) => evaluation.id == id,
        None => evaluation.status == EvaluationStatus::Succeeded,
    });
    let findings = match shown {
        Some(evaluation) => {
            Finding::query()
                .filter(Finding::evaluation_id.eq(evaluation.id))
                .order_by(Finding::id)
                .get()
                .await?
        }
        None => Vec::new(),
    };

    let graph = Graph::load().await?;
    let suggestions: Vec<Vec<CheckedSuggestion>> = findings
        .iter()
        .map(|finding| finding.suggestions.0.iter().cloned())
        .map(|suggestions| suggestions.filter_map(|suggestion| graph.check(suggestion)).collect())
        .collect();
    let items = changeable(&graph, suggestions.iter().flatten());
    let connections: Vec<Value> = AiConnection::query()
        .order_by(AiConnection::name)
        .get()
        .await?
        .iter()
        .map(|connection| {
            json!({
                "id": connection.id,
                "name": connection.name,
                "provider": connection.provider,
                "base_url": connection.base_url,
                "model": connection.model,
                "has_key": connection.api_key.is_some(),
                "runs_weekly": connection.runs_weekly,
            })
        })
        .collect();
    let default_models: Map<String, Value> = AiProvider::VARIANTS
        .iter()
        .filter_map(|provider| Some((json!(provider).as_str()?.to_owned(), json!(default_model(*provider)?))))
        .collect();

    Ok(inertia::render(
        "Evaluations/Index",
        props! {
            connections,
            default_models,
            "shown_id" => shown.map(|evaluation| evaluation.id),
            "findings" => findings.iter().zip(&suggestions).map(|(finding, suggestions)| describe(&graph, finding, suggestions)).collect::<Vec<_>>(),
            evaluations,
            items,
            "kinds" => &graph.kinds,
            "directory" => graph.directory(),
        },
    ))
}

pub async fn store(Valid(input): Valid<EvaluationInput>) -> laravel::Result<Redirect> {
    let connection = AiConnection::find_or_fail(input.ai_connection_id).await?;

    if !start_evaluation(&connection).await? {
        invalid!(ai_connection_id => lang::get!("The AI is already looking at the inventory."));
    }

    toast(&lang::get!(
        "The AI is looking at the inventory. This can take a few minutes."
    ))
}

/// A finding without what has disappeared from the inventory since.
fn describe(graph: &Graph, finding: &Finding, suggestions: &[CheckedSuggestion]) -> Value {
    let entities = finding.entities.0.iter().filter(|key| graph.row(**key).is_some());

    json!({
        "id": finding.id,
        "category": finding.category,
        "severity": finding.severity,
        "title": finding.title,
        "explanation": finding.explanation,
        "entities": entities.collect::<Vec<_>>(),
        "suggestions": suggestions,
        "dismissed_at": finding.dismissed_at,
    })
}
