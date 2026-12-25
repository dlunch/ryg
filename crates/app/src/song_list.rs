//! The list to choose songs from. It fills while the player already uses it.

use std::{
    collections::HashSet,
    sync::mpsc::{Receiver, TryRecvError},
};

use bevy::{
    asset::RenderAssetUsages,
    platform::cell::SyncCell,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    sprite::Anchor,
    text::{FontAtlasSet, TextBounds, TextLayoutInfo},
};

use crate::{
    Act, BACKGROUND, DETAIL_COLOR, Screen, Snapshot, WINDOW_SIZE,
    loading::{LoadChart, Loader},
    songs::{Column, ListInput, ListedChart, Order, Songs},
    title_font,
};

const MARGIN: f32 = 20.0;
pub const HEADER_HEIGHT: f32 = 44.0;
/// Of the texts next to the search.
const COUNT_WIDTH: f32 = 460.0;
const ROW_HEIGHT: f32 = 46.0;
/// Of the second line of a row. The title has the first one for itself.
const DETAIL_HEIGHT: f32 = 18.0;
const ARROW_SIZE: f32 = 12.0;
const ROW_COUNT: usize = 13;
/// The selected song is always in this one, so songs that arrive move the others instead of it.
const SELECTED_ROW: usize = ROW_COUNT / 2;

const ROW_COLOR: Color = Color::srgb(0.06, 0.06, 0.09);
const SELECTED_ROW_COLOR: Color = Color::srgb(0.16, 0.18, 0.26);
const ERROR_COLOR: Color = Color::srgb(1.0, 0.5, 0.45);

// Left edges of the columns in the second line of a row.
const ARTIST_X: f32 = MARGIN - WINDOW_SIZE.x / 2.0;
const LEFT_ARROW_X: f32 = RIGHT_EDGE - 408.0;
const NAME_X: f32 = RIGHT_EDGE - 390.0;
const RIGHT_ARROW_X: f32 = RIGHT_EDGE - 244.0;
const POSITION_X: f32 = RIGHT_EDGE - 224.0;
const LANES_X: f32 = RIGHT_EDGE - 180.0;
const NOTES_X: f32 = RIGHT_EDGE - 146.0;
const BPM_X: f32 = RIGHT_EDGE - 62.0;
const RIGHT_EDGE: f32 = WINDOW_SIZE.x / 2.0 - MARGIN / 2.0;

// Drawing order. Texts of any length are cut off by what is drawn over them.
const ROW_LAYER: f32 = 0.0;
const ARTIST_LAYER: f32 = 1.0;
const NAME_LAYER: f32 = 2.0;
const DETAIL_LAYER: f32 = 3.0;
const EDGE_LAYER: f32 = 4.0;

/// Where the charts of the list come from.
pub struct Library {
    /// The charts as they are found, until there are no more.
    pub charts: Receiver<ListedChart>,
    pub load: LoadChart,
}

/// A key press in the list.
#[derive(Message)]
pub enum ListEvent {
    Input(ListInput),
    /// Text for the end of the search.
    Text(String),
    /// Text that an input method has not finished yet, instead of the last one.
    Composition(String),
    /// Removes the last letter of the search.
    Erase,
    /// Leaves the search, or the list if there is none.
    Leave,
}

/// What the player has typed to search for.
#[derive(Resource, Default)]
struct Search {
    text: String,
    /// Follows the text until the input method finishes it.
    composition: String,
}

#[derive(Resource)]
struct Arrivals(SyncCell<Receiver<ListedChart>>);

/// Plays the chart that is chosen.
#[derive(Resource)]
struct Choice {
    loader: Loader,
    /// Why the last song could not be loaded, until the next input.
    error: Option<String>,
}

#[derive(Component)]
struct SearchText;

#[derive(Component)]
struct CountText;

#[derive(Component)]
struct StatusText;

/// Tells that the selected song has more charts on this side.
#[derive(Component)]
enum Arrow {
    Left,
    Right,
}

/// A text of the song in a row counted from the top.
#[derive(Component)]
struct Cell {
    row: usize,
    column: Column,
}

pub fn add_to(app: &mut App, charts: Receiver<ListedChart>, loader: Loader) {
    app.insert_resource(Arrivals(SyncCell::new(charts)))
        .insert_resource(Choice { loader, error: None })
        .init_resource::<Songs>()
        .init_resource::<Search>()
        .add_systems(OnEnter(Screen::List), spawn)
        .add_systems(
            Update,
            (
                receive_charts,
                receive_failure,
                handle_input,
                show_search,
                show_songs,
                show_arrows,
                show_status,
                drop_unused_atlases.run_if(resource_changed::<Songs>),
            )
                .chain()
                .run_if(in_state(Screen::List)),
        );
}

fn spawn(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let header_y = (WINDOW_SIZE.y - HEADER_HEIGHT) / 2.0;
    let font = title_font();
    commands.spawn((
        DespawnOnExit(Screen::List),
        SearchText,
        Text2d::default(),
        TextFont {
            font: font.clone(),
            ..TextFont::from_font_size(20.0)
        },
        Anchor::CENTER_LEFT,
        Transform::from_xyz(ARTIST_X, header_y, ROW_LAYER),
    ));
    commands.spawn((
        DespawnOnExit(Screen::List),
        Sprite::from_color(BACKGROUND, Vec2::new(COUNT_WIDTH, HEADER_HEIGHT)),
        Anchor::CENTER_RIGHT,
        Transform::from_xyz(RIGHT_EDGE, header_y, DETAIL_LAYER),
    ));
    commands.spawn((
        DespawnOnExit(Screen::List),
        CountText,
        Text2d::default(),
        TextFont::from_font_size(20.0),
        Anchor::CENTER_RIGHT,
        Transform::from_xyz(RIGHT_EDGE - MARGIN / 2.0, header_y, DETAIL_LAYER + 0.5),
    ));

    for row in 0..ROW_COUNT {
        let top = WINDOW_SIZE.y / 2.0 - HEADER_HEIGHT - row as f32 * ROW_HEIGHT;
        let color = if row == SELECTED_ROW { SELECTED_ROW_COLOR } else { ROW_COLOR };
        for (x, layer) in [
            (-WINDOW_SIZE.x / 2.0 + MARGIN / 2.0, ROW_LAYER),
            (LEFT_ARROW_X, NAME_LAYER),
            (RIGHT_ARROW_X, DETAIL_LAYER),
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
            (Column::Position, POSITION_X, DETAIL_LAYER),
            (Column::Lanes, LANES_X, DETAIL_LAYER),
            (Column::Notes, NOTES_X, DETAIL_LAYER),
            (Column::Bpm, BPM_X, DETAIL_LAYER),
        ] {
            let (y, font_size, color) = match column {
                Column::Title => (top - 13.0, 18.0, Color::WHITE),
                _ => (detail_y(row), 14.0, DETAIL_COLOR),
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
    let arrow = images.add(arrow_image());
    for (direction, x) in [(Arrow::Left, LEFT_ARROW_X), (Arrow::Right, RIGHT_ARROW_X)] {
        commands.spawn((
            DespawnOnExit(Screen::List),
            Sprite {
                image: arrow.clone(),
                custom_size: Some(Vec2::splat(ARROW_SIZE)),
                flip_x: matches!(direction, Arrow::Left),
                ..default()
            },
            direction,
            Anchor::CENTER_LEFT,
            // Apart from the column before.
            Transform::from_xyz(x + 3.0, detail_y(SELECTED_ROW), DETAIL_LAYER + 0.5),
            Visibility::Hidden,
        ));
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

/// Middle of the second line of a row.
fn detail_y(row: usize) -> f32 {
    WINDOW_SIZE.y / 2.0 - HEADER_HEIGHT - (row + 1) as f32 * ROW_HEIGHT + 2.0 + DETAIL_HEIGHT / 2.0
}

/// A triangle that points to the right. The fonts of the system may have none.
fn arrow_image() -> Image {
    const SIZE: u32 = 32;
    // Twice the distance from the horizontal line in the middle, which is 0 at the tip.
    let is_inside = |x: u32, y: u32| (2 * y + 1).abs_diff(SIZE) + x < SIZE;
    let pixels = (0..SIZE * SIZE).flat_map(|pixel| [255, 255, 255, if is_inside(pixel % SIZE, pixel / SIZE) { 255 } else { 0 }]);

    Image::new(
        Extent3d {
            width: SIZE,
            height: SIZE,
            ..default()
        },
        TextureDimension::D2,
        pixels.collect(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

fn receive_charts(mut arrivals: ResMut<Arrivals>, mut songs: ResMut<Songs>) {
    let mut arrived = Vec::new();
    let mut is_scanning = true;
    loop {
        match arrivals.0.get().try_recv() {
            Ok(chart) => arrived.push(chart),
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                is_scanning = false;
                break;
            }
        }
    }
    if !arrived.is_empty() {
        songs.add(arrived);
    }
    if songs.is_scanning != is_scanning {
        songs.is_scanning = is_scanning;
    }
}

fn receive_failure(mut choice: ResMut<Choice>) {
    let mut act = choice.loader.stage.lock().expect("a panic ends the game");
    let Act::Failed(error) = &*act else {
        return;
    };
    let error = format!("{error:#}");
    *act = Act::Choosing;
    drop(act);

    error!("{error}");
    choice.error = Some(error);
}

fn handle_input(
    mut events: MessageReader<ListEvent>,
    mut songs: ResMut<Songs>,
    mut search: ResMut<Search>,
    mut choice: ResMut<Choice>,
    snapshot: Option<Res<Snapshot>>,
    mut exit: MessageWriter<AppExit>,
) {
    for event in events.read() {
        choice.error = None;
        match event {
            ListEvent::Input(input) => {
                songs.select(*input, ROW_COUNT);
                if matches!(input, ListInput::Play)
                    && let Some(chart) = songs.selected_chart()
                {
                    // The first song has those of the options.
                    let settings = snapshot.map_or(choice.loader.options.settings, |snapshot| snapshot.settings);
                    choice.loader.play(chart, settings);
                    return;
                }
            }
            ListEvent::Text(text) => search.text.push_str(text),
            ListEvent::Composition(text) => search.composition.clone_from(text),
            ListEvent::Erase => {
                search.text.pop();
            }
            ListEvent::Leave if songs.search().is_empty() => {
                exit.write(AppExit::Success);
                return;
            }
            ListEvent::Leave => {
                *search = Search::default();
                songs.leave_search();
            }
        }
        let text = format!("{}{}", search.text, search.composition);
        if text != songs.search() {
            songs.set_search(text);
        }
    }
}

fn show_search(songs: Res<Songs>, text: Single<(&mut Text2d, &mut TextColor), With<SearchText>>) {
    let (text, mut color) = text.into_inner();
    let (shown, shown_color) = if songs.search().is_empty() {
        ("TYPE TO SEARCH".to_owned(), DETAIL_COLOR)
    } else {
        (format!("{}_", songs.search()), Color::WHITE)
    };
    text.map_unchanged(|text| &mut text.0).set_if_neq(shown);
    color.set_if_neq(TextColor(shown_color));
}

fn show_songs(songs: Res<Songs>, mut cells: Query<(Ref<Cell>, &mut Text2d)>, count: Single<&mut Text2d, (With<CountText>, Without<Cell>)>) {
    for (cell, text) in &mut cells {
        if !songs.is_changed() && !cell.is_added() {
            continue;
        }
        let row = (songs.selected() + cell.row).checked_sub(SELECTED_ROW);
        let shown = row.and_then(|row| songs.row(row)).map(|row| row.text(cell.column));
        text.map_unchanged(|text| &mut text.0).set_if_neq(shown.unwrap_or_default());
    }
    let position = if songs.row_count() == 0 { 0 } else { songs.selected() + 1 };
    let scanning = if songs.is_scanning { "SCANNING...  " } else { "" };
    let order = match songs.order() {
        Order::Name => "BY NAME",
        Order::Difficulty => "BY DIFFICULTY",
    };
    count
        .into_inner()
        .map_unchanged(|text| &mut text.0)
        .set_if_neq(format!("{scanning}{order}  {position} / {}", songs.row_count()));
}

fn show_arrows(songs: Res<Songs>, mut arrows: Query<(&Arrow, &mut Visibility)>) {
    let row = songs.row(songs.selected());
    for (arrow, mut visibility) in &mut arrows {
        let has_more = row.as_ref().is_some_and(|row| match arrow {
            Arrow::Left => row.has_previous(),
            Arrow::Right => row.has_next(),
        });
        visibility.set_if_neq(if has_more { Visibility::Inherited } else { Visibility::Hidden });
    }
}

fn show_status(songs: Res<Songs>, choice: Res<Choice>, text: Single<(&mut Text2d, &mut TextColor), With<StatusText>>) {
    let (text, mut color) = text.into_inner();
    let (shown, shown_color) = match &choice.error {
        Some(error) => (error.as_str(), ERROR_COLOR),
        None if !songs.search().is_empty() && songs.row_count() == 0 => ("Nothing has been found. ESC TO LEAVE THE SEARCH", DETAIL_COLOR),
        None if !songs.search().is_empty() => ("ENTER TO PLAY, ESC TO LEAVE THE SEARCH", DETAIL_COLOR),
        None if !songs.is_scanning && songs.row_count() == 0 => ("There are no charts.", DETAIL_COLOR),
        None => (
            "LEFT AND RIGHT FOR THE DIFFICULTY, F2 FOR THE ORDER, ENTER TO PLAY, ESC TO QUIT",
            DETAIL_COLOR,
        ),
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
