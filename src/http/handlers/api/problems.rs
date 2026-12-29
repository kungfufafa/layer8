pub mod words;

use laravel::prelude::*;
use serde_json::{Value, json};

use crate::graph::{Graph, Interruption, Part, ProblemCode, Severity, admin_problems};
use crate::http::handlers::api::{self, Params};
use crate::models::{Clearance, EntityType, Role};

/// Where `docs/masalah.md` tells what each code means and how it is solved.
pub const RUNBOOK: &str = "https://github.com/kungfufafa/layer8/blob/main/docs/masalah.md";

/// What Masalah shows: the problems of items, for an admin also those of the installation itself, and
/// what keeps Layer8 from staying up to date.
pub async fn index(request: Request) -> laravel::Result<Json<Value>> {
    let params = Params::of(&request, &["client"])?;
    let graph = api::graph(params.get("client")).await?;
    let installation = match Clearance::current()?.role {
        Role::Admin => admin_problems(&graph).await?,
        Role::Editor | Role::Viewer => Vec::new(),
    };

    let of_items = graph.problems(&graph.paths()).into_iter().map(|problem| {
        let values = problem.values.to_map();
        let words = words::of(
            problem.code,
            problem.entity.entity_type,
            &problem.label,
            problem.host(),
            &values,
            problem.has_hidden_cause,
        );
        let since = values.get("since").filter(|_| !problem.has_hidden_cause);

        told(
            problem.code,
            problem.severity,
            api::pointer(&graph, problem.entity),
            words,
            since,
            problem.runbook_url.as_deref(),
            problem.incident_url.as_deref(),
        )
    });
    let of_installation = installation.iter().map(|problem| {
        let words = words::of_installation(problem.code, &problem.label, &problem.values);

        told(
            problem.code,
            problem.severity,
            Value::Null,
            words,
            problem.values.get("since"),
            None,
            None,
        )
    });

    Ok(Json(json!({
        "problems": of_items.chain(of_installation).collect::<Vec<_>>(),
        "interruptions": graph.interruptions().iter().map(|cut| interruption(&graph, cut)).collect::<Vec<_>>(),
    })))
}

pub fn code_name(code: ProblemCode) -> String {
    json!(code).as_str().unwrap_or_default().to_owned()
}

fn told(
    code: ProblemCode,
    severity: Severity,
    item: Value,
    words: words::Words,
    since: Option<&Value>,
    runbook_url: Option<&str>,
    incident_url: Option<&str>,
) -> Value {
    json!({
        "code": code,
        "severity": severity,
        "item": item,
        "title": words.title,
        "text": words.text,
        "since": since.filter(|since| since.is_string()),
        "runbook": format!("{RUNBOOK}#{}", code_name(code)),
        "runbook_url": runbook_url,
        "incident_url": incident_url,
    })
}

fn interruption(graph: &Graph, cut: &Interruption) -> Value {
    let (about, name, item, source, failure, links) = match cut.part {
        Part::Process { process } => (
            "process",
            json!(process),
            Value::Null,
            Value::Null,
            Value::Null,
            Default::default(),
        ),
        Part::Account {
            name, source, failure, ..
        } => (
            "account",
            json!(name),
            Value::Null,
            json!(source),
            json!(failure),
            Default::default(),
        ),
        Part::Server { id, name, failure } => {
            let key = EntityType::ComputeNode.key(id);
            (
                "server",
                json!(name),
                api::pointer(graph, key),
                Value::Null,
                json!(failure),
                graph.operational_links(key),
            )
        }
    };

    json!({
        "about": about,
        "name": name,
        "item": item,
        "source": source,
        "failure": failure,
        "since": cut.since,
        "runbook_url": links.runbook_url,
        "incident_url": links.incident_url,
    })
}
