pub mod check;
pub mod confirmation;

use std::collections::BTreeSet;

use laravel::auth::Authenticated;
use laravel::http::UploadedFile;
use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::graph::{Cell, Graph};
use crate::http::inventory::notify;
use crate::models::{EntityType, ImportDraft, Outcome, RowResult, Sheet, SheetColumn, SheetRow, User};
use crate::rules::HostName;
use crate::sources::read_zone_file;
use crate::support::csv::{self, MAX_ROWS};

/// The longest file name that every database keeps.
const LONGEST_FILE_NAME: usize = 255;

#[laravel::input]
#[validate(authenticated)]
pub struct ImportInput {
    #[validate(
        required,
        file,
        extensions("csv", "txt", "zone", "db")
            .message("Upload a CSV file or a zone file. Save a spreadsheet as CSV UTF-8 first."),
        max_kilobytes(5120).message("The file can be at most 5 MB."),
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

pub async fn create(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let mut drafts = Vec::new();
    for draft in ImportDraft::open(&user).await? {
        let sheet = draft.contents().await?;
        drafts.push(json!({
            "id": draft.id,
            "file_name": draft.file_name,
            "kind": sheet.kind,
            "rows": sheet.rows.len(),
            "saved": sheet.saved(),
            "unsaved": sheet.unsaved(),
            "created_at": draft.created_at,
        }));
    }

    let graph = Graph::visible().await?;

    Ok(inertia::render(
        "Imports/Create",
        props! {
            drafts,
            "order" => EntityType::import_order(),
            "directory" => graph.directory(),
        },
    ))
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
    let draft = ImportDraft::keep(&user, &file_name_of(input.file.client_name()), &sheet).await?;

    Ok(Redirect::to(format!("/imports/{}", draft.id)))
}

/// What a file holds and what became of each row, as the last check or save left it.
pub async fn show(Authenticated(user): Authenticated<User>, Params(id): Params<u64>) -> laravel::Result<Page> {
    let draft = ImportDraft::of(&user, id).await?;
    let sheet = draft.contents().await?;
    let rows: Vec<Value> = sheet
        .rows
        .iter()
        .map(|row| json!({ "line": row.line, "cells": row.cells, "result": row.result }))
        .collect();

    let graph = Graph::visible().await?;

    Ok(inertia::render(
        "Imports/Show",
        props! {
            "draft" => json!({
                "id": draft.id,
                "file_name": draft.file_name,
                "name": draft.name(),
                "kind": sheet.kind,
                "origin": sheet.origin,
                "is_saving": sheet.is_saving,
                "saved": sheet.saved(),
                "unsaved": sheet.unsaved(),
            }),
            "columns" => &sheet.columns,
            "fields" => fields_of(sheet.kind),
            "left_out" => &sheet.left_out,
            rows,
            "directory" => graph.directory(),
        },
    ))
}

/// Chooses the fields of the columns and the rows to leave out. Rows are checked again only when a column
/// fills another field than before.
pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<u64>,
    Valid(input): Valid<ChoiceInput>,
) -> laravel::Result<Redirect> {
    let draft = ImportDraft::of(&user, id).await?;
    let sheet = draft.contents().await?;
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

    draft
        .change(|sheet| {
            let is_changed = sheet
                .columns
                .iter()
                .zip(&input.columns)
                .any(|(column, field)| column.field != *field);
            if is_changed {
                for (column, field) in sheet.columns.iter_mut().zip(&input.columns) {
                    column.field.clone_from(field);
                }
                for row in &mut sheet.rows {
                    if !row.result.as_ref().is_some_and(is_lasting) {
                        row.result = None;
                    }
                }
                sheet.is_saving = false;
            }
            sheet.left_out = input.left_out.iter().copied().collect();
        })
        .await?;

    Ok(Redirect::back())
}

pub async fn destroy(Authenticated(user): Authenticated<User>, Params(id): Params<u64>) -> laravel::Result<Redirect> {
    let sheet = ImportDraft::of(&user, id).await?.put_away().await?;
    let message = match sheet.saved() {
        0 => lang::get!("The file was put away without saving anything."),
        saved => lang::get!(
            "The file was put away. :count of its rows were saved.",
            count = csv::thousands(saved)
        ),
    };
    notify(&message)?;

    Ok(Redirect::to(list_of(sheet.kind)))
}

/// What stays of a row whatever a column fills: that it's saved, or that Layer8 doesn't keep it.
fn is_lasting(result: &RowResult) -> bool {
    matches!(result.outcome, Outcome::Saved | Outcome::Skipped { .. })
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
            result: None,
        })
        .collect();

    Sheet {
        kind,
        origin: None,
        columns,
        rows,
        left_out: BTreeSet::new(),
        is_saving: false,
    }
}

/// A zone file as a sheet of DNS records, each under the subdomain that its name is. What Layer8 doesn't keep
/// is there too, with why it's left out.
fn sheet_of_zone(bytes: &[u8], origin: Option<String>) -> Result<Sheet, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| lang::get!("Save the file as UTF-8, then upload it again."))?;
    csv::refuse_nul(text)?;
    let lines = read_zone_file(text.trim_start_matches(csv::BOM), origin.as_deref())?;
    if lines.len() > MAX_ROWS {
        return Err(lang::get!(
            "The file has :count rows. Split it into files of at most :max rows.",
            count = csv::thousands(lines.len()),
            max = csv::thousands(MAX_ROWS)
        ));
    }

    let fields = ["subdomain_id", "record_type", "target", "proxied"];
    let form_columns = EntityType::DnsRecord.form_columns();
    let kept_types = form_columns
        .iter()
        .find_map(|column| match column.cell {
            Cell::Choice(choices) if column.field == "record_type" => Some(choices),
            _ => None,
        })
        .unwrap_or_default();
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
            let is_kept = kept_types.iter().any(|(kept, _)| *kept == line.record.record_type);
            let skipped = if line.is_outside {
                Some(lang::get!(
                    "This record is outside the zone of the file, so it's left out."
                ))
            } else if !is_kept {
                Some(lang::get!(
                    "Layer8 doesn't keep :kind records.",
                    kind = line.record.record_type.clone()
                ))
            } else {
                None
            };
            SheetRow {
                line: line.number,
                cells: vec![line.record.name, line.record.record_type, line.record.content, proxied],
                result: skipped.map(|reason| RowResult::of(Outcome::Skipped { reason })),
            }
        })
        .collect();

    Ok(Sheet {
        kind: EntityType::DnsRecord,
        origin,
        columns,
        rows,
        left_out: BTreeSet::new(),
        is_saving: false,
    })
}

/// The name of the uploaded file without what no database keeps, and short enough for every one.
fn file_name_of(name: &str) -> String {
    let name: String = name.chars().filter(|character| !character.is_control()).collect();
    if name.chars().count() <= LONGEST_FILE_NAME {
        return name;
    }

    match name.rsplit_once('.') {
        Some((stem, extension)) if extension.chars().count() < 10 => {
            let stem: String = stem
                .chars()
                .take(LONGEST_FILE_NAME - 1 - extension.chars().count())
                .collect();
            format!("{stem}.{extension}")
        }
        _ => name.chars().take(LONGEST_FILE_NAME).collect(),
    }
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
