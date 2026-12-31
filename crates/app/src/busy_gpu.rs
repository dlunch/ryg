//! macOS 27 lets the GPU of some M5 Macs rest between the frames of a game as light as this one, and then leaves out about
//! every sixth refresh of a display at 120Hz or more, <https://developer.apple.com/forums/thread/837513>. Work that goes on
//! without a pause keeps the GPU from resting.

use std::{
    convert::Infallible,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread,
};

use bevy::prelude::*;
use objc2::rc::autoreleasepool;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice, MTLPixelFormat,
    MTLTextureDescriptor,
};

use crate::Screen;

/// Of the texture that is copied. Small, as the GPU only has to stay awake; larger copies kept fewer refreshes.
const TEXTURE_SIZE: usize = 256;

/// Closing the channel ends the work.
#[derive(Resource)]
struct BusyGpu(#[expect(dead_code, reason = "held to keep the channel open")] Sender<Infallible>);

/// Keeps the GPU busy during a song.
pub fn add_to(app: &mut App) {
    app.add_systems(OnEnter(Screen::Playing), start)
        .add_systems(OnExit(Screen::Playing), |mut commands: Commands| commands.remove_resource::<BusyGpu>());
}

fn start(mut commands: Commands) -> Result {
    let (sender, stop) = mpsc::channel();
    thread::Builder::new().name("busy gpu".into()).spawn(move || copy_until(&stop))?;
    commands.insert_resource(BusyGpu(sender));

    Ok(())
}

fn copy_until(stop: &Receiver<Infallible>) {
    let device = MTLCreateSystemDefaultDevice().expect("the game is drawn with Metal");
    // SAFETY: the format can be copied, and the size is within the limits of every device.
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(MTLPixelFormat::RGBA8Unorm, TEXTURE_SIZE, TEXTURE_SIZE, false)
    };
    let texture = || {
        device
            .newTextureWithDescriptor(&descriptor)
            .expect("the device has memory for a small texture")
    };
    let (source, target) = (texture(), texture());
    let queue = device.newCommandQueue().expect("the device takes another command queue");

    while let Err(TryRecvError::Empty) = stop.try_recv() {
        // Metal leaves objects to the pool on every pass.
        autoreleasepool(|_| {
            let buffer = queue.commandBuffer().expect("the queue waits for a free command buffer");
            let copy = buffer.blitCommandEncoder().expect("a new command buffer takes an encoder");
            // SAFETY: both textures have the same format and size, nothing else uses them, and they outlive the command buffer,
            // which is waited for.
            unsafe { copy.copyFromTexture_toTexture(&source, &target) };
            copy.endEncoding();
            buffer.commit();
            buffer.waitUntilCompleted();
        });
    }
}
