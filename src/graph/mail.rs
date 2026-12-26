use laravel::time::Timestamp;
use serde::Serialize;

use crate::graph::Graph;
use crate::models::{Domain, Provider, RelationType};
use crate::sources::{MailRecords, MailServer};
use crate::support::mail_services::MailService;
use crate::support::zones::registrable_domain;

/// Which places the email of a domain passes until someone can read it.
#[derive(Clone, Debug, Serialize)]
pub struct MailRoute<'a> {
    pub dns_host: Option<String>,
    /// Where email arrives, first choice first.
    pub arrivals: Vec<String>,
    /// Where it can be read, or `None` when that isn't known.
    pub mailbox: Option<String>,
    /// Whether it's passed on from where it arrives to the mailbox.
    pub is_detour: bool,
    pub records: &'a MailRecords,
    pub checked_at: Timestamp,
    /// The service that sends email for the domain, if it's a known one.
    #[serde(skip)]
    pub sender: Option<&'static MailService>,
}

impl Graph {
    /// Where the email of a domain goes, or `None` when that wasn't looked up yet.
    pub fn mail_route(&self, domain: &Domain) -> Option<MailRoute<'_>> {
        let check = self.mail_checks.iter().find(|check| check.domain_id == domain.id)?;
        let records = &check.records;
        let care = self.domain_care(domain);

        let recorded = self
            .related(domain, RelationType::MailAt)
            .find_map(|key| self.find::<Provider>(key.id));
        let recorded_service = recorded.and_then(|provider| MailService::of_provider(&provider.name));
        let arrival = records.servers.first();
        let arrival_service = arrival.and_then(|server| MailService::of_host(&server.host));
        let is_relayed = arrival_service.is_some_and(|service| service.is_relay);
        let own_service = arrival_service.filter(|service| !service.is_relay);

        let mut arrivals: Vec<String> = Vec::new();
        for server in &records.servers {
            let place = self.mail_place(server, domain);

            if !arrivals.contains(&place) {
                arrivals.push(place);
            }
        }

        Some(MailRoute {
            dns_host: care
                .dns_host
                .or_else(|| Some(registrable_domain(records.nameservers.first()?)?.to_owned())),
            arrivals,
            mailbox: recorded
                .map(|provider| provider.name.clone())
                .or_else(|| own_service.map(|service| service.name.to_owned())),
            is_detour: is_relayed
                || (arrival.is_some() && recorded_service.is_some_and(|service| Some(service) != own_service)),
            records,
            checked_at: check.checked_at,
            sender: recorded_service.or(own_service),
        })
    }

    /// Who runs a mail server, as well as that can be told from its name and address.
    fn mail_place(&self, server: &MailServer, domain: &Domain) -> String {
        if let Some(service) = MailService::of_host(&server.host) {
            return service.name.to_owned();
        }

        server
            .addresses
            .iter()
            .find_map(|address| self.server_near(address, domain))
            .map(|server| server.name.clone())
            .or_else(|| registrable_domain(&server.host).map(str::to_owned))
            .unwrap_or_else(|| server.host.clone())
    }
}
