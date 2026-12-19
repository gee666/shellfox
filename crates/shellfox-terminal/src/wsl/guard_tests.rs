use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};

const TAB: &str = "7de47674-b4ab-4f61-98de-878b0a05da02";

fn row(pid: u32, written: &str, marker: &[u8], argv: &[u8]) -> String {
    format!(
        "R\t{pid}\t1\t900\t4096\t{written}\t{}\t{}\t{}\t{}",
        STANDARD.encode(marker),
        STANDARD.encode(b"node"),
        STANDARD.encode(b"/usr/bin/node"),
        STANDARD.encode(argv)
    )
}
fn sample(head: &[&str], rows: &[String]) -> Vec<u8> {
    let mut text = vec![HEADER.to_owned()];
    text.extend(head.iter().map(|line| line.to_string()));
    text.extend_from_slice(rows);
    text.push("END".into());
    (text.join("\n") + "\n").into_bytes()
}
const HEAD: [&str; 3] = ["M 1000 400", "P 1.25 0.50", "D 8192 2048"];

#[test]
fn a_sample_keeps_memory_pressure_disk_and_marked_rows() {
    let marker = format!("SHELLFOX_TERMINAL_MARKER={TAB}");
    // The shell script ends grep's marker entry with NUL; Python doesn't.
    let shell_marker = format!("{marker}\0");
    let output = sample(
        &HEAD,
        &[
            row(42, "123", marker.as_bytes(), b"node\0/pkg/cli.js\0"),
            row(43, "-", shell_marker.as_bytes(), b"sleep\0\xff\0"),
            "E".into(),
        ],
    );
    let parsed = parse_guard_sample(&output).unwrap();
    assert_eq!(
        (parsed.mem_total, parsed.mem_available),
        (1_024_000, 409_600)
    );
    assert_eq!(parsed.psi_some_avg10, Some(1.25));
    assert_eq!(parsed.psi_full_avg10, Some(0.5));
    assert_eq!((parsed.disk_total, parsed.disk_available), (8192, 2048));
    assert!(!parsed.complete);
    let [node, sleep] = &parsed.processes[..] else {
        panic!("two rows")
    };
    assert_eq!((node.pid, node.ppid, node.start_ticks), (42, 1, 900));
    assert_eq!((node.rss_bytes, node.written_bytes), (4096, Some(123)));
    assert_eq!(node.marker, TAB);
    assert_eq!(node.name, "node");
    assert_eq!(node.executable.as_deref(), Some("/usr/bin/node"));
    assert_eq!(node.argv, ["node", "/pkg/cli.js"]);
    assert_eq!(sleep.marker, TAB);
    assert_eq!(sleep.written_bytes, None);
    assert_eq!(sleep.argv, ["sleep", "\u{fffd}"]);
    let unreadable =
        row(44, "0", marker.as_bytes(), b"").replace(&STANDARD.encode(b"/usr/bin/node"), "-");
    let parsed = parse_guard_sample(&sample(&HEAD, &[unreadable])).unwrap();
    assert!(parsed.processes[0].executable.is_none() && parsed.processes[0].argv.is_empty());
}

#[test]
fn missing_pressure_and_ambiguous_markers_are_not_errors() {
    let two = format!("SHELLFOX_TERMINAL_MARKER={TAB}\0SHELLFOX_TERMINAL_MARKER=other");
    let output = sample(
        &["M 1 1", "P - -", "D 1 1"],
        &[row(42, "0", two.as_bytes(), b"x\0")],
    );
    let parsed = parse_guard_sample(&output).unwrap();
    assert_eq!((parsed.psi_some_avg10, parsed.psi_full_avg10), (None, None));
    assert!(parsed.processes.is_empty() && parsed.complete);
}

#[test]
fn malformed_samples_are_rejected_whole() {
    let marker = format!("SHELLFOX_TERMINAL_MARKER={TAB}");
    let good = row(42, "1", marker.as_bytes(), b"x\0");
    let bad_heads: [[&str; 3]; 7] = [
        ["M 1", "P - -", "D 1 1"],
        ["M +1 1", "P - -", "D 1 1"],
        ["M 1 1", "P - 1.00", "D 1 1"],
        ["M 1 1", "P 1 1", "D 1 1"],
        ["M 1 1", "P 101.00 1.00", "D 1 1"],
        ["P - -", "M 1 1", "D 1 1"],
        ["M 1 1", "P - -", "D -1 1"],
    ];
    for head in bad_heads {
        assert!(parse_guard_sample(&sample(&head, std::slice::from_ref(&good))).is_err());
    }
    for bad in [
        good.replace("\t42\t", "\t0\t"),
        good.replace("\t42\t", "\t4294967296\t"),
        good.replace("\t900\t", "\t\t"),
        good.replace("\t1\t", "\t1 \t"),
        good.replace('\t', " "),
        format!("{good}\textra"),
        "X".into(),
        String::new(),
    ] {
        assert!(parse_guard_sample(&sample(&HEAD, &[bad])).is_err());
    }
    assert!(parse_guard_sample(&sample(&HEAD, &[])[..20]).is_err());
    assert!(parse_guard_sample(b"SHELLFOX_GUARD_1\nEND\n").is_err());
}

#[test]
fn kill_output_names_only_requested_pids_once() {
    let ok = b"SHELLFOX_GUARD_KILL_1\nK 42\nK 7\nEND\n";
    assert_eq!(parse_guard_kill(ok, &[7, 42, 9]).unwrap(), [42, 7]);
    assert!(parse_guard_kill(b"SHELLFOX_GUARD_KILL_1\nEND\n", &[1])
        .unwrap()
        .is_empty());
    for bad in [
        &b"SHELLFOX_GUARD_KILL_1\nK 8\nEND\n"[..],
        b"SHELLFOX_GUARD_KILL_1\nK 7\nK 7\nEND\n",
        b"SHELLFOX_GUARD_KILL_1\nK +7\nEND\n",
        b"SHELLFOX_GUARD_KILL_1\nK 7\n",
        b"K 7\nEND\n",
    ] {
        assert!(parse_guard_kill(bad, &[7]).is_err());
    }
}

#[cfg(windows)]
#[test]
fn kill_arguments_carry_only_numbers_and_a_plain_marker() {
    let target = |pid, ticks, marker: &str| (pid, ticks, marker.to_owned());
    assert_eq!(
        kill_arguments(&[target(42, 900, TAB)]).unwrap(),
        [format!("42:900:{TAB}")]
    );
    for bad in [
        target(1, 900, TAB),
        target(42, 0, TAB),
        target(42, 900, ""),
        target(42, 900, "a:b"),
        target(42, 900, "a b"),
        target(42, 900, &"x".repeat(65)),
    ] {
        assert!(kill_arguments(&[bad]).is_err());
    }
    let many = vec![target(42, 900, TAB); MAX_GUARD_KILL_TARGETS + 1];
    assert!(kill_arguments(&many).is_err());
}

#[cfg(windows)]
#[test]
#[ignore = "needs a WSL distribution named in SHELLFOX_WSL_TEST_DISTRO"]
fn a_real_distribution_reports_memory_and_disk() {
    let distro = std::env::var("SHELLFOX_WSL_TEST_DISTRO").expect("WSL distribution");
    let distro = super::super::WslProfileId::parse(&format!("wsl:{distro}")).unwrap();
    let wsl = super::super::OsWsl::discover().unwrap();
    let sample = wsl.guard_sample(&distro, None).unwrap();
    assert!(sample.mem_total > 0 && sample.mem_available <= sample.mem_total);
    assert!(sample.disk_total > 0 && sample.disk_available <= sample.disk_total);
    // A target whose start ticks differ is never killed.
    let stale = [(2, 1, TAB.to_owned())];
    assert!(wsl.guard_kill(&distro, None, &stale).unwrap().is_empty());
}
