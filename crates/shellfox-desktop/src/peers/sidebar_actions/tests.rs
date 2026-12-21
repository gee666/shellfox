use super::*;

#[test]
fn a_pending_row_deduplicates_only_itself_and_cannot_publish_after_a_switch() {
    let mut opening = PeerActivations::default();
    let cycle = source::PeerCycle {
        peer: AuthenticatedPeerId::new("owned-fixture").unwrap(),
        generation: 1,
    };
    let row = SessionId::new;
    let a = (cycle.clone(), row());
    let b = (cycle, row());
    let first = ActivationFence {
        source: 1,
        navigation: 1,
    };
    let second = ActivationFence {
        source: 1,
        navigation: 2,
    };
    assert!(opening.begin(a.clone(), first));
    assert!(!opening.begin(a.clone(), first));
    assert!(opening.begin(b.clone(), second));
    assert!(opening.finish(&b, Some(second)));
    assert!(!opening.finish(&a, None));

    assert!(opening.begin(a.clone(), first));
    let returned = ActivationFence {
        source: 1,
        navigation: 3,
    };
    assert!(!opening.finish(&a, Some(returned)));
    assert!(opening.begin(a.clone(), returned));
    assert!(opening.finish(&a, Some(returned)));
}
