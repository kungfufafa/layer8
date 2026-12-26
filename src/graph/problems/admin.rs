use serde::Serialize;
use serde_json::{Map, Value};

use super::{ProblemCode, SelfBackupState, Severity};
use crate::graph::Graph;

/// A problem with something that isn't an item of the inventory, such as Layer8's own backups. Only admins
/// hear about these, because only they may fix them.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AdminProblem {
    pub code: ProblemCode,
    pub severity: Severity,
    /// What it's about, such as `layer8:self_backup`, which alerts remember it by.
    pub subject: String,
    pub label: String,
    pub values: Map<String, Value>,
}

/// Everything that admins need to hear about and that isn't in the inventory.
pub async fn admin_problems(graph: &Graph) -> laravel::Result<Vec<AdminProblem>> {
    Ok(SelfBackupState::load().await?.problems(graph))
}
