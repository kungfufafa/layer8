use app::graph::{Graph, ProblemCode, Severity};
use app::models::{Certificate, DnsRecord, Hop, HopCategory, HopListener, Ip, Monitor, Subdomain, User};
use laravel::db::{self, values};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel::time::civil::Date;

async fn due() -> laravel::Result<Vec<(Severity, i64)>> {
    let graph = Graph::load().await?;

    Ok(graph
        .problems(&graph.paths())
        .into_iter()
        .filter(|problem| problem.code == ProblemCode::CertificateRenewalDue)
        .map(|problem| (problem.severity, problem.values["days"].as_i64().unwrap_or_default()))
        .collect())
}

fn in_days(days: i64) -> laravel::Result<Date> {
    Ok(laravel::now().date().checked_add(days.days())?)
}

async fn certificate_of(hostname: &str) -> laravel::Result<(Subdomain, Certificate)> {
    let subdomain = create!(Subdomain::factory() { hostname }).await?;
    let ip = create!(Ip { address: "192.0.2.10" }).await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "192.0.2.10"
    })
    .await?;
    let hop = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy
    })
    .await?;
    let listener = create!(HopListener {
        hop: &hop,
        ip: &ip,
        port: 443u16
    })
    .await?;
    let certificate = create!(Certificate {
        listener: &listener,
        hostnames: hostname,
        issuer: "Sectigo"
    })
    .await?;

    Ok((subdomain, certificate))
}

#[laravel::test]
async fn a_certificate_that_nothing_reads_warns_like_other_expiries(_app: Application) -> laravel::Result<()> {
    let (_, mut certificate) = certificate_of("shop.example.com").await?;
    assert!(due().await?.is_empty());

    for (days, expected) in [
        (60, vec![]),
        (20, vec![(Severity::Warning, 20)]),
        (5, vec![(Severity::Error, 5)]),
        (-2, vec![(Severity::Error, -2)]),
    ] {
        update!(certificate {
            expires_at: in_days(days)?
        })
        .await?;
        assert_eq!(due().await?, expected, "{days} days");
    }

    update!(certificate { auto_renew: true }).await?;
    assert_eq!(due().await?, [(Severity::Error, -2)]);

    update!(certificate {
        expires_at: in_days(5)?
    })
    .await?;
    assert!(due().await?.is_empty());

    update!(certificate {
        lifecycle: app::models::Lifecycle::Decommissioned,
        auto_renew: false
    })
    .await?;
    assert!(due().await?.is_empty());

    Ok(())
}

#[laravel::test]
async fn a_monitor_that_reads_the_certificate_has_the_last_word(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (subdomain, mut certificate) = certificate_of("shop.example.com").await?;
    update!(certificate {
        expires_at: in_days(3)?
    })
    .await?;
    assert_eq!(due().await?, [(Severity::Error, 3)]);

    let expiry = (laravel::now() + (10 * 24).hours()).timestamp();
    create!(Monitor {
        subdomain_id: subdomain.id,
        certificate_expires_at: expiry
    })
    .await?;

    assert!(due().await?.is_empty());
    let graph = Graph::load().await?;
    let problems = graph.problems(&graph.paths());
    let expiring: Vec<_> = problems
        .iter()
        .filter(|problem| problem.code == ProblemCode::CertificateExpiring)
        .collect();
    assert_eq!(expiring.len(), 1);

    let expiry = graph.certificate_expiry(&certificate, &graph.paths());
    assert_eq!(expiry.days_left, Some(10));
    assert_eq!(expiry.watched_by, Some((&subdomain).into()));

    app.get("/renewals")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Renewals/Index")
        .has_count("certificates", 0);

    // Behind a provider that shows its own certificate, the monitor reads that one instead...
    let mut record = DnsRecord::query().first_or_fail().await?;
    update!(record { proxied: true }).await?;
    assert_eq!(due().await?, [(Severity::Error, 3)]);

    app.get("/renewals")
        .acting_as(&user)
        .await
        .assert_inertia()
        .has_count("certificates", 1)
        .equals("certificates.0.id", certificate.id)
        .equals("certificates.0.expiry.days_left", 3);

    Ok(())
}

#[laravel::test]
async fn the_expiry_is_entered_on_the_form(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (_, certificate) = certificate_of("shop.example.com").await?;
    let expires_at = in_days(45)?.to_string();

    app.put(format!("/certificates/{}", certificate.id))
        .acting_as(&user)
        .json(json!({
            "listener_id": certificate.listener_id,
            "hostnames": "shop.example.com",
            "expires_at": expires_at,
            "details": { "lifecycle": "active" },
        }))
        .await
        .assert_valid(&[]);

    app.assert_database_has(
        "certificates",
        json!({ "id": certificate.id, "expires_at": expires_at }),
    )
    .await;
    app.get("/certificates")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("items.0.facts.expiry.days_left", 45);

    app.put(format!("/certificates/{}", certificate.id))
        .acting_as(&user)
        .json(json!({
            "listener_id": certificate.listener_id,
            "hostnames": "shop.example.com",
            "expires_at": "kapan-kapan",
            "details": { "lifecycle": "active" },
        }))
        .await
        .assert_invalid(&["expires_at"]);

    Ok(())
}

#[laravel::test]
async fn certificates_from_before_keep_their_rows(app: Application) -> laravel::Result<()> {
    let (_, certificate) = certificate_of("shop.example.com").await?;
    db::table("migrations")
        .filter(db::col("migration").eq("2026_12_26_150001_add_expiry_to_certificates"))
        .delete()
        .await?;
    db::default_connection()?
        .schema()
        .alter("certificates", |table| {
            table.drop_column("expires_at");
        })
        .await?;
    db::table("certificates")
        .insert(values! { slug: "old", listener_id: certificate.listener_id, hostnames: "old.example.com" })
        .await?;

    for _ in 0..2 {
        app.command("migrate").await.assert_successful();
        db::table("migrations")
            .filter(db::col("migration").eq("2026_12_26_150001_add_expiry_to_certificates"))
            .delete()
            .await?;
    }

    app.assert_database_has(
        "certificates",
        json!({ "id": certificate.id, "issuer": "Sectigo", "expires_at": null }),
    )
    .await;
    app.assert_database_has("certificates", json!({ "slug": "old", "hostnames": "old.example.com" }))
        .await;
    assert!(due().await?.is_empty());

    Ok(())
}
