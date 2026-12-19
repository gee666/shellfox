//! This machine's available memory, memory pressure and free disk space.
use super::model::{Machine, Reading, Resource};
use std::path::{Path, PathBuf};

/// Linux PSI `full avg10` at or above this counts as memory pressure.
pub const PSI_FULL_AVG10: f64 = 10.0;

pub struct HostProbe {
    system: sysinfo::System,
    disks: sysinfo::Disks,
}
impl HostProbe {
    pub fn new() -> Self {
        Self {
            system: sysinfo::System::new(),
            disks: sysinfo::Disks::new(),
        }
    }
    /// Available memory: MemAvailable on Linux, ullAvailPhys on Windows, free,
    /// inactive and purgeable pages on macOS.
    pub fn memory(&mut self) -> Reading {
        self.system.refresh_memory();
        Reading {
            resource: Resource::Memory {
                machine: Machine::Host,
            },
            total: self.system.total_memory(),
            free: self.system.available_memory(),
            pressure: pressure(),
        }
    }
    /// One reading per disk that holds one of `paths`, by mount point.
    pub fn disks(&mut self, paths: &[PathBuf]) -> Vec<Reading> {
        self.disks.refresh_list();
        let mut readings: Vec<Reading> = Vec::new();
        for path in paths {
            let Some(disk) = self
                .disks
                .list()
                .iter()
                .filter(|disk| disk.total_space() > 0 && contains(disk.mount_point(), path))
                .max_by_key(|disk| disk.mount_point().as_os_str().len())
            else {
                continue;
            };
            let label = disk.mount_point().display().to_string();
            if readings
                .iter()
                .any(|r| matches!(&r.resource, Resource::Disk { path, .. } if *path == label))
            {
                continue;
            }
            readings.push(Reading {
                resource: Resource::Disk {
                    machine: Machine::Host,
                    path: label,
                },
                total: disk.total_space(),
                free: disk.available_space(),
                pressure: false,
            });
        }
        readings
    }
}
fn contains(mount: &Path, path: &Path) -> bool {
    if cfg!(windows) {
        let lower = |p: &Path| p.to_string_lossy().to_lowercase().replace('/', "\\");
        lower(path).starts_with(&lower(mount))
    } else {
        path.starts_with(mount)
    }
}

/// The disks `auto` covers besides the tabs' folders: the system drive, the
/// home folder and Shellfox's data.
pub fn auto_paths(data: &Path) -> Vec<PathBuf> {
    let mut paths = vec![data.to_path_buf()];
    if cfg!(windows) {
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        paths.push(PathBuf::from(format!("{drive}\\")));
    } else {
        paths.push(PathBuf::from("/"));
    }
    if let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        paths.push(PathBuf::from(home));
    }
    paths
}

/// Memory pressure the OS reports before available memory runs out: Linux
/// PSI (some task stalled on memory 10% of the last 10 s), or macOS's
/// pressure level at warn or above.
fn pressure() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/pressure/memory")
            .ok()
            .and_then(|text| psi_full_avg10(&text))
            .is_some_and(|avg| avg >= PSI_FULL_AVG10)
    }
    #[cfg(target_os = "macos")]
    {
        let mut level: libc::c_int = 0;
        let mut size = std::mem::size_of::<libc::c_int>();
        // SAFETY: a read-only sysctl into a correctly sized integer.
        let read = unsafe {
            libc::sysctlbyname(
                c"kern.memorystatus_vm_pressure_level".as_ptr(),
                (&mut level as *mut libc::c_int).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        read == 0 && level >= 2
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        false
    }
}
/// `full avg10` of /proc/pressure/memory.
#[cfg(any(target_os = "linux", test))]
fn psi_full_avg10(text: &str) -> Option<f64> {
    let line = text.lines().find(|line| line.starts_with("full "))?;
    line.split_whitespace()
        .find_map(|field| field.strip_prefix("avg10="))?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn psi_reads_the_full_line() {
        let text = "some avg10=50.00 avg60=1 avg300=0 total=1\nfull avg10=12.50 avg60=0 avg300=0 total=1\n";
        assert_eq!(psi_full_avg10(text), Some(12.5));
        assert_eq!(psi_full_avg10("some avg10=1"), None);
    }
    #[test]
    fn this_machine_reports_memory_and_its_system_disk() {
        let mut probe = HostProbe::new();
        let memory = probe.memory();
        assert!(memory.total > 0 && memory.free <= memory.total);
        let data = std::env::temp_dir();
        let disks = probe.disks(&auto_paths(&data));
        assert!(!disks.is_empty());
        assert!(disks.iter().all(|d| d.free <= d.total));
    }
}
