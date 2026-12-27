pub mod confirmation;

use std::collections::{BTreeMap, BTreeSet};

use laravel::auth::Authenticated;
use laravel::http::UploadedFile;
use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::prelude::*;
use laravel::session::Session;
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::http::import::{self, Mode};
use crate::http::inventory::notify;
use crate::models::{EntityType, ImportDraft, Sheet, SheetColumn, SheetRow, User};
use crate::rules::HostName;
use crate::sources::read_zone_file;
use crate::support::csv::{self, MAX_ROWS};

#[laravel::input]
#[validate(authenticated)]
pub struct ImportInput {
    #[validate(
        required,
        file,
        extensions("csv", "txt", "zone", "db"),
        max_kilobytes(5120),
        label = "file"
    )]
    file: UploadedFile,
    /// What a spreadsheet holds. A zone file holds DNS records, so it names none.
    kind: Option<EntityType>,
    /// The domain of a zone file that writes names without it.
    #[transform(lowercase)]
    #[validate(max_length(253), HostName, label = "domain")]
    origin: Option<String>,
}

#[laravel::input]
#[validate(authenticated)]
pub struct ChoiceInput {
    /// The lines to leave out.
    #[serde(default)]
    #[validate(max_items(1000))]
    left_out: Vec<usize>,
    /// The field that each column of the file fills, in the order of the file.
    #[validate(max_items(200))]
    columns: Vec<Option<String>>,
}

pub async fn create() -> Page {
    inertia::render("Imports/Create", props! {})
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(input): Valid<ImportInput>,
) -> laravel::Result<Redirect> {
    let bytes = input.file.bytes().await?;
    let sheet = match input.kind {
        Some(kind) => csv::read(&bytes).map(|table| sheet_of_table(kind, table)),
        None => sheet_of_zone(&bytes, input.origin),
    };
    let sheet = match sheet {
        Ok(sheet) => sheet,
        Err(message) => invalid!(file => message),
    };
    let draft = ImportDraft::keep(&user, input.file.client_name(), &sheet).await?;

    Ok(Redirect::to(format!("/imports/{}", draft.id)))
}

pub async fn show(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<u64>,
    session: Session,
) -> laravel::Result<Page> {
    let draft = ImportDraft::of(&user, id).await?;
    let sheet = draft.contents()?;
    let results = import::run(&session, &sheet, &BTreeMap::new(), Mode::Preview).await?;

    let rows: Vec<Value> = sheet
        .rows
        .iter()
        .zip(results)
        .map(|(row, result)| json!({ "cells": row.cells, "result": result }))
        .collect();

    Ok(inertia::render(
        "Imports/Show",
        props! {
            "draft" => json!({
                "id": draft.id,
                "file_name": draft.file_name,
                "kind": sheet.kind,
                "origin": sheet.origin,
            }),
            "columns" => sheet.columns,
            "fields" => fields_of(sheet.kind),
            rows,
        },
    ))
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<u64>,
    Valid(input): Valid<ChoiceInput>,
) -> laravel::Result<Redirect> {
    let mut draft = ImportDraft::of(&user, id).await?;
    let mut sheet = draft.contents()?;
    let fields: BTreeSet<&str> = sheet.kind.form_columns().iter().map(|column| column.field).collect();
    let chosen: Vec<&String> = input.columns.iter().flatten().collect();

    if input.columns.len() != sheet.columns.len() {
        invalid!(columns => lang::get!("Choose a field for each column of the file."));
    }
    if chosen.iter().any(|field| !fields.contains(field.as_str())) {
        invalid!(columns => lang::get!("Choose a field of the form for each column."));
    }
    if chosen.iter().collect::<BTreeSet<_>>().len() != chosen.len() {
        invalid!(columns => lang::get!("Each field can only come from one column."));
    }

    for (column, field) in sheet.columns.iter_mut().zip(input.columns) {
        column.field = field;
    }
    sheet.left_out = input.left_out.into_iter().collect();
    draft.change(&sheet).await?;

    Ok(Redirect::back())
}

pub async fn destroy(Authenticated(user): Authenticated<User>, Params(id): Params<u64>) -> laravel::Result<Redirect> {
    let draft = ImportDraft::of(&user, id).await?;
    let kind = draft.contents()?.kind;
    draft.delete().await?;
    notify(&lang::get!("The file was put away without saving anything."))?;

    Ok(Redirect::to(list_of(kind)))
}

/// A spreadsheet as a sheet of one kind, with each column given the field whose form word heads it.
fn sheet_of_table(kind: EntityType, table: csv::Table) -> Sheet {
    let form_columns = kind.form_columns();
    let mut taken = BTreeSet::new();
    let columns = table
        .header
        .into_iter()
        .map(|header| {
            let field = form_columns
                .iter()
                .find(|column| {
                    !taken.contains(column.field)
                        && (lang::get!(column.label).eq_ignore_ascii_case(&header) || column.field == header)
                })
                .map(|column| column.field);
            taken.extend(field);
            SheetColumn {
                header,
                field: field.map(str::to_owned),
            }
        })
        .collect();
    let rows = table
        .rows
        .into_iter()
        .map(|line| SheetRow {
            line: line.number,
            cells: line.cells.iter().map(|cell| csv::unguarded(cell).to_owned()).collect(),
        })
        .collect();

    Sheet {
        kind,
        origin: None,
        columns,
        rows,
        left_out: BTreeSet::new(),
    }
}

/// A zone file as a sheet of DNS records, each under the subdomain that its name is.
fn sheet_of_zone(bytes: &[u8], origin: Option<String>) -> Result<Sheet, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| lang::get!("Save the file as UTF-8, then upload it again."))?;
    let lines = read_zone_file(text.trim_start_matches(csv::BOM), origin.as_deref())?;
    if lines.len() > MAX_ROWS {
        return Err(lang::get!(
            "The file has :count rows. Split it into files of at most :max rows.",
            count = lines.len().to_string(),
            max = MAX_ROWS.to_string()
        ));
    }

    let fields = ["subdomain_id", "record_type", "target", "proxied"];
    let form_columns = EntityType::DnsRecord.form_columns();
    let columns = fields
        .iter()
        .filter_map(|field| form_columns.iter().find(|column| column.field == *field))
        .map(|column| SheetColumn {
            header: lang::get!(column.label),
            field: Some(column.field.to_owned()),
        })
        .collect();
    let rows = lines
        .into_iter()
        .map(|line| {
            let proxied = match line.record.proxied {
                Some(true) => lang::get!("Yes"),
                Some(false) => lang::get!("No"),
                None => String::new(),
            };
            SheetRow {
                line: line.number,
                cells: vec![line.record.name, line.record.record_type, line.record.content, proxied],
            }
        })
        .collect();

    Ok(Sheet {
        kind: EntityType::DnsRecord,
        origin,
        columns,
        rows,
        left_out: BTreeSet::new(),
    })
}

/// The page that lists a kind.
pub fn list_of(kind: EntityType) -> String {
    format!("/{}", kind.name().plural().replace('_', "-"))
}

/// The fields that the columns of a file of this kind can fill, in the words of the form.
fn fields_of(kind: EntityType) -> Vec<Value> {
    kind.form_columns()
        .iter()
        .map(|column| json!({ "field": column.field, "label": lang::get!(column.label) }))
        .collect()
}
