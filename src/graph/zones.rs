//! What every record in the DNS of a domain is for, which ones get in each other's way, and which ones
//! are left over from before.

use std::collections::{BTreeSet, HashSet};

use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::graph::{Graph, Path, StepNote};
use crate::models::{Domain, Lifecycle, LinkedAccount, MonitorStatus, Provider, RelationType};
use crate::sources::{SpfFault, ZoneRecord, has_key, proves_ownership};
use crate::support::mail_services::{CPANEL_DKIM, MailService};
use crate::support::spf::{self, SpfTerm, has_version, is_spf};

/// How long something doesn't answer before its record may be left over.
const LONG_DOWN_DAYS: i64 = 7;

/// How many aliases in a row are followed.
const MAX_ALIASES: usize = 8;

/// Where programs look up the settings for the mailboxes of a domain.
const SETUP_HOSTS: [&str; 2] = ["autoconfig", "autodiscover"];
const SETUP_SERVICES: [&str; 11] = [
    "_autodiscover",
    "_caldav",
    "_caldavs",
    "_carddav",
    "_carddavs",
    "_imap",
    "_imaps",
    "_pop3",
    "_pop3s",
    "_submission",
    "_submissions",
];

const MAIL_HOSTS: [&str; 5] = ["mail", "smtp", "imap", "pop", "pop3"];

/// Shortcuts to the control panel of a hosting package.
const PANEL_HOSTS: [&str; 6] = ["cpanel", "ftp", "webdisk", "whm", "cpcalendars", "cpcontacts"];
/// Those that people with a mailbox there use on their phone.
const CALENDAR_HOSTS: [&str; 2] = ["cpcalendars", "cpcontacts"];

/// Names that a certificate authority looks at once, before it gives out a certificate.
const TEMPORARY_PROOFS: [&str; 2] = ["_acme-challenge", "_cpanel-dcv-test-record"];
const TEMPORARY_PROOF_TARGETS: [&str; 2] = [".comodoca.com", ".sectigo.com"];

/// What services ask to put in DNS to prove who a domain belongs to, before they give it mailboxes.
const MAIL_PROOFS: [(&str, &str); 4] = [
    ("ms=", "Microsoft 365"),
    ("zoho-verification=", "Zoho"),
    ("protonmail-verification=", "Proton"),
    ("apple-domain=", "iCloud"),
];

#[derive(Clone, Debug, Serialize)]
pub struct ZoneReview<'a> {
    /// Where the records can be changed, or `None` when they were only looked up in public DNS.
    #[serde(skip)]
    pub account: Option<&'a LinkedAccount>,
    pub mail: MailHome,
    pub records: Vec<ReviewedRecord<'a>>,
    pub findings: Vec<ZoneFinding>,
    pub checked_at: Timestamp,
}

/// Where the mailboxes of a domain are.
#[derive(Clone, Debug, Serialize)]
pub struct MailHome {
    /// `None` when the domain receives no email, or when only a person can tell which choice is right.
    pub place: Option<&'static str>,
    pub choices: Vec<&'static str>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReviewedRecord<'a> {
    pub key: String,
    #[serde(flatten)]
    pub record: &'a ZoneRecord,
    pub purpose: Purpose,
    /// What it leads to or belongs to, if that's known.
    pub about: Option<String>,
    pub is_editable: bool,
    /// Set when someone said that it has to stay.
    pub kept_id: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Host,
    MailServer,
    MailHost,
    MailSetup,
    Webmail,
    Panel,
    SenderList,
    SenderKey,
    SenderPolicy,
    Proof,
    CertificateProof,
    CertificateRule,
    Nameserver,
    Service,
    Other,
}

/// One thing that is wrong with the DNS of a domain, and which records to remove and add to settle it.
#[derive(Clone, Debug, Serialize)]
pub struct ZoneFinding {
    pub code: ZoneIssue,
    pub kind: IssueKind,
    /// The names that explain it, such as the servers that records lead to.
    pub about: Vec<String>,
    pub faults: Vec<ListFault>,
    /// The keys of the records that should go.
    pub remove: Vec<String>,
    pub add: Vec<ZoneRecord>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum IssueKind {
    /// Settings that contradict each other.
    Conflict,
    Missing,
    /// Certainly not used anymore.
    Useless,
    /// Probably not used anymore, but only a person can tell.
    Unsure,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ZoneIssue {
    MailSplit,
    MailVerification,
    MailSetupElsewhere,
    MailSetupUnused,
    OldWebmail,
    MailHostUnused,
    /// The hosting server keeps email that belongs to the mail servers in DNS.
    HostingKeepsMail,
    PanelHosts,
    OldHosting,
    KeyRevoked,
    KeyUnused,
    KeyOfHosting,
    SpfBroken,
    SpfMissing,
    DmarcRepeated,
    DmarcMissing,
    TemporaryProof,
    ProofUnused,
    DeadAlias,
    RetiredServer,
    NotServed,
    LongDown,
}

/// What is wrong with the list of servers that may send email.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "detail")]
pub enum ListFault {
    Repeated,
    /// A text that was meant to be a record of its own.
    Glued(String),
    InvalidTerm(String),
    EmptyInclude(String),
    MissingSender(&'static str),
    OldSender(&'static str),
}

/// Who runs the mailboxes of a domain.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Service(&'static MailService),
    /// Any other mail server, such as the one that comes with a hosting package.
    Server,
}

impl Place {
    fn of_host(host: &str) -> Self {
        MailService::of_host(host).map_or(Self::Server, Self::Service)
    }

    fn name(self) -> &'static str {
        match self {
            Self::Service(service) => service.name,
            Self::Server => "server",
        }
    }

    fn service(self) -> Option<&'static MailService> {
        match self {
            Self::Service(service) => Some(service),
            Self::Server => None,
        }
    }
}

struct Reviewer<'a> {
    graph: &'a Graph,
    domain: &'a Domain,
    zone: &'a str,
    records: &'a [ZoneRecord],
    is_complete: bool,
    has_mail: bool,
    /// Whose mailboxes everything should be set up for, when that's certain.
    home: Option<Place>,
    /// The records that nothing has to happen to anymore.
    settled: HashSet<String>,
    findings: Vec<ZoneFinding>,
}

impl Graph {
    /// Judges every record of a domain, or returns `None` when its DNS wasn't read yet. A `mailbox` settles
    /// where email belongs when the records say several things.
    pub fn review_zone(&self, domain: &Domain, mailbox: Option<&str>, paths: &[Path]) -> Option<ZoneReview<'_>> {
        let domain = self.find::<Domain>(domain.id)?;
        let check = self.zone_checks.iter().find(|check| check.domain_id == domain.id)?;
        let records = &check.records.0;
        let account = self
            .accounts
            .iter()
            .find(|account| Some(account.id) == check.linked_account_id);
        let mail_check = self.mail_checks.iter().find(|check| check.domain_id == domain.id);
        let spf = mail_check.and_then(|check| check.records.spf.as_ref());

        let mut reviewer = Reviewer {
            graph: self,
            domain,
            zone: &domain.name,
            records,
            is_complete: account.is_some(),
            has_mail: false,
            home: None,
            settled: self.ignored.keys().cloned().collect(),
            findings: Vec::new(),
        };
        let choices = reviewer.mail_places();
        reviewer.has_mail = !choices.is_empty();
        reviewer.home = reviewer.choose(&choices, mailbox);

        reviewer.check_exchanges(&choices);
        reviewer.check_routing();
        reviewer.check_setup();
        reviewer.check_spf(spf.and_then(|spf| spf.fault.as_ref()));
        reviewer.check_policy();
        reviewer.check_keys();
        reviewer.check_proofs();
        reviewer.check_targets(&check.dead_ends.0);
        reviewer.check_panel();
        reviewer.check_mail_hosts();
        reviewer.check_visits(paths);

        let mail = MailHome {
            place: reviewer.home.map(Place::name),
            choices: choices.iter().map(|place| place.name()).collect(),
        };
        let reviewed = records.iter().map(|record| reviewer.describe(record)).collect();
        let mut findings = reviewer.findings;
        findings.sort_by_key(|finding| finding.kind);

        Some(ZoneReview {
            account,
            mail,
            records: reviewed,
            findings,
            checked_at: check.checked_at,
        })
    }
}

impl<'a> Reviewer<'a> {
    /// The places that receive the domain's email, first choice first.
    fn mail_places(&self) -> Vec<Place> {
        let mut exchanges: Vec<(u16, Place)> = self
            .exchanges()
            .filter(|(_, host)| !is_verification(host))
            .filter_map(|(record, host)| {
                let (priority, _) = record.content.split_once(' ')?;

                Some((priority.parse().ok()?, Place::of_host(host)))
            })
            .collect();
        exchanges.sort_by_key(|(priority, _)| *priority);

        let mut places = Vec::new();
        for (_, place) in exchanges {
            if !places.contains(&place) {
                places.push(place);
            }
        }

        places
    }

    /// The mail servers of the domain itself.
    fn exchanges(&self) -> impl Iterator<Item = (&'a ZoneRecord, &'a str)> {
        self.at(self.zone)
            .filter(|record| record.record_type == "MX")
            .filter_map(|record| Some((record, record.target()?)))
    }

    fn choose(&self, choices: &[Place], mailbox: Option<&str>) -> Option<Place> {
        if let [only] = choices {
            return Some(*only);
        }

        let recorded = || {
            self.graph
                .related(self.domain, RelationType::MailAt)
                .find_map(|key| self.graph.find::<Provider>(key.id))
                .map(|provider| MailService::of_provider(&provider.name).map_or(Place::Server, Place::Service))
        };
        let wanted = match mailbox {
            Some(name) => choices.iter().copied().find(|place| place.name() == name),
            None => recorded(),
        };

        wanted.filter(|place| choices.contains(place))
    }

    fn at<'b>(&self, name: &'b str) -> impl Iterator<Item = &'a ZoneRecord> + use<'a, 'b> {
        self.records.iter().filter(move |record| record.name == name)
    }

    /// Everything that leads visitors or programs somewhere, with the first part of its name.
    fn hosts(&self) -> impl Iterator<Item = (&'a str, &'a ZoneRecord)> + use<'a> {
        let zone = self.zone;

        self.records
            .iter()
            .filter(|record| matches!(record.record_type.as_str(), "A" | "AAAA" | "CNAME" | "ALIAS"))
            .map(move |record| (record.label(zone), record))
    }

    fn texts(&self, name: &str, is_wanted: impl Fn(&str) -> bool) -> Vec<&'a ZoneRecord> {
        self.at(name)
            .filter(|record| record.record_type == "TXT" && is_wanted(&record.content))
            .collect()
    }

    /// The addresses that a name of this domain leads to, as far as that can be told from its own records.
    fn addresses_of(&self, name: &'a str) -> BTreeSet<&'a str> {
        let mut addresses = BTreeSet::new();
        let mut name = name;

        for _ in 0..MAX_ALIASES {
            let mut alias = None;

            for record in self.at(name) {
                match record.record_type.as_str() {
                    "A" | "AAAA" => {
                        addresses.insert(record.content.as_str());
                    }
                    "CNAME" | "ALIAS" => alias = record.target(),
                    _ => {}
                }
            }

            match alias {
                Some(target) => name = target,
                None => break,
            }
        }

        addresses
    }

    /// Whose mailboxes a setting leads to.
    fn place_of(&self, record: &'a ZoneRecord) -> Option<Place> {
        if matches!(record.record_type.as_str(), "A" | "AAAA") {
            return Some(Place::Server);
        }

        let mut target = record.target()?;

        for _ in 0..MAX_ALIASES {
            let alias = self.at(target).find(|record| record.record_type == "CNAME");

            match alias.and_then(ZoneRecord::target) {
                Some(next) => target = next,
                None => break,
            }
        }

        Some(Place::of_host(target))
    }

    /// Reports records that should go, except for those that have to stay or that go already.
    fn unneeded(&mut self, code: ZoneIssue, kind: IssueKind, about: Vec<String>, records: Vec<&ZoneRecord>) {
        let remove = self.settle(records);

        if !remove.is_empty() {
            self.find(code, kind, about, remove, Vec::new());
        }
    }

    fn settle(&mut self, records: Vec<&ZoneRecord>) -> Vec<String> {
        records
            .into_iter()
            .filter(|record| record.is_editable(self.zone))
            .map(ZoneRecord::key)
            .filter(|key| self.settled.insert(key.clone()))
            .collect()
    }

    fn find(
        &mut self,
        code: ZoneIssue,
        kind: IssueKind,
        about: Vec<String>,
        remove: Vec<String>,
        add: Vec<ZoneRecord>,
    ) {
        self.findings.push(ZoneFinding {
            code,
            kind,
            about,
            faults: Vec::new(),
            remove,
            add,
        });
    }

    fn check_exchanges(&mut self, choices: &[Place]) {
        let (proofs, exchanges): (Vec<_>, Vec<_>) = self.exchanges().partition(|(_, host)| is_verification(host));
        self.unneeded(
            ZoneIssue::MailVerification,
            IssueKind::Useless,
            Vec::new(),
            proofs.into_iter().map(|(record, _)| record).collect(),
        );

        if choices.len() < 2 {
            return;
        }

        let names = choices.iter().map(|place| place.name().to_owned()).collect();

        match self.home {
            None => self.find(ZoneIssue::MailSplit, IssueKind::Conflict, names, Vec::new(), Vec::new()),
            Some(home) => {
                let others = exchanges
                    .into_iter()
                    .filter(|(_, host)| Place::of_host(host) != home)
                    .map(|(record, _)| record)
                    .collect();
                self.unneeded(ZoneIssue::MailSplit, IssueKind::Conflict, names, others);
            }
        }
    }

    /// A hosting server that thinks it has the mailboxes never sends their email on, so that messages from
    /// the website itself get lost there.
    fn check_routing(&mut self) {
        let keeper = self.graph.hosting_that_keeps_mail(self.zone);

        if let Some(account) = keeper
            && self.home.is_some_and(|home| home != Place::Server)
        {
            let about = vec![account.name.clone()];
            self.find(
                ZoneIssue::HostingKeepsMail,
                IssueKind::Conflict,
                about,
                Vec::new(),
                Vec::new(),
            );
        }
    }

    fn check_setup(&mut self) {
        let zone = self.zone;
        let settings: Vec<&ZoneRecord> = self
            .records
            .iter()
            .filter(|record| is_mail_setup(record.label(zone)))
            .collect();

        if !self.has_mail {
            return self.unneeded(ZoneIssue::MailSetupUnused, IssueKind::Useless, Vec::new(), settings);
        }

        let Some(home) = self.mailboxes() else { return };
        let is_elsewhere = |record: &ZoneRecord| self.place_of(record).is_some_and(|place| place != home);
        let elsewhere: HashSet<&str> = settings
            .iter()
            .filter(|record| is_elsewhere(record))
            .map(|record| record.name.as_str())
            .collect();
        // A service can come with a text at the same name, such as the path to its calendars...
        let settings = settings
            .into_iter()
            .filter(|record| is_elsewhere(record) || (record.record_type == "TXT" && elsewhere.contains(&*record.name)))
            .collect();
        let webmail = self
            .hosts()
            .filter(|(label, record)| *label == "webmail" && home != Place::Server && is_elsewhere(record))
            .map(|(_, record)| record)
            .collect();

        let about = vec![home.name().to_owned()];
        self.unneeded(
            ZoneIssue::MailSetupElsewhere,
            IssueKind::Conflict,
            about.clone(),
            settings,
        );
        self.unneeded(ZoneIssue::OldWebmail, IssueKind::Conflict, about, webmail);
    }

    /// Where the mailboxes are, unless that's behind a service that only passes email on.
    fn mailboxes(&self) -> Option<Place> {
        self.home
            .filter(|home| home.service().is_none_or(|service| !service.is_relay))
    }

    fn check_spf(&mut self, fault: Option<&SpfFault>) {
        let lists = self.texts(self.zone, is_spf);
        let home = self.mailboxes();
        let service = home.and_then(Place::service);

        if lists.is_empty() {
            let from_website = self.uses_hosting_key().then_some("a");
            let sender = match home {
                Some(Place::Service(service)) => format!("include:{}", service.spf),
                Some(Place::Server) => "mx".to_owned(),
                None => return,
            };
            let terms = [Some("v=spf1"), from_website, Some(&sender), Some("~all")];
            let text = terms.into_iter().flatten().collect::<Vec<_>>().join(" ");
            let list = ZoneRecord::new(self.zone, "TXT", &text);
            let about = home.map(|home| home.name().to_owned()).into_iter().collect();

            return self.find(ZoneIssue::SpfMissing, IssueKind::Missing, about, Vec::new(), vec![list]);
        }

        if lists.iter().any(|list| self.settled.contains(&list.key())) {
            return;
        }

        let texts: Vec<&str> = lists.iter().map(|list| list.content.as_str()).collect();
        let list = SenderList::repair(&texts, fault, service);

        if list.faults.is_empty() {
            return;
        }

        let is_broken = list
            .faults
            .iter()
            .any(|fault| !matches!(fault, ListFault::OldSender(_)));
        let ttl = lists[0].ttl;
        let mut add: Vec<_> = [list.text]
            .into_iter()
            .chain(list.proofs)
            .map(|text| ZoneRecord::new(self.zone, "TXT", &text).with_ttl(ttl))
            .collect();
        let outdated = lists
            .into_iter()
            .filter(|list| !add.iter().any(|record| record.is_same(list)))
            .collect();
        let remove = self.settle(outdated);
        add.retain(|record| !self.records.iter().any(|other| other.is_same(record)));

        self.findings.push(ZoneFinding {
            code: ZoneIssue::SpfBroken,
            kind: if is_broken {
                IssueKind::Conflict
            } else {
                IssueKind::Unsure
            },
            about: Vec::new(),
            faults: list.faults,
            remove,
            add,
        });
    }

    fn check_policy(&mut self) {
        let name = format!("_dmarc.{}", self.zone);
        let mut policies = self.texts(&name, |text| has_version(text, "v=dmarc1"));
        // Receivers follow none of them when there are several, so the one that says the most stays...
        policies.sort_by_key(|record| std::cmp::Reverse(record.content.len()));

        if policies.len() > 1 {
            let about = vec![policies[0].content.clone()];
            return self.unneeded(
                ZoneIssue::DmarcRepeated,
                IssueKind::Conflict,
                about,
                policies.split_off(1),
            );
        }

        if self.has_mail && self.at(&name).next().is_none() {
            let policy = ZoneRecord::new(&name, "TXT", "v=DMARC1; p=none");
            self.find(
                ZoneIssue::DmarcMissing,
                IssueKind::Missing,
                Vec::new(),
                Vec::new(),
                vec![policy],
            );
        }
    }

    fn check_keys(&mut self) {
        let home = self.home;
        let zone = self.zone;
        // A key for any name at all says that the domain sends no email...
        let keys = self.records.iter().filter_map(|record| {
            let selector = record.label(zone).strip_suffix("._domainkey")?;

            (selector != "*").then_some((selector, record))
        });

        let mut revoked = Vec::new();
        let mut unused = Vec::new();
        let mut unsure = Vec::new();
        let mut of_hosting = Vec::new();

        for (selector, record) in keys {
            let owner = key_owner(selector, record);

            if record.record_type == "TXT" && record.content.contains("p=") && !has_key(&record.content) {
                revoked.push(record);
            } else if let Some(service) = owner {
                if home.is_some_and(|home| home != Place::Service(service)) {
                    let list = if self.allows(service) { &mut unsure } else { &mut unused };
                    list.push((service.name, record));
                }
            } else if selector == CPANEL_DKIM && home.is_some_and(|home| home != Place::Server) {
                of_hosting.push(record);
            }
        }

        self.unneeded(ZoneIssue::KeyRevoked, IssueKind::Useless, Vec::new(), revoked);

        for (kind, keys) in [(IssueKind::Useless, unused), (IssueKind::Unsure, unsure)] {
            let names: BTreeSet<_> = keys.iter().map(|(name, _)| (*name).to_owned()).collect();
            let records = keys.into_iter().map(|(_, record)| record).collect();
            self.unneeded(ZoneIssue::KeyUnused, kind, names.into_iter().collect(), records);
        }

        // The website can still send email from the hosting server, unless it isn't allowed to...
        let kind = match self.lets_hosting_send() {
            Some(true) => return,
            Some(false) => IssueKind::Useless,
            None => IssueKind::Unsure,
        };
        self.unneeded(ZoneIssue::KeyOfHosting, kind, Vec::new(), of_hosting);
    }

    fn uses_hosting_key(&self) -> bool {
        let name = format!("{CPANEL_DKIM}._domainkey.{}", self.zone);

        self.at(&name).next().is_some()
    }

    fn senders(&self) -> impl Iterator<Item = SpfTerm> {
        let lists = self.texts(self.zone, is_spf);

        lists
            .into_iter()
            .flat_map(|list| spf::terms(&list.content).map(SpfTerm::parse))
    }

    fn allows(&self, service: &MailService) -> bool {
        self.senders()
            .any(|term| term.includes().is_some_and(|domain| service.owns(domain)))
    }

    /// Whether servers of one's own may send email, or `None` when nothing says who may.
    fn lets_hosting_send(&self) -> Option<bool> {
        let terms: Vec<_> = self.senders().collect();

        (!terms.is_empty()).then(|| {
            terms.iter().any(|term| match term {
                SpfTerm::Address | SpfTerm::Lookup | SpfTerm::Include(None) => true,
                SpfTerm::Include(Some(domain)) => MailService::of_host(domain).is_none(),
                SpfTerm::All | SpfTerm::Setting | SpfTerm::Invalid => false,
            })
        })
    }

    fn check_proofs(&mut self) {
        let zone = self.zone;
        let temporary = self.records.iter().filter(|record| match record.record_type.as_str() {
            "TXT" => is_temporary(record.label(zone)),
            "CNAME" => {
                record.name.starts_with('_')
                    && TEMPORARY_PROOF_TARGETS
                        .iter()
                        .any(|suffix| record.content.ends_with(suffix))
            }
            _ => false,
        });
        let temporary = temporary.collect();
        self.unneeded(ZoneIssue::TemporaryProof, IssueKind::Useless, Vec::new(), temporary);

        if self.home.is_none() && self.has_mail {
            return;
        }

        let unused: Vec<_> = self
            .texts(zone, |text| proof_of(text).is_some())
            .into_iter()
            .filter(|record| proof_of(&record.content) != self.home.map(Place::name))
            .collect();
        let names: BTreeSet<_> = unused
            .iter()
            .filter_map(|record| proof_of(&record.content))
            .map(str::to_owned)
            .collect();
        self.unneeded(
            ZoneIssue::ProofUnused,
            IssueKind::Unsure,
            names.into_iter().collect(),
            unused,
        );
    }

    fn check_targets(&mut self, dead_ends: &[String]) {
        let dead: Vec<_> = self
            .hosts()
            .map(|(_, record)| record)
            .filter(|record| record.record_type != "A" && dead_ends.contains(&record.content))
            .collect();
        let names: BTreeSet<_> = dead.iter().map(|record| record.content.clone()).collect();
        self.unneeded(
            ZoneIssue::DeadAlias,
            IssueKind::Useless,
            names.into_iter().collect(),
            dead,
        );

        let retired: Vec<_> = self
            .hosts()
            .filter_map(|(_, record)| Some((self.graph.retired_server(&record.content)?, record)))
            .collect();
        let names: BTreeSet<_> = retired.iter().map(|(name, _)| (*name).to_owned()).collect();
        let retired = retired.into_iter().map(|(_, record)| record).collect();
        self.unneeded(
            ZoneIssue::RetiredServer,
            IssueKind::Useless,
            names.into_iter().collect(),
            retired,
        );
    }

    fn check_panel(&mut self) {
        let (panel, others): (Vec<_>, Vec<_>) = self.hosts().partition(|(label, _)| PANEL_HOSTS.contains(label));
        let in_use: BTreeSet<&str> = others
            .into_iter()
            .filter(|(label, _)| *label != "webmail" && !is_mail_setup(label) && !MAIL_HOSTS.contains(label))
            .flat_map(|(_, record)| self.addresses_of(&record.name))
            .collect();
        let keeps_calendars = self.home == Some(Place::Server);
        let panel = panel
            .into_iter()
            .filter(|(label, _)| !(keeps_calendars && CALENDAR_HOSTS.contains(label)))
            .map(|(_, record)| record);
        let (old, current): (Vec<_>, Vec<_>) = panel.partition(|record| {
            let addresses = self.addresses_of(&record.name);

            // Public DNS doesn't tell what is behind Cloudflare...
            self.is_complete
                && self.home != Some(Place::Server)
                && !in_use.is_empty()
                && !addresses.is_empty()
                && addresses.is_disjoint(&in_use)
        });

        self.unneeded(ZoneIssue::OldHosting, IssueKind::Useless, Vec::new(), old);
        self.unneeded(ZoneIssue::PanelHosts, IssueKind::Unsure, Vec::new(), current);
    }

    fn check_mail_hosts(&mut self) {
        let Some(home) = self.mailboxes().filter(|home| *home != Place::Server) else {
            return;
        };
        let unused = self
            .hosts()
            .filter(|(label, record)| MAIL_HOSTS.contains(label) && self.place_of(record) != Some(home))
            .filter(|(_, record)| {
                !self.records.iter().any(|other| {
                    let is_named = other.target() == Some(&record.name)
                        || is_spf(&other.content) && other.content.contains(&record.name);

                    is_named && !self.settled.contains(&other.key())
                })
            })
            .map(|(_, record)| record)
            .collect();
        self.unneeded(
            ZoneIssue::MailHostUnused,
            IssueKind::Unsure,
            vec![home.name().to_owned()],
            unused,
        );
    }

    /// Finds names that no app answers to, as far as the inventory and the monitors know.
    fn check_visits(&mut self, paths: &[Path]) {
        let now = laravel::now().timestamp();
        let mut not_served = Vec::new();
        let mut long_down = Vec::new();

        for (label, record) in self.hosts() {
            let is_app = !matches!(label, "" | "www")
                && !label.contains('*')
                && self.purpose_of(record).0 == Purpose::Host
                && !self.records.iter().any(|other| other.target() == Some(&record.name));
            let path = paths.iter().find(|path| is_app && path.host == record.name);
            let Some(path) = path else { continue };
            let is_long_down = self.graph.monitors.iter().any(|monitor| {
                monitor.subdomain_id == Some(path.subdomain_id)
                    && !monitor.is_paused
                    && monitor.status != MonitorStatus::Up
                    && monitor
                        .failing_since
                        .is_some_and(|since| now.duration_since(since).as_hours() >= LONG_DOWN_DAYS * 24)
            });

            if path.has(StepNote::NoMatchingRule) {
                not_served.push(record);
            } else if is_long_down {
                long_down.push(record);
            }
        }

        self.unneeded(ZoneIssue::NotServed, IssueKind::Unsure, Vec::new(), not_served);
        self.unneeded(ZoneIssue::LongDown, IssueKind::Unsure, Vec::new(), long_down);
    }

    fn describe(&self, record: &'a ZoneRecord) -> ReviewedRecord<'a> {
        let key = record.key();
        let (purpose, about) = self.purpose_of(record);

        ReviewedRecord {
            kept_id: self.graph.ignored.get(&key).copied(),
            key,
            record,
            purpose,
            about,
            is_editable: record.is_editable(self.zone),
        }
    }

    fn purpose_of(&self, record: &'a ZoneRecord) -> (Purpose, Option<String>) {
        let label = record.label(self.zone);
        let named = |name: &str| Some(name.to_owned());
        let place = || {
            self.place_of(record)
                .and_then(Place::service)
                .map(|service| service.name.to_owned())
        };

        match record.record_type.as_str() {
            "MX" => return (Purpose::MailServer, place()),
            "NS" => return (Purpose::Nameserver, None),
            "CAA" => return (Purpose::CertificateRule, None),
            _ => {}
        }

        if let Some((selector, _)) = label.split_once("._domainkey") {
            let owner = key_owner(selector, record).map(|service| service.name.to_owned());
            return (Purpose::SenderKey, owner);
        }
        if is_mail_setup(label) {
            return (Purpose::MailSetup, place());
        }
        if is_temporary(label) || record.content.ends_with(".acm-validations.aws") {
            return (Purpose::CertificateProof, None);
        }

        match record.record_type.as_str() {
            "SRV" => (Purpose::Service, None),
            "TXT" if is_spf(&record.content) => (Purpose::SenderList, None),
            "TXT" if ["_dmarc", "_mta-sts", "_smtp._tls"].contains(&label) => (Purpose::SenderPolicy, None),
            "TXT" => match proof_of(&record.content) {
                Some(name) => (Purpose::Proof, named(name)),
                None if record.content.contains("verif") || record.content.contains("domain=") => {
                    (Purpose::Proof, None)
                }
                None => (Purpose::Other, None),
            },
            "A" | "AAAA" | "CNAME" | "ALIAS" => match label {
                "webmail" => (Purpose::Webmail, place()),
                _ if PANEL_HOSTS.contains(&label) => (Purpose::Panel, None),
                _ if MAIL_HOSTS.contains(&label) => (Purpose::MailHost, place()),
                _ if proves_ownership(&record.content) => (Purpose::Proof, None),
                _ if label.starts_with('_') => (Purpose::CertificateProof, None),
                _ => {
                    let server = self
                        .addresses_of(&record.name)
                        .into_iter()
                        .find_map(|address| self.graph.server_near(address, self.domain));
                    (Purpose::Host, server.map(|server| server.name.clone()))
                }
            },
            _ => (Purpose::Other, None),
        }
    }
}

/// A list of senders without the mistakes that make receivers ignore it.
struct SenderList {
    text: String,
    /// Proofs that were pasted into the list.
    proofs: Vec<String>,
    faults: Vec<ListFault>,
}

impl SenderList {
    fn repair(texts: &[&str], fault: Option<&SpfFault>, home: Option<&'static MailService>) -> Self {
        let mut faults = Vec::new();
        let mut proofs = Vec::new();
        let mut kept: Vec<String> = Vec::new();
        let mut ends = Vec::new();

        if texts.len() > 1 {
            faults.push(ListFault::Repeated);
        }

        for term in texts.iter().flat_map(|text| spf::terms(text)) {
            let term = match spf::split_end(term) {
                Some((end, rest)) if rest.contains('=') => {
                    faults.push(ListFault::Glued(rest.to_owned()));
                    proofs.push(rest.to_owned());
                    end
                }
                _ => term,
            };

            match (SpfTerm::parse(term), fault) {
                (SpfTerm::Invalid, _) => faults.push(ListFault::InvalidTerm(term.to_owned())),
                (SpfTerm::All, _) => ends.push(term.to_owned()),
                (SpfTerm::Include(Some(domain)), Some(SpfFault::EmptyInclude(empty))) if domain == *empty => {
                    faults.push(ListFault::EmptyInclude(domain));
                }
                // Only one list can send receivers on to another one...
                (SpfTerm::Include(Some(domain)), _) if texts.len() > 1 => kept.push(format!("include:{domain}")),
                _ => kept.push(term.to_owned()),
            }
        }

        let service_in = |term: &str| SpfTerm::parse(term).includes().and_then(MailService::of_host);

        if let Some(home) = home {
            if !kept.iter().any(|term| service_in(term) == Some(home)) {
                faults.push(ListFault::MissingSender(home.name));
                kept.insert(0, format!("include:{}", home.spf));
            }

            // Whether another service still sends something is for a person to tell, so that waits until
            // the list works...
            if faults.is_empty() {
                kept.retain(|term| match service_in(term) {
                    Some(service) if service != home => {
                        faults.push(ListFault::OldSender(service.name));
                        false
                    }
                    _ => true,
                });
            }
        }

        let has_redirect = kept.iter().any(|term| term.to_lowercase().starts_with("redirect="));
        let end = match ends.as_slice() {
            [] if has_redirect => None,
            [end] => Some(end.as_str()),
            [end, others @ ..] if others.iter().all(|other| other == end) => Some(end.as_str()),
            _ => Some("~all"),
        };

        let mut terms = vec!["v=spf1"];
        for term in kept.iter().map(String::as_str).chain(end) {
            if !terms.contains(&term) {
                terms.push(term);
            }
        }

        Self {
            text: terms.join(" "),
            proofs,
            faults,
        }
    }
}

impl Graph {
    /// The zone at a linked account that has the records of a hostname.
    pub fn dns_zone_of(&self, hostname: &str) -> Option<&str> {
        LinkedAccount::dns_host_of(hostname, &self.accounts).map(|(zone, _)| zone)
    }

    /// Whether a linked zone hands a hostname on to an account that isn't linked.
    pub(super) fn is_handed_on(&self, hostname: &str) -> bool {
        let mut zones = self.accounts.iter().flat_map(LinkedAccount::dns_zones);

        self.dns_zone_of(hostname).is_none() && zones.any(|zone| zone.hands_on(hostname))
    }

    /// The linked account where the records of a hostname can be changed.
    pub fn dns_host_of(&self, hostname: &str) -> Option<&LinkedAccount> {
        LinkedAccount::dns_host_of(hostname, &self.accounts).map(|(_, account)| account)
    }

    /// The linked hosting account that keeps the email of a domain on its own server.
    pub fn hosting_that_keeps_mail(&self, domain: &str) -> Option<&LinkedAccount> {
        self.accounts.iter().find(|account| {
            let mut routings = account.observation.mail_routings.iter();

            routings.any(|routing| routing.domain == domain && routing.is_local)
        })
    }

    /// The server that had an address until it was turned off, if nothing else has the address now.
    fn retired_server(&self, address: &str) -> Option<&str> {
        let mut servers = self
            .compute_nodes
            .iter()
            .filter(|server| server.recorded_public_ip() == Some(address))
            .peekable();
        let first = servers.peek().copied()?;

        servers
            .all(|server| server.lifecycle == Lifecycle::Decommissioned)
            .then_some(first.name.as_str())
    }
}

/// Google once asked to prove ownership with a mail server that doesn't exist.
fn is_verification(host: &str) -> bool {
    host.ends_with(".mx-verification.google.com")
}

fn is_mail_setup(label: &str) -> bool {
    SETUP_HOSTS.contains(&label)
        || label
            .strip_suffix("._tcp")
            .is_some_and(|service| SETUP_SERVICES.contains(&service))
}

fn is_temporary(label: &str) -> bool {
    let name = label.split('.').next().unwrap_or(label);

    TEMPORARY_PROOFS.contains(&name)
}

fn proof_of(text: &str) -> Option<&'static str> {
    let text = text.trim().to_lowercase();

    MAIL_PROOFS
        .iter()
        .find(|(start, _)| text.starts_with(start))
        .map(|(_, service)| *service)
}

/// The service that a DKIM key belongs to.
fn key_owner(selector: &str, record: &ZoneRecord) -> Option<&'static MailService> {
    let service = MailService::of_key(selector)?;
    // Others call theirs `selector1` too, but those of Microsoft always lead to Microsoft...
    let is_generic = selector.starts_with("selector") && !record.content.contains("microsoft");

    (!is_generic).then_some(service)
}
