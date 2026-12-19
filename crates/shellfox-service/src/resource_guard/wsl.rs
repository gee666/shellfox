//! The WSL2 VM as a machine of its own: its memory and disks, measured inside
//! the guest, and the guest processes that carry a Shellfox tab's marker.
//! Kills go through the guest, never through wsl.exe.
use super::capture::Captured;
use super::host::PSI_FULL_AVG10;
use super::model::{GuestTarget, Machine, Process, Reading, Resource, VictimKey};
use crate::activity::matching::{basename, match_agent};
use shellfox_core::{SettingsProcessRule, TabId};
use shellfox_terminal::wsl::{GuardSample, OsWsl, WslProfileId};
use std::collections::{HashMap, HashSet};

/// The distributions and accounts to sample: every WSL tab's, and each running
/// distribution as its default user when `running` (a Windows tab runs `wsl`).
pub fn targets(tabs: impl Iterator<Item = GuestTarget>, running: bool) -> Vec<GuestTarget> {
    let mut targets: Vec<GuestTarget> = Vec::new();
    for target in tabs {
        if !targets.contains(&target) {
            targets.push(target);
        }
    }
    if running {
        let distros = OsWsl::discover()
            .and_then(|wsl| wsl.running())
            .unwrap_or_default();
        for profile in distros {
            if !targets.iter().any(|t| t.distro == profile.distro()) {
                targets.push(GuestTarget {
                    distro: profile.distro().to_owned(),
                    account: None,
                });
            }
        }
    }
    targets
}

/// Samples `targets` in parallel and adds the VM's readings and the marked processes.
pub fn sample(
    targets: &[GuestTarget],
    markers: &HashMap<String, TabId>,
    rules: &[SettingsProcessRule],
    readings: &mut Vec<Reading>,
    captured: &mut Captured,
) {
    let Ok(wsl) = OsWsl::discover() else {
        return;
    };
    let samples: Vec<(GuestTarget, GuardSample)> = std::thread::scope(|scope| {
        let threads: Vec<_> = targets
            .iter()
            .map(|target| {
                let wsl = &wsl;
                scope.spawn(move || {
                    let profile = WslProfileId::parse(&format!("wsl:{}", target.distro)).ok()?;
                    let sample = wsl.guard_sample(&profile, target.account.as_deref()).ok()?;
                    Some((target.clone(), sample))
                })
            })
            .collect();
        threads
            .into_iter()
            .filter_map(|thread| thread.join().ok().flatten())
            .collect()
    });
    for (index, (target, sample)) in samples.iter().enumerate() {
        // Every distribution shares the VM's memory.
        if index == 0 {
            readings.push(Reading {
                resource: Resource::Memory {
                    machine: Machine::Wsl,
                },
                total: sample.mem_total,
                free: sample.mem_available,
                pressure: sample
                    .psi_full_avg10
                    .is_some_and(|avg| avg >= PSI_FULL_AVG10),
            });
        }
        readings.push(Reading {
            resource: Resource::Disk {
                machine: Machine::Wsl,
                path: format!("{} /", target.distro),
            },
            total: sample.disk_total,
            free: sample.disk_available,
            pressure: false,
        });
        add_processes(target, sample, markers, rules, captured);
    }
}

fn add_processes(
    target: &GuestTarget,
    sample: &GuardSample,
    markers: &HashMap<String, TabId>,
    rules: &[SettingsProcessRule],
    captured: &mut Captured,
) {
    let marked: HashSet<(u32, &str)> = sample
        .processes
        .iter()
        .map(|p| (p.pid, p.marker.as_str()))
        .collect();
    for row in &sample.processes {
        let Some(tab) = markers.get(&row.marker).copied() else {
            continue;
        };
        let agent = row.executable.as_deref().is_some_and(|executable| {
            match_agent(executable, Some(&row.name), Some(&row.argv), rules, false).0
        });
        let process = Process {
            key: VictimKey::Guest {
                target: target.clone(),
                pid: row.pid,
                ticks: row.start_ticks,
                marker: row.marker.clone(),
            },
            tab: Some(tab),
            machine: Machine::Wsl,
            pid: row.pid,
            parent: Some(row.ppid),
            name: row
                .executable
                .as_deref()
                .map_or_else(|| row.name.clone(), |e| basename(e, false).to_owned()),
            command_line: row.argv.join(" "),
            memory: row.rss_bytes,
            written: row.written_bytes,
            // Start ticks only order processes within the VM.
            started_ms: row.start_ticks,
            // The tab's shell is the topmost process with its marker.
            root: !marked.contains(&(row.ppid, row.marker.as_str())),
            protected: agent || row.executable.is_none(),
        };
        captured.add(process, agent);
    }
}

/// SIGKILLs `members` through their guest. Returns how many were signalled.
pub fn kill(members: &[VictimKey]) -> usize {
    let Ok(wsl) = OsWsl::discover() else {
        return 0;
    };
    let mut groups: HashMap<&GuestTarget, Vec<(u32, u64, String)>> = HashMap::new();
    for member in members {
        if let VictimKey::Guest {
            target,
            pid,
            ticks,
            marker,
        } = member
        {
            groups
                .entry(target)
                .or_default()
                .push((*pid, *ticks, marker.clone()));
        }
    }
    groups
        .into_iter()
        .filter_map(|(target, targets)| {
            let profile = WslProfileId::parse(&format!("wsl:{}", target.distro)).ok()?;
            wsl.guard_kill(&profile, target.account.as_deref(), &targets)
                .ok()
        })
        .map(|killed| killed.len())
        .sum()
}

/// The Windows folders that hold each distribution's virtual disk.
pub fn disk_folders() -> Vec<std::path::PathBuf> {
    shellfox_terminal::wsl::distribution_base_paths()
        .into_iter()
        .map(|(_, path)| path)
        .collect()
}
