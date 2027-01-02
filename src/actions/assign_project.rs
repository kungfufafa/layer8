use laravel::db::{self, col};
use laravel::lang;

use crate::actions::relate::relate_unsettled;
use crate::graph::Excerpt;
use crate::models::{Change, ChangeAction, EntityKey, EntityType, Ip, Project, Relation, RelationType};

/// Moves entities to a project, replacing the projects they were in, and returns the project's name.
pub async fn assign_project(project: &Project, entities: &[EntityKey]) -> laravel::Result<String> {
    db::transaction(async |_| {
        let items: Vec<EntityKey> = entities.iter().copied().chain([project.into()]).collect();
        let before = Excerpt::of(&items).await?;
        let project_name = before.label(project.into());
        let addresses: Vec<u64> = entities
            .iter()
            .filter(|entity| entity.entity_type == EntityType::Ip)
            .map(|entity| entity.id)
            .collect();

        Box::pin(Ip::moving(Some(col("id").is_in(&addresses)), "relation", async {
            for &entity in entities {
                Relation::query()
                    .filter(Relation::rel_type.eq(RelationType::BelongsToProject))
                    .filter(Relation::from_type.eq(entity.entity_type) & Relation::from_id.eq(entity.id))
                    .delete()
                    .await?;
                relate_unsettled(entity, RelationType::BelongsToProject, project.into()).await?;
            }

            Ok(())
        }))
        .await?;

        let after = Excerpt::of(&items).await?;

        for &entity in entities {
            let diff = before.diff(&after, entity);

            if diff.is_empty() {
                continue;
            }

            let summary = lang::get!(
                ":name was moved to :project.",
                name = before.label(entity),
                project = project_name
            );
            Change::record_diff(entity, ChangeAction::AssignProject, summary, diff).await?;
        }

        Ok(project_name)
    })
    .await
}
