use laravel::lang;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::ai::agents::{InventoryReviewer, Observation};
use crate::ai::{Refusal, brief};
use crate::graph::Graph;
use crate::jobs::EvaluateInventory;
use crate::models::{AiConnection, Change, EntityKeys, Evaluation, EvaluationStatus, Finding, Suggestions};

/// An evaluation that has been running for longer will never finish.
const LONGEST_HOURS: i64 = 1;

/// How many findings of one evaluation are kept, whatever the AI was asked for.
const MOST_FINDINGS: usize = 25;

/// How many dismissed findings the AI is reminded of.
const REMEMBERED: u64 = 60;

/// Starts an evaluation, unless this AI is already busy with one.
pub async fn start_evaluation(connection: &AiConnection) -> laravel::Result<bool> {
    let recently = (laravel::now() - LONGEST_HOURS.hours()).timestamp();
    let is_running = Evaluation::query()
        .filter(Evaluation::ai_connection_id.eq(connection.id))
        .filter(Evaluation::status.eq(EvaluationStatus::Running))
        .filter(Evaluation::started_at.gt(recently))
        .exists()
        .await?;

    if is_running {
        return Ok(false);
    }

    let evaluation = create!(Evaluation {
        ai_connection_id: connection.id,
        model: &connection.model,
        status: EvaluationStatus::Running,
        started_at: laravel::now().timestamp(),
    })
    .await?;
    EvaluateInventory { evaluation }.dispatch().await?;

    Ok(true)
}

pub async fn start_weekly_evaluations() -> laravel::Result<()> {
    let connections = AiConnection::query()
        .filter(AiConnection::runs_weekly.eq(true))
        .order_by(AiConnection::id)
        .get()
        .await?;

    for connection in connections {
        start_evaluation(&connection).await?;
    }

    Ok(())
}

/// Shows the whole inventory to an AI, and keeps what it noticed.
pub async fn evaluate(evaluation: Evaluation) -> laravel::Result<()> {
    let connection = match evaluation.ai_connection_id {
        Some(id) => AiConnection::find(id).await?,
        None => None,
    };
    let Some(connection) = connection else {
        return fail(evaluation, lang::get!("The connection to this AI was removed.")).await;
    };

    let graph = Graph::load().await?;
    let dismissed = Finding::query()
        .filter(Finding::dismissed_at.is_not_null())
        .latest(Finding::dismissed_at)
        .limit(REMEMBERED)
        .get()
        .await?;
    let question = brief(&graph, &Change::latest().await?, &dismissed);

    match connection.access()?.ask(InventoryReviewer, &question).await {
        Ok(response) => {
            let review = response.output;

            for observation in review.findings.iter().take(MOST_FINDINGS) {
                record(&graph, &evaluation, observation).await?;
            }

            let mut evaluation = evaluation;
            update!(evaluation {
                status: EvaluationStatus::Succeeded,
                summary: &review.summary,
                input_tokens: i64::try_from(response.usage.input_tokens).ok(),
                output_tokens: i64::try_from(response.usage.output_tokens).ok(),
                finished_at: laravel::now().timestamp(),
            })
            .await
        }
        Err(error) => {
            tracing::warn!(evaluation = evaluation.id, %error, "an AI couldn't evaluate the inventory");

            fail(evaluation, Refusal::from(&error).explain()).await
        }
    }
}

/// Records that an evaluation didn't get to its end, such as when the computer was turned off.
pub async fn fail_evaluation(evaluation: Evaluation, error: &laravel::Error) -> laravel::Result<()> {
    tracing::warn!(evaluation = evaluation.id, %error, "an evaluation was interrupted");

    fail(evaluation, lang::get!("It was interrupted before it was finished.")).await
}

/// Keeps a finding with only the items that exist and the changes that are possible.
async fn record(graph: &Graph, evaluation: &Evaluation, observation: &Observation) -> laravel::Result<()> {
    let mut suggestions = Vec::new();

    for change in &observation.changes {
        let suggestion = graph
            .key(&change.item)
            .and_then(|key| graph.suggest(key, &change.field, change.action, &change.value));

        suggestions.extend(suggestion.filter(|suggestion| !suggestions.contains(suggestion)));
    }

    let mut entities = Vec::new();
    let mentioned = observation.items.iter().filter_map(|item| graph.key(item));

    for key in mentioned.chain(suggestions.iter().map(|suggestion| suggestion.entity)) {
        if !entities.contains(&key) {
            entities.push(key);
        }
    }

    create!(Finding {
        evaluation_id: evaluation.id,
        category: observation.category,
        severity: observation.severity,
        title: &observation.title,
        explanation: &observation.explanation,
        entities: EntityKeys(entities),
        suggestions: Suggestions(suggestions),
    })
    .await?;

    Ok(())
}

async fn fail(mut evaluation: Evaluation, failure: String) -> laravel::Result<()> {
    update!(evaluation {
        status: EvaluationStatus::Failed,
        failure,
        finished_at: laravel::now().timestamp(),
    })
    .await
}
