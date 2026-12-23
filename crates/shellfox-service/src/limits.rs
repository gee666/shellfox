//! Caps that must hold for the most terminals a host may be set to run.
pub(crate) const TERMINALS: usize = shellfox_core::MAX_TERMINALS_LIMIT as usize;
/// Local clients. Each `terminals wait` or `run` is one, beside the desktop's.
pub(crate) const CLIENTS: usize = 2 * TERMINALS;
/// Views of terminals: a controller and an observer for each.
pub(crate) const VIEWS: usize = 2 * TERMINALS;
/// Reads one client may have waiting: one per view plus its change feeds.
pub(crate) const WAITING_READS: usize = VIEWS + 8;
/// Held reads plus ordinary requests, over all clients.
pub(crate) const CONNECTIONS: usize = VIEWS + 32;

/// A terminal and its clients take several descriptors each, and macOS gives an
/// app 256. Terminals inherit the higher limit, which programs don't notice.
#[cfg(unix)]
pub(crate) fn raise_open_files() {
    use rustix::process::{getrlimit, setrlimit, Resource, Rlimit};
    // Under macOS's OPEN_MAX, above which it refuses any value.
    const WANTED: u64 = 8192;
    let limit = getrlimit(Resource::Nofile);
    let wanted = limit.maximum.map_or(WANTED, |most| most.min(WANTED));
    if limit.current.is_some_and(|current| current < wanted) {
        let raised = Rlimit {
            current: Some(wanted),
            maximum: limit.maximum,
        };
        if let Err(error) = setrlimit(Resource::Nofile, raised) {
            eprintln!("Shellfox host: could not raise the open file limit: {error}");
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    #[test]
    fn the_open_file_limit_only_goes_up() {
        use rustix::process::{getrlimit, Resource};
        let before = getrlimit(Resource::Nofile);
        super::raise_open_files();
        let after = getrlimit(Resource::Nofile);
        assert_eq!(after.maximum, before.maximum);
        let open = |limit: Option<u64>| limit.unwrap_or(u64::MAX);
        assert!(open(after.current) >= open(before.current));
        assert!(open(after.current) >= open(after.maximum).min(8192));
    }
}
