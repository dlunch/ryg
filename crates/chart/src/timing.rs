use std::ops::{Add, Sub};

/// Position in a chart, in quarter notes from its start.
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct Beat(pub f64);

impl Add for Beat {
    type Output = Beat;

    fn add(self, rhs: Beat) -> Beat {
        Beat(self.0 + rhs.0)
    }
}

impl Sub for Beat {
    type Output = Beat;

    fn sub(self, rhs: Beat) -> Beat {
        Beat(self.0 - rhs.0)
    }
}

/// Maps between beats and seconds through the chart's tempo changes and stops.
#[derive(Clone)]
pub struct Timing {
    segments: Vec<Segment>,
}

/// The song reaches `beat` at `time`, stays there for `stop` seconds, then advances at `bpm`.
#[derive(Clone)]
struct Segment {
    beat: f64,
    time: f64,
    stop: f64,
    bpm: f64,
}

impl Timing {
    /// `bpm_changes` are `(position, bpm)` with positive finite bpm. `stops` are `(position, length)`, the length being
    /// measured in beats at the tempo in effect at that position, after a tempo change at the same position.
    pub fn new(initial_bpm: f64, bpm_changes: &[(Beat, f64)], stops: &[(Beat, Beat)]) -> Self {
        let mut positions: Vec<f64> = bpm_changes
            .iter()
            .map(|(beat, _)| beat.0)
            .chain(stops.iter().map(|(beat, _)| beat.0))
            .collect();
        positions.push(0.0);
        positions.sort_by(f64::total_cmp);
        positions.dedup();

        let mut bpm_changes = bpm_changes.to_vec();
        bpm_changes.sort_by(|(a, _), (b, _)| a.0.total_cmp(&b.0));
        let mut bpm_changes = bpm_changes.into_iter().peekable();
        let mut stops = stops.to_vec();
        stops.sort_by(|(a, _), (b, _)| a.0.total_cmp(&b.0));
        let mut stops = stops.into_iter().peekable();

        let mut segments: Vec<Segment> = Vec::with_capacity(positions.len());
        let mut bpm = initial_bpm;
        for beat in positions {
            let time = segments
                .last()
                .map_or(0.0, |last| last.time + last.stop + (beat - last.beat) * 60.0 / last.bpm);
            // A later change at the same position overrides an earlier one, as in the source files.
            while let Some((_, changed)) = bpm_changes.next_if(|(at, _)| at.0 == beat) {
                bpm = changed;
            }
            let mut stop = 0.0;
            while let Some((_, length)) = stops.next_if(|(at, _)| at.0 == beat) {
                stop += length.0 * 60.0 / bpm;
            }
            segments.push(Segment { beat, time, stop, bpm });
        }

        Self { segments }
    }

    pub fn initial_bpm(&self) -> f64 {
        self.segments[0].bpm
    }

    /// Seconds from the start of the chart at which `beat` is reached.
    pub fn time_at(&self, beat: Beat) -> f64 {
        let index = self.segments.partition_point(|segment| segment.beat <= beat.0).saturating_sub(1);
        let segment = &self.segments[index];
        if beat.0 <= segment.beat {
            return segment.time + (beat.0 - segment.beat) * 60.0 / segment.bpm;
        }

        segment.time + segment.stop + (beat.0 - segment.beat) * 60.0 / segment.bpm
    }

    /// Position the song is at `time` seconds from the start; negative before the start.
    pub fn beat_at(&self, time: f64) -> Beat {
        let index = self.segments.partition_point(|segment| segment.time <= time).saturating_sub(1);
        let segment = &self.segments[index];
        if time <= segment.time {
            return Beat(segment.beat + (time - segment.time) * segment.bpm / 60.0);
        }

        Beat(segment.beat + (time - segment.time - segment.stop).max(0.0) * segment.bpm / 60.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_through_tempo_change_and_stop() {
        // 120 bpm for 4 beats (2 s), then 240 bpm; at beat 8 (3 s) a 2-beat stop at 240 bpm (0.5 s).
        let timing = Timing::new(120.0, &[(Beat(4.0), 240.0)], &[(Beat(8.0), Beat(2.0))]);

        assert_eq!(timing.time_at(Beat(2.0)), 1.0);
        assert_eq!(timing.time_at(Beat(6.0)), 2.5);
        assert_eq!(timing.time_at(Beat(8.0)), 3.0);
        assert_eq!(timing.time_at(Beat(9.0)), 3.75);

        assert_eq!(timing.beat_at(-0.5), Beat(-1.0));
        assert_eq!(timing.beat_at(2.5), Beat(6.0));
        assert_eq!(timing.beat_at(3.25), Beat(8.0));
        assert_eq!(timing.beat_at(3.75), Beat(9.0));
    }
}
