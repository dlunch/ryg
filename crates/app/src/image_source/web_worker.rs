//! The worker is the same program once more, with a memory of its own. It gets the files with the images first. Then the page sends one time after
//! the other, each when the worker has answered the last one: with a change, or with null when there is none for now.

use std::{
    iter, ptr,
    sync::{Arc, Mutex, mpsc::Sender},
};

use bevy::log::warn;
use image::RgbaImage;
use js_sys::{Array, Float64Array, Uint8Array};
use ryg_animation::{Animation, Appearance, Change, Decoder, ImageData, ImageFile, ImageId, Video};
use wasm_bindgen::prelude::*;
use web_sys::{DedicatedWorkerGlobalScope, ErrorEvent, Event, MessageEvent, WorkerOptions, WorkerType};

#[wasm_bindgen]
extern "C" {
    /// Address of the script that has started this program.
    #[wasm_bindgen(thread_local_v2, js_namespace = ["import", "meta"], js_name = url)]
    static SCRIPT: JsValue;
}

pub struct Worker {
    /// `None` if it cannot be started.
    worker: Option<web_sys::Worker>,
    request: Arc<Mutex<Request>>,
}

struct Request {
    time: f64,
    is_answered: bool,
}

impl Worker {
    pub fn start(animation: &Animation, changes: Sender<(ImageId, Change)>) -> Self {
        // The worker sends an answer when it is ready.
        let request = Arc::new(Mutex::new(Request {
            time: 0.0,
            is_answered: false,
        }));
        let worker = start_worker(animation, changes, request.clone())
            .inspect_err(|error| warn!("the animation is left out: {error:?}"))
            .ok();

        Self { worker, request }
    }

    /// Has the images decoded that are needed from `time` on.
    pub fn go_on(&self, time: f64) {
        let Some(worker) = &self.worker else { return };
        let mut request = self.request.lock().expect("nothing panics with it");
        request.time = time;
        if request.is_answered {
            request.is_answered = false;
            send_time(worker, time);
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(worker) = &self.worker {
            stop(worker);
        }
    }
}

fn stop(worker: &web_sys::Worker) {
    // What it has sent may still be on its way.
    worker.set_onmessage(None);
    worker.set_onerror(None);
    worker.terminate();
}

fn start_worker(animation: &Animation, changes: Sender<(ImageId, Change)>, request: Arc<Mutex<Request>>) -> Result<web_sys::Worker, JsValue> {
    let options = WorkerOptions::new();
    options.set_type(WorkerType::Module);
    let worker = web_sys::Worker::new_with_options(&wasm_bindgen::link_to!(module = "/src/image_source/worker.js"), &options)?;

    let fail = {
        let (worker, changes) = (worker.clone(), changes.clone());
        let image_count = animation.images.len();
        move |event: Event| {
            // The page takes other errors for its own.
            event.prevent_default();
            stop(&worker);
            let message = event.dyn_ref::<ErrorEvent>().map(ErrorEvent::message);
            warn!("the animation is left out from now on: {}", message.unwrap_or_default());
            for id in 0..image_count {
                let _ = changes.send((ImageId(id), Change::Drop));
            }
        }
    };
    let take_answer = {
        let worker = worker.clone();
        move |event: MessageEvent| {
            let mut request = request.lock().expect("nothing panics with it");
            match event.data().dyn_ref::<Array>() {
                Some(change) => {
                    let _ = changes.send(read_change(change));
                    send_time(&worker, request.time);
                }
                None => request.is_answered = true,
            }
        }
    };
    worker.set_onerror(Some(Closure::<dyn Fn(Event)>::new(fail).into_js_value().unchecked_ref()));
    worker.set_onmessage(Some(Closure::<dyn Fn(MessageEvent)>::new(take_answer).into_js_value().unchecked_ref()));

    let (videos, images) = write_images(&animation.images);
    let files = images.iter().map(|image| image.unchecked_into::<Array>().get(0)).chain(videos.iter());
    let buffers: Array = files.filter_map(|file| Some(file.dyn_ref::<Uint8Array>()?.buffer())).collect();
    let numbers = animation.appearances().into_iter().flat_map(|appearance| {
        let Appearance { image, time } = appearance;
        [image.0 as f64, time.start, time.end]
    });
    let appearances = Float64Array::from(numbers.collect::<Vec<_>>().as_slice());
    let message = Array::of5(&SCRIPT.with(JsValue::clone), &wasm_bindgen::module(), &videos, &images, &appearances);
    worker.post_message_with_transfer(&message, &buffers).inspect_err(|_| stop(&worker))?;

    Ok(worker)
}

fn send_time(worker: &web_sys::Worker, time: f64) {
    worker.post_message(&time.into()).expect("numbers can be sent");
}

/// The contents of each video, and a pair for each image: a still has its contents and whether black is transparent, a video its index and start.
fn write_images(images: &[ImageData]) -> (Array, Array) {
    let mut videos: Vec<&[u8]> = Vec::new();
    let images = images.iter().map(|image| match image {
        ImageData::Still(file) => Array::of2(&Uint8Array::from(&*file.contents), &file.is_black_transparent.into()),
        ImageData::Video { video, start } => {
            let contents = video.contents();
            let index = videos.iter().position(|video| ptr::eq(*video, contents)).unwrap_or_else(|| {
                videos.push(contents);
                videos.len() - 1
            });
            Array::of2(&(index as u32).into(), &(*start).into())
        }
    });
    let images = images.collect();

    (videos.into_iter().map(Uint8Array::from).collect(), images)
}

fn read_images(videos: &Array, images: &Array) -> Vec<ImageData> {
    let videos: Vec<_> = videos
        .iter()
        .map(|file| Video::open(read_file(&file)).expect("it has been opened before"))
        .collect();
    let read = |image: JsValue| {
        let image: Array = image.unchecked_into();
        let (source, detail) = (image.get(0), image.get(1));
        match source.as_f64() {
            Some(index) => ImageData::Video {
                video: videos[index as usize].clone(),
                start: detail.as_f64().expect("this is the start"),
            },
            None => ImageData::Still(ImageFile {
                contents: read_file(&source),
                is_black_transparent: detail.is_truthy(),
            }),
        }
    };

    images.iter().map(read).collect()
}

fn read_file(file: &JsValue) -> Arc<[u8]> {
    let file: &Uint8Array = file.unchecked_ref();
    let mut contents: Arc<[u8]> = iter::repeat_n(0, file.length() as usize).collect();
    file.copy_to(Arc::get_mut(&mut contents).expect("nobody else has it yet"));

    contents
}

/// The index of the image, and its size and pixels if there is something new to show.
fn write_change((id, change): (ImageId, Change)) -> Array {
    let id = JsValue::from(id.0 as u32);
    match change {
        Change::Show(image) => {
            let (width, height) = image.dimensions();
            Array::of4(&id, &width.into(), &height.into(), &Uint8Array::from(image.as_raw().as_slice()))
        }
        Change::Drop => Array::of1(&id),
    }
}

fn read_change(change: &Array) -> (ImageId, Change) {
    let number = |index| change.get(index).as_f64().expect("this is a number") as u32;
    let id = ImageId(number(0) as usize);
    let Some(pixels) = change.get(3).dyn_ref::<Uint8Array>().map(Uint8Array::to_vec) else {
        return (id, Change::Drop);
    };

    let image = RgbaImage::from_raw(number(1), number(2), pixels).expect("the pixels are of an image of this size");
    (id, Change::Show(image))
}

/// What the program does in the worker.
#[wasm_bindgen(js_name = decodeImages)]
pub fn decode_images(videos: &Array, images: &Array, appearances: &Float64Array) {
    crate::init_logging();
    let numbers = appearances.to_vec();
    let appearances = numbers.as_chunks().0.iter().map(|&[image, start, end]| Appearance {
        image: ImageId(image as usize),
        time: start..end,
    });
    let mut decoder = Decoder::new(read_images(videos, images), appearances.collect());

    let page: DedicatedWorkerGlobalScope = js_sys::global().unchecked_into();
    let answer = {
        let page = page.clone();
        move |event: MessageEvent| {
            let time = event.data().as_f64().expect("the page sends times");
            let Some(change) = decoder.next_change(time) else {
                return page.post_message(&JsValue::NULL);
            };
            let change = write_change(change);
            let pixels = change.get(3).dyn_ref::<Uint8Array>().map(Uint8Array::buffer);
            page.post_message_with_transfer(&change, &pixels.into_iter().collect::<Array>())
        }
    };
    page.set_onmessage(Some(
        Closure::<dyn FnMut(MessageEvent) -> Result<(), JsValue>>::new(answer)
            .into_js_value()
            .unchecked_ref(),
    ));
    page.post_message(&JsValue::NULL).expect("null can be sent");
}
