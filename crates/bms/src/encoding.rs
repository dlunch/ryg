use std::borrow::Cow;

use encoding_rs::{EUC_KR, Encoding, SHIFT_JIS};

/// Decodes a BMS file, which does not declare its encoding.
pub fn decode(data: &[u8]) -> Cow<'_, str> {
    if let Some((encoding, _)) = Encoding::for_bom(data) {
        return encoding.decode_with_bom_removal(data).0;
    }
    if let Ok(text) = str::from_utf8(data) {
        return Cow::Borrowed(text);
    }

    // Hangul and hanja of KS X 1001 only use bytes from 0xa1 up, while Japanese text in Shift_JIS almost always has a lead
    // byte below that. The exception is half-width katakana, 0xa1 to 0xdf, which would also decode as valid EUC-KR.
    let mut non_ascii = data.iter().filter(|byte| !byte.is_ascii());
    let candidates = if non_ascii.clone().all(|byte| *byte >= 0xa1) && non_ascii.any(|byte| *byte > 0xdf) {
        [EUC_KR, SHIFT_JIS]
    } else {
        [SHIFT_JIS, EUC_KR]
    };

    candidates
        .iter()
        .find_map(|encoding| encoding.decode_without_bom_handling_and_without_replacement(data))
        .unwrap_or_else(|| SHIFT_JIS.decode_without_bom_handling(data).0)
}
