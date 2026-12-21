//! A v1 view bound to one authenticated tailnet peer through the existing Go helper.
use anyhow::{Result, anyhow};
use shellfox_client::{Client, ClientState, ConnectionStatus};
use shellfox_protocol::{
    AuthenticatedPeerId, ClientId, Disconnected, Endpoint, GetSnapshot, GetTabParents,
    ManagerSnapshot, OutboundTransport, PairResponse, PollResponse, Reply, Request, RequestLimits,
    TabParent, TabParents, TransportError, TransportFuture,
};
use std::{future::Future, sync::Arc};

struct Transport(super::attached::AttachedLocal);

impl OutboundTransport for Transport {
    fn send<'a>(
        &'a self,
        peer: &'a AuthenticatedPeerId,
        endpoint: Endpoint,
        body: Vec<u8>,
        limits: RequestLimits,
    ) -> TransportFuture<'a> {
        Box::pin(async move {
            let response = self
                .0
                .outgoing(peer.clone(), endpoint, body, limits)
                .await?;
            if !(200..300).contains(&response.status) {
                return Err(TransportError::Rejected {
                    status: response.status,
                });
            }
            Ok(response.body)
        })
    }
}

pub struct V1Binding {
    client: Arc<Client<Transport>>,
    port: super::attached::AttachedLocal,
    slots: super::peer_slots::PeerSlots,
    pairing: tokio::sync::Mutex<()>,
    /// Bumped by the client after each status, permission or connection change.
    changes: Arc<tokio::sync::watch::Sender<u64>>,
}

impl V1Binding {
    pub fn state(&self) -> ClientState {
        self.client.state()
    }

    /// Each view of this peer observes the same state changes.
    pub(crate) fn state_changes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changes.subscribe()
    }

    pub async fn connect(&self) -> Result<()> {
        let _pairing = self.pairing.lock().await;
        let state = self.state();
        match state.status {
            ConnectionStatus::Connected => Ok(()),
            ConnectionStatus::Rejected => Err(anyhow!(state.last_error.map_or_else(
                || "Access declined or revoked.".into(),
                |error| error.message,
            ))),
            _ => value::<PairResponse>(self.offload(|c| async move { c.pair().await }).await??)
                .map(|_| ()),
        }
    }

    pub(super) fn retry_rejected(&self) {
        if self.state().status == ConnectionStatus::Rejected {
            self.client.reconnect(ClientId::new_v4());
        }
    }

    pub(crate) async fn poll(&self) -> Result<PollResponse> {
        value(self.offload(|c| async move { c.poll().await }).await??)
    }

    pub async fn v1_snapshot(&self) -> Result<ManagerSnapshot> {
        let connection = self.state().connection_id;
        snapshot(
            self.v1_reply_with_connection(connection, &GetSnapshot {})
                .await?,
        )
    }

    /// The host's subtab links; None when the host predates subtabs. Any
    /// other failure is an error.
    pub async fn v1_tab_parents(&self) -> Result<Option<Vec<TabParent>>> {
        let connection = self.state().connection_id;
        tab_parents(
            self.v1_reply_with_connection(connection, &GetTabParents {})
                .await?,
        )
    }

    /// Sends one typed command against this binding. Mutations are never retried.
    pub async fn v1_execute<R: Request>(&self, request: &R) -> Result<R::Response> {
        value(self.v1_reply(request).await?)
    }

    pub(crate) async fn v1_reply<R: Request>(&self, request: &R) -> Result<Reply<R::Response>> {
        let _slot = self.slots.acquire(self.port.reactor()).await?;
        let request = request.clone();
        Ok(self
            .offload(|c| async move { c.execute(&request).await })
            .await??)
    }

    pub(crate) async fn v1_reply_with_connection<R: Request>(
        &self,
        connection: u64,
        request: &R,
    ) -> Result<Reply<R::Response>> {
        let _slot = self.slots.acquire(self.port.reactor()).await?;
        let request = request.clone();
        Ok(self
            .offload(move |c| async move { c.execute_with_connection(connection, &request).await })
            .await??)
    }

    /// Runs one client call, including the decode and validation of its reply,
    /// on the peer runtime so only the finished value reaches the UI thread.
    /// Dropping the returned future aborts the call, as dropping it inline did.
    async fn offload<T, F>(&self, call: impl FnOnce(Arc<Client<Transport>>) -> F) -> Result<T>
    where
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        let task = self.port.peer_work().spawn(call(self.client.clone()));
        super::attached::RequestTask(task)
            .wait()
            .await
            .map_err(|_| anyhow!("Peer request stopped."))
    }

    pub(crate) fn with_connection<T>(
        &self,
        connection: u64,
        operation: impl FnOnce() -> T,
    ) -> Result<T> {
        Ok(self.client.with_connection(connection, operation)?)
    }

    pub async fn disconnect(&self) -> Result<()> {
        let _pairing = self.pairing.lock().await;
        value::<Disconnected>(
            self.offload(|c| async move { c.disconnect().await })
                .await??,
        )?;
        Ok(())
    }
}

/// The host refused a catalog read because its facts changed during it. The
/// change it reports next prompts the next read: nothing is sent twice.
#[derive(Debug)]
pub(crate) struct StaleCatalog(String);
impl std::fmt::Display for StaleCatalog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for StaleCatalog {}

fn snapshot(reply: Reply<ManagerSnapshot>) -> Result<ManagerSnapshot> {
    match reply {
        Reply::Failure(error) if error.code == shellfox_protocol::ErrorCode::TargetLost => {
            Err(StaleCatalog(error.message).into())
        }
        reply => value(reply),
    }
}

fn tab_parents(reply: Reply<TabParents>) -> Result<Option<Vec<TabParent>>> {
    match reply {
        Reply::Success(parents) => Ok(Some(parents.tabs)),
        Reply::Failure(error) if shellfox_client::predates_subtabs(&error) => Ok(None),
        Reply::Failure(error) => Err(anyhow!(error.message)),
    }
}

fn value<T>(reply: Reply<T>) -> Result<T> {
    match reply {
        Reply::Success(value) => Ok(value),
        Reply::Failure(error) => Err(anyhow!(error.message)),
    }
}

impl super::HostClient {
    /// Creates an unpaired view. Keep it for subsequent calls to the same peer.
    pub fn peer_v1(&self, peer: AuthenticatedPeerId) -> V1Binding {
        let changes = Arc::new(tokio::sync::watch::channel(0u64).0);
        let client = Arc::new(Client::new(
            peer,
            ClientId::new_v4(),
            Transport(self.port.clone()),
        ));
        let wake = changes.clone();
        client.set_state_waker(Some(Arc::new(move || {
            wake.send_modify(|count| *count = count.wrapping_add(1));
        })));
        V1Binding {
            client,
            port: self.port.clone(),
            slots: super::peer_slots::PeerSlots::new(),
            pairing: tokio::sync::Mutex::new(()),
            changes,
        }
    }
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;
    use shellfox_protocol::{AppError, ErrorCode};

    fn failure(code: ErrorCode) -> Reply<ManagerSnapshot> {
        Reply::Failure(AppError {
            code,
            message: "Facts changed during collection.".into(),
            retryable: true,
        })
    }

    #[test]
    fn only_an_old_host_reads_as_no_links() {
        let parents = |code, retryable| {
            tab_parents(Reply::Failure(AppError {
                code,
                message: "Invalid or bounded remote request.".into(),
                retryable,
            }))
        };
        assert!(parents(ErrorCode::Unsupported, false).unwrap().is_none());
        assert!(parents(ErrorCode::Validation, false).unwrap().is_none());
        assert!(parents(ErrorCode::Validation, true).is_err());
        assert!(parents(ErrorCode::NotFound, false).is_err());
        assert!(parents(ErrorCode::TargetLost, true).is_err());
        let links = tab_parents(Reply::Success(TabParents { tabs: vec![] })).unwrap();
        assert_eq!(links, Some(vec![]));
    }

    #[test]
    fn a_stale_catalog_read_is_reported_as_stale_and_not_read_again() {
        let stale = snapshot(failure(ErrorCode::TargetLost)).unwrap_err();
        assert!(stale.downcast_ref::<StaleCatalog>().is_some());
        assert_eq!(stale.to_string(), "Facts changed during collection.");
        let other = snapshot(failure(ErrorCode::Internal)).unwrap_err();
        assert!(other.downcast_ref::<StaleCatalog>().is_none());
    }
}
