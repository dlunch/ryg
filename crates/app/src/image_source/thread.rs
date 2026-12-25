use std::{
    iter,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use ryg_animation::{Animation, Change, Decoder, ImageId};

pub struct Worker {
    times: Sender<f64>,
}

impl Worker {
    pub fn start(animation: &Animation, changes: Sender<(ImageId, Change)>) -> Self {
        Self::with(decoder(animation), changes)
    }

    /// Sends the changes until `time` before it returns.
    pub fn start_prepared(animation: &Animation, changes: Sender<(ImageId, Change)>, time: f64) -> Self {
        let mut decoder = decoder(animation);
        for change in iter::from_fn(|| decoder.next_change(time)) {
            changes.send(change).expect("the receiver is still here");
        }

        Self::with(decoder, changes)
    }

    fn with(decoder: Decoder, changes: Sender<(ImageId, Change)>) -> Self {
        let (times, new_times) = mpsc::channel();
        thread::spawn(move || decode(decoder, &new_times, &changes));

        Self { times }
    }

    /// Has the images decoded that are needed from `time` on.
    pub fn go_on(&self, time: f64) {
        // Without the thread, which only a panic ends early, the images stay as they are.
        let _ = self.times.send(time);
    }
}

fn decoder(animation: &Animation) -> Decoder {
    Decoder::new(animation.images.clone(), animation.appearances())
}

/// Returns when one of the other ends is gone.
fn decode(mut decoder: Decoder, times: &Receiver<f64>, changes: &Sender<(ImageId, Change)>) {
    while let Ok(mut time) = times.recv() {
        loop {
            time = times.try_iter().last().unwrap_or(time);
            let Some(change) = decoder.next_change(time) else { break };
            if changes.send(change).is_err() {
                return;
            }
        }
    }
}
