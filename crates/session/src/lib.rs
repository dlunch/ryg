//! A song being played: chart, player and sound, driven by the moments at which things happen.
//!
//! Inputs are judged and heard when they are given, at the time they are stamped with. Whoever draws the game asks for a
//! `Frame` whenever it needs one; when and how often it does has no influence on the judgments.

mod lane;

use std::{iter::Peekable, ops::RangeInclusive, sync::Arc, vec};

use ryg_audio::Audio;
use ryg_chart::{BgmAction, BgmEvent, Chart};
use ryg_player::{Event, InputKind, Judgment, LaneInput, NoteState, Player, Tally};
use web_time::Instant;

pub use self::lane::Lane;
use self::lane::LaneState;

/// What comes before the song starts or goes on, which may be at a note.
#[derive(Clone, Copy)]
struct LeadIn {
    /// Seconds that are called out.
    countdown: u32,
    /// Seconds from there to `end`.
    get_ready: f64,
    /// When the song starts or goes on, in seconds from the start of the chart.
    end: f64,
}

impl LeadIn {
    /// Of a song that has been loaded, which the player has waited for.
    const FIRST_RUN: Self = Self {
        countdown: 0,
        get_ready: 2.0,
        end: 0.0,
    };
    const RESTART: Self = Self {
        countdown: 3,
        get_ready: 1.0,
        end: 0.0,
    };

    /// Of a song that goes on at `end`. The notes come down to there once more, and after the countdown those next to it can be hit.
    fn resume(end: f64) -> Self {
        Self {
            countdown: 3,
            get_ready: Judgment::Miss.window(),
            end,
        }
    }

    fn start(self) -> f64 {
        self.end - f64::from(self.countdown) - self.get_ready
    }

    /// The number to call out at a time from the start of the chart.
    fn count(self, time: f64) -> Option<u32> {
        let left = self.end - time - self.get_ready;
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
    lanes: Vec<LaneState>,
    judged: Option<Judged>,
    combo_broken: Option<f64>,
    settings: Settings,
    restarts: u32,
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
    /// Seconds from the start of the chart, negative before it. Goes back when a song is resumed.
    pub time: f64,
    /// The `time` of the background animation, which waits for the song to get to where it was paused.
    pub background_time: f64,
    pub is_paused: bool,
    /// The number to call out before the song starts over or goes on, down to 1.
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
            audio: Audio::new(&chart, soundfont, settings.volume, lead_in.start())?,
            lead_in,
            autoplay: autoplay.then(|| autoplay_inputs(&chart)),
            lanes: vec![LaneState::default(); chart.lane_count.into()],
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
        self.lanes.fill(LaneState::default());
        self.judged = None;
        self.combo_broken = None;
        self.lead_in = LeadIn::RESTART;
        self.audio.restart(&self.chart, self.lead_in.start());
        self.restarts += 1;
    }

    /// Stands still from `at` on, with every key let go of, until the song is resumed or started over.
    pub fn pause(&mut self, at: Instant) {
        self.advance(self.audio.time_at(at));
        self.release_all(at);
        self.audio.pause(at);
    }

    /// Lets a paused song go on after a countdown.
    pub fn resume(&mut self, at: Instant) {
        // A pause during a lead-in does not change where that leads.
        self.lead_in = LeadIn::resume(self.lead_in.end.max(self.audio.time_at(at)));
        self.audio.resume(self.lead_in.start());
        // Their times are still to come once more.
        self.lanes.fill(LaneState::default());
        self.judged = None;
        self.combo_broken = None;
    }

    pub fn is_paused(&self) -> bool {
        self.audio.is_paused()
    }

    /// Whether every note has been judged and every sound has ended.
    pub fn is_finished(&self) -> bool {
        !self.is_paused() && self.player.is_finished() && self.audio.is_finished()
    }

    /// Judges the key of `lane`, which went down or up at `at`, and plays its sound. During a countdown it only lights the lane.
    /// Does nothing during a pause or while the game plays by itself.
    pub fn input(&mut self, lane: u8, kind: InputKind, at: Instant) {
        if self.is_autoplay() || self.is_paused() {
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

    /// What there is to see at `at`. Whatever is shorter than a frame is part of the next one only.
    pub fn frame(&mut self, at: Instant) -> Frame {
        let time = self.audio.time_at(at);
        self.advance(time);

        Frame {
            time,
            background_time: if self.lead_in.end > 0.0 { time.max(self.lead_in.end) } else { time },
            is_paused: self.is_paused(),
            countdown: self.lead_in.count(time),
            lanes: self.lanes.iter_mut().map(LaneState::next_frame).collect(),
            note_states: self.player.note_states().to_vec(),
            judged: self.judged,
            combo_broken: self.combo_broken,
            tally: self.player.tally().clone(),
            settings: self.settings,
            restarts: self.restarts,
            is_finished: self.is_finished(),
        }
    }

    /// Lets everything happen up to `time`.
    fn advance(&mut self, time: f64) {
        while let Some(input) = self.autoplay.as_mut().and_then(|inputs| inputs.next_if(|input| input.time <= time)) {
            self.play(input);
        }
        self.player.advance(time);
        self.handle_events(time);
    }

    fn play(&mut self, input: LaneInput) {
        let lane = &mut self.lanes[usize::from(input.lane)];
        match input.kind {
            InputKind::Press => lane.press(),
            InputKind::Release => lane.release(),
        }
        if self.lead_in.count(input.time).is_some() {
            return;
        }

        self.player.input(input);
        self.handle_events(input.time);
    }

    fn handle_events(&mut self, time: f64) {
        for event in self.player.drain_events() {
            match event {
                Event::Judged { note, judgment, offset } => {
                    let judged = Judged { judgment, offset, time };
                    self.lanes[usize::from(self.chart.notes[note].lane)].judge(judged);
                    self.judged = Some(judged);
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
    fn counts_down_before_a_restart_but_not_before_the_first_run() {
        let times = [-4.1, -3.9, -2.5, -1.1, -0.9, 0.5];

        assert_eq!(
            times.map(|time| LeadIn::RESTART.count(time)),
            [Some(3), Some(3), Some(2), Some(1), None, None]
        );
        assert_eq!(times.map(|time| LeadIn::FIRST_RUN.count(time)), [None; 6]);
    }

    #[test]
    fn counts_down_to_where_a_song_goes_on() {
        let lead_in = LeadIn::resume(60.0);

        assert_eq!(lead_in.count(lead_in.start()), Some(3));
        assert_eq!(lead_in.count(59.8), Some(1));
        assert_eq!(lead_in.count(59.9), None);
    }
}
