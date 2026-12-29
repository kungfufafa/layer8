//! Where `rclone` really is when it looks at a folder, worked out from the settings, so that two storages that
//! reach one folder are known to, whatever their kind and however their settings spell it.

use std::collections::{BTreeMap, BTreeSet};

use super::{Sections, remote_name, sections};

/// How deep settings may lead from one place to another, such as an alias of an alias.
const MAX_STEPS: usize = 8;

/// Places that join others, whose folders can be anywhere at any of them.
const JOINING: [&str; 2] = ["union", "combine"];

/// What leads to another place and keeps the names there as they are. Anything else that leads to another place,
/// a new kind of `rclone` too, may change them on the way, as crypt does.
const KEEPS_NAMES: [&str; 3] = ["alias", "hasher", "cache"];

/// A folder as `rclone` reaches it: at which computer or account, through which service there, from where, and
/// by which names from there. Names are in lower case, because Drive, OneDrive, and servers on Windows don't tell
/// `Web-1` from `web-1`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub host: Host,
    service: String,
    base: Base,
    login: Option<String>,
    /// Where something on the way changes names, these end at the folder that it keeps its files in.
    pub names: Vec<String>,
    /// The keys that a server reached over SSH is pinned to, which tell it from others whatever it's called, or
    /// `None` for a place that isn't reached over SSH.
    keys: Option<BTreeSet<String>>,
    pub through: Option<Through>,
}

/// What changes names on the way to a place, such as rclone crypt, and the names as they're seen through it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Through {
    /// What changes them, with its settings, so that two places that change them alike are known.
    changes: String,
    pub names: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Host {
    /// A computer, by the name or address that the settings give it.
    Computer(String),
    /// An account at a service on the internet, by what the settings tell of it, which may not tell two apart.
    Account(String),
    /// What the settings don't let anyone work out, such as several places joined into one.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Base {
    /// The root of the computer or the account.
    Root,
    /// Where the login of this user starts, somewhere below the root.
    Home(String),
    /// A folder known only by its id, somewhere below the root.
    Folder(String),
}

/// How the start of one place lies to the start of another that may be on the same computer or account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alignment {
    /// Both start at the same folder.
    Same,
    /// The first starts at or above the second, at a depth that isn't known, such as the root of a server
    /// and the home of a login there.
    Above,
    /// The first starts at or below the second.
    Below,
    /// Wherever, because they are reached through different services or start at folders that can't be compared.
    Unknown,
}

impl Place {
    /// Where `rclone` is at `path` of the place that `config` describes, which is what comes after its name and the
    /// colon.
    pub fn of(config: &str, path: &str) -> Self {
        match remote_name(config) {
            Some(name) => reach(&sections(config), &name, path, 0),
            None => unknown(path),
        }
    }

    /// Whether names here are the names there, because nothing on the way changes them or both change them alike
    /// from one folder.
    pub fn reads_like(&self, other: &Place) -> bool {
        match (&self.through, &other.through) {
            (None, None) => true,
            (Some(mine), Some(theirs)) => mine.changes == theirs.changes && self.names == other.names,
            _ => false,
        }
    }

    pub fn has_unnamed_root(&self) -> bool {
        matches!(&self.host, Host::Account(account) if account.ends_with(':')) && self.base == Base::Root
    }

    pub fn may_share_root(&self, other: &Place) -> bool {
        self.login.is_some()
            && self.login == other.login
            && matches!(
                (&self.base, &other.base),
                (Base::Root, Base::Home(_)) | (Base::Home(_), Base::Root)
            )
    }

    pub fn shares_host(&self, other: &Place, same_address: impl Fn(&str, &str) -> bool) -> bool {
        match (&self.host, &other.host) {
            (Host::Computer(one), Host::Computer(two)) => {
                one == two
                    || self
                        .keys
                        .as_ref()
                        .zip(other.keys.as_ref())
                        .is_some_and(|(mine, theirs)| !mine.is_disjoint(theirs))
                    || same_address(one, two)
            }
            (Host::Account(one), Host::Account(two)) => one == two,
            _ => false,
        }
    }

    /// How this place lies to another one, or `None` when they're apart for certain. `same_address` tells whether
    /// the addresses of two names overlap, or `None` when it can't tell.
    pub fn alignment(&self, other: &Place, same_address: impl Fn(&str, &str) -> Option<bool>) -> Option<Alignment> {
        let may_be_same = match (&self.host, &other.host) {
            (Host::Unknown, _) | (_, Host::Unknown) => return Some(Alignment::Unknown),
            (Host::Computer(one), Host::Computer(two)) => match (&self.keys, &other.keys) {
                _ if one == two => true,
                (Some(mine), Some(theirs)) => is_maybe_one_server(mine, theirs),
                _ => same_address(one, two) != Some(false),
            },
            (Host::Account(one), Host::Account(other)) => one == other,
            _ => false,
        };

        if !may_be_same {
            return None;
        }
        if self.service != other.service {
            return Some(Alignment::Unknown);
        }

        Some(match (&self.base, &other.base) {
            (one, other) if one == other => Alignment::Same,
            (Base::Root, _) => Alignment::Above,
            (_, Base::Root) => Alignment::Below,
            _ => Alignment::Unknown,
        })
    }

    pub fn is_known_same_host(&self, other: &Place, same_address: impl Fn(&str, &str) -> Option<bool>) -> bool {
        match (&self.host, &other.host) {
            (Host::Computer(one), Host::Computer(two)) => {
                one == two
                    || matches!((&self.keys, &other.keys), (Some(mine), Some(theirs)) if !mine.is_disjoint(theirs))
                    || same_address(one, two) == Some(true)
            }
            (Host::Account(one), Host::Account(other)) => one == other && tells_accounts_apart(one),
            _ => false,
        }
    }
}

fn tells_accounts_apart(account: &str) -> bool {
    account.split_once(':').is_some_and(|(_, rest)| !rest.is_empty())
}

fn reach(sections: &Sections, name: &str, path: &str, steps: usize) -> Place {
    let Some(settings) = sections.get(name) else {
        return unknown(path);
    };
    let setting = |key: &str| {
        settings
            .get(key)
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
    };
    let kind = setting("type").unwrap_or_default().to_lowercase();

    // An alias, or something that changes how files are kept, such as encrypting them, at another place...
    if let Some(remote) = setting("remote")
        && !JOINING.contains(&kind.as_str())
    {
        return match remote.split_once(':') {
            Some((inner, inner_path)) if inner.len() > 1 && steps < MAX_STEPS => {
                match KEEPS_NAMES.contains(&kind.as_str()) {
                    true => reach(sections, inner, &joined(inner_path, path), steps + 1),
                    false => changed(reach(sections, inner, inner_path, steps + 1), &kind, settings, path),
                }
            }
            // A folder of this computer, or a place described in the value itself...
            _ => unknown(path),
        };
    }

    let names = names_of(path);
    let is_absolute = path.starts_with('/');

    match kind.as_str() {
        "sftp" | "ftp" => {
            let is_implicit_tls = setting("tls").is_some_and(|tls| tls == "true");
            let port = match (setting("port"), kind.as_str(), is_implicit_tls) {
                (Some(port), _, _) => port.to_owned(),
                (None, "sftp", _) => "22".to_owned(),
                (None, _, true) => "990".to_owned(),
                (None, _, false) => "21".to_owned(),
            };
            let user = setting("user").unwrap_or_default().to_owned();

            Place {
                host: Host::Computer(computer(setting("host").unwrap_or_default())),
                service: format!("{kind}:{port}"),
                base: if is_absolute {
                    Base::Root
                } else {
                    Base::Home(user.clone())
                },
                login: Some(user),
                names,
                keys: (kind == "sftp").then(|| pinned(setting("host_keys").unwrap_or_default())),
                through: None,
            }
        }
        "s3" => match setting("endpoint").and_then(address) {
            Some((host, port)) if !host.ends_with("amazonaws.com") => Place {
                service: format!("s3:{host}:{port}"),
                host: Host::Computer(host),
                base: Base::Root,
                login: None,
                names,
                keys: None,
                through: None,
            },
            // Every bucket at Amazon has a name of its own, wherever it's asked for...
            _ => Place {
                host: Host::Account("s3:amazon".to_owned()),
                service: "s3".to_owned(),
                base: Base::Root,
                login: None,
                names,
                keys: None,
                through: None,
            },
        },
        "local" => Place {
            host: Host::Computer(computer("localhost")),
            service: "local".to_owned(),
            base: Base::Root,
            login: None,
            names: names_of(&path.replace('\\', "/")),
            keys: None,
            through: None,
        },
        kind if JOINING.contains(&kind) => unknown(path),
        kind => match ["url", "endpoint", "host"]
            .into_iter()
            .find_map(|key| setting(key).and_then(address))
        {
            Some((host, port)) => Place {
                service: format!("{kind}:{host}:{port}"),
                host: Host::Computer(host),
                base: Base::Root,
                login: None,
                names: [url_names(setting("url").unwrap_or_default()), names].concat(),
                keys: None,
                through: None,
            },
            None => {
                let account = ["drive_id", "team_drive"]
                    .into_iter()
                    .find_map(setting)
                    .unwrap_or_default();

                Place {
                    host: Host::Account(format!("{kind}:{account}")),
                    service: kind.to_owned(),
                    base: setting("root_folder_id").map_or(Base::Root, |id| Base::Folder(id.to_owned())),
                    login: None,
                    names,
                    keys: None,
                    through: None,
                }
            }
        },
    }
}

fn unknown(path: &str) -> Place {
    Place {
        host: Host::Unknown,
        service: String::new(),
        base: Base::Root,
        login: None,
        names: names_of(path),
        keys: None,
        through: None,
    }
}

/// The place that something reaches when it changes the names on the way, where `path` is below it, which also
/// works through something else that changes them. Where the place below can't be worked out, neither can this.
fn changed(place: Place, kind: &str, settings: &BTreeMap<String, String>, path: &str) -> Place {
    if place.host == Host::Unknown {
        return unknown(path);
    }

    let own: Vec<String> = settings
        .iter()
        .filter(|(key, _)| *key != "remote")
        .map(|(key, value)| format!("{key}={}", value.trim()))
        .collect();
    let below = place
        .through
        .as_ref()
        .map(|through| format!("{}/{}", through.changes, through.names.join("/")))
        .unwrap_or_default();

    Place {
        through: Some(Through {
            changes: format!("{kind}[{}]>{below}", own.join(",")),
            names: names_of(path),
        }),
        ..place
    }
}

/// The keys that `host_keys` pins, each as its type and the key, such as `ssh-ed25519 AAAA...`.
fn pinned(host_keys: &str) -> BTreeSet<String> {
    host_keys
        .split(',')
        .map(|key| key.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|key| !key.is_empty())
        .collect()
}

/// Whether two servers reached over SSH may be one. The same key is one server whatever its names, and two keys of
/// one type are two. Keys of other types, or none, don't tell, and then they may be one, such as a NAS by its private
/// and its public address.
fn is_maybe_one_server(mine: &BTreeSet<String>, theirs: &BTreeSet<String>) -> bool {
    let types = |keys: &BTreeSet<String>| -> BTreeSet<String> {
        keys.iter()
            .filter_map(|key| key.split(' ').next().map(str::to_owned))
            .collect()
    };

    !mine.is_disjoint(theirs) || types(mine).is_disjoint(&types(theirs))
}

/// The names of a path as `rclone` goes there, which skips `.` and empty names and goes up for `..`.
pub fn names_of(path: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();

    for name in path.split('/') {
        match name {
            "" | "." => {}
            ".." => {
                names.pop();
            }
            name => names.push(name.to_lowercase()),
        }
    }

    names
}

/// A path at another place that a path of this one leads to, the way that `rclone` joins them.
fn joined(base: &str, path: &str) -> String {
    match base {
        "" => path.to_owned(),
        base => format!("{}/{}", base.trim_end_matches('/'), path.trim_start_matches('/')),
    }
}

/// A computer by its name, where every name of this computer itself is one.
fn computer(name: &str) -> String {
    let name = name
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    let name = name.to_lowercase();
    let is_loopback = name
        .parse::<std::net::IpAddr>()
        .is_ok_and(|address| address.is_loopback());

    match is_loopback {
        true => "localhost".to_owned(),
        false => name,
    }
}

/// The computer and port of an address such as `https://files.example:8443/dav`.
fn address(value: &str) -> Option<(String, u16)> {
    let with_scheme = match value.contains("://") {
        true => value.to_owned(),
        false => format!("https://{value}"),
    };
    let url = url::Url::parse(&with_scheme).ok()?;

    Some((computer(url.host_str()?), url.port_or_known_default()?))
}

fn url_names(value: &str) -> Vec<String> {
    url::Url::parse(value)
        .map(|url| names_of(url.path()))
        .unwrap_or_default()
}
