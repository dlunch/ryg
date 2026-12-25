//! Header strings do not declare their code page: Korean files use CP949, and the many Chinese-made charts circulating with them use GBK.

use encoding_rs::{EUC_KR, Encoding, GBK};

/// Picks the code page of a file from all of its strings joined; a single title is often only two characters long.
pub fn detect_encoding(text: &[u8]) -> &'static Encoding {
    let korean_errors = undecodable_chars(EUC_KR, text);
    let chinese_errors = undecodable_chars(GBK, text);
    if korean_errors != chinese_errors {
        return if korean_errors < chinese_errors { EUC_KR } else { GBK };
    }

    // Both decode, so compare the rows the characters come from. Rows C9-D7 hold half of the everyday Chinese characters, but in CP949 they are
    // hanja, which Korean text rarely has. Rows from D8 are rare characters in GBK and the other hanja in CP949, where AA and AB are the kana of
    // Japanese titles. Rows B0-C8 are common in both, as hangul in CP949.
    let mut everyday_chinese = 0;
    let mut hanja_or_kana = 0;
    let mut hangul = 0;
    let mut bytes = text.iter();
    while let Some(lead) = bytes.next() {
        if lead.is_ascii() {
            continue;
        }
        bytes.next();
        match lead {
            0xc9..=0xd7 => everyday_chinese += 1,
            0xaa | 0xab | 0xd8.. => hanja_or_kana += 1,
            0xb0..=0xc8 => hangul += 1,
            _ => {}
        }
    }

    if everyday_chinese > hanja_or_kana && everyday_chinese * 8 > hangul {
        GBK
    } else {
        EUC_KR
    }
}

/// Counts invalid sequences and, as no real string uses them, characters from the user-defined area of GBK.
fn undecodable_chars(encoding: &'static Encoding, text: &[u8]) -> usize {
    let (decoded, _) = encoding.decode_without_bom_handling(text);

    decoded
        .chars()
        .filter(|&c| matches!(c, char::REPLACEMENT_CHARACTER | '\u{e000}'..='\u{f8ff}'))
        .count()
}
