//! The songs to choose from, and which chart of them is selected.

use std::{ops::Range, path::PathBuf};

use bevy::prelude::*;
use ryg_chart::ChartInfo;
use ryg_loader::SongKey;

/// A chart to choose, known by its file and its index among the charts of that file.
pub struct ListedChart {
    pub file: PathBuf,
    pub index: usize,
    pub info: ChartInfo,
    song: SongKey,
}

impl ListedChart {
    pub fn new(file: PathBuf, index: usize, info: ChartInfo) -> Self {
        let song = SongKey::new(&file, &info);

        Self { file, index, info, song }
    }
}

#[derive(Message, Clone, Copy)]
pub enum ListInput {
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
    /// The previous chart of the song.
    Left,
    /// The next chart of the song.
    Right,
    Play,
}

/// The songs found so far.
#[derive(Resource, Default)]
pub struct Songs {
    /// By song, and the charts of a song by keys and from easy to hard.
    charts: Vec<ListedChart>,
    /// Where the charts of each song are in `charts`.
    ranges: Vec<Range<usize>>,
    /// Index into `ranges`.
    selected: usize,
    /// Index into `charts`, of one of the selected song.
    selected_chart: usize,
    /// Whether the player has moved the selection. Until then it stays at the top.
    is_chosen: bool,
    preferred: Difficulty,
    /// Whether more may be found.
    pub is_scanning: bool,
}

/// What the player has chosen last in a song, to select a similar chart in others.
#[derive(Default)]
struct Difficulty {
    lane_count: u8,
    /// Place among the charts with as many lanes, starting with the easiest.
    rank: usize,
}

/// What the list shows of a song.
pub struct Row<'a> {
    /// The chart that is selected, or would be when the song is.
    chart: &'a ListedChart,
    /// Index of it among the charts of the song.
    pub position: usize,
    chart_count: usize,
}

#[derive(Clone, Copy)]
pub enum Column {
    Title,
    Artist,
    Name,
    /// Which one of the charts of the song this is.
    Position,
    Lanes,
    Notes,
    Bpm,
}

impl Row<'_> {
    pub fn has_previous(&self) -> bool {
        self.position > 0
    }

    pub fn has_next(&self) -> bool {
        self.position + 1 < self.chart_count
    }

    pub fn text(&self, column: Column) -> String {
        let info = &self.chart.info;
        match column {
            Column::Title => info.title.clone(),
            Column::Artist => info.artist.clone(),
            Column::Name => info.name.clone(),
            Column::Position if self.chart_count == 1 => String::new(),
            Column::Position => format!("{}/{}", self.position + 1, self.chart_count),
            Column::Lanes => format!("{}K", info.lane_count),
            Column::Notes => info.note_count.map(|count| format!("{count} notes")).unwrap_or_default(),
            Column::Bpm => format!("{:.0} BPM", info.bpm),
        }
    }
}

impl Songs {
    pub fn song_count(&self) -> usize {
        self.ranges.len()
    }

    /// Index of the selected song.
    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn selected_chart(&self) -> Option<&ListedChart> {
        self.charts.get(self.selected_chart)
    }

    pub fn row(&self, song: usize) -> Option<Row<'_>> {
        let range = self.ranges.get(song)?;
        let chart = if song == self.selected {
            self.selected_chart
        } else {
            self.preferred_chart(range)
        };

        Some(Row {
            chart: &self.charts[chart],
            position: chart - range.start,
            chart_count: range.len(),
        })
    }

    pub fn add(&mut self, charts: Vec<ListedChart>) {
        let chosen = self
            .selected_chart()
            .filter(|_| self.is_chosen)
            .map(|chart| (chart.file.clone(), chart.index));

        self.charts.extend(charts);
        self.charts.sort_by(|a, b| {
            let key = |chart: &ListedChart| (chart.info.lane_count, chart.info.level);
            let by_place = || (&a.file, a.index).cmp(&(&b.file, b.index));
            a.song.cmp(&b.song).then_with(|| key(a).cmp(&key(b))).then_with(by_place)
        });
        self.ranges.clear();
        let mut start = 0;
        for charts in self.charts.chunk_by(|a, b| a.song == b.song) {
            self.ranges.push(start..start + charts.len());
            start += charts.len();
        }

        let Some((file, index)) = chosen else {
            self.selected_chart = self.ranges.first().map_or(0, |range| self.preferred_chart(range));
            return;
        };
        let is_chosen = |chart: &ListedChart| chart.index == index && chart.file == file;
        self.selected_chart = self.charts.iter().position(is_chosen).expect("charts are never removed");
        self.selected = self.ranges.partition_point(|range| range.end <= self.selected_chart);
    }

    /// Moves the selection. A page has `page_size` songs.
    pub fn select(&mut self, input: ListInput, page_size: usize) {
        let Some(range) = self.ranges.get(self.selected).cloned() else {
            return;
        };
        let song = match input {
            ListInput::Up => self.selected.saturating_sub(1),
            ListInput::Down => self.selected + 1,
            ListInput::PageUp => self.selected.saturating_sub(page_size),
            ListInput::PageDown => self.selected + page_size,
            ListInput::First => 0,
            ListInput::Last => usize::MAX,
            ListInput::Left | ListInput::Right => {
                let chart = if matches!(input, ListInput::Left) {
                    self.selected_chart.saturating_sub(1)
                } else {
                    self.selected_chart + 1
                };
                self.selected_chart = chart.clamp(range.start, range.end - 1);
                self.preferred = self.difficulty(&range, self.selected_chart);
                self.is_chosen = true;
                return;
            }
            ListInput::Play => return,
        };
        self.select_song(song.min(self.ranges.len() - 1));
    }

    /// Selects the song in a row.
    pub fn select_song(&mut self, song: usize) {
        self.is_chosen = true;
        if song != self.selected {
            self.selected = song;
            self.selected_chart = self.preferred_chart(&self.ranges[song]);
        }
    }

    /// Of the charts in `range`, those of a song, the most similar one to the last choice.
    fn preferred_chart(&self, range: &Range<usize>) -> usize {
        let distance = |&chart: &usize| {
            let difficulty = self.difficulty(range, chart);
            (
                difficulty.lane_count.abs_diff(self.preferred.lane_count),
                difficulty.rank.abs_diff(self.preferred.rank),
            )
        };

        range.clone().min_by_key(distance).expect("a song has charts")
    }

    fn difficulty(&self, range: &Range<usize>, chart: usize) -> Difficulty {
        let lane_count = self.charts[chart].info.lane_count;
        let has_same_keys = |other: &&ListedChart| other.info.lane_count == lane_count;

        Difficulty {
            lane_count,
            rank: self.charts[range.start..chart].iter().filter(has_same_keys).count(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(file: &str, title: &str, lane_count: u8, level: u32) -> ListedChart {
        let info = ChartInfo {
            title: title.into(),
            artist: String::new(),
            name: String::new(),
            level: Some(level),
            lane_count,
            note_count: None,
            bpm: 120.0,
        };

        ListedChart::new(file.into(), 0, info)
    }

    fn selected(songs: &Songs) -> &str {
        songs.selected_chart().unwrap().file.to_str().unwrap()
    }

    #[test]
    fn arriving_charts_keep_the_chosen_one_selected() {
        let mut songs = Songs::default();
        songs.add(vec![chart("m/7n.bms", "M", 8, 5)]);
        songs.add(vec![chart("c.vos", "C", 7, 1), chart("x.vos", "X", 7, 1)]);
        assert_eq!(selected(&songs), "c.vos");

        songs.select(ListInput::Down, 13);
        songs.add(vec![
            chart("a.vos", "A", 7, 1),
            chart("m/5n.bms", "M", 6, 3),
            chart("m/7a.bms", "M", 8, 11),
        ]);

        assert_eq!(selected(&songs), "m/7n.bms");
        let row = songs.row(songs.selected()).unwrap();
        assert_eq!((songs.selected(), row.position, row.chart_count), (2, 1, 3));
    }

    #[test]
    fn other_songs_get_the_most_similar_difficulty() {
        let mut songs = Songs::default();
        songs.add(vec![
            chart("a/5n.bms", "A", 6, 1),
            chart("a/7n.bms", "A", 8, 2),
            chart("a/7h.bms", "A", 8, 7),
            chart("b.vos", "B", 7, 1),
            chart("c/5n.bms", "C", 6, 1),
            chart("c/5h.bms", "C", 6, 5),
            chart("c/7a.bms", "C", 8, 11),
            chart("c/7n.bms", "C", 8, 3),
            chart("c/7h.bms", "C", 8, 8),
        ]);

        for input in [ListInput::Right, ListInput::Right, ListInput::Right, ListInput::Down] {
            songs.select(input, 13);
        }
        assert_eq!(selected(&songs), "b.vos");

        songs.select(ListInput::Down, 13);
        assert_eq!(selected(&songs), "c/7h.bms");
    }

    #[test]
    fn only_charts_of_the_same_music_share_a_row() {
        let mut songs = Songs::default();
        songs.add(vec![
            chart("a/1.bms", "Song", 8, 1),
            chart("a/2.bms", "song", 8, 2),
            chart("a/3.bms", "Song (another mix)", 8, 1),
            chart("b/1.bms", "Song", 8, 1),
            chart("v/1.vos", "Song", 7, 1),
            chart("v/2.vos", "Song", 7, 3),
            chart("v/3.vos", "", 7, 1),
            chart("v/4.vos", "", 7, 1),
            chart("o/1.ojn", "Song", 7, 1),
            chart("o/2.ojn", "Song", 7, 1),
        ]);
        let mut other_tempo = chart("v/5.vos", "Song", 7, 1).info;
        other_tempo.bpm = 90.0;
        songs.add(vec![ListedChart::new("v/5.vos".into(), 0, other_tempo)]);

        let counts = (0..songs.song_count()).map(|song| songs.row(song).unwrap().chart_count);
        assert_eq!(counts.collect::<Vec<_>>(), [1, 1, 2, 1, 1, 1, 1, 2, 1]);
    }
}
