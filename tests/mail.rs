use app::actions::{check_mail, relate};
use app::graph::{Graph, Problem, ProblemCode};
use app::models::{Domain, Lifecycle, MailCheck, Provider, RelationType, User};
use app::sources::{SpfFault, greet, read_mail_records};
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use url::Url;

const CLOUDFLARE: &str = "cloudflare-dns.com/dns-query*";
const GOOGLE: &str = "dns.google/resolve*";

const A: &str = "1";
const NS: &str = "2";
const MX: &str = "15";
const TXT: &str = "16";

type Records = Vec<(&'static str, &'static str, &'static str)>;

/// Public DNS, in which only these records exist.
fn dns(records: Records) -> HttpFake {
    client::fake().with(CLOUDFLARE, move |request: &Request| {
        let url = Url::parse(request.url()).expect("the address is valid");
        let asked = |field| {
            url.query_pairs()
                .find(|(name, _)| name == field)
                .map(|(_, value)| value.into_owned())
                .unwrap_or_default()
        };
        let answers: Vec<Value> = records
            .iter()
            .filter(|(name, record_type, _)| asked("name") == *name && asked("type") == *record_type)
            .map(|(_, record_type, data)| json!({ "type": record_type.parse::<u16>().unwrap_or(0), "data": data }))
            .collect();

        json!({ "Status": if answers.is_empty() { 3 } else { 0 }, "Answer": answers })
    })
}

/// Everything that a domain needs to receive and send email at Google.
fn healthy() -> Records {
    vec![
        ("example.com", NS, "ns2.dns-host.example."),
        ("example.com", NS, "ns1.dns-host.example."),
        ("example.com", MX, "1 SMTP.google.com."),
        ("smtp.google.com", A, "127.0.0.1"),
        ("example.com", TXT, "\"v=spf1 include:_spf.goo\" \"gle.com ~all\""),
        ("example.com", TXT, "\"some-site-verification=abc\""),
        (
            "_spf.google.com",
            TXT,
            "\"v=spf1 ip4:192.0.2.0/24 ip6:2001:db8::/32 ~all\"",
        ),
        ("_dmarc.example.com", TXT, "\"v=DMARC1; p=none\""),
        ("google._domainkey.example.com", TXT, "\"v=DKIM1; k=rsa; p=MIIB\""),
    ]
}

/// The same as [`healthy`], with other records of these names and types.
fn healthy_except(changes: Records) -> Records {
    let mut records = healthy();
    records.retain(|(name, record_type, _)| {
        !changes
            .iter()
            .any(|(changed, changed_type, _)| (changed, changed_type) == (name, record_type))
    });
    records.extend(changes.into_iter().filter(|(_, _, data)| !data.is_empty()));

    records
}

async fn mail_problems() -> laravel::Result<Vec<Problem>> {
    let graph = Graph::load().await?;
    let mut problems = graph.problems(&graph.paths());
    problems.retain(|problem| {
        !matches!(
            problem.code,
            ProblemCode::DomainRegistrarUnknown
                | ProblemCode::DomainDnsHostUnknown
                | ProblemCode::PaidWithoutSubscription
                | ProblemCode::ProjectMissing
        )
    });

    Ok(problems)
}

async fn codes_with(records: Records) -> laravel::Result<Vec<ProblemCode>> {
    let _http = dns(records);
    assert_eq!(check_mail().await?, 0);

    Ok(mail_problems().await?.iter().map(|problem| problem.code).collect())
}

#[laravel::test]
async fn email_that_goes_straight_to_its_mailbox_is_fine(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = create!(Domain { name: "example.com" }).await?;
    create!(Domain { name: "example.org" }).await?;
    create!(Domain {
        name: "example.net",
        lifecycle: Lifecycle::Decommissioned
    })
    .await?;

    {
        let _http = dns(healthy());
        app.post("/mail-checks")
            .from("/mail-checks")
            .acting_as(&user)
            .await
            .assert_redirect_to("/mail-checks");
    }

    assert!(mail_problems().await?.is_empty());
    assert_eq!(MailCheck::query().count().await?, 2);

    app.get("/mail-checks")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("MailChecks/Index")
        .has_count("domains", 2)
        .equals("domains.0.route.dns_host", "dns-host.example")
        .equals("domains.0.route.arrivals", json!(["Google"]))
        .equals("domains.0.route.mailbox", "Google")
        .equals("domains.0.route.is_detour", false)
        .equals("domains.0.route.records.dkim", json!(["google"]))
        .equals("domains.1.route.arrivals", json!([]));

    app.get("/domains")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("items.data.0.id", domain.id)
        .equals("items.data.0.facts.mail.mailbox", "Google");

    Ok(())
}

#[laravel::test]
async fn email_that_makes_a_detour_is_reported(_app: Application) -> laravel::Result<()> {
    let domain = create!(Domain { name: "example.com" }).await?;
    let google = create!(Provider::factory() { name: "Google Workspace" }).await?;
    let hosting = create!(Provider::factory() { name: "Contoh Hosting" }).await?;
    let through_hosting = || {
        healthy_except(vec![
            ("example.com", MX, "0 srv1.hosting.example."),
            ("srv1.hosting.example", A, "127.0.0.1"),
        ])
    };

    // Where the mailboxes are can't be told from DNS...
    assert!(!codes_with(through_hosting()).await?.contains(&ProblemCode::MailDetour));

    relate(&domain, RelationType::MailAt, &google).await?;
    let problems = mail_problems().await?;
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].code, ProblemCode::MailDetour);
    assert_eq!(problems[0].values["arrival"], "hosting.example");
    assert_eq!(problems[0].values["mailbox"], "Google Workspace");

    relate(&domain, RelationType::MailAt, &hosting).await?;
    assert!(mail_problems().await?.is_empty());

    // Some services never have mailboxes...
    let through_relay = healthy_except(vec![
        ("example.com", MX, "1 route1.mx.cloudflare.net."),
        ("route1.mx.cloudflare.net", A, "127.0.0.1"),
    ]);
    assert_eq!(codes_with(through_relay).await?, [ProblemCode::MailDetour]);

    Ok(())
}

#[laravel::test]
async fn email_that_cannot_arrive_is_reported(_app: Application) -> laravel::Result<()> {
    let domain = create!(Domain { name: "example.com" }).await?;
    let google = create!(Provider::factory() { name: "Google Workspace" }).await?;

    let without_address = healthy_except(vec![("smtp.google.com", A, "")]);
    assert_eq!(codes_with(without_address).await?, [ProblemCode::MailUndeliverable]);

    // Google asks for a server that doesn't exist, as proof of who owns the domain...
    let with_proof = healthy_except(vec![
        ("example.com", MX, "1 smtp.google.com."),
        ("example.com", MX, "15 abc123.mx-verification.google.com."),
    ]);
    assert!(codes_with(with_proof).await?.is_empty());

    let with_leftovers = healthy_except(vec![
        ("example.com", MX, "1 smtp.google.com."),
        ("example.com", MX, "10 srv1.hosting.example."),
        ("srv1.hosting.example", A, "127.0.0.1"),
    ]);
    assert_eq!(codes_with(with_leftovers).await?, [ProblemCode::MailSplit]);

    // A domain without email is fine, unless it should have some...
    let without_mail = || healthy_except(vec![("example.com", MX, "0 .")]);
    assert!(codes_with(without_mail()).await?.is_empty());
    relate(&domain, RelationType::MailAt, &google).await?;
    assert_eq!(codes_with(without_mail()).await?, [ProblemCode::MailUndeliverable]);

    let _http = client::fake()
        .with(CLOUDFLARE, json!({ "Status": 2 }))
        .with(GOOGLE, json!({ "Status": 2 }));
    check_mail().await?;
    assert_eq!(mail_problems().await?[0].code, ProblemCode::NameserversSilent);

    Ok(())
}

#[laravel::test]
async fn email_that_others_cannot_trust_is_reported(_app: Application) -> laravel::Result<()> {
    create!(Domain { name: "example.com" }).await?;

    let unprotected = healthy_except(vec![
        ("example.com", TXT, ""),
        ("_dmarc.example.com", TXT, ""),
        ("google._domainkey.example.com", TXT, "\"v=DKIM1; p=\""),
    ]);
    assert_eq!(
        codes_with(unprotected).await?,
        [
            ProblemCode::SpfMissing,
            ProblemCode::DkimMissing,
            ProblemCode::DmarcMissing
        ]
    );

    let without_google = healthy_except(vec![("example.com", TXT, "\"v=spf1 +a +mx ip4:192.0.2.1 ~all\"")]);
    assert_eq!(codes_with(without_google).await?, [ProblemCode::SpfIncomplete]);

    let through_another = healthy_except(vec![
        ("example.com", TXT, "\"v=spf1 include:spf.example.org -all\""),
        ("spf.example.org", TXT, "\"v=spf1 redirect=_spf.google.com\""),
    ]);
    assert!(codes_with(through_another).await?.is_empty());

    Ok(())
}

#[laravel::test]
async fn spf_records_that_receivers_ignore_are_recognized(_app: Application) -> laravel::Result<()> {
    let cases = [
        ("v=spf1 a mx:mail.example.com/24 ip4:192.0.2.1 ptr ?all", None),
        (
            "v=spf1 exists:%{i}.example.org include:%{d}.example.org exp=why.example.org -all",
            None,
        ),
        (
            "v=spf1 +mx ~allsome-domain-verification=abc",
            Some(SpfFault::InvalidTerm("~allsome-domain-verification=abc".to_owned())),
        ),
        (
            "v=spf1 ip4:192.0.2.300 ~all",
            Some(SpfFault::InvalidTerm("ip4:192.0.2.300".to_owned())),
        ),
        (
            "v=spf1 include:gone.example.org ~all",
            Some(SpfFault::EmptyInclude("gone.example.org".to_owned())),
        ),
        (
            "v=spf1 a:a.example.org a:b.example.org a:c.example.org a:d.example.org include:more.example.org ~all",
            Some(SpfFault::TooManyLookups),
        ),
    ];

    for (text, fault) in cases {
        let _http = dns(healthy_except(vec![
            ("example.com", TXT, text),
            (
                "more.example.org",
                TXT,
                "v=spf1 a mx ptr a:e.example.org a:f.example.org a:g.example.org ~all",
            ),
        ]));
        let records = read_mail_records("example.com").await.expect("DNS can be read");

        assert_eq!(records.spf.expect("there is a record").fault, fault, "{text}");
    }

    let _http = dns(healthy_except(vec![
        ("example.com", TXT, "v=spf1 a ~all"),
        ("example.com", TXT, "v=spf1 mx ~all"),
    ]));
    let records = read_mail_records("example.com").await.expect("DNS can be read");
    assert_eq!(records.spf.expect("there is a record").fault, Some(SpfFault::Repeated));

    Ok(())
}

#[laravel::test]
async fn what_was_found_stays_when_dns_cannot_be_reached(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let mut domain = create!(Domain { name: "example.com" }).await?;
    codes_with(healthy()).await?;
    let check = MailCheck::query().first_or_fail().await?;
    app.travel(1.hours());

    {
        let _http = client::fake()
            .with(CLOUDFLARE, client::failed_connection())
            .with(GOOGLE, 503);
        assert_eq!(check_mail().await?, 1);
        app.post("/mail-checks").acting_as(&user).await.assert_redirect();
    }

    let same = MailCheck::query().first_or_fail().await?;
    assert_eq!(
        (same.records, same.checked_at),
        (check.records.clone(), check.checked_at)
    );

    // The other resolver is asked when one can't be reached...
    let _http = client::fake()
        .with(CLOUDFLARE, client::failed_connection())
        .with(GOOGLE, json!({ "Status": 0 }));
    assert_eq!(check_mail().await?, 0);
    let updated = MailCheck::query().first_or_fail().await?;
    assert_eq!(updated.id, check.id);
    assert!(updated.records.servers.is_empty() && updated.checked_at > check.checked_at);

    update!(domain {
        lifecycle: Lifecycle::Decommissioned
    })
    .await?;
    assert!(mail_problems().await?.is_empty());

    Ok(())
}

#[laravel::test]
async fn mail_servers_are_timed_until_they_say_hello(_app: Application) -> laravel::Result<()> {
    for (greeting, is_welcome) in [("220 mail.example.com ESMTP\r\n", true), ("554 Go away\r\n", false)] {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let server = async {
            let (mut connection, _) = listener.accept().await?;

            connection.write_all(greeting.as_bytes()).await
        };

        let (greeting_ms, sent) = tokio::join!(greet(address), server);
        sent?;
        assert_eq!(greeting_ms.is_some(), is_welcome);
    }

    Ok(())
}
