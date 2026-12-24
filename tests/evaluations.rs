use app::actions::start_weekly_evaluations;
use app::ai::agents::{InventoryReviewer, Observation, ProposedChange, Review};
use app::graph::Severity;
use app::models::{
    AiConnection, AiProvider, ComputeCategory, ComputeNode, Domain, EntityKey, EntityType, Evaluation,
    EvaluationStatus, Finding, FindingCategory, Provider, SuggestedAction, User,
};
use laravel::ai::Agent;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::Value;

const COMPLETIONS: &str = "ai.example.com/v1/chat/completions";

/// An AI service that only knows the key "right-key", and that can't be held to a schema.
fn service(review: &Review) -> HttpFake {
    let review = json!(review).to_string();

    client::fake()
        .with(COMPLETIONS, move |request: &Request| {
            let question: Value = request.json().unwrap_or_default();

            if request.header("authorization") != Some("Bearer right-key") {
                return client::response()
                    .status(401)
                    .json(json!({ "error": { "message": "Incorrect API key provided." } }));
            }
            if question["response_format"]["type"] == "json_schema" {
                return client::response()
                    .status(400)
                    .json(json!({ "error": { "message": "This response_format type is unavailable now" } }));
            }
            if question["stream"] != true {
                return client::response().json(json!({
                    "choices": [{ "message": { "role": "assistant", "content": "OK" }, "finish_reason": "stop" }],
                    "usage": { "prompt_tokens": 4, "completion_tokens": 1 },
                }));
            }

            let part = json!({ "choices": [{ "delta": { "content": review }, "finish_reason": "stop" }] });
            let usage = json!({ "choices": [], "usage": { "prompt_tokens": 1200, "completion_tokens": 340 } });

            client::response()
                .header("content-type", "text/event-stream")
                .body(format!("data: {part}\n\ndata: {usage}\n\ndata: [DONE]\n\n"))
        })
        .with(
            "ai.example.com/v1/models",
            json!({ "data": [{ "id": "small" }, { "id": "large" }] }),
        )
}

fn connection(name: &str, api_key: &str) -> Value {
    json!({
        "name": name,
        "provider": "openai_compatible",
        "base_url": "https://ai.example.com/v1/chat/completions",
        "model": "large",
        "api_key": api_key,
        "runs_weekly": true,
    })
}

fn change(item: EntityKey, field: &str, value: impl ToString) -> ProposedChange {
    ProposedChange {
        item: item.to_string(),
        field: field.to_owned(),
        action: SuggestedAction::Set,
        value: value.to_string(),
    }
}

fn review(items: &[EntityKey], changes: Vec<ProposedChange>) -> Review {
    Review {
        summary: "Sebagian besar sudah rapi.".to_owned(),
        findings: vec![Observation {
            category: FindingCategory::WrongData,
            severity: Severity::Warning,
            title: "Provider server belum cocok.".to_owned(),
            explanation: "Langganannya di tempat lain.".to_owned(),
            items: items.iter().map(EntityKey::to_string).collect(),
            changes,
        }],
    }
}

async fn linked() -> laravel::Result<AiConnection> {
    create!(AiConnection {
        name: "AI kantor",
        provider: AiProvider::Anthropic,
        model: "claude-opus-5-6",
        api_key: laravel::crypt::encrypt_string("right-key")?,
    })
    .await
}

#[laravel::test]
async fn an_ai_is_linked_once_its_key_and_model_work(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let http = service(&review(&[], vec![]));

    app.post("/ai-connections")
        .json(connection("AI kantor", "wrong-key"))
        .acting_as(&user)
        .await
        .assert_invalid(&["api_key"]);
    app.post("/ai-connections")
        .json(connection("AI kantor", "right-key"))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    let linked = AiConnection::query().first_or_fail().await?;
    assert_eq!(linked.base_url.as_deref(), Some("https://ai.example.com/v1"));
    assert!(!linked.api_key.as_deref().unwrap_or_default().contains("right-key"));

    app.post("/ai-models")
        .json(json!({
            "provider": "openai_compatible",
            "base_url": "https://ai.example.com/v1",
            "ai_connection_id": linked.id,
        }))
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_json(json!([{ "id": "small", "name": "small" }, { "id": "large", "name": "large" }]));

    // The key that is kept only goes to the address that it was given for...
    let asked = http.sent().len();
    let elsewhere = json!({
        "name": "AI kantor",
        "provider": "openai_compatible",
        "base_url": "https://other.example.com/v1",
        "model": "large",
        "runs_weekly": false,
    });
    let url = format!("/ai-connections/{}", linked.id);
    app.put(&url)
        .json(elsewhere)
        .acting_as(&user)
        .await
        .assert_invalid(&["api_key"]);
    assert_eq!(http.sent().len(), asked);

    // A new name doesn't need another question...
    let mut renamed = connection("AI rumah", "");
    renamed["api_key"] = Value::Null;
    app.put(&url).json(renamed).acting_as(&user).await.assert_valid(&[]);
    assert_eq!(http.sent().len(), asked);

    app.get("/evaluations")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Evaluations/Index")
        .equals("connections.0.name", "AI rumah")
        .equals("connections.0.has_key", true)
        .missing("connections.0.api_key");

    app.delete(&url).acting_as(&user).await.assert_valid(&[]);
    assert_eq!(AiConnection::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn plain_http_is_only_used_on_the_own_network(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _http = client::fake().with(
        "192.168.1.5:11434/v1/chat/completions",
        json!({ "choices": [{ "message": { "role": "assistant", "content": "OK" }, "finish_reason": "stop" }] }),
    );

    for (address, is_allowed) in [
        ("http://ai.example.com/v1", false),
        ("http://192.168.1.5:11434/v1/", true),
    ] {
        let mut input = connection("AI rumah", "");
        input["base_url"] = json!(address);
        input["api_key"] = Value::Null;
        let response = app.post("/ai-connections").json(input).acting_as(&user).await;

        if is_allowed {
            response.assert_valid(&[]);
        } else {
            response.assert_invalid(&["base_url"]);
        }
    }

    Ok(())
}

#[laravel::test]
async fn an_ai_reads_the_inventory_and_proposes_changes(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let provider = create!(Provider::factory() {
        name: "Contoh Cloud",
        access_how: "lemari kantor",
    })
    .await?;
    let server = create!(ComputeNode {
        name: "web-1",
        category: ComputeCategory::Host
    })
    .await?;
    let domain = create!(Domain { name: "example.com" }).await?;
    let (server_key, domain_key) = (EntityKey::from(&server), EntityKey::from(&domain));
    let http = service(&review(
        &[server_key, EntityType::Domain.key(999)],
        vec![
            change(server_key, "provider_id", EntityKey::from(&provider)),
            change(domain_key, "registered_at", EntityKey::from(&provider)),
            // None of these are possible...
            change(server_key, "provider_id", domain_key),
            change(server_key, "host_type", "spaceship"),
            change(server_key, "slug", "web"),
            change(server_key, "name", "web-1"),
            change(domain_key, "runs_on", server_key),
            change(EntityType::App.key(999), "tier", 1),
        ],
    ));

    app.post("/ai-connections")
        .json(connection("AI kantor", "right-key"))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    let connection = AiConnection::query().first_or_fail().await?;
    app.post("/evaluations")
        .json(json!({ "ai_connection_id": connection.id }))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    http.assert_sent(|request| {
        let question = request.json::<Value>().unwrap_or_default().to_string();

        question.contains("web-1") && question.contains("Contoh Cloud") && !question.contains("lemari kantor")
    });

    let evaluation = Evaluation::query().first_or_fail().await?;
    assert_eq!(evaluation.failure, None);
    assert_eq!(evaluation.status, EvaluationStatus::Succeeded);
    assert_eq!(evaluation.input_tokens, Some(1200));

    let page = app
        .get("/evaluations")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia();
    page.equals("shown_id", evaluation.id)
        .has_count("findings", 1)
        .equals("findings.0.entities", json!([server_key, domain_key]))
        .has_count("findings.0.suggestions", 2)
        .equals("findings.0.suggestions.0.field", "provider_id")
        .equals("findings.0.suggestions.0.current", Value::Null)
        .equals("findings.0.suggestions.0.value", json!(EntityKey::from(&provider)))
        .equals("findings.0.suggestions.0.is_done", false)
        .equals("findings.0.suggestions.1.field", "registered_at")
        .has_count("items", 2);

    // Someone does what was proposed, in whichever way...
    app::actions::relate(&domain, app::models::RelationType::RegisteredAt, &provider).await?;
    app.get("/evaluations")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("findings.0.suggestions.0.is_done", false)
        .equals("findings.0.suggestions.1.is_done", true)
        .has_count("items", 1);

    Ok(())
}

#[laravel::test]
async fn a_dismissed_finding_is_remembered(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let connection = linked().await?;
    let fake = InventoryReviewer::fake()
        .reply(review(&[], vec![]))
        .reply(review(&[], vec![]))
        .prevent_stray_prompts();
    let start = async || {
        app.post("/evaluations")
            .json(json!({ "ai_connection_id": connection.id }))
            .acting_as(&user)
            .await
            .assert_valid(&[]);
    };

    start().await;
    let finding = Finding::query().first_or_fail().await?;
    let url = format!("/findings/{}/dismissal", finding.id);
    app.post(&url).acting_as(&user).await.assert_redirect();
    start().await;

    fake.assert_prompted(|prompt| {
        let (_, dismissed) = prompt
            .text()
            .split_once("## Findings that the owner dismissed")
            .unwrap_or_default();

        dismissed.contains("Provider server belum cocok.")
    });

    app.delete(&url).acting_as(&user).await.assert_redirect();
    assert_eq!(Finding::find_or_fail(finding.id).await?.dismissed_at, None);

    Ok(())
}

#[laravel::test]
async fn it_is_said_why_an_ai_did_not_answer(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let connection = linked().await?;
    let _http = client::fake().with(
        "api.anthropic.com/v1/messages",
        client::response().status(400).json(json!({
            "type": "error",
            "error": { "type": "invalid_request_error", "message": "prompt is too long: 1200000 tokens > 1000000 maximum" },
        })),
    );

    app.post("/evaluations")
        .json(json!({ "ai_connection_id": connection.id }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    let evaluation = Evaluation::query().first_or_fail().await?;
    assert_eq!(evaluation.status, EvaluationStatus::Failed);
    assert!(
        evaluation
            .failure
            .is_some_and(|failure| failure.contains("terlalu besar"))
    );

    // An evaluation that is still going isn't started twice...
    create!(Evaluation {
        ai_connection_id: connection.id,
        model: "claude-opus-5-6",
        status: EvaluationStatus::Running,
        started_at: laravel::now().timestamp(),
    })
    .await?;
    app.post("/evaluations")
        .json(json!({ "ai_connection_id": connection.id }))
        .acting_as(&user)
        .await
        .assert_invalid(&["ai_connection_id"]);

    Ok(())
}

#[laravel::test]
async fn the_inventory_is_evaluated_weekly_when_asked(_app: Application) -> laravel::Result<()> {
    let fake = InventoryReviewer::fake()
        .reply(review(&[], vec![]))
        .prevent_stray_prompts();
    let mut connection = linked().await?;
    start_weekly_evaluations().await?;
    fake.assert_not_prompted();

    laravel::model::update!(connection { runs_weekly: true }).await?;
    start_weekly_evaluations().await?;
    fake.assert_prompted_times(1);

    Ok(())
}
