//! Copies folders, files, and Docker volumes of a server into one archive, and unpacks one into a new folder. Every
//! path, pattern, and name goes into the scripts as a quoted value, never as shell text.

use laravel::lang;

use crate::models::SyncFailure;
use crate::support::ssh::{self, NOT_CONNECTED, quote};

/// Runs a script as root where Layer8 may, because the files of a server belong to many users, and as the user
/// that it logs in as otherwise.
const AS_ROOT: &str = r#"
script=@script
if [ "$(id -u)" = 0 ]; then exec sh -c "$script"; fi
if sudo -n true 2>/dev/null; then exec sudo -n sh -c "$script"; fi
exec sh -c "$script"
"#;

const TOOLS: &str = r#"export LC_ALL=C PATH="$PATH:/usr/local/bin:/usr/sbin:/sbin"
"#;

/// Finds the folder that Docker keeps a volume in, which is read as it lies there, without starting a container.
const VOLUME: &str = r#"
if ! command -v docker >/dev/null 2>&1; then echo 'layer8: no docker' >&2; exit 3; fi
base=$(docker volume inspect --format '{{.Mountpoint}}' -- @volume) || exit 3
"#;

/// Prints the archive, and writes how many entries it holds as `layer8-entries` next to what tar says. tar lists
/// each entry after `block` and its place, which tells them apart from what it says, without reopening any output
/// by name. tar ends with 1 when a file changed while it was read, which is no failure.
const ARCHIVE: &str = r#"
cd -- "$base" || exit 3
exec 3>&1
status=$({ { tar -c -z -v -R -f - @options 2>&1 >&3 3>&-; echo $? >&4; } | awk '/^block [0-9]+: /{n++; next} {print} END{print "layer8-entries " n+0}' >&2; } 4>&1)
if [ "$status" = 1 ]; then exit 0; fi
exit "$status"
"#;

/// Unpacks what it's fed into a folder that it makes, and prints how many entries that gave. tar keeps whatever
/// is there, leaves out names with `..`, and makes links that point elsewhere last, so that nothing lands outside.
/// The folder goes again when that fails.
const RESTORE: &str = r#"
target=@folder
if [ -e "$target" ] || [ -L "$target" ]; then echo 'layer8: the folder exists' >&2; exit 3; fi
mkdir -p -- "$(dirname -- "$target")" && mkdir -- "$target" || exit 3
exec 3>&1
status=$({ { tar -x -z -v -k -f - -C "$target"; echo $? >&4; } | wc -l >&3; } 4>&1)
if [ "$status" != 0 ]; then rm -rf -- "$target"; fi
exit "$status"
"#;

/// Reads the whole archive that it's fed, and prints how many entries it holds.
pub const COUNT_SCRIPT: &str = r#"
exec 3>&1
status=$({ { tar -t -z -f -; echo $? >&4; } | wc -l >&3; } 4>&1)
exit "$status"
"#;

const ENTRIES: &str = "layer8-entries ";

/// What tar says about a file that it read while it changed, so that the archive holds it as it was halfway.
const CHANGED: [&str; 3] = [
    "file changed as we read it",
    "File removed before we read it",
    "File shrank by",
];

/// How many of the names that tar complains about are listed.
const NAMED: usize = 5;

/// The script that prints an archive of folders and files of a server, as the user that Layer8 logs in as.
pub fn paths_archive_script(paths: &[String], leave_out: &[String]) -> String {
    let names: Vec<String> = paths.iter().map(|path| inside_root(path)).collect();

    archive("base=/", &names, leave_out)
}

/// The script that prints an archive of a Docker volume.
pub fn volume_archive_script(name: &str) -> String {
    archive(&VOLUME.replace("@volume", &quote(name)), &[".".to_owned()], &[])
}

fn archive(locate: &str, names: &[String], leave_out: &[String]) -> String {
    let options: Vec<String> = leave_out
        .iter()
        .map(|pattern| quote(&format!("--exclude={}", pattern.trim_start_matches('/'))))
        .chain(["--".to_owned()])
        .chain(names.iter().map(|name| quote(name)))
        .collect();

    format!("{TOOLS}{locate}{}", ARCHIVE.replace("@options", &options.join(" ")))
}

/// The script that unpacks the archive that it's fed into a new folder.
pub fn unpack_script(folder: &str) -> String {
    format!("{TOOLS}{}", RESTORE.replace("@folder", &quote(folder)))
}

/// Runs a script on a server as root where Layer8 may.
pub fn as_root(script: &str) -> String {
    format!("{{\n{}\n}}", AS_ROOT.replace("@script", &quote(script)))
}

/// How many entries an archive holds, as its script wrote.
pub fn entries(said: &str) -> Option<u64> {
    said.lines()
        .find_map(|line| line.strip_prefix(ENTRIES)?.trim().parse().ok())
}

/// Says which files changed while they were read, which the archive may hold halfway.
pub fn remark(said: &str) -> Option<String> {
    let changed: Vec<String> = said
        .lines()
        .filter_map(|line| {
            let (name, why) = line.strip_prefix("tar: ")?.rsplit_once(": ")?;
            CHANGED
                .iter()
                .any(|changed| why.starts_with(changed))
                .then(|| shown(name))
        })
        .collect();

    (!changed.is_empty()).then(|| {
        lang::get!(
            "These changed while they were read, so the backup may hold them halfway: :names.",
            names = listed(&changed)
        )
    })
}

/// Puts in words why an archive couldn't be made, read, or unpacked, from how its script ended and what it said.
pub fn archive_failure(status: Option<i32>, said: &str, server: &str) -> String {
    let refused = |reason: &str| -> Vec<String> {
        said.lines()
            .filter_map(|line| {
                let (name, why) = line.strip_prefix("tar: ")?.rsplit_once(": Cannot ")?;
                why.ends_with(reason).then(|| shown(name))
            })
            .collect()
    };
    let missing = refused("No such file or directory");
    let unreadable = refused("Permission denied");

    if status == Some(NOT_CONNECTED) {
        return match ssh::failure(said) {
            SyncFailure::Unreachable => lang::get!(
                ":server couldn't be reached, or the connection to it broke off. Check that it's on, then try again.",
                server = server
            ),
            failure => failure.explain_server(server),
        };
    }

    if said.contains("layer8: no docker") {
        lang::get!("Docker isn't installed on :server.", server = server)
    } else if said.to_lowercase().contains("no such volume") {
        lang::get!(
            "This Docker volume doesn't exist on :server. Check the name of the volume.",
            server = server
        )
    } else if said.contains("layer8: the folder exists") {
        lang::get!(
            "That folder already exists on :server. Pick a folder that doesn't exist yet.",
            server = server
        )
    } else if said.contains("No space left on device") {
        lang::get!(
            "There's no room left on :server. Free some space, or pick another folder or server.",
            server = server
        )
    } else if !missing.is_empty() {
        lang::get!(
            ":paths doesn't exist on :server. Fix the paths of the plan.",
            paths = listed(&missing),
            server = server
        )
    } else if !unreadable.is_empty() || said.contains("Permission denied") || said.contains("Docker daemon socket") {
        lang::get!(
            "Layer8 isn't allowed to do this on :server. Let it log in as root, or let its user run sudo without a password.",
            server = server
        )
    } else {
        tar_failure(said)
    }
}

/// Puts in words why tar couldn't make sense of an archive, followed by its own.
pub fn tar_failure(said: &str) -> String {
    if said.contains("Unexpected EOF in archive") || said.contains("unexpected end of file") {
        return lang::get!("The archive ends too soon, so it's damaged or wasn't kept whole.");
    }

    let detail = said
        .lines()
        .rfind(|line| !line.trim().is_empty() && !line.starts_with(ENTRIES))
        .unwrap_or_default();
    let detail: String = detail.trim().chars().take(300).collect();

    lang::get!("tar stopped with an error (:detail).", detail = detail)
}

/// The name of a path inside an archive of `/`, which tar would otherwise warn about.
fn inside_root(path: &str) -> String {
    match path.trim_start_matches('/') {
        "" => ".".to_owned(),
        name => name.to_owned(),
    }
}

/// A name as tar wrote it, as a person knows it: from `/`, or from the top of a volume.
fn shown(name: &str) -> String {
    match name.strip_prefix("./") {
        Some(inside) => inside.to_owned(),
        None => format!("/{name}"),
    }
}

fn listed(names: &[String]) -> String {
    let first = names[..names.len().min(NAMED)].join(", ");

    match names.len().saturating_sub(NAMED) {
        0 => first,
        more => lang::get!(":names, and :count more", names = first, count = more),
    }
}
