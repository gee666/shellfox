use super::*;

const BODY: &[u8] = b"shellfox installer bytes";

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[test]
fn an_interrupted_download_continues_from_its_partial_file() {
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("ShellfoxSetup.exe");
    let size = BODY.len() as u64;
    let mut first = Partial::open(&file, size, &digest(BODY)).unwrap();
    first.accept(200, None).unwrap();
    first.write(&BODY[..10]).unwrap();
    // The connection drops here: finish keeps the bytes for the next attempt.
    let error = first.finish().unwrap_err();
    assert_eq!(Failure::of(&error), Failure::Offline);
    let mut second = Partial::open(&file, size, &digest(BODY)).unwrap();
    assert_eq!(second.received(), 10);
    assert_eq!(second.range().as_deref(), Some("bytes=10-"));
    second
        .accept(206, Some(&format!("bytes 10-{}/{size}", size - 1)))
        .unwrap();
    second.write(&BODY[10..]).unwrap();
    assert_eq!(second.finish().unwrap(), file);
    assert_eq!(fs::read(&file).unwrap(), BODY);
    assert!(verified(&file, size, &digest(BODY)).unwrap());
}

#[test]
fn a_server_ignoring_the_range_restarts_the_file() {
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("asset");
    let size = BODY.len() as u64;
    let mut first = Partial::open(&file, size, &digest(BODY)).unwrap();
    first.write(b"garbage").unwrap();
    drop(first);
    let mut second = Partial::open(&file, size, &digest(BODY)).unwrap();
    second.accept(200, None).unwrap();
    assert_eq!(second.received(), 0);
    second.write(BODY).unwrap();
    second.finish().unwrap();
    assert_eq!(fs::read(&file).unwrap(), BODY);
}

#[test]
fn a_wrong_range_or_digest_discards_the_partial_file() {
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("asset");
    let size = BODY.len() as u64;
    let mut partial = Partial::open(&file, size, &digest(BODY)).unwrap();
    partial.write(&BODY[..4]).unwrap();
    drop(partial);
    let mut partial = Partial::open(&file, size, &digest(BODY)).unwrap();
    assert!(partial.accept(206, Some("bytes 0-3/4")).is_err());
    assert_eq!(partial.received(), 0);
    partial.write(b"shellfox installer bytez").unwrap();
    let error = partial.finish().unwrap_err();
    assert_eq!(Failure::of(&error), Failure::Corrupt);
    assert!(!part_path(&file).exists() && !file.exists());
}

#[test]
fn oversized_downloads_are_corrupt() {
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("asset");
    let mut partial = Partial::open(&file, 3, &digest(b"abc")).unwrap();
    let error = partial.write(b"abcd").unwrap_err();
    assert_eq!(Failure::of(&error), Failure::Corrupt);
}

#[test]
fn io_errors_explain_disk_and_permission_problems() {
    let full = anyhow::Error::from(io::Error::from(io::ErrorKind::StorageFull)).context("save");
    assert_eq!(Failure::of(&full), Failure::DiskFull);
    let denied = anyhow::Error::from(io::Error::from(io::ErrorKind::PermissionDenied));
    assert_eq!(Failure::of(&denied), Failure::Denied);
    assert_eq!(Failure::of(&anyhow::anyhow!("reset")), Failure::Offline);
}

#[test]
fn a_slot_is_per_digest_and_removes_other_downloads() {
    let scratch = tempfile::tempdir().unwrap();
    let old = slot(scratch.path(), "ShellfoxSetup.exe", &"a".repeat(64)).unwrap();
    fs::write(part_path(&old), b"old release").unwrap();
    fs::write(scratch.path().join("stray"), b"x").unwrap();
    let new = slot(scratch.path(), "ShellfoxSetup.exe", &"b".repeat(64)).unwrap();
    assert_eq!(
        new,
        scratch
            .path()
            .join("b".repeat(16))
            .join("ShellfoxSetup.exe")
    );
    let left: Vec<_> = fs::read_dir(scratch.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(left, ["b".repeat(16)]);
    // The same digest keeps its partial file.
    fs::write(part_path(&new), b"half").unwrap();
    slot(scratch.path(), "ShellfoxSetup.exe", &"b".repeat(64)).unwrap();
    assert!(part_path(&new).is_file());
    assert!(slot(scratch.path(), "../x", &"b".repeat(64)).is_err());
}
