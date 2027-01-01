pub mod access;
pub mod authorization;
pub mod check;
pub mod encryption;
pub mod files;
pub mod folders;
pub mod host_key;
pub mod key_disclosure;
pub mod names;
pub mod size;

use std::collections::BTreeMap;

use laravel::auth::Auth;
use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::actions::{
    Files, NewDestination, delete_destination, rclone_installation, relabel_destination, removals, save_destination,
    transfers_seen, upload_limit,
};
use crate::graph::Graph;
use crate::http::inventory::toast;
use crate::models::{
    Access, BackupDestination, BackupKey, Clearance, DataStore, DestinationKind, Role, SelfBackupPlan, SshKey,
    StorageAbility, StoragePermission, User,
};
use crate::support::rclone::{self, StoragePath};

/// How many files and folders a page of a folder shows.
const PER_PAGE: usize = 200;

/// Which part of a storage to show: a folder, what in it has these words in its name, or what below it does.
#[laravel::query]
pub struct FolderQuery {
    #[default]
    #[validate(max_length(4000))]
    path: String,
    #[validate(max_length(200))]
    filter: Option<String>,
    #[validate(max_length(200))]
    search: Option<String>,
    #[default]
    page: usize,
}

/// What Layer8 calls the place in the settings that it writes itself.
const REMOTE: &str = "layer8";

/// The settings of every kind of destination, of which each uses a few. When one is changed, secrets
/// are only needed if something other than its name changes.
#[laravel::input]
#[validate(authenticated)]
pub struct DestinationInput {
    #[validate(max_length(100), label = "name")]
    name: String,
    kind: DestinationKind,
    access: Option<Access>,
    #[validate(max_length(500), regex(r"\A[^\r\n]*\z"), label = "folder")]
    folder: Option<String>,
    #[validate(max_length(255), regex(r"\A[^\r\n]*\z"), required_if(kind, "s3"), label = "address")]
    endpoint: Option<String>,
    #[validate(max_length(100), regex(r"\A[^\r\n]*\z"))]
    region: Option<String>,
    #[validate(
        max_length(255),
        regex(r"\A[^\r\n]*\z"),
        required_if(kind, "s3"),
        label = "access key ID"
    )]
    access_key_id: Option<String>,
    #[validate(max_length(255), regex(r"\A[^\r\n]*\z"), label = "secret access key")]
    secret_access_key: Option<String>,
    #[validate(max_length(255), regex(r"\A[A-Za-z0-9][A-Za-z0-9.:_-]*\z"), label = "address")]
    host: Option<String>,
    #[validate(
        min_value(1).message("Enter a port between 1 and 65535."),
        invalid = "Enter a port between 1 and 65535."
    )]
    port: Option<u16>,
    #[validate(max_length(255), regex(r"\A[^\r\n]*\z"), label = "username")]
    username: Option<String>,
    #[validate(max_length(1000), regex(r"\A[^\r\n]*\z"), label = "password")]
    password: Option<String>,
    uses_tls: Option<bool>,
    #[validate(max_length(255), regex(r"\A[^\r\n]*\z"), label = "client ID")]
    client_id: Option<String>,
    #[validate(max_length(255), regex(r"\A[^\r\n]*\z"), label = "client secret")]
    client_secret: Option<String>,
    #[validate(max_length(20000), label = "settings")]
    config: Option<String>,
}

/// Every storage that someone may see, side by side, with how it's doing.
pub async fn index() -> laravel::Result<Page> {
    let access = Clearance::current()?;
    let is_admin = access.role == Role::Admin;
    let mut destinations = BackupDestination::query()
        .order_by(BackupDestination::name)
        .get()
        .await?;
    destinations.retain(|destination| access.may_view_storage(destination.id));
    let storages: Vec<Value> = destinations
        .iter()
        .map(|destination| shown(destination, &access))
        .collect::<laravel::Result<_>>()?;
    // Only admins accept a server's new key and install rclone, and why that failed can name folders of the
    // server...
    let new_host_keys: Vec<u64> = destinations
        .iter()
        .filter(|destination| is_admin && destination.has_new_host_key())
        .map(|destination| destination.id)
        .collect();
    let installation = match is_admin {
        true => rclone_installation().await?,
        false => None,
    };
    let used_by = match is_admin {
        true => Some(used_by().await?),
        false => None,
    };
    let removals = match is_admin {
        true => Some(removals().await?),
        false => None,
    };
    let keys = match is_admin {
        true => Some(keys().await?),
        false => None,
    };
    let has_self_backup = is_admin && SelfBackupPlan::current().await?.is_some();

    Ok(inertia::render(
        "Storages/Index",
        props! {
            storages,
            new_host_keys,
            used_by,
            removals,
            keys,
            has_self_backup,
            "directory" => inertia::lazy(async || -> laravel::Result<_> { Ok(Graph::visible().await?.directory()) }),
            "google_callback" => laravel::url::to(authorization::GOOGLE_CALLBACK),
            "microsoft_callback" => laravel::url::to(authorization::MICROSOFT_CALLBACK),
            "rclone" => inertia::defer(rclone::version),
            "rclone_installation" => installation,
            ssh_key => inertia::optional(SshKey::current),
        },
    ))
}

/// A storage with the folder that someone opened in it. Its files are only shown where everything that is
/// kept there may be looked through, and to whoever was given the storage.
pub async fn show(
    auth: Auth<User>,
    backup_destination: BackupDestination,
    Query(query): Query<FolderQuery>,
) -> laravel::Result<Page> {
    let user = auth.user().await?.ok_or_else(|| laravel::abort(403))?;
    let access = Clearance::current()?;
    let folder = StoragePath::parse(&query.path).ok_or_else(|| laravel::abort(404))?;
    let may_browse = backup_destination.may_be_browsed_by(&access);
    let may_manage = may_browse && access.may_manage_storage(backup_destination.id);
    let storage = shown(&backup_destination, &access)?;
    let (filter, search) = (query.filter.clone(), query.search.clone());
    let path = folder.clone();
    let is_admin = access.role == Role::Admin;
    // Google and Microsoft keep what is deleted in a trash, where S3 and servers don't have one...
    let deletes_to_trash = backup_destination.kind.needs_login();
    let has_new_host_key = is_admin && backup_destination.has_new_host_key();
    let people = match is_admin {
        true => Some(people(&backup_destination).await?),
        false => None,
    };
    let key_count = match is_admin {
        true => {
            BackupKey::query()
                .filter(BackupKey::backup_destination_id.eq(backup_destination.id))
                .filter(BackupKey::storage_name.is_null())
                .count()
                .await?
        }
        false => 0,
    };
    let has_self_backup = is_admin && SelfBackupPlan::current().await?.is_some();
    let copy_targets = match may_browse {
        true => copy_targets(&access).await?,
        false => Vec::new(),
    };
    let (id, seer) = (backup_destination.id, access.clone());

    Ok(inertia::render(
        "Storages/Show",
        props! {
            storage,
            path,
            filter,
            search,
            may_manage,
            is_admin,
            deletes_to_trash,
            has_new_host_key,
            people,
            key_count,
            has_self_backup,
            copy_targets,
            "directory" => inertia::lazy(async || -> laravel::Result<_> { Ok(Graph::visible().await?.directory()) }),
            transfers => inertia::lazy(async move || transfers_seen(&seer, &user, id).await),
            "upload_limit" => upload_limit(),
            "google_callback" => laravel::url::to(authorization::GOOGLE_CALLBACK),
            "microsoft_callback" => laravel::url::to(authorization::MICROSOFT_CALLBACK),
            ssh_key => inertia::optional(SshKey::current),
            listing => inertia::defer(async move || match may_browse {
                true => listing(backup_destination, &access, &folder, &query).await,
                false => Ok(Value::Null),
            }),
        },
    ))
}

pub async fn store(session: Session, Valid(input): Valid<DestinationInput>) -> laravel::Result<Redirect> {
    reject_taken_name(&input.name, None).await?;
    let new = input.destination().await?;
    let destination = save_destination(None, new).await?;

    saved(
        &destination,
        &session,
        lang::get!(":name was added.", name = destination.name),
    )
}

pub async fn update(
    mut backup_destination: BackupDestination,
    session: Session,
    Valid(input): Valid<DestinationInput>,
) -> laravel::Result<Redirect> {
    reject_taken_name(&input.name, Some(backup_destination.id)).await?;
    let is_same = input.kind == backup_destination.kind
        && (input.kind == DestinationKind::Other || input.settings() == backup_destination.settings)
        && input.folder() == backup_destination.folder;

    let keeps_settings = is_same && !input.has_secret();
    let access = input.access();
    let access_needs_login = input.kind.needs_login() && access != backup_destination.access;
    // Until a login worked, there's none to keep...
    let has_login = input.kind.needs_login() && backup_destination.checked_at.is_some();

    if keeps_settings && !(access_needs_login && has_login) {
        relabel_destination(&mut backup_destination, &input.name, access).await?;
        let message = lang::get!(":name was updated.", name = backup_destination.name);

        return if access_needs_login {
            saved(&backup_destination, &session, message)
        } else {
            toast(&message)
        };
    }

    // A place that someone logs in at keeps its login and access until the next login works, whatever changed...
    if has_login {
        let settings = if keeps_settings {
            authorization::as_saved(&backup_destination, access)?
        } else {
            input.destination().await?
        };
        let kept = backup_destination.access;
        relabel_destination(&mut backup_destination, &input.name, kept).await?;

        return authorization::redirect(&backup_destination, &settings, &session);
    }

    let new = input.destination().await?;
    let destination = save_destination(Some(backup_destination), new).await?;

    saved(
        &destination,
        &session,
        lang::get!(":name was updated.", name = destination.name),
    )
}

pub async fn destroy(backup_destination: BackupDestination) -> laravel::Result<Redirect> {
    let name = backup_destination.name.clone();
    delete_destination(backup_destination).await?;

    toast(&lang::get!(":name was removed.", name = name))
}

fn saved(destination: &BackupDestination, session: &Session, message: String) -> laravel::Result<Redirect> {
    if destination.kind.needs_login() {
        authorization::redirect(
            destination,
            &authorization::as_saved(destination, destination.access)?,
            session,
        )
    } else {
        toast(&message)
    }
}

/// A storage as the pages show it, with what this person may do there. Where it is, and what it answered when it
/// failed, can name a server, a login, or its folders, which only the admins who fix it need.
pub(crate) fn shown(destination: &BackupDestination, access: &Clearance) -> laravel::Result<Value> {
    let mut shown = serde_json::to_value(destination)?;
    shown["may_browse"] = json!(destination.may_be_browsed_by(access));
    shown["may_manage"] = json!(access.may_manage_storage(destination.id));
    if access.role != Role::Admin {
        shown["settings"] = json!({});
        shown["folder"] = json!("");
        if destination.failure.is_some() {
            shown["failure"] = json!(out_of_reach());
        }
    }

    Ok(shown)
}

fn out_of_reach() -> String {
    lang::get!("This storage can't be reached right now. Ask an admin to check it.")
}

/// How many keys each storage keeps, the names of the removed storages whose keys are kept, and the
/// fingerprint of each key, which tells which one opens a backup.
pub(crate) async fn keys() -> laravel::Result<Value> {
    let mut counts: BTreeMap<u64, usize> = BTreeMap::new();
    let mut removed: Vec<String> = Vec::new();
    let mut fingerprints: BTreeMap<u64, String> = BTreeMap::new();

    for key in BackupKey::query().get().await? {
        fingerprints.insert(key.id, key.fingerprint);
        match key.storage_name {
            Some(name) if !removed.contains(&name) => removed.push(name),
            Some(_) => {}
            None => *counts.entry(key.backup_destination_id).or_default() += 1,
        }
    }

    Ok(json!({ "counts": counts, "removed": removed, "fingerprints": fingerprints }))
}

/// Everyone besides the admins, who open every storage anyway, with what each may do at this one.
/// The storages that someone may copy into, with the room that they had when they were last checked.
async fn copy_targets(access: &Clearance) -> laravel::Result<Vec<Value>> {
    Ok(BackupDestination::query()
        .order_by(BackupDestination::name)
        .get()
        .await?
        .into_iter()
        .filter(|storage| storage.may_be_browsed_by(access) && access.may_manage_storage(storage.id))
        .map(|storage| json!({ "id": storage.id, "name": storage.name, "free_bytes": storage.free_bytes }))
        .collect())
}

async fn people(destination: &BackupDestination) -> laravel::Result<Vec<Value>> {
    let given: BTreeMap<u64, StorageAbility> = StoragePermission::query()
        .filter(StoragePermission::backup_destination_id.eq(destination.id))
        .get()
        .await?
        .into_iter()
        .map(|permission| (permission.user_id, permission.ability))
        .collect();
    let users = User::query()
        .filter(User::role.ne(Role::Admin))
        .order_by(User::name)
        .get()
        .await?;

    Ok(users
        .into_iter()
        .map(|user| {
            // A viewer only ever looks, whatever they were given before they became one...
            let ability = given.get(&user.id).map(|&ability| match user.role {
                Role::Viewer => StorageAbility::View,
                _ => ability,
            });

            json!({ "id": user.id, "name": user.name, "email": user.email, "role": user.role, "ability": ability })
        })
        .collect())
}

/// What each storage keeps the backups or the second copies of, which have to move before the storage may be removed.
async fn used_by() -> laravel::Result<BTreeMap<u64, Vec<String>>> {
    let graph = Graph::visible().await?;
    let mut used_by: BTreeMap<u64, Vec<String>> = BTreeMap::new();

    let mut use_at = |first: u64, second: Option<u64>, name: &str| {
        for storage in [Some(first), second].into_iter().flatten() {
            used_by.entry(storage).or_default().push(name.to_owned());
        }
    };

    for plan in &graph.backup_plans {
        if let Some(store) = graph.find::<DataStore>(plan.data_store_id) {
            use_at(plan.backup_destination_id, plan.copy_destination_id, &store.name);
        }
    }
    if let Some(plan) = SelfBackupPlan::current().await? {
        use_at(plan.backup_destination_id, plan.copy_destination_id, "Layer8");
    }

    Ok(used_by)
}

/// One page of what is in a folder, or of what a search below it found, or why it couldn't be read. Only an admin
/// is told that in the words of the storage.
async fn listing(
    destination: BackupDestination,
    access: &Clearance,
    folder: &StoragePath,
    query: &FolderQuery,
) -> laravel::Result<Value> {
    let may_manage = access.may_manage_storage(destination.id);
    let failed = |failure: String| match access.role {
        Role::Admin => json!({ "failure": failure }),
        _ => json!({ "failure": out_of_reach() }),
    };
    let mut files = match Files::open(destination, access).await? {
        Ok(files) => files,
        Err(failure) => return Ok(failed(failure)),
    };

    if let Some(words) = query.search.as_deref().filter(|words| !words.trim().is_empty()) {
        return Ok(match files.search(folder, words.trim()).await? {
            Ok(found) => json!({ "entries": found.entries, "is_complete": found.is_complete }),
            Err(failure) => failed(failure),
        });
    }

    let (mut entries, exists) = match files.list(folder).await? {
        Ok(Some(entries)) => (entries, true),
        Ok(None) => (Vec::new(), false),
        Err(failure) => return Ok(failed(failure)),
    };
    // A storage that nothing was kept at yet has no folder to start from, until the first file makes it...
    let may_upload = may_manage && (exists || folder.is_root()) && !files.is_backup_folder(folder);
    if let Some(words) = query.filter.as_deref().map(str::to_lowercase) {
        entries.retain(|entry| entry.name.to_lowercase().contains(words.trim()));
    }
    entries.sort_by_cached_key(|entry| (!entry.is_folder, entry.name.to_lowercase()));
    let pages = entries.len().div_ceil(PER_PAGE).max(1);
    let page = query.page.clamp(1, pages);
    let total = entries.len();
    let entries: Vec<_> = entries.into_iter().skip((page - 1) * PER_PAGE).take(PER_PAGE).collect();

    Ok(json!({ "entries": entries, "total": total, "page": page, "pages": pages, "may_upload": may_upload }))
}

async fn reject_taken_name(name: &str, own_id: Option<u64>) -> laravel::Result<()> {
    let known = BackupDestination::query()
        .filter(BackupDestination::name.eq(name))
        .first()
        .await?;

    if known.is_some_and(|known| Some(known.id) != own_id) {
        invalid!(name => lang::get!("There's already a destination with this name."));
    }

    Ok(())
}

impl DestinationInput {
    async fn destination(&self) -> laravel::Result<NewDestination> {
        Ok(NewDestination {
            name: self.name.clone(),
            kind: self.kind,
            access: self.access(),
            settings: self.settings(),
            config: self.config().await?,
            folder: self.folder(),
        })
    }

    /// What may be shown again when someone changes this.
    fn settings(&self) -> Value {
        match self.kind {
            DestinationKind::Drive | DestinationKind::Onedrive => json!({ "client_id": self.client_id }),
            DestinationKind::S3 => json!({
                "endpoint": self.endpoint(),
                "region": self.region,
                "access_key_id": self.access_key_id,
            }),
            DestinationKind::Sftp => json!({ "host": self.host, "port": self.port, "username": self.username }),
            DestinationKind::Ftp => json!({
                "host": self.host,
                "port": self.port,
                "username": self.username,
                "uses_tls": self.uses_tls(),
            }),
            DestinationKind::Other => {
                let sections = rclone::sections(self.config.as_deref().unwrap_or_default());
                let name = rclone::remote_name(self.config.as_deref().unwrap_or_default());
                let kind = name.and_then(|name| sections.get(&name)?.get("type").cloned());

                json!({ "type": kind })
            }
        }
    }

    fn has_secret(&self) -> bool {
        [
            &self.secret_access_key,
            &self.password,
            &self.client_secret,
            &self.config,
        ]
        .iter()
        .any(|secret| secret.is_some())
    }

    fn access(&self) -> Access {
        self.access.unwrap_or_default()
    }

    fn folder(&self) -> String {
        self.folder
            .as_deref()
            .unwrap_or_default()
            .trim_end_matches('/')
            .to_owned()
    }

    /// Without it, the password is sent in the open.
    fn uses_tls(&self) -> bool {
        self.uses_tls.unwrap_or(true)
    }

    fn endpoint(&self) -> String {
        let endpoint = self.endpoint.as_deref().unwrap_or_default().trim_end_matches('/');

        if endpoint.contains("://") {
            endpoint.to_owned()
        } else {
            format!("https://{endpoint}")
        }
    }

    async fn config(&self) -> laravel::Result<String> {
        match self.kind {
            DestinationKind::Drive => {
                let client_id = required(&self.client_id, "client_id", "client ID")?;
                let secret = required(&self.client_secret, "client_secret", "client secret")?;

                Ok(rclone::section(
                    REMOTE,
                    &[
                        ("type", "drive"),
                        ("scope", authorization::drive_scope(self.access())),
                        ("client_id", client_id),
                        ("client_secret", secret),
                    ],
                ))
            }
            DestinationKind::Onedrive => {
                let client_id = required(&self.client_id, "client_id", "client ID")?;
                let secret = required(&self.client_secret, "client_secret", "client secret")?;
                let tenant = &laravel::config().social.microsoft_tenant;
                // An organization that only lets its own accounts in also renews their logins itself...
                let token_url = match tenant.as_str() {
                    "common" => String::new(),
                    tenant => format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token"),
                };

                Ok(rclone::section(
                    REMOTE,
                    &[
                        ("type", "onedrive"),
                        ("client_id", client_id),
                        ("client_secret", secret),
                        ("access_scopes", authorization::onedrive_scopes(self.access())),
                        ("token_url", &token_url),
                    ],
                ))
            }
            DestinationKind::S3 => {
                let secret = required(&self.secret_access_key, "secret_access_key", "secret access key")?;
                required(&self.folder, "folder", "bucket")?;
                let endpoint = self.endpoint();
                let is_cloudflare = endpoint.ends_with(".r2.cloudflarestorage.com");
                let region = self.region.as_deref().unwrap_or_default();

                Ok(rclone::section(
                    REMOTE,
                    &[
                        ("type", "s3"),
                        ("provider", if is_cloudflare { "Cloudflare" } else { "Other" }),
                        ("endpoint", &endpoint),
                        ("region", if is_cloudflare { "auto" } else { region }),
                        ("access_key_id", self.access_key_id.as_deref().unwrap_or_default()),
                        ("secret_access_key", secret),
                        // A key for one bucket isn't allowed to look for others...
                        ("no_check_bucket", "true"),
                    ],
                ))
            }
            DestinationKind::Sftp => {
                let (host, port, username) = self.login()?;
                let password = self.obscured_password().await?;
                let key = match password {
                    Some(_) => String::new(),
                    None => SshKey::current().await?.decrypted()?.trim_end().replace('\n', r"\n"),
                };

                Ok(rclone::section(
                    REMOTE,
                    &[
                        ("type", "sftp"),
                        ("host", host),
                        ("port", &port),
                        ("user", username),
                        ("pass", password.as_deref().unwrap_or_default()),
                        ("key_pem", &key),
                    ],
                ))
            }
            DestinationKind::Ftp => {
                let (host, port, username) = self.login()?;
                required(&self.password, "password", "password")?;
                let password = self.obscured_password().await?.unwrap_or_default();

                Ok(rclone::section(
                    REMOTE,
                    &[
                        ("type", "ftp"),
                        ("host", host),
                        ("port", &port),
                        ("user", username),
                        ("pass", &password),
                        ("explicit_tls", if self.uses_tls() { "true" } else { "false" }),
                    ],
                ))
            }
            DestinationKind::Other => {
                let config = required(&self.config, "config", "settings")?;
                let config = match rclone::normalize(config).await {
                    Ok(config) => config,
                    Err(failure) => invalid!(config => failure),
                };

                if rclone::remote_name(&config).is_none() {
                    invalid!(config => lang::get!("Paste the settings of one place, starting with its name between [ and ]."));
                }

                if rclone::is_unsafe(&config) {
                    invalid!(config => lang::get!("Settings that run programs on this computer aren't allowed."));
                }
                if rclone::leads_to_an_unnamed_place(&config) {
                    invalid!(config => lang::get!("Give the place that remote or upstreams leads to a section of its own, with a name of two letters or more, such as remote = nas:folder. Where a place written into the value lies can't be told, and so neither can the backups behind it."));
                }

                Ok(config)
            }
        }
    }

    fn login(&self) -> laravel::Result<(&str, String, &str)> {
        let host = required(&self.host, "host", "address")?;
        let username = required(&self.username, "username", "username")?;
        let port = self.port.map(|port| port.to_string()).unwrap_or_default();

        Ok((host, port, username))
    }

    async fn obscured_password(&self) -> laravel::Result<Option<String>> {
        let Some(password) = &self.password else {
            return Ok(None);
        };

        match rclone::obscure(password).await {
            Ok(password) => Ok(Some(password)),
            Err(failure) => invalid!(destination => failure),
        }
    }
}

fn required<'a>(value: &'a Option<String>, field: &str, label: &str) -> laravel::Result<&'a str> {
    match value {
        Some(value) => Ok(value),
        None => {
            invalid!(field.to_string() => lang::get!("The :label is needed.", label = lang::get!(label)));
        }
    }
}
