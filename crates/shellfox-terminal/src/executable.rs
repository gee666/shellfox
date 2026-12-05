//! Finds a program the way a shell would, from a child's own cwd and PATH.
//! Automation pipes and PTY commands share it, so both find the same file.
use anyhow::Result;
use std::path::{Path, PathBuf};

/// `value` reads the child's environment: case-insensitively on Windows.
/// Windows accepts only `.exe` and `.com`: batch files reparse their
/// arguments as command text, so they must go through `cmd.exe` explicitly.
#[cfg(windows)]
pub(crate) fn resolve(
    executable: &str,
    cwd: &Path,
    value: &dyn Fn(&str) -> Option<String>,
) -> Result<PathBuf> {
    let pathext = value("PATHEXT").unwrap_or_else(|| ".COM;.EXE".into());
    let extensions: Vec<_> = pathext
        .split(';')
        .filter(|s| s.eq_ignore_ascii_case(".exe") || s.eq_ignore_ascii_case(".com"))
        .collect();
    let mut suffixes = vec![""];
    if Path::new(executable).extension().is_none() {
        suffixes.extend(extensions);
    }
    let explicit = Path::new(executable).is_absolute() || executable.contains(['/', '\\']);
    let mut dirs = vec![cwd.to_path_buf()];
    if !explicit {
        let path = value("PATH").unwrap_or_default();
        dirs.extend(path.split(';').filter_map(|s| {
            let directory = s
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(s);
            (!directory.is_empty()).then(|| cwd.join(directory))
        }));
    }
    for dir in dirs {
        for suffix in &suffixes {
            let path = dir.join(format!("{executable}{suffix}"));
            let native = path
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("exe") || s.eq_ignore_ascii_case("com"));
            if native && path.is_file() {
                return Ok(path);
            }
        }
    }
    anyhow::bail!("Executable not found. Run batch scripts explicitly through cmd.exe.")
}

#[cfg(unix)]
pub(crate) fn resolve(
    executable: &str,
    cwd: &Path,
    value: &dyn Fn(&str) -> Option<String>,
) -> Result<PathBuf> {
    use anyhow::Context;
    use std::os::unix::fs::PermissionsExt;
    let program = Path::new(executable);
    let candidates = if program.is_absolute() || executable.contains('/') {
        vec![cwd.join(program)]
    } else {
        value("PATH")
            .map(|path| {
                std::env::split_paths(&path)
                    .map(|path| cwd.join(path).join(program))
                    .collect()
            })
            .unwrap_or_else(|| {
                vec![
                    Path::new("/usr/bin").join(program),
                    Path::new("/bin").join(program),
                ]
            })
    };
    for candidate in candidates {
        if let Ok(metadata) = std::fs::metadata(&candidate) {
            if metadata.is_file() && metadata.permissions().mode() & 0o111 != 0 {
                return std::fs::canonicalize(candidate).context("Resolve executable.");
            }
        }
    }
    anyhow::bail!("Executable not found in the cwd or PATH.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_name_is_found_on_path_and_a_missing_one_fails() {
        let here = std::env::current_exe().unwrap();
        let dir = here.parent().unwrap();
        let name = here.file_stem().unwrap().to_str().unwrap();
        let path = dir.to_str().unwrap().to_owned();
        let env = move |key: &str| key.eq_ignore_ascii_case("PATH").then(|| path.clone());
        let found = resolve(name, &std::env::temp_dir(), &env).unwrap();
        assert_eq!(
            std::fs::canonicalize(found).unwrap(),
            std::fs::canonicalize(&here).unwrap()
        );
        assert!(resolve("shellfox-no-such-program", dir, &env).is_err());
    }
}
