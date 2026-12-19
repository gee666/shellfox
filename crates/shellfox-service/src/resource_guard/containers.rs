//! Containers, through the Docker Engine API (Podman's too). They escape the
//! tabs' process trees, so they are counted and killed through the engine, and
//! tied to a tab where possible: by a container CLI running in that tab when the
//! container was created, or by the Compose project folder being the tab's folder.
use super::capture::{Captured, TabInput};
use super::docker::{Backend, Container, Docker};
use super::model::{Machine, Process, Reading, Resource, VictimKey};
use shellfox_core::TabId;
use std::collections::HashMap;
use std::path::Path;

const RECONNECT_MS: u64 = 60_000;
/// More containers than this are left out of a check.
const MAX_CONTAINERS: usize = 64;
/// A container created this long before its CLI started still belongs to it.
const CLI_SLACK_MS: u64 = 2_000;

#[derive(Default)]
pub struct Containers {
    docker: Option<Docker>,
    next_connect_ms: u64,
    absent_logged: bool,
    owners: HashMap<String, TabId>,
}
impl Containers {
    /// Adds this check's containers to `captured`, and the container VM's memory
    /// to `readings` when the engine runs one. Returns where containers run.
    pub fn sample(
        &mut self,
        now_ms: u64,
        tabs: &[TabInput],
        captured: &mut Captured,
        readings: &mut Vec<Reading>,
        log: &mut Vec<String>,
    ) -> Option<Machine> {
        if self.docker.is_none() && now_ms >= self.next_connect_ms {
            self.next_connect_ms = now_ms.saturating_add(RECONNECT_MS);
            self.docker = Docker::connect();
            match &self.docker {
                Some(docker) => log.push(format!(
                    "Watching containers through the {}.",
                    docker.describe()
                )),
                None if !self.absent_logged => {
                    self.absent_logged = true;
                    log.push(
                        "No Docker or Podman engine answered; containers are not watched.".into(),
                    );
                }
                None => {}
            }
        }
        let docker = self.docker.as_ref()?;
        let listed = docker
            .engine()
            .and_then(|engine| Ok((engine, docker.containers()?)));
        let Ok((engine, containers)) = listed else {
            // Gone or broken: look for an engine again later.
            self.docker = None;
            return None;
        };
        let machine = match engine.backend {
            Backend::Native => Machine::Host,
            Backend::Wsl => Machine::Wsl,
            Backend::Vm => Machine::ContainerVm,
        };
        self.owners
            .retain(|id, _| containers.iter().any(|c| c.id == *id));
        let mut used = 0u64;
        for container in containers.iter().take(MAX_CONTAINERS) {
            let Ok(stats) = docker.stats(&container.id) else {
                continue;
            };
            used = used.saturating_add(stats.memory_bytes);
            let tab = owner(&mut self.owners, container, tabs, captured);
            captured.add(
                Process {
                    key: VictimKey::Container {
                        id: container.id.clone(),
                    },
                    tab,
                    machine,
                    pid: 0,
                    parent: None,
                    name: format!("container {} ({})", container.name, container.image),
                    command_line: format!("{} {}", container.image, container.command),
                    memory: stats.memory_bytes,
                    written: stats.written_bytes,
                    started_ms: container.created_s.saturating_mul(1000),
                    root: false,
                    protected: false,
                },
                false,
            );
        }
        // A VM is a machine of its own. Native and WSL2 containers are already
        // in this host's or the WSL VM's memory, so they aren't counted twice.
        if machine == Machine::ContainerVm && engine.mem_total > 0 {
            readings.push(Reading {
                resource: Resource::Memory { machine },
                total: engine.mem_total,
                free: engine.mem_total.saturating_sub(used),
                pressure: false,
            });
        }
        Some(machine)
    }
    /// Stops the container, then kills it if it still runs.
    pub fn stop(&self, id: &str) -> bool {
        self.docker
            .as_ref()
            .is_some_and(|docker| docker.stop(id, 3).is_ok())
    }
}
/// The tab that started `container`, once one is certain.
fn owner(
    owners: &mut HashMap<String, TabId>,
    container: &Container,
    tabs: &[TabInput],
    captured: &Captured,
) -> Option<TabId> {
    if let Some(tab) = owners.get(&container.id) {
        return Some(*tab);
    }
    let created = container.created_s.saturating_mul(1000);
    let by_cli: Vec<TabId> = captured
        .container_clis
        .iter()
        .filter(|(_, started)| started.saturating_sub(CLI_SLACK_MS) <= created)
        .map(|(tab, _)| *tab)
        .collect::<std::collections::HashSet<_>>()
        .into_iter()
        .collect();
    let by_folder: Vec<TabId> = container
        .compose_working_dir
        .as_deref()
        .map(|dir| {
            tabs.iter()
                .filter(|t| t.cwd.as_deref().is_some_and(|cwd| same_folder(cwd, dir)))
                .map(|t| t.tab)
                .collect()
        })
        .unwrap_or_default();
    let tab = match (by_cli.as_slice(), by_folder.as_slice()) {
        ([tab], _) | ([], [tab]) => *tab,
        _ => return None,
    };
    owners.insert(container.id.clone(), tab);
    Some(tab)
}
/// The tab's folder is the Compose project folder or inside it.
fn same_folder(cwd: &Path, project: &str) -> bool {
    let normalize = |text: &str| {
        let text = text.replace('\\', "/");
        let text = text.trim_end_matches('/');
        if cfg!(windows) {
            text.to_lowercase()
        } else {
            text.to_owned()
        }
    };
    let (cwd, project) = (normalize(&cwd.to_string_lossy()), normalize(project));
    !project.is_empty() && (cwd == project || cwd.starts_with(&format!("{project}/")))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compose_folders_match_the_tab_folder_or_a_parent() {
        assert!(same_folder(Path::new("/work/app"), "/work/app/"));
        assert!(same_folder(Path::new("/work/app/api"), "/work/app"));
        assert!(!same_folder(Path::new("/work/application"), "/work/app"));
        assert!(!same_folder(Path::new("/work"), ""));
    }
}
