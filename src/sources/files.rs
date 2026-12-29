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

/// What the scripts need on a server. Other tars, such as bsdtar and BusyBox's, read the options differently, and
/// would leave an archive that looks whole.
const TOOLS: &str = r#"export LC_ALL=C PATH="$PATH:/usr/local/bin:/usr/sbin:/sbin"
case $(tar --version 2>/dev/null) in *'GNU tar'*) ;; *) echo 'layer8: no GNU tar' >&2; exit 3 ;; esac
nl='
'
"#;

/// Finds the folder that Docker keeps a volume in, which is read as it lies there, without starting a container.
/// A volume of another driver, or with options such as NFS or a bind, is mounted there only while a container
/// uses it.
const VOLUME: &str = r#"
if ! command -v docker >/dev/null 2>&1; then echo 'layer8: no docker' >&2; exit 3; fi
found=$(docker volume inspect --format '{{.Driver}} {{json .Options}}
{{.Mountpoint}}' -- @volume) || exit 3
case $found in *"$nl"/*) base=${found#*"$nl"} ;; *) base= ;; esac
if [ -z "$base" ] || [ ! -d "$base" ]; then echo 'layer8: the volume has no folder' >&2; exit 3; fi
case ${found%%"$nl"*} in
  'local null' | 'local {}') ;;
  *) if ! awk -v at="$base" '$2 == at { found = 1 } END { exit !found }' /proc/mounts; then
       echo 'layer8: the volume is not mounted' >&2; exit 3
     fi ;;
esac
"#;

/// Prints the archive, and writes how many entries it holds as `layer8-entries` next to what tar says. tar lists
/// each entry after `block` and its place, which tells them apart from what it says, without reopening any output
/// by name. tar ends with 1 when a file changed while it was read, which is no failure when it says so. An
/// archive of folders alone holds nothing that a plan means, such as when a disk isn't mounted, and fails as one
/// of nothing does: tar lists a folder with a slash at its end.
///
/// A named path that is a link is followed, to a folder or a file, and lies in the archive under the name that
/// was given, with what is left out under it. Links inside stay links. tar drops a slash at the end of a name, so
/// it reads what the link leads to from the folder that holds that, and renames it. tar refuses a folder to read
/// from after the last name, so the folder of the other names only comes before one, which it doesn't when every
/// path is a link.
const ARCHIVE: &str = r#"
cd -- "$base" || exit 3
seen=$nl
set --
for name in @names; do
  if [ ! -L "$name" ] || [ ! -e "$name" ]; then continue; fi
  real=$(readlink -f -- "$name") || exit 3
  case $real in /|/proc|/proc/*|/sys|/sys/*|/dev|/dev/*) echo 'layer8: a link to what is not kept' >&2; exit 3 ;; esac
  file=${real##*/}
  case $name$file in *"$nl"*) echo 'layer8: a link with a line break' >&2; exit 3 ;; esac
  case $seen in *"$nl$file$nl"*) echo 'layer8: links to one name' >&2; exit 3 ;; esac
  seen=$seen$file$nl
  pattern=$(printf '%s\n' "$file" | sed 's/[][\.*^$/]/\\&/g')
  given=$(printf '%s\n' "$name" | sed 's/[\&/]/\\&/g')
  set -- "$@" "--transform=s/^\\.\\/$pattern\\(\\/.*\\)*\$/$given\\1/S"
  for left in @patterns; do
    case $left in "$name"/*) set -- "$@" "--exclude=./$file/${left#"$name"/}" ;; esac
  done
  set -- "$@" -C "${real%/*}/" "./$file"
done
named=
for name in @names; do
  if [ -L "$name" ] && [ -e "$name" ]; then continue; fi
  if [ -z "$named" ]; then set -- "$@" -C "$base" --; named=1; fi
  if [ -L "$name" ]; then name=$name/.; fi
  set -- "$@" "$name"
done
exec 3>&1
{ tar -c -z -v -R -f - @leave_out "$@" 2>&1 >&3 3>&-; echo "layer8-status $?"; } | awk '
/^block [0-9]+: / { entries++; if (!/\/$/) things++; next }
/^layer8-status / { status = $2; next }
/: file changed as we read it$|: File removed before we read it$|: File shrank by / { changed = 1 }
{ print }
END {
  print "layer8-entries " entries + 0
  if (status == "") exit 3
  if (status == 1 && changed) status = 0
  if (status == 0 && entries == 0) { print "layer8: nothing to archive"; exit 3 }
  if (status == 0 && things == 0) { print "layer8: only empty folders"; exit 3 }
  exit status
}' >&2 3>&-
"#;

/// Unpacks what it's fed into a folder that it makes, and prints how many entries that gave. The folder is entered
/// right after it's made, and must then be this run's own: where it was asked for, owned by whoever made it, and
/// empty. tar keeps whatever is there, refuses names with `..`, and makes links that point elsewhere last, so that
/// nothing lands outside. What was unpacked goes again when that fails, from inside the folder.
const RESTORE: &str = r#"
target=@folder
if [ -e "$target" ] || [ -L "$target" ]; then echo 'layer8: the folder exists' >&2; exit 3; fi
parent=$(dirname -- "$target")
mkdir -p -- "$parent" && parent=$(cd -P -- "$parent" && pwd -P) && mkdir -- "$target" || exit 3
cd -P -- "$target" || exit 3
if [ "$(pwd -P)" != "${parent%/}/$(basename -- "$target")" ] || [ ! -O . ] || [ -n "$(ls -A .)" ]; then
  echo 'layer8: the folder changed' >&2; exit 3
fi
exec 3>&1
status=$({ { tar -x -z -v -k -f -; echo $? >&4; } | wc -l >&3; } 4>&1)
if [ "$status" != 0 ]; then
  rm -rf -- ./* ./.[!.]* ./..?* && cd .. && rmdir -- "$(basename -- "$target")"
fi
exit "$status"
"#;

/// Reads the whole archive that it's fed, and prints how many entries it holds.
pub const COUNT_SCRIPT: &str = r#"
exec 3>&1
status=$({ { tar -t -z -f -; echo $? >&4; } | wc -l >&3; } 4>&1)
exit "$status"
"#;

const ENTRIES: &str = "layer8-entries ";

/// What tar says last after any error, which tells nothing of its own.
const GAVE_UP: &str = "Exiting with failure status due to previous errors";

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
    let patterns: Vec<&str> = leave_out
        .iter()
        .map(|pattern| pattern.trim_start_matches('/'))
        .collect();
    let script = fill(
        ARCHIVE,
        &[
            ("@names", words(names)),
            (
                "@leave_out",
                words(patterns.iter().map(|pattern| format!("--exclude={pattern}"))),
            ),
            ("@patterns", words(&patterns)),
        ],
    );

    format!("{TOOLS}{locate}{script}")
}

/// Fills the markers of a script in one pass, so that nothing in a value is read for a marker.
fn fill(script: &str, markers: &[(&str, String)]) -> String {
    let mut filled = String::new();
    let mut rest = script;

    while let Some((at, marker, value)) = markers
        .iter()
        .filter_map(|(marker, value)| Some((rest.find(marker)?, marker, value)))
        .min_by_key(|(at, ..)| *at)
    {
        filled.push_str(&rest[..at]);
        filled.push_str(value);
        rest = &rest[at + marker.len()..];
    }
    filled.push_str(rest);

    filled
}

/// Values for a shell, one word each.
fn words(values: impl IntoIterator<Item = impl AsRef<str>>) -> String {
    let quoted: Vec<String> = values.into_iter().map(|value| quote(value.as_ref())).collect();

    quoted.join(" ")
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

    if said.contains("layer8: no GNU tar") {
        lang::get!(
            ":server has no GNU tar, which backs up and restores files. Install the tar package of GNU (on Alpine: apk add tar), then try again.",
            server = server
        )
    } else if said.contains("layer8: nothing to archive") {
        nothing_to_archive(server)
    } else if said.contains("layer8: only empty folders") {
        lang::get!(
            "What this plan backs up on :server holds no files, only empty folders, so nothing was kept. Usually a disk, a share, or a volume isn't mounted there, or everything is left out.",
            server = server
        )
    } else if said.contains("layer8: a link to what is not kept") {
        lang::get!(
            "A path of the plan is a link to /, /proc, /sys, or /dev, which aren't backed up. Stop this backup, then add it again with the folders that you mean."
        )
    } else if said.contains("layer8: a link with a line break") {
        lang::get!(
            "A path of the plan is a link, and it or what it leads to has a line break in its name, so it can't be followed. Stop this backup, then add it again with what the link leads to."
        )
    } else if said.contains("layer8: links to one name") {
        lang::get!(
            "Two paths of the plan are links to things of the same name, so they can't both be followed. Stop this backup, then add it again with what one of them leads to."
        )
    } else if said.contains("layer8: the volume has no folder") {
        lang::get!(
            "This Docker volume has no folder on :server, so it can't be read there.",
            server = server
        )
    } else if said.contains("layer8: the volume is not mounted") {
        lang::get!(
            "This Docker volume is mounted only while a container uses it. Start that container on :server, then try again.",
            server = server
        )
    } else if said.contains("layer8: the folder changed") {
        lang::get!(
            "The new folder on :server was changed by someone else right after it was made, so nothing was unpacked. Try again.",
            server = server
        )
    } else if said.contains("layer8: no docker") {
        lang::get!("Docker isn't installed on :server.", server = server)
    } else if said.to_lowercase().contains("no such volume") {
        lang::get!(
            "This Docker volume doesn't exist on :server. If its name is wrong, stop this backup, then add the right volume.",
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
            ":paths doesn't exist on :server. Stop this backup, then add it again with the right paths.",
            paths = listed(&missing),
            server = server
        )
    } else if !unreadable.is_empty() {
        lang::get!(
            "Layer8 isn't allowed to read :paths on :server. Let it log in as root, or let its user run sudo without a password.",
            paths = listed(&unreadable),
            server = server
        )
    } else if said.contains("Permission denied") || said.contains("Docker daemon socket") {
        lang::get!(
            "Layer8 isn't allowed to do this on :server. Let it log in as root, or let its user run sudo without a password.",
            server = server
        )
    } else {
        tar_failure(said)
    }
}

/// Why a backup that would hold nothing failed.
pub fn nothing_to_archive(server: &str) -> String {
    lang::get!(
        "There was nothing to back up on :server: the paths are empty, or everything in them is left out. Stop this backup, then add it again with other paths or less left out.",
        server = server
    )
}

/// Puts in words why tar couldn't make sense of an archive, followed by its own.
pub fn tar_failure(said: &str) -> String {
    if said.contains("Unexpected EOF in archive") || said.contains("unexpected end of file") {
        return lang::get!("The archive ends too soon, so it's damaged or wasn't kept whole.");
    }

    let detail = said
        .lines()
        .rfind(|line| !line.trim().is_empty() && !line.starts_with(ENTRIES) && !line.contains(GAVE_UP))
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
    let name = name.strip_suffix("/.").unwrap_or(name);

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
