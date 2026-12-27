use app::actions::{delete_entity, relate};
use app::graph::Graph;
use app::http::handlers::imports;
use app::models::{
    Change, Client, DnsRecord, Domain, EntityType, ImportDraft, LinkedAccount, Project, Provider, RelationType, Source,
    User,
};
use app::seeders;
use app::sources::{Observation, ObservedDomain};
use laravel::http::client::{self, Attachment};
use laravel::inertia::AssertablePage;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel::time::civil::{Date, date};
use serde_json::{Map, Value};

/// Reads a file into a draft as `user`.
async fn read_file(
    app: &Application,
    user: &User,
    name: &str,
    field: (&str, &str),
    text: &str,
) -> laravel::Result<u64> {
    app.post("/imports")
        .acting_as(user)
        .attach("file", Attachment::from_data(text.as_bytes().to_vec(), name))
        .form([field])
        .await
        .assert_redirect();

    Ok(ImportDraft::query().latest(ImportDraft::id).first_or_fail().await?.id)
}

/// The rows of the preview of a draft, as its page gets them.
async fn preview(app: &Application, user: &User, draft: u64) -> Vec<Value> {
    let response = app.get(format!("/imports/{draft}")).acting_as(user).await;
    let page = response.assert_ok().assert_inertia();
    page.component("Imports/Show");

    page.prop("rows").and_then(Value::as_array).cloned().unwrap_or_default()
}

/// What each line became, as `line status`.
fn statuses(rows: &[Value]) -> Vec<String> {
    rows.iter()
        .map(|row| {
            format!(
                "{} {}",
                row["result"]["line"],
                row["result"]["status"].as_str().unwrap_or_default()
            )
        })
        .collect()
}

/// The lines to save, with what the preview saw of each.
fn seen(rows: &[Value]) -> Value {
    let seen: Map<String, Value> = rows
        .iter()
        .filter(|row| row["result"]["status"] != "left_out")
        .map(|row| (row["result"]["line"].to_string(), row["result"]["seen"].clone()))
        .collect();

    json!({ "seen": seen })
}

async fn confirm(app: &Application, user: &User, draft: u64, rows: &[Value]) -> laravel::testing::TestResponse {
    let page = format!("/imports/{draft}");

    app.post(format!("{page}/confirmation"))
        .acting_as(user)
        .from(&page)
        .json(seen(rows))
        .await
}

/// The next page after a response, which shows what the response flashed.
async fn page_after(app: &Application, user: &User, response: &laravel::testing::TestResponse) -> AssertablePage {
    app.get("/changes")
        .acting_as(user)
        .with_cookies_from(response)
        .await
        .assert_inertia()
}

async fn expiry_of(name: &str) -> laravel::Result<Option<Date>> {
    let domain = Domain::query().filter(Domain::name.eq(name)).first_or_fail().await?;

    Ok(Graph::load().await?.domain_care(&domain).expires_on)
}

/// A Cloudflare account whose sync reads a zone.
async fn synced(zone: &str, name: &str) -> laravel::Result<()> {
    let cloudflare = create!(Provider::factory() { name: "Cloudflare" }).await?;
    create!(LinkedAccount::factory() {
        source: Source::Cloudflare,
        name,
        provider_id: cloudflare.id,
        observation: (Observation {
            domains: vec![ObservedDomain {
                name: zone.to_owned(),
                is_registered: false,
                expires_on: None,
                auto_renew: None,
                nameservers: Vec::new(),
                records: Some(Vec::new()),
                delegated: Vec::new(),
            }],
            ..Observation::default()
        }),
    })
    .await?;

    Ok(())
}

async fn registrar() -> laravel::Result<Provider> {
    create!(Provider {
        name: "Contoh Registrar",
        category: "registrar"
    })
    .await
}

const DOMAINS: &str = "Domain;Registrar;Habis pada\r\n\
                       baru.example;Contoh Registrar;31/12/2027\r\n\
                       lama.example;Contoh Registrar;30/06/2028\r\n\
                       sama.example;Contoh Registrar;\r\n\
                       salah.example;Registrar Lain;\r\n\
                       baru.example;Contoh Registrar;31/12/2027\r\n";

async fn two_domains(app: &Application) -> laravel::Result<()> {
    let registrar = registrar().await?;
    let admin = User::factory().create().await?;
    app.post("/domains")
        .acting_as(&admin)
        .json(json!({
            "name": "lama.example",
            "renewal": { "expires_on": "2027-01-31" },
            "details": { "lifecycle": "active" },
        }))
        .await
        .assert_valid(&[]);
    let old = Domain::query().first_or_fail().await?;
    let same = create!(Domain { name: "sama.example" }).await?;
    relate(&old, RelationType::RegisteredAt, &registrar).await?;
    relate(&same, RelationType::RegisteredAt, &registrar).await?;

    Ok(())
}

#[laravel::test]
async fn reading_a_file_tells_what_each_row_would_do_and_keeps_nothing(app: Application) -> laravel::Result<()> {
    two_domains(&app).await?;
    let user = User::factory().editor().create().await?;
    let changes = Change::query().count().await?;

    let draft = read_file(&app, &user, "domain.csv", ("kind", "domain"), DOMAINS).await?;
    let rows = preview(&app, &user, draft).await;

    assert_eq!(
        statuses(&rows),
        ["2 new", "3 changes", "4 same", "5 refused", "6 refused"],
        "{rows:#?}"
    );
    assert_eq!(
        rows[1]["result"]["changes"],
        json!([{ "column": "Habis pada", "from": "2027-01-31", "to": "2028-06-30" }])
    );
    assert_eq!(
        rows[3]["result"]["reasons"],
        json!([{ "column": "Registrar", "message": "Tidak ada provider bernama Registrar Lain." }])
    );
    assert_eq!(
        rows[4]["result"]["reasons"][0]["message"],
        "Baris lain di file ini sudah membahas item ini."
    );
    assert_eq!(Domain::query().count().await?, 2);
    assert_eq!(Change::query().count().await?, changes);

    Ok(())
}

#[laravel::test]
async fn a_save_keeps_the_chosen_rows_together_or_none_of_them(app: Application) -> laravel::Result<()> {
    two_domains(&app).await?;
    let user = User::factory().editor().create().await?;
    let changes = Change::query().count().await?;
    let draft = read_file(&app, &user, "domain.csv", ("kind", "domain"), DOMAINS).await?;
    let rows = preview(&app, &user, draft).await;

    let refused = confirm(&app, &user, draft, &rows).await;

    refused.assert_redirect_to(format!("/imports/{draft}"));
    page_after(&app, &user, &refused).await.flash(
        "toast.message",
        "Tidak ada yang disimpan, karena ada baris yang berubah atau tidak bisa disimpan. Periksa lagi.",
    );
    assert_eq!(Domain::query().count().await?, 2);

    app.put(format!("/imports/{draft}"))
        .acting_as(&user)
        .json(json!({ "left_out": [5, 6], "columns": ["name", "links.registered_at", "renewal.expires_on"] }))
        .await
        .assert_redirect();
    let rows = preview(&app, &user, draft).await;
    assert_eq!(
        statuses(&rows),
        ["2 new", "3 changes", "4 same", "5 left_out", "6 left_out"],
        "{rows:#?}"
    );

    let saved = confirm(&app, &user, draft, &rows).await;

    saved.assert_redirect_to("/domains");
    page_after(&app, &user, &saved)
        .await
        .flash("toast.message", "2 baris disimpan.");
    assert_eq!(expiry_of("baru.example").await?, Some(date(2027, 12, 31)));
    assert_eq!(expiry_of("lama.example").await?, Some(date(2028, 6, 30)));
    let new = Domain::query()
        .filter(Domain::name.eq("baru.example"))
        .first_or_fail()
        .await?;
    assert_eq!(
        Graph::load().await?.domain_care(&new).registrar.as_deref(),
        Some("Contoh Registrar")
    );
    let written: Vec<Change> = Change::query().oldest(Change::id).get().await?;
    let authors: Vec<&str> = written[changes as usize..]
        .iter()
        .map(|change| change.changed_by.as_str())
        .collect();
    assert!(!authors.is_empty());
    assert!(authors.iter().all(|author| *author == user.name), "{authors:?}");
    assert!(ImportDraft::query().first().await?.is_none());
    confirm(&app, &user, draft, &rows).await.assert_not_found();
    assert_eq!(Domain::query().count().await?, 3);

    Ok(())
}

#[laravel::test]
async fn an_item_changed_since_the_preview_is_not_overwritten(app: Application) -> laravel::Result<()> {
    two_domains(&app).await?;
    let user = User::factory().editor().create().await?;
    let draft = read_file(&app, &user, "domain.csv", ("kind", "domain"), DOMAINS).await?;
    app.put(format!("/imports/{draft}"))
        .acting_as(&user)
        .json(json!({ "left_out": [5, 6], "columns": ["name", "links.registered_at", "renewal.expires_on"] }))
        .await;
    let rows = preview(&app, &user, draft).await;
    let mut old = Domain::query()
        .filter(Domain::name.eq("lama.example"))
        .first_or_fail()
        .await?;
    update!(old { owner: "Keuangan" }).await?;

    let response = confirm(&app, &user, draft, &rows).await;

    page_after(&app, &user, &response).await.flash(
        "toast.message",
        "Tidak ada yang disimpan, karena ada baris yang berubah atau tidak bisa disimpan. Periksa lagi.",
    );
    assert!(
        Domain::query()
            .filter(Domain::name.eq("baru.example"))
            .first()
            .await?
            .is_none()
    );
    assert_eq!(expiry_of("lama.example").await?, Some(date(2027, 1, 31)));
    let rows = preview(&app, &user, draft).await;
    assert_eq!(statuses(&rows)[1], "3 changes");

    Ok(())
}

#[laravel::test]
async fn a_zone_file_adds_its_records_and_changes_nothing_at_a_provider(app: Application) -> laravel::Result<()> {
    let _http = client::fake().prevent_stray_requests();
    create!(Domain { name: "contoh.example" }).await?;
    synced("contoh.example", "Akun Cloudflare").await?;
    let user = User::factory().editor().create().await?;
    let zone = "$ORIGIN contoh.example.\n\
                $TTL 3600\n\
                @   IN SOA ns1.contoh.example. admin.contoh.example. ( 2026122701 7200 3600 1209600 3600 )\n\
                @   IN A     192.0.2.10\n\
                www IN CNAME contoh.example.\n\
                @   IN MX 10 mail.contoh.example.\n\
                @   IN TXT \"v=spf1 \" \"-all\" ; the mail of this domain\n";

    let draft = read_file(&app, &user, "contoh.example.zone", ("origin", "contoh.example"), zone).await?;
    let rows = preview(&app, &user, draft).await;

    assert_eq!(
        statuses(&rows),
        ["3 refused", "4 new", "5 new", "6 new", "7 new"],
        "{rows:#?}"
    );
    assert_eq!(rows[0]["result"]["adds"], json!([]));
    assert_eq!(rows[1]["result"]["adds"], json!(["contoh.example"]));
    assert_eq!(rows[2]["result"]["adds"], json!(["www.contoh.example"]));
    assert_eq!(rows[3]["result"]["adds"], json!([]));
    assert_eq!(rows[4]["cells"], json!(["contoh.example", "TXT", "v=spf1 -all", ""]));
    assert_eq!(
        rows[1]["result"]["warnings"],
        json!([
            "Sinkronisasi membaca contoh.example dari Akun Cloudflare, dan akan mengembalikan record ini seperti di sana."
        ])
    );
    assert_eq!(DnsRecord::query().count().await?, 0);

    app.put(format!("/imports/{draft}"))
        .acting_as(&user)
        .json(json!({ "left_out": [3], "columns": ["subdomain_id", "record_type", "target", "proxied"] }))
        .await;
    let rows = preview(&app, &user, draft).await;
    confirm(&app, &user, draft, &rows)
        .await
        .assert_redirect_to("/dns-records");

    let records: Vec<(String, String)> = DnsRecord::query()
        .order_by(DnsRecord::id)
        .get()
        .await?
        .into_iter()
        .map(|record| (record.record_type, record.target))
        .collect();
    assert_eq!(
        records,
        [
            ("A".to_owned(), "192.0.2.10".to_owned()),
            ("CNAME".to_owned(), "contoh.example".to_owned()),
            ("MX".to_owned(), "10 mail.contoh.example".to_owned()),
            ("TXT".to_owned(), "v=spf1 -all".to_owned()),
        ]
    );

    Ok(())
}

#[laravel::test]
async fn a_zone_file_without_its_domain_asks_for_it(app: Application) -> laravel::Result<()> {
    let user = User::factory().editor().create().await?;

    app.post("/imports")
        .acting_as(&user)
        .from("/imports/create")
        .attach(
            "file",
            Attachment::from_data(b"www IN A 192.0.2.10\n".to_vec(), "zone.txt"),
        )
        .await
        .assert_redirect_back_with_errors(&["file"]);
    assert!(ImportDraft::query().first().await?.is_none());

    Ok(())
}

#[laravel::test]
async fn a_file_too_large_or_too_long_is_refused(app: Application) -> laravel::Result<()> {
    let user = User::factory().editor().create().await?;
    let long = format!("Domain\n{}", "contoh.example\n".repeat(1_001));

    app.post("/imports")
        .acting_as(&user)
        .from("/imports/create")
        .attach("file", Attachment::fake("domain.csv", 5_121))
        .form([("kind", "domain")])
        .await
        .assert_redirect_back_with_errors(&["file"]);
    app.post("/imports")
        .acting_as(&user)
        .from("/imports/create")
        .attach("file", Attachment::from_data(long.into_bytes(), "domain.csv"))
        .form([("kind", "domain")])
        .await
        .assert_redirect_back_with_errors(&["file"]);
    assert!(ImportDraft::query().first().await?.is_none());

    Ok(())
}

#[laravel::test]
async fn a_draft_is_only_for_the_one_who_read_it(app: Application) -> laravel::Result<()> {
    two_domains(&app).await?;
    let user = User::factory().editor().create().await?;
    let other = User::factory().editor().create().await?;
    let draft = read_file(&app, &user, "domain.csv", ("kind", "domain"), DOMAINS).await?;
    let url = format!("/imports/{draft}");

    app.get(&url).acting_as(&other).await.assert_not_found();
    app.put(&url)
        .acting_as(&other)
        .json(json!({ "left_out": [], "columns": [null, null, null] }))
        .await
        .assert_not_found();
    app.post(format!("{url}/confirmation"))
        .acting_as(&other)
        .json(json!({ "seen": {} }))
        .await
        .assert_not_found();
    app.delete(&url).acting_as(&other).await.assert_not_found();
    assert_eq!(Domain::query().count().await?, 2);

    app.delete(&url).acting_as(&user).await.assert_redirect();
    assert!(ImportDraft::query().first().await?.is_none());

    Ok(())
}

#[laravel::test]
async fn a_draft_is_kept_for_a_day(app: Application) -> laravel::Result<()> {
    let user = User::factory().editor().create().await?;
    let draft = read_file(&app, &user, "domain.csv", ("kind", "domain"), "Domain\nbaru.example\n").await?;
    let url = format!("/imports/{draft}");

    app.travel(23.hours());
    app.get(&url).acting_as(&user).await.assert_ok();
    ImportDraft::forget_old().await?;
    assert!(ImportDraft::query().first().await?.is_some());

    app.travel(2.hours());
    app.get(&url).acting_as(&user).await.assert_not_found();
    ImportDraft::forget_old().await?;
    assert!(ImportDraft::query().first().await?.is_none());

    Ok(())
}

#[laravel::test]
async fn a_limited_person_imports_only_into_their_own_clients(app: Application) -> laravel::Result<()> {
    let alfa = create!(Client { name: "Klien Alfa" }).await?;
    let alfa_web = create!(Project {
        client: &alfa,
        name: "Alfa Web"
    })
    .await?;
    let beta = create!(Client { name: "Klien Beta" }).await?;
    let beta_web = create!(Project {
        client: &beta,
        name: "Beta Web"
    })
    .await?;
    let registrar = registrar().await?;
    for (name, project) in [("alfa.example", &alfa_web), ("beta.example", &beta_web)] {
        let domain = create!(Domain { name }).await?;
        relate(&domain, RelationType::BelongsToProject, project).await?;
        relate(&domain, RelationType::RegisteredAt, &registrar).await?;
    }
    let user = User::factory().editor().limited().create().await?;
    user.clients().attach(alfa.id).await?;
    let domains = "Domain;Project;Catatan\n\
                   alfa.example;Klien Alfa / Alfa Web;Dipakai kantor.\n\
                   baru-alfa.example;Klien Alfa / Alfa Web;\n\
                   baru-beta.example;Klien Beta / Beta Web;\n\
                   baru-lain.example;Proyek Lain;\n\
                   tanpa.example;;\n";

    let draft = read_file(&app, &user, "domain.csv", ("kind", "domain"), domains).await?;
    let rows = preview(&app, &user, draft).await;

    assert_eq!(
        statuses(&rows),
        ["2 changes", "3 new", "4 refused", "5 refused", "6 refused"],
        "{rows:#?}"
    );
    assert_eq!(
        rows[2]["result"]["reasons"][0]["message"],
        "Tidak ada project bernama Klien Beta / Beta Web."
    );
    assert_eq!(
        rows[3]["result"]["reasons"][0]["message"],
        "Tidak ada project bernama Proyek Lain."
    );

    let draft = read_file(
        &app,
        &user,
        "provider.csv",
        ("kind", "provider"),
        "Nama;Catatan\nContoh Registrar;Diganti.\n",
    )
    .await?;
    let rows = preview(&app, &user, draft).await;

    assert_eq!(statuses(&rows), ["2 refused"]);
    assert_eq!(
        rows[0]["result"]["reasons"][0]["message"],
        "Ini dipakai klien lain juga. Minta admin untuk mengubahnya."
    );

    synced("alfa.example", "Akun Rahasia").await?;
    let draft = read_file(
        &app,
        &user,
        "record.csv",
        ("kind", "dns_record"),
        "Subdomain;Jenis;Target\nwww.alfa.example;A;192.0.2.1\nItem klien lain;A;192.0.2.2\n",
    )
    .await?;
    let rows = preview(&app, &user, draft).await;

    assert_eq!(
        rows[0]["result"]["warnings"],
        json!(["Sinkronisasi membaca zona record ini, dan akan mengembalikan record ini seperti di sana."])
    );
    assert_eq!(
        rows[1]["result"]["reasons"],
        json!([{
            "column": "Subdomain",
            "message": "Baris ini menunjuk item klien lain, jadi hanya orang yang bisa melihat klien itu yang bisa mengimpornya.",
        }])
    );
    assert_eq!(rows[1]["result"]["adds"], json!([]));

    Ok(())
}

#[laravel::test]
async fn a_save_leads_to_the_list_of_its_kind(app: Application) -> laravel::Result<()> {
    let user = User::factory().viewer().create().await?;

    for kind in EntityType::all() {
        app.get(imports::list_of(kind)).acting_as(&user).await.assert_ok();
    }

    Ok(())
}

#[laravel::test]
async fn every_kind_reads_back_as_it_was_written(app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;
    let user = User::factory().create().await?;
    let mut files = Vec::new();
    for kind in EntityType::all() {
        let file = app
            .get(format!("/exports/{}", kind.name()))
            .acting_as(&user)
            .await
            .text();
        let draft = read_file(&app, &user, "file.csv", ("kind", kind.name()), &file).await?;
        let rows = preview(&app, &user, draft).await;
        let not_same: Vec<&Value> = rows.iter().filter(|row| row["result"]["status"] != "same").collect();
        assert!(not_same.is_empty(), "{}: {not_same:#?}", kind.name());
        app.delete(format!("/imports/{draft}")).acting_as(&user).await;
        files.push((kind, file));
    }

    let graph = Graph::load().await?;
    for key in graph.keys().collect::<Vec<_>>() {
        if Graph::load().await?.row(key).is_some() {
            delete_entity(key, true).await?;
        }
    }
    assert_eq!(Graph::load().await?.keys().count(), 0);

    loop {
        let mut saved = 0;
        for (kind, file) in &files {
            let draft = read_file(&app, &user, "file.csv", ("kind", kind.name()), file).await?;
            let rows = preview(&app, &user, draft).await;
            let columns: Vec<Value> = preview_columns(&app, &user, draft).await;
            let left_out: Vec<&Value> = rows
                .iter()
                .filter(|row| matches!(row["result"]["status"].as_str(), Some("refused" | "same")))
                .map(|row| &row["result"]["line"])
                .collect();
            if left_out.len() < rows.len() {
                app.put(format!("/imports/{draft}"))
                    .acting_as(&user)
                    .json(json!({ "left_out": left_out, "columns": columns }))
                    .await;
                let rows = preview(&app, &user, draft).await;
                confirm(&app, &user, draft, &rows).await;
                saved += rows.len() - left_out.len();
            }
            app.delete(format!("/imports/{draft}")).acting_as(&user).await;
        }
        if saved == 0 {
            break;
        }
    }

    for (kind, file) in &files {
        let again = app
            .get(format!("/exports/{}", kind.name()))
            .acting_as(&user)
            .await
            .text();
        assert_eq!(sorted(&again), sorted(file), "{}", kind.name());
    }

    Ok(())
}

async fn preview_columns(app: &Application, user: &User, draft: u64) -> Vec<Value> {
    let response = app.get(format!("/imports/{draft}")).acting_as(user).await;
    let page = response.assert_inertia();

    page.prop("columns")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|column| column["field"].clone())
        .collect()
}

/// The lines of a file in order, since a new installation lists what has the same name in its own order.
fn sorted(file: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = file.split("\r\n").collect();
    lines.sort_unstable();

    lines
}
