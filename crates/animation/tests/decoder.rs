use std::{io::Cursor, iter};

use glam::{UVec2, Vec2};
use image::{ImageFormat, Rgba, RgbaImage};
use ryg_animation::{Animation, Area, Change, Clip, ClipId, Cue, Decoder, ImageData, ImageFile, ImageId, Play, Repeat};

const SIZE: UVec2 = UVec2::new(2, 1);

/// A black and a nearly black pixel.
fn image_file(is_black_transparent: bool) -> ImageData {
    let mut file = Cursor::new(Vec::new());
    RgbaImage::from_fn(SIZE.x, SIZE.y, |x, _| Rgba([0, 0, x as u8, 255]))
        .write_to(&mut file, ImageFormat::Png)
        .unwrap();

    ImageData::Still(ImageFile {
        contents: file.into_inner().into(),
        is_black_transparent,
    })
}

/// Shows an image from each of the times on.
fn cues(images: &[(f64, usize)]) -> Vec<Cue> {
    let cue = |&(time, image)| Cue {
        time,
        play: Some(Play {
            clip: ClipId(image),
            repeat: Repeat::Loop,
        }),
    };

    images.iter().map(cue).collect()
}

fn decoder(images: Vec<ImageData>, channels: Vec<Vec<Cue>>, cutaway: Vec<Cue>) -> Decoder {
    let area = Area {
        origin: Vec2::ZERO,
        size: SIZE.as_vec2(),
    };

    let animation = Animation {
        stage: SIZE.as_vec2(),
        channels,
        cutaway,
        clips: (0..images.len()).map(|image| Clip::still(ImageId(image), SIZE, area)).collect(),
        images,
    };

    Decoder::new(animation.images.clone(), animation.appearances())
}

/// The images that are decoded and those that are dropped.
fn changes(decoder: &mut Decoder, time: f64) -> [Vec<usize>; 2] {
    let changes = iter::from_fn(|| decoder.next_change(time));
    let (shown, dropped): (Vec<_>, Vec<_>) = changes.partition(|(_, change)| matches!(change, Change::Show(_)));

    [shown, dropped].map(|images| images.into_iter().map(|(image, _)| image.0).collect())
}

#[test]
fn keeps_the_images_that_are_seen_now_or_soon() {
    let images = (0..4).map(|_| image_file(false)).collect();
    let channels = vec![cues(&[(0.0, 0), (10.0, 1), (20.0, 0)]), cues(&[(9.5, 2)])];
    let mut decoder = decoder(images, channels, cues(&[(f64::NEG_INFINITY, 3)]));

    assert_eq!(changes(&mut decoder, -5.0), [vec![3], vec![]]);
    assert_eq!(changes(&mut decoder, 5.0), [vec![0], vec![]]);
    assert_eq!(changes(&mut decoder, 9.0), [vec![2, 1], vec![]]);
    assert_eq!(changes(&mut decoder, 10.0), [vec![], vec![0]]);
    assert_eq!(changes(&mut decoder, 19.0), [vec![0], vec![]]);
}

#[test]
fn makes_black_transparent_where_it_should_be() {
    let mut decoder = decoder(
        vec![image_file(false), image_file(true)],
        vec![cues(&[(0.0, 0)]), cues(&[(0.0, 1)])],
        Vec::new(),
    );
    let mut alpha = || match decoder.next_change(0.0) {
        Some((_, Change::Show(image))) => image.pixels().map(|pixel| pixel.0[3]).collect::<Vec<_>>(),
        _ => panic!("an image is missing"),
    };

    assert_eq!([alpha(), alpha()], [[255, 255], [0, 255]]);
}

#[test]
fn goes_on_without_images_that_are_broken() {
    let broken = ImageData::Still(ImageFile {
        contents: b"BM".as_slice().into(),
        is_black_transparent: false,
    });
    let mut decoder = decoder(vec![broken, image_file(false)], vec![cues(&[(0.0, 0), (1.0, 1)])], Vec::new());

    assert_eq!(changes(&mut decoder, 0.0), [vec![1], vec![]]);
}
