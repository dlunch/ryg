//! The list to choose songs from. It fills while the player already uses it.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError},
    thread::{self, JoinHandle},
};

use anyhow::anyhow;
use bevy::{
    platform::cell::SyncCell,
    prelude::*,
    sprite::Anchor,
    text::{FontAtlasSet, FontSource, GenericFontFamily, TextBounds, TextLayoutInfo},
};
use ryg_chart::{Chart, ChartInfo};
use ryg_session::Settings;

use crate::{BACKGROUND, Game, Options, Screen, Snapshot, Stage, WINDOW_SIZE};

const MARGIN: f32 = 20.0;
const HEADER_HEIGHT: f32 = 44.0;
const ROW_HEIGHT: f32 = 46.0;
/// Of the second line of a row. The title has the first one for itself.
const DETAIL_HEIGHT: f32 = 18.0;
/// The selected chart is always in the middle one, so charts that arrive move the others instead of it.
const ROW_COUNT: usize = 13;

const ROW_COLOR: Color = Color::srgb(0.06, 0.06, 0.09);
const SELECTED_ROW_COLOR: Color = Color::srgb(0.16, 0.18, 0.26);
const DETAIL_COLOR: Color = Color::srgb(0.6, 0.6, 0.65);
const ERROR_COLOR: Color = Color::srgb(1.0, 0.5, 0.45);

// Left edges of the columns in the second line of a row.
const ARTIST_X: f32 = MARGIN - WINDOW_SIZE.x / 2.0;
const NAME_X: f32 = -60.0;
const LANES_X: f32 = 80.0;
const NOTES_X: f32 = 125.0;
const BPM_X: f32 = 215.0;
const RIGHT_EDGE: f32 = WINDOW_SIZE.x / 2.0 - MARGIN / 2.0;

// Drawing order. Texts of any length are cut off by what is drawn over them.
const ROW_LAYER: f32 = 0.0;
const ARTIST_LAYER: f32 = 1.0;
const NAME_LAYER: f32 = 2.0;
const DETAIL_LAYER: f32 = 3.0;
const EDGE_LAYER: f32 = 4.0;

/// A chart to choose, known by its file and its index among the charts of that file.
pub struct ListedChart {
    pub file: PathBuf,
    pub index: usize,
    pub info: ChartInfo,
}

/// Where the charts of the list come from.
pub struct Library {
    /// The charts as they are found, until there are no more.
    pub charts: Receiver<ListedChart>,
    /// Loads the chart with an index from a file.
    pub load: fn(&Path, usize) -> anyhow::Result<Chart>,
}

#[derive(Message, Clone, Copy)]
pub enum ListInput {
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
    Play,
}

/// What a song list needs besides the charts it shows.
pub struct SongList {
    charts: Receiver<ListedChart>,
    loader: Loader,
}

impl SongList {
    /// Charts that are chosen get on the `stage`.
    pub fn new(library: Library, options: Options, stage: Stage) -> Self {
        let settings = options.settings;
        let play = move |chart: &ListedChart, settings| {
            let (file, index) = (chart.file.clone(), chart.index);
            let options = Options { settings, ..options.clone() };
            let stage = stage.clone();
            // Reading and decoding takes up to some seconds.
            thread::spawn(move || {
                let game = Game::new((library.load)(&file, index)?, &options)?;
                game.session.start()?;
                *stage.lock().expect("a panic ends the game") = Some(game);

                Ok(())
            })
        };

        Self {
            charts: library.charts,
            loader: Loader {
                play: Box::new(play),
                settings,
                state: LoadState::Idle,
            },
        }
    }
}

/// Loads a song and puts it on the stage.
type Loading = JoinHandle<anyhow::Result<()>>;

type Play = dyn Fn(&ListedChart, Settings) -> Loading + Send + Sync;

#[derive(Resource)]
struct Arrivals(SyncCell<Receiver<ListedChart>>);

#[derive(Resource)]
struct Loader {
    play: Box<Play>,
    /// For the first song. The next ones take over those of the song before.
    settings: Settings,
    state: LoadState,
}

enum LoadState {
    Idle,
    Loading(Loading),
    Failed(String),
}

/// The charts found so far.
#[derive(Resource, Default)]
struct Charts {
    /// By title, and for the same title by file and index.
    sorted: Vec<ListedChart>,
    selected: usize,
    /// Whether the player has moved the selection. Until then it stays at the top.
    is_chosen: bool,
    is_complete: bool,
}

impl Charts {
    fn add(&mut self, charts: Vec<ListedChart>) {
        let selected = self
            .sorted
            .get(self.selected)
            .filter(|_| self.is_chosen)
            .map(|chart| (chart.file.clone(), chart.index));

        self.sorted.extend(charts);
        self.sorted
            .sort_by_cached_key(|chart| (chart.info.title.to_lowercase(), chart.file.clone(), chart.index));

        if let Some((file, index)) = selected {
            self.selected = self
                .sorted
                .iter()
                .position(|chart| chart.index == index && chart.file == file)
                .expect("charts are never removed");
        }
    }

    fn select(&mut self, input: ListInput) {
        let selected = match input {
            ListInput::Up => self.selected.saturating_sub(1),
            ListInput::Down => self.selected + 1,
            ListInput::PageUp => self.selected.saturating_sub(ROW_COUNT),
            ListInput::PageDown => self.selected + ROW_COUNT,
            ListInput::First => 0,
            ListInput::Last => usize::MAX,
            ListInput::Play => self.selected,
        };
        self.selected = selected.min(self.sorted.len().saturating_sub(1));
        self.is_chosen = !self.sorted.is_empty();
    }

    /// The chart to show in a row counted from the top.
    fn at_row(&self, row: usize) -> Option<&ListedChart> {
        self.sorted.get((self.selected + row).checked_sub(ROW_COUNT / 2)?)
    }
}

#[derive(Component)]
struct CountText;

#[derive(Component)]
struct StatusText;

/// A text of the chart in a row counted from the top.
#[derive(Component)]
struct Cell {
    row: usize,
    column: Column,
}

#[derive(Clone, Copy)]
enum Column {
    Title,
    Artist,
    Name,
    Lanes,
    Notes,
    Bpm,
}

pub fn add_to(app: &mut App, list: SongList) {
    app.insert_resource(Arrivals(SyncCell::new(list.charts)))
        .insert_resource(list.loader)
        .init_resource::<Charts>()
        .add_systems(OnEnter(Screen::List), spawn)
        .add_systems(
            Update,
            (
                receive_charts,
                finish_loading,
                handle_input,
                show_charts,
                show_status,
                drop_unused_atlases.run_if(resource_changed::<Charts>),
            )
                .chain()
                .run_if(in_state(Screen::List)),
        );
}

fn spawn(mut commands: Commands) {
    let header_y = (WINDOW_SIZE.y - HEADER_HEIGHT) / 2.0;
    commands.spawn((
        DespawnOnExit(Screen::List),
        CountText,
        Text2d::default(),
        TextFont::from_font_size(20.0),
        Anchor::CENTER_LEFT,
        Transform::from_xyz(ARTIST_X, header_y, 0.0),
    ));

    // The titles are in any language, for which the fonts of the system stand in for each other.
    let font = FontSource::list([FontSource::Generic(GenericFontFamily::SansSerif), FontSource::default()]);
    for row in 0..ROW_COUNT {
        let top = WINDOW_SIZE.y / 2.0 - HEADER_HEIGHT - row as f32 * ROW_HEIGHT;
        let color = if row == ROW_COUNT / 2 { SELECTED_ROW_COLOR } else { ROW_COLOR };
        for (x, layer) in [
            (-WINDOW_SIZE.x / 2.0 + MARGIN / 2.0, ROW_LAYER),
            (NAME_X, NAME_LAYER),
            (LANES_X, DETAIL_LAYER),
        ] {
            let height = if layer == ROW_LAYER { ROW_HEIGHT - 2.0 } else { DETAIL_HEIGHT };
            commands.spawn((
                DespawnOnExit(Screen::List),
                Sprite::from_color(color, Vec2::new(RIGHT_EDGE - x, height)),
                Anchor::BOTTOM_LEFT,
                Transform::from_xyz(x, top - ROW_HEIGHT + 2.0, layer),
            ));
        }
        for (column, x, layer) in [
            (Column::Title, ARTIST_X, ARTIST_LAYER),
            (Column::Artist, ARTIST_X, ARTIST_LAYER),
            (Column::Name, NAME_X, NAME_LAYER),
            (Column::Lanes, LANES_X, DETAIL_LAYER),
            (Column::Notes, NOTES_X, DETAIL_LAYER),
            (Column::Bpm, BPM_X, DETAIL_LAYER),
        ] {
            let (y, font_size, color) = match column {
                Column::Title => (top - 13.0, 18.0, Color::WHITE),
                _ => (top - ROW_HEIGHT + 2.0 + DETAIL_HEIGHT / 2.0, 14.0, DETAIL_COLOR),
            };
            commands.spawn((
                DespawnOnExit(Screen::List),
                Cell { row, column },
                Text2d::default(),
                TextFont {
                    font: font.clone(),
                    ..TextFont::from_font_size(font_size)
                },
                TextColor(color),
                Anchor::CENTER_LEFT,
                // Above the sprite that makes room for it.
                Transform::from_xyz(x, y, layer + 0.5),
            ));
        }
    }
    commands.spawn((
        DespawnOnExit(Screen::List),
        Sprite::from_color(BACKGROUND, Vec2::new(10_000.0, WINDOW_SIZE.y)),
        Anchor::CENTER_LEFT,
        Transform::from_xyz(RIGHT_EDGE, 0.0, EDGE_LAYER),
    ));

    let bottom_height = WINDOW_SIZE.y - HEADER_HEIGHT - ROW_COUNT as f32 * ROW_HEIGHT;
    commands.spawn((
        DespawnOnExit(Screen::List),
        StatusText,
        Text2d::default(),
        TextFont {
            font,
            ..TextFont::from_font_size(16.0)
        },
        TextColor(DETAIL_COLOR),
        TextBounds::new(WINDOW_SIZE.x - 2.0 * MARGIN, bottom_height),
        Anchor::CENTER_LEFT,
        Transform::from_xyz(ARTIST_X, (bottom_height - WINDOW_SIZE.y) / 2.0, 0.0),
    ));
}

fn receive_charts(mut arrivals: ResMut<Arrivals>, mut charts: ResMut<Charts>) {
    let mut arrived = Vec::new();
    loop {
        match arrivals.0.get().try_recv() {
            Ok(chart) => arrived.push(chart),
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                if !charts.is_complete {
                    charts.is_complete = true;
                }
                break;
            }
        }
    }
    if !arrived.is_empty() {
        charts.add(arrived);
    }
}

fn finish_loading(mut loader: ResMut<Loader>) {
    if !matches!(&loader.state, LoadState::Loading(thread) if thread.is_finished()) {
        return;
    }
    let LoadState::Loading(thread) = std::mem::replace(&mut loader.state, LoadState::Idle) else {
        return;
    };
    let result = thread.join().unwrap_or_else(|_| Err(anyhow!("the song cannot be loaded")));
    if let Err(error) = result {
        error!("{error:#}");
        loader.state = LoadState::Failed(format!("{error:#}"));
    }
}

fn handle_input(mut inputs: MessageReader<ListInput>, mut charts: ResMut<Charts>, mut loader: ResMut<Loader>, snapshot: Option<Res<Snapshot>>) {
    for &input in inputs.read() {
        charts.select(input);
        if matches!(loader.state, LoadState::Loading(_)) {
            continue;
        }
        loader.state = match (input, charts.sorted.get(charts.selected)) {
            (ListInput::Play, Some(chart)) => {
                let settings = snapshot.as_ref().map_or(loader.settings, |snapshot| snapshot.settings);
                LoadState::Loading((loader.play)(chart, settings))
            }
            _ => LoadState::Idle,
        };
    }
}

fn show_charts(charts: Res<Charts>, mut cells: Query<(Ref<Cell>, &mut Text2d)>, count: Single<&mut Text2d, (With<CountText>, Without<Cell>)>) {
    for (cell, text) in &mut cells {
        if !charts.is_changed() && !cell.is_added() {
            continue;
        }
        let shown = charts.at_row(cell.row).map(|chart| cell_text(&chart.info, cell.column));
        text.map_unchanged(|text| &mut text.0).set_if_neq(shown.unwrap_or_default());
    }
    let position = if charts.sorted.is_empty() { 0 } else { charts.selected + 1 };
    let scanning = if charts.is_complete { "" } else { "  SCANNING..." };
    count
        .into_inner()
        .map_unchanged(|text| &mut text.0)
        .set_if_neq(format!("{position} / {}{scanning}", charts.sorted.len()));
}

fn cell_text(info: &ChartInfo, column: Column) -> String {
    match column {
        Column::Title => info.title.clone(),
        Column::Artist => info.artist.clone(),
        Column::Name => info.name.clone(),
        Column::Lanes => format!("{}K", info.lane_count),
        Column::Notes => info.note_count.map(|count| format!("{count} notes")).unwrap_or_default(),
        Column::Bpm => format!("{:.0} BPM", info.bpm),
    }
}

fn show_status(charts: Res<Charts>, loader: Res<Loader>, text: Single<(&mut Text2d, &mut TextColor), With<StatusText>>) {
    let (text, mut color) = text.into_inner();
    let (shown, shown_color) = match &loader.state {
        LoadState::Idle if charts.is_complete && charts.sorted.is_empty() => ("There are no charts.", DETAIL_COLOR),
        LoadState::Idle => ("ENTER TO PLAY, ESC TO QUIT", DETAIL_COLOR),
        LoadState::Loading(_) => ("LOADING...", Color::WHITE),
        LoadState::Failed(error) => (error.as_str(), ERROR_COLOR),
    };
    text.map_unchanged(|text| &mut text.0).set_if_neq(shown.to_owned());
    color.set_if_neq(TextColor(shown_color));
}

/// Frees the glyphs of fonts that nothing is shown in anymore. bevy closes the file of such a font, and when the font is needed again,
/// takes it for another one and draws its glyphs into a new atlas without ever freeing the old one.
fn drop_unused_atlases(texts: Query<&TextLayoutInfo>, mut atlases: ResMut<FontAtlasSet>) {
    let used: HashSet<_> = texts.iter().flat_map(|text| &text.glyphs).map(|glyph| glyph.atlas_info.texture).collect();
    atlases.retain(|_, atlases| atlases.iter().any(|atlas| used.contains(&atlas.texture.id())));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(title: &str) -> ListedChart {
        ListedChart {
            file: title.into(),
            index: 0,
            info: ChartInfo {
                title: title.into(),
                artist: String::new(),
                name: String::new(),
                lane_count: 7,
                note_count: None,
                bpm: 120.0,
            },
        }
    }

    #[test]
    fn arriving_charts_keep_the_chosen_one_selected() {
        let mut charts = Charts::default();
        charts.add(vec![chart("m")]);
        charts.add(vec![chart("c"), chart("x")]);
        assert_eq!(charts.sorted[charts.selected].info.title, "c");

        charts.select(ListInput::Down);
        charts.add(vec![chart("a"), chart("d"), chart("z")]);

        assert_eq!(charts.sorted[charts.selected].info.title, "m");
        assert_eq!(charts.selected, 3);
    }
}
