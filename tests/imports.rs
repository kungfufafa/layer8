use app::actions::{delete_entity, relate};
use app::graph::Graph;
use app::http::handlers::imports;
use app::models::{
    App, Change, Client, ComputeNode, DnsRecord, Domain, EntityType, ImportDraft, LinkedAccount, Project, Provider,
    RelationType, Source, User,
};
use app::seeders;
use app::sources::{Observation, ObservedDomain};
use laravel::http::client::{self, Attachment};
use laravel::inertia::AssertablePage;
use laravel::model::{create, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel::time::civil::{Date, date};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;

const DOMAIN_COLUMNS: [&str; 3] = ["name", "links.registered_at", "renewal.expires_on"];

async fn upload(app: &Application, user: &User, name: &str, field: (&str, &str), bytes: Vec<u8>) -> TestResponse {
    app.post("/imports")
        .acting_as(user)
        .from("/imports/create")
        .attach("file", Attachment::from_data(bytes, name))
        .form([field])
        .await
}

/// Reads a file into a draft as `user`.
async fn read_file(
    app: &Application,
    user: &User,
    name: &str,
    field: (&str, &str),
    text: &str,
) -> laravel::Result<u64> {
    upload(app, user, name, field, text.as_bytes().to_vec())
        .await
        .assert_redirect();

    Ok(ImportDraft::query().latest(ImportDraft::id).first_or_fail().await?.id)
}

/// What the upload page says is wrong with the file.
async fn refusal_of(app: &Application, user: &User, response: &TestResponse) -> String {
    let page = app
        .get("/imports/create")
        .acting_as(user)
        .with_cookies_from(response)
        .await
        .assert_inertia();

    page.prop("errors")
        .and_then(|errors| errors["file"].as_str())
        .unwrap_or_default()
        .to_owned()
}

async fn page_of_draft(app: &Application, user: &User, draft: u64) -> AssertablePage {
    let page = app
        .get(format!("/imports/{draft}"))
        .acting_as(user)
        .await
        .assert_ok()
        .assert_inertia();
    page.component("Imports/Show");

    page
}

/// The rows of a draft once each one is checked, as its page asks until none is left, each with its status:
/// what became of it, or `left_out` when it would save something and its reader left it out.
async fn preview(app: &Application, user: &User, draft: u64) -> Vec<Value> {
    let url = format!("/imports/{draft}");
    for _ in 0..100 {
        let page = page_of_draft(app, user, draft).await;
        let left_out = page.prop("left_out").cloned().unwrap_or_default();
        let rows = page.prop("rows").and_then(Value::as_array).cloned().unwrap_or_default();
        if rows.iter().all(|row| !row["result"].is_null()) {
            return rows
                .into_iter()
                .map(|mut row| {
                    let status = row["result"]["status"].clone();
                    let is_due = matches!(status.as_str(), Some("new" | "changes" | "after"));
                    let is_left_out = left_out.as_array().is_some_and(|lines| lines.contains(&row["line"]));
                    row["status"] = if is_due && is_left_out {
                        json!("left_out")
                    } else {
                        status
                    };
                    row
                })
                .collect();
        }
        app.post(format!("{url}/check"))
            .acting_as(user)
            .from(&url)
            .json(json!({}))
            .await
            .assert_redirect();
    }

    panic!("the rows of draft {draft} were never all checked");
}

/// What each line became, as `line status`.
fn statuses(rows: &[Value]) -> Vec<String> {
    rows.iter()
        .map(|row| format!("{} {}", row["line"], row["status"].as_str().unwrap_or_default()))
        .collect()
}

async fn is_saving(draft: u64) -> laravel::Result<bool> {
    Ok(
        match ImportDraft::query().filter(ImportDraft::id.eq(draft)).first().await? {
            Some(stored) => stored.contents()?.is_saving,
            None => false,
        },
    )
}

/// Saves the chosen rows of a draft, asking again while it goes on, as its page does.
async fn save(app: &Application, user: &User, draft: u64) -> laravel::Result<TestResponse> {
    let url = format!("/imports/{draft}");
    for _ in 0..100 {
        let response = app
            .post(format!("{url}/confirmation"))
            .acting_as(user)
            .from(&url)
            .json(json!({}))
            .await;
        if !is_saving(draft).await? {
            return Ok(response);
        }
    }

    panic!("draft {draft} never finished saving");
}

async fn choose(app: &Application, user: &User, draft: u64, left_out: &[usize], columns: &[&str]) {
    app.put(format!("/imports/{draft}"))
        .acting_as(user)
        .json(json!({ "left_out": left_out, "columns": columns }))
        .await
        .assert_redirect();
}

/// The next page after a response, which shows what the response flashed.
async fn page_after(app: &Application, user: &User, response: &TestResponse) -> AssertablePage {
    app.get("/changes")
        .acting_as(user)
        .with_cookies_from(response)
        .await
        .assert_inertia()
}

async fn export(app: &Application, user: &User, kind: &str) -> String {
    app.get(format!("/exports/{kind}")).acting_as(user).await.text()
}

async fn expiry_of(name: &str) -> laravel::Result<Option<Date>> {
    let domain = Domain::query().filter(Domain::name.eq(name)).first_or_fail().await?;

    Ok(Graph::load().await?.domain_care(&domain).expires_on)
}

/// A Cloudflare account whose sync reads a zone.
async fn synced(zone: &str, name: &str) -> laravel::Result<()> {
    let cloudflare = match Provider::query()
        .filter(Provider::name.eq("Cloudflare"))
        .first()
        .await?
    {
        Some(cloudflare) => cloudflare,
        None => create!(Provider::factory() { name: "Cloudflare" }).await?,
    };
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

struct TwoClients {
    alfa: Client,
    alfa_web: Project,
    beta_web: Project,
}

async fn two_clients() -> laravel::Result<TwoClients> {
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

    Ok(TwoClients {
        alfa,
        alfa_web,
        beta_web,
    })
}

/// An app added through its form, in a project when one is given.
async fn app_of(
    app: &Application,
    user: &User,
    name: &str,
    lifecycle: &str,
    project: Option<&Project>,
) -> laravel::Result<App> {
    let links = match project {
        Some(project) => {
            json!([{ "rel_type": "belongs_to_project", "targets": [{ "entity_type": "project", "id": project.id }] }])
        }
        None => json!([]),
    };
    app.post("/apps")
        .acting_as(user)
        .json(json!({ "service_name": name, "details": { "lifecycle": lifecycle, "links": links } }))
        .await
        .assert_valid(&[]);

    App::query().latest(App::id).first_or_fail().await
}

/// A server added through its form, running on another server when one is given.
async fn server_of(
    app: &Application,
    user: &User,
    name: &str,
    lifecycle: &str,
    runs_on: Option<&ComputeNode>,
) -> laravel::Result<ComputeNode> {
    let links = match runs_on {
        Some(host) => json!([{ "rel_type": "runs_on", "targets": [{ "entity_type": "compute_node", "id": host.id }] }]),
        None => json!([]),
    };
    app.post("/compute-nodes")
        .acting_as(user)
        .json(json!({ "name": name, "category": "host", "details": { "lifecycle": lifecycle, "links": links } }))
        .await
        .assert_valid(&[]);

    ComputeNode::query().latest(ComputeNode::id).first_or_fail().await
}

#[laravel::test]
async fn reading_a_file_tells_what_each_row_would_do_and_keeps_nothing(app: Application) -> laravel::Result<()> {
    two_domains(&app).await?;
    let user = User::factory().editor().create().await?;
    let changes = Change::query().count().await?;

    let draft = read_file(&app, &user, "domain.csv", ("kind", "domain"), DOMAINS).await?;
    let unchecked = page_of_draft(&app, &user, draft).await;
    let rows = preview(&app, &user, draft).await;

    assert!(
        unchecked
            .prop("rows")
            .and_then(Value::as_array)
            .is_some_and(|rows| rows.iter().all(|row| row["result"].is_null())),
        "opening the page checks nothing"
    );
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
        "Item ini sudah ada di baris lain."
    );
    assert_eq!(Domain::query().count().await?, 2);
    assert_eq!(Change::query().count().await?, changes);

    Ok(())
}

#[laravel::test]
async fn a_save_keeps_each_row_it_can_and_tells_what_is_left(app: Application) -> laravel::Result<()> {
    two_domains(&app).await?;
    let user = User::factory().editor().create().await?;
    let changes = Change::query().count().await?;
    let draft = read_file(&app, &user, "domain.csv", ("kind", "domain"), DOMAINS).await?;
    preview(&app, &user, draft).await;

    let saved = save(&app, &user, draft).await?;

    saved.assert_redirect_to(format!("/imports/{draft}"));
    page_after(&app, &user, &saved)
        .await
        .flash("toast.message", "2 baris tersimpan, 2 belum.");
    let rows = preview(&app, &user, draft).await;
    assert_eq!(
        statuses(&rows),
        ["2 saved", "3 saved", "4 same", "5 refused", "6 refused"],
        "{rows:#?}"
    );
    page_of_draft(&app, &user, draft)
        .await
        .equals("draft.saved", 2)
        .equals("draft.unsaved", 2);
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
    let written = &written[usize::try_from(changes)?..];
    let import = format!("Impor #{draft}: domain.csv");
    assert!(!written.is_empty());
    for change in written {
        assert_eq!(change.changed_by, user.name);
        assert_eq!(change.imported_from.as_deref(), Some(import.as_str()));
    }
    app.get(format!(
        "/changes?imported_from={}",
        utf8_percent_encode(&import, NON_ALPHANUMERIC)
    ))
    .acting_as(&user)
    .await
    .assert_inertia()
    .equals("changes.total", written.len());

    let again = read_file(&app, &user, "domain.csv", ("kind", "domain"), DOMAINS).await?;
    assert_eq!(
        statuses(&preview(&app, &user, again).await),
        ["2 same", "3 same", "4 same", "5 refused", "6 refused"]
    );

    let closed = app.delete(format!("/imports/{draft}")).acting_as(&user).await;
    closed.assert_redirect_to("/domains");
    page_after(&app, &user, &closed)
        .await
        .flash("toast.message", "File dibatalkan. 2 barisnya sudah tersimpan.");
    assert_eq!(Domain::query().count().await?, 3);

    Ok(())
}

#[laravel::test]
async fn a_file_whose_chosen_rows_are_all_saved_leads_to_the_list_of_its_kind(app: Application) -> laravel::Result<()> {
    two_domains(&app).await?;
    let user = User::factory().editor().create().await?;
    let draft = read_file(&app, &user, "domain.csv", ("kind", "domain"), DOMAINS).await?;
    choose(&app, &user, draft, &[3], &DOMAIN_COLUMNS).await;
    assert_eq!(
        statuses(&preview(&app, &user, draft).await),
        ["2 new", "3 left_out", "4 same", "5 refused", "6 refused"]
    );

    let partly = save(&app, &user, draft).await?;
    page_after(&app, &user, &partly)
        .await
        .flash("toast.message", "1 baris tersimpan, 2 belum.");
    choose(&app, &user, draft, &[3, 5, 6], &DOMAIN_COLUMNS).await;
    app.post(format!("/imports/{draft}/confirmation"))
        .acting_as(&user)
        .from(&format!("/imports/{draft}"))
        .json(json!({}))
        .await
        .assert_invalid(&["rows"]);

    choose(&app, &user, draft, &[5, 6], &DOMAIN_COLUMNS).await;
    let saved = save(&app, &user, draft).await?;

    saved.assert_redirect_to("/domains");
    page_after(&app, &user, &saved)
        .await
        .flash("toast.message", "2 baris disimpan.");
    assert!(ImportDraft::query().first().await?.is_none());
    assert_eq!(expiry_of("lama.example").await?, Some(date(2028, 6, 30)));

    Ok(())
}

#[laravel::test]
async fn an_item_changed_since_the_check_is_not_overwritten(app: Application) -> laravel::Result<()> {
    two_domains(&app).await?;
    let user = User::factory().editor().create().await?;
    let draft = read_file(&app, &user, "domain.csv", ("kind", "domain"), DOMAINS).await?;
    choose(&app, &user, draft, &[5, 6], &DOMAIN_COLUMNS).await;
    preview(&app, &user, draft).await;
    let mut old = Domain::query()
        .filter(Domain::name.eq("lama.example"))
        .first_or_fail()
        .await?;
    update!(old { owner: "Keuangan" }).await?;

    save(&app, &user, draft).await?;

    let rows = preview(&app, &user, draft).await;
    assert_eq!(statuses(&rows)[..2], ["2 saved", "3 refused"]);
    assert_eq!(
        rows[1]["result"]["reasons"][0]["message"],
        "Item ini diubah setelah file diperiksa. Periksa file lagi."
    );
    assert_eq!(expiry_of("lama.example").await?, Some(date(2027, 1, 31)));

    app.post(format!("/imports/{draft}/check"))
        .acting_as(&user)
        .from(&format!("/imports/{draft}"))
        .json(json!({ "again": true }))
        .await
        .assert_redirect();
    assert_eq!(
        statuses(&preview(&app, &user, draft).await)[..2],
        ["2 saved", "3 changes"]
    );
    save(&app, &user, draft).await?.assert_redirect_to("/domains");
    let old = Domain::query()
        .filter(Domain::name.eq("lama.example"))
        .first_or_fail()
        .await?;
    assert_eq!(old.owner.as_deref(), Some("Keuangan"));
    assert_eq!(expiry_of("lama.example").await?, Some(date(2028, 6, 30)));

    Ok(())
}

#[laravel::test]
async fn a_row_that_names_what_a_later_row_adds_waits_for_it(app: Application) -> laravel::Result<()> {
    let user = User::factory().editor().create().await?;
    let file = "Nama;Berjalan di\nweb;host\nhost;\nsatu;dua\ndua;satu\n";

    let draft = read_file(&app, &user, "compute_node.csv", ("kind", "compute_node"), file).await?;
    let rows = preview(&app, &user, draft).await;

    assert_eq!(statuses(&rows), ["2 after", "3 new", "4 after", "5 after"], "{rows:#?}");
    assert_eq!(rows[0]["result"]["line"], 3);
    assert_eq!(rows[0]["result"]["is_new"], true);

    save(&app, &user, draft).await?;

    let rows = preview(&app, &user, draft).await;
    assert_eq!(
        statuses(&rows),
        ["2 saved", "3 saved", "4 refused", "5 refused"],
        "{rows:#?}"
    );
    assert_eq!(
        rows[2]["result"]["reasons"][0]["message"],
        "Tidak ada server bernama dua."
    );
    let web = ComputeNode::query()
        .filter(ComputeNode::name.eq("web"))
        .first_or_fail()
        .await?;
    let host = ComputeNode::query()
        .filter(ComputeNode::name.eq("host"))
        .first_or_fail()
        .await?;
    let graph = Graph::load().await?;
    assert!(graph.relations.iter().any(|relation| {
        relation.from_key() == EntityType::ComputeNode.key(web.id)
            && relation.to_key() == EntityType::ComputeNode.key(host.id)
    }));
    assert_eq!(ComputeNode::query().count().await?, 2);

    Ok(())
}

#[laravel::test]
async fn one_request_at_a_time_saves_a_file_and_saving_goes_on_after_a_reload(app: Application) -> laravel::Result<()> {
    two_domains(&app).await?;
    let user = User::factory().editor().create().await?;
    let draft = read_file(&app, &user, "domain.csv", ("kind", "domain"), DOMAINS).await?;
    preview(&app, &user, draft).await;
    let mut stored = ImportDraft::query().first_or_fail().await?;
    update!(stored {
        working_until: Some((laravel::now() + 30.seconds()).timestamp())
    })
    .await?;
    let url = format!("/imports/{draft}");

    app.post(format!("{url}/confirmation"))
        .acting_as(&user)
        .from(&url)
        .json(json!({}))
        .await
        .assert_redirect_to(&url);

    assert_eq!(Domain::query().count().await?, 2);
    page_of_draft(&app, &user, draft).await.equals("draft.is_saving", true);

    app.delete(format!("{url}/confirmation"))
        .acting_as(&user)
        .from(&url)
        .await
        .assert_redirect_to(&url);
    page_of_draft(&app, &user, draft).await.equals("draft.is_saving", false);

    app.travel(31.seconds());
    save(&app, &user, draft).await?;
    assert_eq!(Domain::query().count().await?, 3);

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
                @   IN TXT \"v=spf1 \" \"-all\" ; the mail of this domain\n\
                www.lain.example. IN A 192.0.2.11\n";

    let draft = read_file(&app, &user, "contoh.example.zone", ("origin", "contoh.example"), zone).await?;
    let rows = preview(&app, &user, draft).await;

    assert_eq!(
        statuses(&rows),
        ["3 skipped", "4 new", "5 new", "6 new", "7 new", "8 skipped"],
        "{rows:#?}"
    );
    assert_eq!(rows[0]["result"]["reason"], "Layer8 tidak menyimpan record SOA.");
    assert_eq!(
        rows[5]["result"]["reason"],
        "Record ini di luar zona file, jadi dilewati."
    );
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

    save(&app, &user, draft).await?.assert_redirect_to("/dns-records");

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

    let large = app
        .post("/imports")
        .acting_as(&user)
        .from("/imports/create")
        .attach("file", Attachment::fake("domain.csv", 5_121))
        .form([("kind", "domain")])
        .await;
    assert_eq!(refusal_of(&app, &user, &large).await, "File maksimal 5 MB.");
    let workbook = upload(&app, &user, "domain.xlsx", ("kind", "domain"), b"PK".to_vec()).await;
    assert_eq!(
        refusal_of(&app, &user, &workbook).await,
        "Unggah file CSV atau file zona. Simpan spreadsheet sebagai CSV UTF-8 dulu."
    );
    let too_long = upload(&app, &user, "domain.csv", ("kind", "domain"), long.into_bytes()).await;
    assert_eq!(
        refusal_of(&app, &user, &too_long).await,
        "File ini berisi 1.001 baris. Pecah jadi beberapa file, masing-masing paling banyak 1.000 baris."
    );
    assert!(ImportDraft::query().first().await?.is_none());

    Ok(())
}

#[laravel::test]
async fn a_file_from_elsewhere_is_refused_with_what_to_do(app: Application) -> laravel::Result<()> {
    let user = User::factory().editor().create().await?;
    let utf16: Vec<u8> = "Domain;Catatan\r\ncontoh.example;a\r\n"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let wide = "a;".repeat(300);
    let files: [(&[u8], &str); 4] = [
        (
            b"Domain;Catatan\na.example;a\0b\n",
            "Baris 2 berisi karakter NUL yang tidak bisa disimpan. Hapus karakternya, lalu unggah file lagi.",
        ),
        (
            b"Domain,Catatan\na.example,milik A, bukan B\nb.example\n",
            "Baris 2 punya sel lebih banyak dari jumlah kolom file. Beri tanda kutip pada sel yang berisi koma atau titik koma.",
        ),
        (&utf16, "Simpan file sebagai CSV UTF-8, lalu unggah lagi."),
        (
            wide.as_bytes(),
            "File ini punya 301 kolom. Sisakan paling banyak 200, satu untuk setiap isian form.",
        ),
    ];

    for (bytes, message) in files {
        let response = upload(&app, &user, "domain.csv", ("kind", "domain"), bytes.to_vec()).await;

        assert_eq!(refusal_of(&app, &user, &response).await, message);
    }
    let zone = upload(
        &app,
        &user,
        "zone.txt",
        ("origin", "contoh.example"),
        b"w\0w IN A 192.0.2.1\n".to_vec(),
    )
    .await;
    assert_eq!(
        refusal_of(&app, &user, &zone).await,
        "Baris 1 berisi karakter NUL yang tidak bisa disimpan. Hapus karakternya, lalu unggah file lagi."
    );
    assert!(ImportDraft::query().first().await?.is_none());

    Ok(())
}

#[laravel::test]
async fn a_long_file_name_is_shortened_and_a_long_cell_named_with_its_limit(app: Application) -> laravel::Result<()> {
    let user = User::factory().editor().create().await?;
    let name = format!("{}.csv", "inventaris-".repeat(30));
    let file = format!("Domain;Catatan\na.example;{}\n", "x".repeat(5_001));

    let draft = read_file(&app, &user, &name, ("kind", "domain"), &file).await?;
    let rows = preview(&app, &user, draft).await;

    let stored = ImportDraft::query().first_or_fail().await?;
    assert_eq!(stored.file_name.chars().count(), 255);
    assert!(stored.file_name.ends_with(".csv"), "{}", stored.file_name);
    assert_eq!(
        rows[0]["result"]["reasons"],
        json!([{ "column": "Catatan", "message": "Kolom ini muat paling banyak 5.000 karakter." }])
    );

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
    app.post(format!("{url}/check"))
        .acting_as(&other)
        .json(json!({}))
        .await
        .assert_not_found();
    app.post(format!("{url}/confirmation"))
        .acting_as(&other)
        .json(json!({}))
        .await
        .assert_not_found();
    app.delete(format!("{url}/confirmation"))
        .acting_as(&other)
        .await
        .assert_not_found();
    app.delete(&url).acting_as(&other).await.assert_not_found();
    app.get("/imports/create")
        .acting_as(&other)
        .await
        .assert_inertia()
        .equals("drafts", json!([]));
    assert_eq!(Domain::query().count().await?, 2);

    app.get("/imports/create")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("drafts.0.id", draft)
        .equals("drafts.0.file_name", "domain.csv");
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
    let two = two_clients().await?;
    let registrar = registrar().await?;
    for (name, project) in [("alfa.example", &two.alfa_web), ("beta.example", &two.beta_web)] {
        let domain = create!(Domain { name }).await?;
        relate(&domain, RelationType::BelongsToProject, project).await?;
        relate(&domain, RelationType::RegisteredAt, &registrar).await?;
    }
    let user = User::factory().editor().limited().create().await?;
    user.clients().attach(two.alfa.id).await?;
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
async fn someone_with_limits_learns_nothing_of_what_they_do_not_see(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let alfa = create!(Domain { name: "alfa.example" }).await?;
    relate(&alfa, RelationType::BelongsToProject, &two.alfa_web).await?;
    let user = User::factory().editor().limited().create().await?;
    user.clients().attach(two.alfa.id).await?;
    let records = "Subdomain;Jenis;Target\nwww.beta.example;A;192.0.2.1\nwww.gamma.example;A;192.0.2.2\n";
    let told = async |kind: &str, file: &str| -> laravel::Result<Vec<Value>> {
        let draft = read_file(&app, &user, "file.csv", ("kind", kind), file).await?;
        let rows = preview(&app, &user, draft).await;

        Ok(rows.into_iter().map(|row| row["result"].clone()).collect())
    };

    let records_before = told("dns_record", records).await?;
    let beta = create!(Domain { name: "beta.example" }).await?;
    relate(&beta, RelationType::BelongsToProject, &two.beta_web).await?;
    let records_with_domain = told("dns_record", records).await?;
    synced("beta.example", "Akun Beta").await?;
    synced("gamma.example", "Akun Gamma").await?;
    let records_with_zone = told("dns_record", records).await?;

    assert_eq!(records_before, records_with_domain, "a hidden domain");
    assert_eq!(
        records_with_domain, records_with_zone,
        "a zone that a sync reads for nobody they see"
    );

    Ok(())
}

#[laravel::test]
async fn access_lost_between_the_check_and_the_save_saves_nothing_of_it(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let alfa = create!(Domain { name: "alfa.example" }).await?;
    relate(&alfa, RelationType::BelongsToProject, &two.alfa_web).await?;
    let user = User::factory().editor().limited().create().await?;
    user.clients().attach(two.alfa.id).await?;
    let file = "Domain;Project;Catatan\n\
                alfa.example;Klien Alfa / Alfa Web;diubah\n\
                baru.example;Klien Alfa / Alfa Web;\n";
    let draft = read_file(&app, &user, "domain.csv", ("kind", "domain"), file).await?;
    assert_eq!(statuses(&preview(&app, &user, draft).await), ["2 changes", "3 new"]);

    user.clients().detach(two.alfa.id).await?;
    save(&app, &user, draft).await?;

    let domains: Vec<(String, String)> = Domain::query()
        .get()
        .await?
        .into_iter()
        .map(|domain| (domain.name, domain.notes))
        .collect();
    assert_eq!(domains, [("alfa.example".to_owned(), String::new())]);
    assert_eq!(statuses(&preview(&app, &user, draft).await), ["2 refused", "3 refused"]);

    Ok(())
}

#[laravel::test]
async fn phased_out_items_and_shared_names_read_back_the_same(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let user = User::factory().create().await?;
    app_of(&app, &user, "lama", "decommissioned", None).await?;
    let alfa = app_of(&app, &user, "web", "active", Some(&two.alfa_web)).await?;
    let beta = app_of(&app, &user, "web", "decommissioned", Some(&two.beta_web)).await?;
    let file = export(&app, &user, "app").await;

    let draft = read_file(&app, &user, "app.csv", ("kind", "app"), &file).await?;
    assert_eq!(
        statuses(&preview(&app, &user, draft).await),
        ["2 same", "3 same", "4 same"]
    );

    let lines: Vec<&str> = file.split("\r\n").collect();
    let only_beta = format!(
        "{}\r\n{}\r\n",
        lines[0],
        lines[3].replace(";Sudah dihentikan;", ";Aktif;")
    );
    let draft = read_file(&app, &user, "app.csv", ("kind", "app"), &only_beta).await?;
    assert_eq!(statuses(&preview(&app, &user, draft).await), ["2 changes"]);
    save(&app, &user, draft).await?;

    let graph = Graph::load().await?;
    let lifecycle = |app: &App| graph.fields(EntityType::App.key(app.id)).get("lifecycle").cloned();
    assert_eq!(lifecycle(&alfa), Some(json!("active")));
    assert_eq!(lifecycle(&beta), Some(json!("active")));
    assert_eq!(App::query().count().await?, 3);

    Ok(())
}

#[laravel::test]
async fn a_name_that_several_items_share_tells_what_to_write_instead(app: Application) -> laravel::Result<()> {
    let two = two_clients().await?;
    let user = User::factory().create().await?;
    app_of(&app, &user, "web", "active", Some(&two.alfa_web)).await?;
    app_of(&app, &user, "web", "active", Some(&two.beta_web)).await?;
    let deployments = "Aplikasi;Environment;Bergantung pada\n\
                       web;;\n\
                       web (Klien Beta / Beta Web);;Contoh Pay\n";

    let draft = read_file(&app, &user, "deployment.csv", ("kind", "deployment"), deployments).await?;
    let rows = preview(&app, &user, draft).await;

    assert_eq!(statuses(&rows), ["2 refused", "3 refused"], "{rows:#?}");
    assert_eq!(
        rows[0]["result"]["reasons"][0],
        json!({
            "column": "Aplikasi",
            "message": "Ada beberapa item bernama web. Tulis salah satu nama ini: web (Klien Alfa / Alfa Web); web (Klien Beta / Beta Web).",
        })
    );
    assert_eq!(
        rows[1]["result"]["reasons"][0],
        json!({ "column": "Bergantung pada", "message": "Tidak ada deployment atau layanan luar bernama Contoh Pay." })
    );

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
async fn the_upload_page_suggests_each_kind_after_what_it_points_at(app: Application) -> laravel::Result<()> {
    let user = User::factory().editor().create().await?;

    let page = app.get("/imports/create").acting_as(&user).await.assert_inertia();

    let order: Vec<String> = page
        .prop("order")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|kind| kind.as_str().map(str::to_owned))
        .collect();
    let position = |kind: &str| order.iter().position(|other| other == kind);
    assert_eq!(order.len(), EntityType::all().count());
    assert!(position("client") < position("project"));
    assert!(position("provider") < position("domain"));
    assert!(position("subdomain") < position("dns_record"));
    assert!(position("app") < position("deployment"));
    assert!(position("deployment") < position("workload"));

    Ok(())
}

/// Adds to the seeded inventory what an export has to tell apart: items that share a name, in two
/// clients or in none, items that differ only in being phased out, and a link to one of them.
async fn alike_and_phased_out(app: &Application, user: &User) -> laravel::Result<()> {
    let two = two_clients().await?;
    app_of(app, user, "kembar", "active", Some(&two.alfa_web)).await?;
    app_of(app, user, "kembar", "decommissioned", Some(&two.beta_web)).await?;
    app_of(app, user, "kembar", "active", None).await?;
    app_of(app, user, "pensiun", "decommissioned", None).await?;
    server_of(app, user, "kembar", "active", None).await?;
    let phased_out = server_of(app, user, "kembar", "decommissioned", None).await?;
    server_of(app, user, "anak", "active", Some(&phased_out)).await?;

    Ok(())
}

#[laravel::test]
async fn every_kind_reads_back_as_it_was_written(app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;
    let user = User::factory().create().await?;
    alike_and_phased_out(&app, &user).await?;
    let mut files = Vec::new();
    for kind in EntityType::all() {
        let file = export(&app, &user, kind.name()).await;
        let draft = read_file(&app, &user, "file.csv", ("kind", kind.name()), &file).await?;
        let rows = preview(&app, &user, draft).await;
        let not_same: Vec<&Value> = rows.iter().filter(|row| row["status"] != "same").collect();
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
        let written = Change::query().count().await?;
        for (kind, file) in &files {
            let draft = read_file(&app, &user, "file.csv", ("kind", kind.name()), file).await?;
            let rows = preview(&app, &user, draft).await;
            if rows
                .iter()
                .any(|row| matches!(row["status"].as_str(), Some("new" | "changes" | "after")))
            {
                save(&app, &user, draft).await?;
            }
            app.delete(format!("/imports/{draft}")).acting_as(&user).await;
        }
        if Change::query().count().await? == written {
            break;
        }
    }

    for (kind, file) in &files {
        let again = export(&app, &user, kind.name()).await;
        assert_eq!(sorted(&again), sorted(file), "{}", kind.name());
    }

    Ok(())
}

/// The lines of a file in order, since a new installation lists what has the same name in its own order.
fn sorted(file: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = file.split("\r\n").collect();
    lines.sort_unstable();

    lines
}
