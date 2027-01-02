//! What one person sees of the inventory, and what they may change.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use laravel::db::Json;
use laravel::lang;
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::graph::differences::difference_key;
use crate::graph::{
    Comparison, Confirmation, Difference, EffectiveProjects, Graph, History, Listing, Path, Problem, ProblemCode,
    Report, Said, Source, Step, StepStatus, Values, Words, key_of,
};
use crate::models::{
    Change, ChangeAction, Clearance, Domain, EntityKey, EntityType, Lifecycle, Limits, Network, Person, Project,
    Provider, RelationType, Role, SubjectType, Team,
};

/// The problems whose words name other items too, and that only the whole inventory finds as they are.
const NAMING_OTHERS: [ProblemCode; 3] = [
    ProblemCode::IpUsedTwice,
    ProblemCode::NetworkOverlap,
    ProblemCode::RunsOnLoop,
];

tokio::task_local! {
    static AS_FOUND: Arc<Graph>;
}

/// Runs the rest of a request with the inventory that its access check loaded already.
pub async fn with_graph_as_found<F: Future>(graph: Arc<Graph>, rest: F) -> F::Output {
    AS_FOUND.scope(graph, rest).await
}

/// What a graph that holds only what one person sees knows besides.
pub(super) struct Limited {
    whole: Arc<Graph>,
    projects: BTreeSet<u64>,
    changeable: HashSet<EntityKey>,
    /// What they may pick by name without seeing it, such as a registrar.
    offered: Vec<Listing>,
    hidden_links: HashMap<EntityKey, BTreeMap<RelationType, usize>>,
    /// The paths of the whole graph, which problems and paths of the part both start from.
    paths: OnceLock<Vec<Path>>,
    hidden_names: OnceLock<HashSet<String>>,
}

/// Who sees what of a whole graph, for someone who doesn't see every client. An item is worked out
/// when it's asked about, since a save asks about a few of them and a page about all.
pub struct Scope<'a> {
    graph: &'a Graph,
    /// The chosen projects, and every project of the chosen clients.
    projects: BTreeSet<u64>,
    /// The chosen clients, and the clients of the allowed projects.
    clients: BTreeSet<u64>,
    known: RefCell<Known>,
}

#[derive(Default)]
struct Known {
    shown: HashMap<EntityKey, bool>,
    seen: HashMap<EntityKey, bool>,
    changeable: HashMap<EntityKey, bool>,
}

impl Graph {
    /// The inventory as the person of this request may see it.
    pub async fn visible() -> laravel::Result<Self> {
        let access = Clearance::current()?;

        Ok(Self::seen_by(Self::as_found().await?, &access))
    }

    /// The inventory as the person of this request may see it now, after what the request changed.
    pub async fn visible_now() -> laravel::Result<Self> {
        let access = Clearance::current()?;

        Ok(Self::seen_by(Arc::new(Self::load().await?), &access))
    }

    /// The inventory as the person of this request may see it, with how long ago what people keep
    /// was last checked.
    pub async fn visible_with_ages() -> laravel::Result<Self> {
        Self::load_for(&Clearance::current()?).await
    }

    /// The inventory as someone may see it, with ages, for whoever asks outside of their request.
    pub async fn load_for(access: &Clearance) -> laravel::Result<Self> {
        Ok(Self::seen_by(Arc::new(Self::load_with_ages().await?), access))
    }

    /// The whole inventory as this request found it, before it changed anything.
    pub async fn as_found() -> laravel::Result<Arc<Self>> {
        match AS_FOUND.try_with(Arc::clone) {
            Ok(graph) => Ok(graph),
            Err(_) => Ok(Arc::new(Self::load().await?)),
        }
    }

    /// What someone may see of the whole inventory.
    pub fn seen_by(whole: Arc<Self>, access: &Clearance) -> Self {
        let mut graph = match &access.limits {
            Some(limits) => Self::part(whole, limits),
            None => Arc::unwrap_or_clone(whole),
        };
        graph.hide_backup_failures(access);

        graph
    }

    pub fn sees_everything(&self) -> bool {
        self.limited.is_none()
    }

    /// Whether the person of this graph may change or delete an item, which they may when they see
    /// every client.
    pub fn may_change(&self, key: EntityKey) -> bool {
        self.limited
            .as_ref()
            .is_none_or(|limited| limited.changeable.contains(&key))
    }

    /// The domains in use that the person of this graph may change, and so check.
    pub fn domains_to_check(&self) -> Vec<Domain> {
        self.domains
            .iter()
            .filter(|domain| domain.lifecycle != Lifecycle::Decommissioned && self.may_change(EntityKey::from(*domain)))
            .cloned()
            .collect()
    }

    pub fn scope(&self, limits: &Limits) -> Scope<'_> {
        let projects: BTreeSet<u64> = self
            .projects
            .iter()
            .filter(|project| limits.clients.contains(&project.client_id) || limits.projects.contains(&project.id))
            .map(|project| project.id)
            .collect();
        let clients = self
            .projects
            .iter()
            .filter(|project| projects.contains(&project.id))
            .map(|project| project.client_id)
            .chain(limits.clients.iter().copied())
            .collect();

        Scope {
            graph: self,
            projects,
            clients,
            known: RefCell::default(),
        }
    }

    /// Only what someone with these limits sees, with the whole graph kept inside to tell which
    /// problems are true.
    fn part(whole: Arc<Self>, limits: &Limits) -> Self {
        let scope = whole.scope(limits);
        let visible: HashSet<EntityKey> = whole.keys().filter(|key| scope.sees(*key)).collect();
        let sees = |key: EntityKey| visible.contains(&key);
        let mut part = (*whole).clone();

        part.retain_entities(&visible);
        part.relations
            .retain(|relation| sees(relation.from_key()) && sees(relation.to_key()));
        part.attachments
            .retain(|attachment| sees(attachment.policy_key()) && sees(attachment.target_key()));
        part.field_meta
            .retain(|meta| sees(meta.entity_type.key(meta.entity_id)));
        part.checks.retain(|key, _| sees(*key));
        part.backup_plans.retain(|plan| {
            sees(EntityType::DataStore.key(plan.data_store_id))
                && sees(EntityType::ComputeNode.key(plan.compute_node_id))
        });
        let plans: HashSet<u64> = part.backup_plans.iter().map(|plan| plan.id).collect();
        for backups in [
            &mut part.running_backups,
            &mut part.finished_backups,
            &mut part.tested_backups,
        ] {
            backups.retain(|backup| plans.contains(&backup.backup_plan_id));
        }
        part.finished_copies
            .retain(|copy| copy.backup_plan_id.is_some_and(|plan| plans.contains(&plan)));
        part.monitors
            .retain(|monitor| whole.watched_by(monitor).is_some_and(sees));
        part.mail_checks
            .retain(|check| sees(EntityType::Domain.key(check.domain_id)));
        part.zone_checks
            .retain(|check| sees(EntityType::Domain.key(check.domain_id)));
        // What an account lists and what a shared server runs belong to every client at once...
        part.accounts.clear();
        part.connections
            .retain(|connection| scope.may_change(EntityType::ComputeNode.key(connection.compute_node_id)));
        part.ignored.clear();
        part.tell_only_what_shared_ones_are(&scope);
        part.connect();

        let offered = whole
            .keys()
            .filter(|key| !visible.contains(key) && scope.offers(*key))
            .map(|key| Listing {
                projects: BTreeSet::new(),
                tags: String::new(),
                ..whole.listing(key)
            })
            .collect();
        let mut hidden_links: HashMap<EntityKey, BTreeMap<RelationType, usize>> = HashMap::new();
        for relation in whole
            .relations
            .iter()
            .filter(|relation| sees(relation.from_key()) && !sees(relation.to_key()))
        {
            *hidden_links
                .entry(relation.from_key())
                .or_default()
                .entry(relation.rel_type)
                .or_default() += 1;
        }
        part.limited = Some(Arc::new(Limited {
            changeable: visible.iter().copied().filter(|key| scope.may_change(*key)).collect(),
            projects: scope.projects.clone(),
            whole: Arc::clone(&whole),
            offered,
            hidden_links,
            paths: OnceLock::new(),
            hidden_names: OnceLock::new(),
        }));

        part
    }

    /// A provider, team, or person that isn't of one of the allowed projects, such as a registrar, may
    /// serve other clients too. It's listed for what it is, without the account, how to get in, or what
    /// anyone wrote about it.
    fn tell_only_what_shared_ones_are(&mut self, scope: &Scope) {
        let is_shared = |key: EntityKey| is_shared(scope.graph, &scope.projects, key);

        for provider in self
            .providers
            .iter_mut()
            .filter(|provider| is_shared((&**provider).into()))
        {
            *provider = Provider {
                account_label: None,
                manage_url: None,
                ns_hint: None,
                access_how: None,
                tags: String::new(),
                notes: String::new(),
                attributes: Value::Null,
                ..provider.clone()
            };
        }
        for team in self.teams.iter_mut().filter(|team| is_shared((&**team).into())) {
            *team = Team {
                tags: String::new(),
                notes: String::new(),
                attributes: Value::Null,
                ..team.clone()
            };
        }
        for person in self.people.iter_mut().filter(|person| is_shared((&**person).into())) {
            *person = Person {
                tags: String::new(),
                notes: String::new(),
                attributes: Value::Null,
                ..person.clone()
            };
        }
        self.rows.insert(EntityType::Provider, rows_of(&self.providers));
        self.rows.insert(EntityType::Team, rows_of(&self.teams));
        self.rows.insert(EntityType::Person, rows_of(&self.people));
    }

    /// Why a backup failed can name what is in its storage, which only whoever was given that storage
    /// may read.
    fn hide_backup_failures(&mut self, access: &Clearance) {
        let backups = self
            .running_backups
            .iter_mut()
            .chain(&mut self.finished_backups)
            .chain(&mut self.tested_backups);

        for backup in backups.filter(|backup| !access.may_view_storage(backup.backup_destination_id)) {
            backup.hide_failures();
        }

        for copy in &mut self.finished_copies {
            if !access.may_view_storage(copy.backup_destination_id) {
                copy.hide_failure();
            }
        }
    }

    /// How many links of each type an item has to items that the person of the graph doesn't see.
    pub fn hidden_links(&self, key: EntityKey) -> BTreeMap<RelationType, usize> {
        self.limited
            .as_ref()
            .and_then(|limited| limited.hidden_links.get(&key).cloned())
            .unwrap_or_default()
    }

    /// The history as the person of this graph reads it.
    pub async fn history(&self, access: &Clearance) -> laravel::Result<History> {
        let Some(limited) = &self.limited else {
            return Ok(History::whole(access));
        };
        let visible: HashSet<EntityKey> = self.keys().collect();
        let hidden = limited.whole.keys().filter(|key| !visible.contains(key)).collect();

        History::of(access, visible, &hidden, &limited.projects).await
    }

    /// A change as the person of this graph reads it. Its stored words were written with the names of
    /// every client, so they never reach someone with limits: what happened is told again from what the
    /// change is about, by its name in this graph. What its diff points at that they don't see is told
    /// without naming it.
    pub fn told(&self, mut change: Change, gone: &HashMap<EntityKey, String>, access: &Clearance) -> Change {
        let Some(limited) = &self.limited else {
            return self.told_copy(change, access);
        };
        let item = change.entity().filter(|key| self.row(*key).is_some());
        let hidden = self.hidden_names(limited);

        (change.summary, change.subject_name) = self.retold(&change, item, gone);
        if change.subject_type == Some(SubjectType::Window)
            && let Some(Json(fields)) = &mut change.diff
        {
            for field in fields.iter_mut() {
                (field.hidden, field.before, field.after) = (true, Value::Null, Value::Null);
            }
        }
        if item.is_some_and(|key| is_shared(&limited.whole, &limited.projects, key))
            && let Some(Json(fields)) = &mut change.diff
        {
            for field in fields.iter_mut().filter(|field| is_untold(&field.field)) {
                (field.hidden, field.before, field.after) = (true, Value::Null, Value::Null);
            }
        }
        if change.source.as_ref().is_some_and(|source| hidden.contains(source)) {
            change.source = Some(lang::get!("Another client's item"));
        }
        if let Some(Json(fields)) = &mut change.diff {
            for field in fields {
                field.before = self.told_value(&field.before, hidden);
                field.after = self.told_value(&field.after, hidden);
            }
        }

        change
    }

    fn told_copy(&self, mut change: Change, access: &Clearance) -> Change {
        if change.action != ChangeAction::Copy {
            return change;
        }
        if access.role == Role::Admin {
            return change;
        }
        let name = change
            .subject_id
            .and_then(|id| self.backup_destinations.get(&id))
            .map(|(name, _)| name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| change.subject_name.clone());
        change.summary = said(ChangeAction::Copy, &name);
        change.subject_name = name;

        change
    }

    /// A value in a change: an item that the graph doesn't hold or offer, and the name or address of
    /// one, says only what kind of item it is.
    fn told_value(&self, value: &Value, hidden: &HashSet<String>) -> Value {
        match (value, key_of(value)) {
            (Value::Array(items), _) => items.iter().map(|item| self.told_value(item, hidden)).collect(),
            (_, Some(key)) if self.row(key).is_none() && !self.is_offered(key) => json!({
                "entity_type": key.entity_type,
                "id": null,
                "label": lang::get!("Another client's item"),
            }),
            (Value::String(text), _) if hidden.contains(text) => json!(lang::get!("Another client's item")),
            _ => value.clone(),
        }
    }

    /// What a change says, and what its subject is called, from nothing but what it's about: an item
    /// by its name here, or by its own name when a deletion of theirs took it away, else by its kind.
    fn retold(&self, change: &Change, item: Option<EntityKey>, gone: &HashMap<EntityKey, String>) -> (String, String) {
        // A window's summary names only what it's for, which the reader sees, and its times, never its reason.
        if change.subject_type == Some(SubjectType::Window) && item.is_some() {
            return (change.summary.clone(), String::new());
        }
        let kind = |entity_type: EntityType| lang::get!("a :kind", kind = entity_type.label());
        let start = item
            .map(|key| self.label(key))
            .or_else(|| change.entity().and_then(|key| gone.get(&key).cloned()));
        let (name, subject, is_named) = match (change.subject_type, change.entity_type) {
            (Some(SubjectType::Relation), entity_type) => {
                let start = start.or(entity_type.map(kind)).unwrap_or_default();
                let link = self
                    .relations
                    .iter()
                    .find(|relation| Some(relation.id) == change.subject_id)
                    .map_or_else(
                        || lang::get!("Another client's item"),
                        |relation| {
                            format!(
                                "{} → {}",
                                self.label(relation.from_key()),
                                self.label(relation.to_key())
                            )
                        },
                    );
                (lang::get!("a link of :name", name = start), link, false)
            }
            (Some(SubjectType::Storage), _) => {
                let storage = change
                    .subject_id
                    .and_then(|id| self.backup_destinations.get(&id))
                    .map(|(name, _)| name.clone());
                match storage {
                    Some(name) => (name.clone(), name, true),
                    None => (lang::get!("a storage"), String::new(), false),
                }
            }
            (Some(SubjectType::User), _) => (lang::get!("someone"), String::new(), false),
            (Some(SubjectType::Channel), _) => (lang::get!("a channel"), String::new(), false),
            (Some(SubjectType::Window), _) => {
                let name = start.unwrap_or_else(|| lang::get!("everything"));
                (
                    lang::get!("a maintenance window for :name", name = name),
                    String::new(),
                    false,
                )
            }
            (None, Some(entity_type)) if change.entity_id.is_none() => (
                lang::get!("several :kind", kind = entity_type.label()),
                String::new(),
                false,
            ),
            (None, Some(entity_type)) => match start {
                Some(name) => (name, String::new(), true),
                None => (kind(entity_type), String::new(), false),
            },
            (None, None) => (lang::get!("something"), String::new(), false),
        };
        // What is deleted at a storage is a file or a folder in it, and never the storage itself...
        let sentence = match (change.subject_type, change.action) {
            (Some(SubjectType::Storage), ChangeAction::Delete) => {
                lang::get!("A file or folder was deleted from :name.", name = name)
            }
            _ => said(change.action, &name),
        };

        match is_named {
            true => (sentence, subject),
            false => (capitalized(&sentence), subject),
        }
    }

    /// The names and addresses of what the person of a part doesn't see, unless something that they
    /// see has the same one.
    fn hidden_names<'a>(&self, limited: &'a Limited) -> &'a HashSet<String> {
        limited.hidden_names.get_or_init(|| {
            let seen: HashSet<String> = self
                .keys()
                .map(|key| self.label(key))
                .chain(self.offered().iter().map(|listing| listing.label.clone()))
                .collect();

            limited
                .whole
                .keys()
                .filter(|key| self.row(*key).is_none())
                .map(|key| limited.whole.label(key))
                .filter(|name| !seen.contains(name))
                .collect()
        })
    }

    fn is_offered(&self, key: EntityKey) -> bool {
        self.offered()
            .iter()
            .any(|listing| listing.entity_type == key.entity_type && listing.id == key.id)
    }

    /// The whole inventory that this graph is a part of, or the graph itself.
    pub(super) fn whole(&self) -> &Graph {
        self.limited.as_ref().map_or(self, |limited| &limited.whole)
    }

    /// Whether an item is nowhere in the inventory anymore, rather than only out of the person's sight.
    pub fn is_gone(&self, key: EntityKey) -> bool {
        self.whole().row(key).is_none()
    }

    /// What the person may pick without seeing it, such as the projects of their clients.
    pub fn offered(&self) -> &[Listing] {
        self.limited.as_ref().map_or(&[], |limited| &limited.offered)
    }

    /// What an item is called that the graph doesn't hold.
    pub(super) fn unknown_label(&self, key: EntityKey) -> String {
        if self.limited.is_none() {
            return format!("#{}", key.id);
        }

        self.offered()
            .iter()
            .find(|listing| listing.entity_type == key.entity_type && listing.id == key.id)
            .map_or_else(|| lang::get!("Another client's item"), |listing| listing.label.clone())
    }

    /// The problems that the whole inventory finds on what the person of a part sees, each told once
    /// in the part's words. One that says what they may not read names nothing besides their item, and
    /// several of those with the same code on one item are told as one, since how many there are is
    /// another client's.
    pub(super) fn told_problems(&self) -> Option<Vec<Problem>> {
        let limited = self.limited.as_ref()?;
        let mut told = HashSet::new();
        let mut problems = Vec::new();

        for problem in limited.whole.found_problems(limited.whole_paths()) {
            let problem = match NAMING_OTHERS.contains(&problem.code) {
                true => self.told_problem(problem),
                false => self.row(problem.entity).map(|_| self.told_found(problem)),
            };
            let Some(problem) = problem else { continue };
            let is_merged = NAMING_OTHERS.contains(&problem.code) || problem.has_hidden_cause;

            if !is_merged || told.insert((problem.code, problem.entity, problem.host.as_ref().map(Said::to_string))) {
                problems.push(problem);
            }
        }

        Some(problems)
    }

    /// A problem on an item that the person of a part sees, with its values when they may read all of
    /// them.
    fn told_found(&self, problem: Problem) -> Problem {
        let label = self.label(problem.entity);
        let host = problem.host.as_ref().and_then(|host| self.told_said(host));

        match problem.values.told(|said| self.told_said(said)) {
            Some(values) => Problem {
                label,
                host,
                values,
                ..problem
            },
            None => Problem {
                label,
                host,
                values: Values::default(),
                has_hidden_cause: true,
                ..problem
            },
        }
    }

    /// A problem of the whole graph that names other items too, told on the first of them that the person
    /// of a part sees, with the names of only those. An open address is told on itself, since it's the one
    /// that has no place of its own.
    fn told_problem(&self, problem: Problem) -> Option<Problem> {
        let sees = |key: EntityKey| self.row(key).is_some();
        let name = |key: EntityKey| sees(key).then(|| self.label(key));
        let named: Vec<EntityKey> = std::iter::once(problem.entity)
            .chain(problem.others.iter().copied())
            .collect();
        let on = match problem.code {
            ProblemCode::IpUsedTwice => Some(problem.entity).filter(|key| sees(*key)),
            _ => named.iter().copied().find(|key| sees(*key)),
        }?;

        let seen = |key: Option<EntityKey>| key.filter(|key| sees(*key));
        let mut values = Values::default();
        match problem.code {
            ProblemCode::RunsOnLoop => {
                let way = way_told(named.iter().map(|key| name(*key)));
                values.insert("loop", Said::items(named.iter().copied().filter(|key| sees(*key)), way));
            }
            ProblemCode::NetworkOverlap => {
                let other = named.iter().copied().find(|key| *key != on);
                let cidr = self.find::<Network>(on.id).and_then(|network| network.cidr.clone());
                values.insert("other", Said::name(self, seen(other)));
                values.insert("cidr", Said::of(on, cidr));
            }
            _ => values.insert("other", Said::name(self, seen(problem.others.first().copied()))),
        }

        Some(Problem {
            entity: on,
            label: self.label(on),
            values,
            others: Vec::new(),
            ..problem
        })
    }

    /// The paths of what the person of a part sees, worked out on the whole graph so that whether
    /// they work is true.
    pub(super) fn paths_seen(&self) -> Option<Vec<Path>> {
        let limited = self.limited.as_ref()?;

        Some(
            limited
                .whole_paths()
                .iter()
                .filter(|path| self.row(EntityType::Subdomain.key(path.subdomain_id)).is_some())
                .map(|path| self.told_path(path.clone()))
                .collect(),
        )
    }

    /// A path as the part tells it: a stretch of steps that say what it doesn't see is one step that
    /// names none of it.
    fn told_path(&self, mut path: Path) -> Path {
        let sees = |key: &EntityKey| self.row(*key).is_some();
        let mut steps: Vec<Step> = Vec::new();
        let mut is_in_hidden_stretch = false;

        for step in path.steps {
            if let Some(step) = self.told_step(&step) {
                is_in_hidden_stretch = false;
                steps.push(step);
                continue;
            }

            match steps.last_mut().filter(|_| is_in_hidden_stretch) {
                Some(stretch) => stretch.status = worse(stretch.status, step.status),
                None => steps.push(Step {
                    kind: step.kind,
                    status: step.status,
                    label: Words::fixed(lang::get!("Another client's item")),
                    detail: None,
                    entity: None,
                    note: None,
                }),
            }
            is_in_hidden_stretch = true;
        }

        path.steps = steps;
        path.address = path.address.and_then(|address| self.told_words(&address));
        path.workload_id = path.workload_id.filter(|id| sees(&EntityType::Workload.key(*id)));
        path.listeners.retain(|id| sees(&EntityType::HopListener.key(*id)));
        path.servers.retain(|id| sees(&EntityType::ComputeNode.key(*id)));
        path.reached.retain(sees);

        path
    }

    /// A step as the part tells it, when it sees where its label comes from, which is the step's item. The
    /// detail is left out when the part doesn't see where it comes from.
    fn told_step(&self, step: &Step) -> Option<Step> {
        Some(Step {
            label: self.told_words(&step.label)?,
            detail: step.detail.as_ref().and_then(|detail| self.told_words(detail)),
            ..step.clone()
        })
    }

    /// Words as the part may tell them, decided only by where they come from: an item's label in the
    /// part's own words, and what items hold only when it sees every one of them.
    fn told_words(&self, words: &Words) -> Option<Words> {
        match &words.from {
            Source::Label(key) => self.row(*key).map(|_| Words::label(self, *key)),
            source => self.may_tell(source).then(|| words.clone()),
        }
    }

    /// A value as the part may tell it, decided the same way. An item it only knows by name, such as a
    /// registrar, it calls by that name.
    pub(super) fn told_said(&self, said: &Said) -> Option<Said> {
        match &said.from {
            Source::Label(key) if self.row(*key).is_some() || self.is_offered(*key) => Some(Said::label(self, *key)),
            Source::Label(_) => None,
            Source::Failure { backup, of_restore } => {
                let reason = self.failure_of(*backup, *of_restore)?;
                Some(Said::failure(*backup, reason, *of_restore))
            }
            Source::CopyFailure(copy) => {
                let copy = self.finished_copies.iter().find(|own| own.id == *copy)?;
                Some(Said::copy_failure(copy.id, copy.failure.as_deref()?))
            }
            source => self.may_tell(source).then(|| said.clone()),
        }
    }

    /// Why a backup failed as this graph holds it, which says why only to whoever was given its storage.
    fn failure_of(&self, backup: u64, of_restore: bool) -> Option<&str> {
        let mut backups = self
            .running_backups
            .iter()
            .chain(&self.finished_backups)
            .chain(&self.tested_backups)
            .filter(|own| own.id == backup);

        backups.find_map(|own| match of_restore {
            true => own.test_failure.as_deref(),
            false => own.failure.as_deref(),
        })
    }

    /// What a provider or a server read about the person's own item, and the account that read it, they
    /// may read. What items hold, only when they see every one of them.
    fn may_tell(&self, source: &Source) -> bool {
        match source {
            Source::Items(keys) => keys.iter().all(|key| self.row(*key).is_some()),
            Source::Label(key) => self.row(*key).is_some(),
            Source::Nobody | Source::Reading | Source::Account => true,
            Source::Failure { .. } | Source::CopyFailure(_) => false,
        }
    }

    /// A value as the part tells it, or that it's another client's item.
    fn told_or_unknown(&self, said: &Said) -> Said {
        self.told_said(said)
            .unwrap_or_else(|| Said::fixed(lang::get!("Another client's item")))
    }

    /// The comparison of the whole graph, with only what the person of a part sees, in its words.
    pub(super) fn whole_comparison(&self) -> Option<Comparison> {
        let whole = &self.limited.as_ref()?.whole;
        let sees = |key: &EntityKey| self.row(*key).is_some();
        let comparison = whole.compare();
        let differences = comparison
            .differences
            .into_iter()
            .filter(|difference| difference.entity.as_ref().is_some_and(sees))
            .map(|difference| self.told_difference(difference))
            .collect();
        let confirmed = comparison
            .confirmed
            .into_iter()
            .filter(|(key, _)| sees(key))
            .map(|(key, confirmation)| {
                let source = self.told_or_unknown(&confirmation.source);
                (key, Confirmation { source, ..confirmation })
            });
        let reports = comparison
            .reports
            .into_iter()
            .filter(|((key, _), _)| sees(key))
            .map(|(at, report)| {
                let report = Report {
                    source: self.told_or_unknown(&report.source),
                    value: self.told_or_unknown(&report.value),
                };
                (at, report)
            });

        Some(Comparison {
            differences,
            confirmed: confirmed.collect(),
            reports: reports.collect(),
        })
    }

    /// A difference as the part tells it: its item, and the items that its source and sides name, in
    /// the part's words. The key follows the words, while whether it's ignored is the whole graph's.
    fn told_difference(&self, difference: Difference) -> Difference {
        let mut told = Difference {
            label: difference
                .entity
                .map_or_else(|| difference.label.clone(), |key| self.label(key)),
            source: self.told_or_unknown(&difference.source),
            recorded: self.told_or_unknown(&difference.recorded),
            observed: self.told_or_unknown(&difference.observed),
            ..difference
        };
        told.key = difference_key(&told);

        told
    }

    /// The parents that an entity's own columns point at.
    fn parents(&self, key: EntityKey) -> Vec<EntityKey> {
        let Some(row) = self.row(key) else { return Vec::new() };

        EntityType::all()
            .flat_map(|parent| {
                parent
                    .children()
                    .into_iter()
                    .filter(|child| child.entity_type == key.entity_type)
                    .filter_map(move |child| Some(parent.key(row[child.foreign_key].as_u64()?)))
            })
            .collect()
    }

    fn children_of(&self, key: EntityKey) -> impl Iterator<Item = EntityKey> + '_ {
        let children = key.entity_type.children();

        self.edges_to(key)
            .filter(move |edge| children.iter().any(|child| edge.is_from(child)))
            .map(|edge| edge.from)
    }
}

/// Whether a provider, team, or person is of none of these projects, so that it may serve other
/// clients too.
fn is_shared(whole: &Graph, projects: &BTreeSet<u64>, key: EntityKey) -> bool {
    matches!(
        key.entity_type,
        EntityType::Provider | EntityType::Team | EntityType::Person
    ) && !whole.direct_projects(key).iter().any(|id| projects.contains(id))
}

/// What a shared provider, team, or person isn't told with.
fn is_untold(field: &str) -> bool {
    ["account_label", "manage_url", "ns_hint", "access_how", "tags", "notes"].contains(&field)
        || field.starts_with("attributes.")
}

fn rows_of<T: serde::Serialize>(models: &[T]) -> Vec<Value> {
    models
        .iter()
        .map(|model| serde_json::to_value(model).unwrap_or_default())
        .collect()
}

fn worse(status: StepStatus, other: StepStatus) -> StepStatus {
    match (status, other) {
        (StepStatus::Problem, _) | (_, StepStatus::Problem) => StepStatus::Problem,
        (StepStatus::Unknown, _) | (_, StepStatus::Unknown) => StepStatus::Unknown,
        _ => StepStatus::Ok,
    }
}

/// What items are described with rather than what a client has: environments, teams, people, and
/// providers.
fn is_vocabulary(entity_type: EntityType) -> bool {
    matches!(
        entity_type,
        EntityType::Environment | EntityType::Team | EntityType::Person | EntityType::Provider
    )
}

impl Limited {
    fn whole_paths(&self) -> &[Path] {
        self.paths.get_or_init(|| self.whole.paths())
    }
}

impl Scope<'_> {
    pub fn sees(&self, key: EntityKey) -> bool {
        if let Some(&sees) = self.known.borrow().seen.get(&key) {
            return sees;
        }
        let sees = self.shows(key) || self.is_used(key);
        self.known.borrow_mut().seen.insert(key, sees);

        sees
    }

    /// Whether every project of an item is allowed, and changing or deleting it touches nothing
    /// that the person doesn't see. What it points at may be hidden, since that stays as it is.
    pub fn may_change(&self, key: EntityKey) -> bool {
        if let Some(&changes) = self.known.borrow().changeable.get(&key) {
            return changes;
        }
        self.known.borrow_mut().changeable.insert(key, false);

        let changes = self.sees(key)
            && self
                .effective(key)
                .is_some_and(|effective| !effective.ids.is_empty() && effective.ids.is_subset(&self.projects))
            && self
                .graph
                .edges_to(key)
                .filter(|edge| !edge.is_derived())
                .all(|edge| self.sees(edge.from))
            && self
                .graph
                .children_of(key)
                .collect::<Vec<_>>()
                .into_iter()
                .all(|child| self.may_change(child));
        self.known.borrow_mut().changeable.insert(key, changes);

        changes
    }

    /// What the person may pick by name without seeing it: teams, people, and providers that belong
    /// to no project, such as a registrar.
    pub fn offers(&self, key: EntityKey) -> bool {
        matches!(
            key.entity_type,
            EntityType::Team | EntityType::Person | EntityType::Provider
        ) && self.graph.direct_projects(key).is_empty()
    }

    pub fn may_point_at(&self, key: EntityKey) -> bool {
        self.offers(key) || self.sees(key)
    }

    /// Where a link starts and ends.
    pub fn link(&self, id: u64) -> Option<(EntityKey, EntityKey)> {
        let relation = self.graph.relations.iter().find(|relation| relation.id == id)?;

        Some((relation.from_key(), relation.to_key()))
    }

    /// The history as the person of this scope reads it.
    pub fn history(&self, access: &Clearance) -> impl Future<Output = laravel::Result<History>> + use<> {
        let (visible, hidden): (HashSet<EntityKey>, HashSet<EntityKey>) =
            self.graph.keys().partition(|key| self.sees(*key));
        let (projects, access) = (self.projects.clone(), access.clone());

        async move { History::of(&access, visible, &hidden, &projects).await }
    }

    /// An item shows when one of its projects is allowed. One that only inherits its projects shows
    /// when what it belongs to shows too, so that naming a hidden host after an app of the person's
    /// doesn't bring that host into view.
    fn shows(&self, key: EntityKey) -> bool {
        if let Some(&is_shown) = self.known.borrow().shown.get(&key) {
            return is_shown;
        }
        let Some(effective) = self.effective(key) else {
            return false;
        };
        let is_allowed = effective.ids.iter().any(|id| self.projects.contains(id));

        let is_shown = match key.entity_type {
            EntityType::Client => self.clients.contains(&key.id),
            EntityType::Project => self.projects.contains(&key.id),
            EntityType::Environment => true,
            EntityType::Provider | EntityType::Team | EntityType::Person => is_allowed && !effective.inherited,
            _ if !effective.inherited => is_allowed,
            _ => {
                is_allowed
                    && self.is_of_seen_clients(&effective)
                    && self
                        .graph
                        .parents(key)
                        .into_iter()
                        .filter(|parent| !is_vocabulary(parent.entity_type))
                        .all(|parent| self.shows(parent))
            }
        };
        self.known.borrow_mut().shown.insert(key, is_shown);

        is_shown
    }

    fn effective(&self, key: EntityKey) -> Option<EffectiveProjects> {
        self.graph.row(key).map(|_| self.graph.effective_projects(key))
    }

    /// An item inherits the projects of every client on a shared server, and belongs to all of them.
    fn is_of_seen_clients(&self, effective: &EffectiveProjects) -> bool {
        effective.ids.iter().all(|&id| {
            self.graph
                .find::<Project>(id)
                .is_some_and(|project| self.clients.contains(&project.client_id))
        })
    }

    /// Whether an item of the person's points at this provider, team, or person, or it at one of theirs.
    fn is_used(&self, key: EntityKey) -> bool {
        let is_theirs = |other: EntityKey| {
            !is_vocabulary(other.entity_type)
                && !matches!(other.entity_type, EntityType::Client | EntityType::Project)
                && self.shows(other)
        };

        matches!(
            key.entity_type,
            EntityType::Provider | EntityType::Team | EntityType::Person
        ) && !self.shows(key)
            && self
                .graph
                .edges_to(key)
                .map(|edge| edge.from)
                .chain(self.graph.edges_from(key).map(|edge| edge.to))
                .any(is_theirs)
    }
}

/// What happened, told with nothing but the name of what it happened to. Every action has words of
/// its own here, so that a new one can't fall back on what was stored.
fn said(action: ChangeAction, name: &str) -> String {
    match action {
        ChangeAction::Create => lang::get!(":name was added.", name = name),
        ChangeAction::Update => lang::get!(":name was updated.", name = name),
        ChangeAction::Publish => lang::get!("The change to :name was sent to its provider.", name = name),
        ChangeAction::Delete => lang::get!(":name was deleted.", name = name),
        ChangeAction::Restore => lang::get!(":name was restored.", name = name),
        ChangeAction::AssignProject => lang::get!(":name was moved to another project.", name = name),
        ChangeAction::ApplyTemplate => lang::get!(":name was made from a template.", name = name),
        ChangeAction::Revert => lang::get!("The change to :name was rolled back.", name = name),
        ChangeAction::Verify => lang::get!(":name was checked.", name = name),
        ChangeAction::Grant => lang::get!("Access to :name was given.", name = name),
        ChangeAction::Revoke => lang::get!("Access to :name was taken away.", name = name),
        ChangeAction::Upload => lang::get!("A file was uploaded to :name.", name = name),
        ChangeAction::Copy => lang::get!("A file was copied in :name.", name = name),
    }
}

/// A sentence that starts with words rather than with the name of an item.
fn capitalized(sentence: &str) -> String {
    let mut chars = sentence.chars();

    chars
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// A way through items, each by its name, and a stretch of those that the person doesn't see, given as
/// `None`, as one item of another client.
pub fn way_told(names: impl IntoIterator<Item = Option<String>>) -> String {
    let mut told: Vec<String> = Vec::new();
    let mut is_in_hidden_stretch = false;
    for name in names {
        let is_hidden = name.is_none();
        match name {
            Some(name) => told.push(name),
            None if !is_in_hidden_stretch => told.push(lang::get!("Another client's item")),
            None => {}
        }
        is_in_hidden_stretch = is_hidden;
    }

    told.join(" → ")
}

/// Refuses what would leave items that a person with limits just saved outside of what they may
/// change. That depends on everything around them, so it reads the whole inventory for someone with
/// limits. A sync or a job saves outside of a request, for nobody in particular.
pub async fn ensure_within_access(keys: &[EntityKey]) -> laravel::Result<()> {
    let Some(limits) = Clearance::current().ok().and_then(|access| access.limits) else {
        return Ok(());
    };
    let graph = Graph::load().await?;
    let scope = graph.scope(&limits);

    if !keys.iter().all(|key| scope.may_change(*key)) {
        invalid!(projects => lang::get!("This would be outside the clients you may see. Choose one of your projects."));
    }

    Ok(())
}

/// Which of these items the person of this request doesn't see, as the request found them.
pub async fn unseen(keys: impl IntoIterator<Item = EntityKey>) -> laravel::Result<HashSet<EntityKey>> {
    refused(keys, |scope, key| scope.sees(key)).await
}

/// Which of these items the person of this request may neither see nor pick by name, as the request
/// found them.
pub async fn out_of_reach(keys: impl IntoIterator<Item = EntityKey>) -> laravel::Result<HashSet<EntityKey>> {
    refused(keys, |scope, key| scope.may_point_at(key)).await
}

async fn refused(
    keys: impl IntoIterator<Item = EntityKey>,
    allows: impl Fn(&Scope, EntityKey) -> bool,
) -> laravel::Result<HashSet<EntityKey>> {
    let Some(limits) = Clearance::current().ok().and_then(|access| access.limits) else {
        return Ok(HashSet::new());
    };
    let graph = Graph::as_found().await?;
    let scope = graph.scope(&limits);

    Ok(keys.into_iter().filter(|key| !allows(&scope, *key)).collect())
}
