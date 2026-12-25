mod clips;

use std::{io::Cursor, sync::Arc};

use clips::{Key, VALUES, clip, padded};
use glam::{Vec2, Vec4};
use image::{ExtendedColorType, ImageEncoder, codecs::bmp::BmpEncoder};
use ryg_animation::{Animation, Blend, Factor, Filter, ImageId};
use ryg_dmtr::{Error, loading_scene};
use ryg_vfs::Vfs;

/// A cue of each channel: the start in 1/60 s, the kind and the name of a clip.
fn timeline(cues: &[(i32, u32, &str)]) -> Vec<u8> {
    let mut file = b"VCQF\x00\x02\x00\x00".to_vec();
    for channel in 0..10 {
        let cue = cues.get(channel);
        file.extend([0; 4]);
        file.extend(u32::from(cue.is_some()).to_le_bytes());
        if let Some((start, kind, clip)) = cue {
            file.extend(start.to_le_bytes());
            file.extend(kind.to_le_bytes());
            file.extend(padded(clip));
        }
    }
    file
}

const CHANGE: Key = Key {
    is_change: true,
    center: [0.0; 2],
    window: [0.0; 4],
    color: [0.0; 4],
    ..VALUES
};

fn bmp(width: u32, height: u32) -> Vec<u8> {
    let mut file = Vec::new();
    let pixels = vec![0; (width * height * 3) as usize];
    BmpEncoder::new(&mut Cursor::new(&mut file))
        .write_image(&pixels, width, height, ExtendedColorType::Rgb8)
        .unwrap();
    file
}

/// The scene of a song with the given files in its directory `BGA`, for a pattern in the difficulty HD.
fn load(contents: &[(&str, &[u8])]) -> Result<Option<Animation>, Error> {
    let mut files = Vfs::default();
    for (name, content) in contents {
        files.insert(format!("Song\\Test\\BGA\\{name}").as_str().into(), Arc::<[u8]>::from(*content));
    }

    loading_scene(&files, &"Song\\Test\\SND\\test_org_hd_4key.pt".into())
}

const WHOLE: [i16; 4] = [-1; 4];

#[test]
fn reads_the_scene_of_the_difficulty() {
    let gray = Key {
        color: [51.0, 51.0, 51.0, 255.0],
        ..VALUES
    };
    let tinted = Key {
        frame: 10,
        color: [255.0, 0.0, 127.5, 255.0],
        blend: [9, 13],
        ..VALUES
    };
    let moving = Key {
        frame: 10,
        center: [2.0, 0.0],
        window: [f32::NAN, f32::INFINITY, 0.0, 0.0],
        cycle: 4,
        step: 0.5,
        degrees: 9.0,
        ..CHANGE
    };
    let end = Key { frame: 40, ..VALUES };
    let scene = clip(
        &[],
        &[
            (&[], &[gray]),
            (&[("밴드1.BMP", WHOLE, 1), ("square", [16, 0, 32, 8], 0)], &[tinted, moving, end]),
        ],
    );
    let animation = load(&[
        ("NM_Loading.vcq", b"of the other difficulty"),
        ("HD_Loading.VCQ", &timeline(&[(30, 2, "scene.xyz")])),
        ("Scene.vce", &scene),
        ("밴드1.bmp", &bmp(100, 50)),
        ("Square.bmp", &bmp(32, 32)),
    ])
    .unwrap()
    .unwrap();

    assert_eq!(animation.stage, Vec2::new(800.0, 600.0));
    assert!(animation.quads_at(0.4).is_empty());

    let quads = animation.quads_at(0.5);
    let [fill] = quads.as_slice() else { panic!("the pictures come later") };
    assert_eq!((fill.image, fill.blend), (None, Blend::REPLACE));
    assert_eq!(fill.color, Vec4::new(0.2, 0.2, 0.2, 1.0));

    // 20 frames after the start of the clip and 10 after the key.
    let quads = animation.quads_at(0.5 + 20.1 / 30.0);
    let [_, quad] = quads.as_slice() else { panic!("the pictures are there") };
    // Five steps back from the first of two.
    assert_eq!((quad.image, quad.filter), (Some(ImageId(1)), Filter::Nearest));
    assert_eq!(
        quad.blend,
        Blend {
            source: Factor::OneMinusSourceAlpha,
            screen: Factor::SourceAlpha
        }
    );
    assert_eq!(quad.color, Vec4::new(1.0, 0.0, 0.5, 1.0));
    let [top_left, _, bottom_right, _] = quad.corners;
    // The top left corner is on the right after a quarter turn.
    assert!(top_left.position.abs_diff_eq(Vec2::new(470.0, 250.0), 0.01), "{}", top_left.position);
    assert_eq!((top_left.uv, bottom_right.uv), (Vec2::new(0.5, 0.0), Vec2::new(1.0, 0.25)));

    // The first picture is smooth, and has a texel of 1/128 by 1/64 around it left out.
    let quads = animation.quads_at(0.5 + 18.1 / 30.0);
    assert_eq!((quads[1].image, quads[1].filter), (Some(ImageId(0)), Filter::Linear));
    assert_eq!(quads[1].corners[0].uv, Vec2::new(1.0 / 128.0, 1.0 / 64.0));

    let quads_at_frame = |frame| animation.quads_at(0.5 + (f64::from(frame) + 0.1) / 30.0).len();
    assert_eq!([40, 41, 59, 60].map(quads_at_frame), [2, 1, 1, 0]);
}

#[test]
fn leaves_out_what_is_broken() {
    let hidden = Key {
        frame: 20,
        is_visible: false,
        cycle: 6_750_320,
        blend: [u32::MAX; 2],
        ..VALUES
    };
    let scene = clip(
        &[],
        &[
            (&[], &[]),
            (&[("missing.png", WHOLE, 0)], &[VALUES]),
            (&[("broken.png", WHOLE, 0)], &[VALUES]),
            (&[("picture.bmp", WHOLE, 0)], &[VALUES, hidden]),
            (&[("picture.bmp", WHOLE, 0)], &[VALUES, CHANGE, hidden, Key { is_change: true, ..hidden }]),
        ],
    );
    let unknown = clip(&[], &[(&[], &[Key { blend: [11, 1], ..VALUES }])]);
    let animation = load(&[
        (
            "hd_loading.vcq",
            &timeline(&[(0, 3, "missing"), (0, 3, "cut"), (0, 3, "unknown"), (0, 3, "scene")]),
        ),
        ("scene.vce", &scene),
        ("cut.vce", &scene[..scene.len() - 1]),
        ("unknown.vce", &unknown),
        ("broken.png", b"neither a png file nor another"),
        ("picture.bmp", &bmp(4, 4)),
    ])
    .unwrap()
    .unwrap();

    assert_eq!(animation.quads_at(0.0).len(), 2);
    // The layer whose last key only marks its end is seen until then, and the hidden one is not.
    assert_eq!(animation.quads_at(20.5 / 30.0).len(), 1);
    assert_eq!(animation.quads_at(21.5 / 30.0).len(), 0);
    assert_eq!(animation.images.len(), 1);
}

#[test]
fn reports_unreadable_timelines() {
    let timeline = timeline(&[(0, 3, "scene")]);
    for length in 19..timeline.len() {
        assert!(matches!(load(&[("hd_loading.vcq", &timeline[..length])]), Err(Error::Truncated)));
    }
    let mut huge = timeline.clone();
    huge[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(load(&[("hd_loading.vcq", &huge)]).is_err());

    assert!(load(&[("nm_loading.vcq", &timeline)]).unwrap().is_none());
}
