use std::{iter::Peekable, vec};

use bevy::{
    input::{
        ButtonState,
        keyboard::{KeyboardFocusLost, KeyboardInput},
    },
    prelude::*,
};
use ryg_audio::Audio;
use ryg_chart::{BgmAction, BgmEvent, Chart};
use ryg_player::{Event, InputKind, Judgment, LaneInput, Player};

use crate::{Screen, key_bindings::LaneKey};

/// The chart being played, and where it is as of the current frame.
#[derive(Resource)]
pub struct Song {
    pub chart: Chart,
    pub player: Player,
    audio: Audio,
    pub keys: &'static [LaneKey],
    /// Inputs still to be made when the game plays by itself.
    autoplay: Option<Peekable<vec::IntoIter<LaneInput>>>,
    /// Seconds from the start of the chart.
    pub time: f64,
    /// Whether the key of each lane is down.
    pub pressed: Vec<bool>,
    /// The latest judgment and when it was made.
    pub judged: Option<(Judgment, f64)>,
}

impl Song {
    pub fn new(chart: Chart, mut audio: Audio, keys: &'static [LaneKey], autoplay: bool) -> Self {
        Self {
            player: Player::new(&chart),
            keys,
            autoplay: autoplay.then(|| ryg_player::autoplay(&chart).into_iter().peekable()),
            time: audio.time(),
            pressed: vec![false; keys.len()],
            judged: None,
            audio,
            chart,
        }
    }

    pub fn is_autoplay(&self) -> bool {
        self.autoplay.is_some()
    }

    fn input(&mut self, input: LaneInput) {
        self.pressed[usize::from(input.lane)] = input.kind == InputKind::Press;
        self.player.input(input);
    }
}

/// Moves the sounds of the notes to the bgm. Nobody's key press has to be heard at once when the game plays by itself, so the
/// sounds can start at the exact time of their notes.
pub fn with_automatic_sounds(mut chart: Chart) -> Chart {
    let sounds = chart.notes.iter_mut().filter_map(|note| {
        Some(BgmEvent {
            beat: note.beat,
            action: BgmAction::Play(note.sound.take()?),
        })
    });
    chart.bgm.extend(sounds);
    chart.bgm.sort_by(|a, b| a.beat.0.total_cmp(&b.beat.0));

    chart
}

pub fn start(song: Res<Song>) -> Result {
    Ok(song.audio.start()?)
}

pub fn play(mut song: ResMut<Song>, mut key_events: MessageReader<KeyboardInput>, mut focus_losses: MessageReader<KeyboardFocusLost>) {
    let song = &mut *song;
    song.time = song.audio.time();
    let time = song.time;

    if let Some(mut inputs) = song.autoplay.take() {
        while let Some(input) = inputs.next_if(|input| input.time <= time) {
            song.input(input);
        }
        song.autoplay = Some(inputs);
    } else {
        for event in key_events.read().filter(|event| !event.repeat) {
            let Some(lane) = song.keys.iter().position(|(key, _)| *key == event.key_code) else {
                continue;
            };
            song.input(LaneInput {
                time,
                lane: lane as u8,
                kind: match event.state {
                    ButtonState::Pressed => InputKind::Press,
                    ButtonState::Released => InputKind::Release,
                },
            });
        }
        // The window is not told about keys released while it has no focus.
        if focus_losses.read().count() > 0 {
            for lane in 0..song.chart.lane_count {
                song.input(LaneInput {
                    time,
                    lane,
                    kind: InputKind::Release,
                });
            }
        }
    }
    song.player.advance(time);

    for event in song.player.drain_events() {
        match event {
            Event::Judged { judgment, .. } => song.judged = Some((judgment, time)),
            Event::Sound { note } => song.audio.play(&song.chart.notes[note], &song.chart.timing),
            Event::SoundCut { note } => song.audio.cut(&song.chart.notes[note]),
        }
    }
}

pub fn finish(song: Res<Song>, mut screen: ResMut<NextState<Screen>>) {
    if song.player.is_finished() && song.audio.is_finished() {
        screen.set(Screen::Result);
    }
}
