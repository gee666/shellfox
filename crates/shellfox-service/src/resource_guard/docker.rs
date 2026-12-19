//! Blocking, bounded client for the Docker Engine API, and for Podman through its
//! Docker-compatible API, over the engine's local socket or named pipe. Every call opens one
//! connection under a deadline on a private current-thread runtime, so callers must not be
//! inside an async runtime.

mod http;
#[cfg(test)]
mod mock_tests;
mod model;
#[cfg(test)]
mod tests;

use std::fmt;
#[cfg(unix)]
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use tokio::runtime::Runtime;

use http::{Method, Response};
pub(crate) use model::{Backend, Container, ContainerStats, Engine};

const PING_TIMEOUT: Duration = Duration::from_secs(2);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Endpoint {
    #[cfg(unix)]
    Unix(PathBuf),
    #[cfg(windows)]
    Pipe(String),
}

impl fmt::Display for Endpoint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(unix)]
            Endpoint::Unix(path) => write!(formatter, "{}", path.display()),
            #[cfg(windows)]
            Endpoint::Pipe(name) => formatter.write_str(name),
        }
    }
}

pub(crate) struct Docker {
    endpoint: Endpoint,
    runtime: Runtime,
}

impl Docker {
    /// The first endpoint that answers `GET /_ping`: `DOCKER_HOST` when it names a local
    /// socket or pipe, then the usual Docker and Podman locations.
    pub(crate) fn connect() -> Option<Docker> {
        let runtime = new_runtime().ok()?;
        let endpoint = candidates()
            .into_iter()
            .find(|endpoint| ping(&runtime, endpoint))?;
        Some(Docker { endpoint, runtime })
    }

    #[cfg(test)]
    pub(crate) fn at(endpoint: Endpoint) -> std::io::Result<Docker> {
        Ok(Docker {
            endpoint,
            runtime: new_runtime()?,
        })
    }

    pub(crate) fn describe(&self) -> String {
        format!("Docker API at {}", self.endpoint)
    }

    pub(crate) fn engine(&self) -> Result<Engine> {
        model::parse_engine(&self.get("/info")?, std::env::consts::OS)
    }

    /// Running containers.
    pub(crate) fn containers(&self) -> Result<Vec<Container>> {
        model::parse_containers(&self.get("/containers/json")?)
    }

    pub(crate) fn stats(&self, id: &str) -> Result<ContainerStats> {
        let id = model::checked_id(id)?;
        model::parse_stats(&self.get(&format!(
            "/containers/{id}/stats?stream=false&one-shot=true"
        ))?)
    }

    /// Stops the container, killing it if it still runs afterwards. A container that is gone
    /// or already stopped counts as stopped.
    pub(crate) fn stop(&self, id: &str, grace_seconds: u32) -> Result<()> {
        let id = model::checked_id(id)?;
        let stop_timeout = REQUEST_TIMEOUT + Duration::from_secs(grace_seconds.into());
        let stop = self.request(
            Method::Post,
            &format!("/containers/{id}/stop?t={grace_seconds}"),
            stop_timeout,
        );
        if stop.is_ok_and(|response| matches!(response.status, 304 | 404)) {
            return Ok(());
        }
        // Whatever the stop request returned, the container's current state decides.
        if !self.running(id)? {
            return Ok(());
        }
        let path = format!("/containers/{id}/kill");
        let kill = self.request(Method::Post, &path, REQUEST_TIMEOUT)?;
        // 409: the container stopped between inspecting and killing.
        if kill.is_success() || matches!(kill.status, 404 | 409) {
            return Ok(());
        }
        bail!("Docker API POST {path} returned HTTP {}", kill.status)
    }

    fn running(&self, id: &str) -> Result<bool> {
        let path = format!("/containers/{id}/json");
        let response = self.request(Method::Get, &path, REQUEST_TIMEOUT)?;
        if response.status == 404 {
            return Ok(false);
        }
        model::parse_running(&success_body(response, Method::Get, &path)?)
    }

    fn get(&self, path: &str) -> Result<Vec<u8>> {
        success_body(
            self.request(Method::Get, path, REQUEST_TIMEOUT)?,
            Method::Get,
            path,
        )
    }

    fn request(&self, method: Method, path: &str, timeout: Duration) -> Result<Response> {
        call(&self.runtime, &self.endpoint, method, path, timeout)
    }
}

fn new_runtime() -> std::io::Result<Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
}

fn ping(runtime: &Runtime, endpoint: &Endpoint) -> bool {
    call(runtime, endpoint, Method::Get, "/_ping", PING_TIMEOUT)
        .is_ok_and(|response| response.is_success())
}

fn call(
    runtime: &Runtime,
    endpoint: &Endpoint,
    method: Method,
    path: &str,
    timeout: Duration,
) -> Result<Response> {
    runtime.block_on(async {
        tokio::time::timeout(timeout, http::exchange(endpoint, method, path))
            .await
            .map_err(|_| {
                anyhow!(
                    "Docker API {} {} timed out",
                    method.as_str(),
                    without_query(path)
                )
            })?
    })
}

/// The body of a 2xx response; other statuses become errors that name only the request.
fn success_body(response: Response, method: Method, path: &str) -> Result<Vec<u8>> {
    if !response.is_success() {
        bail!(
            "Docker API {} {} returned HTTP {}",
            method.as_str(),
            without_query(path),
            response.status
        );
    }
    Ok(response.body)
}

fn without_query(path: &str) -> &str {
    path.split_once('?').map_or(path, |(path, _)| path)
}

fn candidates() -> Vec<Endpoint> {
    let configured = std::env::var("DOCKER_HOST")
        .ok()
        .and_then(|value| endpoint_from_docker_host(&value));
    let mut endpoints: Vec<Endpoint> = configured.into_iter().collect();
    for endpoint in default_endpoints() {
        if !endpoints.contains(&endpoint) {
            endpoints.push(endpoint);
        }
    }
    endpoints
}

/// Local `DOCKER_HOST` values only: TCP and SSH engines are other machines.
#[cfg(unix)]
fn endpoint_from_docker_host(value: &str) -> Option<Endpoint> {
    let path = value
        .strip_prefix("unix://")
        .filter(|path| !path.is_empty())?;
    Some(Endpoint::Unix(PathBuf::from(path)))
}

/// Local `DOCKER_HOST` values only: TCP and SSH engines are other machines. The pipe prefix
/// is required so a mistyped value can't make the client write requests into a file.
#[cfg(windows)]
fn endpoint_from_docker_host(value: &str) -> Option<Endpoint> {
    let name = value.strip_prefix("npipe://")?.replace('/', "\\");
    let is_pipe = name
        .get(..9)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(r"\\.\pipe\"));
    (is_pipe && name.len() > 9).then_some(Endpoint::Pipe(name))
}

#[cfg(unix)]
fn default_endpoints() -> Vec<Endpoint> {
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    [
        Some(PathBuf::from("/var/run/docker.sock")),
        runtime_dir.as_ref().map(|dir| dir.join("docker.sock")),
        home.map(|home| home.join(".docker/run/docker.sock")),
        runtime_dir.map(|dir| dir.join("podman/podman.sock")),
        Some(PathBuf::from("/run/podman/podman.sock")),
    ]
    .into_iter()
    .flatten()
    .map(Endpoint::Unix)
    .collect()
}

#[cfg(windows)]
fn default_endpoints() -> Vec<Endpoint> {
    [
        r"\\.\pipe\docker_engine",
        r"\\.\pipe\podman-machine-default",
    ]
    .into_iter()
    .map(|name| Endpoint::Pipe(name.to_owned()))
    .collect()
}
