use laravel::lang;
use serde_json::{Map, Value, json};

use super::AdminProblem;
use crate::graph::{Graph, ProblemCode, Severity};
use crate::models::{BackupStatus, SelfBackup, SelfBackupPlan};

/// Where the backups of Layer8 itself stand, which are no part of the inventory.
pub struct SelfBackupState {
    pub plan: Option<SelfBackupPlan>,
    latest: Option<SelfBackup>,
    /// The latest one that is over.
    finished: Option<SelfBackup>,
}

impl SelfBackupState {
    pub async fn load() -> laravel::Result<Self> {
        Ok(Self {
            plan: SelfBackupPlan::current().await?,
            latest: SelfBackup::latest().await?,
            finished: SelfBackup::latest_finished().await?,
        })
    }

    /// What is wrong with them, in the codes of clients' backups.
    pub fn problems(&self, graph: &Graph) -> Vec<AdminProblem> {
        let mut problems = Vec::new();

        if self.plan.is_none() {
            return problems;
        }

        let finished = self.finished.as_ref();

        if let Some(failure) = finished.and_then(|backup| backup.failure.as_deref()) {
            problems.push(problem(
                ProblemCode::BackupFailed,
                Map::from_iter([("reason".to_owned(), json!(failure))]),
            ));
        }

        if self.is_overdue(graph) {
            let running = self.running();

            problems.push(problem(
                ProblemCode::BackupOverdue,
                Map::from_iter([
                    ("is_running".to_owned(), json!(running.is_some())),
                    (
                        "since".to_owned(),
                        json!(running.or(finished).map(|backup| backup.started_at)),
                    ),
                ]),
            ));
        }

        problems
    }

    pub fn is_overdue(&self, graph: &Graph) -> bool {
        let Some(plan) = &self.plan else {
            return false;
        };

        if let Some(running) = self.running() {
            return running.should_be_finished();
        }

        self.finished
            .as_ref()
            .zip(graph.scheduled_since())
            .and_then(|(finished, since)| plan.is_overdue(finished, since).ok())
            .unwrap_or(false)
    }

    fn running(&self) -> Option<&SelfBackup> {
        self.latest
            .as_ref()
            .filter(|backup| backup.status == BackupStatus::Running)
    }
}

fn problem(code: ProblemCode, values: Map<String, Value>) -> AdminProblem {
    AdminProblem {
        code,
        severity: Severity::Error,
        subject: "layer8:self_backup".to_owned(),
        label: lang::get!("Layer8's own database"),
        values,
    }
}
