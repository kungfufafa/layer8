//! Saving the rows of a file through the form of their kind, so that a row keeps every rule and derived
//! value that the form keeps. A preview saves them too, in a transaction that it then takes back, so that
//! it tells exactly what a save would do.

use std::collections::{BTreeMap, BTreeSet};
use std::pin::Pin;
use std::sync::Arc;

use laravel::axum::body::Body;
use laravel::db;
use laravel::http::Method;
use laravel::http::header::CONTENT_TYPE;
use laravel::prelude::*;
use laravel::session::Session;
use laravel::validation::{InvalidInput, ValidatesRequest, invalid};
use laravel::{inertia, lang};
use serde::Serialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::graph::{Cell, Column, Draft, DraftValue, Graph, LINK_EXTRA, cell_text, fill};
use crate::http::handlers;
use crate::http::inventory::Editing;
use crate::http::middleware::{check_input, ensure_changeable, refuse_secrets};
use crate::models::{
    App, Certificate, Clearance, Client, ComputeNode, DataResource, DataStore, Deployment, DnsRecord, Domain,
    EntityKey, EntityType, Environment, ExternalService, Hop, HopListener, HopRule, Ip, Network, Person, Policy,
    Project, Provider, Sheet, SheetRow, Subdomain, Subscription, Team, Workload,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Tells what each row would do, and keeps nothing.
    Preview,
    /// Keeps every chosen row, or none of them when one can't be saved.
    Save,
}

/// What became of one row of a file.
#[derive(Clone, Debug, Serialize)]
pub struct RowResult {
    pub line: usize,
    #[serde(flatten)]
    pub outcome: Outcome,
    /// The item as the row found it, which a save must find the same.
    pub seen: String,
    /// What is added before the row, such as the subdomain of a record.
    pub adds: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    New,
    Changes { changes: Vec<CellChange> },
    Same,
    Refused { reasons: Vec<Reason> },
    LeftOut,
}

/// A column that a row changes, in the words of the file.
#[derive(Clone, Debug, Serialize)]
pub struct CellChange {
    pub column: String,
    pub from: String,
    pub to: String,
}

/// Why a row can't be saved, with the column at fault when there is one.
#[derive(Clone, Debug, Serialize)]
pub struct Reason {
    pub column: Option<String>,
    pub message: String,
}

impl RowResult {
    pub fn is_refused(&self) -> bool {
        matches!(self.outcome, Outcome::Refused { .. })
    }
}

/// Runs the chosen rows of a sheet in the order of the file, and then once more those that name an item
/// that a later row adds. `seen` holds what a preview found of each line's item, which a save must find
/// again. The toasts of the forms go with whatever is taken back.
pub async fn run(
    session: &Session,
    sheet: &Sheet,
    seen: &BTreeMap<usize, String>,
    mode: Mode,
) -> laravel::Result<Vec<RowResult>> {
    let mut results: BTreeMap<usize, RowResult> = sheet
        .rows
        .iter()
        .filter(|row| sheet.left_out.contains(&row.line))
        .map(|row| (row.line, left_out(row.line)))
        .collect();
    let mut is_taken_back = false;
    let access = Clearance::current()?;
    let view = View::load(&access).await?;
    let mut run = Run {
        session,
        sheet,
        mode,
        access,
        known: view.whole.keys().collect(),
        claimed: BTreeSet::new(),
        view,
    };

    let ran = db::transaction(async |_| {
        let mut waiting: Vec<&SheetRow> = sheet
            .rows
            .iter()
            .filter(|row| !sheet.left_out.contains(&row.line))
            .collect();

        while !waiting.is_empty() {
            let mut still = Vec::new();
            for row in &waiting {
                let (result, is_waiting) = Box::pin(run.saved(row, seen.get(&row.line))).await?;
                if is_waiting {
                    still.push(*row);
                }
                results.insert(row.line, result);
            }
            if still.len() == waiting.len() {
                break;
            }
            waiting = still;
        }

        if mode == Mode::Save && !results.values().any(RowResult::is_refused) {
            return Ok(());
        }
        is_taken_back = true;

        Err(laravel::abort(409))
    })
    .await;

    match ran {
        Err(_) if is_taken_back => inertia::flash("toast", Value::Null)?,
        ran => ran?,
    }

    Ok(results.into_values().collect())
}

/// One run through the rows of a file.
struct Run<'a> {
    session: &'a Session,
    sheet: &'a Sheet,
    mode: Mode,
    access: Clearance,
    /// The items that were there before the file.
    known: BTreeSet<EntityKey>,
    /// The items that an earlier row is about.
    claimed: BTreeSet<EntityKey>,
    /// Loaded again only when a row changed something, which keeps a long file from reading the
    /// inventory once for every row.
    view: View,
}

impl Run<'_> {
    /// What a row became, and whether it waits for an item that another row may add.
    async fn saved(&mut self, row: &SheetRow, seen: Option<&String>) -> laravel::Result<(RowResult, bool)> {
        let Self {
            session, sheet, mode, ..
        } = *self;
        let mut read = read_row(&self.view, sheet, row);
        let fingerprint = fingerprint(&self.view.graph, read.item);
        let warnings = warnings(&self.view.whole, sheet, row, self.access.limits.is_none());
        let adds = read.adds.clone();
        let result = |outcome: Outcome| RowResult {
            line: row.line,
            adds: if matches!(outcome, Outcome::Refused { .. }) {
                Vec::new()
            } else {
                adds.clone()
            },
            outcome,
            seen: fingerprint.clone(),
            warnings: warnings.clone(),
        };

        if mode == Mode::Save && seen.is_some_and(|seen| *seen != fingerprint) {
            let message = lang::get!("This item was changed after the file was checked. Check the file again.");
            return Ok((result(refused(None, message)), false));
        }
        if !read.reasons.is_empty() {
            let is_waiting = read.is_waiting;
            return Ok((result(Outcome::Refused { reasons: read.reasons }), is_waiting));
        }
        if let Some(item) = read.item
            && (!self.known.contains(&item) || !self.claimed.insert(item))
        {
            let message = lang::get!("Another row of the file is about this item already.");
            return Ok((result(refused(None, message)), false));
        }
        if read.item.is_some_and(|item| self.view.graph.form_of(item) == read.form) {
            return Ok((result(Outcome::Same), false));
        }

        let before = read.item.map(|item| self.view.graph.form_of(item));
        let checked = db::transaction(async |_| {
            if !read.adds.is_empty() {
                for hostname in &read.adds {
                    let mut form = EntityType::Subdomain.blank_form();
                    form.insert("hostname".to_owned(), json!(hostname));
                    save_with_form(session, EntityType::Subdomain, &form, None).await?;
                }
                self.view = View::load(&self.access).await?;
                read = read_row(&self.view, sheet, row);
                if let Some(reason) = read.reasons.first() {
                    invalid!("item" => reason.message.clone());
                }
            }

            refuse_secrets(&Value::Object(read.form.clone()))?;
            if let Some(limits) = &self.access.limits {
                let whole = &self.view.whole;
                let scope = whole.scope(limits);
                if let Some(item) = read.item {
                    ensure_changeable(&scope, Some(item), "item")?;
                }
                check_input(
                    &scope,
                    read.item.and_then(|item| whole.row(item)),
                    &Value::Object(read.form.clone()),
                )?;
                drop(scope);
            }

            save_with_form(session, sheet.kind, &read.form, read.item).await
        })
        .await;

        let outcome = match checked {
            Err(error) if error.status().is_client_error() => {
                if !adds.is_empty() {
                    self.view = View::load(&self.access).await?;
                }
                Outcome::Refused {
                    reasons: reasons_of(&error, sheet, &read.form),
                }
            }
            Err(error) => return Err(error),
            Ok(()) => {
                let previous = std::mem::replace(&mut self.view, View::load(&self.access).await?);
                match read.item {
                    None => Outcome::New,
                    Some(item) if mode == Mode::Preview => {
                        let changes = changes(&previous.graph, &self.view.graph, sheet, before.as_ref(), item);
                        if changes.is_empty() {
                            Outcome::Same
                        } else {
                            Outcome::Changes { changes }
                        }
                    }
                    Some(_) => Outcome::Changes { changes: Vec::new() },
                }
            }
        };

        Ok((result(outcome), false))
    }
}

/// The graph as the person of the import sees it, whole and in part, with the names they may point at.
struct View {
    whole: Arc<Graph>,
    graph: Graph,
    names: Names,
}

impl View {
    async fn load(access: &Clearance) -> laravel::Result<Self> {
        let whole = Arc::new(Graph::load().await?);
        let graph = Graph::seen_by(Arc::clone(&whole), access);
        let names = Names::of(&graph);

        Ok(Self { whole, graph, names })
    }
}

/// A row read into the form of its kind.
struct Read {
    /// The item that the row is about, when one exists already.
    item: Option<EntityKey>,
    form: Map<String, Value>,
    reasons: Vec<Reason>,
    /// Whether every reason is a name that names nothing yet.
    is_waiting: bool,
    /// The hostnames of the subdomains that a record needs and that don't exist yet.
    adds: Vec<String>,
}

fn read_row(view: &View, sheet: &Sheet, row: &SheetRow) -> Read {
    let View { graph, names, .. } = view;
    let columns = sheet.kind.form_columns();
    let mut cells: Vec<(&Column, &str, Value)> = Vec::new();
    let mut reasons = Vec::new();
    let mut is_waiting = true;
    let mut adds = Vec::new();

    for (sheet_column, cell) in sheet.columns.iter().zip(&row.cells) {
        let field = sheet_column.field.as_deref();
        let Some(column) = columns.iter().find(|column| Some(column.field) == field) else {
            continue;
        };
        let cell = cell.trim();
        match value_of(graph, names, column, cell) {
            Ok(value) => cells.push((column, cell, value)),
            Err(Unread::Missing(_)) if sheet.kind == EntityType::DnsRecord && column.field == "subdomain_id" => {
                adds.push(cell.to_lowercase());
            }
            Err(unread) => {
                let (message, waits) = match unread {
                    Unread::Missing(message) => (message, true),
                    Unread::Wrong(message) => (message, false),
                };
                is_waiting &= waits;
                reasons.push(Reason {
                    column: Some(sheet_column.header.clone()),
                    message,
                });
            }
        }
    }

    let identity = Draft {
        name: None,
        entity_type: sheet.kind,
        values: cells
            .iter()
            .flat_map(|(column, _, value)| identity_values(column, value))
            .collect(),
    };
    let item = if adds.is_empty() {
        graph.find_same(&identity)
    } else {
        None
    };
    if let Some(place) = graph.unclear_place(&identity) {
        is_waiting = false;
        let column = columns.iter().find(|column| column.field == place);
        reasons.push(Reason {
            column: column.map(|column| lang::get!(column.label)),
            message: lang::get!("Several items fit this row. Fill in this column to tell them apart."),
        });
    }

    let current = item.map(|item| graph.form_of(item));
    let mut form = current.clone().unwrap_or_else(|| sheet.kind.blank_form());
    for (column, cell, value) in cells {
        let is_unchanged = current
            .as_ref()
            .is_some_and(|current| same_text(column, &cell_text(column, &graph.cell(column, current)), cell));
        let is_blank_on_new = item.is_none() && cell.is_empty();
        if !is_unchanged && !is_blank_on_new {
            fill(&mut form, column, value);
        }
    }

    Read {
        item,
        form,
        is_waiting: is_waiting && !reasons.is_empty(),
        reasons,
        adds,
    }
}

/// What a cell tells about which item a row is, in the shape that finding the same item compares: the
/// items that a field points at by key, and what a subscription covers one by one.
fn identity_values(column: &Column, value: &Value) -> Vec<DraftValue> {
    let draft = |field: &str, value: Value| DraftValue {
        field: field.to_owned(),
        value,
    };

    match column.cell {
        _ if value.is_null() => Vec::new(),
        Cell::Item(entity_type) => vec![draft(column.field, json!(value.as_u64().map(|id| entity_type.key(id))))],
        Cell::Items(_) if column.field == "links.covers" => value
            .as_array()
            .into_iter()
            .flatten()
            .map(|target| {
                draft(
                    "covers",
                    json!({ "entity_type": target["entity_type"], "id": target["id"] }),
                )
            })
            .collect(),
        Cell::Items(_) => Vec::new(),
        _ => vec![draft(column.field, value.clone())],
    }
}

/// The items that someone may point at, by kind and by name in lowercase.
struct Names(BTreeMap<(EntityType, String), Vec<EntityKey>>);

impl Names {
    fn of(graph: &Graph) -> Self {
        let mut names: BTreeMap<(EntityType, String), Vec<EntityKey>> = BTreeMap::new();
        for listing in graph.directory() {
            let key = listing.entity_type.key(listing.id);
            names
                .entry((listing.entity_type, listing.label.to_lowercase()))
                .or_default()
                .push(key);
        }

        Self(names)
    }

    fn find(&self, entity_types: &[EntityType], name: &str) -> Vec<EntityKey> {
        let name = name.to_lowercase();

        entity_types
            .iter()
            .flat_map(|entity_type| self.0.get(&(*entity_type, name.clone())).into_iter().flatten().copied())
            .collect()
    }
}

/// Why a cell can't be read.
enum Unread {
    /// It names an item that doesn't exist, which a later row may add.
    Missing(String),
    Wrong(String),
}

/// The value that the form sends for what a cell says. What the form's own rules have to judge, such as
/// a number that isn't one, is sent as it's written, so that the form says what is wrong with it.
fn value_of(graph: &Graph, names: &Names, column: &Column, cell: &str) -> Result<Value, Unread> {
    if cell.is_empty() {
        return Ok(match column.cell {
            Cell::Items(_) | Cell::Kinds(_) => json!([]),
            _ => Value::Null,
        });
    }

    Ok(match column.cell {
        Cell::Text => json!(cell),
        Cell::Number => cell.parse::<i64>().map_or_else(|_| json!(cell), |number| json!(number)),
        Cell::Amount => json!(amount(cell)),
        Cell::Date => json!(date(cell)),
        Cell::YesNo => yes_or_no(cell).map_or_else(|| json!(cell), |yes| json!(yes)),
        Cell::Choice(choices) => {
            let chosen = choices
                .iter()
                .find(|(value, word)| value.eq_ignore_ascii_case(cell) || lang::get!(word).eq_ignore_ascii_case(cell));
            match chosen.map(|(value, _)| *value) {
                Some(value) => serde_json::from_str::<Value>(value)
                    .ok()
                    .filter(|value| value.is_boolean() || value.is_number())
                    .unwrap_or_else(|| json!(value)),
                None => json!(cell),
            }
        }
        Cell::Kind(category) => json!(kind(graph, category, cell)?),
        Cell::Kinds(category) => {
            let kinds = cell.split(',').map(str::trim).filter(|kind| !kind.is_empty());
            json!(
                kinds
                    .map(|name| kind(graph, category, name))
                    .collect::<Result<Vec<_>, _>>()?
            )
        }
        Cell::Item(entity_type) => json!(named(names, &[entity_type], cell)?.id),
        Cell::Items(entity_types) => {
            let parts = cell.split(['\n', ';']).map(str::trim).filter(|part| !part.is_empty());
            json!(
                parts
                    .map(|text| target(names, entity_types, text))
                    .collect::<Result<Vec<_>, _>>()?
            )
        }
    })
}

/// A link with what it carries besides its name, as the export writes it.
fn target(names: &Names, entity_types: &[EntityType], text: &str) -> Result<Value, Unread> {
    let (name, extra) = match text.rsplit_once(LINK_EXTRA.trim()) {
        Some((name, extra)) if names.find(entity_types, text).is_empty() => (name.trim(), Some(extra.trim())),
        _ => (text, None),
    };
    let key = named(names, entity_types, name)?;
    let mut target = json!({ "entity_type": key.entity_type, "id": key.id });

    match extra {
        None => {}
        Some(extra) if extra.eq_ignore_ascii_case(&lang::get!("needed")) => target["strength"] = json!("hard"),
        Some(extra) if extra.ends_with('%') => target["share_pct"] = json!(amount(extra.trim_end_matches('%'))),
        Some(extra) if extra.starts_with("http://") || extra.starts_with("https://") => {
            target["dns_url"] = json!(extra);
        }
        Some(extra) => {
            return Err(Unread::Wrong(lang::get!(
                ":text isn't a share such as 50%, \"needed\", or a link.",
                text = extra
            )));
        }
    }

    Ok(target)
}

/// The item of one of these kinds that someone may point at by this name.
fn named(names: &Names, entity_types: &[EntityType], name: &str) -> Result<EntityKey, Unread> {
    if name.eq_ignore_ascii_case(&lang::get!("Another client's item")) {
        return Err(Unread::Wrong(lang::get!(
            "This row points at another client's item, so only someone who sees that client can import it."
        )));
    }
    let found = names.find(entity_types, name);
    let kind = entity_types
        .first()
        .map(|entity_type| entity_type.label())
        .unwrap_or_default();

    match found.as_slice() {
        [key] => Ok(*key),
        [] => Err(Unread::Missing(lang::get!(
            "No :kind is called :name.",
            kind = kind,
            name = name
        ))),
        _ => Err(Unread::Wrong(lang::get!(
            "Several of the :kind are called :name. Give them names of their own first.",
            kind = kind,
            name = name
        ))),
    }
}

fn kind(graph: &Graph, category: &str, name: &str) -> Result<String, Unread> {
    graph
        .kinds
        .iter()
        .find(|known| known.category == category && (known.kind == name || known.label.eq_ignore_ascii_case(name)))
        .map(|known| known.kind.clone())
        .ok_or_else(|| Unread::Wrong(lang::get!("There's no type called :name.", name = name)))
}

/// A price as people write it: with or without `Rp`, and with dots or commas between thousands.
fn amount(text: &str) -> String {
    let digits: String = text
        .trim_start_matches("Rp")
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    let groups: Vec<&str> = digits.split(['.', ',']).collect();
    let is_grouped = groups.len() > 1
        && groups[0].len() <= 3
        && groups[1..]
            .iter()
            .all(|group| group.len() == 3 && group.bytes().all(|byte| byte.is_ascii_digit()));

    if is_grouped {
        groups.concat()
    } else {
        digits.replace(',', ".")
    }
}

/// A date as the form sends it, from one written as `2026-12-27` or as `27/12/2026`.
fn date(text: &str) -> String {
    let parts: Vec<&str> = text.split(['/', '-', '.']).collect();

    match parts.as_slice() {
        [day, month, year] if year.len() == 4 && day.len() <= 2 && month.len() <= 2 => {
            format!("{year}-{month:0>2}-{day:0>2}")
        }
        _ => text.to_owned(),
    }
}

fn yes_or_no(text: &str) -> Option<bool> {
    let is = |word: &str| text.eq_ignore_ascii_case(word);

    if is(&lang::get!("Yes")) || is("yes") || is("true") || is("1") {
        Some(true)
    } else if is(&lang::get!("No")) || is("no") || is("false") || is("0") {
        Some(false)
    } else {
        None
    }
}

/// Whether a cell says what a column already holds, so that saving the row keeps it as it is. Names may
/// be on lines of their own or apart with semicolons.
fn same_text(column: &Column, current: &str, cell: &str) -> bool {
    let parts = |text: &str| -> Vec<String> {
        match column.cell {
            Cell::Items(_) => text.split(['\n', ';']).map(str::trim).map(str::to_owned).collect(),
            _ => vec![text.trim().to_owned()],
        }
    };

    parts(current) == parts(cell)
}

/// What a save of the row changed in the columns of the file.
fn changes(
    before: &Graph,
    after: &Graph,
    sheet: &Sheet,
    form: Option<&Map<String, Value>>,
    item: EntityKey,
) -> Vec<CellChange> {
    let Some(form) = form else {
        return Vec::new();
    };
    let now = after.form_of(item);
    let columns = sheet.kind.form_columns();

    sheet
        .columns
        .iter()
        .filter_map(|sheet_column| {
            let column = columns
                .iter()
                .find(|column| Some(column.field) == sheet_column.field.as_deref())?;
            let from = cell_text(column, &before.cell(column, form));
            let to = cell_text(column, &after.cell(column, &now));

            (from != to).then(|| CellChange {
                column: sheet_column.header.clone(),
                from,
                to,
            })
        })
        .collect()
}

/// What a row should know before it's saved: that a sync reads the zone of its record again. Only someone who
/// sees every client is told which zone and account, because a zone can be another client's domain.
fn warnings(whole: &Graph, sheet: &Sheet, row: &SheetRow, sees_accounts: bool) -> Vec<String> {
    if sheet.kind != EntityType::DnsRecord {
        return Vec::new();
    }
    let hostname = sheet
        .columns
        .iter()
        .zip(&row.cells)
        .find(|(column, _)| column.field.as_deref() == Some("subdomain_id"))
        .map(|(_, cell)| cell.trim().to_lowercase());

    hostname
        .and_then(|hostname| Some((whole.dns_zone_of(&hostname)?, whole.dns_host_of(&hostname)?)))
        .map(|(zone, account)| {
            if sees_accounts {
                lang::get!(
                    "A sync reads :zone from :account, and changes this record back to what it finds there.",
                    zone = zone,
                    account = account.name.clone()
                )
            } else {
                lang::get!("A sync reads the zone of this record, and changes it back to what it finds there.")
            }
        })
        .into_iter()
        .collect()
}

/// What the item of a row is like now, which a save compares with what the preview found.
fn fingerprint(graph: &Graph, item: Option<EntityKey>) -> String {
    let form = item.map(|item| graph.form_of(item));
    let digest = Sha256::digest(json!(form).to_string());

    digest.iter().take(12).map(|byte| format!("{byte:02x}")).collect()
}

fn left_out(line: usize) -> RowResult {
    RowResult {
        line,
        outcome: Outcome::LeftOut,
        seen: String::new(),
        adds: Vec::new(),
        warnings: Vec::new(),
    }
}

fn refused(column: Option<String>, message: String) -> Outcome {
    Outcome::Refused {
        reasons: vec![Reason { column, message }],
    }
}

/// The messages of a refusal, each with the column of the file that holds the field at fault.
fn reasons_of(error: &laravel::Error, sheet: &Sheet, form: &Map<String, Value>) -> Vec<Reason> {
    let Some(invalid) = error.downcast_ref::<InvalidInput>() else {
        return vec![Reason {
            column: None,
            message: lang::get!("This row can't be saved."),
        }];
    };

    invalid
        .errors()
        .iter()
        .flat_map(|(field, messages)| {
            let column = column_of(sheet, form, field);
            messages.iter().map(move |message| Reason {
                column: column.clone(),
                message: message.clone(),
            })
        })
        .collect()
}

/// The header of the column that fills a field of the form, as validation names it.
fn column_of(sheet: &Sheet, form: &Map<String, Value>, field: &str) -> Option<String> {
    let parts: Vec<&str> = field.split('.').collect();
    let named = match parts.as_slice() {
        ["details", "links", index, ..] => {
            let links = &form["details"]["links"][index.parse::<usize>().ok()?];
            format!("links.{}", links["rel_type"].as_str()?)
        }
        ["details", name, ..] => (*name).to_owned(),
        [group, name, ..] if *group == "renewal" => format!("renewal.{name}"),
        [name, ..] => (*name).to_owned(),
        [] => return None,
    };

    sheet
        .columns
        .iter()
        .find(|column| column.field.as_deref() == Some(named.as_str()))
        .map(|column| column.header.clone())
}

type Saving<'a> = Pin<Box<dyn Future<Output = laravel::Result<()>> + Send + 'a>>;

/// Validates a form as its route does, and saves it with the handler of its kind. Each kind saves in a
/// function of its own, because a debug build's stack would otherwise hold the futures of every kind at once,
/// and a save that runs inside an import would no longer fit into a thread's 2 MiB.
fn save_with_form<'a>(
    session: &'a Session,
    entity_type: EntityType,
    form: &'a Map<String, Value>,
    item: Option<EntityKey>,
) -> Saving<'a> {
    macro_rules! save {
        ($($kind:ident: $module:ident),* $(,)?) => {
            match entity_type {
                $(EntityType::$kind => {
                    fn saving<'a>(session: &'a Session, form: &'a Map<String, Value>, item: Option<EntityKey>) -> Saving<'a> {
                        Box::pin(async move {
                            let input = validated(session, form, item).await?;
                            let saved = match item {
                                Some(item) => {
                                    let model = $kind::find(item.id).await?.ok_or_else(|| laravel::abort(404))?;
                                    Box::pin(handlers::$module::update(model, Valid(input))).await
                                }
                                None => Box::pin(handlers::$module::store(Valid(input))).await,
                            };

                            saved.map(drop)
                        })
                    }

                    saving(session, form, item)
                })*
            }
        };
    }

    save! {
        Domain: domains,
        Subdomain: subdomains,
        DnsRecord: dns_records,
        Ip: ips,
        Network: networks,
        Hop: hops,
        HopListener: hop_listeners,
        HopRule: hop_rules,
        Certificate: certificates,
        ComputeNode: compute_nodes,
        App: apps,
        Deployment: deployments,
        Workload: workloads,
        DataStore: data_stores,
        DataResource: data_resources,
        ExternalService: external_services,
        Policy: policies,
        Provider: providers,
        Subscription: subscriptions,
        Client: clients,
        Project: projects,
        Environment: environments,
        Team: teams,
        Person: people,
    }
}

/// The input of a form, read and checked as a request to its route would be: in this session, and with
/// the item that it edits for the rules that ask.
async fn validated<T>(session: &Session, form: &Map<String, Value>, item: Option<EntityKey>) -> laravel::Result<T>
where
    T: serde::de::DeserializeOwned + ValidatesRequest + Send,
{
    let mut built = laravel::axum::http::Request::builder()
        .method(Method::POST)
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(Value::Object(form.clone()).to_string()))?;
    built.extensions_mut().insert(session.clone());
    if let Some(item) = item {
        built.extensions_mut().insert(Editing(item));
    }
    let mut row = Request::from_http(built);
    row.load_input().await?;

    Ok(row.validate::<T>().await?)
}
