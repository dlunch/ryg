//! The backgrounds that are movies.

use ryg_animation::{Animation, ClipId, Cue, Images, Play, Repeat};
use ryg_vfs::{FilePath, Vfs};

use crate::{Error, STAGE, clip};

/// Reads the clip at `path` and the movie of the same name, which starts at the time `start`. The clip shows it over and over while the movie runs
/// on. `None` if the movie cannot be used.
pub fn load(files: &Vfs, path: &FilePath, start: f64) -> Result<Option<Animation>, Error> {
    let mut images = Images::default();
    let Some(movie) = images.add_video(files, &path.with_extension("bik"), start) else {
        return Ok(None);
    };
    let clip = clip::load(files, path, &mut images, Some(movie))?;

    Ok(Some(Animation {
        stage: STAGE,
        channels: vec![vec![Cue {
            time: start,
            play: Some(Play {
                clip: ClipId(0),
                repeat: Repeat::Loop,
            }),
        }]],
        cutaway: Vec::new(),
        clips: vec![clip],
        images: images.images,
    }))
}
