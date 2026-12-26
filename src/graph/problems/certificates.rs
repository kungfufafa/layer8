use super::{CRITICAL_DAYS, Findings, ProblemCode, Severity};
use crate::graph::Path;

impl Findings<'_> {
    /// Certificates that no monitor reads, which someone renews by hand before the date they wrote down.
    /// One that renews by itself only matters once that date passed.
    pub(super) fn check_certificates(&mut self, paths: &[Path]) {
        let graph = self.graph;

        for certificate in &graph.certificates {
            let expiry = graph.certificate_expiry(certificate, paths);
            let Some(days) = expiry.days_left.filter(|_| expiry.watched_by.is_none()) else {
                continue;
            };
            let renews_by_itself = certificate.auto_renew == Some(true) && days >= 0;

            if days > graph.expiry_warn_days || renews_by_itself {
                continue;
            }

            let severity = if days <= CRITICAL_DAYS {
                Severity::Error
            } else {
                Severity::Warning
            };
            self.add(severity, ProblemCode::CertificateRenewalDue, certificate)
                .with("days", days);
        }
    }
}
