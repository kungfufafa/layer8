//! Runs the scripts that make, read back, and unpack archives of files with a real shell and the real `tar`, as a
//! server runs them over SSH, on names that a shell would read as something else if they weren't values.

use std::io::Write;
use std::process::{Command, Stdio};
use std::thread;

use app::sources::{
    COUNT_SCRIPT, archive_failure, entries, paths_archive_script, remark, tar_failure, unpack_script,
    volume_archive_script,
};
use app::support::ssh::quote;
use laravel::testing::prelude::*;

const SERVER: &str = "vps-1";

/// Files with names that a shell or `tar` would take for something else. The log, the cache, and the draft are
/// what the plans leave out.
const TREE: &str = r#"
newline="$(printf 'new\nline')"
mkdir -p "src/odd name" "src/it's" src/cache "$newline" volume/_data/inner
printf 'one\n' >"src/odd name/a b.txt"
printf 'draft\n' >"src/odd name/a draft's \$x"
printf 'two\n' >"src/it's/\$HOME"
printf 'three\n' >src/-dash
printf 'log\n' >src/today.log
printf 'cached\n' >src/cache/page
printf 'four\n' >"more \$HOME 'q'"
printf 'five\n' >"$newline/-dash"
printf 'six\n' >volume/_data/inner/file
"#;

/// How many entries the archive of everything in `src` holds.
const IN_SRC: u64 = 10;

struct Ran {
    status: i32,
    printed: Vec<u8>,
    said: String,
}

impl Ran {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.printed).trim().to_owned()
    }
}

/// Runs a script with a real shell whose home is `home`, so that a name that wrongly isn't quoted, such as one
/// with `$HOME` in it, reads or deletes nothing of whoever runs the tests. The script is read from a file because
/// the shell of Git for Windows reads `\\` in an argument as `\`.
fn run(script: &str, input: &[u8], home: &str) -> Ran {
    let held = tempfile::tempdir().expect("a folder for the script");
    let file = held.path().join("script.sh");
    std::fs::write(&file, script).expect("the script is written");
    let mut shell = Command::new("sh")
        .arg(&file)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("sh runs");
    let mut stdin = shell.stdin.take().expect("sh reads");
    let input = input.to_vec();
    let feeding = thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let output = shell.wait_with_output().expect("sh ends");
    feeding.join().expect("the input was fed");

    Ran {
        status: output.status.code().unwrap_or(-1),
        printed: output.stdout,
        said: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// A folder of the test's own with the same files in it, named as the shell knows it. Scripts run in it with
/// `$root` set to it and their home in its `home`, and find their programs in its `bin` first.
struct Folder {
    root: String,
}

impl Folder {
    fn new() -> Self {
        let root = run("mktemp -d", b"", "/nonexistent").text();
        assert!(root.starts_with('/') && root.len() > 1, "{root:?}");
        let folder = Self { root };
        folder.sh("mkdir home");
        folder.sh(TREE);

        folder
    }

    fn path(&self, name: &str) -> String {
        format!("{}/{name}", self.root)
    }

    /// The name that `tar` gives a path in an archive of `/`.
    fn member(&self, name: &str) -> String {
        self.path(name).trim_start_matches('/').to_owned()
    }

    fn run(&self, script: &str, input: &[u8]) -> Ran {
        run(
            &format!(
                "root={}\nPATH=\"$root/bin:$PATH\"\ncd -- \"$root\" || exit 1\n{script}",
                quote(&self.root)
            ),
            input,
            &self.path("home"),
        )
    }

    fn printed(&self, script: &str) -> Vec<u8> {
        let ran = self.run(script, b"");
        assert_eq!(ran.status, 0, "{script}\n{}{}", ran.text(), ran.said);

        ran.printed
    }

    fn sh(&self, script: &str) -> String {
        String::from_utf8_lossy(&self.printed(script)).trim().to_owned()
    }

    /// Makes `name` a link to a folder of the test: a junction on Windows, which needs no rights there and which the
    /// shell takes for a link.
    fn link(&self, target: &str, name: &str) {
        self.sh(&format!(
            r#"if command -v cygpath >/dev/null; then
  MSYS_NO_PATHCONV=1 cmd /c mklink /J "$(cygpath -w {name})" "$(cygpath -w "$root"/{target})" >/dev/null
else ln -s "$root"/{target} {name}; fi
test -L {name}"#,
            name = quote(name),
            target = quote(target)
        ));
    }

    /// Puts a program in front of the real one, which it may run as `$real`.
    fn stand_in(&self, program: &str, body: &str) {
        let real = self.sh(&format!("command -v {program} || echo /nowhere/{program}"));
        let script = format!("#!/bin/sh\nreal={}\n{body}\n", quote(&real));

        self.sh(&format!(
            "mkdir -p bin && printf '%s' {} >bin/{program} && chmod +x bin/{program}",
            quote(&script)
        ));
    }

    /// Stands in for Docker, which knows one volume and answers with `found` where it keeps it.
    fn docker_knows(&self, volume: &str, found: &str) {
        let body = r#"format=$(printf '%s\n%s' '{{.Driver}} {{json .Options}}' '{{.Mountpoint}}')
if [ "$# $1 $2 $3 $5" != '6 volume inspect --format --' ] || [ "$4" != "$format" ]; then echo "unexpected: $*" >&2; exit 9; fi
if [ "$6" = @volume ]; then printf '%s\n' @found; else echo "Error response from daemon: get $6: no such volume" >&2; exit 1; fi"#;

        self.stand_in(
            "docker",
            &body.replace("@volume", &quote(volume)).replace("@found", &quote(found)),
        );
    }

    fn archive_of_src(&self) -> Ran {
        let made = self.run(&paths_archive_script(&[self.path("src")], &[]), b"");
        assert_eq!(made.status, 0, "{}", made.said);

        made
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let root = quote(&self.root);
        run(
            &format!("chmod -R u+rwx {root}; rm -rf {root}"),
            b"",
            &self.path("home"),
        );
    }
}

#[laravel::test]
async fn odd_names_go_into_one_archive_and_come_back_whole_in_a_new_folder(_app: Application) {
    let folder = Folder::new();
    let paths = [
        folder.path("src"),
        folder.path("more $HOME 'q'"),
        folder.path("new\nline"),
    ];
    let leave_out = ["*.log".to_owned(), folder.path("src/cache"), "* draft's $x".to_owned()];

    let made = folder.run(&paths_archive_script(&paths, &leave_out), b"");
    assert_eq!(made.status, 0, "{}", made.said);
    assert_eq!(entries(&made.said), Some(9), "{}", made.said);
    assert_eq!(remark(&made.said), None);

    let read = folder.run(COUNT_SCRIPT, &made.printed);
    assert_eq!((read.status, read.text()), (0, "9".to_owned()), "{}", read.said);

    let restored = folder.path("restored 'x'/$y");
    let unpacked = folder.run(&unpack_script(&restored), &made.printed);
    assert_eq!(
        (unpacked.status, unpacked.text()),
        (0, "9".to_owned()),
        "{}",
        unpacked.said
    );
    folder.sh(r#"copy="$root/restored 'x'/\$y/${root#/}"
diff -r -x '*.log' -x cache -x "* draft's \$x" -x "restored 'x'" -x volume -x home "$root" "$copy" &&
test ! -e "$copy/src/today.log" && test ! -e "$copy/src/cache" && test ! -e "$copy/src/odd name/a draft's \$x""#);

    let again = folder.run(&unpack_script(&restored), &made.printed);
    assert_eq!(again.status, 3, "{}", again.said);
    assert_eq!(
        archive_failure(Some(again.status), &again.said, SERVER),
        "Folder itu sudah ada di vps-1. Pilih folder yang belum ada."
    );
    assert_eq!(
        folder.sh(r#"cat "$root/restored 'x'/\$y/${root#/}/src/-dash""#),
        "three"
    );
}

/// The command that SSH carries to a server's login shell, which runs the script as root where it may.
#[cfg(unix)]
#[laravel::test]
async fn the_command_that_ssh_carries_reads_the_same_names(_app: Application) {
    use app::sources::as_root;

    let folder = Folder::new();
    let paths = [
        folder.path("src"),
        folder.path("more $HOME 'q'"),
        folder.path("new\nline"),
    ];
    let leave_out = ["*.log".to_owned(), folder.path("src/cache"), "* draft's $x".to_owned()];
    let script = as_root(&paths_archive_script(&paths, &leave_out));

    let carried = folder.run(&format!("sh -c {}", quote(&script)), b"");

    assert_eq!(carried.status, 0, "{}", carried.said);
    assert_eq!(entries(&carried.said), Some(9), "{}", carried.said);
    assert_eq!(folder.run(COUNT_SCRIPT, &carried.printed).text(), "9");
}

#[laravel::test]
async fn a_volume_is_read_where_docker_keeps_it(_app: Application) {
    let folder = Folder::new();
    let volume = "-v app's $HOME\ndata";
    folder.docker_knows(volume, &format!("local null\n{}", folder.path("volume/_data")));

    let made = folder.run(&volume_archive_script(volume), b"");
    assert_eq!(made.status, 0, "{}", made.said);
    assert_eq!(entries(&made.said), Some(3), "{}", made.said);

    let unpacked = folder.run(&unpack_script(&folder.path("volume copy")), &made.printed);
    assert_eq!(
        (unpacked.status, unpacked.text()),
        (0, "3".to_owned()),
        "{}",
        unpacked.said
    );
    folder.sh(r#"diff -r "$root/volume/_data" "$root/volume copy""#);

    let missing = folder.run(&volume_archive_script("gone"), b"");
    assert_eq!(missing.status, 3, "{}", missing.said);
    assert_eq!(
        archive_failure(Some(missing.status), &missing.said, SERVER),
        "Volume Docker ini tidak ada di vps-1. Kalau namanya salah, pilih “Berhenti backup” di jadwal ini, lalu tambahkan volume yang benar."
    );
}

#[laravel::test]
async fn a_file_that_changed_while_it_was_read_is_a_success_with_a_remark(_app: Application) {
    let folder = Folder::new();
    let changed = folder.member("src/odd name/a b.txt");
    folder.stand_in(
        "tar",
        &format!(
            r#""$real" "$@"; status=$?
printf 'tar: %s: file changed as we read it\n' {} >&2
if [ "$status" = 0 ]; then exit 1; fi
exit "$status""#,
            quote(&changed)
        ),
    );

    let made = folder.archive_of_src();

    assert_eq!(entries(&made.said), Some(IN_SRC));
    assert_eq!(
        remark(&made.said),
        Some(format!(
            "File ini berubah saat dibaca, jadi isinya di backup mungkin setengah jadi: /{changed}."
        ))
    );
    assert_eq!(folder.run(COUNT_SCRIPT, &made.printed).text(), IN_SRC.to_string());

    // tar's end with 1 is a failure when it names no file that changed.
    let other = Folder::new();
    other.stand_in(
        "tar",
        r#""$real" "$@"; status=$?
if [ "$status" = 0 ]; then exit 1; fi
exit "$status""#,
    );
    let failed = other.run(&paths_archive_script(&[other.path("src")], &[]), b"");
    assert_eq!(failed.status, 1, "{}", failed.said);
}

#[laravel::test]
async fn a_path_that_doesnt_exist_fails_the_backup_by_its_name(_app: Application) {
    let folder = Folder::new();

    let made = folder.run(
        &paths_archive_script(&[folder.path("src"), folder.path("gone")], &[]),
        b"",
    );

    assert_eq!(made.status, 2, "{}", made.said);
    assert_eq!(
        archive_failure(Some(made.status), &made.said, SERVER),
        format!(
            "{} tidak ada di vps-1. Pilih “Berhenti backup” di jadwal ini, lalu tambahkan lagi dengan path yang benar.",
            folder.path("gone")
        )
    );
}

#[cfg(unix)]
#[laravel::test]
async fn a_file_that_layer8_may_not_read_fails_the_backup(_app: Application) {
    let folder = Folder::new();
    if folder.sh("id -u") == "0" {
        return;
    }
    folder.sh(r#"chmod 000 "src/odd name/a b.txt""#);

    let made = folder.run(&paths_archive_script(&[folder.path("src")], &[]), b"");

    assert_eq!(made.status, 2, "{}", made.said);
    assert_eq!(
        archive_failure(Some(made.status), &made.said, SERVER),
        format!(
            "Layer8 tidak diizinkan membaca {} di vps-1. Hubungkan servernya sebagai root, atau dengan user yang boleh sudo tanpa password.",
            folder.path("src/odd name/a b.txt")
        )
    );
}

#[laravel::test]
async fn an_archive_that_ends_too_soon_is_damaged_and_unpacks_nothing(_app: Application) {
    let folder = Folder::new();
    let made = folder.archive_of_src();
    let half = &made.printed[..made.printed.len() / 2];

    let read = folder.run(COUNT_SCRIPT, half);
    assert_ne!(read.status, 0);
    assert_eq!(
        tar_failure(&read.said),
        "Arsipnya terpotong, jadi rusak atau tidak tersimpan utuh."
    );

    let unpacked = folder.run(&unpack_script(&folder.path("half")), half);
    assert_ne!(unpacked.status, 0);
    folder.sh(r#"test ! -e "$root/half""#);
}

#[laravel::test]
async fn a_full_disk_while_unpacking_leaves_no_folder_behind(_app: Application) {
    let folder = Folder::new();
    let made = folder.archive_of_src();
    folder.stand_in(
        "tar",
        r#""$real" "$@"
echo 'tar: srv/big: Cannot write: No space left on device' >&2
exit 2"#,
    );

    let unpacked = folder.run(&unpack_script(&folder.path("full/restored")), &made.printed);

    assert_eq!(unpacked.status, 2);
    assert_eq!(
        archive_failure(Some(unpacked.status), &unpacked.said, SERVER),
        "Ruang di vps-1 sudah habis. Kosongkan sebagian, atau pilih folder atau server lain."
    );
    folder.sh(r#"test ! -e "$root/full/restored""#);
}

#[laravel::test]
async fn names_that_point_outside_the_new_folder_stay_inside_it_or_out(_app: Application) {
    let folder = Folder::new();
    folder.sh("mkdir -p craft/inside && printf 'planted\\n' >craft/planted.txt");

    let climbing = folder.printed("cd craft/inside && tar -c -z -P -f - ../planted.txt");
    let unpacked = folder.run(&unpack_script(&folder.path("new/climbing")), &climbing);
    assert_ne!(unpacked.status, 0, "{}", unpacked.said);
    folder.sh(r#"test ! -e "$root/new/climbing" && test ! -e "$root/new/planted.txt""#);

    let absolute = folder.printed(r#"tar -c -z -P -f - "$root/src/-dash""#);
    let unpacked = folder.run(&unpack_script(&folder.path("new/absolute")), &absolute);
    assert_eq!(
        (unpacked.status, unpacked.text()),
        (0, "1".to_owned()),
        "{}",
        unpacked.said
    );
    assert_eq!(folder.sh(r#"cat "$root/new/absolute/${root#/}/src/-dash""#), "three");
}

#[cfg(unix)]
#[laravel::test]
async fn links_lead_nothing_out_of_the_new_folder(_app: Application) {
    let folder = Folder::new();
    let made = folder.archive_of_src();
    let through_a_link = folder.printed(
        r#"mkdir -p craft/one craft/two elsewhere && ln -s "$root/elsewhere" craft/one/link
mkdir craft/two/link && printf 'planted\n' >craft/two/link/file
tar -c -f craft/both.tar -C craft/one link && tar -r -f craft/both.tar -C craft/two link/file && gzip -c craft/both.tar"#,
    );

    let unpacked = folder.run(&unpack_script(&folder.path("linked")), &through_a_link);
    assert_ne!(unpacked.status, 0, "{}", unpacked.said);
    folder.sh(r#"test ! -e "$root/elsewhere/file" && test ! -e "$root/linked""#);

    folder.sh(r#"ln -s "$root/nowhere" "$root/dangling""#);
    let onto_a_link = folder.run(&unpack_script(&folder.path("dangling")), &made.printed);
    assert_eq!(onto_a_link.status, 3, "{}", onto_a_link.said);
    folder.sh(r#"test ! -e "$root/nowhere""#);
}

#[laravel::test]
async fn a_volume_whose_folder_isnt_there_or_mounted_is_not_read(_app: Application) {
    let folder = Folder::new();
    let data = folder.path("volume/_data");
    let no_folder = "Volume Docker ini tidak punya folder di vps-1, jadi tidak bisa dibaca di sana.";
    let not_mounted = "Volume Docker ini hanya terpasang selama ada container yang memakainya. Jalankan container itu di vps-1, lalu coba lagi.";

    for (found, said) in [
        ("local null\n".to_owned(), no_folder),
        (format!("local {{}}\n{}", folder.path("nowhere")), no_folder),
        (
            format!(
                r#"local {{"device":":/export","o":"addr=192.0.2.1","type":"nfs"}}{}{data}"#,
                '\n'
            ),
            not_mounted,
        ),
        (format!("other null\n{data}"), not_mounted),
    ] {
        folder.docker_knows("app", &found);

        let made = folder.run(&volume_archive_script("app"), b"");

        assert_eq!((made.status, made.printed.len()), (3, 0), "{found}: {}", made.said);
        assert_eq!(archive_failure(Some(made.status), &made.said, SERVER), said, "{found}");
    }
}

#[laravel::test]
async fn a_server_without_gnu_tar_is_told_what_to_install(_app: Application) {
    let folder = Folder::new();
    let made = folder.archive_of_src();
    folder.stand_in(
        "tar",
        r#"if [ "$1" = --version ]; then echo 'bsdtar 3.7.2 - libarchive 3.7.2'; exit 0; fi
exec "$real" "$@""#,
    );

    let archived = folder.run(&paths_archive_script(&[folder.path("src")], &[]), b"");
    let unpacked = folder.run(&unpack_script(&folder.path("restored")), &made.printed);

    for ran in [&archived, &unpacked] {
        assert_eq!(ran.status, 3, "{}", ran.said);
        assert_eq!(
            archive_failure(Some(ran.status), &ran.said, SERVER),
            "Di vps-1 tidak ada GNU tar, yang dipakai untuk backup dan memulihkan file. Pasang paket tar dari GNU (di Alpine: apk add tar), lalu coba lagi."
        );
    }
    assert!(archived.printed.is_empty());
    folder.sh(r#"test ! -e "$root/restored""#);
}

#[laravel::test]
async fn an_archive_that_would_hold_nothing_fails(_app: Application) {
    let folder = Folder::new();

    let made = folder.run(&paths_archive_script(&[folder.path("src")], &["*".to_owned()]), b"");

    assert_eq!(made.status, 3, "{}", made.said);
    assert_eq!(entries(&made.said), Some(0), "{}", made.said);
    assert_eq!(
        archive_failure(Some(made.status), &made.said, SERVER),
        "Tidak ada yang bisa di-backup di vps-1: path-nya kosong, atau semua isinya dikecualikan. Pilih “Berhenti backup” di jadwal ini, lalu tambahkan lagi dengan path atau pengecualian lain."
    );
}

/// A folder that was emptied, such as when its disk isn't mounted, holds only folders, which isn't a backup of
/// it. A path that still holds files makes one, whatever the other paths hold.
#[laravel::test]
async fn an_archive_of_empty_folders_fails_and_says_why(_app: Application) {
    let folder = Folder::new();
    folder.sh("mkdir -p empty hollow/a/b hollow/c volume/empty");
    folder.docker_knows("emptied", &format!("local null\n{}", folder.path("volume/empty")));
    let empty = "Yang di-backup jadwal ini di vps-1 tidak berisi file, hanya folder kosong, jadi tidak ada yang disimpan. Biasanya disk, share, atau volume belum di-mount di sana, atau semua isinya dikecualikan.";

    for (at, script, counted) in [
        ("an empty folder", paths_archive_script(&[folder.path("empty")], &[]), 1),
        (
            "only empty folders",
            paths_archive_script(&[folder.path("hollow")], &[]),
            4,
        ),
        (
            "everything left out",
            paths_archive_script(&[folder.path("src")], &[folder.path("src/*")]),
            1,
        ),
        ("an empty volume", volume_archive_script("emptied"), 1),
        (
            "two empty paths",
            paths_archive_script(&[folder.path("empty"), folder.path("hollow")], &[]),
            5,
        ),
    ] {
        let made = folder.run(&script, b"");

        assert_eq!(made.status, 3, "{at}: {}", made.said);
        assert_eq!(entries(&made.said), Some(counted), "{at}: {}", made.said);
        assert_eq!(archive_failure(Some(made.status), &made.said, SERVER), empty, "{at}");
    }

    let made = folder.run(
        &paths_archive_script(&[folder.path("src/odd name"), folder.path("empty")], &[]),
        b"",
    );
    assert_eq!(made.status, 0, "{}", made.said);
    assert_eq!(entries(&made.said), Some(4), "{}", made.said);
}

#[laravel::test]
async fn an_archive_with_one_name_twice_unpacks_nothing(_app: Application) {
    let folder = Folder::new();
    let twice = folder.printed(
        r#"mkdir -p craft/twice && cd craft/twice && printf 'first\n' >a && tar -c -f ../twice.tar a
printf 'second\n' >a && tar -r -f ../twice.tar a && gzip -c ../twice.tar"#,
    );

    let unpacked = folder.run(&unpack_script(&folder.path("new/twice")), &twice);

    assert_eq!(unpacked.status, 2, "{}", unpacked.said);
    folder.sh(r#"test ! -e "$root/new/twice""#);
}

#[laravel::test]
async fn a_new_folder_that_changed_before_unpacking_is_left_as_it_is(_app: Application) {
    let folder = Folder::new();
    let made = folder.archive_of_src();
    folder.stand_in(
        "mkdir",
        r#""$real" "$@" || exit
for last; do :; done
case $last in */raced) printf 'theirs\n' >"$last/planted" ;; esac"#,
    );

    let unpacked = folder.run(&unpack_script(&folder.path("new/raced")), &made.printed);

    assert_eq!(unpacked.status, 3, "{}", unpacked.said);
    assert_eq!(
        archive_failure(Some(unpacked.status), &unpacked.said, SERVER),
        "Folder baru di vps-1 diubah pihak lain tepat setelah dibuat, jadi tidak ada yang dibuka. Coba lagi."
    );
    assert_eq!(folder.sh(r#"ls -A "$root/new/raced""#), "planted");
}

#[cfg(unix)]
#[laravel::test]
async fn a_new_folder_swapped_for_a_link_unpacks_nothing_anywhere(_app: Application) {
    let folder = Folder::new();
    let made = folder.archive_of_src();
    folder.sh("mkdir elsewhere");
    folder.stand_in(
        "mkdir",
        &format!(
            r#""$real" "$@" || exit
for last; do :; done
case $last in */swapped) rmdir -- "$last" && ln -s {} "$last" ;; esac"#,
            quote(&folder.path("elsewhere"))
        ),
    );

    let unpacked = folder.run(&unpack_script(&folder.path("new/swapped")), &made.printed);

    assert_eq!(unpacked.status, 3, "{}", unpacked.said);
    folder.sh(r#"test -L "$root/new/swapped" && test -z "$(ls -A "$root/elsewhere")""#);
}

#[cfg(unix)]
#[laravel::test]
async fn a_path_that_is_a_link_is_backed_up_as_what_it_leads_to(_app: Application) {
    let folder = Folder::new();
    folder.sh(
        r#"mkdir -p real/folder/cache other && printf 'deep\n' >real/folder/file && printf 'page\n' >real/folder/cache/page
ln -s file real/folder/inner && printf 'alone\n' >"real/a file" && printf 'other\n' >other/file
ln -s "$root/real/folder" "dir link" && ln -s "$root/real/a file" "file link" && ln -s "$root/nowhere" dangling
ln -s "$root/real/folder/file" one && ln -s "$root/other/file" two && ln -s / "to root""#,
    );
    let paths = [folder.path("dir link"), folder.path("file link")];

    let made = folder.run(&paths_archive_script(&paths, &[folder.path("dir link/cache")]), b"");

    assert_eq!(made.status, 0, "{}", made.said);
    assert_eq!(entries(&made.said), Some(4), "{}", made.said);
    let unpacked = folder.run(&unpack_script(&folder.path("restored")), &made.printed);
    assert_eq!(
        (unpacked.status, unpacked.text()),
        (0, "4".to_owned()),
        "{}",
        unpacked.said
    );
    folder.sh(r#"copy="$root/restored/${root#/}"
test -d "$copy/dir link" && test ! -L "$copy/dir link" && test "$(cat "$copy/dir link/file")" = deep &&
test -L "$copy/dir link/inner" && test "$(readlink "$copy/dir link/inner")" = file && test ! -e "$copy/dir link/cache" &&
test -f "$copy/file link" && test ! -L "$copy/file link" && test "$(cat "$copy/file link")" = alone &&
test ! -e "$copy/real""#);

    for (names, status, said) in [
        (
            ["dangling"].as_slice(),
            2,
            format!(
                "{} tidak ada di vps-1. Pilih “Berhenti backup” di jadwal ini, lalu tambahkan lagi dengan path yang benar.",
                folder.path("dangling")
            ),
        ),
        (
            &["one", "two"],
            3,
            "Dua path di jadwal backup ini adalah link ke tujuan yang namanya sama, jadi keduanya tidak bisa diikuti. Pilih “Berhenti backup” di jadwal ini, lalu tambahkan lagi dengan tujuan salah satunya.".to_owned(),
        ),
        (
            &["to root"],
            3,
            "Salah satu path di jadwal backup ini adalah link ke /, /proc, /sys, atau /dev, yang tidak di-backup. Pilih “Berhenti backup” di jadwal ini, lalu tambahkan lagi dengan folder yang dimaksud.".to_owned(),
        ),
    ] {
        let paths: Vec<String> = names.iter().map(|name| folder.path(name)).collect();
        let made = folder.run(&paths_archive_script(&paths, &[]), b"");

        assert_eq!(made.status, status, "{names:?}: {}", made.said);
        assert_eq!(archive_failure(Some(made.status), &made.said, SERVER), said);
    }
}

/// A plan of links only, of plain paths only, and of both is archived whole, and each lies under the name given.
#[laravel::test]
async fn paths_that_are_links_plain_or_both_are_archived_whole(_app: Application) {
    let folder = Folder::new();
    folder.sh(
        "mkdir -p real/folder/cache && printf 'deep\\n' >real/folder/file && printf 'page\\n' >real/folder/cache/page",
    );
    folder.link("real/folder", "dir link");
    let link = folder.path("dir link");
    let plain = folder.path("src/odd name");
    let leave_out = [folder.path("dir link/cache")];

    for (at, paths, counted) in [
        ("links", vec![link.clone()], 2),
        ("plain", vec![plain.clone()], 3),
        ("both", vec![link, plain], 5),
    ] {
        let made = folder.run(&paths_archive_script(&paths, &leave_out), b"");
        assert_eq!(made.status, 0, "{at}: {}", made.said);
        assert_eq!(entries(&made.said), Some(counted), "{at}: {}", made.said);

        let unpacked = folder.run(&unpack_script(&folder.path(at)), &made.printed);
        assert_eq!(
            (unpacked.status, unpacked.text()),
            (0, counted.to_string()),
            "{at}: {}",
            unpacked.said
        );
        let mut checks = vec![r#"test ! -e "$copy/real""#];
        if at != "plain" {
            checks.extend([
                r#"test ! -L "$copy/dir link""#,
                r#"test "$(cat "$copy/dir link/file")" = deep"#,
                r#"test ! -e "$copy/dir link/cache""#,
            ]);
        }
        if at != "links" {
            checks.push(r#"test "$(cat "$copy/src/odd name/a b.txt")" = one"#);
        }
        folder.sh(&format!(
            "copy=\"$root/{at}/${{root#/}}\"\n{} || {{ find \"$root/{at}\"; exit 1; }}",
            checks.join(" && ")
        ));
    }
}

#[laravel::test]
async fn tar_is_quoted_on_what_went_wrong_rather_than_that_it_gave_up(_app: Application) {
    let said = "tar: srv/app: Cannot savedir: Input/output error
tar: Exiting with failure status due to previous errors
layer8-entries 3
";

    assert_eq!(
        archive_failure(Some(2), said, SERVER),
        "tar berhenti karena galat (tar: srv/app: Cannot savedir: Input/output error)."
    );
}
