pub mod restoration;

use laravel::db::{self, Builder, Condition};
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::{self, Date};
use serde::Serialize;
use serde_json::json;

use crate::graph::Graph;
use crate::models::{Change, ChangeAction, Clearance, EntityType, Role, SubjectType, User};

const PER_PAGE: u64 = 50;
/// No change is older or newer than these days, and not every database compares with days far beyond them.
const FIRST_DAY: Date = civil::date(2000, 1, 1);
const LAST_DAY: Date = civil::date(2999, 12, 31);

/// Which part of the history to show. The dates are days in the reader's time zone.
#[laravel::query]
#[derive(Serialize)]
pub struct ChangeFilters {
    /// A kind of entity, or of something outside the inventory, such as `domain` or `storage`.
    #[validate(max_length(50))]
    kind: Option<String>,
    /// One of them, such as `domain:3`.
    #[validate(max_length(80))]
    item: Option<String>,
    action: Option<ChangeAction>,
    #[validate(max_length(255))]
    by: Option<String>,
    /// Only what one import saved.
    #[validate(max_length(255))]
    imported_from: Option<String>,
    /// Only what nobody in particular did, such as a sync.
    #[default]
    system: bool,
    from: Option<Date>,
    to: Option<Date>,
    #[validate(timezone)]
    tz: Option<String>,
}

enum Kind {
    Entity(EntityType),
    Outside(SubjectType),
}

pub async fn index(
    Authenticated(user): Authenticated<User>,
    Query(filters): Query<ChangeFilters>,
) -> laravel::Result<Page> {
    let may_edit = user.role != Role::Viewer;
    let access = Clearance::current()?;
    let graph = Graph::visible().await?;
    let seen = graph.history(&access).await?;
    let changes = history(&filters, seen.rows())?
        .paginate(PER_PAGE)
        .await?
        .map(|change| {
            graph.told(
                if may_edit { change.opened_for_editors() } else { change },
                seen.names(),
                &access,
            )
        })
        .with_query_string();
    let restorable: Vec<_> = changes
        .items()
        .iter()
        .filter(|change| change.is_restorable())
        .filter(|change| {
            change
                .entity()
                .is_none_or(|key| graph.is_gone(key) || graph.may_change(key))
        })
        .map(|change| change.id)
        .collect();
    let people: Vec<String> = db::table("change_history")
        .select(["changed_by"])
        .filter(db::col("changed_by").ne(""))
        .filter(seen.rows())
        .distinct()
        .order_by("changed_by")
        .pluck("changed_by")
        .await?;

    Ok(inertia::render(
        "Changes/Index",
        props! { changes, restorable, filters, people, "directory" => graph.directory(), "kinds" => &graph.kinds },
    ))
}

/// The changes that the filters let through, newest first, of those that the reader sees. The page
/// reads only through this, so that whatever limits who sees which change goes in one place.
pub fn history(filters: &ChangeFilters, seen: Option<Condition>) -> laravel::Result<Builder<Change>> {
    let by = match (filters.system, filters.by.as_deref()) {
        (true, _) => Some(""),
        // PostgreSQL refuses a NUL in a text, and no name has one.
        (false, by) => by.filter(|by| !by.contains('\0')),
    };
    let imported_from = filters.imported_from.as_deref().filter(|import| !import.contains('\0'));
    let (start, end) = filters.period()?;

    Ok(Change::query()
        .filter(seen)
        .filter(filters.kind.as_deref().and_then(Kind::parse).map(Kind::condition))
        .filter(filters.item.as_deref().and_then(item))
        .filter(Change::action.eq_if_some(filters.action))
        .filter(Change::changed_by.eq_if_some(by))
        .filter(Change::imported_from.eq_if_some(imported_from))
        .filter(start.map(|start| Change::changed_at.ge(start)))
        .filter(end.map(|end| Change::changed_at.lt(end)))
        .order_by(Change::id.desc()))
}

impl ChangeFilters {
    /// When the first day starts and the day after the last one begins.
    fn period(&self) -> laravel::Result<(Option<Timestamp>, Option<Timestamp>)> {
        let tz = self.tz.as_deref().unwrap_or("UTC");
        let start = |date: Date| -> laravel::Result<Timestamp> {
            Ok(date.clamp(FIRST_DAY, LAST_DAY).at(0, 0, 0, 0).in_tz(tz)?.timestamp())
        };
        let end = |date: Date| -> laravel::Result<Timestamp> { start(date.clamp(FIRST_DAY, LAST_DAY).tomorrow()?) };

        Ok((self.from.map(start).transpose()?, self.to.map(end).transpose()?))
    }
}

impl Kind {
    fn parse(name: &str) -> Option<Self> {
        if let Some(entity_type) = EntityType::all().find(|entity_type| entity_type.name() == name) {
            return Some(Self::Entity(entity_type));
        }

        serde_json::from_value(json!(name)).ok().map(Self::Outside)
    }

    fn condition(self) -> Condition {
        match self {
            Self::Entity(entity_type) => Change::entity_type.eq(entity_type),
            Self::Outside(subject_type) => Change::subject_type.eq(subject_type),
        }
    }
}

/// One item, written like `domain:3`.
fn item(key: &str) -> Option<Condition> {
    let (kind, id) = key.split_once(':')?;
    // Ids start at 1, and one that the database can't hold belongs to no row either...
    let id = id
        .parse::<i64>()
        .ok()
        .and_then(|id| u64::try_from(id).ok())
        .unwrap_or(0);

    Some(match Kind::parse(kind)? {
        Kind::Entity(entity_type) => Change::entity_type.eq(entity_type) & Change::entity_id.eq(id),
        Kind::Outside(subject_type) => Change::subject_type.eq(subject_type) & Change::subject_id.eq(id),
    })
}
