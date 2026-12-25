//! What makes a text easy to find.

/// The letters of the 19 leading consonants, the 21 vowels and the 28 trailing consonants of Hangul, in the order of Unicode.
const LEADING: [&str; 19] = [
    "ㄱ", "ㄲ", "ㄴ", "ㄷ", "ㄸ", "ㄹ", "ㅁ", "ㅂ", "ㅃ", "ㅅ", "ㅆ", "ㅇ", "ㅈ", "ㅉ", "ㅊ", "ㅋ", "ㅌ", "ㅍ", "ㅎ",
];
const VOWELS: [&str; 21] = [
    "ㅏ", "ㅐ", "ㅑ", "ㅒ", "ㅓ", "ㅔ", "ㅕ", "ㅖ", "ㅗ", "ㅗㅏ", "ㅗㅐ", "ㅗㅣ", "ㅛ", "ㅜ", "ㅜㅓ", "ㅜㅔ", "ㅜㅣ", "ㅠ", "ㅡ", "ㅡㅣ", "ㅣ",
];
const TRAILING: [&str; 28] = [
    "", "ㄱ", "ㄲ", "ㄱㅅ", "ㄴ", "ㄴㅈ", "ㄴㅎ", "ㄷ", "ㄹ", "ㄹㄱ", "ㄹㅁ", "ㄹㅂ", "ㄹㅅ", "ㄹㅌ", "ㄹㅍ", "ㄹㅎ", "ㅁ", "ㅂ", "ㅂㅅ", "ㅅ", "ㅆ",
    "ㅇ", "ㅈ", "ㅊ", "ㅋ", "ㅌ", "ㅍ", "ㅎ",
];

/// The form in which a text is searched for and in, which has no uppercase letters. Hangul is taken apart into the letters as they are typed, as
/// a syllable that is still being typed would not be found: the "하" on the way to "한".
pub fn searchable(text: &str) -> String {
    let mut searchable = String::with_capacity(text.len());
    for letter in text.chars().flat_map(char::to_lowercase) {
        if !('가'..='힣').contains(&letter) {
            searchable.push(letter);
            continue;
        }
        let syllable = letter as usize - '가' as usize;
        let (rest, trailing) = (syllable / TRAILING.len(), syllable % TRAILING.len());
        for letters in [LEADING[rest / VOWELS.len()], VOWELS[rest % VOWELS.len()], TRAILING[trailing]] {
            searchable.push_str(letters);
        }
    }

    searchable
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn korean_title_is_found_after_each_key() {
        let title = searchable("또 하나의 과거");
        for typed in [
            "ㄸ",
            "또",
            "또 ㅎ",
            "또 하",
            "또 한",
            "또 하나",
            "또 하낭",
            "또 하나의",
            "고",
            "과",
            "곽",
            "과거",
        ] {
            assert!(title.contains(&searchable(typed)), "{typed}");
        }
        assert!(!title.contains(&searchable("거과")));
    }
}
