//! Finds, copies, and restores the databases of a server, by running their own programs there. Nobody
//! has to hand over a password: the server's administrator is let in, and containers know their own.

use serde::{Deserialize, Serialize};

use crate::models::{Engine, SyncFailure};
use crate::support::ssh::{self, Login, quote};

/// The temporary database that backups are tried out in.
const TEST_DATABASE: &str = "layer8_restore_test";

/// Runs things as someone else on the server, and inside its containers.
pub(super) const TOOLS: &str = r#"
export LC_ALL=C PATH="$PATH:/usr/local/bin:/usr/sbin:/sbin"
cd /
as() {
    user=$1; shift
    if [ "$(id -u)" = 0 ]; then runuser -u "$user" -- "$@"; else sudo -n -H -u "$user" -- "$@"; fi
}
docker() {
    if [ -w /var/run/docker.sock ]; then command docker "$@"; else as root docker "$@"; fi
}
"#;

/// Lets the `psql` family in, with the variables that containers are started with.
const POSTGRES: &str = r#"
export PGUSER="${POSTGRES_USER:-${POSTGRESQL_USERNAME:-postgres}}"
export PGPASSWORD="${POSTGRES_PASSWORD:-$POSTGRESQL_PASSWORD}" PGDATABASE=postgres
"#;

/// Lets the `mysql` family in, and finds out what it's called here. MySQL 8 remembers sizes for a day
/// unless it's told not to.
const MYSQL: &str = r#"
password=${MYSQL_ROOT_PASSWORD:-$MARIADB_ROOT_PASSWORD}
if [ -n "$password" ]; then export MYSQL_PWD="$password"; fi
if command -v mariadb >/dev/null; then mysql=mariadb dump=mariadb-dump; else mysql=mysql dump=mysqldump; fi
login=--user=root
if ! $mysql $login -e 'select 1' >/dev/null 2>&1 && [ -r /etc/mysql/debian.cnf ]; then
    login=--defaults-file=/etc/mysql/debian.cnf
fi
fresh_sizes='/*!80000 set session information_schema_stats_expiry = 0 */'
"#;

/// Prints the version, and then the size and name of every database that isn't the engine's own.
const LIST_POSTGRES: &str = r#"
if command -v psql >/dev/null; then
    psql -XAtq -F '	' 2>/dev/null \
        -c "select 'store', 'postgres', current_setting('server_version')" \
        -c "select 'database', pg_database_size(oid), datname from pg_database
            where datallowconn and not datistemplate and datname <> '@test' and (datname <> 'postgres' or exists (
                select from information_schema.tables where table_schema not in ('pg_catalog', 'information_schema')
            )) order by datname" || { if [ -n "$PGDATA$is_native" ]; then echo "locked	postgres"; fi; }
fi
"#;

const LIST_MYSQL: &str = r#"
if command -v mysqld >/dev/null || command -v mariadbd >/dev/null; then
    $mysql $login -NB 2>/dev/null -e "$fresh_sizes; select 'store', 'mysql', version();
        select 'database', coalesce(sum(t.data_length + t.index_length), 0), s.schema_name
        from information_schema.schemata s left join information_schema.tables t on t.table_schema = s.schema_name
        where s.schema_name not in ('mysql', 'sys', 'information_schema', 'performance_schema', '@test')
        group by s.schema_name order by s.schema_name" || echo "locked	mysql"
fi
"#;

const FIND: &str = r#"
if id postgres >/dev/null 2>&1; then as postgres sh -c @native_postgres; fi
if command -v mysqld >/dev/null || command -v mariadbd >/dev/null; then as root sh -c @native_mysql; fi
if command -v docker >/dev/null; then
    for name in $(docker ps --format '{{.Names}}'); do
        echo "container	$name"
        docker exec "$name" sh -c @contained 2>/dev/null
    done
fi
true
"#;

/// Leaves out what a database only has on one of the servers it's copied between.
const DUMP_MYSQL: &str = r#"
options='--single-transaction --quick --routines --events --triggers --hex-blob --default-character-set=utf8mb4'
for option in --set-gtid-purged=OFF --no-tablespaces; do
    if $dump --help 2>/dev/null | grep -q -- "${option%%=*}"; then options="$options $option"; fi
done
exec $dump $login $options -- @database
"#;

/// Compresses what `@dump` prints, and still ends the way that it did.
const COMPRESS: &str = r#"
exec 4>&1
status=$({ { @dump; echo $? >&3; } | gzip -c >&4; } 3>&1)
exit "$status"
"#;

/// Restores into a database of its own, as long as the disk has plenty of room for it.
const RESTORE_POSTGRES: &str = r#"
free=$(df -Pk "$(psql -XAtqc 'show data_directory')" | awk 'NR == 2 { print $4 }')
needed=$(psql -XAtqv name=@database <<'SQL'
select coalesce(max(pg_database_size(oid)), 0) / 1024 * 2 + 1048576 from pg_database where datname = :'name'
SQL
)
if [ "$free" -lt "$needed" ]; then echo 'No space left to try this out' >&2; exit 1; fi
dropdb --if-exists @test 2>/dev/null
createdb --template=template0 @test || exit 1
pg_restore --no-owner --no-privileges --dbname=@test
status=$?
psql -XAtqd @test -c "select count(*) from information_schema.tables
    where table_type = 'BASE TABLE' and table_schema not in ('pg_catalog', 'information_schema')"
dropdb @test
exit $status
"#;

const RESTORE_MYSQL: &str = r#"
sql() { $mysql $login --init-command='set session sql_log_bin = 0' -NB "$@"; }
free=$(df -Pk "$(sql -e 'select @@datadir')" | awk 'NR == 2 { print $4 }')
needed=$(sql -e "$fresh_sizes; select floor(coalesce(sum(data_length + index_length), 0) / 1024 * 2 + 1048576)
    from information_schema.tables where table_schema = @database_text")
if [ "$free" -lt "$needed" ]; then echo 'No space left to try this out' >&2; exit 1; fi
sql -e 'drop database if exists @test; create database @test' || exit 1
sql @test
status=$?
sql -e "select count(*) from information_schema.tables where table_type = 'BASE TABLE' and table_schema = '@test'"
sql -e 'drop database @test'
exit $status
"#;

/// Uncompresses a backup without its events, because a copy shouldn't start doing things on its own.
const UNCOMPRESS: &str = r#"gunzip -c | sed '/^\/\*!50106 CREATE\*\/ .*EVENT/,/;;$/d'"#;

/// Where the databases of one engine are on a server.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Place {
    pub engine: Engine,
    /// The container that they run in, or `None` when they run on the server itself.
    pub container: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FoundStore {
    #[serde(flatten)]
    pub place: Place,
    /// What the engine calls its version, or `None` when it didn't let anyone in.
    pub version: Option<String>,
    pub databases: Vec<FoundDatabase>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FoundDatabase {
    pub name: String,
    pub size: u64,
}

impl FoundStore {
    /// What the inventory calls this kind of data store.
    pub fn kind(&self) -> &'static str {
        match self.place.engine {
            Engine::Postgres => "postgresql",
            Engine::Mysql if self.version.as_ref().is_some_and(|version| version.contains("MariaDB")) => "mariadb",
            Engine::Mysql => "mysql",
        }
    }
}

pub(super) fn discovery_script() -> String {
    let native_postgres = format!("is_native=1{POSTGRES}{LIST_POSTGRES}");
    let native_mysql = format!("{MYSQL}{LIST_MYSQL}");
    let contained = format!("({POSTGRES}{LIST_POSTGRES})\n({MYSQL}{LIST_MYSQL})");

    FIND.replace("@native_postgres", &quote(&native_postgres))
        .replace("@native_mysql", &quote(&native_mysql))
        .replace("@contained", &quote(&contained))
        .replace("@test", TEST_DATABASE)
}

pub async fn find_databases(login: &Login, private_key: &str) -> Result<Vec<FoundStore>, SyncFailure> {
    let script = discovery_script();

    // The braces keep the programs from reading the rest of the script as their input...
    let output = ssh::run(login, private_key, &format!("{{\n{TOOLS}{script}}} </dev/null\n")).await?;

    Ok(parse(&output.text))
}

/// Prints whether an engine accepts connections, for which it doesn't have to let anyone in.
pub fn check_script(place: &Place) -> String {
    let check = match place.engine {
        Engine::Postgres => "pg_isready -q",
        Engine::Mysql => {
            "if command -v mariadb-admin >/dev/null; then mariadb-admin ping; else mysqladmin ping; fi >/dev/null 2>&1"
        }
    };

    format!(
        "{{\n{TOOLS}if {}; then echo up; else echo down; fi\n}} </dev/null 2>/dev/null\n",
        place.enter(check, "")
    )
}

/// Prints a copy of a database, in the format of [`Engine::extension`].
pub fn dump_script(place: &Place, database: &str) -> String {
    let dump = match place.engine {
        Engine::Postgres => place.enter(
            &format!("{POSTGRES}PGDATABASE={} exec pg_dump -Fc", quote(database)),
            "",
        ),
        Engine::Mysql => {
            let dump = place.enter(
                &format!("{MYSQL}{DUMP_MYSQL}").replace("@database", &quote(database)),
                "",
            );
            COMPRESS.replace("@dump", &dump)
        }
    };

    format!("{{\n{TOOLS}{dump}\n}} </dev/null")
}

/// Tries to restore the copy that it's fed, and prints how many tables that gave.
pub fn restore_script(place: &Place, database: &str) -> String {
    let restore = match place.engine {
        Engine::Postgres => {
            let restore = RESTORE_POSTGRES.replace("@database", &quote(database));
            place.enter(&format!("{POSTGRES}{restore}").replace("@test", TEST_DATABASE), "-i")
        }
        Engine::Mysql => {
            let text = format!("'{}'", database.replace('\\', r"\\").replace('\'', "''"));
            let restore = RESTORE_MYSQL.replace("@database_text", &escape_quoted(&text));
            let restore = place.enter(&format!("{MYSQL}{restore}").replace("@test", TEST_DATABASE), "-i");

            format!("{UNCOMPRESS} | {restore}")
        }
    };

    format!("{TOOLS}{restore}")
}

impl Place {
    /// Runs a script where the databases are, as someone they let in.
    fn enter(&self, script: &str, options: &str) -> String {
        let script = quote(script);

        match (&self.container, self.engine) {
            (Some(container), _) => format!("docker exec {options} {} sh -c {script}", quote(container)),
            (None, Engine::Postgres) => format!("as postgres sh -c {script}"),
            (None, Engine::Mysql) => format!("as root sh -c {script}"),
        }
    }
}

/// Keeps a shell from changing what stands between double quotes.
fn escape_quoted(text: &str) -> String {
    let mut escaped = String::new();

    for character in text.chars() {
        if matches!(character, '\\' | '"' | '$' | '`') {
            escaped.push('\\');
        }

        escaped.push(character);
    }

    escaped
}

pub(super) fn parse(text: &str) -> Vec<FoundStore> {
    let mut stores: Vec<FoundStore> = Vec::new();
    let mut container = None;

    for line in text.lines() {
        let fields: Vec<&str> = line.splitn(3, '\t').collect();
        let mut add = |engine: &str, version: Option<&str>| {
            let engine = match engine {
                "postgres" => Engine::Postgres,
                _ => Engine::Mysql,
            };

            stores.push(FoundStore {
                place: Place {
                    engine,
                    container: container.clone(),
                },
                version: version.map(str::to_owned),
                databases: Vec::new(),
            });
        };

        match fields[..] {
            ["container", name] => container = Some(name.to_owned()),
            ["store", engine, version] => add(engine, Some(version)),
            ["locked", engine] => add(engine, None),
            ["database", size, name] => {
                if let Some(store) = stores.last_mut() {
                    store.databases.push(FoundDatabase {
                        name: name.to_owned(),
                        size: size.parse().unwrap_or_default(),
                    });
                }
            }
            _ => {}
        }
    }

    stores
}
