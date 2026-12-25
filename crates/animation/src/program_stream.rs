//! MPEG program streams, which interleave a video with sound.

const START_CODE: [u8; 3] = [0, 0, 1];
const PACK: u8 = 0xBA;
/// Lowest of the ids that a packet with a length starts with.
const FIRST_PACKET: u8 = 0xBB;

/// The first video in `data`, which is either a program stream or a video alone.
pub fn video(data: &[u8]) -> Vec<u8> {
    if !(data.starts_with(&START_CODE) && data.get(START_CODE.len()) == Some(&PACK)) {
        return data.to_vec();
    }

    let mut video = Vec::new();
    let mut video_id = None;
    let mut rest = data;
    while let Some(start) = rest.windows(START_CODE.len()).position(|bytes| bytes == START_CODE) {
        rest = &rest[start + START_CODE.len()..];
        let Some((&[id, length @ ..], body)) = rest.split_first_chunk::<3>() else {
            break;
        };
        if id < FIRST_PACKET {
            continue;
        }
        let (packet, next) = body.split_at(body.len().min(u16::from_be_bytes(length).into()));
        if matches!(id, 0xE0..=0xEF) && *video_id.get_or_insert(id) == id {
            video.extend_from_slice(content(packet).unwrap_or_default());
        }
        rest = next;
    }

    video
}

/// What a packet has after its header, whose layout differs between MPEG-1 and MPEG-2.
fn content(packet: &[u8]) -> Option<&[u8]> {
    if packet.first()? >> 6 == 0b10 {
        let header_size = 3 + usize::from(*packet.get(2)?);
        return packet.get(header_size..);
    }

    let stuffing = packet.iter().take_while(|&&byte| byte == 0xFF).count();
    let mut rest = &packet[stuffing..];
    // Size of a buffer.
    if rest.first()? >> 6 == 0b01 {
        rest = rest.get(2..)?;
    }
    let time_stamps_size = match rest.first()? >> 4 {
        0b0010 => 5,
        0b0011 => 10,
        _ => 1,
    };

    rest.get(time_stamps_size..)
}
