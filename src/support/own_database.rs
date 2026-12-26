//! Layer8's own database, copied into a file and back with the programs of its engine.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use laravel::config::database::{ConnectionConfig, Host, Source};
use laravel::db::{Connection, DatabaseError};
use laravel::process::{OutputKind, Process};
use laravel::stream::StreamExt;
use laravel::{db, lang};
use percent_encoding::percent_decode_str;
use regex::Regex;
use tempfile::{NamedTempFile, TempDir};
use url::Url;

use crate::support::ssh::private_file;

/// How far from its start a dump says what it is, and from its end that it's complete.
const EDGE: usize = 4096;

const SQLITE_HEADER: &[u8] = b"SQLite format 3\0";

/// Layer8's migrations, as the table `migrations` of its database names them.
const MIGRATIONS: &[&str] = include!(concat!(env!("OUT_DIR"), "/migrations.rs"));

const _: () = assert!(
    !MIGRATIONS.is_empty(),
    "build.rs listed no migrations, so every backup would be refused as another's"
);

/// Every application of Laravel for Rust starts with these, so they don't tell Layer8 apart.
const STARTER_MIGRATIONS: &str = "0001_01_01_";

/// Where `pg_dump` starts the rows of the table `migrations`, or where `mysqldump` inserts them.
static MIGRATIONS_TABLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^(?:COPY|INSERT INTO) (?:[\w"]+\.)?[`"]?migrations[`"]? "#).expect("the pattern is valid")
});

static INSERTED_MIGRATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"'(\d{4}_\d{2}_\d{2}_\d{6}_\w+)'").expect("the pattern is valid"));

/// Drops every table first, because a backup from before an upgrade doesn't have the newer ones.
const POSTGRES_PRELUDE: &str = r"DO $$
DECLARE name text;
BEGIN
    FOR name IN SELECT tablename FROM pg_tables WHERE schemaname = current_schema() LOOP
        EXECUTE format('DROP TABLE IF EXISTS %I CASCADE', name);
    END LOOP;
END $$;
";

const MYSQL_PRELUDE: &str = r"SET FOREIGN_KEY_CHECKS = 0;
SET SESSION group_concat_max_len = 1048576;
SET @tables = (SELECT GROUP_CONCAT('`', REPLACE(table_name, '`', '``'), '`') FROM information_schema.tables
    WHERE table_schema = DATABASE() AND table_type = 'BASE TABLE');
SET @statement = IF(@tables IS NULL, 'DO 0', CONCAT('DROP TABLE ', @tables));
PREPARE drop_tables FROM @statement;
EXECUTE drop_tables;
DEALLOCATE PREPARE drop_tables;
SET FOREIGN_KEY_CHECKS = 1;
";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Sqlite,
    Postgres,
    Mysql,
    Mariadb,
}

/// Layer8's own database, and how the programs of its engine log in there.
pub struct Database {
    pub engine: Engine,
    login: Login,
}

#[derive(Default)]
struct Login {
    host: Option<String>,
    port: Option<u16>,
    username: String,
    password: Option<String>,
    database: String,
    /// What the address says besides, such as `sslmode`.
    options: Vec<(String, String)>,
}

/// A backup that was unpacked and found complete, before anything is done with it.
pub struct Dump {
    pub engine: Engine,
    /// What the program of its engine reads, after what makes room for it.
    file: NamedTempFile,
}

/// The first and the last bytes of a dump, which say what it is and whether it's complete.
#[derive(Default)]
struct Edges {
    head: Vec<u8>,
    tail: Vec<u8>,
    length: u64,
}

impl Engine {
    pub fn name(self) -> &'static str {
        match self {
            Self::Sqlite => "SQLite",
            Self::Postgres => "PostgreSQL",
            Self::Mysql => "MySQL",
            Self::Mariadb => "MariaDB",
        }
    }

    /// What its backups are called, so that they're recognized without Layer8.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Sqlite => "sqlite.gz",
            _ => "sql.gz",
        }
    }

    fn of(head: &[u8]) -> Option<Self> {
        if head.starts_with(SQLITE_HEADER) {
            return Some(Self::Sqlite);
        }

        let text = String::from_utf8_lossy(head);
        let mut lines = text.lines();

        if text.contains("-- PostgreSQL database dump") {
            return Some(Self::Postgres);
        }

        let program = lines.find(|line| line.starts_with("-- MySQL dump") || line.starts_with("-- MariaDB dump"))?;
        // The program of the one dumps the server of the other too, and older ones of MariaDB call their dumps
        // MySQL's...
        let server = lines
            .find(|line| line.starts_with("-- Server version"))
            .unwrap_or(program);

        Some(if server.contains("MariaDB") {
            Self::Mariadb
        } else {
            Self::Mysql
        })
    }

    fn prelude(self) -> &'static str {
        match self {
            Self::Sqlite => "",
            Self::Postgres => POSTGRES_PRELUDE,
            Self::Mysql | Self::Mariadb => MYSQL_PRELUDE,
        }
    }

    /// The programs that dump and restore it.
    fn programs(self) -> (&'static str, &'static str) {
        match self {
            Self::Sqlite => ("", ""),
            Self::Postgres => ("pg_dump", "psql"),
            Self::Mysql => ("mysqldump", "mysql"),
            Self::Mariadb => ("mariadb-dump", "mariadb"),
        }
    }
}

impl Database {
    /// The database that Layer8 writes to, as its server says. A `mysql://` address leads to MariaDB too,
    /// whose dumps say so.
    pub async fn current() -> Result<Self, String> {
        let mut database = Self::configured()?;
        let version = database.version().await?;

        if matches!(database.engine, Engine::Mysql | Engine::Mariadb) {
            database.engine = if version.contains("MariaDB") {
                Engine::Mariadb
            } else {
                Engine::Mysql
            };
        }

        Ok(database)
    }

    /// What the server says of itself, or else whether it lacks the database or doesn't answer, as a new server
    /// may.
    async fn version(&self) -> Result<String, String> {
        let asked = match self.engine {
            Engine::Sqlite => db::query!("SELECT sqlite_version()"),
            _ => db::query!("SELECT VERSION()"),
        };

        match asked.scalar::<String>().await {
            Ok(version) => Ok(version.unwrap_or_default()),
            Err(error) => Err(self.unreachable(&error)),
        }
    }

    fn unreachable(&self, error: &laravel::Error) -> String {
        let Some(failure) = error.downcast_ref::<DatabaseError>() else {
            return error.to_string();
        };
        let is_missing = failure.as_server_error().is_some_and(|server| match self.engine {
            Engine::Postgres => server.code.as_deref() == Some("3D000"),
            Engine::Mysql | Engine::Mariadb => server.mysql_errno == Some(1049),
            Engine::Sqlite => false,
        });

        match (self.engine, failure.as_server_error()) {
            _ if is_missing => lang::get!(
                "The database :database doesn't exist on its server yet. Create it empty, then try again.",
                database = self.login.database.clone()
            ),
            (Engine::Sqlite, _) | (_, Some(_)) => {
                lang::get!(
                    "Layer8's database can't be opened: :reason",
                    reason = failure.to_string()
                )
            }
            (_, None) => lang::get!(
                "The database server at :address doesn't answer (:reason). Start it, or correct DATABASE_URL, then try again.",
                address = self.login.address(),
                reason = failure.to_string()
            ),
        }
    }

    fn configured() -> Result<Self, String> {
        let config = &laravel::config().database;
        let unknown = || lang::get!("Layer8's database can only be backed up when DATABASE_URL says where it is.");
        let connection = config.connections.get(&config.default).ok_or_else(unknown)?;
        let writer = connection
            .write
            .as_ref()
            .and_then(|write| match write.hosts.as_slice() {
                [Host::Url(url)] => Some(url),
                _ => None,
            });

        match (writer, &connection.source) {
            (Some(url), _) | (None, Source::Url(url)) => Self::at(url).ok_or_else(unknown),
            _ => Err(unknown()),
        }
    }

    pub fn at(address: &str) -> Option<Self> {
        if address.starts_with("sqlite:") {
            return Some(Self {
                engine: Engine::Sqlite,
                login: Login::default(),
            });
        }

        let url = Url::parse(address).ok()?;
        let engine = match url.scheme() {
            "postgres" | "postgresql" => Engine::Postgres,
            "mysql" => Engine::Mysql,
            "mariadb" => Engine::Mariadb,
            _ => return None,
        };
        let decoded = |text: &str| percent_decode_str(text).decode_utf8_lossy().into_owned();

        Some(Self {
            engine,
            login: Login {
                host: url.host_str().map(|host| host.trim_matches(['[', ']']).to_owned()),
                port: url.port(),
                username: decoded(url.username()),
                password: url.password().map(decoded),
                database: decoded(url.path().trim_start_matches('/')),
                options: url
                    .query_pairs()
                    .map(|(key, value)| (key.into_owned(), value.into_owned()))
                    .collect(),
            },
        })
    }

    /// Writes a packed copy of the database, which is consistent even while Layer8 runs.
    pub async fn dump(&self, target: &Path) -> Result<(), String> {
        let edges = match self.engine {
            Engine::Sqlite => self.copy_sqlite(target).await?,
            Engine::Postgres => {
                let dump = Process::new(["pg_dump", "--no-owner", "--no-privileges"]).envs(self.login.postgres_env());

                pack("pg_dump", dump, target).await?
            }
            Engine::Mysql | Engine::Mariadb => {
                let program = self.engine.programs().0;
                let options = self.login.option_file(self.engine)?;
                let mut arguments = vec![
                    program.to_owned(),
                    defaults(&options),
                    "--single-transaction".to_owned(),
                    "--quick".to_owned(),
                    "--no-tablespaces".to_owned(),
                ];
                if !self.is_mariadbs(program).await {
                    arguments.push("--set-gtid-purged=OFF".to_owned());
                }
                arguments.push(self.login.database.clone());

                pack(program, Process::new(arguments), target).await?
            }
        };

        edges.check().map(drop)
    }

    /// Replaces the database with a backup of the same engine. A database that it fails to replace stays
    /// as it was, except on MySQL and MariaDB, which can't take tables back.
    pub async fn restore(&self, dump: &Dump) -> Result<(), String> {
        if dump.engine != self.engine {
            return Err(lang::get!(
                "This backup is of :backup, but Layer8 uses :current.",
                backup = dump.engine.name(),
                current = self.engine.name()
            ));
        }

        let path = dump.file.path().display().to_string();
        let program = self.engine.programs().1;

        match self.engine {
            Engine::Sqlite => replace_sqlite(dump.file.path()).await,
            Engine::Postgres => {
                let arguments = [
                    "--no-psqlrc",
                    "--quiet",
                    "--set",
                    "ON_ERROR_STOP=1",
                    "--single-transaction",
                    "--file",
                    &path,
                ];

                run(
                    program,
                    Process::new([program].into_iter().chain(arguments)).envs(self.login.postgres_env()),
                )
                .await
            }
            Engine::Mysql | Engine::Mariadb => {
                let options = self.login.option_file(self.engine)?;
                let mut arguments = vec![program.to_owned(), defaults(&options), "--batch".to_owned()];
                // MariaDB goes on past the errors of a file that it sources, and says it succeeded...
                if self.is_mariadbs(program).await {
                    arguments.push("--abort-source-on-error".to_owned());
                }
                arguments.extend([format!("--execute=source {path}"), self.login.database.clone()]);

                run(program, Process::new(arguments)).await
            }
        }
    }

    /// Whether a program is MariaDB's, which takes other options than MySQL's. Debian installs MariaDB's
    /// programs under the names of MySQL's.
    async fn is_mariadbs(&self, program: &str) -> bool {
        if self.engine == Engine::Mariadb {
            return true;
        }

        let version = Process::new([program, "--version"]).run().await;

        version.is_ok_and(|result| result.output().contains("MariaDB"))
    }

    async fn copy_sqlite(&self, target: &Path) -> Result<Edges, String> {
        let folder = TempDir::new().map_err(|error| error.to_string())?;
        let copy = folder.path().join("layer8.sqlite").display().to_string();

        db::query!("VACUUM INTO {copy}")
            .statement()
            .await
            .map_err(|error| error.to_string())?;

        let mut source = File::open(&copy).map_err(|error| error.to_string())?;
        let mut packed = Packed::create(target)?;
        io::copy(&mut source, &mut packed).map_err(|error| error.to_string())?;

        packed.finish()
    }
}

impl Login {
    fn address(&self) -> String {
        let host = self.host.as_deref().unwrap_or("localhost");

        self.port
            .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"))
    }

    fn postgres_env(&self) -> Vec<(String, String)> {
        let mut env = vec![
            ("PGUSER".to_owned(), self.username.clone()),
            ("PGDATABASE".to_owned(), self.database.clone()),
        ];
        let named = [
            ("host", "PGHOST"),
            ("sslmode", "PGSSLMODE"),
            ("sslrootcert", "PGSSLROOTCERT"),
            ("sslcert", "PGSSLCERT"),
            ("sslkey", "PGSSLKEY"),
        ];

        env.extend(self.host.clone().map(|host| ("PGHOST".to_owned(), host)));
        env.extend(self.port.map(|port| ("PGPORT".to_owned(), port.to_string())));
        env.extend(
            self.password
                .clone()
                .map(|password| ("PGPASSWORD".to_owned(), password)),
        );
        env.extend(self.options.iter().filter_map(|(key, value)| {
            let (_, variable) = named.iter().find(|(name, _)| name == key)?;

            Some(((*variable).to_owned(), value.clone()))
        }));

        env
    }

    /// The login in a file that only Layer8 may read, because arguments are seen by everyone on the
    /// computer.
    fn option_file(&self, engine: Engine) -> Result<NamedTempFile, String> {
        let quoted = |value: &str| format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""));
        let mut lines = vec!["[client]".to_owned(), format!("user={}", quoted(&self.username))];

        lines.extend(
            self.password
                .as_deref()
                .map(|password| format!("password={}", quoted(password))),
        );
        lines.extend(self.host.as_deref().map(|host| format!("host={}", quoted(host))));
        lines.extend(self.port.map(|port| format!("port={port}")));

        for (key, value) in &self.options {
            match (key.as_str(), engine) {
                ("socket" | "ssl-ca", _) => lines.push(format!("{key}={}", quoted(value))),
                ("ssl-mode", Engine::Mysql) => lines.push(format!("ssl-mode={value}")),
                ("ssl-mode", _) if value.eq_ignore_ascii_case("disabled") => lines.push("skip-ssl".to_owned()),
                _ => {}
            }
        }

        private_file(&(lines.join("\n") + "\n")).map_err(|error| error.to_string())
    }
}

impl Dump {
    /// Unpacks a backup, and checks that it's complete before anything is done with it.
    pub fn open(path: &Path) -> Result<Self, String> {
        let unreadable =
            |error: io::Error| lang::get!("The backup couldn't be read: :reason", reason = error.to_string());
        let file = File::open(path).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => lang::get!("There's no file at :path.", path = path.display().to_string()),
            _ => unreadable(error),
        })?;
        let mut source = BufReader::new(file);
        let is_packed = source.fill_buf().map_err(unreadable)?.starts_with(&[0x1f, 0x8b]);
        let mut reader: Box<dyn Read> = if is_packed {
            Box::new(GzDecoder::new(source))
        } else {
            Box::new(source)
        };

        let mut edges = Edges::default();
        let head = read_head(&mut reader).map_err(|_| damaged())?;
        let engine = Engine::of(&head).ok_or_else(not_a_backup)?;
        let mut file = NamedTempFile::new().map_err(unreadable)?;
        file.write_all(engine.prelude().as_bytes()).map_err(unreadable)?;
        file.write_all(&head).map_err(unreadable)?;
        edges.push(&head);

        let mut piece = vec![0; 64 * 1024];
        loop {
            let count = reader.read(&mut piece).map_err(|_| damaged())?;
            if count == 0 {
                break;
            }
            file.write_all(&piece[..count]).map_err(unreadable)?;
            edges.push(&piece[..count]);
        }
        edges.check()?;

        Ok(Self { engine, file })
    }

    /// Whether it's a database of this Layer8 or of an older one, as the migrations that made it tell.
    pub async fn check_origin(&self) -> Result<(), String> {
        let names = match self.engine {
            Engine::Sqlite => sqlite_migrations(self.file.path()).await?,
            _ => dumped_migrations(self.file.path()).map_err(|error| error.to_string())?,
        };
        let is_known = |name: &String| MIGRATIONS.contains(&name.as_str());

        if !names
            .iter()
            .any(|name| is_known(name) && !name.starts_with(STARTER_MIGRATIONS))
        {
            return Err(not_a_backup());
        }

        if !names.iter().all(is_known) {
            return Err(lang::get!(
                "This backup is of a newer Layer8. Update Layer8 first, then restore it."
            ));
        }

        Ok(())
    }
}

impl Edges {
    fn push(&mut self, bytes: &[u8]) {
        let room = EDGE.saturating_sub(self.head.len());
        self.head.extend_from_slice(&bytes[..room.min(bytes.len())]);
        self.tail.extend_from_slice(bytes);
        let excess = self.tail.len().saturating_sub(EDGE);
        self.tail.drain(..excess);
        self.length += bytes.len() as u64;
    }

    fn check(&self) -> Result<Engine, String> {
        let engine = Engine::of(&self.head).ok_or_else(not_a_backup)?;
        let tail = String::from_utf8_lossy(&self.tail);
        let is_complete = match engine {
            Engine::Sqlite => sqlite_length(&self.head).is_none_or(|length| length == self.length),
            Engine::Postgres => tail.contains("-- PostgreSQL database dump complete"),
            Engine::Mysql | Engine::Mariadb => tail.contains("-- Dump completed"),
        };

        if is_complete { Ok(engine) } else { Err(damaged()) }
    }
}

/// Writes a dump packed with gzip, and remembers its edges.
struct Packed {
    encoder: GzEncoder<BufWriter<File>>,
    edges: Edges,
}

impl Packed {
    fn create(path: &Path) -> Result<Self, String> {
        let file = File::create(path).map_err(|error| error.to_string())?;

        Ok(Self {
            encoder: GzEncoder::new(BufWriter::new(file), Compression::default()),
            edges: Edges::default(),
        })
    }

    fn finish(self) -> Result<Edges, String> {
        self.encoder
            .finish()
            .and_then(|mut file| file.flush())
            .map_err(|error| error.to_string())?;

        Ok(self.edges)
    }
}

impl Write for Packed {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = self.encoder.write(bytes)?;
        self.edges.push(&bytes[..count]);

        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.encoder.flush()
    }
}

/// Packs what a program prints as it comes, because a dump can be larger than the memory.
async fn pack(program: &str, process: Process, target: &Path) -> Result<Edges, String> {
    let mut running = process
        .quietly()
        .forever()
        .start()
        .map_err(|error| explain_start(program, &error))?;
    let mut packed = Packed::create(target)?;
    let mut errors = Vec::new();
    let mut chunks = running.chunks();

    while let Some(chunk) = chunks.next().await {
        match chunk.kind() {
            OutputKind::Stdout => packed.write_all(chunk.bytes()).map_err(|error| error.to_string())?,
            OutputKind::Stderr => errors.extend_from_slice(chunk.bytes()),
        }
    }

    drop(chunks);
    let result = running.wait().await.map_err(|error| error.to_string())?;

    if !result.successful() {
        return Err(explain(program, &String::from_utf8_lossy(&errors)));
    }

    packed.finish()
}

async fn run(program: &str, process: Process) -> Result<(), String> {
    match process.forever().run().await {
        Ok(result) if result.successful() => Ok(()),
        Ok(result) => Err(explain(program, &result.error_output())),
        Err(error) => Err(explain_start(program, &error)),
    }
}

/// Puts a checked SQLite file in place of the database at once, so that nothing in between is ever seen.
async fn replace_sqlite(restored: &Path) -> Result<(), String> {
    let path: String = db::query!("SELECT file FROM pragma_database_list WHERE name = 'main'")
        .scalar()
        .await
        .map_err(|error| error.to_string())?
        .unwrap_or_default();

    if path.is_empty() {
        return Err(lang::get!("A database in memory can't be restored."));
    }

    let path = PathBuf::from(path);
    let next = sibling(&path, "restoring");
    let connection = db::default_connection().map_err(|error| error.to_string())?;
    let mut replaced = fs::copy(restored, &next).map(drop);

    if replaced.is_ok() {
        connection.close().await;
        replaced = swap_sqlite(&next, &path);
        connection.disconnect();
    }

    if replaced.is_err() {
        fs::remove_file(&next).ok();
    }

    replaced.map_err(|error| error.to_string())
}

/// Windows refuses this while another program, such as a web that still runs, holds the database open.
fn swap_sqlite(next: &Path, path: &Path) -> io::Result<()> {
    // A journal of the old database would be read into the new one...
    for suffix in ["wal", "shm"] {
        match fs::remove_file(sibling(path, suffix)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }

    fs::rename(next, path)
}

/// The migrations in a SQLite file that SQLite itself finds sound.
async fn sqlite_migrations(path: &Path) -> Result<Vec<String>, String> {
    let address = format!("sqlite://{}?mode=ro", path.display().to_string().replace('\\', "/"));
    let connection = db::manager()
        .connect(ConnectionConfig::new(address))
        .map_err(|error| error.to_string())?;
    let names = read_sqlite_migrations(&connection).await;
    connection.close().await;

    names.ok().flatten().ok_or_else(damaged)
}

async fn read_sqlite_migrations(connection: &Connection) -> laravel::Result<Option<Vec<String>>> {
    let integrity = connection.query("PRAGMA integrity_check").scalar::<String>().await?;

    if integrity.as_deref() != Some("ok") {
        return Ok(None);
    }

    let tables = connection
        .query("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'migrations'")
        .scalar::<i64>()
        .await?;

    if tables != Some(1) {
        return Ok(Some(Vec::new()));
    }

    let rows = connection.query("SELECT migration FROM migrations").select().await?;

    rows.iter()
        .map(|row| row.try_get("migration"))
        .collect::<laravel::Result<_>>()
        .map(Some)
}

/// The migrations in the rows that a dump writes into the table `migrations`, wherever its program breaks the
/// lines of a statement: mysqldump puts the rows of an INSERT on one line, and mariadb-dump each on its own. A dump
/// made on Windows may end its lines with \r\n, which psql takes as the end of a row too.
fn dumped_migrations(path: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    let mut is_copying = false;
    let mut is_inserting = false;

    for line in BufReader::new(File::open(path)?).split(b'\n') {
        let line = line?;
        let line = line.strip_suffix(b"\r").unwrap_or(&line);
        let text = || String::from_utf8_lossy(line);

        if is_copying {
            is_copying = line != b"\\.";
            names.extend(text().split('\t').nth(1).map(str::to_owned));
        } else if line.starts_with(b"COPY ") {
            is_copying = MIGRATIONS_TABLE.is_match(&text());
        } else if is_inserting || (line.starts_with(b"INSERT INTO ") && MIGRATIONS_TABLE.is_match(&text())) {
            names.extend(
                INSERTED_MIGRATION
                    .captures_iter(&text())
                    .map(|found| found[1].to_owned()),
            );
            is_inserting = !line.trim_ascii_end().ends_with(b";");
        }
    }

    Ok(names)
}

/// How long a SQLite file says that it is, when it says so reliably.
fn sqlite_length(head: &[u8]) -> Option<u64> {
    let number = |at: usize| Some(u32::from_be_bytes(head.get(at..at + 4)?.try_into().ok()?));
    let page_size = match u16::from_be_bytes(head.get(16..18)?.try_into().ok()?) {
        1 => 65536,
        size => u64::from(size),
    };

    (number(24)? == number(92)?).then(|| page_size * u64::from(number(28).unwrap_or_default()))
}

fn read_head(reader: &mut dyn Read) -> io::Result<Vec<u8>> {
    let mut head = Vec::with_capacity(EDGE);
    reader.take(EDGE as u64).read_to_end(&mut head)?;

    Ok(head)
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!("-{suffix}"));

    PathBuf::from(name)
}

fn defaults(options: &NamedTempFile) -> String {
    format!("--defaults-extra-file={}", options.path().display())
}

fn explain_start(program: &str, error: &laravel::Error) -> String {
    let is_missing = error
        .downcast_ref::<io::Error>()
        .is_some_and(|error| error.kind() == io::ErrorKind::NotFound);

    if is_missing {
        lang::get!(
            ":program isn't installed on the computer Layer8 runs on.",
            program = program
        )
    } else {
        error.to_string()
    }
}

/// What a program complained about last, which is what made it stop.
fn explain(program: &str, errors: &str) -> String {
    let line = errors.lines().rfind(|line| !line.trim().is_empty()).unwrap_or_default();
    let reason: String = line.trim().chars().take(300).collect();

    if reason.is_empty() {
        lang::get!(":program stopped without saying why.", program = program)
    } else {
        format!("{program}: {reason}")
    }
}

fn not_a_backup() -> String {
    lang::get!("This file isn't a backup of Layer8's database.")
}

fn damaged() -> String {
    lang::get!("This backup is incomplete or damaged.")
}
