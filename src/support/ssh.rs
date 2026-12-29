//! Runs scripts on servers with the `ssh` program, without using anyone's own keys or settings.

use std::fs;
use std::io::Write;

use laravel::prelude::*;
use laravel::process::Process;
use ssh_key::getrandom::SysRng;
use ssh_key::rand_core::UnwrapErr;
use ssh_key::{Algorithm, LineEnding, PrivateKey};
use tempfile::NamedTempFile;

use crate::models::SyncFailure;

/// The port that a server is entered at unless someone changed it.
pub const SSH_PORT: u16 = 22;

/// The exit code for when the program doesn't get to run anything on the server.
pub const NOT_CONNECTED: i32 = 255;

#[derive(Clone, Debug)]
pub struct Login {
    pub host: String,
    pub port: u16,
    pub username: String,
    /// How the server identified itself before, or blank to trust it the first time.
    pub host_key: String,
}

#[derive(Debug)]
pub struct Output {
    pub text: String,
    /// How the server identified itself.
    pub host_key: String,
}

/// Runs a script on a server, with whatever shell it has.
pub async fn run(login: &Login, private_key: &str, script: &str) -> Result<Output, SyncFailure> {
    attempt(login, private_key, script).await.unwrap_or_else(|error| {
        tracing::warn!(host = login.host, %error, "a script couldn't be run over SSH");
        Err(SyncFailure::Unreachable)
    })
}

async fn attempt(login: &Login, private_key: &str, script: &str) -> laravel::Result<Result<Output, SyncFailure>> {
    let session = Session::open(login, private_key)?;
    let result = Process::new(session.command("sh"))
        .timeout(40.seconds())
        .input(script)
        .run()
        .await?;

    if result.exit_code() == Some(NOT_CONNECTED) {
        let reason = result.error_output();
        tracing::warn!(host = login.host, %reason, "a server couldn't be entered over SSH");

        return Ok(Err(failure(&reason)));
    }

    Ok(Ok(Output {
        text: result.output().into_owned(),
        host_key: fs::read_to_string(session.known_hosts.path())?,
    }))
}

/// A way into a server, which works until this is dropped.
pub struct Session {
    arguments: Vec<String>,
    known_hosts: NamedTempFile,
    _private_key: NamedTempFile,
}

impl Session {
    pub fn open(login: &Login, private_key: &str) -> laravel::Result<Self> {
        let private_key = private_file(private_key)?;
        let known_hosts = private_file(&login.host_key)?;
        let checking = if login.host_key.is_empty() { "accept-new" } else { "yes" };

        let arguments = [
            "ssh",
            "-T",
            "-Fnone",
            &format!("-i{}", private_key.path().display()),
            &format!("-oUserKnownHostsFile={}", known_hosts.path().display()),
            &format!("-oStrictHostKeyChecking={checking}"),
            "-oGlobalKnownHostsFile=none",
            "-oHashKnownHosts=no",
            "-oUpdateHostKeys=no",
            "-oIdentitiesOnly=yes",
            "-oIdentityAgent=none",
            "-oBatchMode=yes",
            "-oConnectTimeout=10",
            "-oServerAliveInterval=30",
            "-oServerAliveCountMax=4",
            "-oLogLevel=ERROR",
            &format!("-p{}", login.port),
            &format!("-l{}", login.username),
            "--",
            &login.host,
        ]
        .map(str::to_owned)
        .to_vec();

        Ok(Self {
            arguments,
            known_hosts,
            _private_key: private_key,
        })
    }

    /// The program that runs a command on the server, with its arguments.
    pub fn command(&self, command: &str) -> Vec<String> {
        let mut arguments = self.arguments.clone();
        arguments.push(command.to_owned());

        arguments
    }
}

/// Writes text so that a shell reads it as one word.
pub fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Makes a public and a private key.
pub fn generate_key(comment: &str) -> laravel::Result<(String, String)> {
    let mut key = PrivateKey::random(&mut UnwrapErr(SysRng), Algorithm::Ed25519)?;
    key.set_comment(comment);

    Ok((
        key.public_key().to_openssh()?,
        key.to_openssh(LineEnding::LF)?.to_string(),
    ))
}

pub fn failure(reason: &str) -> SyncFailure {
    if reason.contains("Host key verification failed") {
        SyncFailure::Untrusted
    } else if reason.contains("Permission denied") || reason.contains("Too many authentication failures") {
        SyncFailure::Unauthorized
    } else {
        SyncFailure::Unreachable
    }
}

/// Only the owner can read a temporary file, which `ssh` insists on for keys.
pub(super) fn private_file(contents: &str) -> laravel::Result<NamedTempFile> {
    let mut file = NamedTempFile::new()?;
    file.write_all(contents.as_bytes())?;
    file.flush()?;

    Ok(file)
}
