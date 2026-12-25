//! Engine-independent gameplay: judges timestamped lane input against a chart.
//!
//! Times are seconds from the start of the chart, as produced by `ryg_chart::Timing::time_at`. The player has no clock of
//! its own; the caller feeds it inputs in the order of their times. An input is judged at its own time even when the song has
//! already been advanced past it, unless its note has been missed by then.

use ryg_chart::Chart;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Judgment {
    Perfect,
    Great,
    Good,
    Bad,
    Miss,
}

impl Judgment {
    pub const ALL: [Judgment; 5] = [Judgment::Perfect, Judgment::Great, Judgment::Good, Judgment::Bad, Judgment::Miss];

    /// Largest distance in seconds between an input and its note that still earns this judgment.
    pub const fn window(self) -> f64 {
        match self {
            Judgment::Perfect => 0.020,
            Judgment::Great => 0.045,
            Judgment::Good => 0.090,
            Judgment::Bad | Judgment::Miss => 0.135,
        }
    }

    const fn points(self) -> u64 {
        match self {
            Judgment::Perfect => 4,
            Judgment::Great => 3,
            Judgment::Good => 2,
            Judgment::Bad => 1,
            Judgment::Miss => 0,
        }
    }

    pub const fn breaks_combo(self) -> bool {
        matches!(self, Judgment::Bad | Judgment::Miss)
    }

    /// Judgment for an input `distance` seconds away from its note; `None` beyond the widest window.
    fn of(distance: f64) -> Option<Judgment> {
        [Judgment::Perfect, Judgment::Great, Judgment::Good, Judgment::Bad]
            .into_iter()
            .find(|judgment| distance.abs() <= judgment.window())
    }
}

pub const MAX_SCORE: u32 = 1_000_000;

/// How much wider the windows are for releasing a hold than for pressing a note.
const RELEASE_LENIENCE: f64 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteState {
    /// Neither hit nor missed yet.
    Pending,
    /// A hold whose head was hit and whose key is still down.
    Held,
    /// Hit; for a hold, kept down until its end was judged.
    Cleared,
    /// Missed, or a hold released too early.
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    Press,
    Release,
}

#[derive(Clone, Copy, Debug)]
pub struct LaneInput {
    pub time: f64,
    pub lane: u8,
    pub kind: InputKind,
}

/// `note` is an index into `Chart::notes`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// A tap, a hold's head or a hold's end was judged. `offset` is how many seconds after the right time the key went down or
    /// up, negative when it was early. There is none for a miss, nor for a hold kept down to its end.
    Judged { note: usize, judgment: Judgment, offset: Option<f64> },
    /// The note's sound is to be played now.
    Sound { note: usize },
    /// A hold was released too early; its sound is to stop now.
    SoundCut { note: usize },
}

struct NoteTime {
    start: f64,
    /// End of a hold.
    end: Option<f64>,
}

struct Lane {
    /// Indices into `Chart::notes`, in chart order.
    notes: Vec<usize>,
    /// Position in `notes` of the first note that is still pending or held.
    front: usize,
}

pub struct Player {
    times: Vec<NoteTime>,
    states: Vec<NoteState>,
    lanes: Vec<Lane>,
    tally: Tally,
    events: Vec<Event>,
}

/// The judgments made so far and what they add up to.
#[derive(Clone)]
pub struct Tally {
    combo: u32,
    max_combo: u32,
    counts: [u32; Judgment::ALL.len()],
    /// Number of judgments a full play of the chart produces: one per tap, two per hold.
    total_judgments: u32,
}

impl Player {
    pub fn new(chart: &Chart) -> Self {
        let times: Vec<NoteTime> = chart
            .notes
            .iter()
            .map(|note| NoteTime {
                start: chart.timing.time_at(note.beat),
                end: note.hold_end.map(|end| chart.timing.time_at(end)),
            })
            .collect();
        let lanes = (0..chart.lane_count)
            .map(|lane| Lane {
                notes: (0..chart.notes.len()).filter(|&index| chart.notes[index].lane == lane).collect(),
                front: 0,
            })
            .collect();
        let total_judgments = times.iter().map(|time| if time.end.is_some() { 2 } else { 1 }).sum();

        Self {
            states: vec![NoteState::Pending; times.len()],
            times,
            lanes,
            tally: Tally {
                combo: 0,
                max_combo: 0,
                counts: [0; Judgment::ALL.len()],
                total_judgments,
            },
            events: Vec::new(),
        }
    }

    /// Moves the song to `time`: notes left unhit past their window are missed and holds kept down to their end are cleared.
    pub fn advance(&mut self, time: f64) {
        for lane in 0..self.lanes.len() {
            while let Some(note) = self.front(lane) {
                let NoteTime { start, end } = self.times[note];
                match self.states[note] {
                    NoteState::Pending if time > start + Judgment::Miss.window() => self.miss(lane, note),
                    // Only the early side of a release is judged, so a key that is still down at the end has done all it can.
                    NoteState::Held if end.is_some_and(|end| time >= end) => {
                        self.judge(note, Judgment::Perfect, None);
                        self.finish(lane, NoteState::Cleared);
                    }
                    _ => break,
                }
            }
        }
    }

    pub fn input(&mut self, input: LaneInput) {
        self.advance(input.time);

        let lane = usize::from(input.lane);
        if input.kind == InputKind::Press {
            self.pass_over_notes(lane, input.time);
        }
        let Some(note) = self.front(lane) else {
            return;
        };
        let NoteTime { start, end } = self.times[note];
        match (input.kind, self.states[note]) {
            (InputKind::Press, NoteState::Pending) => {
                // A press too early to be judged still sounds the upcoming note, so the lane is never silent.
                self.events.push(Event::Sound { note });
                if self.is_extra(lane, input.time) {
                    return;
                }
                let offset = input.time - start;
                let Some(judgment) = Judgment::of(offset) else {
                    return;
                };
                self.judge(note, judgment, Some(offset));
                if end.is_some() {
                    self.states[note] = NoteState::Held;
                } else {
                    self.finish(lane, NoteState::Cleared);
                }
            }
            (InputKind::Release, NoteState::Held) => {
                let offset = input.time - end.expect("only holds are held");
                match Judgment::of(offset / RELEASE_LENIENCE) {
                    Some(judgment) => {
                        self.judge(note, judgment, Some(offset));
                        self.finish(lane, NoteState::Cleared);
                    }
                    None => {
                        self.events.push(Event::SoundCut { note });
                        self.judge(note, Judgment::Miss, None);
                        self.finish(lane, NoteState::Failed);
                    }
                }
            }
            _ => {}
        }
    }

    /// Takes the events produced since the last call, in the order they happened.
    pub fn drain_events(&mut self) -> impl Iterator<Item = Event> + '_ {
        self.events.drain(..)
    }

    /// Whether every note has been judged.
    pub fn is_finished(&self) -> bool {
        self.lanes.iter().all(|lane| lane.front == lane.notes.len())
    }

    /// By index into `Chart::notes`.
    pub fn note_states(&self) -> &[NoteState] {
        &self.states
    }

    pub fn tally(&self) -> &Tally {
        &self.tally
    }

    /// Misses the notes that a press at `time` is late for while it is a good hit of the note after them. Otherwise the presses
    /// after a left out one would each be judged against the note before their own, until a gap in the lane.
    fn pass_over_notes(&mut self, lane: usize, time: f64) {
        let good = Judgment::Good.window();
        while let &[note, next, ..] = &self.lanes[lane].notes[self.lanes[lane].front..]
            && self.states[note] == NoteState::Pending
            && time - self.times[note].start > good
            && (time - self.times[next].start).abs() <= good
        {
            self.miss(lane, note);
        }
    }

    /// Whether a press at `time` is too early for a good hit of the pending note while it would be one of the note before, or of the end of that
    /// hold, had that not been hit already. Otherwise the presses after an extra one would each be judged against the note after their own, until
    /// a gap in the lane.
    fn is_extra(&self, lane: usize, time: f64) -> bool {
        let good = Judgment::Good.window();
        let Lane { notes, front } = &self.lanes[lane];
        let Some(&[previous, note]) = front.checked_sub(1).and_then(|previous| notes.get(previous..=*front)?.as_array()) else {
            return false;
        };
        let NoteTime { start, end } = self.times[previous];

        self.states[previous] == NoteState::Cleared && self.times[note].start - time > good && time - end.unwrap_or(start) <= good
    }

    /// Misses the pending note at the front of `lane`, for a hold its head and its end.
    fn miss(&mut self, lane: usize, note: usize) {
        self.judge(note, Judgment::Miss, None);
        if self.times[note].end.is_some() {
            self.judge(note, Judgment::Miss, None);
        }
        self.finish(lane, NoteState::Failed);
    }

    fn front(&self, lane: usize) -> Option<usize> {
        let lane = &self.lanes[lane];
        lane.notes.get(lane.front).copied()
    }

    fn finish(&mut self, lane: usize, state: NoteState) {
        let lane = &mut self.lanes[lane];
        self.states[lane.notes[lane.front]] = state;
        lane.front += 1;
    }

    fn judge(&mut self, note: usize, judgment: Judgment, offset: Option<f64>) {
        self.tally.add(judgment);
        self.events.push(Event::Judged { note, judgment, offset });
    }
}

impl Tally {
    pub fn combo(&self) -> u32 {
        self.combo
    }

    pub fn max_combo(&self) -> u32 {
        self.max_combo
    }

    pub fn count(&self, judgment: Judgment) -> u32 {
        self.counts[judgment as usize]
    }

    /// Share of the points an all-perfect play earns, scaled to `MAX_SCORE`.
    pub fn score(&self) -> u32 {
        if self.total_judgments == 0 {
            return 0;
        }
        let points: u64 = Judgment::ALL
            .iter()
            .map(|&judgment| u64::from(self.count(judgment)) * judgment.points())
            .sum();
        let max_points = u64::from(self.total_judgments) * Judgment::Perfect.points();

        (points * u64::from(MAX_SCORE) / max_points) as u32
    }

    fn add(&mut self, judgment: Judgment) {
        self.counts[judgment as usize] += 1;
        self.combo = if judgment.breaks_combo() { 0 } else { self.combo + 1 };
        self.max_combo = self.max_combo.max(self.combo);
    }
}

/// How long autoplay keeps the key of a tap down, which is about as long as a player does.
const TAP_DURATION: f64 = 0.08;

/// Inputs that play `chart` perfectly, sorted by time.
pub fn autoplay(chart: &Chart) -> Vec<LaneInput> {
    let mut inputs = Vec::with_capacity(chart.notes.len() * 2);
    let mut next_presses = vec![f64::INFINITY; usize::from(chart.lane_count)];
    for note in chart.notes.iter().rev() {
        let press = chart.timing.time_at(note.beat);
        let next_press = &mut next_presses[usize::from(note.lane)];
        let release = note
            .hold_end
            .map_or((press + TAP_DURATION).min(*next_press), |end| chart.timing.time_at(end));
        *next_press = press;
        inputs.extend([(release, InputKind::Release), (press, InputKind::Press)].map(|(time, kind)| LaneInput { time, lane: note.lane, kind }));
    }
    // Back in chart order, the stable sort keeps a release ahead of the next press on its lane at the same instant.
    inputs.reverse();
    inputs.sort_by(|a, b| a.time.total_cmp(&b.time));

    inputs
}
