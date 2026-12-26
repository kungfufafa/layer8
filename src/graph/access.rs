//! What one person sees of the inventory, and what they may change.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use laravel::lang;
use laravel::validation::invalid;

use crate::graph::{Comparison, Graph, Problem};
use crate::models::{Access, EntityKey, EntityType, Limits, Project};

/// Who sees what of a whole graph, for someone who doesn't see every client.
pub struct Scope<'a> {
    graph: &'a Graph,
    /// The chosen projects, and every project of the chosen clients.
    projects: BTreeSet<u64>,
    /// The chosen clients, and the clients of the allowed projects.
    clients: BTreeSet<u64>,
    visible: HashSet<EntityKey>,
}

impl Graph {
    /// The inventory as the person of this request may see it.
    pub async fn visible() -> laravel::Result<Self> {
        Self::load_for(&Access::current()?).await
    }

    pub async fn load_for(access: &Access) -> laravel::Result<Self> {
        // The future of a whole load is large, and handlers that await several of them inline run out
        // of stack in debug builds...
        let graph = Box::pin(Self::load()).await?;

        Ok(match &access.limits {
            Some(limits) => graph.part(limits),
            None => graph,
        })
    }

    pub fn sees_everything(&self) -> bool {
        self.whole.is_none()
    }

    pub fn scope(&self, limits: &Limits) -> Scope<'_> {
        let projects: BTreeSet<u64> = self
            .projects
            .iter()
            .filter(|project| limits.clients.contains(&project.client_id) || limits.projects.contains(&project.id))
            .map(|project| project.id)
            .collect();
        let clients = self
            .projects
            .iter()
            .filter(|project| projects.contains(&project.id))
            .map(|project| project.client_id)
            .chain(limits.clients.iter().copied())
            .collect();
        let mut scope = Scope {
            graph: self,
            projects,
            clients,
            visible: HashSet::new(),
        };
        scope.visible = self.keys().filter(|key| scope.shows(*key)).collect();

        scope
    }

    /// Only what someone with these limits sees, with the whole graph kept inside to tell which
    /// problems are true.
    fn part(self, limits: &Limits) -> Self {
        let whole = Arc::new(self);
        let scope = whole.scope(limits);
        let sees = |key: EntityKey| scope.sees(key);
        let mut part = (*whole).clone();

        part.retain_entities(&scope.visible);
        part.relations
            .retain(|relation| sees(relation.from_key()) && sees(relation.to_key()));
        part.attachments
            .retain(|attachment| sees(attachment.policy_key()) && sees(attachment.target_key()));
        part.field_meta
            .retain(|meta| sees(meta.entity_type.key(meta.entity_id)));
        part.backup_plans.retain(|plan| {
            sees(EntityType::DataStore.key(plan.data_store_id))
                && sees(EntityType::ComputeNode.key(plan.compute_node_id))
        });
        let plans: HashSet<u64> = part.backup_plans.iter().map(|plan| plan.id).collect();
        for backups in [
            &mut part.running_backups,
            &mut part.finished_backups,
            &mut part.tested_backups,
        ] {
            backups.retain(|backup| plans.contains(&backup.backup_plan_id));
        }
        part.monitors.retain(|monitor| monitor.entity().is_some_and(sees));
        part.mail_checks
            .retain(|check| sees(EntityType::Domain.key(check.domain_id)));
        part.zone_checks
            .retain(|check| sees(EntityType::Domain.key(check.domain_id)));
        // What an account lists and what a shared server runs belong to every client at once...
        part.accounts.clear();
        part.connections
            .retain(|connection| scope.may_change(EntityType::ComputeNode.key(connection.compute_node_id)));
        part.ignored.clear();
        part.connect();
        part.whole = Some(whole);

        part
    }

    /// Keeps the problems of a part that are problems of the whole graph too, in the words of the part,
    /// which only names what its person sees.
    pub(super) fn keep_true(&self, problems: &mut Vec<Problem>) {
        let Some(whole) = &self.whole else { return };
        let truth: HashSet<_> = whole
            .problems(&whole.paths())
            .into_iter()
            .map(|problem| (problem.code, problem.entity, problem.host))
            .collect();

        problems.retain(|problem| truth.contains(&(problem.code, problem.entity, problem.host.clone())));
    }

    /// The comparison of the whole graph, with only what the person of a part sees.
    pub(super) fn whole_comparison(&self) -> Option<Comparison> {
        let whole = self.whole.as_ref()?;
        let sees = |key: &EntityKey| self.row(*key).is_some();
        let mut comparison = whole.compare();

        comparison
            .differences
            .retain(|difference| difference.entity.as_ref().is_some_and(sees));
        comparison.confirmed.retain(|key, _| sees(key));
        comparison.reports.retain(|(key, _), _| sees(key));

        Some(comparison)
    }

    /// The parents that an entity's own columns point at.
    fn parents(&self, key: EntityKey) -> Vec<EntityKey> {
        let Some(row) = self.row(key) else { return Vec::new() };

        EntityType::all()
            .flat_map(|parent| {
                parent
                    .children()
                    .into_iter()
                    .filter(|child| child.entity_type == key.entity_type)
                    .filter_map(move |child| Some(parent.key(row[child.foreign_key].as_u64()?)))
            })
            .collect()
    }

    fn children_of(&self, key: EntityKey) -> impl Iterator<Item = EntityKey> + '_ {
        let children = key.entity_type.children();

        self.edges_to(key)
            .filter(move |edge| children.iter().any(|child| edge.is_from(child)))
            .map(|edge| edge.from)
    }
}

impl Scope<'_> {
    pub fn sees(&self, key: EntityKey) -> bool {
        self.visible.contains(&key)
    }

    /// Whether every project of an item is allowed, and changing or deleting it touches nothing
    /// that the person doesn't see.
    pub fn may_change(&self, key: EntityKey) -> bool {
        let projects = self.graph.effective_projects(key).ids;

        self.sees(key)
            && !projects.is_empty()
            && projects.iter().all(|id| self.projects.contains(id))
            && self
                .graph
                .edges_from(key)
                .chain(self.graph.edges_to(key))
                .all(|edge| self.sees(edge.from) && self.sees(edge.to))
            && self.graph.children_of(key).all(|child| self.may_change(child))
    }

    fn shows(&self, key: EntityKey) -> bool {
        self.shows_by_project(key) && self.graph.parents(key).into_iter().all(|parent| self.shows(parent))
    }

    /// Environments, teams, and people can't belong to a project. A provider without a project of its
    /// own, such as a registrar, is shared the same way: hiding it would hide every item that points at it.
    fn shows_by_project(&self, key: EntityKey) -> bool {
        match key.entity_type {
            EntityType::Client => self.clients.contains(&key.id),
            EntityType::Project => self.projects.contains(&key.id),
            EntityType::Environment | EntityType::Team | EntityType::Person => true,
            EntityType::Provider if self.graph.direct_projects(key).is_empty() => true,
            _ => {
                let effective = self.graph.effective_projects(key);
                // An item inherits the projects of every client on a shared server...
                let is_of_seen_clients = !effective.inherited
                    || effective.ids.iter().all(|&id| {
                        self.graph
                            .find::<Project>(id)
                            .is_some_and(|project| self.clients.contains(&project.client_id))
                    });

                is_of_seen_clients && effective.ids.iter().any(|id| self.projects.contains(id))
            }
        }
    }
}

/// Refuses what would leave items that a person with limits just saved outside of what they see.
pub async fn ensure_within_access(keys: &[EntityKey]) -> laravel::Result<()> {
    let Some(limits) = Access::current()?.limits else {
        return Ok(());
    };
    let graph = Box::pin(Graph::load()).await?;
    let scope = graph.scope(&limits);

    if !keys.iter().all(|key| scope.may_change(*key)) {
        invalid!(projects => lang::get!("This would be outside the clients you may see. Choose one of your projects."));
    }

    Ok(())
}
