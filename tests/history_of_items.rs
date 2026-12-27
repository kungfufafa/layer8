//! Generated histories: domains of two clients, each with a subdomain, made, changed, moved, deleted alone
//! or several at once, brought back, and made again under the same name. After every step, what everyone
//! reads in the history is checked against whose history it is, worked out here from the steps alone.

use std::collections::{BTreeMap, BTreeSet};

use app::models::{Change, Client, Domain, EntityKey, EntityType, Project, Role, Subdomain, User};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use serde_json::Value;

/// How many histories the suite makes. `HISTORY_SEEDS` asks for more.
const SEEDS: u64 = 3;

/// How many steps a history takes.
const STEPS: usize = 20;

/// How many domains may exist at once, so that every step has something to act on without the pages
/// getting long.
const MOST_DOMAINS: usize = 4;

/// A client, with its project and the two people limited to it.
struct Side {
    project: Project,
    viewer: User,
    editor: User,
}

/// An item as the steps left it.
#[derive(Clone, Debug)]
struct Item {
    /// The client that has it, or `None` when none does and only admins see it.
    client: Option<usize>,
    name: String,
    /// The domain of a subdomain, while it has one.
    parent: Option<EntityKey>,
}

#[derive(Debug)]
struct Deletion {
    id: u64,
    taken: Vec<(EntityKey, Item)>,
    /// The subdomains that the deleted domains left behind, with their domain.
    detached: Vec<(EntityKey, EntityKey)>,
    is_undone: bool,
}

/// What a row of the history is about.
#[derive(Debug)]
enum About {
    Item(EntityKey),
    Items(Vec<EntityKey>),
    Nobody,
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Make,
    Change,
    Move,
    Delete,
    DeleteSubdomain,
    DeleteSeveral,
    Undo,
    MakeAgain,
}

const STEP_KINDS: [Step; 8] = [
    Step::Make,
    Step::Change,
    Step::Move,
    Step::Delete,
    Step::DeleteSubdomain,
    Step::DeleteSeveral,
    Step::Undo,
    Step::MakeAgain,
];

/// Everything that happened, as plain as the steps tell it.
#[derive(Default)]
struct Log {
    items: BTreeMap<EntityKey, Item>,
    deletions: Vec<Deletion>,
    rows: Vec<(u64, About)>,
    /// Every value written, with its item and the client that had the item then.
    values: Vec<(String, EntityKey, Option<usize>)>,
    names: Vec<String>,
}

impl Log {
    /// Whose the history of an item is: whoever has it, or once it is gone, whoever had it in the latest
    /// deletion of it that wasn't undone.
    fn whose(&self, key: EntityKey) -> Option<usize> {
        if let Some(item) = self.items.get(&key) {
            return item.client;
        }

        self.deletions
            .iter()
            .rev()
            .filter(|deletion| !deletion.is_undone)
            .find_map(|deletion| deletion.taken.iter().find(|(taken, _)| *taken == key))
            .and_then(|(_, item)| item.client)
    }

    /// The client whose the history of all these items is, if it is one client's.
    fn whose_all(&self, keys: &[EntityKey]) -> Option<usize> {
        let clients: BTreeSet<Option<usize>> = keys.iter().map(|key| self.whose(*key)).collect();

        match clients.into_iter().collect::<Vec<_>>()[..] {
            [client] => client,
            _ => None,
        }
    }

    fn reads(&self, client: usize, about: &About) -> bool {
        match about {
            About::Item(key) => self.whose(*key) == Some(client),
            About::Items(keys) => self.whose_all(keys) == Some(client),
            About::Nobody => false,
        }
    }

    fn of_kind(&self, entity_type: EntityType) -> Vec<EntityKey> {
        self.items
            .keys()
            .filter(|key| key.entity_type == entity_type)
            .copied()
            .collect()
    }

    fn has_name(&self, name: &str) -> bool {
        self.items.values().any(|item| item.name == name)
    }

    fn names_gone(&self) -> Vec<String> {
        self.names.iter().filter(|name| !self.has_name(name)).cloned().collect()
    }

    /// Takes these items away. A domain leaves its subdomains behind, without a domain or a client.
    fn take(&mut self, id: u64, keys: &[EntityKey]) {
        let taken = keys
            .iter()
            .map(|key| (*key, self.items.remove(key).expect("the item exists")))
            .collect();
        let mut detached = Vec::new();
        for (key, item) in &mut self.items {
            if let Some(parent) = item.parent.filter(|parent| keys.contains(parent)) {
                detached.push((*key, parent));
                item.parent = None;
                item.client = None;
            }
        }

        self.deletions.push(Deletion {
            id,
            taken,
            detached,
            is_undone: false,
        });
    }

    /// Brings back what a deletion took, a subdomain under its domain if that is there, and gives the
    /// subdomains that it left behind their domain back while they have none.
    fn bring_back(&mut self, index: usize) {
        let deletion = &mut self.deletions[index];
        deletion.is_undone = true;
        let (taken, detached) = (deletion.taken.clone(), deletion.detached.clone());

        for (key, item) in &taken {
            self.items.insert(*key, item.clone());
        }
        for (key, item) in taken {
            if key.entity_type == EntityType::Subdomain {
                self.attach(key, item.parent);
            }
        }
        for (key, parent) in detached {
            if self.items.get(&key).is_some_and(|item| item.parent.is_none()) {
                self.attach(key, Some(parent));
            }
        }
    }

    /// Puts a subdomain under this domain, if it is there, and with the client of it.
    fn attach(&mut self, key: EntityKey, parent: Option<EntityKey>) {
        let parent = parent.filter(|parent| self.items.contains_key(parent));
        let client = parent.and_then(|parent| self.items[&parent].client);
        let item = self.items.get_mut(&key).expect("the item exists");
        item.parent = parent;
        item.client = client;
    }
}

/// A small generator of numbers, the same for the same seed.
struct Dice(u64);

impl Dice {
    fn below(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;

        usize::try_from(self.0 % count.max(1) as u64).unwrap_or_default()
    }

    fn pick<T: Clone>(&mut self, items: &[T]) -> Option<T> {
        (!items.is_empty()).then(|| items[self.below(items.len())].clone())
    }
}

#[laravel::test]
async fn whoever_has_an_item_reads_its_history_whatever_happened_to_it(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let sides = [side("Klien Alfa").await?, side("Klien Beta").await?];
    let seeds = std::env::var("HISTORY_SEEDS")
        .ok()
        .and_then(|seeds| seeds.parse().ok())
        .unwrap_or(SEEDS);
    let mut log = Log::default();
    let mut last = 0;

    for seed in 1..=seeds {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        for number in 0..STEPS {
            let step = loop {
                let step = dice.pick(&STEP_KINDS).expect("there are kinds of steps");
                if let Some(taken) = act(&app, &admin, &sides, &mut log, &mut dice, step, seed).await? {
                    break (step, taken);
                }
            };
            last = record_rows(&mut log, last, step.1).await?;
            check(
                &app,
                &admin,
                &sides,
                &log,
                &format!("seed {seed}, step {number}, {:?}", step.0),
            )
            .await;
        }
    }

    Ok(())
}

async fn side(name: &str) -> laravel::Result<Side> {
    let client = create!(Client { name }).await?;
    let project = create!(Project {
        client: &client,
        name: format!("{name} Web")
    })
    .await?;
    let limited = async |role: Role| -> laravel::Result<User> {
        let mut user = User::factory().create().await?;
        update!(user {
            role,
            sees_all_clients: false
        })
        .await?;
        user.clients().attach(client.id).await?;

        Ok(user)
    };

    Ok(Side {
        viewer: limited(Role::Viewer).await?,
        editor: limited(Role::Editor).await?,
        project,
    })
}

/// Takes one step if it can be taken now, and tells what a deletion that it made took.
async fn act(
    app: &Application,
    admin: &User,
    sides: &[Side; 2],
    log: &mut Log,
    dice: &mut Dice,
    step: Step,
    seed: u64,
) -> laravel::Result<Option<Vec<EntityKey>>> {
    match step {
        Step::Make | Step::MakeAgain => {
            let name = match step {
                Step::Make => format!("s{seed}-{}.example", log.names.len()),
                _ => match dice.pick(&log.names_gone()) {
                    Some(name) => name,
                    None => return Ok(None),
                },
            };
            if log.of_kind(EntityType::Domain).len() >= MOST_DOMAINS {
                return Ok(None);
            }
            let client = dice.below(2);
            make(app, by(dice, admin, sides, Some(client)), sides, &name, client, log).await?;
        }
        Step::Change => {
            let Some(key) = dice.pick(&log.items.keys().copied().collect::<Vec<_>>()) else {
                return Ok(None);
            };
            let item = log.items[&key].clone();
            let value = format!("nilai-{}-x", log.values.len());
            let body = match key.entity_type {
                EntityType::Domain => json!({
                    "name": item.name,
                    "renewal": {},
                    "details": {
                        "lifecycle": "active",
                        "notes": value,
                        "links": item.client.map(|client| in_project(&sides[client].project)).into_iter().collect::<Vec<_>>(),
                    },
                }),
                _ => json!({ "hostname": item.name, "details": { "lifecycle": "active", "notes": value } }),
            };
            app.put(format!("/{}/{}", path_of(key), key.id))
                .acting_as(by(dice, admin, sides, item.client))
                .json(body)
                .await
                .assert_valid(&[]);
            log.values.push((value, key, item.client));
            if key.entity_type == EntityType::Subdomain {
                find_domain(log, key).await?;
            }
        }
        Step::Move => {
            let Some(key) = dice.pick(&log.of_kind(EntityType::Domain)) else {
                return Ok(None);
            };
            let to = match log.items[&key].client {
                Some(client) => 1 - client,
                None => dice.below(2),
            };
            app.post("/project-assignments")
                .acting_as(admin)
                .json(json!({ "project_id": sides[to].project.id, "entities": [key] }))
                .await
                .assert_redirect();
            for item in log.items.values_mut() {
                if item.parent == Some(key) {
                    item.client = Some(to);
                }
            }
            log.items.get_mut(&key).expect("the item exists").client = Some(to);
        }
        Step::Delete | Step::DeleteSubdomain => {
            let entity_type = match step {
                Step::Delete => EntityType::Domain,
                _ => EntityType::Subdomain,
            };
            let Some(key) = dice.pick(&log.of_kind(entity_type)) else {
                return Ok(None);
            };
            app.delete(format!("/{}/{}?force=true", path_of(key), key.id))
                .acting_as(by(dice, admin, sides, log.items[&key].client))
                .await
                .assert_redirect();
            log.take(last_deletion().await?, &[key]);

            return Ok(Some(vec![key]));
        }
        Step::DeleteSeveral => {
            let domains = log.of_kind(EntityType::Domain);
            if domains.len() < 2 {
                return Ok(None);
            }
            let first = dice.below(domains.len());
            let second = (first + 1 + dice.below(domains.len() - 1)) % domains.len();
            let picked = [domains[first], domains[second]];
            app.post("/deletions")
                .acting_as(by(dice, admin, sides, log.whose_all(&picked)))
                .json(json!({ "entity_type": "domain", "ids": picked.map(|key| key.id), "force": true }))
                .await
                .assert_redirect();
            log.take(last_deletion().await?, &picked);

            return Ok(Some(picked.to_vec()));
        }
        Step::Undo => {
            let open: Vec<usize> = (0..log.deletions.len())
                .filter(|index| !log.deletions[*index].is_undone)
                .collect();
            let Some(index) = dice.pick(&open) else {
                return Ok(None);
            };
            let id = log.deletions[index].id;
            let taken: Vec<EntityKey> = log.deletions[index].taken.iter().map(|(key, _)| *key).collect();
            let actor = by(dice, admin, sides, log.whose_all(&taken));
            let undo = app.post(format!("/changes/{id}/restoration")).acting_as(actor).await;
            if Change::find_or_fail(id).await?.restored_at.is_some() {
                log.bring_back(index);
            } else {
                let next = page_of(&app.get("/changes").acting_as(actor).with_cookies_from(&undo).await);
                let why = next["props"]["errors"].as_object().into_iter().flatten().next();
                assert!(
                    why.is_some_and(|(_, message)| message.as_str().is_some_and(|text| !text.is_empty())),
                    "an undo that failed tells why: {next}"
                );
            }
        }
    }

    Ok(Some(Vec::new()))
}

/// Who takes a step on an item: an admin or the editor of the client that has it.
fn by<'a>(dice: &mut Dice, admin: &'a User, sides: &'a [Side; 2], client: Option<usize>) -> &'a User {
    match client {
        Some(client) if dice.below(2) == 1 => &sides[client].editor,
        _ => admin,
    }
}

fn path_of(key: EntityKey) -> &'static str {
    match key.entity_type {
        EntityType::Domain => "domains",
        _ => "subdomains",
    }
}

/// Makes a domain with its subdomain, unless a subdomain of that name stayed behind from an earlier one.
async fn make(
    app: &Application,
    by: &User,
    sides: &[Side; 2],
    name: &str,
    client: usize,
    log: &mut Log,
) -> laravel::Result<()> {
    app.post("/domains")
        .acting_as(by)
        .json(json!({
            "name": name,
            "renewal": {},
            "details": { "lifecycle": "active", "links": [in_project(&sides[client].project)] },
        }))
        .await
        .assert_valid(&[]);
    let domain = EntityKey::from(&Domain::query().filter(Domain::name.eq(name)).first_or_fail().await?);
    log.items.insert(
        domain,
        Item {
            client: Some(client),
            name: name.to_owned(),
            parent: None,
        },
    );
    if !log.names.iter().any(|known| known == name) {
        log.names.push(name.to_owned());
    }

    let hostname = format!("www.{name}");
    if log.has_name(&hostname) {
        return Ok(());
    }
    app.post("/subdomains")
        .acting_as(by)
        .json(json!({ "hostname": hostname, "details": { "lifecycle": "active" } }))
        .await
        .assert_valid(&[]);
    let subdomain = EntityKey::from(
        &Subdomain::query()
            .filter(Subdomain::hostname.eq(&hostname))
            .first_or_fail()
            .await?,
    );
    log.items.insert(
        subdomain,
        Item {
            client: Some(client),
            name: hostname,
            parent: Some(domain),
        },
    );

    Ok(())
}

/// Follows a saved subdomain to the domain its name falls under, which saving it makes when there is none.
async fn find_domain(log: &mut Log, key: EntityKey) -> laravel::Result<()> {
    let name = log.items[&key].name.trim_start_matches("www.").to_owned();
    let domain = EntityKey::from(&Domain::query().filter(Domain::name.eq(&name)).first_or_fail().await?);
    log.items.entry(domain).or_insert(Item {
        client: None,
        name,
        parent: None,
    });
    log.attach(key, Some(domain));

    Ok(())
}

fn in_project(project: &Project) -> Value {
    json!({ "rel_type": "belongs_to_project", "targets": [{ "entity_type": "project", "id": project.id }] })
}

async fn last_deletion() -> laravel::Result<u64> {
    Ok(Change::query()
        .filter(Change::snapshot.is_not_null())
        .latest(Change::id)
        .first_or_fail()
        .await?
        .id)
}

/// Adds the rows that a step wrote to the log, by what each is about.
async fn record_rows(log: &mut Log, last: u64, taken: Vec<EntityKey>) -> laravel::Result<u64> {
    let rows = Change::query()
        .filter(Change::id.gt(last))
        .order_by(Change::id)
        .get()
        .await?;
    let newest = rows.last().map_or(last, |row| row.id);

    for row in rows {
        let about = match (row.entity(), row.snapshot.is_some()) {
            (Some(key), _) => About::Item(key),
            (None, true) => About::Items(taken.clone()),
            (None, false) => About::Nobody,
        };
        log.rows.push((row.id, about));
    }

    Ok(newest)
}

/// Compares what everyone reads with whose history each row is.
async fn check(app: &Application, admin: &User, sides: &[Side; 2], log: &Log, at: &str) {
    for (client, side) in sides.iter().enumerate() {
        let expected: BTreeSet<u64> = log
            .rows
            .iter()
            .filter(|(_, about)| log.reads(client, about))
            .map(|(id, _)| *id)
            .collect();

        for user in [&side.viewer, &side.editor] {
            let (ids, text, restorable) = read(app, user).await;
            let who = format!("{at}: the {:?} of client {client}", user.role);
            assert_eq!(ids, expected, "{who} reads other rows. Log: {:?}", log.rows);
            assert!(
                restorable.is_subset(&expected),
                "{who} may undo rows that aren't theirs"
            );
            for (value, key, written_with) in &log.values {
                if *written_with != Some(client) && log.whose(*key) != Some(client) {
                    assert!(
                        !text.contains(value.as_str()),
                        "{who} reads {value}, written at the other client"
                    );
                }
            }
        }
    }
    let all: BTreeSet<u64> = log.rows.iter().map(|(id, _)| *id).collect();
    assert_eq!(read(app, admin).await.0, all, "{at}: the admin reads every row");
}

/// The rows, their words, and the undo buttons of every page of the history.
async fn read(app: &Application, user: &User) -> (BTreeSet<u64>, String, BTreeSet<u64>) {
    let (mut ids, mut text, mut restorable) = (BTreeSet::new(), String::new(), BTreeSet::new());

    for page in 1.. {
        let props = page_of(&app.get(format!("/changes?page={page}")).acting_as(user).await)["props"].clone();
        let rows = props["changes"]["data"].as_array().cloned().unwrap_or_default();
        ids.extend(rows.iter().filter_map(|row| row["id"].as_u64()));
        text.push_str(&Value::Array(rows).to_string());
        restorable.extend(
            props["restorable"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64),
        );
        if props["changes"]["current_page"].as_u64() >= props["changes"]["last_page"].as_u64() {
            break;
        }
    }

    (ids, text, restorable)
}

fn page_of(response: &laravel::testing::TestResponse) -> Value {
    let text = response.text().replace("&quot;", "\"").replace("&amp;", "&");
    let start = text
        .find(r#"data-page="app""#)
        .and_then(|at| text[at..].find('>').map(|end| at + end + 1));
    let page = start.and_then(|start| text[start..].find("</script>").map(|end| &text[start..start + end]));

    page.and_then(|page| serde_json::from_str::<Value>(page).ok())
        .unwrap_or_default()
}
