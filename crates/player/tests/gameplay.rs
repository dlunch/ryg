use std::collections::HashMap;

use ryg_chart::{Beat, Chart, Note, Timing};
use ryg_player::{Event, InputKind, Judgment, LaneInput, MAX_SCORE, NoteState, Player, autoplay};

/// `notes` are `(lane, beat, hold_end)`.
fn chart(timing: Timing, notes: &[(u8, f64, Option<f64>)]) -> Chart {
    Chart {
        title: String::new(),
        artist: String::new(),
        name: String::new(),
        level: None,
        lane_count: 4,
        timing,
        notes: notes
            .iter()
            .map(|&(lane, beat, hold_end)| Note {
                lane,
                beat: Beat(beat),
                hold_end: hold_end.map(Beat),
                sound: None,
            })
            .collect(),
        bgm: Vec::new(),
        bar_lines: Vec::new(),
        samples: HashMap::new(),
        background: None,
    }
}

/// 120 bpm: a beat every half second.
fn steady() -> Timing {
    Timing::new(120.0, &[], &[])
}

fn press(time: f64, lane: u8) -> LaneInput {
    LaneInput {
        time,
        lane,
        kind: InputKind::Press,
    }
}

fn release(time: f64, lane: u8) -> LaneInput {
    LaneInput {
        time,
        lane,
        kind: InputKind::Release,
    }
}

fn judgments(player: &mut Player) -> Vec<(usize, Judgment)> {
    player
        .drain_events()
        .filter_map(|event| match event {
            Event::Judged { note, judgment, .. } => Some((note, judgment)),
            Event::Sound { .. } | Event::SoundCut { .. } => None,
        })
        .collect()
}

#[test]
fn taps_are_judged_by_distance_from_the_note_on_either_side() {
    let mut player = Player::new(&chart(
        steady(),
        &[(0, 2.0, None), (0, 4.0, None), (0, 6.0, None), (0, 8.0, None), (1, 8.0, None)],
    ));

    player.input(press(1.0, 0));
    player.input(press(2.0 - 0.030, 0));
    player.input(press(3.0 + 0.060, 0));
    player.input(press(4.0 - 0.120, 0));
    player.input(press(4.0 + 0.005, 1));

    assert_eq!(
        judgments(&mut player),
        [
            (0, Judgment::Perfect),
            (1, Judgment::Great),
            (2, Judgment::Good),
            (3, Judgment::Bad),
            (4, Judgment::Perfect)
        ]
    );
    assert_eq!(player.note_states()[3], NoteState::Cleared);
}

#[test]
fn unhit_tap_is_missed_once_its_window_has_passed() {
    let mut player = Player::new(&chart(steady(), &[(0, 2.0, None)]));

    player.advance(1.1);
    assert_eq!(judgments(&mut player), []);
    assert_eq!(player.note_states()[0], NoteState::Pending);

    player.advance(1.2);
    assert_eq!(judgments(&mut player), [(0, Judgment::Miss)]);
    assert_eq!(player.note_states()[0], NoteState::Failed);
}

#[test]
fn press_ahead_of_the_window_sounds_the_upcoming_note_without_judging_it() {
    let mut player = Player::new(&chart(steady(), &[(0, 2.0, None)]));

    player.input(press(0.5, 0));

    assert_eq!(player.drain_events().collect::<Vec<_>>(), [Event::Sound { note: 0 }]);
    assert_eq!(player.note_states()[0], NoteState::Pending);
}

#[test]
fn hit_note_sounds() {
    let mut player = Player::new(&chart(steady(), &[(0, 2.0, None)]));

    player.input(press(1.0, 0));

    assert_eq!(
        player.drain_events().collect::<Vec<_>>(),
        [
            Event::Sound { note: 0 },
            Event::Judged {
                note: 0,
                judgment: Judgment::Perfect,
                offset: Some(0.0)
            }
        ]
    );
}

/// Notes on one lane, 100 ms apart.
fn fast_notes() -> Chart {
    let notes: Vec<_> = (0..10).map(|index| (0, 2.0 + 0.2 * f64::from(index), None)).collect();

    chart(steady(), &notes)
}

#[test]
fn leaving_out_a_fast_note_does_not_shift_the_presses_after_it() {
    let mut player = Player::new(&fast_notes());

    for index in (0..10).filter(|&index| index != 2) {
        player.input(press(1.0 + 0.1 * f64::from(index), 0));
    }

    let events: Vec<_> = player.drain_events().collect();
    let sounds: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::Sound { note } => Some(*note),
            _ => None,
        })
        .collect();
    assert_eq!(sounds, [0, 1, 3, 4, 5, 6, 7, 8, 9]);
    assert_eq!(player.note_states()[2], NoteState::Failed);
    assert_eq!(player.tally().count(Judgment::Perfect), 9);
    assert_eq!(player.tally().count(Judgment::Miss), 1);
}

#[test]
fn steadily_late_presses_on_fast_notes_hit_their_own_notes() {
    let mut player = Player::new(&fast_notes());

    for index in 0..10 {
        player.input(press(1.06 + 0.1 * f64::from(index), 0));
    }

    let expected: Vec<_> = (0..10).map(|note| (note, Judgment::Good)).collect();
    assert_eq!(judgments(&mut player), expected);
}

#[test]
fn an_extra_press_between_fast_notes_does_not_shift_the_presses_after_it() {
    let mut player = Player::new(&fast_notes());

    let mut presses: Vec<_> = (0..10).map(|index| 1.0 + 0.1 * f64::from(index)).collect();
    presses.insert(4, 1.303);
    for time in presses {
        player.input(press(time, 0));
    }

    let sounds: Vec<_> = player
        .drain_events()
        .filter_map(|event| match event {
            Event::Sound { note } => Some(note),
            _ => None,
        })
        .collect();
    assert_eq!(sounds, [0, 1, 2, 3, 4, 4, 5, 6, 7, 8, 9]);
    assert_eq!(player.tally().count(Judgment::Perfect), 10);
}

#[test]
fn an_extra_press_after_a_hold_takes_no_note() {
    let mut player = Player::new(&chart(steady(), &[(0, 2.0, Some(4.0)), (0, 4.2, None)]));

    player.input(press(1.0, 0));
    player.input(release(1.99, 0));
    player.input(press(2.005, 0));
    player.input(press(2.1, 0));

    assert_eq!(player.tally().count(Judgment::Perfect), 3);
}

#[test]
fn steadily_early_presses_on_fast_notes_hit_their_own_notes() {
    let mut player = Player::new(&fast_notes());

    for index in 0..10 {
        player.input(press(0.94 + 0.1 * f64::from(index), 0));
    }

    let expected: Vec<_> = (0..10).map(|note| (note, Judgment::Good)).collect();
    assert_eq!(judgments(&mut player), expected);
}

#[test]
fn hold_kept_to_its_end_is_judged_at_head_and_end() {
    let mut player = Player::new(&chart(steady(), &[(0, 2.0, Some(4.0))]));

    player.input(press(1.03, 0));
    assert_eq!(player.note_states()[0], NoteState::Held);
    player.advance(1.9);
    assert_eq!(judgments(&mut player), [(0, Judgment::Great)]);

    // Letting go after the end costs nothing.
    player.input(release(2.5, 0));
    assert_eq!(judgments(&mut player), [(0, Judgment::Perfect)]);
    assert_eq!(player.note_states()[0], NoteState::Cleared);
    assert_eq!(player.tally().combo(), 2);
}

#[test]
fn hold_release_is_judged_by_how_early_it_is_with_wider_windows() {
    let mut player = Player::new(&chart(steady(), &[(0, 2.0, Some(4.0)), (1, 2.0, Some(4.0))]));

    player.input(press(1.0, 0));
    player.input(press(1.0, 1));
    player.input(release(1.5, 0));
    player.input(release(2.0 - 0.060, 1));

    assert_eq!(
        judgments(&mut player),
        [(0, Judgment::Perfect), (1, Judgment::Perfect), (0, Judgment::Miss), (1, Judgment::Great)]
    );
    assert_eq!(player.note_states()[0], NoteState::Failed);
    assert_eq!(player.note_states()[1], NoteState::Cleared);
}

#[test]
fn offset_is_negative_for_early_inputs_and_absent_without_one() {
    // Taps hit early and late and not at all, a hold let go early, and one kept down.
    let mut player = Player::new(&chart(
        steady(),
        &[(0, 2.0, None), (1, 2.0, None), (2, 2.0, None), (0, 4.0, Some(6.0)), (1, 4.0, Some(6.0))],
    ));

    player.input(press(1.0 - 0.023, 0));
    player.input(press(1.0 + 0.031, 1));
    player.input(press(2.0, 0));
    player.input(press(2.0, 1));
    player.input(release(3.0 - 0.050, 0));
    player.advance(4.0);

    let milliseconds: Vec<Option<f64>> = player
        .drain_events()
        .filter_map(|event| match event {
            Event::Judged { offset, .. } => Some(offset.map(|offset| (offset * 1000.0).round())),
            Event::Sound { .. } | Event::SoundCut { .. } => None,
        })
        .collect();
    assert_eq!(milliseconds, [Some(-23.0), Some(31.0), None, Some(0.0), Some(0.0), Some(-50.0), None]);
}

#[test]
fn dropped_hold_cuts_its_sound() {
    let mut player = Player::new(&chart(steady(), &[(0, 2.0, Some(4.0)), (1, 2.0, Some(4.0))]));
    player.input(press(1.0, 0));
    player.input(press(1.0, 1));
    player.drain_events().for_each(drop);

    player.input(release(1.5, 0));
    player.input(release(1.95, 1));

    let cuts: Vec<Event> = player.drain_events().filter(|event| matches!(event, Event::SoundCut { .. })).collect();
    assert_eq!(cuts, [Event::SoundCut { note: 0 }]);
}

#[test]
fn hold_with_a_missed_head_fails_as_a_whole() {
    let mut player = Player::new(&chart(steady(), &[(0, 2.0, Some(4.0))]));

    player.input(press(1.5, 0));

    assert_eq!(judgments(&mut player), [(0, Judgment::Miss), (0, Judgment::Miss)]);
    assert_eq!(player.note_states()[0], NoteState::Failed);
}

#[test]
fn bad_and_miss_break_the_combo_and_score_is_the_share_of_perfect_points() {
    let mut player = Player::new(&chart(steady(), &[(0, 2.0, None), (0, 4.0, None), (0, 6.0, None), (0, 8.0, None)]));

    player.input(press(1.0, 0));
    player.input(press(2.03, 0));
    assert_eq!(player.tally().combo(), 2);
    player.input(press(3.12, 0));
    assert_eq!(player.tally().combo(), 0);
    player.advance(5.0);

    assert_eq!(player.tally().max_combo(), 2);
    assert_eq!(player.tally().count(Judgment::Miss), 1);
    // Perfect 4 + great 3 + bad 1 + miss 0 out of 16.
    assert_eq!(player.tally().score(), MAX_SCORE / 2);
}

#[test]
fn autoplay_clears_everything_with_the_best_judgment() {
    // On lane 1, a tap right before a hold, and another hold starting where that one ends.
    let chart = chart(
        steady(),
        &[
            (0, 1.0, None),
            (1, 1.95, None),
            (1, 2.0, Some(3.0)),
            (2, 2.0, None),
            (1, 3.0, Some(4.0)),
            (3, 4.0, None),
        ],
    );
    let mut player = Player::new(&chart);
    assert!(!player.is_finished());

    for input in autoplay(&chart) {
        player.input(input);
    }
    player.advance(10.0);

    assert!(player.is_finished());
    assert_eq!(player.tally().count(Judgment::Perfect), 8);
    assert_eq!(player.tally().max_combo(), 8);
    assert_eq!(player.tally().score(), MAX_SCORE);
}

#[test]
fn notes_are_judged_at_their_time_through_tempo_change_and_stop() {
    // 120 bpm for 4 beats (2 s), then 240 bpm; at beat 8 (3 s) a 2-beat stop (0.5 s). Beat 9 is at 3.75 s.
    let timing = Timing::new(120.0, &[(Beat(4.0), 240.0)], &[(Beat(8.0), Beat(2.0))]);
    let mut player = Player::new(&chart(timing, &[(0, 6.0, None), (0, 9.0, None)]));

    player.input(press(2.5, 0));
    // Where beat 9 would be without the stop.
    player.input(press(3.25, 0));
    assert_eq!(judgments(&mut player), [(0, Judgment::Perfect)]);

    player.input(press(3.75, 0));
    assert_eq!(judgments(&mut player), [(1, Judgment::Perfect)]);
}
