use super::{Findings, ProblemCode, Severity};
use crate::graph::Said;
use crate::models::{CopyStatus, DataStore};

impl Findings<'_> {
    /// A second copy that failed every try, which is a problem apart from the backup that it copies: that
    /// one is there, but only once.
    pub(super) fn check_copies(&mut self) {
        let graph = self.graph;

        for plan in graph
            .backup_plans
            .iter()
            .filter(|plan| plan.copy_destination_id.is_some())
        {
            let Some(store) = graph.find::<DataStore>(plan.data_store_id) else {
                continue;
            };
            let latest = graph
                .finished_copies
                .iter()
                .find(|copy| copy.backup_plan_id == Some(plan.id));

            if let Some(copy) = latest.filter(|copy| copy.status == CopyStatus::Failed) {
                let failure = copy.failure.as_deref().unwrap_or_default();
                self.add(Severity::Error, ProblemCode::BackupCopyFailed, store)
                    .with("reason", Said::copy_failure(copy.id, failure));
            }
        }
    }
}
