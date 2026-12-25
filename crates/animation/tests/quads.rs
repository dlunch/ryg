use std::iter;

use glam::{Vec2, Vec4};
use ryg_animation::{
    Animation, Area, Blend, Clip, ClipId, Content, Cue, Cycle, Factor, Filter, Frame, ImageData, ImageFile, ImageId, Key, Layer, Look, Picture, Play,
    Pose, Repeat, Sequence,
};

const FRAME_RATE: u32 = 10;

/// Pictures whose images are numbered from 0, shown from the start of the clip.
fn layer(picture_count: usize, sequence: Sequence) -> Layer {
    let picture = |image| Picture {
        image: ImageId(image),
        part: Area::WHOLE,
        margin: Vec2::ZERO,
        filter: Filter::Linear,
    };

    Layer {
        content: Content::Pictures((0..picture_count).map(|image| Some(picture(image))).collect()),
        keys: vec![Key {
            start: Frame(0),
            look: Some(Look {
                pose: Pose::default(),
                change: Pose::default(),
                sequence,
                blend: Blend::REPLACE,
            }),
        }],
        end: None,
    }
}

fn clip(frame_count: u32, layers: Vec<Layer>) -> Clip {
    Clip {
        frame_rate: FRAME_RATE,
        frame_count,
        layers,
    }
}

fn animation(channels: Vec<Vec<Cue>>, clips: Vec<Clip>) -> Animation {
    // Only their number matters here.
    let image = || {
        ImageData::Still(ImageFile {
            contents: [].into(),
            is_black_transparent: false,
        })
    };

    Animation {
        stage: Vec2::new(800.0, 600.0),
        channels,
        cutaway: Vec::new(),
        clips,
        images: iter::repeat_with(image).take(4).collect(),
    }
}

fn play(time: f64, clip: usize, repeat: Repeat) -> Cue {
    Cue {
        time,
        play: Some(Play { clip: ClipId(clip), repeat }),
    }
}

/// The image of each quad in the middle of a frame.
fn images(animation: &Animation, frame: u32) -> Vec<Option<usize>> {
    let quads = animation.quads_at((f64::from(frame) + 0.5) / f64::from(FRAME_RATE));
    quads.iter().map(|quad| quad.image.map(|image| image.0)).collect()
}

const STILL: Sequence = Sequence {
    first: 0.0,
    step: 0.0,
    cycle: Cycle::Vanish,
};

#[test]
fn channels_show_the_clip_of_their_latest_cue() {
    let numbered = |image: usize| {
        let sequence = Sequence {
            first: image as f32,
            ..STILL
        };
        clip(3, vec![layer(4, sequence)])
    };
    let empty = clip(0, vec![layer(1, STILL)]);
    let animation = animation(
        vec![
            vec![play(0.0, 0, Repeat::Loop), play(0.5, 1, Repeat::Once), play(1.0, 4, Repeat::Loop)],
            vec![play(0.2, 2, Repeat::Loop), Cue { time: 0.7, play: None }],
            vec![play(0.0, 3, Repeat::Once)],
        ],
        vec![numbered(0), numbered(1), numbered(2), numbered(3), empty],
    );

    let shown: Vec<Vec<_>> = (0..11).map(|frame| images(&animation, frame).into_iter().flatten().collect()).collect();
    assert_eq!(
        shown,
        [&[0, 3][..], &[0, 3], &[0, 2, 3], &[0, 2], &[0, 2], &[1, 2], &[1, 2], &[1], &[], &[], &[]]
    );
    assert!(animation.quads_at(-1.0).is_empty());
}

#[test]
fn pictures_follow_each_other() {
    let shown = |step, cycle| {
        let sequence = Sequence { first: 1.0, step, cycle };
        let animation = animation(vec![vec![play(0.0, 0, Repeat::Once)]], vec![clip(8, vec![layer(3, sequence)])]);
        (0..8)
            .map(|frame| images(&animation, frame).first().copied().flatten())
            .collect::<Vec<_>>()
    };

    let indices = |indices: [usize; 8]| indices.map(Some);
    assert_eq!(shown(0.5, Cycle::Vanish), [Some(1), Some(1), Some(2), Some(2), None, None, None, None]);
    assert_eq!(shown(-0.5, Cycle::Vanish), indices([1, 0, 0, 0, 0, 0, 0, 0]));
    assert_eq!(shown(0.5, Cycle::Hold), indices([1, 1, 2, 2, 2, 2, 2, 2]));
    assert_eq!(shown(1.0, Cycle::Loop), indices([1, 2, 0, 1, 2, 0, 1, 2]));
    assert_eq!(shown(-1.0, Cycle::Loop), indices([1, 0, 2, 1, 0, 2, 1, 0]));
    assert_eq!(shown(1.0, Cycle::PingPong), indices([1, 2, 1, 0, 1, 2, 1, 0]));
    // Seven times this is less than 1.
    assert_eq!(shown(0.142_857, Cycle::Hold), indices([1, 1, 1, 1, 1, 1, 1, 2]));
}

#[test]
fn keys_change_the_pose_until_the_next_one() {
    let look = |x, change, alpha, fade| {
        Some(Look {
            pose: Pose {
                center: Vec2::new(x, 0.0),
                color: Vec4::new(1.0, 1.0, 1.0, alpha),
                ..Pose::default()
            },
            change: Pose {
                center: Vec2::new(change, 0.0),
                color: Vec4::new(0.0, 0.0, 0.0, fade),
                ..Pose::default()
            },
            sequence: STILL,
            blend: Blend {
                source: Factor::SourceAlpha,
                screen: Factor::OneMinusSourceAlpha,
            },
        })
    };
    let mut layer = layer(1, STILL);
    layer.keys = iter::zip(
        [1, 4, 4, 6, 8],
        [
            look(0.0, 10.0, 0.0, 0.5),
            look(-1.0, 0.0, 0.0, 0.0),
            look(100.0, -1.0, 1.0, 0.0),
            None,
            look(50.0, 0.0, 1.0, 0.0),
        ],
    )
    .map(|(start, look)| Key { start: Frame(start), look })
    .collect();
    layer.end = Some(Frame(8));
    let animation = animation(vec![vec![play(0.0, 0, Repeat::Loop)]], vec![clip(10, vec![layer])]);

    let shown: Vec<_> = (0..11)
        .map(|frame| {
            let quads = animation.quads_at((f64::from(frame) + 0.5) / f64::from(FRAME_RATE));
            quads.first().map(|quad| (quad.corners[0].position.x, quad.color.w))
        })
        .collect();
    let expected = [
        None,
        Some((0.0, 0.0)),
        Some((10.0, 0.5)),
        Some((20.0, 1.0)),
        Some((100.0, 1.0)),
        Some((99.0, 1.0)),
        None,
        None,
        Some((50.0, 1.0)),
        None,
        None,
    ];
    assert_eq!(shown, expected);
}
