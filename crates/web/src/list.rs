//! The list of songs. Only the rows in view are on the page.

use ryg_app::{Column, ListInput, ListedChart, Songs};
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement, HtmlTemplateElement, MouseEvent};

use crate::element;

/// The same as in style.css.
const ROW_HEIGHT: usize = 48;

const COLUMNS: [(&str, Column); 7] = [
    (".title", Column::Title),
    (".artist", Column::Artist),
    (".name", Column::Name),
    (".position", Column::Position),
    (".lanes", Column::Lanes),
    (".notes", Column::Notes),
    (".bpm", Column::Bpm),
];

pub enum Click {
    /// Index of a song.
    Song(usize),
    Arrow(ListInput),
}

/// What the mouse has hit.
pub fn clicked(event: &MouseEvent) -> Option<Click> {
    let target: Element = event.target()?.dyn_into().ok()?;
    for (arrow, input) in [(".previous", ListInput::Left), (".next", ListInput::Right)] {
        if target.matches(arrow).is_ok_and(|is_arrow| is_arrow) {
            return Some(Click::Arrow(input));
        }
    }
    let row = target.closest("[role=option]").ok()??;
    let position: usize = row.get_attribute("aria-posinset")?.parse().ok()?;

    Some(Click::Song(position - 1))
}

pub fn select(songs: &mut Songs, input: ListInput) {
    let page_size = element::<HtmlElement>("songs").client_height() as usize / ROW_HEIGHT;
    songs.select(input, page_size);
    show_selected(songs);
}

/// Adds charts without moving the selected song on the screen.
pub fn add(songs: &mut Songs, charts: Vec<ListedChart>) {
    let selected = songs.selected();
    songs.add(charts);
    show(songs);

    let moved = songs.selected() - selected;
    if moved > 0 {
        let list = element::<HtmlElement>("songs");
        list.set_scroll_top(list.scroll_top() + (moved * ROW_HEIGHT) as i32);
        show(songs);
    }
}

/// Scrolls to the selected song if it is not in view.
pub fn show_selected(songs: &Songs) {
    show(songs);

    let list = element::<HtmlElement>("songs");
    let top = (songs.selected() * ROW_HEIGHT) as i32;
    let highest = top + ROW_HEIGHT as i32 - list.client_height();
    list.set_scroll_top(list.scroll_top().min(top).max(highest));
    show(songs);
}

pub fn show(songs: &Songs) {
    let list = element::<HtmlElement>("songs");
    let rows = element::<HtmlElement>("rows");
    let height = format!("{}px", songs.song_count() * ROW_HEIGHT);
    rows.style().set_property("height", &height).expect("heights can be set");

    let first = list.scroll_top() as usize / ROW_HEIGHT;
    let last = (list.scroll_top() + list.client_height()) as usize / ROW_HEIGHT;
    let shown_rows: Vec<_> = (first..=last).filter_map(|song| Some((song, songs.row(song)?))).collect();
    set_child_count(&rows, shown_rows.len());
    for (index, (song, shown)) in shown_rows.into_iter().enumerate() {
        let row = rows.children().item(index as u32).expect("there is one for each");
        let is_selected = song == songs.selected();
        // Tells a screen reader about another chart of the same song too.
        let id = format!("song-{song}-{}", shown.position);
        for (name, value) in [
            ("id", id.as_str()),
            ("style", &format!("top: {}px", song * ROW_HEIGHT)),
            ("aria-posinset", &(song + 1).to_string()),
            ("aria-setsize", &songs.song_count().to_string()),
            ("aria-selected", if is_selected { "true" } else { "false" }),
        ] {
            row.set_attribute(name, value).expect("the names are valid");
        }
        let part = |selector| row.query_selector(selector).ok().flatten().expect("the row has all parts");
        for (selector, column) in COLUMNS {
            part(selector).set_text_content(Some(&shown.text(column)));
        }
        for (selector, has_more) in [(".previous", shown.has_previous()), (".next", shown.has_next())] {
            part(selector)
                .toggle_attribute_with_force("hidden", !(is_selected && has_more))
                .expect("the name is valid");
        }
        if is_selected {
            list.set_attribute("aria-activedescendant", &id).expect("the name is valid");
        }
    }

    let scanning = if songs.is_scanning { ", reading more…" } else { "" };
    let position = if songs.song_count() == 0 { 0 } else { songs.selected() + 1 };
    let count = format!("{position} / {}{scanning}", songs.song_count());
    element::<HtmlElement>("count").set_text_content(Some(&count));
}

/// Keeps what is there, as a double click needs its element to stay.
fn set_child_count(rows: &HtmlElement, count: usize) {
    while rows.child_element_count() as usize > count {
        rows.last_element_child().expect("there are too many").remove();
    }
    while (rows.child_element_count() as usize) < count {
        let row = element::<HtmlTemplateElement>("row")
            .content()
            .first_element_child()
            .expect("the template has a row");
        let row = row.clone_node_with_deep(true).expect("elements can be cloned");
        rows.append_child(&row).expect("elements can be added");
    }
}
