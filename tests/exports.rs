use std::collections::BTreeMap;

use app::actions::relate;
use app::graph::Cell;
use app::models::{Client, Domain, EntityType, Project, Provider, RelationType, User};
use laravel::lang;
use laravel::model::create;
use laravel::testing::prelude::*;
use regex::Regex;

async fn domain_at_a_registrar() -> laravel::Result<Domain> {
    let registrar = create!(Provider {
        name: "Contoh Registrar",
        category: "registrar"
    })
    .await?;
    let domain = create!(Domain {
        name: "contoh.example",
        owner: "=HYPERLINK(\"http://x.example\")",
        notes: "Dibayar kantor.\nTagihan ke keuangan."
    })
    .await?;
    relate(&domain, RelationType::RegisteredAt, &registrar).await?;

    Ok(domain)
}

#[laravel::test]
async fn exports_one_kind_with_the_words_of_its_form(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    domain_at_a_registrar().await?;
    let user = User::factory().viewer().create().await?;

    let response = app.get("/exports/domain").acting_as(&user).await;

    response
        .assert_ok()
        .assert_header("content-type", "text/csv; charset=utf-8")
        .assert_download(&format!("layer8-domain-{}.csv", laravel::now().date()));
    let text = response.text();
    let lines: Vec<&str> = text
        .strip_prefix('\u{feff}')
        .unwrap_or_default()
        .split("\r\n")
        .collect();
    assert_eq!(
        lines,
        [
            "Domain;Terdaftar sejak;Habis pada;Perpanjang otomatis;Harga per tahun (IDR);Link perpanjang;\
             Nameserver;Pemilik akun;Cara perpanjang;Link runbook;Link insiden;Registrar;DNS diatur di;Hosting;\
             Kotak surat di;Project;Status;Tag;Catatan",
            "contoh.example;;;;;;;\"'=HYPERLINK(\"\"http://x.example\"\")\";;;;Contoh Registrar;;;;;Aktif;;\
             \"Dibayar kantor.\nTagihan ke keuangan.\"",
            "",
        ]
    );

    Ok(())
}

#[laravel::test]
async fn exports_every_item_in_the_words_of_the_api(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let domain = domain_at_a_registrar().await?;
    let user = User::factory().viewer().create().await?;

    let response = app.get("/exports/all").acting_as(&user).await;

    response
        .assert_ok()
        .assert_header("content-type", "application/json; charset=utf-8")
        .assert_download(&format!("layer8-{}.json", laravel::now().date()));
    let items = response.json().as_array().cloned().unwrap_or_default();
    let item_of = |kind: &str| items.iter().find(|item| item["kind"] == kind).cloned();
    let registrar = item_of("provider").unwrap_or_default();
    assert_eq!(items.len(), 2, "{}", response.text());
    assert_eq!(registrar["name"], "Contoh Registrar");
    assert_eq!(
        item_of("domain"),
        Some(json!({
            "kind": "domain",
            "id": domain.id,
            "name": "contoh.example",
            "lifecycle": "active",
            "clients": [],
            "projects": [],
            "tags": [],
            "notes": "Dibayar kantor.\nTagihan ke keuangan.",
            "attributes": {},
            "fields": {
                "nameservers": [],
                "owner": "=HYPERLINK(\"http://x.example\")",
                "renewal_method": null,
                "runbook_url": null,
                "incident_url": null,
            },
            "links": [{
                "relation": "registered_at",
                "item": { "kind": "provider", "id": registrar["id"], "name": "Contoh Registrar" },
            }],
        }))
    );

    Ok(())
}

#[laravel::test]
async fn exports_nothing_of_another_client(app: Application) -> laravel::Result<()> {
    let theirs = create!(Client { name: "Klien Alfa" }).await?;
    let their_project = create!(Project {
        client: &theirs,
        name: "Alfa Web"
    })
    .await?;
    let other = create!(Client { name: "Klien Beta" }).await?;
    let other_project = create!(Project {
        client: &other,
        name: "Beta Web"
    })
    .await?;
    let registrar = create!(Provider {
        name: "Contoh Registrar",
        category: "registrar"
    })
    .await?;
    for (name, project) in [("alfa.example", &their_project), ("beta.example", &other_project)] {
        let domain = create!(Domain { name }).await?;
        relate(&domain, RelationType::BelongsToProject, project).await?;
        relate(&domain, RelationType::RegisteredAt, &registrar).await?;
    }
    let user = User::factory().viewer().limited().create().await?;
    user.clients().attach(theirs.id).await?;

    let domains = app.get("/exports/domain").acting_as(&user).await.text();
    let everything = app.get("/exports/all").acting_as(&user).await.text();

    assert!(
        domains.contains("alfa.example;") && domains.contains("Alfa Web"),
        "{domains}"
    );
    assert!(
        everything.contains("\"alfa.example\"") && everything.contains("Alfa Web"),
        "{everything}"
    );
    for text in [&domains, &everything] {
        assert!(!text.contains("beta.example") && !text.contains("Beta"), "{text}");
    }

    Ok(())
}

#[laravel::test]
async fn a_kind_that_does_not_exist_is_not_found(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.get("/exports/passwords").acting_as(&user).await.assert_not_found();

    Ok(())
}

/// The forms name their fields in `resources/js/lib/entities.ts`, and the columns name them the same, so
/// that whoever reads an exported file finds the words of the form. A person's `active` is called
/// `Aktif`, because their status is the column of the lifecycle.
#[laravel::test]
async fn the_columns_are_named_as_their_forms_name_them(_app: Application) -> laravel::Result<()> {
    let forms = form_words(include_str!("../resources/js/lib/entities.ts"));

    for entity_type in EntityType::all() {
        let form = &forms[entity_type.name()];
        for column in entity_type.form_columns() {
            let word = match column.field {
                "lifecycle" => "Status",
                "tags" => "Tag",
                "notes" => "Catatan",
                "active" => "Aktif",
                field => form.get(field).map_or("", String::as_str),
            };

            assert_eq!(
                lang::get!(column.label),
                word,
                "{} {}",
                entity_type.name(),
                column.field
            );
            if let Cell::Choice(choices) = column.cell {
                for (_, word) in choices {
                    assert_ne!(lang::get!(word), "", "{word}");
                }
            }
        }
    }

    Ok(())
}

/// The label of each field and link of each form, by its kind and then by the field or `links.<rel>`.
fn form_words(source: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let kind = Regex::new(r"(?m)^ {4}(\w+): \{$").expect("a valid pattern");
    let field =
        Regex::new(r"\b(name|rel): '([^']+)'[^}]*?label: '([^']+)'|name\('[^']*'\)|\b(?:optionalProject|project)\b")
            .expect("a valid pattern");
    let entities = &source[source.find("export const entities").unwrap_or_default()..];
    let starts: Vec<(usize, String)> = kind
        .captures_iter(entities)
        .filter_map(|found| Some((found.get(0)?.start(), found[1].to_owned())))
        .collect();

    starts
        .iter()
        .enumerate()
        .map(|(index, (start, name))| {
            let end = starts.get(index + 1).map_or(entities.len(), |(end, _)| *end);
            let words = field
                .captures_iter(&entities[*start..end])
                .map(|found| match (found.get(1), found.get(2), found.get(3)) {
                    (Some(what), Some(name), Some(label)) if what.as_str() == "rel" => {
                        (format!("links.{}", name.as_str()), label.as_str().to_owned())
                    }
                    (Some(_), Some(name), Some(label)) => (name.as_str().to_owned(), label.as_str().to_owned()),
                    _ if found[0].starts_with("name(") => ("name".to_owned(), "Nama".to_owned()),
                    _ => ("links.belongs_to_project".to_owned(), "Project".to_owned()),
                })
                .collect();
            (name.clone(), words)
        })
        .collect()
}
