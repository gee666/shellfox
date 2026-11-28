//! Routes one poll's host events: terminal output stays native, coarse events go to JavaScript.
use super::*;

pub(in super::super) fn poll_ready(mobile: &Mobile) -> Result<()> {
    let s = mobile.state.lock().map_err(|_| PANIC)?;
    for b in s.bindings.values() {
        if b.reset_required
            || !b.pending.is_empty()
            || b.tickets.len() >= crate::MAX_CHUNKS
            || (b.recovering && !ready(b)?)
        {
            return Err(BUSY);
        }
    }
    Ok(())
}
/// The coarse events for JavaScript, and refused sizes to send again now that
/// the host's output shows their terminals running.
pub(in super::super) fn events(
    mobile: &Mobile,
    response: PollResponse,
) -> Result<(serde_json::Value, Vec<ResizeTerminal>)> {
    let connection = mobile.client.state().connection_id;
    let mut s = mobile.state.lock().map_err(|_| PANIC)?;
    if s.closed {
        return Err(STALE);
    }
    ensure_current(&s)?;
    let mut coarse = Vec::new();
    let mut resizes = Vec::new();
    for event in response.events {
        match event {
            HostEvent::Changed { event } => {
                coarse.push(serde_json::json!({"type":"changed","event":event}))
            }
            // Activity is tab status for the session lists, not terminal output:
            // it has no generation and needs no attached view.
            HostEvent::Terminal {
                event: event @ TerminalEvent::Activity { .. },
            } => coarse.push(serde_json::json!({"type":"terminal","event":event})),
            HostEvent::Terminal { event } => {
                let tab = match &event {
                    TerminalEvent::Data { tab_id, .. }
                    | TerminalEvent::Exit { tab_id, .. }
                    | TerminalEvent::Error { tab_id, .. }
                    | TerminalEvent::Control { tab_id, .. }
                    | TerminalEvent::Activity { tab_id, .. }
                    | TerminalEvent::Settlement { tab_id, .. } => tab_id,
                };
                let Some(b) = s.bindings.get_mut(tab) else {
                    continue;
                };
                let recorded = record_settlement(b, &event)?;
                if hold_early(b, &event) {
                    continue;
                }
                let Some(cursor) = b.cursor.as_mut() else {
                    if recorded {
                        coarse.push(serde_json::json!({"type":"terminal","event":event}));
                    }
                    continue;
                };
                let mut disposition = cursor.observe(&event, connection).map_err(|_| STALE)?;
                // A retryable error means the host stopped this view's output,
                // e.g. a TUI redraw outgrew its replay window. It sends nothing
                // more until the view reattaches, as 0.9.15's mobile did.
                let retryable =
                    matches!(&event, TerminalEvent::Error { error, .. } if error.retryable);
                if retryable && matches!(disposition, EventDisposition::Deliver) {
                    disposition = EventDisposition::Reattach;
                }
                match disposition {
                    EventDisposition::Ignore => continue,
                    EventDisposition::Reattach => {
                        b.lane.fence();
                        b.uploads.fence();
                        coarse.push(serde_json::json!({"type":"reattach","request":reattach_request(cursor, connection)?}));
                        continue;
                    }
                    EventDisposition::Blocked => {
                        b.lane.fence();
                        b.uploads.fence();
                        b.pending.clear();
                        b.tickets.clear();
                        b.consumed = None;
                    }
                    EventDisposition::Deliver => {}
                }
                if let TerminalEvent::Data { sequence, data, .. } = event {
                    if let Some((cols, rows)) = b.lane.take_refused_size() {
                        resizes.extend(cursor.resize(cols, rows, connection).ok());
                    }
                    b.pending.push_back((sequence, data.into_bytes()));
                    flush(b)?;
                } else {
                    coarse.push(serde_json::json!({"type":"terminal","event":event}));
                }
            }
        }
    }
    Ok((
        serde_json::json!({"ok":true,"value":{"events":coarse}}),
        resizes,
    ))
}
