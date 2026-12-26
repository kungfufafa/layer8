use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::graph::{Graph, ProblemCode, Severity};
use crate::models::{BackupStatus, SelfBackup};

/// A problem with the backups of Layer8 itself, which is about nothing in the inventory, so only admins
/// see it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SelfBackupProblem {
    pub code: ProblemCode,
    pub severity: Severity,
    pub values: Map<String, Value>,
}

impl Graph {
    /// What is wrong with the backups of Layer8 itself, in the codes of clients' backups.
    pub fn self_backup_problems(&self) -> Vec<SelfBackupProblem> {
        let mut problems = Vec::new();

        if self.self_backup_plan.is_none() {
            return problems;
        }

        let finished = self.finished_self_backup.as_ref();

        if let Some(failure) = finished.and_then(|backup| backup.failure.as_deref()) {
            problems.push(SelfBackupProblem {
                code: ProblemCode::BackupFailed,
                severity: Severity::Error,
                values: Map::from_iter([("reason".to_owned(), json!(failure))]),
            });
        }

        if self.is_self_backup_overdue() {
            let running = self.running_self_backup();

            problems.push(SelfBackupProblem {
                code: ProblemCode::BackupOverdue,
                severity: Severity::Error,
                values: Map::from_iter([
                    ("is_running".to_owned(), json!(running.is_some())),
                    (
                        "since".to_owned(),
                        json!(running.or(finished).map(|backup| backup.started_at)),
                    ),
                ]),
            });
        }

        problems
    }

    pub fn is_self_backup_overdue(&self) -> bool {
        let Some(plan) = &self.self_backup_plan else {
            return false;
        };

        if let Some(running) = self.running_self_backup() {
            return running.should_be_finished();
        }

        self.finished_self_backup
            .as_ref()
            .zip(self.scheduled_since())
            .and_then(|(finished, since)| plan.is_overdue(finished, since).ok())
            .unwrap_or(false)
    }

    fn running_self_backup(&self) -> Option<&SelfBackup> {
        self.latest_self_backup
            .as_ref()
            .filter(|backup| backup.status == BackupStatus::Running)
    }
}
