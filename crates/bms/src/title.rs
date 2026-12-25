//! Titles by the convention of ending with the name of the chart, as in `Song [7KEYS ANOTHER]`.

const DIFFICULTIES: [&str; 9] = ["beginner", "light", "easy", "normal", "hyper", "hard", "another", "insane", "maniac"];
/// Single play, double play and long notes.
const STYLES: [&str; 3] = ["sp", "dp", "ln"];

const BRACKETS: [(char, char); 5] = [('[', ']'), ('(', ')'), ('<', '>'), ('-', '-'), ('～', '～')];

/// Splits `title` into those of the song and the chart, which is empty if there is none. Everything in the brackets has to be known to describe a
/// chart, as they can also name a version of the song.
pub fn split(title: &str) -> (&str, &str) {
    let parts = BRACKETS.iter().find_map(|&(open, close)| {
        let (song, chart) = title.strip_suffix(close)?.rsplit_once(open)?;
        let is_known = |word: &str| has_difficulty(word) || STYLES.contains(&word.to_lowercase().as_str()) || is_key_count(word);

        (!song.trim().is_empty() && !chart.trim().is_empty() && chart.split_whitespace().all(is_known)).then(|| (song.trim_end(), chart.trim()))
    });

    parts.unwrap_or((title, ""))
}

/// Whether the title of a chart names its difficulty.
pub fn has_difficulty(chart: &str) -> bool {
    chart.split_whitespace().any(|word| DIFFICULTIES.contains(&word.to_lowercase().as_str()))
}

/// `7k`, `7key` or `7keys`
fn is_key_count(word: &str) -> bool {
    let unit = word.trim_start_matches(|character: char| character.is_ascii_digit());

    unit.len() < word.len() && ["k", "key", "keys"].contains(&unit.to_lowercase().as_str())
}
