//! macOS creates the surface of a window on the main thread only. bevy knows that and hands the system that does it to the
//! `MainThreadExecutor` of its render world. This runs that executor on the main thread, inside the event loop of the window.

use std::{
    convert::Infallible,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, Waker},
};

use bevy::ecs::schedule::MainThreadExecutor;
use winit::event_loop::EventLoopProxy;

use crate::window::Wake;

struct EventLoopWaker(EventLoopProxy<Wake>);

impl std::task::Wake for EventLoopWaker {
    fn wake(self: Arc<Self>) {
        // Fails when the event loop has ended, and nobody waits for the tasks anymore.
        let _ = self.0.send_event(Wake::Tasks);
    }
}

pub struct MainThreadTasks {
    executor: MainThreadExecutor,
    /// Runs the tasks of `executor`, and is pending while there are none.
    service: Pin<Box<dyn Future<Output = Infallible>>>,
    waker: Waker,
}

impl MainThreadTasks {
    /// To be called on the main thread.
    pub fn new(proxy: EventLoopProxy<Wake>) -> Self {
        let executor = MainThreadExecutor::new();
        let served = executor.0.clone();
        let mut tasks = Self {
            executor,
            service: Box::pin(async move {
                let ticker = served.ticker().expect("the executor was created on this thread");
                loop {
                    ticker.tick().await;
                }
            }),
            waker: Arc::new(EventLoopWaker(proxy)).into(),
        };
        // Has the event loop woken by the first task.
        tasks.run();

        tasks
    }

    pub fn executor(&self) -> MainThreadExecutor {
        self.executor.clone()
    }

    pub fn run(&mut self) {
        let Poll::Pending = self.service.as_mut().poll(&mut Context::from_waker(&self.waker));
    }
}
