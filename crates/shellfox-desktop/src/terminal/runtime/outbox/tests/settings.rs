use super::*;
use crate::renderer::TerminalTheme;
use crate::terminal::runtime::ColorSync;
use shellfox_ghostty_vt::TerminalColors;

fn theme(background: u32) -> TerminalColors {
    TerminalTheme::from_colors(background, 0xd0d0d0, 0x3080ff).colors()
}
/// Offers colors the way a controller view does: into the outbox, deferred when it refuses.
fn sync(colors: &mut ColorSync, queue: &mut Outbox, desired: TerminalColors) {
    colors
        .sync(desired, |colors| {
            Ok(queue
                .enqueue(
                    Command::Colors {
                        lease: LEASE,
                        colors: Box::new(colors.clone()),
                    },
                    Pending::Applied,
                )
                .is_ok())
        })
        .unwrap();
}
fn sent_colors(requests: &[Request]) -> Vec<&TerminalColors> {
    requests
        .iter()
        .filter_map(|request| match &request.command {
            Command::Colors { colors, .. } => Some(colors.as_ref()),
            _ => None,
        })
        .collect()
}

#[test]
fn unchanged_preferences_send_no_colors_and_a_change_sends_once() {
    let mut queue = Outbox::default();
    let mut transport = Transport::new();
    let mut colors = ColorSync::default();
    sync(&mut colors, &mut queue, theme(0x101010));
    assert_eq!(sent_colors(&transport.finish(&mut queue)).len(), 1);
    // Every later snapshot or attach carries the same preferences.
    for _ in 0..100 {
        sync(&mut colors, &mut queue, theme(0x101010));
    }
    assert!(sent_colors(&transport.finish(&mut queue)).is_empty());
    sync(&mut colors, &mut queue, theme(0x202020));
    sync(&mut colors, &mut queue, theme(0x202020));
    assert_eq!(
        sent_colors(&transport.finish(&mut queue)),
        [&theme(0x202020)]
    );
}

#[test]
fn a_change_while_the_queue_is_full_goes_later_as_the_latest_colors() {
    let mut queue = Outbox::default();
    let mut transport = Transport::new();
    let mut colors = ColorSync::default();
    fill_memory_budget(&mut queue);
    // Refused without an error; both changes stay due.
    sync(&mut colors, &mut queue, theme(0x202020));
    sync(&mut colors, &mut queue, theme(0x303030));
    assert!(sent_colors(&transport.finish(&mut queue)).is_empty());
    // Room again, e.g. on the next reply: only the latest goes, once.
    sync(&mut colors, &mut queue, theme(0x303030));
    sync(&mut colors, &mut queue, theme(0x303030));
    assert_eq!(
        sent_colors(&transport.finish(&mut queue)),
        [&theme(0x303030)]
    );
}

#[test]
fn queued_unsent_settings_keep_only_the_latest_value() {
    let mut queue = Outbox::default();
    let mut transport = Transport::new();
    transport.fill();
    for background in [0x101010, 0x202020, 0x303030] {
        queue
            .enqueue(
                Command::Colors {
                    lease: LEASE,
                    colors: Box::new(theme(background)),
                },
                Pending::Applied,
            )
            .unwrap();
    }
    for cols in [80, 90, 100] {
        queue
            .enqueue(
                Command::Resize {
                    lease: LEASE,
                    cols,
                    rows: 24,
                },
                Pending::Applied,
            )
            .unwrap();
    }
    transport.flush(&mut queue);
    let requests = transport.finish(&mut queue);
    assert_eq!(sent_colors(&requests), [&theme(0x303030)]);
    let sizes: Vec<_> = requests
        .iter()
        .filter_map(|request| match request.command {
            Command::Resize { cols, rows, .. } => Some((cols, rows)),
            _ => None,
        })
        .collect();
    assert_eq!(sizes, [(100, 24)]);
}
