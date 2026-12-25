//! Writes clips.

use std::iter;

use encoding_rs::EUC_KR;

pub fn padded(name: &str) -> [u8; 128] {
    // What follows the end of the name is garbage in many files.
    let mut field = [b'x'; 128];
    let (name, ..) = EUC_KR.encode(name);
    field[..name.len()].copy_from_slice(&name);
    field[name.len()] = 0;
    field
}

/// Name, part and whether it is smooth.
pub type Picture<'a> = (&'a str, [i16; 4], u32);

/// Values that are drawn as they are: a quad of 100 by 100 in the middle, the whole picture, opaque.
#[derive(Clone, Copy)]
pub struct Key {
    pub frame: u32,
    pub is_change: bool,
    pub is_visible: bool,
    pub center: [f32; 2],
    pub window: [f32; 4],
    pub picture: f32,
    pub cycle: u32,
    pub step: f32,
    pub degrees: f32,
    pub color: [f32; 4],
    pub blend: [u32; 2],
}

pub const VALUES: Key = Key {
    frame: 0,
    is_change: false,
    is_visible: true,
    center: [400.0, 300.0],
    window: [0.0, 0.0, 1.0, 1.0],
    picture: 0.0,
    cycle: 0,
    step: 0.0,
    degrees: 0.0,
    color: [255.0; 4],
    blend: [5, 6],
};

impl Key {
    fn write(&self) -> Vec<u8> {
        let size = if self.is_change { 0.0 } else { 50.0 };
        let numbers = |numbers: &[f32]| numbers.iter().flat_map(|number| number.to_le_bytes()).collect::<Vec<_>>();
        [
            &self.frame.to_le_bytes()[..],
            &u16::from(self.is_change).to_le_bytes(),
            &u16::from(self.is_visible).to_le_bytes(),
            &numbers(&self.center),
            &numbers(&self.window),
            &numbers(&[f32::NAN; 4]),
            &numbers(&[-size, size, size, -size, -size, -size, size, size]),
            &numbers(&[self.picture]),
            &self.cycle.to_le_bytes(),
            &numbers(&[self.step, self.degrees]),
            &numbers(&self.color),
            &self.blend[0].to_le_bytes(),
            &self.blend[1].to_le_bytes(),
            &[0; 4],
        ]
        .concat()
    }
}

/// A clip of 60 frames, at 30 per second. The layers have names only if there are any.
pub fn clip(names: &[&str], layers: &[(&[Picture], &[Key])]) -> Vec<u8> {
    let words = |words: &[u32]| words.iter().flat_map(|word| word.to_le_bytes()).collect::<Vec<_>>();
    let kind = if names.is_empty() { 0 } else { 2 };
    let mut body = words(&[kind, 30, 60, layers.len() as u32, 0, 0, 0]);
    for (index, (pictures, keys)) in layers.iter().enumerate() {
        if let Some(name) = names.get(index) {
            body.extend(&padded(name)[..64]);
            body.extend([0; 28]);
        }
        body.extend(words(&[pictures.len() as u32]));
        for (name, part, is_smooth) in *pictures {
            body.extend(padded(name));
            body.extend(part.iter().flat_map(|side| side.to_le_bytes()));
            body.extend(words(&[*is_smooth]));
        }
        body.extend(words(&[keys.len() as u32]));
        body.extend(keys.iter().flat_map(Key::write));
    }

    let mask = (0..=255u8).cycle().skip(237).map(|index| {
        let entry = (0..8).fold(
            u32::from(index),
            |entry, _| if entry & 1 != 0 { entry >> 1 ^ 0xEDB8_8320 } else { entry >> 1 },
        );
        entry as u8
    });
    [
        b"VCMF\x01\x02\x00\x00".to_vec(),
        iter::zip(body, mask).map(|(byte, mask)| byte ^ mask).collect(),
    ]
    .concat()
}
