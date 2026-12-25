//! The songs to choose from, and which chart of them is selected.

use std::{cmp::Ordering, ops::Range, path::PathBuf};

use bevy::prelude::*;
use ryg_chart::ChartInfo;
use ryg_loader::SongKey;

use crate::search::searchable;

/// A chart to choose, known by its file and its index among the charts of that file.
pub struct ListedChart {
    pub file: PathBuf,
    pub index: usize,
    pub info: ChartInfo,
    song: SongKey,
    /// The title and the artist.
    searchable: String,
}

impl ListedChart {
    pub fn new(file: PathBuf, index: usize, info: ChartInfo) -> Self {
        let song = SongKey::new(&file, &info);

        let searchable = searchable(&format!("{}\n{}", info.title, info.artist));

        Self {
            file,
            index,
            info,
            song,
            searchable,
        }
    }
}

#[derive(Clone, Copy)]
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
    /// The other order.
    Order,
    Play,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Order {
    #[default]
    Name,
    /// By the level of the chart that each row shows. Songs without one come last.
    Difficulty,
}

/// The songs found so far.
#[derive(Resource, Default)]
pub struct Songs {
    /// By song, and the charts of a song by keys and from easy to hard.
    charts: Vec<ListedChart>,
    /// Where the charts of each song are in `charts`, by name.
    ranges: Vec<Range<usize>>,
    /// Indices into `ranges` of the songs that match the search, in the order that the list shows.
    rows: Vec<usize>,
    /// Index into `rows`.
    selected: usize,
    /// Index into `charts`, of one of the selected song. While there are no rows, it is the one selected last.
    selected_chart: usize,
    /// Whether the player has chosen the selected song. Until then the selection stays at the top.
    is_chosen: bool,
    search: String,
    order: Order,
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
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Index of the row with the selected song.
    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn selected_chart(&self) -> Option<&ListedChart> {
        (!self.rows.is_empty()).then(|| &self.charts[self.selected_chart])
    }

    pub fn search(&self) -> &str {
        &self.search
    }

    pub fn order(&self) -> Order {
        self.order
    }

    pub fn row(&self, row: usize) -> Option<Row<'_>> {
        let range = &self.ranges[*self.rows.get(row)?];
        let chart = self.shown_chart(range);

        Some(Row {
            chart: &self.charts[chart],
            position: chart - range.start,
            chart_count: range.len(),
        })
    }

    pub fn add(&mut self, charts: Vec<ListedChart>) {
        let selected = self.charts.get(self.selected_chart).map(|chart| (chart.file.clone(), chart.index));

        self.charts.extend(charts);
        self.charts.sort_by(|a, b| {
            // The charts of a file are in order there, even if their levels are not.
            let by_level = || {
                if a.file == b.file {
                    Ordering::Equal
                } else {
                    a.info.level.cmp(&b.info.level)
                }
            };
            let by_place = || (&a.file, a.index).cmp(&(&b.file, b.index));
            let by_keys = || a.info.lane_count.cmp(&b.info.lane_count);
            a.song.cmp(&b.song).then_with(by_keys).then_with(by_level).then_with(by_place)
        });
        self.ranges.clear();
        let mut start = 0;
        for charts in self.charts.chunk_by(|a, b| a.song == b.song) {
            self.ranges.push(start..start + charts.len());
            start += charts.len();
        }

        if let Some((file, index)) = selected {
            let is_selected = |chart: &ListedChart| chart.index == index && chart.file == file;
            self.selected_chart = self.charts.iter().position(is_selected).expect("charts are never removed");
        }
        self.arrange();
    }

    /// Lists only the songs that have every word of `search` in the title or the artist.
    pub fn set_search(&mut self, search: String) {
        self.search = search;
        self.arrange();
    }

    /// Lists all songs again. What has been found stays selected.
    pub fn leave_search(&mut self) {
        self.is_chosen |= !self.search.is_empty() && !self.rows.is_empty();
        self.set_search(String::new());
    }

    pub fn set_order(&mut self, order: Order) {
        self.order = order;
        self.arrange();
    }

    /// Fills the rows. The chosen song stays selected, or gives way to the next one if it does not match the search.
    fn arrange(&mut self) {
        if self.ranges.is_empty() {
            return;
        }
        let search = searchable(&self.search);
        let matches = |&song: &usize| {
            let charts = &self.charts[self.ranges[song].clone()];
            search
                .split_whitespace()
                .all(|word| charts.iter().any(|chart| chart.searchable.contains(word)))
        };
        let key = |&song: &usize| {
            let level = match self.order {
                Order::Name => None,
                Order::Difficulty => self.charts[self.shown_chart(&self.ranges[song])].info.level,
            };
            (level.is_none(), level, song)
        };
        let mut rows: Vec<_> = (0..self.ranges.len()).filter(matches).collect();
        rows.sort_by_cached_key(key);

        let song = self.ranges.partition_point(|range| range.end <= self.selected_chart);
        let selected = if self.is_chosen {
            let selected_key = key(&song);
            rows.partition_point(|row| key(row) < selected_key).min(rows.len().saturating_sub(1))
        } else {
            0
        };
        let selected_song = rows.get(selected).copied();

        self.rows = rows;
        self.selected = selected;
        if let Some(selected_song) = selected_song.filter(|&selected| selected != song || !self.is_chosen) {
            self.selected_chart = self.preferred_chart(&self.ranges[selected_song]);
        }
    }

    /// Moves the selection or changes the order. A page has `page_size` songs.
    pub fn select(&mut self, input: ListInput, page_size: usize) {
        if matches!(input, ListInput::Order) {
            self.set_order(match self.order {
                Order::Name => Order::Difficulty,
                Order::Difficulty => Order::Name,
            });
            return;
        }
        let Some(&song) = self.rows.get(self.selected) else {
            return;
        };
        self.is_chosen = true;
        let row = match input {
            ListInput::Up => self.selected.saturating_sub(1),
            ListInput::Down => self.selected + 1,
            ListInput::PageUp => self.selected.saturating_sub(page_size),
            ListInput::PageDown => self.selected + page_size,
            ListInput::First => 0,
            ListInput::Last => usize::MAX,
            ListInput::Left | ListInput::Right => {
                let range = self.ranges[song].clone();
                let chart = if matches!(input, ListInput::Left) {
                    self.selected_chart.saturating_sub(1)
                } else {
                    self.selected_chart + 1
                };
                self.selected_chart = chart.clamp(range.start, range.end - 1);
                self.preferred = self.difficulty(&range, self.selected_chart);
                // The other rows show another chart too.
                if self.order == Order::Difficulty {
                    self.arrange();
                }
                return;
            }
            ListInput::Order | ListInput::Play => return,
        };
        self.select_row(row.min(self.rows.len() - 1));
    }

    pub fn select_row(&mut self, row: usize) {
        self.is_chosen = true;
        if row != self.selected {
            self.selected = row;
            self.selected_chart = self.preferred_chart(&self.ranges[self.rows[row]]);
        }
    }

    /// Of the charts in `range`, those of a song, the one that is selected, or would be when the song is.
    fn shown_chart(&self, range: &Range<usize>) -> usize {
        if range.contains(&self.selected_chart) {
            self.selected_chart
        } else {
            self.preferred_chart(range)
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
    use ryg_chart::Level;

    use super::*;

    fn chart(file: &str, title: &str, lane_count: u8, level: u32) -> ListedChart {
        chart_with(file, 0, title, lane_count, Some(Level::Bms(level)))
    }

    fn chart_with(file: &str, index: usize, title: &str, lane_count: u8, level: Option<Level>) -> ListedChart {
        let info = ChartInfo {
            title: title.into(),
            artist: String::new(),
            name: String::new(),
            level,
            lane_count,
            note_count: None,
            bpm: 120.0,
        };

        ListedChart::new(file.into(), index, info)
    }

    fn titles(songs: &Songs) -> Vec<&str> {
        let rows = (0..songs.row_count()).map(|row| &*songs.row(row).unwrap().chart.info.title);
        rows.collect()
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
    fn only_bms_charts_of_the_same_song_share_a_row() {
        let mut songs = Songs::default();
        songs.add(vec![
            chart("a/1.bms", "Song", 8, 1),
            chart("a/2.bms", "song", 8, 2),
            chart("a/3.bms", "Song (another mix)", 8, 1),
            chart("b/1.bms", "Song", 8, 1),
            chart("v/1.vos", "Song", 7, 1),
            chart("v/2.vos", "Song", 7, 3),
            chart("u/1.bms", "", 7, 1),
            chart("u/2.bms", "", 7, 1),
            chart("o/1.ojn", "Song", 7, 1),
            chart("o/2.ojn", "Song", 7, 1),
        ]);

        let counts = (0..songs.row_count()).map(|row| songs.row(row).unwrap().chart_count);
        assert_eq!(counts.collect::<Vec<_>>(), [1, 1, 2, 1, 1, 1, 1, 1, 1]);
    }

    #[test]
    fn search_keeps_the_chosen_song_or_selects_the_next_one() {
        let mut songs = Songs::default();
        songs.add(
            ["Red Sky", "Blue", "Red", "Sky", "Green Sky"]
                .map(|title| chart(title, title, 7, 1))
                .into(),
        );
        songs.select(ListInput::Last, 13);
        assert_eq!(selected(&songs), "Sky");

        songs.set_search("sKY".into());
        assert_eq!((titles(&songs), selected(&songs)), (vec!["Green Sky", "Red Sky", "Sky"], "Sky"));

        // The words may be anywhere. Songs that arrive are searched too.
        songs.set_search("sky re".into());
        assert_eq!((titles(&songs), selected(&songs)), (vec!["Green Sky", "Red Sky"], "Red Sky"));
        songs.add(vec![chart("a", "A Reddish Sky", 7, 1), chart("b", "B", 7, 1)]);
        assert_eq!(
            (titles(&songs), selected(&songs)),
            (vec!["A Reddish Sky", "Green Sky", "Red Sky"], "Red Sky")
        );

        songs.set_search("nothing".into());
        songs.select(ListInput::Down, 13);
        assert!(songs.selected_chart().is_none());

        songs.set_search(String::new());
        assert_eq!((songs.row_count(), selected(&songs)), (7, "Red Sky"));
    }

    #[test]
    fn found_song_stays_selected_after_the_search() {
        let mut songs = Songs::default();
        songs.add(["A", "B", "C"].map(|title| chart(title, title, 7, 1)).into());

        songs.set_search("b".into());
        songs.leave_search();

        assert_eq!((songs.row_count(), selected(&songs)), (3, "B"));
    }

    #[test]
    fn songs_are_ordered_by_the_level_of_the_chosen_difficulty() {
        let o2jam = |title: &str, levels: [u16; 3]| {
            let charts = levels.into_iter().enumerate();
            charts
                .map(|(index, level)| chart_with(&format!("{title}.ojn"), index, title, 7, Some(Level::O2jam(level))))
                .collect::<Vec<_>>()
        };
        let mut songs = Songs::default();
        songs.set_order(Order::Difficulty);
        songs.add(o2jam("A", [3, 20, 30]));
        // Levels that go down do not change what is the easiest one.
        songs.add(o2jam("B", [5, 40, 10]));
        songs.add(vec![
            chart_with("c.pak", 0, "C", 4, None),
            chart_with("d.vos", 0, "D", 7, Some(Level::Vos(2))),
            chart("e.bms", "E", 8, 12),
        ]);
        assert_eq!(titles(&songs), ["E", "A", "B", "D", "C"]);

        songs.select(ListInput::Down, 13);
        for (rows, difficulty) in [(["E", "A", "B", "D", "C"], 1), (["E", "B", "A", "D", "C"], 2)] {
            songs.select(ListInput::Right, 13);
            assert_eq!((titles(&songs), selected(&songs)), (rows.into(), "A.ojn"));
            assert_eq!(songs.selected_chart().unwrap().index, difficulty);
        }

        songs.select(ListInput::Order, 13);
        assert_eq!((titles(&songs), selected(&songs)), (vec!["A", "B", "C", "D", "E"], "A.ojn"));
    }
}
