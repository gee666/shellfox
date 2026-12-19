//! Typed views of the few Docker Engine API replies the resource guard reads.

use std::collections::HashMap;

use anyhow::{bail, Context, Result};
use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Engine {
    pub(crate) mem_total: u64,
    pub(crate) operating_system: String,
    pub(crate) kernel_version: String,
    pub(crate) backend: Backend,
}

/// Where the engine's containers run, relative to the machine the guard measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Backend {
    /// Containers run as processes of this machine (Linux dockerd or podman).
    Native,
    /// Docker Desktop or podman machine VM (macOS, Windows Hyper-V): a separate machine.
    Vm,
    /// Docker Desktop's WSL2 backend: containers live in the WSL2 VM, whose memory the guard
    /// already measures.
    Wsl,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Container {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) image: String,
    pub(crate) command: String,
    pub(crate) created_s: u64,
    pub(crate) compose_working_dir: Option<String>,
    pub(crate) compose_project: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ContainerStats {
    /// Usage minus reclaimable page cache, as `docker stats` shows it.
    pub(crate) memory_bytes: u64,
    /// Bytes written to block devices since the container started, when the engine reports it.
    pub(crate) written_bytes: Option<u64>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct InfoReply {
    mem_total: u64,
    operating_system: String,
    kernel_version: String,
}

pub(super) fn parse_engine(body: &[u8], host_os: &str) -> Result<Engine> {
    let info: InfoReply = serde_json::from_slice(body).context("invalid Docker /info reply")?;
    Ok(Engine {
        mem_total: info.mem_total,
        backend: detect_backend(host_os, &info.operating_system, &info.kernel_version),
        operating_system: info.operating_system,
        kernel_version: info.kernel_version,
    })
}

/// Heuristic: an engine on a Linux host runs containers natively unless it is Docker Desktop's
/// VM; on Windows a WSL2 kernel ("microsoft" in its version) means the WSL2 VM; anything else
/// is a separate VM.
pub(super) fn detect_backend(
    host_os: &str,
    operating_system: &str,
    kernel_version: &str,
) -> Backend {
    if host_os == "linux" && operating_system != "Docker Desktop" {
        Backend::Native
    } else if host_os == "windows" && kernel_version.to_ascii_lowercase().contains("microsoft") {
        Backend::Wsl
    } else {
        Backend::Vm
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ContainerReply {
    id: String,
    names: Option<Vec<String>>,
    image: Option<String>,
    command: Option<String>,
    created: Option<i64>,
    labels: Option<HashMap<String, String>>,
}

pub(super) fn parse_containers(body: &[u8]) -> Result<Vec<Container>> {
    let replies: Vec<ContainerReply> =
        serde_json::from_slice(body).context("invalid Docker /containers/json reply")?;
    Ok(replies
        .into_iter()
        .map(|reply| {
            let mut labels = reply.labels.unwrap_or_default();
            let name = reply
                .names
                .unwrap_or_default()
                .into_iter()
                .next()
                .unwrap_or_default();
            Container {
                id: reply.id,
                name: name.trim_start_matches('/').to_owned(),
                image: reply.image.unwrap_or_default(),
                command: reply.command.unwrap_or_default(),
                created_s: reply
                    .created
                    .and_then(|created| u64::try_from(created).ok())
                    .unwrap_or(0),
                compose_working_dir: labels.remove("com.docker.compose.project.working_dir"),
                compose_project: labels.remove("com.docker.compose.project"),
            }
        })
        .collect())
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct StatsReply {
    memory_stats: Option<MemoryStats>,
    blkio_stats: Option<BlkioStats>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct MemoryStats {
    usage: u64,
    stats: Option<HashMap<String, u64>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct BlkioStats {
    io_service_bytes_recursive: Option<Vec<BlkioEntry>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct BlkioEntry {
    op: String,
    value: u64,
}

/// Page-cache keys, most precise first: cgroup v1 reports both `total_inactive_file` and the
/// non-recursive `inactive_file`; cgroup v2 only `inactive_file`; old v1 engines only `cache`.
const RECLAIMABLE_KEYS: [&str; 3] = ["total_inactive_file", "inactive_file", "cache"];

pub(super) fn parse_stats(body: &[u8]) -> Result<ContainerStats> {
    let reply: StatsReply = serde_json::from_slice(body).context("invalid Docker stats reply")?;
    let memory = reply.memory_stats.unwrap_or_default();
    let reclaimable = memory
        .stats
        .as_ref()
        .and_then(|stats| RECLAIMABLE_KEYS.iter().find_map(|key| stats.get(*key)))
        .copied()
        .unwrap_or_default();
    let written_bytes = reply
        .blkio_stats
        .and_then(|blkio| blkio.io_service_bytes_recursive)
        .map(|entries| {
            entries
                .iter()
                .filter(|entry| entry.op.eq_ignore_ascii_case("write"))
                .fold(0_u64, |sum, entry| sum.saturating_add(entry.value))
        });
    Ok(ContainerStats {
        memory_bytes: memory.usage.saturating_sub(reclaimable),
        written_bytes,
    })
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct InspectReply {
    state: InspectState,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct InspectState {
    running: bool,
}

pub(super) fn parse_running(body: &[u8]) -> Result<bool> {
    let reply: InspectReply =
        serde_json::from_slice(body).context("invalid Docker container inspect reply")?;
    Ok(reply.state.running)
}

/// Container ids go into request paths, so only full or short hex ids are accepted.
pub(super) fn checked_id(id: &str) -> Result<&str> {
    if !(12..=64).contains(&id.len()) || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        bail!("invalid container id");
    }
    Ok(id)
}
