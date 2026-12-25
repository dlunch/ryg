use std::{collections::BTreeMap, io::Cursor, sync::Arc};

use glam::UVec2;
use image::ImageReader;
use ryg_vfs::{FilePath, ReadError, Vfs};
use tracing::warn;

use crate::{ImageFile, ImageId};

/// Largest side of an image in pixels. Textures may be this large wherever wgpu runs on a desktop, and in every browser with WebGL 2.
pub const MAX_IMAGE_SIZE: u32 = if cfg!(target_arch = "wasm32") { 2048 } else { 8192 };

/// Collects the images of an animation, each of them once.
#[derive(Default)]
pub struct Images {
    pub files: Vec<ImageFile>,
    /// In pixels, of each of `files`.
    pub sizes: Vec<UVec2>,
    /// By path and transparency. `None` for those that cannot be used.
    ids: BTreeMap<(FilePath, bool), Option<ImageId>>,
}

impl Images {
    /// The image in the file at `path`, or `None` if it cannot be used.
    pub fn add(&mut self, files: &Vfs, path: &FilePath, is_black_transparent: bool) -> Option<ImageId> {
        let key = (path.clone(), is_black_transparent);
        if let Some(id) = self.ids.get(&key) {
            return *id;
        }

        let image = read(files, path).inspect_err(|error| warn!("{path} is left out: {error}")).ok();
        let id = image.map(|(contents, size)| {
            self.files.push(ImageFile {
                contents,
                is_black_transparent,
            });
            self.sizes.push(size);
            ImageId(self.files.len() - 1)
        });
        self.ids.insert(key, id);

        id
    }
}

/// The contents of an image file and its size in pixels.
fn read(files: &Vfs, path: &FilePath) -> Result<(Arc<[u8]>, UVec2), ReadError> {
    let contents = files.read(path)?;
    let reader = ImageReader::new(Cursor::new(&contents)).with_guessed_format()?;
    let size = UVec2::from(reader.into_dimensions()?);
    if size.min_element() == 0 || size.max_element() > MAX_IMAGE_SIZE {
        return Err(format!("a picture of {} by {} pixels cannot be shown", size.x, size.y).into());
    }

    Ok((contents, size))
}
