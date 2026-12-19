//! Sends a lane's intents one at a time and applies each outcome to the lane.
use super::*;

pub(super) async fn drain(mobile: Arc<Mobile>, tab: TabId, serial: u64) {
    loop {
        let next = {
            let Ok(mut s) = mobile.state.lock() else {
                return;
            };
            let Some(b) = s.bindings.get_mut(&tab) else {
                return;
            };
            if b.lane.serial != serial || b.lane.failed {
                return;
            }
            match b.lane.queue.pop_front() {
                Some(intent) => {
                    b.lane.active = Some(intent.operation.clone());
                    Some(intent)
                }
                None => {
                    b.lane.running = false;
                    None
                }
            }
        };
        let Some(intent) = next else {
            return;
        };
        let owner = mobile.clone();
        let operation = intent.operation.clone();
        let resize = match &intent.command {
            RemoteCommand::ResizeTerminal(v) => Some((v.cols, v.rows)),
            _ => None,
        };
        let result = if operation.cancel.is_cancelled() {
            Err(CANCELLED)
        } else {
            let task = runtime().map(|r| {
                r.spawn(CURRENT.scope(operation.clone(), async move {
                    let _mutation = mutation_slot(&owner).await?;
                    operations::command(owner.clone(), intent.command).await
                }))
            });
            match task {
                Ok(task) => task.await.unwrap_or(Err(PANIC)),
                Err(error) => Err(error),
            }
        };
        let mut outcome = if operation.cancel.is_cancelled() {
            Outcome::Lost
        } else {
            outcome(&result)
        };
        let current = {
            let Ok(mut s) = mobile.state.lock() else {
                return;
            };
            if let Some(b) = s.bindings.get_mut(&tab) {
                if b.lane.serial == serial {
                    b.lane.active = None;
                    b.lane.bytes -= intent.bytes;
                    // A refused size is never retried on a timer. It goes once
                    // more on the host's next output, unless a newer size came.
                    if let Some(size) = resize {
                        match outcome {
                            Outcome::Done => b.lane.resize_reattached = false,
                            Outcome::Lost if !b.lane.resize_reattached => {
                                b.lane.resize_reattached = true;
                            }
                            _ => outcome = Outcome::Rejected,
                        }
                        let newer = b.lane.queue.iter().any(|waiting| {
                            matches!(waiting.command, RemoteCommand::ResizeTerminal(_))
                        });
                        b.lane.refused_size =
                            (outcome == Outcome::Rejected && !newer).then_some(size);
                    }
                    if outcome == Outcome::Lost {
                        // The host no longer takes input from this attachment, or
                        // the write may or may not have run. Later input must wait
                        // for a fresh attachment, as 0.9.15 reattached.
                        b.lane.fence();
                        b.lane.reattach = true;
                    }
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        let _ = intent.reply.send(if current { result } else { Err(STALE) });
        if !current || outcome == Outcome::Lost {
            return;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Done,
    /// The host refused this one input (validation, rate, not ready yet), or it
    /// was never sent: it never ran, and later input still goes, as with 0.9.15.
    Rejected,
    /// Control or the terminal is gone, or the write may or may not have run.
    Lost,
}
fn outcome(result: &Result<serde_json::Value>) -> Outcome {
    let value = match result {
        Ok(value) => value,
        // BUSY means the request never left the phone: like a refusal, it never ran.
        Err(BUSY) => return Outcome::Rejected,
        Err(_) => return Outcome::Lost,
    };
    if value.get("ok").and_then(serde_json::Value::as_bool) == Some(true) {
        return Outcome::Done;
    }
    match value
        .pointer("/error/code")
        .and_then(serde_json::Value::as_str)
    {
        Some("TARGET_LOST" | "TERMINAL_CONTROL_REQUIRED") | None => Outcome::Lost,
        Some(_) => Outcome::Rejected,
    }
}
