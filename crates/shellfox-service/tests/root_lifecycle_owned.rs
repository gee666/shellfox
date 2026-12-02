//! A data root that a real host used through its features must start again.
//! Each feature leaves its entries in the root; the next `plan` and start
//! must accept every one of them (0.10.0-beta.5 refused its own `uploads`).
#[path = "support/native_bootstrap_owned.rs"]
mod support;
use anyhow::{ensure, Result};
use shellfox_core::{window_state::WindowState, CreateSession, ProfileId, SessionId};
use shellfox_host::HostRequest;
use shellfox_service::{
    local::{LocalBootstrap, LocalClient},
    local_api::LocalApiRequest,
    native::{NativeAction, NativeResponse},
    startup_error::StartupError,
};

#[test]
fn a_root_used_through_every_feature_starts_again() -> Result<()> {
    let fixture = support::Fixture::new()?;
    let data = fixture.data("used");
    let cwd = fixture.data("").to_string_lossy().into_owned();
    let (helper, digest) = (fixture.helper.clone(), fixture.digest);
    let client_data = data.clone();
    support::cycle(&fixture, &data, |client, _| async move {
        client
            .native(NativeAction::Metadata(HostRequest::CreateSession(
                CreateSession {
                    request_id: SessionId::new(),
                    title: None,
                    cwd,
                    profile_id: ProfileId::default(),
                },
            )))
            .await?;
        let state = WindowState {
            x: 10,
            y: 10,
            width: 800,
            height: 600,
            maximized: false,
            display: None,
        };
        client
            .native(NativeAction::SaveWindowState(state.clone()))
            .await?;
        let NativeResponse::WindowState(Some(saved)) =
            client.native(NativeAction::ReadWindowState).await?
        else {
            anyhow::bail!("window state not saved");
        };
        ensure!(saved == state);
        // Keep-awake changes the lid policy on Windows; run it elsewhere only.
        if !cfg!(windows) {
            let local = LocalClient::connect(&client_data, &helper, digest).await?;
            let _ = local.set_power(true).await;
            let _ = local.set_power(false).await;
            local.disconnect().await?;
        }
        client.execute(LocalApiRequest::Snapshot {}).await?;
        Ok(())
    })?;
    // The terminal upload inbox, as remote/uploads.rs opens it on the first upload.
    drop(shellfox_remote::terminal_upload::UploadInbox::open(
        data.join("uploads"),
        Default::default(),
    )?);
    // An earlier build's terminal homes, created without private permissions:
    // an empty generation the start prunes, and one with history it keeps.
    let legacy = data
        .join("terminal-home")
        .join(uuid::Uuid::new_v4().to_string());
    let empty = legacy.join(uuid::Uuid::new_v4().to_string()).join("home");
    let history = legacy.join(uuid::Uuid::new_v4().to_string()).join("home");
    std::fs::create_dir_all(&empty)?;
    std::fs::create_dir_all(&history)?;
    std::fs::write(history.join(".bash_history"), b"ls\n")?;
    // What file managers leave behind.
    for litter in [".DS_Store", "Thumbs.db", "desktop.ini"] {
        std::fs::write(data.join(litter), b"os")?;
    }
    if let Err(error) = LocalBootstrap::plan(&data, &fixture.helper, fixture.digest) {
        anyhow::bail!("{:?}", StartupError::find(&error));
    }
    support::cycle(&fixture, &data, |client, _| async move {
        client.execute(LocalApiRequest::Snapshot {}).await?;
        Ok(())
    })?;
    ensure!(!empty.exists(), "the empty legacy home was not pruned");
    ensure!(history.join(".bash_history").is_file());
    Ok(())
}
