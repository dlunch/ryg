use encoding_rs::{EUC_KR, Encoding, GBK};

/// Guesses the encoding of a file from all of its strings: nearly every file is Korean, and most of the rest is Chinese or Japanese text in GBK.
pub fn detect_encoding(strings: &[&[u8]]) -> &'static Encoding {
    [EUC_KR, GBK]
        .into_iter()
        .find(|encoding| strings.iter().all(|string| !decode(encoding, string).1))
        .unwrap_or(EUC_KR)
}

/// Returns the text and whether it has malformed sequences. A character cut off by the length limit of the string is dropped and does not count.
pub fn decode(encoding: &'static Encoding, string: &[u8]) -> (String, bool) {
    let mut decoder = encoding.new_decoder_without_bom_handling();
    let mut text = String::with_capacity(decoder.max_utf8_buffer_length(string.len()).unwrap_or_default());
    let (_, _, malformed) = decoder.decode_to_string(string, &mut text, false);

    (text, malformed)
}
