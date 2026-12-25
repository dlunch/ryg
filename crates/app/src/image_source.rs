//! Decodes the images of an animation while it plays: on a thread of its own, or in the frames where there is only one thread.

use ryg_animation::{Change, Decoder, ImageId};

#[cfg(not(target_arch = "wasm32"))]
pub use self::threaded::ImageSource;

#[cfg(not(target_arch = "wasm32"))]
mod threaded {
    use std::{
        iter,
        sync::mpsc::{self, Receiver, Sender},
        thread,
    };

    use bevy::platform::cell::SyncCell;

    use super::*;

    pub struct ImageSource {
        times: Sender<f64>,
        changes: SyncCell<Receiver<(ImageId, Change)>>,
    }

    impl ImageSource {
        pub fn new(decoder: Decoder) -> Self {
            Self::with(decoder, Vec::new())
        }

        /// Takes long, but has all images for `time` from the first frame on.
        pub fn prepared(mut decoder: Decoder, time: f64) -> Self {
            let changes = iter::from_fn(|| decoder.next_change(time)).collect();

            Self::with(decoder, changes)
        }

        /// The thread ends when this is dropped.
        fn with(mut decoder: Decoder, first_changes: Vec<(ImageId, Change)>) -> Self {
            let (times, new_times) = mpsc::channel();
            let (new_changes, changes) = mpsc::channel();
            for change in first_changes {
                new_changes.send(change).expect("the receiver is still here");
            }
            thread::spawn(move || {
                while let Ok(mut time) = new_times.recv() {
                    loop {
                        time = new_times.try_iter().last().unwrap_or(time);
                        let Some(change) = decoder.next_change(time) else { break };
                        if new_changes.send(change).is_err() {
                            return;
                        }
                    }
                }
            });

            Self {
                times,
                changes: SyncCell::new(changes),
            }
        }

        /// What has changed since the last call. Has to be called in each frame, with the time in the animation.
        pub fn changes(&mut self, time: f64) -> Vec<(ImageId, Change)> {
            // Without the thread, which only a panic ends early, the images stay as they are.
            let _ = self.times.send(time);

            self.changes.get().try_iter().collect()
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub struct ImageSource(Decoder);

#[cfg(target_arch = "wasm32")]
impl ImageSource {
    pub fn new(decoder: Decoder) -> Self {
        Self(decoder)
    }

    /// Like that with a thread, but decodes no more than one image, for the frame to be short.
    pub fn changes(&mut self, time: f64) -> Vec<(ImageId, Change)> {
        let mut changes = Vec::new();
        while let Some(change) = self.0.next_change(time) {
            let is_decoded = matches!(change.1, Change::Show(_));
            changes.push(change);
            if is_decoded {
                break;
            }
        }

        changes
    }
}
