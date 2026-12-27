//! What runs out and what it costs, which Segera habis, the calendar of renewals, and `/api/v1/renewals` all read
//! here, so that none of them tells it differently.

use crate::graph::{CertificateExpiry, Graph, ProjectCost, SubscriptionBilling};
use crate::models::{Certificate, Lifecycle, Project, Subscription};

pub struct Renewals<'a> {
    /// Those that weren't stopped, which include the domains that are registered.
    pub subscriptions: Vec<(&'a Subscription, SubscriptionBilling)>,
    /// Those in use, whether a monitor reads them or someone wrote down when they expire.
    pub certificates: Vec<(&'a Certificate, CertificateExpiry)>,
    /// What each project pays a month, then what no project does, when there is any.
    pub costs: Vec<(Option<&'a Project>, ProjectCost)>,
}

impl Graph {
    pub fn renewals(&self) -> Renewals<'_> {
        let paths = self.paths();
        let rest = self.cost_without_project();
        let has_rest = !rest.monthly.is_empty() || !rest.unpriced.is_empty();

        Renewals {
            subscriptions: self
                .running_subscriptions()
                .map(|subscription| (subscription, self.billing(subscription)))
                .collect(),
            certificates: self
                .certificates
                .iter()
                .filter(|certificate| certificate.lifecycle != Lifecycle::Decommissioned)
                .map(|certificate| (certificate, self.certificate_expiry(certificate, &paths)))
                .collect(),
            costs: self
                .projects
                .iter()
                .map(|project| (Some(project), self.project_cost(project.id)))
                .chain(has_rest.then_some((None, rest)))
                .collect(),
        }
    }
}
