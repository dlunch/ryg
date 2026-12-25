use std::iter;

use ryg_animation::{Video, VideoPlayer};

/// Three seconds with sound. The luma of each picture is 2 above that of the one before, from 16 on.
const MPEG1: &[u8] = include_bytes!("videos/mpeg1.mpg");
/// The first second of it, without sound.
const MPEG2: &[u8] = include_bytes!("videos/mpeg2.mpg");
/// The pictures of the first, without sound.
const BINK: &[u8] = include_bytes!("videos/bink.bik");
const FRAME_RATE: f64 = 25.0;

/// The number of the picture that the player shows in the middle of a frame, if it is a new one.
fn picture_in(player: &mut VideoPlayer, frame: usize) -> Option<usize> {
    let image = player.picture_at((frame as f64 + 0.5) / FRAME_RATE)?;
    let [red, green, blue, _] = image.get_pixel(0, 0).0;
    // The conversion from the colors of Bink is that rough.
    assert!(red.abs_diff(green) <= 2 && blue.abs_diff(green) <= 2);

    Some((f64::from(green) * 219.0 / 255.0 / 2.0).round() as usize)
}

fn open(file: &[u8]) -> VideoPlayer {
    VideoPlayer::new(&Video::open(file.into()).unwrap())
}

#[test]
fn shows_every_picture_in_its_frame() {
    for (file, count) in [(MPEG1, 75), (MPEG2, 25), (BINK, 75)] {
        let video = Video::open(file.into()).unwrap();
        assert_eq!((video.size().to_array(), video.duration()), ([16; 2], count as f64 / FRAME_RATE));

        let mut player = open(file);
        let shown: Vec<_> = (0..count).map(|frame| picture_in(&mut player, frame).unwrap()).collect();
        // Compression changes the colors a little.
        assert!(shown.iter().enumerate().all(|(frame, picture)| picture.abs_diff(frame) <= 1), "{shown:?}");
    }
}

#[test]
fn returns_each_picture_once() {
    let mut player = open(MPEG1);

    assert_eq!(player.picture_at(-1.0).map(|_| ()), Some(()));
    assert_eq!(
        [0, 0, 20, 20, 10].map(|frame| picture_in(&mut player, frame).is_some()),
        [false, false, true, false, false]
    );
    assert!(picture_in(&mut player, 1000).is_some_and(|picture| picture.abs_diff(74) <= 1));
    assert_eq!(picture_in(&mut player, 2000), None);
}

#[test]
fn catches_up_after_a_pause() {
    for frame in 26..74 {
        let mut player = open(MPEG1);
        picture_in(&mut player, 0);

        // Some pictures cannot be decoded without those that are passed over. The next frame has one again.
        assert!(
            picture_in(&mut player, frame).is_none_or(|picture| picture.abs_diff(frame) <= 1),
            "{frame}"
        );
        assert!(
            picture_in(&mut player, frame + 1).is_some_and(|picture| picture.abs_diff(frame + 1) <= 1),
            "{frame}"
        );
    }
}

#[test]
fn catches_up_with_a_bink_video_in_several_calls() {
    let mut player = open(BINK);
    picture_in(&mut player, 0);

    let shown: Vec<_> = iter::from_fn(|| picture_in(&mut player, 11)).collect();
    assert_eq!(shown, [4, 8, 11]);
}

#[test]
fn survives_broken_files() {
    assert!(Video::open([].into()).is_err());
    assert!(Video::open((*b"\0\0\x01\xBA no packets").into()).is_err());
    for file in [MPEG1, BINK] {
        for size in (0..file.len()).step_by(97) {
            if let Ok(video) = Video::open(file[..size].into()) {
                VideoPlayer::new(&video).picture_at(3.0);
            }
        }
    }
}
