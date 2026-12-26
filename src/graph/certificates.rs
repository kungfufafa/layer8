use laravel::time::civil::Date;
use serde::Serialize;

use crate::graph::billing::split_list;
use crate::graph::paths::covers_host;
use crate::graph::{ExpiryBucket, Graph, Path};
use crate::models::{Certificate, EntityKey, EntityType, Lifecycle, Monitor};

/// When a certificate expires, by the monitor that reads it or else by what someone wrote down.
#[derive(Clone, Debug, Serialize)]
pub struct CertificateExpiry {
    pub expires_on: Option<Date>,
    pub days_left: Option<i64>,
    pub bucket: ExpiryBucket,
    /// The subdomain whose monitor reads the certificate itself.
    pub watched_by: Option<EntityKey>,
}

impl Graph {
    pub fn certificate_expiry(&self, certificate: &Certificate, paths: &[Path]) -> CertificateExpiry {
        let watch = self.watch_of(certificate, paths);
        let expires_on = match watch {
            Some((_, monitor)) => monitor
                .certificate_expires_at
                .and_then(|expiry| Some(expiry.in_tz("UTC").ok()?.date())),
            None => certificate.expires_at,
        };
        let days_left = expires_on.map(|date| self.days_left(date));

        CertificateExpiry {
            expires_on,
            days_left,
            bucket: ExpiryBucket::of(days_left),
            watched_by: watch.map(|(subdomain, _)| subdomain),
        }
    }

    /// The monitor that reads a certificate itself: of a host that it's for, which visitors reach at its
    /// listener first, and still checked. A provider in front of that shows them its own certificate instead...
    fn watch_of(&self, certificate: &Certificate, paths: &[Path]) -> Option<(EntityKey, &Monitor)> {
        let hostnames = split_list(&certificate.hostnames);
        let now = laravel::now().timestamp();

        paths
            .iter()
            .filter(|path| path.listeners.first() == Some(&certificate.listener_id))
            .filter(|path| hostnames.iter().any(|name| covers_host(name, &path.host)))
            .filter(|path| !self.is_proxied(path.subdomain_id))
            .find_map(|path| {
                let subdomain = EntityType::Subdomain.key(path.subdomain_id);
                let monitor = self.monitor_of(subdomain).filter(|monitor| {
                    !monitor.is_paused && monitor.certificate_expires_at.is_some() && monitor.was_checked_recently(now)
                })?;

                Some((subdomain, monitor))
            })
    }

    fn is_proxied(&self, subdomain_id: u64) -> bool {
        self.dns_records.iter().any(|record| {
            record.subdomain_id == subdomain_id
                && record.lifecycle != Lifecycle::Decommissioned
                && record.proxied == Some(true)
        })
    }
}
