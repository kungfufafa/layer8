use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use laravel::prelude::*;
use laravel::time::Timestamp;
use serde_json::{Map, Value, json};

use crate::graph::{AdminProblem, Difference, FieldKind, Graph, Path, Problem, ProblemCode, ZoneReview};
use crate::models::{ComputeNode, Domain, EntityKey, EntityType, Finding, Hop, Lifecycle};
use crate::sources::ZoneRecord;

/// What an AI has no use for, or has no business knowing.
const WITHHELD: [&str; 10] = [
    "id",
    "slug",
    "lifecycle",
    "attributes",
    "access_how",
    "payment_method",
    "renewal_url",
    "manage_url",
    "provider_ref",
    "contact_pic",
];

/// The fields that every type of item has.
const SHARED: [&str; 3] = ["lifecycle", "notes", "tags"];

/// Describes the whole inventory to an AI, together with what is already known to be wrong with it.
pub fn brief(graph: &Graph, edited: &HashMap<EntityKey, Timestamp>, dismissed: &[Finding]) -> String {
    let paths = graph.paths();
    let comparison = graph.compare();
    let mut text = format!("Today is {}.\n", graph.today);

    section(
        &mut text,
        &format!(
            "Fields and links that a change may use, by type (every type also has notes, tags, and lifecycle: {})",
            json!(Lifecycle::VARIANTS)
        ),
        EntityType::all()
            .filter(|entity_type| !entity_type.suggestible_fields().is_empty())
            .map(|entity_type| {
                let mut fields = describe_fields(graph, &entity_type.suggestible_fields());
                fields.retain(|name, _| !SHARED.contains(&name.as_str()));

                json!({ "type": entity_type, "fields": fields, "links": entity_type.suggestible_relations() })
            }),
    );
    section(
        &mut text,
        "Items (they are active unless their lifecycle says otherwise, sizes are in bytes)",
        graph.keys().filter_map(|key| {
            let mut item = describe(graph, key)?;

            if let Some(confirmation) = comparison.confirmed.get(&key) {
                item.insert("confirmed_by_provider".to_owned(), json!(confirmation.source));
            }
            if let Some(at) = edited.get(&key) {
                item.insert("last_edited".to_owned(), json!(at.strftime("%Y-%m-%d").to_string()));
            }

            Some(Value::Object(item))
        }),
    );
    section(&mut text, "The way that requests take", paths.iter().map(describe_path));
    section(
        &mut text,
        "Known problems",
        graph.problems(&paths).iter().map(describe_problem),
    );
    section(
        &mut text,
        "Differences with what providers and servers report",
        comparison
            .differences
            .iter()
            .filter(|difference| difference.ignored_id.is_none())
            .map(describe_difference),
    );
    section(
        &mut text,
        "Findings that the owner dismissed",
        dismissed
            .iter()
            .map(|finding| json!({ "title": finding.title, "items": names(&finding.entities.0) })),
    );

    text
}

/// Adds one line of JSON for everything in a list.
fn section(text: &mut String, title: &str, lines: impl IntoIterator<Item = Value>) {
    let _ = write!(text, "\n## {title}\n");

    for line in lines {
        let _ = writeln!(text, "{line}");
    }
}

pub fn describe_fields(graph: &Graph, fields: &[(&str, FieldKind)]) -> Map<String, Value> {
    fields
        .iter()
        .map(|(name, kind)| ((*name).to_owned(), describe_kind(graph, kind)))
        .collect()
}

pub fn describe_kind(graph: &Graph, kind: &FieldKind) -> Value {
    let kinds = |category| {
        let known = graph.kinds.iter().filter(move |known| known.category == category);

        known.map(|known| known.kind.as_str())
    };

    match kind {
        FieldKind::Text => json!("text"),
        FieldKind::HttpLink => json!("http:// or https:// URL without username or password"),
        FieldKind::Number(range) => json!(format!("number from {} to {}", range.start(), range.end())),
        FieldKind::Amount => json!("amount without a currency, such as 150000"),
        FieldKind::Date => json!("date, such as 2027-01-31"),
        FieldKind::YesNo => json!("true or false"),
        FieldKind::Choice(choices) => json!(choices),
        FieldKind::Kind(category) => kinds(*category).collect(),
        FieldKind::Kinds(category) => json!(format!(
            "one or more of these with commas between them: {}",
            kinds(*category).collect::<Vec<_>>().join(", ")
        )),
        FieldKind::Entity(entity_type) => json!(format!("key of {}", entity_type.name())),
    }
}

/// Everything that an AI may know about an item by itself.
pub fn describe(graph: &Graph, key: EntityKey) -> Option<Map<String, Value>> {
    let row = graph.row(key)?.as_object()?;
    let label = json!(graph.label(key));
    let mut item = Map::from_iter([("key".to_owned(), json!(key.to_string()))]);

    for (field, value) in row {
        if !is_blank(value) && !field.ends_with("_id") && !WITHHELD.contains(&field.as_str()) {
            item.insert(field.clone(), value.clone());
        }
    }

    if !item.values().any(|value| value == &label) {
        item.insert("label".to_owned(), label);
    }

    if graph.lifecycle(key) != Some("active") {
        item.insert("lifecycle".to_owned(), row["lifecycle"].clone());
    }
    for field in ["recorded_public_ip", "service"] {
        if let Some(value) = row["attributes"].get(field) {
            item.insert(field.to_owned(), value.clone());
        }
    }

    let mut links: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for edge in graph.edges_from(key).filter(|edge| !item.contains_key(edge.via)) {
        // An item of another client is named as one, without the key that tells which...
        let target = match graph.row(edge.to).is_none() && !graph.is_gone(edge.to) {
            true => graph.label(edge.to),
            false => edge.to.to_string(),
        };
        links.entry(edge.via).or_default().push(target);
    }
    item.extend(
        links
            .into_iter()
            .map(|(via, targets)| (via.to_owned(), json!(targets.join(", ")))),
    );

    let not_applicable = graph.not_applicable(key);
    if !not_applicable.is_empty() {
        item.insert("not_applicable".to_owned(), json!(not_applicable));
    }

    match key.entity_type {
        EntityType::ComputeNode => {
            let server = graph.find::<ComputeNode>(key.id);

            if let Some(known) = server.and_then(|server| graph.specs(server)) {
                item.insert("specs".to_owned(), json!(known.specs));
            }
        }
        EntityType::Hop => {
            if let Some(tunnel) = graph.find::<Hop>(key.id).and_then(|hop| graph.observed_tunnel(hop)) {
                item.insert("tunnel".to_owned(), json!(tunnel));
            }
        }
        EntityType::Domain => {
            let domain = graph.find::<Domain>(key.id);

            if let Some(route) = domain.and_then(|domain| graph.mail_route(domain)) {
                item.insert(
                    "email".to_owned(),
                    json!({ "arrives_at": route.arrivals, "read_at": route.mailbox, "is_detour": route.is_detour }),
                );
            }
        }
        _ => {}
    }

    Some(item)
}

pub fn describe_path(path: &Path) -> Value {
    let steps: Vec<String> = path
        .steps
        .iter()
        .map(|step| {
            let detail = step.detail.as_ref().map(|detail| format!(" ({})", detail.text));
            let note = step.note.map(|note| format!(" [{}]", json!(note)));

            format!(
                "{} {}{}{}",
                json!(step.kind),
                step.label.text,
                detail.unwrap_or_default(),
                note.unwrap_or_default()
            )
            .replace('"', "")
        })
        .collect();

    json!({
        "item": EntityType::Subdomain.key(path.subdomain_id).to_string(),
        "host": path.host,
        "status": path.status,
        "steps": steps.join(" > "),
    })
}

pub fn describe_problem(problem: &Problem) -> Value {
    let mut described = Map::from_iter([
        ("code".to_owned(), json!(problem.code)),
        ("severity".to_owned(), json!(problem.severity)),
        ("item".to_owned(), json!(problem.entity.to_string())),
        ("name".to_owned(), json!(problem.label)),
        ("host".to_owned(), json!(problem.host)),
        ("about".to_owned(), json!(problem.values)),
    ]);

    if let Some(url) = &problem.runbook_url {
        described.insert("runbook_url".to_owned(), json!(url));
    }
    if let Some(url) = &problem.incident_url {
        described.insert("incident_url".to_owned(), json!(url));
    }

    Value::Object(described)
}

/// What is wrong with something that isn't an item of the inventory: Layer8's own backups, or a place for
/// backups.
pub fn describe_admin_problem(problem: &AdminProblem) -> Value {
    json!({
        "code": problem.code,
        "severity": problem.severity,
        "name": problem.label,
        "about": problem.values,
    })
}

/// What is wrong with the DNS of a domain, and what every record in it is for.
pub fn describe_zone(domain: &Domain, review: &ZoneReview) -> Value {
    let line = |record: &ZoneRecord| format!("{} {} {}", record.name, record.record_type, record.content);
    let findings = review.findings.iter().map(|finding| {
        let remove = review
            .records
            .iter()
            .filter(|reviewed| finding.remove.contains(&reviewed.key))
            .map(|reviewed| line(reviewed.record));

        json!({
            "code": finding.code,
            "kind": finding.kind,
            "about": finding.about,
            "faults": finding.faults,
            "remove": remove.collect::<Vec<_>>(),
            "add": finding.add.iter().map(line).collect::<Vec<_>>(),
        })
    });
    let records = review.records.iter().map(|reviewed| {
        json!({
            "record": line(reviewed.record),
            "for": reviewed.purpose,
            "about": reviewed.about,
            "has_to_stay": reviewed.kept_id.is_some(),
        })
    });

    json!({
        "domain": EntityKey::from(domain).to_string(),
        "name": domain.name,
        "changed_at_account": review.account.map(|account| &account.name),
        "provider": review.account.map(|account| account.source),
        "mailboxes_at": review.mail.place,
        "mail_servers_of": review.mail.choices,
        "findings": findings.collect::<Vec<_>>(),
        "records": records.collect::<Vec<_>>(),
    })
}

/// What a problem means and how the inventory settles it, where its name doesn't say that.
pub fn explain_problem(code: ProblemCode) -> Option<&'static str> {
    use ProblemCode::{
        BackupSameServer, CertHostname, CertificateRenewalDue, DatabaseExposed, DiffersFromProvider, DkimMissing,
        DnsConflict, DnsDangling, DnsLeftover, DnsMissing, DomainNsMismatch, HopUnused, HttpAfterTls, IpUsedTwice,
        ListenConflict, ListenerConflict, MailDetour, MailSplit, NetworkOverlap, PaidWithoutSubscription,
        PathIncomplete, PortMismatch, ProdWorkloadUnused, ProfileListen, ProfileRunsOn, ProjectMissing, SpfBroken,
        SpfIncomplete, SpfMissing, SpofHop, SpofHost, StorageNearlyFull, StorageUnreachable, SubscriptionCoversNothing,
        SubscriptionSplitMissing, TlsTerminationUnknown,
    };

    Some(match code {
        DiffersFromProvider => {
            "A linked provider or server reports something else. Someone takes that over or ignores it on /syncs."
        }
        DatabaseExposed => {
            "Anyone on the internet can connect to this database, as far as the inventory, the router, or the server \
             itself tells. Close the port, or let only the addresses in that need it. When a firewall that Layer8 \
             can't read already does that, propose not_applicable for public_access."
        }
        SpofHop => {
            "It's the only way to critical apps that wouldn't stop together otherwise. When it's a pair of machines, record both with runs_on. When \
             one is enough for them, propose not_applicable for standby."
        }
        SpofHost => {
            "Everything that this critical app runs on stops with the one machine in server. With instances, there \
             are several of them, which only helps on different machines."
        }
        BackupSameServer => {
            "The backup is kept on the machine that the database is on too, so both are lost together. When a copy \
             is kept elsewhere too, name that place in backup_target."
        }
        StorageUnreachable => {
            "Every check of this place for backups failed for hours, so backups there fail too. reason tells why. An \
             admin fixes the login or the place on /backup-destinations, and checks it again there."
        }
        StorageNearlyFull => {
            "This place for backups uses most of its space, as it told at its latest check. Free some space there, \
             or keep the backups at another place on /backups."
        }
        PathIncomplete => {
            "The way of this host ends too early. no_listener: nothing is recorded at the address. When a company \
             hosts the website of the domain there, link the domain to it with hosted_at. When it's a server of \
             their own, that server has to be connected, or recorded with this address. no_matching_rule: the proxy \
             has no rule for this name, so visitors get its default website. forward_target_unknown: a router \
             passes the requests on to an address in the private network that no recorded server has. Connect that \
             server, or link the account of what it runs on."
        }
        PortMismatch => "A rule sends requests to another port than the one that the app listens at.",
        ListenerConflict => "Two listeners have the same address and port, and at most one is right.",
        ListenConflict => "Two processes on one server can't listen at the same address and port.",
        IpUsedTwice => {
            "Another address with the same value is already where this one belongs, in its network or at its client, \
             so records and routers mean that one. Give one of them another network, or a project of another client, \
             or delete the one that is left over."
        }
        NetworkOverlap => {
            "Two networks collide, so an address can't tell which of them it's in: public ranges that are the same \
             or that two clients share a part of, or the same private range at one client or at none. Correct the \
             cidr of one, or merge them."
        }
        DnsMissing => "There is an app with this name, but no DNS record. Add the record that public DNS has.",
        DnsDangling => {
            "A DNS record leads to an address, or a name of their own, that isn't in the inventory. ip_unclear: the \
             address is recorded in several networks, and the projects don't tell which one the record means. Link \
             the subdomain and the network that is meant to projects of the same client."
        }
        HttpAfterTls => {
            "Requests go on to another server without encryption. When that network is their own, propose \
             not_applicable for encryption of the hop."
        }
        DomainNsMismatch => {
            "The nameservers of the domain don't end with any of the endings in ns_hint of the provider in \
             dns_hosted_at. Either the provider is wrong, or ns_hint lacks an ending. Several go with commas."
        }
        TlsTerminationUnknown => "It isn't known where HTTPS ends. Set tls_mode of the hop, or add the certificate.",
        CertHostname => "The certificate that is recorded at the listener doesn't have this name.",
        CertificateRenewalDue => {
            "No monitor reads this certificate, so the date is the one someone entered in expires_at. Once it is \
             renewed, propose the new date."
        }
        MailDetour => "Email arrives at a service that only passes it on to where the mailboxes are.",
        MailSplit => "The MX records lead to different services, so some email can get lost.",
        DnsConflict => {
            "Records in the DNS of the domain contradict each other, such as settings for mail programs that lead to \
             the hosting while the mailboxes are at Google. review_dns tells which."
        }
        DnsLeftover => "The DNS of the domain has records that nothing uses anymore. review_dns tells which.",
        SpfBroken | SpfMissing | SpfIncomplete | DkimMissing => {
            "This is about the DNS records of the domain, and is solved at its DNS provider. Give the exact record."
        }
        PaidWithoutSubscription => {
            "Nothing is recorded that pays for this. Link a subscription to it with covers. When it's free, propose \
             not_applicable for covers. self_owned is only for a machine that they bought themselves."
        }
        SubscriptionCoversNothing => {
            "Link the subscription to what it pays for with covers, which can be several items."
        }
        SubscriptionSplitMissing => "It pays for several projects, and nobody said how much of it goes to each.",
        ProdWorkloadUnused => {
            "No recorded host leads to this app. Often its subdomain and DNS record are missing in the inventory, \
             because the DNS isn't at a linked provider. Look its name up in public DNS, and propose those. When \
             it's only used inside the company, propose not_applicable for subdomain."
        }
        HopUnused => "No recorded host goes through this proxy. It has the same causes as prod_workload_unused.",
        ProfileListen => "Its port or socket isn't recorded.",
        ProfileRunsOn => "The server that it runs on isn't recorded.",
        ProjectMissing => "It isn't linked to a project with belongs_to_project, and nothing that it belongs to is.",
        _ => return None,
    })
}

pub fn describe_difference(difference: &Difference) -> Value {
    json!({
        "kind": difference.kind,
        "type": difference.entity_type,
        "item": difference.entity.map(|key| key.to_string()),
        "name": difference.label,
        "field": difference.field,
        "recorded": difference.recorded,
        "reported": difference.observed,
        "by": difference.source,
    })
}

fn names(keys: &[EntityKey]) -> Vec<String> {
    keys.iter().map(EntityKey::to_string).collect()
}

fn is_blank(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(list) => list.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    }
}
