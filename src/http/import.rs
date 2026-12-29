//! Checking and saving the rows of a file through the form of their kind, so that a row keeps every rule and
//! derived value that the form keeps. A row is checked by saving it in a transaction of its own that is taken
//! back, and saved in one of its own that stays, so that no row holds the database longer than it needs, and
//! what is saved stays saved.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use laravel::axum::body::Body;
use laravel::db;
use laravel::http::Method;
use laravel::http::header::CONTENT_TYPE;
use laravel::prelude::*;
use laravel::session::Session;
use laravel::validation::{InvalidInput, ValidatesRequest, invalid};
use laravel::{inertia, lang, task};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::graph::{
    Cell, Column, Coming, Found, Graph, LINK_EXTRA, Names, PLACES, cell_text, fill, key_of, labels_in, name_columns,
    name_mark, value_in,
};
use crate::http::handlers;
use crate::http::inventory::Editing;
use crate::http::middleware::{check_input, ensure_changeable, refuse_secrets};
use crate::models::{
    App, CellChange, Certificate, Clearance, Client, ComputeNode, DataResource, DataStore, Deployment, DnsRecord,
    Domain, EntityKey, EntityType, Environment, ExternalService, Hop, HopListener, HopRule, ImportDraft, Ip, Network,
    Outcome, Person, Policy, Project, Provider, Reason, RowResult, Sheet, SheetRow, Subdomain, Subscription, Team,
    Workload,
};
use crate::support::csv;

/// How long one request checks or saves rows before it tells what is left.
pub const WORK_PER_REQUEST: Duration = Duration::from_secs(8);

/// The most characters that a form takes in one field, which keeps a row within what a request may send.
const LONGEST_CELL: usize = 5_000;

/// Checks the rows that aren't checked yet, in the order of the file, until the time is up. Tells the lines
/// that it checked.
pub async fn check(session: &Session, sheet: &mut Sheet, until: Instant) -> laravel::Result<Vec<usize>> {
    let access = Clearance::current()?;
    let view = View::load(sheet.kind, &access).await?;
    let file = File::read(&view, sheet);
    let mut checked = Vec::new();

    for index in 0..sheet.rows.len() {
        if sheet.rows[index].result.is_some() {
            continue;
        }
        if Instant::now() >= until && !checked.is_empty() {
            break;
        }
        let started = Instant::now();
        let result = Box::pin(file.check(session, &view, &access, sheet, index)).await?;
        sheet.rows[index].result = Some(result);
        checked.push(sheet.rows[index].line);
        rest_after(started).await;
    }
    inertia::flash("toast", Value::Null)?;

    Ok(checked)
}

/// Saves the chosen rows that are still due, in the order of the file and then once more those that wait
/// for an item that a later row adds, until the time is up. Tells the lines that it saved or refused.
pub async fn save(
    session: &Session,
    draft: &ImportDraft,
    sheet: &mut Sheet,
    until: Instant,
) -> laravel::Result<Vec<usize>> {
    let access = Clearance::current()?;
    let mut view = View::load(sheet.kind, &access).await?;
    let mut pending = Pending::read(&view, sheet);
    let mut done = Vec::new();

    'passes: loop {
        let due: Vec<usize> = (0..sheet.rows.len())
            .filter(|index| sheet.is_due(&sheet.rows[*index]))
            .collect();
        if due.is_empty() {
            break;
        }
        let mut waiting = Vec::new();
        for &index in &due {
            if Instant::now() >= until && !done.is_empty() {
                break 'passes;
            }
            let started = Instant::now();
            match Box::pin(save_row(session, draft, &mut view, &access, &mut pending, sheet, index)).await? {
                Some(result) => {
                    pending.remove(sheet.rows[index].line);
                    sheet.rows[index].result = Some(result);
                    done.push(sheet.rows[index].line);
                }
                None => waiting.push(index),
            }
            rest_after(started).await;
        }
        if waiting.len() == due.len() {
            for index in waiting {
                let row = &sheet.rows[index];
                let names = pending.names(&view, row);
                let read = read_row(&view, names, sheet, row, About::Found(&BTreeSet::new()));
                let result = sheet.rows[index].result.take().map(|previous| RowResult {
                    outcome: Outcome::Refused { reasons: read.reasons },
                    adds: Vec::new(),
                    ..previous
                });
                sheet.rows[index].result = result;
                done.push(sheet.rows[index].line);
            }
            break;
        }
    }
    inertia::flash("toast", Value::Null)?;

    Ok(done)
}

/// Waits as long as a row took, so that an import works at most half of the time. SQLite gives its write
/// lock to whoever asks while it is free, and a waiting save or login asks again only after a pause, so
/// without the rest the next row would take the lock from them every time. On a busy server the rest also
/// leaves the processor to other people's requests, one of which may hold the lock.
async fn rest_after(started: Instant) {
    task::sleep(started.elapsed()).await;
}

/// Saves one row, unless it waits for an item that a later row adds. The note that the row is saved comes
/// first in its transaction, so that a request that dies after the row still leaves it saved once, and a
/// second request at work on the draft waits for the first and then skips the row.
async fn save_row(
    session: &Session,
    draft: &ImportDraft,
    view: &mut View,
    access: &Clearance,
    pending: &mut Pending,
    sheet: &Sheet,
    index: usize,
) -> laravel::Result<Option<RowResult>> {
    let row = &sheet.rows[index];
    let Some(previous) = row.result.clone() else {
        return Ok(None);
    };
    let about = match previous.outcome {
        Outcome::New | Outcome::After { is_new: true, .. } => About::New,
        _ => About::Found(&BTreeSet::new()),
    };
    let names = pending.names(view, row);
    let read = read_row(view, names, sheet, row, about);
    let result = |outcome: Outcome| RowResult {
        outcome,
        ..previous.clone()
    };

    if read.is_waiting {
        return Ok(None);
    }
    if !read.reasons.is_empty() {
        return Ok(Some(result(Outcome::Refused { reasons: read.reasons })));
    }
    if let Some(column) = moved_link(sheet, &previous, &read) {
        let message =
            lang::get!("What this name points at was changed after the file was checked. Check the file again.");
        return Ok(Some(result(refused(column, message))));
    }
    if read.item.is_some_and(|item| view.graph.form_of(item) == read.form) {
        return Ok(Some(result(Outcome::Same)));
    }
    if fingerprint(&view.graph, read.item) != previous.seen {
        let message = lang::get!("This item was changed after the file was checked. Check the file again.");
        return Ok(Some(result(refused(None, message))));
    }

    let mut form = read.form.clone();
    let mut is_saved_before = false;
    let saved = db::transaction(async |_| {
        if !draft.note_saved(row.line).await? {
            is_saved_before = true;
            return Ok(());
        }
        let (local, read) = with_adds(session, access, sheet, row, read.clone(), about).await?;
        form = read.form.clone();
        guard(local.as_ref().unwrap_or(&*view), access, &read)?;

        save_with_form(session, sheet.kind, &read.form, read.item, Act::Save).await
    })
    .await;

    match saved {
        Ok(()) => {
            if !is_saved_before {
                view.refresh(sheet.kind, access).await?;
                pending.names = None;
            }
            Ok(Some(result(Outcome::Saved)))
        }
        Err(error) if error.status().is_client_error() => Ok(Some(result(Outcome::Refused {
            reasons: reasons_of(&error, sheet, &form),
        }))),
        Err(error) => Err(error),
    }
}

/// Adds the subdomains that a record needs, and reads the row again with them. Gives the inventory as it is
/// then, when it added any.
async fn with_adds(
    session: &Session,
    access: &Clearance,
    sheet: &Sheet,
    row: &SheetRow,
    read: Read,
    about: About<'_>,
) -> laravel::Result<(Option<View>, Read)> {
    if read.adds.is_empty() {
        return Ok((None, read));
    }
    for hostname in &read.adds {
        let mut form = EntityType::Subdomain.blank_form();
        form.insert("hostname".to_owned(), json!(hostname));
        save_with_form(session, EntityType::Subdomain, &form, None, Act::Save).await?;
    }
    let local = View::load(sheet.kind, access).await?;
    let read = read_row(&local, &local.names, sheet, row, about);
    if let Some(reason) = read.reasons.first() {
        invalid!("item" => reason.message.clone());
    }

    Ok((Some(local), read))
}

/// What only someone without limits may write: secrets nowhere, and items of other clients not at all.
fn guard(view: &View, access: &Clearance, read: &Read) -> laravel::Result<()> {
    refuse_secrets(&Value::Object(read.form.clone()))?;
    if let Some(limits) = &access.limits {
        let whole = &view.whole;
        let scope = whole.scope(limits);
        if let Some(item) = read.item {
            ensure_changeable(&scope, Some(item), "item")?;
        }
        check_input(
            &scope,
            read.item.and_then(|item| whole.row(item)),
            &Value::Object(read.form.clone()),
        )?;
    }

    Ok(())
}

/// Every row of a file read at once, which tells which rows are about one item, and which name what another
/// row adds.
struct File {
    reads: Vec<Read>,
    /// The first line that is about each item.
    first_about: HashMap<String, usize>,
    /// The line of the row that adds an item of the file's kind, by the label of that item in lowercase.
    adds: HashMap<String, usize>,
    /// The first line that adds each subdomain that records need, which the later ones find added.
    first_adding: HashMap<String, usize>,
}

impl File {
    fn read(view: &View, sheet: &Sheet) -> Self {
        let first = Self::read_with(view, &view.names, sheet);
        let coming = coming_of(view, sheet, sheet.rows.iter().zip(&first.reads));
        if coming.is_empty() {
            return first;
        }
        let names = view.names.with_coming(&view.graph, &coming);
        Self::read_with(view, &names, sheet)
    }

    fn read_with(view: &View, names: &Names, sheet: &Sheet) -> Self {
        let mut claimed = BTreeSet::new();
        let mut reads = Vec::new();
        let mut first_about = HashMap::new();
        let mut adds = HashMap::new();
        let mut first_adding = HashMap::new();

        for row in &sheet.rows {
            let read = read_row(view, names, sheet, row, About::Found(&claimed));
            let outcome = row.result.as_ref().map(|result| &result.outcome);
            let may_be_saved = (read.reasons.is_empty() || read.is_waiting)
                && !matches!(outcome, Some(Outcome::Refused { .. } | Outcome::Skipped { .. }));
            if !matches!(outcome, Some(Outcome::Skipped { .. })) {
                claimed.extend(read.item);
            }
            if may_be_saved && let Some(about) = &read.about {
                first_about.entry(about.clone()).or_insert(row.line);
            }
            if may_be_saved {
                for hostname in &read.adds {
                    first_adding.entry(hostname.clone()).or_insert(row.line);
                }
            }
            if may_be_saved
                && read.item.is_none()
                && let Some(label) = view.graph.label_of_form(sheet.kind, &read.form)
            {
                adds.entry(label.to_lowercase()).or_insert(row.line);
            }
            reads.push(read);
        }

        Self {
            reads,
            first_about,
            adds,
            first_adding,
        }
    }

    /// What saving a row would do, found out by saving it and taking that back.
    async fn check(
        &self,
        session: &Session,
        view: &View,
        access: &Clearance,
        sheet: &Sheet,
        index: usize,
    ) -> laravel::Result<RowResult> {
        let row = &sheet.rows[index];
        let read = &self.reads[index];
        let result = |outcome: Outcome| RowResult {
            adds: if matches!(outcome, Outcome::Refused { .. }) {
                Vec::new()
            } else {
                let is_first = |hostname: &&String| self.first_adding.get(*hostname) == Some(&row.line);
                read.adds.iter().filter(is_first).cloned().collect()
            },
            outcome,
            seen: fingerprint(&view.graph, read.item),
            links: read.links.clone(),
            warnings: warnings(view, sheet, row),
        };

        let is_repeated = read
            .about
            .as_ref()
            .is_some_and(|about| self.first_about.get(about).is_some_and(|line| *line != row.line));
        if is_repeated {
            let message = lang::get!("This item is on another row of the file already.");
            return Ok(result(refused(None, message)));
        }
        if read.is_waiting {
            let lines: Option<Vec<usize>> = read
                .missing
                .iter()
                .map(|name| {
                    labels_in(name)
                        .iter()
                        .find_map(|label| self.adds.get(label))
                        .copied()
                        .filter(|line| *line != row.line)
                })
                .collect();
            if let Some(line) = lines.and_then(|lines| lines.into_iter().max()) {
                return Ok(result(Outcome::After {
                    line,
                    is_new: read.item.is_none(),
                }));
            }
        }
        if !read.reasons.is_empty() {
            let mut reasons = read.reasons.clone();
            let validated = save_with_form(session, sheet.kind, &read.form, read.item, Act::Validate).await;
            if let Err(error) = validated
                && error.downcast_ref::<InvalidInput>().is_some()
            {
                let named: BTreeSet<Option<String>> = reasons.iter().map(|reason| reason.column.clone()).collect();
                let more = reasons_of(&error, sheet, &read.form);
                reasons.extend(more.into_iter().filter(|reason| !named.contains(&reason.column)));
            }
            return Ok(result(Outcome::Refused { reasons }));
        }
        if read.item.is_some_and(|item| view.graph.form_of(item) == read.form) {
            return Ok(result(Outcome::Same));
        }

        Ok(result(try_row(session, view, access, sheet, row, read).await?))
    }
}

/// Saves a row in a transaction that is then taken back, and tells what the save did.
async fn try_row(
    session: &Session,
    view: &View,
    access: &Clearance,
    sheet: &Sheet,
    row: &SheetRow,
    read: &Read,
) -> laravel::Result<Outcome> {
    let mut outcome = None;
    let mut form = read.form.clone();
    let tried = db::transaction(async |_| {
        let (local, read) = with_adds(
            session,
            access,
            sheet,
            row,
            read.clone(),
            About::Found(&BTreeSet::new()),
        )
        .await?;
        let before = local.as_ref().unwrap_or(view);
        form = read.form.clone();
        guard(before, access, &read)?;
        save_with_form(session, sheet.kind, &read.form, read.item, Act::Save).await?;

        outcome = Some(match read.item {
            None => Outcome::New,
            Some(item) => {
                let after = View::load(sheet.kind, access).await?;
                match changes(before, &after, sheet, item) {
                    changes if changes.is_empty() => Outcome::Same,
                    changes => Outcome::Changes { changes },
                }
            }
        });

        Err(laravel::abort(409))
    })
    .await;

    match (outcome, tried) {
        (Some(outcome), _) => Ok(outcome),
        (None, Err(error)) if error.status().is_client_error() => Ok(Outcome::Refused {
            reasons: reasons_of(&error, sheet, &form),
        }),
        (None, Err(error)) => Err(error),
        (None, Ok(())) => Err(laravel::abort(500)),
    }
}

/// The inventory as the person of the import sees it, whole and in part, with the names they may point at,
/// and the items of the file's kind by what tells them apart.
struct View {
    whole: Arc<Graph>,
    graph: Graph,
    names: Names,
    alike: HashMap<String, Vec<EntityKey>>,
}

impl View {
    async fn load(kind: EntityType, access: &Clearance) -> laravel::Result<Self> {
        let whole = Arc::new(Graph::load().await?);
        let graph = Graph::seen_by(Arc::clone(&whole), access);
        let names = graph.names();
        let alike = Self::identities(&graph, kind);
        Ok(Self {
            whole,
            graph,
            names,
            alike,
        })
    }

    async fn refresh(&mut self, kind: EntityType, access: &Clearance) -> laravel::Result<()> {
        let whole = Arc::new(Graph::load().await?);
        let graph = Graph::seen_by(Arc::clone(&whole), access);
        self.names.refresh(&graph);
        self.alike = Self::identities(&graph, kind);
        self.whole = whole;
        self.graph = graph;
        Ok(())
    }

    fn identities(graph: &Graph, kind: EntityType) -> HashMap<String, Vec<EntityKey>> {
        let mut alike: HashMap<String, Vec<EntityKey>> = HashMap::new();
        for key in graph.keys().filter(|key| key.entity_type == kind) {
            let values = kind.identity().iter().map(|field| graph.current_value(key, field));
            if let Some(identity) = identity_key(values) {
                alike.entry(identity).or_default().push(key);
            }
        }

        alike
    }
}

/// A row read into the form of its kind.
#[derive(Clone)]
struct Read {
    /// The item that the row is about, when one exists already.
    item: Option<EntityKey>,
    form: Map<String, Value>,
    reasons: Vec<Reason>,
    /// Whether every reason is a name of the file's kind that names nothing yet.
    is_waiting: bool,
    missing: Vec<String>,
    /// The hostnames of the subdomains that a record needs and that don't exist yet.
    adds: Vec<String>,
    /// What tells whether two rows are about one item: the item, or for a new one all that the row says.
    about: Option<String>,
    /// The items that each column of a link points at, by its field.
    links: BTreeMap<String, Value>,
}

/// Which item a row may be about.
#[derive(Clone, Copy)]
enum About<'a> {
    /// One that exists, preferring among those that equal the row the ones that no other row is about.
    Found(&'a BTreeSet<EntityKey>),
    /// A new one, because the check found the row new: saving it adds an item, as an empty form does, also
    /// when an earlier row of the file added one like it.
    New,
}

struct Pending {
    by_label: HashMap<String, Vec<Coming>>,
    by_line: HashMap<usize, String>,
    link_columns: Vec<usize>,
    names: Option<Names>,
}

impl Pending {
    fn read(view: &View, sheet: &Sheet) -> Self {
        let rows = sheet.rows.iter().filter(|row| {
            sheet.is_due(row)
                && row
                    .result
                    .as_ref()
                    .is_some_and(|result| matches!(result.outcome, Outcome::New | Outcome::After { is_new: true, .. }))
        });
        let reads: Vec<_> = rows
            .map(|row| (row, read_row(view, &view.names, sheet, row, About::New)))
            .collect();
        let mut by_label: HashMap<String, Vec<Coming>> = HashMap::new();
        let mut by_line = HashMap::new();
        for pending in coming_of(view, sheet, reads.iter().map(|(row, read)| (*row, read))) {
            let label = pending.label.to_lowercase();
            by_line.insert(pending.line, label.clone());
            by_label.entry(label).or_default().push(pending);
        }

        let columns = sheet.kind.form_columns();
        let link_columns = sheet
            .columns
            .iter()
            .enumerate()
            .filter_map(|(index, given)| {
                let column = columns
                    .iter()
                    .find(|column| Some(column.field) == given.field.as_deref())?;
                match column.cell {
                    Cell::Item(kind) if kind == sheet.kind => Some(index),
                    Cell::Items(kinds) if kinds.contains(&sheet.kind) => Some(index),
                    _ => None,
                }
            })
            .collect();

        Self {
            by_label,
            by_line,
            link_columns,
            names: None,
        }
    }

    fn names<'a>(&'a mut self, view: &'a View, row: &SheetRow) -> &'a Names {
        if self.by_label.is_empty() {
            return &view.names;
        }
        let mentions_pending = self
            .link_columns
            .iter()
            .filter_map(|&index| row.cells.get(index))
            .flat_map(|cell| list_readings(cell).into_iter().flatten())
            .any(|part| {
                let literal = std::iter::once(part);
                let stripped = part.split_once(LINK_EXTRA).map(|(name, _)| name);
                literal
                    .chain(stripped)
                    .flat_map(labels_in)
                    .any(|label| self.by_label.contains_key(&label))
            });
        if !mentions_pending {
            return &view.names;
        }
        self.names.get_or_insert_with(|| {
            let coming: Vec<_> = self.by_label.values().flatten().cloned().collect();
            view.names.with_coming(&view.graph, &coming)
        })
    }

    fn remove(&mut self, line: usize) {
        if let Some(label) = self.by_line.remove(&line)
            && let Some(group) = self.by_label.get_mut(&label)
        {
            group.retain(|pending| pending.line != line);
            if group.is_empty() {
                self.by_label.remove(&label);
            }
            self.names = None;
        }
    }
}

fn coming_of<'a>(view: &View, sheet: &Sheet, rows: impl Iterator<Item = (&'a SheetRow, &'a Read)>) -> Vec<Coming> {
    let columns = name_columns(sheet.kind);
    let mut coming = Vec::new();
    for (row, read) in rows {
        if sheet.left_out.contains(&row.line) {
            continue;
        }
        let outcome = row.result.as_ref().map(|result| &result.outcome);
        let adds = read.item.is_none()
            && (read.reasons.is_empty() || read.is_waiting)
            && !matches!(
                outcome,
                Some(Outcome::Refused { .. } | Outcome::Skipped { .. } | Outcome::Same | Outcome::Saved)
            );
        if !adds {
            continue;
        }
        let Some(label) = view.graph.label_of_form(sheet.kind, &read.form).or_else(|| {
            sheet.kind.identity().iter().find_map(|field| {
                sheet.columns.iter().zip(&row.cells).find_map(|(column, cell)| {
                    (column.field.as_deref() == Some(*field) && !cell.trim().is_empty()).then(|| cell.trim().to_owned())
                })
            })
        }) else {
            continue;
        };
        coming.push(Coming {
            line: row.line,
            kind: sheet.kind,
            label,
            marks: coming_marks(&columns, sheet, row),
        });
    }
    coming
}

fn coming_marks(columns: &[Column], sheet: &Sheet, row: &SheetRow) -> Vec<String> {
    columns
        .iter()
        .map(|column| {
            let cell = sheet
                .columns
                .iter()
                .zip(&row.cells)
                .find(|(sheet_column, _)| sheet_column.field.as_deref() == Some(column.field))
                .map(|(_, cell)| cell.trim())
                .unwrap_or("");
            name_mark(column, cell).unwrap_or_default()
        })
        .collect()
}

fn read_row(view: &View, names: &Names, sheet: &Sheet, row: &SheetRow, about: About<'_>) -> Read {
    let graph = &view.graph;
    let columns = sheet.kind.form_columns();
    let mut cells: Vec<(&Column, &str, Value)> = Vec::new();
    let mut reasons = Vec::new();
    let mut missing = Vec::new();
    let mut is_waiting = true;
    let mut adds = Vec::new();
    let mut links = BTreeMap::new();
    let mut numbered = Vec::new();

    for (sheet_column, cell) in sheet.columns.iter().zip(&row.cells) {
        let field = sheet_column.field.as_deref();
        let Some(column) = columns.iter().find(|column| Some(column.field) == field) else {
            continue;
        };
        let cell = cell.trim();
        let reason = |message: String| Reason {
            column: Some(sheet_column.header.clone()),
            message,
        };
        if cell.chars().count() > LONGEST_CELL {
            is_waiting = false;
            reasons.push(reason(lang::get!(
                "At most :max characters fit into this column.",
                max = csv::thousands(LONGEST_CELL)
            )));
            continue;
        }
        match value_of(graph, names, column, cell) {
            Ok((value, is_numbered)) => {
                if matches!(column.cell, Cell::Item(_) | Cell::Items(_)) {
                    links.insert(column.field.to_owned(), value.clone());
                }
                if is_numbered {
                    numbered.push((column, sheet_column.header.clone(), cell));
                }
                cells.push((column, cell, value));
            }
            Err(Unread::Missing { .. }) if sheet.kind == EntityType::DnsRecord && column.field == "subdomain_id" => {
                adds.push(cell.to_lowercase());
            }
            Err(Unread::Missing {
                message,
                names,
                kinds,
                resolved,
                ..
            }) => {
                is_waiting &= kinds.contains(&sheet.kind);
                missing.extend(names);
                if !resolved.is_empty() {
                    links.insert(column.field.to_owned(), json!({ "resolved": resolved }));
                }
                reasons.push(reason(message));
            }
            Err(Unread::Wrong(message)) => {
                is_waiting = false;
                reasons.push(reason(message));
            }
        }
    }

    let identity = identity_of(sheet.kind, &cells, &adds);
    let places: Vec<&(&Column, &str, Value)> = cells
        .iter()
        .filter(|(column, ..)| {
            PLACES.contains(&column.field)
                && !sheet.kind.identity().contains(&column.field)
                && !sheet.kind.is_one_of_a_name()
        })
        .collect();
    let (candidates, claimed) = match (about, &identity, adds.is_empty()) {
        (About::Found(claimed), Some(identity), true) => {
            (view.alike.get(identity).cloned().unwrap_or_default(), claimed)
        }
        (About::Found(claimed), ..) => (Vec::new(), claimed),
        (About::New, ..) => (Vec::new(), &BTreeSet::new()),
    };
    let candidates: Vec<EntityKey> = candidates
        .into_iter()
        .filter(|key| {
            let form = graph.form_of(*key);
            places
                .iter()
                .all(|(column, _, value)| linked(column, &value_in(&form, column)) == linked(column, value))
        })
        .collect();
    let item = match candidates.as_slice() {
        [] => None,
        [key] => Some(*key),
        several => {
            let equal: Vec<EntityKey> = several
                .iter()
                .copied()
                .filter(|key| form_for(graph, names, sheet.kind, &cells, Some(*key)) == graph.form_of(*key))
                .collect();
            let unclaimed = equal.iter().find(|key| !claimed.contains(key));
            match unclaimed.or(equal.first()) {
                Some(key) => Some(*key),
                None => {
                    is_waiting = false;
                    let written: Vec<String> = several.iter().map(|key| names.of(graph, *key)).collect();
                    reasons.push(Reason {
                        column: None,
                        message: lang::get!(
                            "Several items fit this row: :items. Fill in the column that tells them apart, or give them names of their own first.",
                            items = written.join("; ")
                        ),
                    });
                    None
                }
            }
        }
    };

    if !numbered.is_empty() {
        let unchanged = item.is_some_and(|item| {
            let form = graph.form_of(item);
            cells
                .iter()
                .all(|(column, cell, _)| cell_text(column, &graph.cell(names, column, &form)).trim() == *cell)
        });
        if !unchanged {
            is_waiting = false;
            for (_, header, cell) in &numbered {
                reasons.push(Reason {
                    column: Some(header.clone()),
                    message: numbered_refusal(cell),
                });
            }
        }
    }

    let form = form_for(graph, names, sheet.kind, &cells, item);
    let about = match item {
        Some(item) => Some(item.to_string()),
        None if reasons.iter().all(|reason| reason.column.is_some()) => {
            identity.map(|identity| format!("{identity}|{}", Value::Object(form.clone())))
        }
        None => None,
    };

    Read {
        item,
        form,
        is_waiting: is_waiting && !reasons.is_empty(),
        reasons,
        missing,
        adds,
        about,
        links,
    }
}

/// The form of a row: what the item has now, or what a new one begins with, and every cell that says
/// something else.
fn form_for(
    graph: &Graph,
    names: &Names,
    kind: EntityType,
    cells: &[(&Column, &str, Value)],
    item: Option<EntityKey>,
) -> Map<String, Value> {
    let current = item.map(|item| graph.form_of(item));
    let mut form = current.clone().unwrap_or_else(|| kind.blank_form());

    for (column, cell, value) in cells {
        let is_unchanged = current
            .as_ref()
            .is_some_and(|current| cell_text(column, &graph.cell(names, column, current)).trim() == *cell);
        let is_blank_on_new = item.is_none() && cell.is_empty();
        if !is_unchanged && !is_blank_on_new {
            fill(&mut form, column, value.clone());
        }
    }

    form
}

/// What tells the items of a kind apart, as a key: the fields of its identity, with letters in lowercase.
/// `None` when the row gives none of them.
fn identity_of(kind: EntityType, cells: &[(&Column, &str, Value)], adds: &[String]) -> Option<String> {
    let values = kind.identity().iter().map(|field| {
        if *field == "subdomain_id"
            && let Some(hostname) = adds.first()
        {
            return json!({ "new": hostname });
        }
        let given = cells.iter().find(|(column, ..)| column.field == *field);
        match given {
            Some((column, _, value)) => match column.cell {
                Cell::Item(entity_type) => json!(value.as_u64().map(|id| entity_type.key(id))),
                _ => value.clone(),
            },
            None => Value::Null,
        }
    });

    identity_key(values)
}

fn identity_key(values: impl Iterator<Item = Value>) -> Option<String> {
    let values: Vec<Value> = values
        .map(|value| match value {
            Value::String(text) if text.is_empty() => Value::Null,
            Value::String(text) => Value::String(text.to_ascii_lowercase()),
            value => value,
        })
        .collect();

    values
        .iter()
        .any(|value| !value.is_null())
        .then(|| json!(values).to_string())
}

/// The items that a field of a form points at.
fn linked(column: &Column, value: &Value) -> BTreeSet<EntityKey> {
    match column.cell {
        Cell::Item(entity_type) => value.as_u64().map(|id| entity_type.key(id)).into_iter().collect(),
        _ => value.as_array().into_iter().flatten().filter_map(key_of).collect(),
    }
}

/// Why a cell can't be read.
enum Unread {
    /// It names an item that doesn't exist, which a later row or another file may add.
    Missing {
        message: String,
        names: Vec<String>,
        kinds: Vec<EntityType>,
        resolved: Vec<Value>,
        coming: bool,
    },
    Wrong(String),
}

/// The value that the form sends for what a cell says, and whether it names an item by a number. What the
/// form's own rules have to judge, such as a number that isn't one, is sent as it's written, so that the form
/// says what is wrong with it.
fn value_of(graph: &Graph, names: &Names, column: &Column, cell: &str) -> Result<(Value, bool), Unread> {
    if cell.is_empty() {
        return Ok((
            match column.cell {
                Cell::Items(_) | Cell::Kinds(_) => json!([]),
                _ => Value::Null,
            },
            false,
        ));
    }

    let value = match column.cell {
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
        Cell::Item(entity_type) => {
            let (key, is_numbered) = named(graph, names, &[entity_type], cell)?;
            return Ok((json!(key.id), is_numbered));
        }
        Cell::Items(entity_types) => {
            return items_of(graph, names, entity_types, cell);
        }
    };

    Ok((value, false))
}

struct FittedList {
    values: Vec<Value>,
    numbered: bool,
    keys: BTreeSet<EntityKey>,
}

fn items_of(graph: &Graph, names: &Names, entity_types: &[EntityType], cell: &str) -> Result<(Value, bool), Unread> {
    let mut fitted: Vec<FittedList> = Vec::new();
    let mut failure = None;
    for parts in list_readings(cell) {
        match targets_of(graph, names, entity_types, &parts) {
            Ok(targets) => {
                let numbered = targets.iter().any(|(_, numbered)| *numbered);
                let keys = targets
                    .iter()
                    .filter_map(|(target, _)| {
                        Some(EntityKey {
                            entity_type: serde_json::from_value(target["entity_type"].clone()).ok()?,
                            id: target["id"].as_u64()?,
                        })
                    })
                    .collect();
                let values = targets.into_iter().map(|(target, _)| target).collect();
                fitted.push(FittedList { values, numbered, keys });
            }
            Err(error) => {
                let priority = match &error {
                    Unread::Missing { coming: true, .. } => 2,
                    Unread::Wrong(_) => 1,
                    Unread::Missing { .. } => 0,
                };
                let rank = (priority, parts.len());
                if failure.as_ref().is_none_or(|(best, _)| rank > *best) {
                    failure = Some((rank, error));
                }
            }
        }
    }

    if let Some((_, waiting @ Unread::Missing { coming: true, .. })) = failure {
        return Err(waiting);
    }
    let mut fitted = fitted.into_iter();
    let Some(first) = fitted.next() else {
        return Err(failure
            .map(|(_, error)| error)
            .unwrap_or_else(|| Unread::Wrong(lang::get!("This row can't be saved."))));
    };
    let mut different = fitted.filter(|fit| fit.keys != first.keys).peekable();
    if different.peek().is_none() {
        return Ok((json!(first.values), first.numbered));
    }
    let keys: BTreeSet<_> = first
        .keys
        .iter()
        .copied()
        .chain(different.flat_map(|fit| fit.keys))
        .collect();
    let written = keys
        .into_iter()
        .map(|key| names.of(graph, key))
        .collect::<Vec<_>>()
        .join("; ");
    Err(Unread::Wrong(lang::get!(
        "Several items are called :name. Write one of these instead: :names.",
        name = cell,
        names = written
    )))
}

fn targets_of(
    graph: &Graph,
    names: &Names,
    entity_types: &[EntityType],
    parts: &[&str],
) -> Result<Vec<(Value, bool)>, Unread> {
    let mut targets = Vec::new();
    let mut missing = Vec::new();
    let mut first_message = None;
    let mut all_coming = true;
    for text in parts {
        match target(graph, names, entity_types, text) {
            Ok(target) => targets.push(target),
            Err(Unread::Missing {
                message, names, coming, ..
            }) => {
                missing.extend(names);
                first_message.get_or_insert(message);
                all_coming &= coming;
            }
            Err(error @ Unread::Wrong(_)) => return Err(error),
        }
    }
    if let Some(message) = first_message {
        return Err(Unread::Missing {
            message,
            names: missing,
            kinds: entity_types.to_vec(),
            resolved: targets.into_iter().map(|(value, _)| value).collect(),
            coming: all_coming,
        });
    }
    Ok(targets)
}

fn list_readings(cell: &str) -> Vec<Vec<&str>> {
    if !cell.contains(['\n', ';']) {
        return vec![vec![cell.trim()]];
    }
    let split = |seps: &[char]| -> Vec<&str> {
        cell.split(seps)
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect()
    };
    let mut readings = Vec::new();
    for parts in [split(&['\n', ';']), split(&['\n']), split(&[';']), vec![cell.trim()]] {
        if !parts.is_empty() && !readings.contains(&parts) {
            readings.push(parts);
        }
    }
    readings
}

/// A link with what it carries besides its name, as the export writes it, and whether a number names it.
fn target(graph: &Graph, names: &Names, entity_types: &[EntityType], text: &str) -> Result<(Value, bool), Unread> {
    let literal = named(graph, names, entity_types, text);
    let Some((name, extra)) = text.split_once(LINK_EXTRA) else {
        return literal.map(|(key, numbered)| link_value(key, numbered, None));
    };
    let stripped = named(graph, names, entity_types, name.trim());
    let extra = match link_extra(extra.trim()) {
        Ok(extra) => extra,
        Err(error) => {
            return match (literal, stripped) {
                (Ok((key, numbered)), _) => Ok(link_value(key, numbered, None)),
                (Err(error @ Unread::Wrong(_)), _) | (_, Err(error @ Unread::Wrong(_))) => Err(error),
                (Err(missing), Err(Unread::Missing { .. })) => Err(missing),
                _ => Err(error),
            };
        }
    };

    match (literal, stripped) {
        (Ok((a, _)), Ok((b, _))) if a != b => {
            let written = [a, b].map(|key| names.of(graph, key)).join("; ");
            Err(Unread::Wrong(lang::get!(
                "Several items are called :name. Write one of these instead: :names.",
                name = text,
                names = written
            )))
        }
        (Err(error @ Unread::Wrong(_)), _) | (_, Err(error @ Unread::Wrong(_))) => Err(error),
        (Err(waiting @ Unread::Missing { coming: true, .. }), Ok(_))
        | (Ok(_), Err(waiting @ Unread::Missing { coming: true, .. })) => Err(waiting),
        (Ok((key, numbered)), _) => Ok(link_value(key, numbered, None)),
        (_, Ok((key, numbered))) => Ok(link_value(key, numbered, Some(extra))),
        (_, Err(error)) => Err(error),
    }
}

fn link_value(key: EntityKey, is_numbered: bool, extra: Option<(&str, Value)>) -> (Value, bool) {
    let mut target = json!({ "entity_type": key.entity_type, "id": key.id });
    if let Some((field, value)) = extra {
        target[field] = value;
    }
    (target, is_numbered)
}

fn link_extra(extra: &str) -> Result<(&'static str, Value), Unread> {
    if extra.eq_ignore_ascii_case(&lang::get!("needed")) {
        Ok(("strength", json!("hard")))
    } else if let Some(share) = extra.strip_suffix('%') {
        Ok(("share_pct", json!(amount(share))))
    } else if extra.starts_with("http://") || extra.starts_with("https://") {
        Ok(("dns_url", json!(extra)))
    } else {
        Err(Unread::Wrong(lang::get!(
            ":text isn't a share such as 50%, \"needed\", or a link.",
            text = extra
        )))
    }
}

/// The item of one of these kinds that someone may point at by this name, and whether only a number names it.
fn named(graph: &Graph, names: &Names, entity_types: &[EntityType], name: &str) -> Result<(EntityKey, bool), Unread> {
    if name.eq_ignore_ascii_case(&lang::get!("Another client's item")) {
        return Err(Unread::Wrong(lang::get!(
            "This row points at another client's item, so only someone who sees that client can import it."
        )));
    }
    let found = match names.find(graph, entity_types, name) {
        Found::Numbered(Some(key)) if Names::coming_line(key).is_none() => return Ok((key, true)),
        Found::Numbered(_) => return Err(Unread::Wrong(numbered_refusal(name))),
        Found::Items(found) => found,
    };

    match found.as_slice() {
        [key] if Names::coming_line(*key).is_none() => Ok((*key, false)),
        [] | [_] => Err(Unread::Missing {
            message: lang::get!(
                "No :kinds is called :name.",
                kinds = kinds_text(entity_types),
                name = name
            ),
            names: vec![name.to_owned()],
            kinds: entity_types.to_vec(),
            resolved: Vec::new(),
            coming: !found.is_empty(),
        }),
        several => {
            let written = several
                .iter()
                .map(|key| names.of(graph, *key))
                .collect::<Vec<_>>()
                .join("; ");
            Err(Unread::Wrong(if several.iter().any(|key| names.is_numbered(*key)) {
                lang::get!(
                    "Several items are called :name, and only the order in which they were added tells some of them apart: :names. Give one of them another name in Layer8 or in the file, then import again.",
                    name = name,
                    names = written
                )
            } else {
                lang::get!(
                    "Several items are called :name. Write one of these instead: :names.",
                    name = name,
                    names = written
                )
            }))
        }
    }
}

/// Why a name with a number can't be taken where it would change something: the number follows the order in
/// which the items were added, which a deletion or another installation changes.
fn numbered_refusal(name: &str) -> String {
    lang::get!(
        ":name tells items apart only by the order in which they were added, which a deletion or another installation changes. Give one of them another name in Layer8 or in the file, then import again.",
        name = name
    )
}

/// The column of a link that the check found and that now points elsewhere, because an item was renamed,
/// added or deleted since. `Some(None)` when the file has no column for it.
fn moved_link(sheet: &Sheet, previous: &RowResult, read: &Read) -> Option<Option<String>> {
    let (field, _) = previous.links.iter().find(|(field, value)| {
        let current = read.links.get(*field);
        if let Some(resolved) = value["resolved"].as_array() {
            return !current
                .and_then(Value::as_array)
                .is_some_and(|targets| resolved.iter().all(|target| targets.contains(target)));
        }
        current != Some(*value)
    })?;

    Some(
        sheet
            .columns
            .iter()
            .find(|column| column.field.as_deref() == Some(field.as_str()))
            .map(|column| column.header.clone()),
    )
}

/// The kinds that a column takes, as a sentence says them.
fn kinds_text(entity_types: &[EntityType]) -> String {
    let labels: Vec<String> = entity_types.iter().map(|entity_type| entity_type.label()).collect();

    match labels.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, others)) => lang::get!(":kinds or :kind", kinds = others.join(", "), kind = last),
        None => String::new(),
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

/// What a save of the row changed in the columns of the file.
fn changes(before: &View, after: &View, sheet: &Sheet, item: EntityKey) -> Vec<CellChange> {
    let was = before.graph.form_of(item);
    let now = after.graph.form_of(item);
    let columns = sheet.kind.form_columns();

    sheet
        .columns
        .iter()
        .filter_map(|sheet_column| {
            let column = columns
                .iter()
                .find(|column| Some(column.field) == sheet_column.field.as_deref())?;
            let from = cell_text(column, &before.graph.cell(&before.names, column, &was));
            let to = cell_text(column, &after.graph.cell(&after.names, column, &now));

            (from != to).then(|| CellChange {
                column: sheet_column.header.clone(),
                from,
                to,
            })
        })
        .collect()
}

/// What a row should know before it's saved: that a sync reads the zone of its record again. Nobody hears
/// of a zone whose domain they don't see, and only someone who sees every client hears which account.
fn warnings(view: &View, sheet: &Sheet, row: &SheetRow) -> Vec<String> {
    if sheet.kind != EntityType::DnsRecord {
        return Vec::new();
    }
    let hostname = sheet
        .columns
        .iter()
        .zip(&row.cells)
        .find(|(column, _)| column.field.as_deref() == Some("subdomain_id"))
        .map(|(_, cell)| cell.trim().to_lowercase());
    let Some(hostname) = hostname else {
        return Vec::new();
    };
    let Some(zone) = view.whole.dns_zone_of(&hostname) else {
        return Vec::new();
    };

    if view.graph.sees_everything() {
        let account = view.whole.dns_host_of(&hostname).map(|account| account.name.clone());
        vec![lang::get!(
            "A sync reads :zone from :account, and changes this record back to what it finds there.",
            zone = zone,
            account = account.unwrap_or_default()
        )]
    } else if view.names.find(&view.graph, &[EntityType::Domain], zone) != Found::Items(Vec::new()) {
        vec![lang::get!(
            "A sync reads the zone of this record, and changes it back to what it finds there."
        )]
    } else {
        Vec::new()
    }
}

/// What the item of a row is like now, which a save compares with what the check found.
fn fingerprint(graph: &Graph, item: Option<EntityKey>) -> String {
    let form = item.map(|item| graph.form_of(item));
    let digest = Sha256::digest(json!(form).to_string());

    digest.iter().take(12).map(|byte| format!("{byte:02x}")).collect()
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

/// What a form does with a row: only check it, or save it as well.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
    Validate,
    Save,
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
    act: Act,
) -> Saving<'a> {
    macro_rules! save {
        ($($kind:ident: $module:ident),* $(,)?) => {
            match entity_type {
                $(EntityType::$kind => {
                    fn saving<'a>(
                        session: &'a Session,
                        form: &'a Map<String, Value>,
                        item: Option<EntityKey>,
                        act: Act,
                    ) -> Saving<'a> {
                        Box::pin(async move {
                            let input = validated(session, form, item).await?;
                            if act == Act::Validate {
                                return Ok(());
                            }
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

                    saving(session, form, item, act)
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
