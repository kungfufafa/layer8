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
/// with `$HOME` in it, reads or deletes nothing of whoever runs the tests.
fn run(script: &str, input: &[u8], home: &str) -> Ran {
    let mut shell = Command::new("sh")
        .arg("-c")
        .arg(script)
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
        assert_eq!(ran.status, 0, "{script}\n{}", ran.said);

        ran.printed
    }

    fn sh(&self, script: &str) -> String {
        String::from_utf8_lossy(&self.printed(script)).trim().to_owned()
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
diff -r -x '*.log' -x cache -x "* draft's \$x" -x "restored 'x'" -x volume "$root" "$copy"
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
    folder.stand_in(
        "docker",
        &format!(
            r#"if [ "$# $1 $2 $3 $4 $5" != '6 volume inspect --format {{{{.Mountpoint}}}} --' ]; then echo "unexpected: $*" >&2; exit 9; fi
if [ "$6" = {} ]; then printf '%s\n' {}; else echo "Error response from daemon: get $6: no such volume" >&2; exit 1; fi"#,
            quote(volume),
            quote(&folder.path("volume/_data"))
        ),
    );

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
        "Volume Docker ini tidak ada di vps-1. Periksa nama volumenya."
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
            "{} tidak ada di vps-1. Perbaiki path di jadwal backup-nya.",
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
        "Layer8 tidak diizinkan melakukan ini di vps-1. Hubungkan servernya sebagai root, atau dengan user yang boleh sudo tanpa password."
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
