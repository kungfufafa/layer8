//! Where `rclone` really is when it looks at a folder, worked out from the settings, so that two storages that
//! reach one folder are known to, whatever their kind and however their settings spell it.

use super::{Sections, remote_name, sections};

/// How deep settings may lead from one place to another, such as an alias of an alias.
const MAX_STEPS: usize = 8;

/// Places that join others, whose folders can be anywhere at any of them.
const JOINING: [&str; 2] = ["union", "combine"];

/// A folder as `rclone` reaches it: at which computer or account, through which service there, from where, and
/// by which names from there. Names are in lower case, because Drive, OneDrive, and servers on Windows don't tell
/// `Web-1` from `web-1`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub host: Host,
    service: String,
    base: Base,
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

    /// How this place lies to another one, or `None` when they're apart for certain. `same_computer` tells whether
    /// two names are of one computer, or `None` when it can't tell.
    pub fn alignment(&self, other: &Place, same_computer: impl Fn(&str, &str) -> Option<bool>) -> Option<Alignment> {
        let may_be_same = match (&self.host, &other.host) {
            (Host::Unknown, _) | (_, Host::Unknown) => return Some(Alignment::Unknown),
            (Host::Computer(one), Host::Computer(other)) => same_computer(one, other) != Some(false),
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
                let mut place = reach(sections, inner, &joined(inner_path, path), steps + 1);
                if kind != "alias" {
                    place.service = format!("{}+{kind}", place.service);
                }

                place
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
                base: if is_absolute { Base::Root } else { Base::Home(user) },
                names,
            }
        }
        "s3" => match setting("endpoint").and_then(address) {
            Some((host, port)) if !host.ends_with("amazonaws.com") => Place {
                service: format!("s3:{host}:{port}"),
                host: Host::Computer(host),
                base: Base::Root,
                names,
            },
            // Every bucket at Amazon has a name of its own, wherever it's asked for...
            _ => Place {
                host: Host::Account("s3:amazon".to_owned()),
                service: "s3".to_owned(),
                base: Base::Root,
                names,
            },
        },
        "local" => Place {
            host: Host::Computer(computer("localhost")),
            service: "local".to_owned(),
            base: Base::Root,
            names: names_of(&path.replace('\\', "/")),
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
                names: [url_names(setting("url").unwrap_or_default()), names].concat(),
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
                    names,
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
        names: names_of(path),
    }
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
