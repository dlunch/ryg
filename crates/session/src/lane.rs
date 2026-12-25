use crate::Judged;

/// What there is to see of a lane apart from its notes. What is shorter than a frame is there for one frame.
#[derive(Clone, Copy, Default)]
pub struct Lane {
    /// Whether the key is down.
    pub is_lit: bool,
    /// The latest judgment of its notes. That of a key goes when a key goes down or up after it, the others stay.
    pub judged: Option<Judged>,
}

#[derive(Clone, Default)]
pub struct LaneState {
    now: Lane,
    /// What has begun since the last frame, even if it has ended by now.
    begun: Lane,
}

impl LaneState {
    pub fn press(&mut self) {
        self.now.is_lit = true;
        self.begun.is_lit = true;
        self.end_judgment_of_key();
    }

    pub fn release(&mut self) {
        self.now.is_lit = false;
        self.end_judgment_of_key();
    }

    pub fn judge(&mut self, judged: Judged) {
        self.now.judged = Some(judged);
        self.begun.judged = Some(judged);
    }

    fn end_judgment_of_key(&mut self) {
        self.now.judged.take_if(|judged| judged.offset.is_some());
    }

    /// To be called once per frame.
    pub fn next_frame(&mut self) -> Lane {
        let begun = std::mem::take(&mut self.begun);

        Lane {
            is_lit: self.now.is_lit || begun.is_lit,
            judged: self.now.judged.or(begun.judged),
        }
    }
}

#[cfg(test)]
mod tests {
    use ryg_player::Judgment;

    use super::*;

    fn judged(offset: Option<f64>) -> Judged {
        Judged {
            judgment: Judgment::Good,
            offset,
            time: 0.0,
        }
    }

    /// Whether the key and a judgment are seen in the next frame.
    fn seen(lane: &mut LaneState) -> (bool, bool) {
        let Lane { is_lit, judged } = lane.next_frame();

        (is_lit, judged.is_some())
    }

    #[test]
    fn judgment_of_a_key_is_seen_until_the_key_goes_up() {
        let mut lane = LaneState::default();
        lane.press();
        lane.judge(judged(Some(0.0)));
        assert_eq!([seen(&mut lane), seen(&mut lane)], [(true, true); 2]);

        lane.release();
        assert_eq!(seen(&mut lane), (false, false));

        // Without a note.
        lane.press();
        assert_eq!(seen(&mut lane), (true, false));
    }

    #[test]
    fn judgment_of_a_release_is_seen_until_the_next_press() {
        let mut lane = LaneState::default();
        lane.press();
        lane.release();
        lane.judge(judged(Some(0.0)));
        assert_eq!([seen(&mut lane), seen(&mut lane)], [(true, true), (false, true)]);

        lane.press();
        assert_eq!(seen(&mut lane), (true, false));
    }

    #[test]
    fn short_press_is_seen_for_a_frame() {
        let mut lane = LaneState::default();
        lane.press();
        lane.judge(judged(Some(0.0)));
        lane.release();
        assert_eq!([seen(&mut lane), seen(&mut lane)], [(true, true), (false, false)]);

        lane.press();
        lane.judge(judged(Some(0.0)));
        lane.release();
        lane.press();
        assert_eq!([seen(&mut lane), seen(&mut lane)], [(true, true), (true, false)]);
    }

    #[test]
    fn judgment_without_a_key_outlasts_the_key() {
        let mut lane = LaneState::default();
        lane.press();
        lane.judge(judged(None));
        lane.release();
        assert_eq!([seen(&mut lane), seen(&mut lane)], [(true, true), (false, true)]);
    }
}
