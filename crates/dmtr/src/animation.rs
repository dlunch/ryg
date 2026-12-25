//! Gathers an animation from the files in the directory of its timeline.

use std::{collections::HashMap, io::Cursor, sync::Arc};

use glam::{UVec2, Vec2};
use image::ImageReader;
use ryg_animation::{Animation, Clip, ClipId, ImageId};
use tracing::warn;

use crate::{Error, clip, directory, pak::Pak, timeline};

const STAGE: Vec2 = Vec2::new(800.0, 600.0);

/// Reads the timeline `lowercase_path`, if there is one. Whatever is wrong with its clips and pictures leaves only those out.
pub fn load(pak: &Pak, lowercase_path: &[u8]) -> Result<Option<Animation>, Error> {
    let Some(entry) = pak.entry(lowercase_path) else {
        return Ok(None);
    };
    let mut files = Files {
        pak,
        directory: directory(lowercase_path),
        clips: Vec::new(),
        clip_ids: HashMap::new(),
        images: Vec::new(),
        image_ids: HashMap::new(),
    };
    let channels = timeline::parse(&entry.read()?, |name| files.find_clip(name))?;

    Ok(Some(Animation {
        stage: STAGE,
        channels,
        clips: files.clips,
        images: files.images,
    }))
}

struct Files<'a> {
    pak: &'a Pak,
    directory: &'a [u8],
    clips: Vec<Clip>,
    /// By lower-case path, like the images. `None` for those that cannot be used.
    clip_ids: HashMap<Vec<u8>, Option<ClipId>>,
    images: Vec<Arc<[u8]>>,
    image_ids: HashMap<Vec<u8>, Option<(ImageId, UVec2)>>,
}

impl Files<'_> {
    fn find_clip(&mut self, name: &[u8]) -> Option<ClipId> {
        let stem = name.rsplitn(2, |byte| *byte == b'.').last().unwrap_or_default();
        let path = self.path(&[stem, b".vce"].concat());
        if let Some(id) = self.clip_ids.get(&path) {
            return *id;
        }

        let clip = self.read(&path).and_then(|file| clip::parse(&file, |name| self.find_image(name)));
        let id = left_out_if_broken(&path, clip).map(|clip| {
            self.clips.push(clip);
            ClipId(self.clips.len() - 1)
        });
        self.clip_ids.insert(path, id);

        id
    }

    fn find_image(&mut self, name: &[u8]) -> Option<(ImageId, UVec2)> {
        let extension: &[u8] = if name.contains(&b'.') { b"" } else { b".bmp" };
        let path = self.path(&[name, extension].concat());
        if let Some(id) = self.image_ids.get(&path) {
            return *id;
        }

        let image = self.read(&path).and_then(|file| {
            let reader = ImageReader::new(Cursor::new(&file)).with_guessed_format()?;
            let size = UVec2::from(reader.into_dimensions()?);
            Ok((file, size))
        });
        let id = left_out_if_broken(&path, image).map(|(file, size)| {
            self.images.push(file.into());
            (ImageId(self.images.len() - 1), size)
        });
        self.image_ids.insert(path, id);

        id
    }

    fn path(&self, name: &[u8]) -> Vec<u8> {
        [self.directory, name].concat().to_ascii_lowercase()
    }

    fn read(&self, path: &[u8]) -> Result<Vec<u8>, Error> {
        let entry = self
            .pak
            .entry(path)
            .ok_or_else(|| Error::MissingFile(String::from_utf8_lossy(path).into_owned()))?;

        entry.read()
    }
}

fn left_out_if_broken<T>(path: &[u8], result: Result<T, Error>) -> Option<T> {
    result
        .inspect_err(|error| warn!("{} is left out: {error}", String::from_utf8_lossy(path)))
        .ok()
}
