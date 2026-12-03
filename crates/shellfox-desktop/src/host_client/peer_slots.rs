//! A peer view's requests beyond shellfox-client's eight in flight wait their
//! turn, FIFO, instead of failing. The client keeps its cap as protection.
use super::attached::RequestTask;
use std::{sync::Arc, time::Duration};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// shellfox-client refuses a ninth concurrent request with TooManyRequests.
const IN_FLIGHT: usize = 8;
const WAIT: Duration = Duration::from_secs(20);
pub(crate) const BUSY: &str = "The host is busy. Try again in a moment.";

pub(crate) struct PeerSlots(Arc<Semaphore>);

impl PeerSlots {
    pub(crate) fn new() -> Self {
        Self(Arc::new(Semaphore::new(IN_FLIGHT)))
    }

    /// GPUI futures have no Tokio timer, so the bounded wait is built and runs on
    /// the reactor; creating the timeout on the caller's thread panics.
    /// Dropping the future gives up its place in line.
    pub(crate) async fn acquire(
        &self,
        reactor: &tokio::runtime::Handle,
    ) -> anyhow::Result<OwnedSemaphorePermit> {
        self.acquire_within(reactor, WAIT).await
    }

    async fn acquire_within(
        &self,
        reactor: &tokio::runtime::Handle,
        wait: Duration,
    ) -> anyhow::Result<OwnedSemaphorePermit> {
        let slots = self.0.clone();
        let waiting =
            reactor.spawn(async move { tokio::time::timeout(wait, slots.acquire_owned()).await });
        match RequestTask(waiting).wait().await {
            Ok(Ok(Ok(permit))) => Ok(permit),
            _ => Err(anyhow::anyhow!(BUSY)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GPUI awaits peer requests on its own executor, outside any Tokio context.
    #[test]
    fn acquiring_outside_the_reactor_context_does_not_panic() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let reactor = runtime.handle().clone();
        let slots = PeerSlots::new();
        assert!(tokio::runtime::Handle::try_current().is_err());
        assert!(futures::executor::block_on(slots.acquire(&reactor)).is_ok());
    }

    #[test]
    fn a_burst_past_the_cap_waits_in_order_and_a_full_wait_fails_busy() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let reactor = runtime.handle().clone();
        let slots = Arc::new(PeerSlots::new());
        let mut held: std::collections::VecDeque<_> = (0..IN_FLIGHT)
            .map(|_| runtime.block_on(slots.acquire(&reactor)).unwrap())
            .collect();
        // Each waiter hands its slot back, so every release admits exactly one.
        let (admitted, receive) = std::sync::mpsc::channel();
        for index in 0..12 {
            let (slots, reactor, admitted) = (slots.clone(), reactor.clone(), admitted.clone());
            runtime.spawn(async move {
                let permit = slots.acquire(&reactor).await.unwrap();
                admitted.send((index, permit)).unwrap();
            });
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(receive.try_recv().is_err());
        let mut order = Vec::new();
        while order.len() < 12 {
            held.pop_front();
            let (index, permit) = receive.recv_timeout(Duration::from_secs(5)).unwrap();
            order.push(index);
            held.push_back(permit);
        }
        assert_eq!(order, (0..12).collect::<Vec<_>>());

        let busy = runtime.block_on(slots.acquire_within(&reactor, Duration::from_millis(20)));
        assert_eq!(busy.unwrap_err().to_string(), BUSY);
        held.pop_front();
        assert!(runtime.block_on(slots.acquire(&reactor)).is_ok());
    }
}
