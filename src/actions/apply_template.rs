use laravel::db;
use laravel::lang;
use laravel::model::create;

use crate::actions::relate;
use crate::graph::{Graph, diff, ensure_within_access};
use crate::models::{
    App, Change, ChangeAction, ComputeNode, Deployment, EntityKey, Environment, HopListener, HopRule, Project,
    RelationType, StackTemplate, Workload,
};
use crate::rules::HostName;

#[laravel::input]
#[validate(authenticated)]
pub struct TemplateInput {
    #[transform(lowercase)]
    #[validate(max_length(253), HostName, label = "service name")]
    service_name: String,
    #[validate(exists(Environment::id), label = "environment")]
    environment_id: u64,
    #[validate(max_length(255))]
    location: Option<String>,
    #[validate(exists(Project::id), label = "project")]
    project_id: Option<u64>,
    #[validate(exists(ComputeNode::id), label = "server")]
    compute_node_id: Option<u64>,
    #[validate(exists(HopListener::id), label = "listener")]
    listener_id: Option<u64>,
    #[validate(
        min_value(1).message("Enter a port between 1 and 65535."),
        invalid = "Enter a port between 1 and 65535."
    )]
    listen_port: Option<u16>,
}

/// Adds an app with its deployment, workloads, and routing in one go.
pub async fn apply_template(template: &StackTemplate, input: &TemplateInput) -> laravel::Result<Change> {
    db::transaction(async |_| {
        let before = Graph::load().await?;
        let kind = |name: &str| template.definition[name].as_str().map(str::to_owned);
        let creates_worker = template.definition["creates"]
            .as_array()
            .is_some_and(|roles| roles.iter().any(|role| role == "worker"));

        let app = create!(App {
            service_name: &input.service_name,
            framework_kind: kind("framework_kind"),
        })
        .await?;
        let deployment = create!(Deployment {
            app: &app,
            environment_id: input.environment_id,
            location: input.location.clone(),
        })
        .await?;
        let mut made = vec![EntityKey::from(&app), EntityKey::from(&deployment)];

        if let Some(id) = input.project_id {
            let project = Project::find_or_fail(id).await?;
            relate(&app, RelationType::BelongsToProject, &project).await?;
        }

        for role in ["web", "worker"].into_iter().take(1 + usize::from(creates_worker)) {
            let workload = create!(Workload {
                deployment: &deployment,
                role,
                runtime_category: "runtime",
                runtime_kind: kind("runtime_kind")
                    .or_else(|| kind("framework_kind"))
                    .unwrap_or_default(),
                listen_port: input.listen_port.filter(|_| role == "web"),
            })
            .await?;
            made.push(EntityKey::from(&workload));

            if let Some(id) = input.compute_node_id {
                let server = ComputeNode::find_or_fail(id).await?;
                relate(&workload, RelationType::RunsOn, &server).await?;
            }

            if role == "web" && input.listener_id.is_some() {
                let rule = create!(HopRule {
                    listener_id: input.listener_id.unwrap_or_default(),
                    match_host: &input.service_name,
                    target_workload: &workload,
                    target_port: input.listen_port,
                })
                .await?;
                made.push(EntityKey::from(&rule));
            }
        }

        let after = Graph::load().await?;
        ensure_within_access(&after, &made)?;

        let summary = lang::get!(
            ":name was created from the template :template.",
            name = app.service_name,
            template = template.name
        );
        let entity = (&app).into();

        Change::record_diff(
            entity,
            ChangeAction::ApplyTemplate,
            summary,
            diff(&before, &after, entity),
        )
        .await
    })
    .await
}
