//! The resource guard's view of a WSL guest: the VM's memory, the root
//! filesystem and the account's processes that carry a tab marker, and a kill
//! limited to processes whose start ticks and marker still match.
use super::guest_processes::{decode, marker_value, MAX_MARKER_ENCODED};
use super::WslError;

#[cfg(windows)]
const PYTHON: &str = include_str!("../../../../native/wsl/guard-sample.py");
#[cfg(windows)]
const SHELL: &str = include_str!("../../../../native/wsl/guard-sample.sh");
#[cfg(windows)]
const KILL: &str = include_str!("../../../../native/wsl/guard-kill.sh");
const HEADER: &str = "SHELLFOX_GUARD_1";
const KILL_HEADER: &str = "SHELLFOX_GUARD_KILL_1";
const MAX_OUTPUT: usize = 8 * 1024 * 1024;
const MAX_ROWS: usize = 20_000;
/// Keeps the wsl.exe command line well under Windows' 32 767 characters.
pub const MAX_GUARD_KILL_TARGETS: usize = 128;

/// One marked guest process. Sensitive and transient: neither Debug nor Serialize.
pub struct GuardProcess {
    pub pid: u32,
    pub ppid: u32,
    /// Field 22 of /proc/<pid>/stat, the process's birth.
    pub start_ticks: u64,
    pub rss_bytes: u64,
    /// `write_bytes` from /proc/<pid>/io, if readable.
    pub written_bytes: Option<u64>,
    /// The SHELLFOX_TERMINAL_MARKER value.
    pub marker: String,
    pub name: String,
    /// /proc/<pid>/exe without a " (deleted)" suffix, if readable.
    pub executable: Option<String>,
    /// The command line split on NUL, at most 64 KiB of it.
    pub argv: Vec<String>,
}
pub struct GuardSample {
    /// The WSL2 VM's memory in bytes, shared by all its distributions.
    pub mem_total: u64,
    pub mem_available: u64,
    /// /proc/pressure/memory avg10, where the kernel reports it.
    pub psi_some_avg10: Option<f64>,
    pub psi_full_avg10: Option<f64>,
    /// The guest's root filesystem in bytes.
    pub disk_total: u64,
    pub disk_available: u64,
    pub processes: Vec<GuardProcess>,
    /// False when some process could not be read, so a marked one may be missing.
    pub complete: bool,
}

#[cfg(windows)]
impl super::OsWsl {
    /// Samples `distro` as `account`, or as its default user: guest Python
    /// first, then `/bin/sh` if Python fails. The scripts get no arguments.
    pub fn guard_sample(
        &self,
        distro: &super::WslProfileId,
        account: Option<&str>,
    ) -> Result<GuardSample, WslError> {
        let run = |program: &[&str]| {
            self.guest_exec(distro, account, program, MAX_OUTPUT)
                .and_then(|output| parse_guard_sample(&output))
        };
        match run(&["/usr/bin/python3", "-I", "-S", "-c", PYTHON]) {
            Err(WslError::Deadline) => Err(WslError::Deadline),
            Err(_) => run(&["/bin/sh", "-c", SHELL]),
            sampled => sampled,
        }
    }

    /// SIGKILLs each `(pid, start ticks, marker)` whose start ticks and only
    /// marker still match in the guest. Returns the PIDs signalled.
    pub fn guard_kill(
        &self,
        distro: &super::WslProfileId,
        account: Option<&str>,
        targets: &[(u32, u64, String)],
    ) -> Result<Vec<u32>, WslError> {
        if targets.is_empty() {
            return Ok(Vec::new());
        }
        let arguments = kill_arguments(targets)?;
        let mut program = vec!["/bin/sh", "-c", KILL, "sh"];
        program.extend(arguments.iter().map(String::as_str));
        let output = self.guest_exec(distro, account, &program, 64 * 1024)?;
        let requested: Vec<u32> = targets.iter().map(|(pid, _, _)| *pid).collect();
        parse_guard_kill(&output, &requested)
    }
}

/// `pid:ticks:marker` per target. Only numbers and a plain marker reach the guest.
#[cfg(windows)]
fn kill_arguments(targets: &[(u32, u64, String)]) -> Result<Vec<String>, WslError> {
    if targets.len() > MAX_GUARD_KILL_TARGETS {
        return Err(WslError::InvalidRequest);
    }
    targets
        .iter()
        .map(|(pid, ticks, marker)| {
            let valid = (2..=i32::MAX as u32).contains(pid)
                && *ticks > 0
                && !marker.is_empty()
                && marker.len() <= 64
                && marker.bytes().all(|b| b.is_ascii_graphic() && b != b':');
            valid
                .then(|| format!("{pid}:{ticks}:{marker}"))
                .ok_or(WslError::InvalidRequest)
        })
        .collect()
}

/// Parses the sample scripts' output: a header, `M`, `P` and `D` in that
/// order, `R` rows, `E` for an unreadable process and a final `END`.
/// Anything else rejects the whole sample.
pub fn parse_guard_sample(output: &[u8]) -> Result<GuardSample, WslError> {
    if output.len() > MAX_OUTPUT {
        return Err(WslError::Protocol);
    }
    let text = std::str::from_utf8(output).map_err(|_| WslError::Protocol)?;
    let mut lines = text.strip_suffix('\n').unwrap_or(text).split('\n');
    if lines.next() != Some(HEADER) || lines.next_back() != Some("END") {
        return Err(WslError::Protocol);
    }
    let mut pair = |tag: &str| -> Result<(String, String), WslError> {
        let fields: Vec<&str> = lines.next().unwrap_or_default().split(' ').collect();
        match fields[..] {
            [found, a, b] if found == tag => Ok((a.to_owned(), b.to_owned())),
            _ => Err(WslError::Protocol),
        }
    };
    let (total, available) = pair("M")?;
    let (some, full) = pair("P")?;
    let (disk_total, disk_available) = pair("D")?;
    let kib = |field: &str| number(field)?.checked_mul(1024).ok_or(WslError::Protocol);
    let (psi_some_avg10, psi_full_avg10) = match (some.as_str(), full.as_str()) {
        ("-", "-") => (None, None),
        (some, full) => (Some(pressure(some)?), Some(pressure(full)?)),
    };
    let mut sample = GuardSample {
        mem_total: kib(&total)?,
        mem_available: kib(&available)?,
        psi_some_avg10,
        psi_full_avg10,
        disk_total: number(&disk_total)?,
        disk_available: number(&disk_available)?,
        processes: Vec::new(),
        complete: true,
    };
    for line in lines {
        if line == "E" {
            sample.complete = false;
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let ["R", pid, ppid, ticks, rss, written, marker, name, executable, argv] = fields[..]
        else {
            return Err(WslError::Protocol);
        };
        if sample.processes.len() >= MAX_ROWS {
            return Err(WslError::Protocol);
        }
        let pid = u32::try_from(number(pid)?).map_err(|_| WslError::Protocol)?;
        let ppid = u32::try_from(number(ppid)?).map_err(|_| WslError::Protocol)?;
        let start_ticks = number(ticks)?;
        let rss_bytes = number(rss)?;
        let written_bytes = match written {
            "-" => None,
            written => Some(number(written)?),
        };
        let name = decode(name)?.ok_or(WslError::Protocol)?;
        let executable = decode(executable)?;
        let argv = decode(argv)?.ok_or(WslError::Protocol)?;
        if pid == 0 || start_ticks == 0 {
            return Err(WslError::Protocol);
        }
        if marker.len() > MAX_MARKER_ENCODED {
            sample.complete = false;
            continue;
        }
        let Some(marker) = marker_value(&decode(marker)?.ok_or(WslError::Protocol)?) else {
            continue;
        };
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        let argv = if argv.is_empty() {
            Vec::new()
        } else {
            let argv = argv.strip_suffix(b"\0").unwrap_or(&argv);
            argv.split(|&b| b == 0).map(text).collect()
        };
        sample.processes.push(GuardProcess {
            pid,
            ppid,
            start_ticks,
            rss_bytes,
            written_bytes,
            marker,
            name: text(&name),
            executable: executable.as_deref().map(text),
            argv,
        });
    }
    Ok(sample)
}

/// Parses the kill script's output: a header, `K <pid>` per process
/// signalled, each one requested and named once, and `END`.
pub fn parse_guard_kill(output: &[u8], requested: &[u32]) -> Result<Vec<u32>, WslError> {
    let text = std::str::from_utf8(output).map_err(|_| WslError::Protocol)?;
    let mut lines = text.strip_suffix('\n').unwrap_or(text).split('\n');
    if lines.next() != Some(KILL_HEADER) || lines.next_back() != Some("END") {
        return Err(WslError::Protocol);
    }
    let mut killed = Vec::new();
    for line in lines {
        let pid = line
            .strip_prefix("K ")
            .ok_or(WslError::Protocol)
            .and_then(number)?;
        let pid = u32::try_from(pid).map_err(|_| WslError::Protocol)?;
        if !requested.contains(&pid) || killed.contains(&pid) {
            return Err(WslError::Protocol);
        }
        killed.push(pid);
    }
    Ok(killed)
}

/// Plain decimal digits only: no sign, space or empty field.
fn number(field: &str) -> Result<u64, WslError> {
    if field.is_empty() || field.len() > 20 || !field.bytes().all(|b| b.is_ascii_digit()) {
        return Err(WslError::Protocol);
    }
    field.parse().map_err(|_| WslError::Protocol)
}

/// A PSI average: a percentage with a decimal point.
fn pressure(field: &str) -> Result<f64, WslError> {
    let (whole, fraction) = field.split_once('.').ok_or(WslError::Protocol)?;
    number(whole)?;
    number(fraction)?;
    field
        .parse::<f64>()
        .ok()
        .filter(|value| (0.0..=100.0).contains(value))
        .ok_or(WslError::Protocol)
}

#[cfg(test)]
#[path = "guard_tests.rs"]
mod tests;
