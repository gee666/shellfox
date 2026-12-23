use super::*;
use crate::resource_guard::model::{Machine, Resource};

fn memory() -> Resource {
    Resource::Memory {
        machine: Machine::Host,
    }
}
fn notice(tab: TabId, kind: NoticeKind, body: &str) -> Notice {
    Notice {
        tab,
        resource: memory(),
        kind,
        values: vec![("free", body.into())],
    }
}
fn line(notices: &[Notice]) -> String {
    let texts: Vec<_> = notices.iter().map(|n| n.values[0].1.as_str()).collect();
    format!("[guard] {}", texts.join(" "))
}
fn agent(draft: Option<(bool, u64)>) -> impl Fn(TabId) -> TabState {
    move |_| TabState {
        working: true,
        draft,
    }
}

#[test]
fn text_then_enter_as_two_writes() {
    let tab = TabId::new();
    let mut outbox = Outbox::default();
    outbox.push(vec![notice(tab, NoticeKind::Warn, "Low.")]);
    let steps = outbox.due(1_000, true, 900, agent(None), line);
    assert_eq!(steps, [Step::Type(tab, "[guard] Low.".into())]);
    assert!(outbox.due(1_100, true, 900, agent(None), line).is_empty());
    assert_eq!(
        outbox.due(1_200, true, 900, agent(None), line),
        [Step::Enter(tab)]
    );
    assert!(outbox.due(1_300, true, 900, agent(None), line).is_empty());
}

#[test]
fn a_draft_holds_messages_until_the_user_submits() {
    let tab = TabId::new();
    let mut outbox = Outbox::default();
    outbox.push(vec![notice(tab, NoticeKind::Warn, "Low.")]);
    let typing = agent(Some((true, 500)));
    assert!(outbox.due(10_000, true, 9_000, &typing, line).is_empty());
    assert_eq!(outbox.held(line)[0].text, "[guard] Low.");
    // Enter at 20 s: wait for a check that started afterwards.
    let submitted = agent(Some((false, 20_000)));
    assert!(outbox
        .due(20_100, true, 19_000, &submitted, line)
        .is_empty());
    assert!(outbox
        .due(25_000, true, 20_000, &submitted, line)
        .is_empty());
    assert_eq!(
        outbox.due(25_100, true, 25_000, &submitted, line),
        [Step::Type(tab, "[guard] Low.".into())]
    );
    // With holding off, a draft doesn't stop it.
    outbox.push(vec![notice(tab, NoticeKind::Killed, "Killed.")]);
    outbox.due(25_300, false, 25_000, &typing, line);
    assert_eq!(
        outbox.due(30_000, false, 29_000, &typing, line),
        [Step::Type(tab, "[guard] Killed.".into())]
    );
}

#[test]
fn nothing_is_typed_once_no_agent_works_there() {
    let tab = TabId::new();
    let mut outbox = Outbox::default();
    outbox.push(vec![notice(tab, NoticeKind::Killed, "Killed.")]);
    // An idle agent or a shell: the dot isn't flashing green.
    let idle = |_| TabState {
        working: false,
        draft: None,
    };
    assert!(outbox.due(1_000, true, 900, idle, line).is_empty());
    assert!(
        outbox.due(2_000, true, 1_900, agent(None), line).is_empty(),
        "dropped"
    );
}

#[test]
fn an_all_clear_cancels_a_held_warning_but_follows_a_kill() {
    let tab = TabId::new();
    let mut outbox = Outbox::default();
    outbox.push(vec![notice(tab, NoticeKind::Warn, "Low.")]);
    outbox.push(vec![notice(tab, NoticeKind::Clear, "Fine.")]);
    assert!(outbox.held(line).is_empty());
    outbox.push(vec![
        notice(tab, NoticeKind::Warn, "Low."),
        notice(tab, NoticeKind::Killed, "Killed."),
        notice(tab, NoticeKind::Warn, "Lower."),
        notice(tab, NoticeKind::Clear, "Fine."),
    ]);
    assert_eq!(outbox.held(line)[0].text, "[guard] Killed. Fine.");
}
