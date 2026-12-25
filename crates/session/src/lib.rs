//! A song being played: chart, player and sound, driven by the moments at which things happen.
//!
//! Inputs are judged and heard when they are given, at the time they are stamped with. Whoever draws the game asks for a
//! `Frame` whenever it needs one; when and how often it does has no influence on the judgments.

use std::{iter::Peekable, ops::RangeInclusive, sync::Arc, time::Duration, vec};

use ryg_audio::Audio;
use ryg_chart::{BgmAction, BgmEvent, Chart};
use ryg_player::{Event, InputKind, Judgment, LaneInput, NoteState, Player, Tally};
use web_time::Instant;

/// What comes before the chart, which may begin with a note.
#[derive(Clone, Copy)]
struct LeadIn {
    /// Seconds that are called out.
    countdown: u32,
    /// Seconds from there to the start of the chart.
    get_ready: u32,
}

impl LeadIn {
    /// Of a song that has been loaded, which the player has waited for.
    const FIRST_RUN: Self = Self { countdown: 0, get_ready: 2 };
    const RESTART: Self = Self { countdown: 3, get_ready: 1 };

    fn duration(self) -> Duration {
        Duration::from_secs((self.countdown + self.get_ready).into())
    }

    /// The number to call out at a time from the start of the chart.
    fn count(self, time: f64) -> Option<u32> {
        let left = -time - f64::from(self.get_ready);
        // The sound takes a moment to come out, in which the time is before the lead-in.
        let count = (left.ceil() as u32).min(self.countdown);

        (count > 0).then_some(count)
    }
}

/// Scroll speeds to choose from.
pub const SPEEDS: RangeInclusive<f32> = 0.25..=10.0;
const SPEED_STEP: f32 = 0.25;
const VOLUME_STEP: f32 = 0.05;

/// What the user can change during a song and wants to keep for the next one.
#[derive(Clone, Copy, PartialEq)]
pub struct Settings {
    /// Scroll speed multiplier.
    pub speed: f32,
    /// Master volume, 0.0 to 1.0.
    pub volume: f32,
}

#[derive(Clone, Copy)]
pub enum Step {
    Up,
    Down,
}

type AutoplayInputs = Peekable<vec::IntoIter<LaneInput>>;

pub struct Session {
    chart: Arc<Chart>,
    player: Player,
    audio: Audio,
    lead_in: LeadIn,
    /// Inputs still to be made when the game plays by itself.
    autoplay: Option<AutoplayInputs>,
    lanes: Vec<Lane>,
    /// Whether the key of each lane is down.
    keys: Vec<bool>,
    judged: Option<Judged>,
    combo_broken: Option<f64>,
    settings: Settings,
    restarts: u32,
}

/// What there is to see of a lane apart from its notes.
#[derive(Clone, Copy, Default)]
pub struct Lane {
    /// Whether the key is down, or has been since the last frame.
    pub is_lit: bool,
    /// The latest judgment of its notes.
    pub judged: Option<Judged>,
}

#[derive(Clone, Copy)]
pub struct Judged {
    pub judgment: Judgment,
    /// How many seconds too late the key went down or up, negative when it was early; `None` if no key was judged.
    pub offset: Option<f64>,
    /// When it was made, as `Frame::time`.
    pub time: f64,
}

/// What there is to see of the song at one moment.
pub struct Frame {
    /// Seconds from the start of the chart, negative during the lead-in.
    pub time: f64,
    /// The number to call out before the song starts over, down to 1.
    pub countdown: Option<u32>,
    pub lanes: Vec<Lane>,
    /// By index into `Chart::notes`.
    pub note_states: Vec<NoteState>,
    /// The latest judgment of all lanes.
    pub judged: Option<Judged>,
    /// When a note was last missed or hit badly, as `time`.
    pub combo_broken: Option<f64>,
    pub tally: Tally,
    pub settings: Settings,
    /// How often the song has been started over.
    pub restarts: u32,
    /// Whether every note has been judged and every sound has ended.
    pub is_finished: bool,
}

impl Session {
    /// Prepares the sound of `chart`, silent until `start`. `soundfont` is the contents of an .sf2 file to use
    /// instead of the built-in one.
    pub fn new(chart: Chart, soundfont: Option<&[u8]>, settings: Settings, autoplay: bool) -> Result<Self, ryg_audio::Error> {
        let chart = if autoplay { with_automatic_sounds(chart) } else { chart };
        let lead_in = LeadIn::FIRST_RUN;

        Ok(Self {
            player: Player::new(&chart),
            audio: Audio::new(&chart, soundfont, settings.volume, lead_in.duration())?,
            lead_in,
            autoplay: autoplay.then(|| autoplay_inputs(&chart)),
            lanes: vec![Lane::default(); chart.lane_count.into()],
            keys: vec![false; chart.lane_count.into()],
            judged: None,
            combo_broken: None,
            settings,
            restarts: 0,
            chart: Arc::new(chart),
        })
    }

    pub fn chart(&self) -> &Arc<Chart> {
        &self.chart
    }

    pub fn is_autoplay(&self) -> bool {
        self.autoplay.is_some()
    }

    pub fn start(&self) -> Result<(), ryg_audio::Error> {
        self.audio.start()
    }

    /// Starts the song over after a countdown, as if nothing had been played. The settings stay.
    pub fn restart(&mut self) {
        self.player = Player::new(&self.chart);
        self.autoplay = self.is_autoplay().then(|| autoplay_inputs(&self.chart));
        self.lanes.fill(Lane::default());
        self.keys.fill(false);
        self.judged = None;
        self.combo_broken = None;
        self.lead_in = LeadIn::RESTART;
        self.audio.restart(&self.chart, self.lead_in.duration());
        self.restarts += 1;
    }

    /// Judges the key of `lane`, which went down or up at `at`, and plays its sound. Does nothing while the game plays by
    /// itself.
    pub fn input(&mut self, lane: u8, kind: InputKind, at: Instant) {
        if self.is_autoplay() {
            return;
        }

        self.play(LaneInput {
            time: self.audio.time_at(at),
            lane,
            kind,
        });
    }

    /// Lets go of every key, for when the keyboard has been lost and nobody tells about keys anymore.
    pub fn release_all(&mut self, at: Instant) {
        for lane in 0..self.chart.lane_count {
            self.input(lane, InputKind::Release, at);
        }
    }

    pub fn change_speed(&mut self, direction: Step) {
        self.settings.speed = step(self.settings.speed, direction, SPEED_STEP, SPEEDS);
    }

    pub fn change_volume(&mut self, direction: Step) {
        self.settings.volume = step(self.settings.volume, direction, VOLUME_STEP, 0.0..=1.0);
        self.audio.set_volume(self.settings.volume);
    }

    pub fn frame(&mut self, at: Instant) -> Frame {
        let time = self.audio.time_at(at);
        while let Some(input) = self.autoplay.as_mut().and_then(|inputs| inputs.next_if(|input| input.time <= time)) {
            self.play(input);
        }
        self.player.advance(time);
        self.handle_events(time);

        let lanes = self.lanes.clone();
        for (lane, &is_down) in self.lanes.iter_mut().zip(&self.keys) {
            lane.is_lit = is_down;
        }

        Frame {
            time,
            countdown: self.lead_in.count(time),
            lanes,
            note_states: self.player.note_states().to_vec(),
            judged: self.judged,
            combo_broken: self.combo_broken,
            tally: self.player.tally().clone(),
            settings: self.settings,
            restarts: self.restarts,
            is_finished: self.player.is_finished() && self.audio.is_finished(),
        }
    }

    fn play(&mut self, input: LaneInput) {
        let is_down = input.kind == InputKind::Press;
        self.keys[usize::from(input.lane)] = is_down;
        self.lanes[usize::from(input.lane)].is_lit |= is_down;

        self.player.input(input);
        self.handle_events(input.time);
    }

    fn handle_events(&mut self, time: f64) {
        for event in self.player.drain_events() {
            match event {
                Event::Judged { note, judgment, offset } => {
                    let judged = Some(Judged { judgment, offset, time });
                    self.lanes[usize::from(self.chart.notes[note].lane)].judged = judged;
                    self.judged = judged;
                    if judgment.breaks_combo() {
                        self.combo_broken = Some(time);
                    }
                }
                Event::Sound { note } => self.audio.play(&self.chart.notes[note], &self.chart.timing),
                Event::SoundCut { note } => self.audio.cut(&self.chart.notes[note]),
            }
        }
    }
}

fn autoplay_inputs(chart: &Chart) -> AutoplayInputs {
    ryg_player::autoplay(chart).into_iter().peekable()
}

/// The multiple of `size` that is about one step away from `value`, within `range`.
fn step(value: f32, direction: Step, size: f32, range: RangeInclusive<f32>) -> f32 {
    let target = match direction {
        Step::Up => value + size,
        Step::Down => value - size,
    };

    ((target / size).round() * size).clamp(*range.start(), *range.end())
}

/// Moves the sounds of the notes to the bgm. Nobody's key press has to be heard at once when the game plays by itself, so the
/// sounds can start at the exact time of their notes.
fn with_automatic_sounds(mut chart: Chart) -> Chart {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_down_before_a_restart_only() {
        let times = [-4.1, -3.9, -2.5, -1.1, -0.9, 0.5];

        assert_eq!(
            times.map(|time| LeadIn::RESTART.count(time)),
            [Some(3), Some(3), Some(2), Some(1), None, None]
        );
        assert_eq!(times.map(|time| LeadIn::FIRST_RUN.count(time)), [None; 6]);
    }
}
