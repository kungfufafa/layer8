use std::sync::{Arc, Mutex};

use app::actions::{RecordEdit, check_zones, publish_record, refresh_inventory, relate};
use app::graph::{DifferenceKind, Graph, IssueKind, ProblemCode, ZoneIssue};
use app::models::{
    Change, ChangeAction, ComputeCategory, ComputeNode, DeadEnds, DnsRecord, Domain, EntityKey, EntityType,
    GraphSetting, IgnoredDifference, Lifecycle, LinkedAccount, Monitor, MonitorStatus, Provider, RelationType, Source,
    Subdomain, User, ZoneCheck, ZoneEdit, ZoneRecords,
};
use app::sources::{Observation, ObservedDomain, ObservedRouting, ZoneRecord};
use base64::prelude::{BASE64_STANDARD, Engine};
use laravel::http::client::{self, HttpFake, Request};
use laravel::lang;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use serde_json::Value;
use url::Url;

type Records<'a> = &'a [(&'a str, &'a str, &'a str)];

const GOOGLE_MAIL: (&str, &str, &str) = ("example.com", "MX", "1 smtp.google.com");
const GOOGLE_SPF: (&str, &str, &str) = ("example.com", "TXT", "v=spf1 include:_spf.google.com ~all");
const DMARC: (&str, &str, &str) = ("_dmarc.example.com", "TXT", "v=DMARC1; p=none");

fn zone(records: Records) -> Vec<ZoneRecord> {
    records
        .iter()
        .map(|(name, record_type, content)| ZoneRecord::new(name, record_type, content))
        .collect()
}

/// A domain whose DNS was read where it's hosted.
async fn domain_with(records: Records<'_>) -> laravel::Result<Domain> {
    let domain = Domain::first_or_create(Domain::name.eq("example.com"), create!(Domain { .. })).await?;
    let account = LinkedAccount::first_or_create(
        LinkedAccount::name.eq("Cloudflare"),
        create!(LinkedAccount::factory() {
            source: Source::Cloudflare,
            name: "Cloudflare"
        }),
    )
    .await?;
    ZoneCheck::query().delete().await?;
    create!(ZoneCheck {
        domain_id: domain.id,
        linked_account_id: account.id,
        records: ZoneRecords(zone(records)),
        checked_at: laravel::now().timestamp(),
    })
    .await?;

    Ok(domain)
}

/// What is wrong with a domain, with the names of the records that should go.
async fn issues(domain: &Domain, mailbox: Option<&str>) -> laravel::Result<Vec<(ZoneIssue, IssueKind, Vec<String>)>> {
    let graph = Graph::load().await?;
    let review = graph
        .review_zone(domain, mailbox, &graph.paths())
        .expect("the zone was read");

    Ok(review
        .findings
        .iter()
        .map(|finding| {
            let removed = review
                .records
                .iter()
                .filter(|record| finding.remove.contains(&record.key));

            (
                finding.code,
                finding.kind,
                removed.map(|reviewed| reviewed.record.name.clone()).collect(),
            )
        })
        .collect())
}

async fn issues_with(records: Records<'_>) -> laravel::Result<Vec<(ZoneIssue, IssueKind, Vec<String>)>> {
    issues(&domain_with(records).await?, None).await
}

fn issue(code: ZoneIssue, kind: IssueKind, names: &[&str]) -> (ZoneIssue, IssueKind, Vec<String>) {
    (code, kind, names.iter().map(|name| (*name).to_owned()).collect())
}

/// What the lists of senders are replaced by.
async fn repaired(lists: &[&str], mail: &str) -> laravel::Result<Vec<String>> {
    let mut records = vec![("example.com", "MX", mail), DMARC];
    records.extend(lists.iter().map(|list| ("example.com", "TXT", *list)));
    let domain = domain_with(&records).await?;
    let graph = Graph::load().await?;
    let review = graph.review_zone(&domain, None, &[]).expect("the zone was read");

    Ok(review
        .findings
        .iter()
        .flat_map(|finding| &finding.add)
        .map(|record| record.content.clone())
        .collect())
}

#[laravel::test]
async fn a_domain_that_is_set_up_well_has_nothing_to_tidy_up(_app: Application) -> laravel::Result<()> {
    assert_eq!(
        issues_with(&[
            GOOGLE_MAIL,
            GOOGLE_SPF,
            DMARC,
            ("example.com", "A", "192.0.2.10"),
            ("www.example.com", "CNAME", "example.com"),
            ("google._domainkey.example.com", "TXT", "v=DKIM1; k=rsa; p=MIIB"),
            ("example.com", "TXT", "google-site-verification=abc"),
            ("mail.example.com", "CNAME", "ghs.googlehosted.com"),
            ("_abc.example.com", "CNAME", "_def.acm-validations.aws"),
            ("_sip._tcp.example.com", "SRV", "0 5 5060 sip.example.org"),
        ])
        .await?,
        []
    );

    // A mailbox at the hosting package needs everything that comes with it...
    assert_eq!(
        issues_with(&[
            ("example.com", "MX", "0 example.com"),
            ("example.com", "A", "192.0.2.10"),
            ("example.com", "TXT", "v=spf1 +a +mx +ip4:192.0.2.10 ~all"),
            ("default._domainkey.example.com", "TXT", "v=DKIM1; k=rsa; p=MIIB"),
            DMARC,
            ("mail.example.com", "CNAME", "example.com"),
            ("webmail.example.com", "A", "192.0.2.10"),
            ("autodiscover.example.com", "A", "192.0.2.10"),
            (
                "_autodiscover._tcp.example.com",
                "SRV",
                "0 0 443 cpanelemaildiscovery.cpanel.net",
            ),
            ("_caldav._tcp.example.com", "TXT", "path=/"),
        ])
        .await?,
        []
    );

    Ok(())
}

#[laravel::test]
async fn what_programs_find_has_to_lead_to_the_mailboxes(_app: Application) -> laravel::Result<()> {
    use IssueKind::{Conflict, Unsure};

    let moved_to_google = [
        GOOGLE_MAIL,
        ("example.com", "TXT", "v=spf1 a include:_spf.google.com ~all"),
        DMARC,
        ("example.com", "A", "192.0.2.10"),
        ("_caldav._tcp.example.com", "SRV", "0 0 2079 example.com"),
        ("_caldav._tcp.example.com", "TXT", "path=/"),
        (
            "_autodiscover._tcp.example.com",
            "SRV",
            "0 0 443 cpanelemaildiscovery.cpanel.net",
        ),
        ("autoconfig.example.com", "A", "192.0.2.10"),
        ("autodiscover.example.com", "A", "192.0.2.10"),
        ("default._domainkey.example.com", "TXT", "v=DKIM1; k=rsa; p=MIIB"),
        ("mail.example.com", "CNAME", "example.com"),
        ("webmail.example.com", "A", "192.0.2.10"),
        ("cpanel.example.com", "A", "192.0.2.10"),
        ("cpcalendars.example.com", "A", "192.0.2.10"),
    ];
    let expected = [
        issue(
            ZoneIssue::MailSetupElsewhere,
            Conflict,
            &[
                "_caldav._tcp.example.com",
                "_caldav._tcp.example.com",
                "_autodiscover._tcp.example.com",
                "autoconfig.example.com",
                "autodiscover.example.com",
            ],
        ),
        issue(ZoneIssue::OldWebmail, Conflict, &["webmail.example.com"]),
        issue(
            ZoneIssue::PanelHosts,
            Unsure,
            &["cpanel.example.com", "cpcalendars.example.com"],
        ),
        issue(ZoneIssue::MailHostUnused, Unsure, &["mail.example.com"]),
    ];
    assert_eq!(issues_with(&moved_to_google).await?, expected);

    // It works the other way around too...
    assert_eq!(
        issues_with(&[
            ("example.com", "MX", "0 mail.example.com"),
            ("example.com", "TXT", "v=spf1 mx ~all"),
            DMARC,
            ("mail.example.com", "A", "192.0.2.10"),
            ("cpcalendars.example.com", "A", "192.0.2.10"),
            ("autodiscover.example.com", "CNAME", "autodiscover.outlook.com"),
        ])
        .await?,
        [issue(
            ZoneIssue::MailSetupElsewhere,
            Conflict,
            &["autodiscover.example.com"]
        )]
    );

    Ok(())
}

#[laravel::test]
async fn mail_servers_of_several_services_need_a_choice(_app: Application) -> laravel::Result<()> {
    use IssueKind::Conflict;

    let domain = domain_with(&[
        ("example.com", "MX", "0 example.com"),
        GOOGLE_MAIL,
        ("example.com", "MX", "15 abc.mx-verification.google.com"),
        ("example.com", "TXT", "v=spf1 a include:_spf.google.com ~all"),
        DMARC,
        ("example.com", "A", "192.0.2.10"),
        ("webmail.example.com", "A", "192.0.2.10"),
    ])
    .await?;
    let verification = issue(ZoneIssue::MailVerification, IssueKind::Useless, &["example.com"]);
    let split = |names: &[&str]| issue(ZoneIssue::MailSplit, Conflict, names);
    let webmail = issue(ZoneIssue::OldWebmail, Conflict, &["webmail.example.com"]);

    assert_eq!(issues(&domain, None).await?, [split(&[]), verification.clone()]);
    assert_eq!(
        issues(&domain, Some("Google")).await?,
        [split(&["example.com"]), webmail.clone(), verification.clone()]
    );
    assert_eq!(
        issues(&domain, Some("server")).await?,
        [split(&["example.com"]), verification.clone()]
    );

    // The inventory can know it already...
    let provider = create!(Provider {
        name: "Google Workspace",
        category: "saas"
    })
    .await?;
    relate(&domain, RelationType::MailAt, &provider).await?;
    assert_eq!(
        issues(&domain, None).await?,
        [split(&["example.com"]), webmail, verification]
    );

    Ok(())
}

#[laravel::test]
async fn a_broken_list_of_senders_is_repaired(_app: Application) -> laravel::Result<()> {
    let google = "1 smtp.google.com";
    let list = "v=spf1 include:_spf.google.com ~all";

    assert_eq!(repaired(&[list], google).await?, Vec::<String>::new());
    assert_eq!(repaired(&[], google).await?, [list]);
    assert_eq!(repaired(&[], "0 example.com").await?, ["v=spf1 mx ~all"]);
    assert_eq!(
        repaired(&["v=spf1 a mx ip4:192.0.2.10 -all"], google).await?,
        ["v=spf1 include:_spf.google.com a mx ip4:192.0.2.10 -all"]
    );
    assert_eq!(
        repaired(&["v=spf1 a ~all", "v=spf1 include:_spf.google.com -all"], google).await?,
        ["v=spf1 a include:_spf.google.com ~all"]
    );
    assert_eq!(
        repaired(
            &["v=spf1 include:_spf.google.com ip4:192.0.2.300 ~allgoogle-site-verification=abc"],
            google
        )
        .await?,
        [list, "google-site-verification=abc"]
    );
    // Of these two, the good one can simply stay...
    let domain = domain_with(&[GOOGLE_MAIL, GOOGLE_SPF, ("example.com", "TXT", "v=spf1 ~all"), DMARC]).await?;
    let graph = Graph::load().await?;
    let review = graph.review_zone(&domain, None, &[]).expect("the zone was read");
    assert_eq!(review.findings.len(), 1);
    assert_eq!((review.findings[0].remove.len(), review.findings[0].add.len()), (1, 0));

    // Another service may still send something...
    assert_eq!(
        issues_with(&[
            GOOGLE_MAIL,
            (
                "example.com",
                "TXT",
                "v=spf1 include:_spf.google.com include:spf.titan.email include:mail.example.net ~all"
            ),
            DMARC,
            ("titan1._domainkey.example.com", "TXT", "v=DKIM1; k=rsa; p=MIIB"),
        ])
        .await?,
        [
            issue(ZoneIssue::SpfBroken, IssueKind::Unsure, &["example.com"]),
            issue(
                ZoneIssue::KeyUnused,
                IssueKind::Unsure,
                &["titan1._domainkey.example.com"]
            ),
        ]
    );

    Ok(())
}

#[laravel::test]
async fn leftovers_are_told_from_what_may_still_be_used(_app: Application) -> laravel::Result<()> {
    use IssueKind::{Conflict, Unsure, Useless};

    create!(ComputeNode {
        name: "old-server",
        category: ComputeCategory::Host,
        attributes: json!({ "recorded_public_ip": "192.0.2.99" }),
        lifecycle: Lifecycle::Decommissioned
    })
    .await?;
    let domain = domain_with(&[
        GOOGLE_MAIL,
        GOOGLE_SPF,
        DMARC,
        (
            "_dmarc.example.com",
            "TXT",
            "v=DMARC1; p=quarantine; rua=mailto:dmarc@example.com",
        ),
        ("example.com", "A", "192.0.2.10"),
        ("example.com", "TXT", "MS=ms12345"),
        ("_acme-challenge.example.com", "TXT", "abc"),
        ("_acme-challenge.app.example.com", "CNAME", "app.acme-dns.example.org"),
        ("_0123abcd.example.com", "CNAME", "4567.89ab.sectigo.com"),
        ("cpanel.example.com", "A", "192.0.2.20"),
        ("default._domainkey.example.com", "TXT", "v=DKIM1; k=rsa; p=MIIB"),
        ("k1._domainkey.example.com", "TXT", "v=DKIM1; k=rsa; p="),
        (
            "sig1._domainkey.example.com",
            "CNAME",
            "sig1.dkim.example.com.at.icloudmailadmin.com",
        ),
        ("selector1._domainkey.example.com", "TXT", "v=DKIM1; k=rsa; p=MIIB"),
        ("old.example.com", "A", "192.0.2.99"),
        ("shop.example.com", "CNAME", "gone.example.net"),
    ])
    .await?;
    let mut check = ZoneCheck::query().first_or_fail().await?;
    update!(check {
        dead_ends: DeadEnds(vec!["gone.example.net".to_owned()])
    })
    .await?;

    assert_eq!(
        issues(&domain, None).await?,
        [
            issue(ZoneIssue::DmarcRepeated, Conflict, &["_dmarc.example.com"]),
            issue(ZoneIssue::KeyRevoked, Useless, &["k1._domainkey.example.com"]),
            issue(ZoneIssue::KeyUnused, Useless, &["sig1._domainkey.example.com"]),
            issue(ZoneIssue::KeyOfHosting, Useless, &["default._domainkey.example.com"]),
            issue(
                ZoneIssue::TemporaryProof,
                Useless,
                &["_acme-challenge.example.com", "_0123abcd.example.com"]
            ),
            issue(ZoneIssue::DeadAlias, Useless, &["shop.example.com"]),
            issue(ZoneIssue::RetiredServer, Useless, &["old.example.com"]),
            issue(ZoneIssue::OldHosting, Useless, &["cpanel.example.com"]),
            issue(ZoneIssue::ProofUnused, Unsure, &["example.com"]),
        ]
    );

    Ok(())
}

#[laravel::test]
async fn an_app_that_is_long_gone_may_leave_its_name_behind(_app: Application) -> laravel::Result<()> {
    let domain = domain_with(&[
        ("example.com", "A", "192.0.2.10"),
        ("app.example.com", "A", "192.0.2.10"),
        ("new.example.com", "A", "192.0.2.10"),
    ])
    .await?;

    for (hostname, days) in [("app.example.com", 8), ("new.example.com", 6)] {
        let subdomain = create!(Subdomain::factory() { hostname }).await?;
        create!(Monitor {
            subdomain_id: subdomain.id,
            status: MonitorStatus::Down,
            failing_since: laravel::now().timestamp() - (days * 24).hours(),
        })
        .await?;
    }

    assert_eq!(
        issues(&domain, None).await?,
        [issue(ZoneIssue::LongDown, IssueKind::Unsure, &["app.example.com"])]
    );

    Ok(())
}

#[laravel::test]
async fn what_can_be_tidied_up_is_told_as_a_problem(app: Application) -> laravel::Result<()> {
    let domain = domain_with(&[
        GOOGLE_MAIL,
        GOOGLE_SPF,
        DMARC,
        ("webmail.example.com", "A", "192.0.2.10"),
        ("k1._domainkey.example.com", "TXT", "v=DKIM1; p="),
        ("k2._domainkey.example.com", "TXT", "v=DKIM1; p="),
        // This one is made again and again...
        ("_acme-challenge.example.com", "TXT", "Zx81abc"),
    ])
    .await?;
    let graph = Graph::load().await?;
    let mut problems = graph.problems(&[]);
    problems.retain(|problem| matches!(problem.code, ProblemCode::DnsConflict | ProblemCode::DnsLeftover));
    let problems: Vec<_> = problems
        .iter()
        .map(|problem| (problem.code, problem.label.as_str(), &problem.values["count"]))
        .collect();
    assert_eq!(
        problems,
        [
            (ProblemCode::DnsConflict, "example.com", &json!(1)),
            (ProblemCode::DnsLeftover, "example.com", &json!(2)),
        ]
    );

    let page = app
        .get(format!("/zone-checks?domain={}", domain.id))
        .acting_as(&User::factory().create().await?)
        .await;
    page.assert_ok()
        .assert_inertia()
        .component("ZoneChecks/Index")
        .equals("zone.review.findings.0.code", "old_webmail");

    Ok(())
}

#[laravel::test]
async fn a_record_can_be_kept_although_it_looks_unused(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = domain_with(&[GOOGLE_MAIL, GOOGLE_SPF, DMARC, ("mail.example.com", "A", "192.0.2.10")]).await?;
    let key = ZoneRecord::new("mail.example.com", "A", "192.0.2.10").key();
    let unused = [issue(
        ZoneIssue::MailHostUnused,
        IssueKind::Unsure,
        &["mail.example.com"],
    )];
    assert_eq!(issues(&domain, None).await?, unused);

    app.post("/kept-records")
        .json(json!({ "keys": [key] }))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);
    assert_eq!(issues(&domain, None).await?, []);

    let kept = IgnoredDifference::query().first_or_fail().await?;
    app.delete(format!("/kept-records/{}", kept.id))
        .acting_as(&user)
        .await
        .assert_redirect();
    assert_eq!(issues(&domain, None).await?, unused);

    Ok(())
}

/// The zone of example.com, which changes with every request that is sent.
type Zone = Arc<Mutex<Vec<ZoneRecord>>>;

fn live(records: Records) -> Zone {
    Arc::new(Mutex::new(zone(records)))
}

fn contents(zone: &Zone) -> Vec<String> {
    let mut contents: Vec<_> = zone
        .lock()
        .expect("nothing failed")
        .iter()
        .map(|record| format!("{} {} {}", record.name, record.record_type, record.content))
        .collect();
    contents.sort();

    contents
}

fn cloudflare(zone: &Zone) -> HttpFake {
    let zone = zone.clone();
    let split = |record: &ZoneRecord| match record.content.split_once(' ') {
        Some((priority, host)) if record.record_type == "MX" => (host.to_owned(), priority.parse::<u16>().ok()),
        _ => (record.content.clone(), None),
    };

    client::fake()
        .with(
            "cloudflare.com/client/v4/zones/zone-1/dns_records*",
            move |request: &Request| {
                let mut zone = zone.lock().expect("nothing failed");

                if request.method() == "POST" {
                    let data = request.data();
                    let text = |value: &Value, field: &str| value[field].as_str().unwrap_or_default().to_owned();
                    let ids: Vec<_> = data["deletes"].as_array().into_iter().flatten().collect();
                    zone.retain(|record| !ids.iter().any(|item| text(item, "id") == record.key()));
                    zone.extend(data["posts"].as_array().into_iter().flatten().map(|item| {
                        let priority = item["priority"].as_u64().map(|priority| format!("{priority} "));
                        let content = format!("{}{}", priority.unwrap_or_default(), text(item, "content"));

                        ZoneRecord::new(&text(item, "name"), &text(item, "type"), &content)
                    }));
                }

                let records: Vec<_> = zone
                    .iter()
                    .map(|record| {
                        let (content, priority) = split(record);

                        json!({
                            "id": record.key(),
                            "name": record.name,
                            "type": record.record_type,
                            "content": content,
                            "priority": priority,
                            "proxied": false,
                            "ttl": 300,
                        })
                    })
                    .collect();

                json!({ "result": records })
            },
        )
        .with(
            "cloudflare.com/client/v4/zones?*",
            json!({ "result": [{ "id": "zone-1", "name": "example.com", "type": "full" }] }),
        )
        .with("cloudflare-dns.com/dns-query*", json!({ "Status": 3 }))
}

#[laravel::test]
async fn a_domain_is_tidied_up_at_cloudflare_and_back(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let before = [
        ("example.com", "A", "192.0.2.10"),
        ("example.com", "MX", "0 example.com"),
        GOOGLE_MAIL,
        ("example.com", "TXT", "v=spf1 a ~all"),
        ("app.example.com", "A", "192.0.2.10"),
        ("webmail.example.com", "A", "192.0.2.10"),
    ];
    let zone = live(&before);
    let _http = cloudflare(&zone);
    create!(LinkedAccount::factory() {
        source: Source::Cloudflare,
        name: "Cloudflare"
    })
    .await?;
    refresh_inventory().await?;
    assert_eq!(check_zones().await?, 0);
    assert_eq!(DnsRecord::query().count().await?, 3);
    let domain = Domain::query().first_or_fail().await?;

    let edit = |mailbox: &str, fixes: Value, remove: Value| {
        app.post("/zone-edits")
            .json(json!({ "domain_id": domain.id, "mailbox": mailbox, "fixes": fixes, "remove": remove }))
            .acting_as(&user)
    };
    let webmail = ZoneRecord::new("webmail.example.com", "A", "192.0.2.10").key();
    edit(
        "Google",
        json!(["mail_split", "spf_broken", "dmarc_missing"]),
        json!([webmail]),
    )
    .await
    .assert_redirect()
    .assert_valid(&[]);

    let after = [
        "_dmarc.example.com TXT v=DMARC1; p=none",
        "app.example.com A 192.0.2.10",
        "example.com A 192.0.2.10",
        "example.com MX 1 smtp.google.com",
        "example.com TXT v=spf1 include:_spf.google.com a ~all",
    ];
    assert_eq!(contents(&zone), after);
    assert_eq!(issues(&domain, None).await?, []);
    // The inventory follows, and has no difference to show...
    assert_eq!(
        Subdomain::query()
            .order_by(Subdomain::hostname)
            .pluck(Subdomain::hostname)
            .await?,
        ["app.example.com", "example.com"]
    );
    assert_eq!(Graph::load().await?.compare().differences.len(), 0);

    // What was chosen on an old page doesn't exist anymore...
    edit("Google", json!(["mail_split"]), json!([]))
        .await
        .assert_invalid(&["publish"]);
    edit("Google", json!([]), json!([webmail]))
        .await
        .assert_invalid(&["publish"]);
    assert_eq!(contents(&zone), after);

    let done = ZoneEdit::query().first_or_fail().await?;
    assert_eq!((done.removed.0.len(), done.added.0.len()), (3, 2));
    assert_eq!(done.changed_by, user.name);

    let undo = || app.post(format!("/zone-edits/{}/reversal", done.id)).acting_as(&user);
    undo().await.assert_redirect().assert_valid(&[]);
    assert_eq!(contents(&zone), contents(&live(&before)));
    assert_eq!(Subdomain::query().count().await?, 3);
    undo().await.assert_invalid(&["publish"]);

    Ok(())
}

#[laravel::test]
async fn nothing_changes_when_the_dns_is_different_by_now(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let zone = live(&[GOOGLE_MAIL, ("example.com", "TXT", "v=spf1 a ~all"), DMARC]);
    let http = cloudflare(&zone);
    create!(LinkedAccount::factory() {
        source: Source::Cloudflare,
        name: "Cloudflare"
    })
    .await?;
    refresh_inventory().await?;
    check_zones().await?;
    let domain = Domain::query().first_or_fail().await?;

    zone.lock()
        .expect("nothing failed")
        .push(ZoneRecord::new("example.com", "TXT", "v=spf1 mx ~all"));
    app.post("/zone-edits")
        .json(json!({ "domain_id": domain.id, "fixes": ["spf_broken"] }))
        .acting_as(&user)
        .await
        .assert_invalid(&["publish"]);

    http.assert_not_sent(|request| request.method() == "POST");
    assert_eq!(ZoneEdit::query().count().await?, 0);
    // The page shows what is there now...
    assert_eq!(ZoneCheck::query().first_or_fail().await?.records.0.len(), 4);

    Ok(())
}

#[laravel::test]
async fn single_records_are_changed_at_hostinger(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let http = client::fake()
        .with(
            "hostinger.com/api/domains/v1/portfolio/example.com",
            json!({ "name_servers": { "ns1": "ns1.dns-parking.com" } }),
        )
        .with(
            "hostinger.com/api/domains/v1/portfolio",
            json!([{ "domain": "example.com", "status": "active", "expires_at": null }]),
        )
        .with(
            "hostinger.com/api/dns/v1/zones/example.com*",
            move |request: &Request| match request.method().as_str() {
                "GET" => json!([
                    { "name": "@", "type": "MX", "ttl": 300, "records": [
                        { "content": "1 smtp.google.com." }, { "content": "5 mx1.hostinger.com." },
                    ] },
                    { "name": "@", "type": "TXT", "ttl": 300, "records": [
                        { "content": "\"v=spf1 include:_spf.google.com ~all\"" },
                    ] },
                ]),
                _ => json!({ "message": "Request accepted" }),
            },
        )
        .with("hostinger.com/*", json!([]))
        .with("cloudflare-dns.com/dns-query*", json!({ "Status": 3 }));
    create!(LinkedAccount::factory() {
        source: Source::Hostinger,
        name: "Hostinger"
    })
    .await?;
    refresh_inventory().await?;
    check_zones().await?;
    let domain = Domain::query().first_or_fail().await?;

    app.post("/zone-edits")
        .json(json!({ "domain_id": domain.id, "mailbox": "Google", "fixes": ["mail_split", "dmarc_missing"] }))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    http.assert_sent(|request| {
        request.method() == "DELETE"
            && request.data()
                == json!({ "filters": [{ "name": "@", "type": "MX", "content": "5 mx1.hostinger.com." }] })
    });
    http.assert_sent(|request| {
        request.method() == "POST"
            && request.url().ends_with("/zones/example.com/records")
            && request.data()["name"] == "_dmarc"
            && request.data()["type"] == "TXT"
    });

    Ok(())
}

/// A server with cPanel that hosts example.com. It takes one change at a time.
fn cpanel(zone: &Zone, takes: usize) -> HttpFake {
    let zone = zone.clone();
    let encode = |text: &str| BASE64_STANDARD.encode(text);

    client::fake()
        .with(
            "cpanel.example.net:2083/execute/DomainInfo/list_domains*",
            json!({ "status": 1, "data": {
                "main_domain": "example.com", "addon_domains": ["example.org"], "parked_domains": ["blog.cpanel.site"],
                "sub_domains": [],
            } }),
        )
        .with(
            "cpanel.example.net:2083/execute/Email/list_mxs*",
            json!({ "status": 1, "data": [{ "domain": "example.com", "mxcheck": "auto", "detected": "local" }] }),
        )
        .with(
            "cpanel.example.net:2083/execute/Email/set_always_accept*",
            json!({ "status": 1, "data": [] }),
        )
        .with("cpanel.example.net:2083/execute/DNS/*", move |request: &Request| {
            let url = Url::parse(request.url()).expect("the address is valid");
            let sent = |field: &str| -> Vec<String> {
                url.query_pairs()
                    .filter(|(name, _)| name == field)
                    .map(|(_, value)| value.into_owned())
                    .collect()
            };
            let mut zone = zone.lock().expect("nothing failed");

            if sent("zone") != ["example.com"] {
                return json!({ "status": 0, "errors": ["You do not control this domain."], "data": null });
            }

            if url.path().ends_with("mass_edit_zone") {
                let gone: Vec<usize> = sent("remove").iter().filter_map(|line| line.parse().ok()).collect();
                let gone = &gone[..gone.len().min(takes)];
                let mut index = 0;
                zone.retain(|_| {
                    index += 1;
                    !gone.contains(&index)
                });
                zone.extend(sent("add").iter().take(takes).map(|line| {
                    let line: Value = serde_json::from_str(line).expect("the record is valid");
                    let data: Vec<_> = line["data"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect();
                    let text = |field: &str| line[field].as_str().unwrap_or_default().to_owned();

                    ZoneRecord::new(&text("dname"), &text("record_type"), &data.join(" "))
                }));

                return json!({ "status": 1, "data": { "new_serial": "2" } });
            }

            let mut lines = vec![json!({
                "line_index": 0, "type": "record", "record_type": "SOA", "ttl": 300,
                "dname_b64": encode("example.com."),
                "data_b64": [encode("ns1.example.net."), encode("root.example.net."), encode("2026122500")],
            })];
            lines.extend(zone.iter().enumerate().map(|(index, record)| {
                let parts: Vec<_> = if record.record_type == "TXT" {
                    vec![encode(&record.content)]
                } else {
                    record.content.split(' ').map(encode).collect()
                };

                json!({
                    "line_index": index + 1, "type": "record", "record_type": record.record_type, "ttl": 300,
                    "dname_b64": encode(&format!("{}.", record.name)), "data_b64": parts,
                })
            }));

            json!({ "status": 1, "data": lines })
        })
        .with("cloudflare-dns.com/dns-query*", |request: &Request| {
            if request.url().contains("name=example.com&type=2") {
                json!({ "Status": 0, "Answer": [{ "type": 2, "data": "ns1.example.net." }] })
            } else {
                json!({ "Status": 3 })
            }
        })
}

#[laravel::test]
async fn a_domain_at_cpanel_can_be_linked_and_tidied_up(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let zone = live(&[
        ("example.com", "NS", "ns1.example.net"),
        ("example.com", "A", "192.0.2.10"),
        GOOGLE_MAIL,
        GOOGLE_SPF,
        ("app.example.com", "A", "192.0.2.10"),
        ("autodiscover.example.com", "A", "192.0.2.10"),
        ("example-org.example.com", "A", "192.0.2.10"),
        ("webmail.example.com", "A", "192.0.2.10"),
    ]);
    let http = cpanel(&zone, 1);

    app.post("/linked-accounts")
        .json(json!({ "source": "cpanel", "name": "Hosting", "token": "someone:TOKEN" }))
        .acting_as(&user)
        .await
        .assert_invalid(&["address"]);
    app.post("/linked-accounts")
        .json(json!({
            "source": "cpanel", "name": "Hosting", "token": "someone:TOKEN", "address": "cpanel.example.net",
        }))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);
    http.assert_sent(|request| request.header("authorization") == Some("cpanel someone:TOKEN"));

    // Its own names aren't part of the infrastructure, but they are in DNS...
    assert_eq!(
        Subdomain::query()
            .order_by(Subdomain::hostname)
            .pluck(Subdomain::hostname)
            .await?,
        ["app.example.com", "example.com"]
    );
    let domain = Domain::query()
        .filter(Domain::name.eq("example.com"))
        .first_or_fail()
        .await?;
    let names: Vec<_> = issues(&domain, None)
        .await?
        .into_iter()
        .map(|(code, ..)| code)
        .collect();
    assert_eq!(
        names,
        [
            ZoneIssue::HostingKeepsMail,
            ZoneIssue::MailSetupElsewhere,
            ZoneIssue::OldWebmail,
            ZoneIssue::DmarcMissing,
        ]
    );

    let keys =
        ["autodiscover.example.com", "webmail.example.com"].map(|name| ZoneRecord::new(name, "A", "192.0.2.10").key());
    app.post("/zone-edits")
        .json(json!({
            "domain_id": domain.id, "fixes": ["hosting_keeps_mail", "dmarc_missing"], "remove": keys,
        }))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    assert_eq!(
        contents(&zone),
        [
            "_dmarc.example.com TXT v=DMARC1; p=none",
            "app.example.com A 192.0.2.10",
            "example-org.example.com A 192.0.2.10",
            "example.com A 192.0.2.10",
            "example.com MX 1 smtp.google.com",
            "example.com NS ns1.example.net",
            "example.com TXT v=spf1 include:_spf.google.com ~all",
        ]
    );
    http.assert_sent(|request| request.url().contains("set_always_accept") && request.url().contains("mxcheck=remote"));
    assert_eq!(issues(&domain, None).await?, []);

    // Both are undone together...
    let done = ZoneEdit::query().first_or_fail().await?;
    app.post(format!("/zone-edits/{}/reversal", done.id))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);
    http.assert_sent(|request| request.url().contains("set_always_accept") && request.url().contains("mxcheck=local"));
    let codes: Vec<_> = issues(&domain, None)
        .await?
        .into_iter()
        .map(|(code, ..)| code)
        .collect();
    assert!(codes.contains(&ZoneIssue::HostingKeepsMail) && codes.contains(&ZoneIssue::DmarcMissing));
    let observation = LinkedAccount::query().first_or_fail().await?.observation;
    assert!(observation.mail_routings[0].is_local);

    Ok(())
}

async fn link_cpanel(app: &Application, user: &User) {
    app.post("/linked-accounts")
        .json(json!({
            "source": "cpanel", "name": "Hosting", "token": "someone:TOKEN", "address": "cpanel.example.net",
        }))
        .acting_as(user)
        .await
        .assert_redirect()
        .assert_valid(&[]);
}

async fn hostnames() -> laravel::Result<Vec<String>> {
    Subdomain::query()
        .order_by(Subdomain::hostname)
        .pluck(Subdomain::hostname)
        .await
}

/// What the providers report differently from the inventory, apart from what was ignored.
async fn differences() -> laravel::Result<Vec<(DifferenceKind, String)>> {
    let graph = Graph::load().await?;

    Ok(graph
        .compare()
        .differences
        .into_iter()
        .filter(|difference| difference.ignored_id.is_none())
        .map(|difference| (difference.kind, difference.label))
        .collect())
}

#[laravel::test]
async fn cpanel_leaves_out_the_names_it_makes_below_subdomains_too(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let zone = live(&[
        ("example.com", "NS", "ns1.example.net"),
        ("example.com", "A", "192.0.2.10"),
        ("www.example.com", "CNAME", "example.com"),
        ("api.example.com", "A", "192.0.2.10"),
        ("autoconfig.api.example.com", "A", "192.0.2.10"),
        ("AutoDiscover.API.example.com", "A", "192.0.2.10"),
        ("www.autoconfig.api.example.com", "CNAME", "autoconfig.api.example.com"),
        ("www.api.example.com", "CNAME", "api.example.com"),
        ("mail.api.example.com", "CNAME", "example.com"),
        ("ftp.api.example.com", "A", "192.0.2.10"),
        ("lpj.api.example.com", "A", "198.51.100.7"),
        ("cpcalendars.lpj.api.example.com", "A", "192.0.2.10"),
        ("webdisk.lpj.api.example.com", "CNAME", "example.com"),
        ("corp.example.com", "A", "198.51.100.8"),
        ("autodiscover.corp.example.com", "CNAME", "autodiscover.outlook.com"),
        ("www.corp.example.com", "A", "198.51.100.9"),
        ("app.example.com", "A", "192.0.2.10"),
        ("*.app.example.com", "A", "192.0.2.10"),
        ("cpanel.nothing.example.com", "A", "192.0.2.10"),
        ("example-org.example.com", "A", "192.0.2.10"),
        ("autoconfig.example-org.example.com", "A", "192.0.2.10"),
        ("ipv6.example.com", "AAAA", "2001:db8::10"),
        ("localhost.example.com", "A", "127.0.0.1"),
        ("loop.example.com", "AAAA", "::1"),
        ("blog.example.com", "A", "192.0.2.10"),
    ]);
    let _http = cpanel(&zone, 1);

    link_cpanel(&app, &user).await;

    // A temporary domain of the account doesn't hide a name that starts like it either...
    assert_eq!(
        hostnames().await?,
        [
            "*.app.example.com",
            "api.example.com",
            "app.example.com",
            "autodiscover.corp.example.com",
            "blog.example.com",
            "corp.example.com",
            "cpanel.nothing.example.com",
            "example.com",
            "ftp.api.example.com",
            "lpj.api.example.com",
            "mail.api.example.com",
            "www.corp.example.com",
            "www.example.com",
        ]
    );
    let observation = LinkedAccount::query().first_or_fail().await?.observation;
    let domains: Vec<_> = observation.domains.iter().map(|domain| &*domain.name).collect();
    assert_eq!(domains, ["example.com", "example.org"]);
    assert_eq!(differences().await?, []);

    Ok(())
}

#[laravel::test]
async fn an_edit_at_cpanel_leaves_out_what_cpanel_made(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let zone = live(&[
        ("example.com", "NS", "ns1.example.net"),
        ("example.com", "A", "192.0.2.10"),
        ("api.example.com", "A", "192.0.2.10"),
        ("autoconfig.api.example.com", "A", "192.0.2.10"),
    ]);
    let _http = cpanel(&zone, 1);
    link_cpanel(&app, &user).await;
    let domain = Domain::query()
        .filter(Domain::name.eq("example.com"))
        .first_or_fail()
        .await?;

    let key = ZoneRecord::new("autoconfig.api.example.com", "A", "192.0.2.10").key();
    app.post("/zone-edits")
        .json(json!({ "domain_id": domain.id, "fixes": [], "remove": [key] }))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);
    // Undoing it adds the record again...
    let edit = ZoneEdit::query().first_or_fail().await?;
    app.post(format!("/zone-edits/{}/reversal", edit.id))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    assert!(contents(&zone).contains(&"autoconfig.api.example.com A 192.0.2.10".to_owned()));
    assert_eq!(hostnames().await?, ["api.example.com", "example.com"]);
    assert_eq!(differences().await?, []);

    Ok(())
}

#[laravel::test]
async fn what_cpanel_made_leaves_the_inventory_unless_a_person_touched_it(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    // Without the subdomain itself, these are names like any other...
    let zone = live(&[
        ("example.com", "NS", "ns1.example.net"),
        ("example.com", "A", "192.0.2.10"),
        ("autoconfig.api.example.com", "A", "192.0.2.10"),
        ("webmail.api.example.com", "A", "192.0.2.10"),
    ]);
    let _http = cpanel(&zone, 1);
    link_cpanel(&app, &user).await;
    // An earlier version took in what cPanel made below the domain itself too...
    let domain = Domain::query()
        .filter(Domain::name.eq("example.com"))
        .first_or_fail()
        .await?;
    let added = |name: &str| lang::get!(":name was added from :source.", name = name, source = "Hosting");
    let ipv6 = create!(Subdomain {
        hostname: "ipv6.example.com",
        domain_id: Some(domain.id)
    })
    .await?;
    Change::record(&ipv6, ChangeAction::Create, added("ipv6.example.com")).await?;
    let record = create!(DnsRecord {
        subdomain: &ipv6,
        record_type: "AAAA",
        target: "2001:db8::10"
    })
    .await?;
    Change::record(&record, ChangeAction::Create, added("ipv6.example.com AAAA")).await?;
    assert_eq!(
        hostnames().await?,
        [
            "autoconfig.api.example.com",
            "example.com",
            "ipv6.example.com",
            "webmail.api.example.com",
        ]
    );
    let webmail = Subdomain::query()
        .filter(Subdomain::hostname.eq("webmail.api.example.com"))
        .first_or_fail()
        .await?;
    app.put(format!("/subdomains/{}", webmail.id))
        .acting_as(&user)
        .json(json!({
            "hostname": "webmail.api.example.com",
            "details": { "lifecycle": "active", "notes": "Kotak surat tim." },
        }))
        .await
        .assert_redirect()
        .assert_valid(&[]);
    zone.lock().expect("nothing failed").extend([
        ZoneRecord::new("api.example.com", "A", "192.0.2.10"),
        ZoneRecord::new("ipv6.example.com", "AAAA", "2001:db8::10"),
    ]);

    // Nothing is removed without a click while the inventory isn't kept up by itself...
    GraphSetting::set_flag("auto_apply_sync", false).await?;
    refresh_inventory().await?;
    assert_eq!(
        hostnames().await?,
        [
            "autoconfig.api.example.com",
            "example.com",
            "ipv6.example.com",
            "webmail.api.example.com",
        ]
    );
    assert_eq!(
        differences().await?,
        [(DifferenceKind::Missing, "api.example.com A".to_owned())]
    );

    GraphSetting::set_flag("auto_apply_sync", true).await?;
    refresh_inventory().await?;
    assert_eq!(
        hostnames().await?,
        ["api.example.com", "example.com", "webmail.api.example.com"]
    );
    // cPanel still has the one that a person touched...
    assert_eq!(differences().await?, []);

    let deletions = async || {
        Change::query()
            .filter(Change::action.eq(ChangeAction::Delete) & Change::entity_type.eq(EntityType::Subdomain))
            .get()
            .await
    };
    let removed = deletions().await?;
    let deletion = removed
        .iter()
        .find(|change| change.entity_id == Some(ipv6.id))
        .expect("the name was removed")
        .clone();
    assert!(deletion.is_restorable());
    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    refresh_inventory().await?;

    assert_eq!(
        hostnames().await?,
        [
            "api.example.com",
            "example.com",
            "ipv6.example.com",
            "webmail.api.example.com"
        ]
    );
    assert_eq!(DnsRecord::find_or_fail(record.id).await?.target, "2001:db8::10");
    assert_eq!(differences().await?, []);
    assert_eq!(deletions().await?.len(), removed.len());

    Ok(())
}

#[laravel::test]
async fn what_a_person_published_stays_although_cpanel_makes_its_like(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let zone = live(&[
        ("example.com", "NS", "ns1.example.net"),
        ("example.com", "A", "192.0.2.10"),
        ("ipv6.example.com", "AAAA", "2001:db8::10"),
    ]);
    let _http = cpanel(&zone, 1);
    link_cpanel(&app, &user).await;
    let domain = Domain::query()
        .filter(Domain::name.eq("example.com"))
        .first_or_fail()
        .await?;
    // An earlier version took in what cPanel made, and wrote down where from only in the summary...
    let ipv6 = create!(Subdomain {
        hostname: "ipv6.example.com",
        domain_id: Some(domain.id)
    })
    .await?;
    let record = create!(DnsRecord {
        subdomain: &ipv6,
        record_type: "AAAA",
        target: "2001:db8::10"
    })
    .await?;
    for (entity, name) in [
        (EntityKey::from(&ipv6), "ipv6.example.com"),
        (EntityKey::from(&record), "ipv6.example.com AAAA"),
    ] {
        create!(Change {
            entity_type: entity.entity_type,
            entity_id: entity.id,
            action: ChangeAction::Create,
            summary: lang::get!(":name was added from :source.", name = name, source = "Hosting"),
            changed_at: laravel::now().timestamp(),
        })
        .await?;
    }

    // A person then settled a difference at cPanel, which changed nothing here...
    let mut record = record;
    update!(record { target: "2001:db8::11" }).await?;
    publish_record(&record, RecordEdit::Changed { from: "2001:db8::10" }).await?;
    assert!(contents(&zone).contains(&"ipv6.example.com AAAA 2001:db8::11".to_owned()));
    refresh_inventory().await?;

    assert_eq!(DnsRecord::find_or_fail(record.id).await?.target, "2001:db8::11");
    assert_eq!(hostnames().await?, ["example.com", "ipv6.example.com"]);

    Ok(())
}

#[laravel::test]
async fn cpanel_can_say_why_it_refuses_a_change(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = domain_with(&[GOOGLE_MAIL, GOOGLE_SPF]).await?;
    let mut account = LinkedAccount::query().first_or_fail().await?;
    update!(account {
        source: Source::Cpanel,
        address: "https://cpanel.example.net:2083",
        observation: Observation {
            domains: vec![ObservedDomain {
                name: "example.com".to_owned(),
                is_registered: false,
                expires_on: None,
                auto_renew: None,
                nameservers: Vec::new(),
                records: Some(Vec::new()),
                delegated: Vec::new(),
            }],
            mail_routings: vec![ObservedRouting {
                domain: "example.org".to_owned(),
                is_local: true,
            }],
            ..Observation::default()
        },
    })
    .await?;
    let _http = client::fake().with(
        "cpanel.example.net:2083/*",
        json!({ "status": 0, "errors": ["The zone is locked."], "data": null }),
    );

    app.post("/zone-edits")
        .json(json!({ "domain_id": domain.id, "fixes": ["dmarc_missing"] }))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("publish", "Cloudflare menolak perubahan ini: The zone is locked.")]);

    Ok(())
}

#[laravel::test]
async fn a_domain_that_no_account_hosts_is_looked_up_in_public_dns(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = create!(Domain { name: "example.com" }).await?;
    let _http = client::fake().with("cloudflare-dns.com/dns-query*", |request: &Request| {
        let url = Url::parse(request.url()).expect("the address is valid");
        let asked: Vec<_> = url.query_pairs().map(|(_, value)| value.into_owned()).collect();
        let answer = match (asked[0].as_str(), asked[1].as_str()) {
            ("example.com", "15") => json!([{ "type": 15, "data": "1 smtp.google.com." }]),
            ("example.com", "16") => json!([{ "type": 16, "data": "\"v=spf1 include:_spf.google.com ~all\"" }]),
            ("autodiscover.example.com", "1") => json!([{ "type": 1, "data": "192.0.2.20" }]),
            // Every other name leads to the website...
            (name, "1") if name.ends_with("example.com") => json!([{ "type": 1, "data": "192.0.2.10" }]),
            _ => json!([]),
        };

        json!({ "Status": 0, "Answer": answer })
    });
    assert_eq!(check_zones().await?, 0);

    let check = ZoneCheck::query().first_or_fail().await?;
    assert_eq!(check.linked_account_id, None);
    let found: Vec<_> = check
        .records
        .0
        .iter()
        .map(|record| (&*record.name, &*record.record_type))
        .collect();
    assert_eq!(
        found,
        [
            ("example.com", "A"),
            ("example.com", "MX"),
            ("example.com", "TXT"),
            ("*.example.com", "A"),
            ("autodiscover.example.com", "A"),
        ]
    );
    let codes: Vec<_> = issues(&domain, None)
        .await?
        .into_iter()
        .map(|(code, ..)| code)
        .collect();
    assert_eq!(codes, [ZoneIssue::MailSetupElsewhere, ZoneIssue::DmarcMissing]);

    app.post("/zone-edits")
        .json(json!({ "domain_id": domain.id, "fixes": ["dmarc_missing"] }))
        .acting_as(&user)
        .await
        .assert_invalid(&["publish"]);

    let page = app
        .get(format!("/zone-checks?domain={}", domain.id))
        .acting_as(&user)
        .await;
    page.assert_ok();

    Ok(())
}
