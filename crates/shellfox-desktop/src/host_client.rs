//! A window's client of the host process, over its local API. UI code awaits
//! these futures; only the host opens SQLite or runs shells.
pub(crate) mod attached;
mod catalog;
mod changes;
mod frames;
mod launch;
pub mod peer;
mod peer_slots;
pub mod peer_v1;
mod presentation;
#[cfg(test)]
mod tests;

use anyhow::{Result, ensure};
use shellfox_core::TabId;
use shellfox_service::{
    Attachment,
    native::{
        NativeAction, NativeAdmissionError, NativeCommand, NativeFrame, NativeInputContext,
        NativeObserverAttachment, NativePresentation, NativeResponse, NativeStatus,
        NativeViewAttachment,
    },
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

/// The host's data directory and the trusted helper that guards it.
#[derive(Clone)]
pub struct HostEndpointConfig {
    pub data_dir: std::path::PathBuf,
    pub helper: std::path::PathBuf,
    pub helper_sha256: [u8; 32],
}
const MAX_REQUESTS: usize = 16;
const MAX_FRAME_WAITERS: usize = 128;
#[derive(Clone)]
pub struct HostClient {
    port: attached::AttachedLocal,
    peers: Arc<peer::Peers>,
    admission: Arc<AtomicUsize>,
    frame_admission: Arc<AtomicUsize>,
    frames: Arc<Mutex<frames::Frames>>,
    feeds: Arc<std::sync::OnceLock<changes::Feeds>>,
}
struct Admission(Arc<AtomicUsize>);
impl Admission {
    fn acquire(counter: Arc<AtomicUsize>, limit: usize) -> Result<Self> {
        counter
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                (current < limit).then_some(current + 1)
            })
            .map_err(|_| anyhow::anyhow!("Host request limit reached; nothing was sent."))?;
        Ok(Self(counter))
    }
}
impl Drop for Admission {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}
impl HostClient {
    pub(crate) fn attached(port: attached::AttachedLocal) -> Self {
        Self {
            port,
            peers: Arc::new(peer::Peers::default()),
            admission: Arc::new(AtomicUsize::new(0)),
            frame_admission: Arc::new(AtomicUsize::new(0)),
            frames: Arc::new(Mutex::new(frames::Frames::default())),
            feeds: Arc::default(),
        }
    }
    fn admit(&self) -> Result<Admission> {
        Admission::acquire(self.admission.clone(), MAX_REQUESTS)
    }
    pub fn same_window_client(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.admission, &other.admission)
    }

    pub async fn power_status(&self) -> Result<shellfox_service::power::PowerReport> {
        let _admission = self.admit()?;
        self.port
            .request(shellfox_service::power::PowerRequest::Status {})
            .await
    }
    pub async fn set_power(&self, active: bool) -> Result<shellfox_service::power::PowerReport> {
        let _admission = self.admit()?;
        self.port
            .request(shellfox_service::power::PowerRequest::Set { active })
            .await
    }
    pub async fn creation_request_receipt(
        &self,
        request_id: shellfox_core::SessionId,
    ) -> Result<shellfox_host::CreationRequestReceipt> {
        match self
            .execute(NativeAction::CreationRequestReceipt { request_id })
            .await?
        {
            NativeResponse::CreationRequestReceipt {
                request_id: id,
                receipt,
            } if id == request_id => Ok(receipt),
            _ => anyhow::bail!("Unexpected creation receipt."),
        }
    }
    pub async fn execute(&self, action: NativeAction) -> Result<NativeResponse> {
        action
            .validate()
            .map_err(|error| NativeAdmissionError::Invalid(error.to_string()))?;
        let _admission = match self.admit() {
            Ok(admission) => admission,
            Err(_) => return Err(NativeAdmissionError::Full(Box::new(action)).into()),
        };
        self.dispatch(action).await
    }
    async fn dispatch(&self, action: NativeAction) -> Result<NativeResponse> {
        let detached = match &action {
            NativeAction::Detach { tab, .. } => Some((*tab, false)),
            NativeAction::Unobserve { tab, .. } => Some((*tab, true)),
            _ => None,
        };
        let detach_all = matches!(action, NativeAction::DetachAll);
        let client = &self.port;
        let response = match action {
            // The process feed holds the only state read, so the host can hold it.
            NativeAction::Remote(shellfox_service::remote::native::RemoteRequest::State) => {
                NativeResponse::Remote(self.feeds().remote_state().await?)
            }
            NativeAction::Remote(request) => NativeResponse::Remote(client.remote(request).await?),
            action @ (NativeAction::System(_) | NativeAction::Ssh(_)) => {
                client.provider_request(action).await?
            }
            action => NativeResponse::from(
                client
                    .request(shellfox_service::local::DesktopRequest::try_from(action)?)
                    .await
                    .map_err(runtime_error)?,
            ),
        };
        if detached.is_some() || detach_all || matches!(response, NativeResponse::Snapshot(_)) {
            let mut frames = self
                .frames
                .lock()
                .map_err(|_| anyhow::anyhow!("Native frame cache poisoned."))?;
            if let Some((tab, observer)) = detached {
                frames.remove(tab, observer);
            }
            if detach_all {
                frames.clear();
            }
            if let NativeResponse::Snapshot(snapshot) = &response {
                frames.retain_snapshot(snapshot);
            }
        }
        Ok(response)
    }
    pub async fn status(&self) -> Result<NativeStatus> {
        match self.execute(NativeAction::Status).await? {
            NativeResponse::Status(status) => Ok(status),
            _ => anyhow::bail!("Host returned an invalid status response."),
        }
    }
    pub async fn attach(&self, tab: TabId, takeover: bool) -> Result<Attachment> {
        match self.execute(NativeAction::Attach { tab, takeover }).await? {
            NativeResponse::Attached(attachment) => Ok(attachment),
            _ => anyhow::bail!("Host returned an invalid attachment."),
        }
    }
    pub async fn command(
        &self,
        tab: TabId,
        attachment: Attachment,
        command: NativeCommand,
        input: Option<NativeInputContext>,
    ) -> Result<NativeResponse> {
        self.execute(NativeAction::Terminal {
            tab,
            attachment,
            command,
            input,
        })
        .await
    }
    pub async fn detach(&self, tab: TabId, attachment: Attachment) -> Result<()> {
        self.execute(NativeAction::Detach { tab, attachment })
            .await?;
        self.frames
            .lock()
            .map_err(|_| anyhow::anyhow!("Native frame cache poisoned."))?
            .remove(tab, false);
        Ok(())
    }
    pub(crate) async fn close_window_client(&self) -> Result<()> {
        self.peers.close_window().await?;
        // Disconnect also drops the verified lifetime socket on errors. The
        // owner, if alive, releases this epoch; never stop or quit that host.
        if let Err(error) = self.port.disconnect().await {
            eprintln!("Attached desktop disconnected: {error:#}");
        }
        Ok(())
    }
}

/// The host's runtime error, when the view acts on it (control elsewhere,
/// replay lost, stale frame); other failures pass through unchanged.
fn runtime_error(error: anyhow::Error) -> anyhow::Error {
    match error
        .downcast_ref::<shellfox_service::local::LocalRequestFailure>()
        .and_then(shellfox_service::local::LocalRequestFailure::runtime_error)
    {
        Some(runtime) => runtime.into(),
        None => error,
    }
}
