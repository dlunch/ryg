//! Decodes the images of an animation while it plays, apart from everything that has to be on time: on a thread, or in a worker of the browser.

#[cfg(not(target_arch = "wasm32"))]
#[path = "thread.rs"]
mod worker;
#[cfg(target_arch = "wasm32")]
#[path = "web_worker.rs"]
mod worker;

use std::sync::mpsc::{self, Receiver};

use bevy::platform::cell::SyncCell;
use ryg_animation::{Animation, Change, ImageId};

use self::worker::Worker;

/// Its worker ends when this is dropped.
pub struct ImageSource {
    worker: Worker,
    changes: SyncCell<Receiver<(ImageId, Change)>>,
}

impl ImageSource {
    pub fn new(animation: &Animation) -> Self {
        let (sender, changes) = mpsc::channel();

        Self {
            worker: Worker::start(animation, sender),
            changes: SyncCell::new(changes),
        }
    }

    /// Takes long, but has all images for `time` from the first frame on.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn prepared(animation: &Animation, time: f64) -> Self {
        let (sender, changes) = mpsc::channel();

        Self {
            worker: Worker::start_prepared(animation, sender, time),
            changes: SyncCell::new(changes),
        }
    }

    /// What has changed since the last call. Has to be called in each frame, with the time in the animation.
    pub fn changes(&mut self, time: f64) -> Vec<(ImageId, Change)> {
        self.worker.go_on(time);

        self.changes.get().try_iter().collect()
    }
}
