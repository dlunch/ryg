//! The list of songs. Only the rows in view are on the page.

use ryg_app::{Column, ListInput, ListedChart, Order, Songs};
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement, HtmlSelectElement, HtmlTemplateElement, MouseEvent};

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

/// Values of the options in index.html.
const ORDERS: [(&str, Order); 2] = [("name", Order::Name), ("difficulty", Order::Difficulty)];

pub enum Click {
    /// Index of a row.
    Row(usize),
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

    Some(Click::Row(position - 1))
}

pub fn select(songs: &mut Songs, input: ListInput) {
    let page_size = element::<HtmlElement>("songs").client_height() as usize / ROW_HEIGHT;
    match input {
        ListInput::Left | ListInput::Right | ListInput::Order => rearrange(songs, |songs| songs.select(input, page_size)),
        _ => songs.select(input, page_size),
    }
    show_selected(songs);
}

pub fn search(songs: &mut Songs, text: String) {
    rearrange(songs, |songs| songs.set_search(text));
    show_selected(songs);
}

pub fn leave_search(songs: &mut Songs) {
    rearrange(songs, Songs::leave_search);
    show_selected(songs);
}

/// Puts the songs in the order that is chosen on the page.
pub fn change_order(songs: &mut Songs) {
    let value = element::<HtmlSelectElement>("order").value();
    let (_, order) = ORDERS.into_iter().find(|(name, _)| *name == value).expect("there are no other options");
    rearrange(songs, |songs| songs.set_order(order));
    show_selected(songs);
}

pub fn add(songs: &mut Songs, charts: Vec<ListedChart>) {
    rearrange(songs, |songs| songs.add(charts));
}

/// Changes which songs are in which rows without moving the selected one on the screen.
fn rearrange(songs: &mut Songs, change: impl FnOnce(&mut Songs)) {
    let row = songs.selected() as i32;
    change(songs);
    show(songs);

    let moved = songs.selected() as i32 - row;
    if moved != 0 {
        let list = element::<HtmlElement>("songs");
        list.set_scroll_top(list.scroll_top() + moved * ROW_HEIGHT as i32);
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
    let height = format!("{}px", songs.row_count() * ROW_HEIGHT);
    rows.style().set_property("height", &height).expect("heights can be set");

    let first = list.scroll_top() as usize / ROW_HEIGHT;
    let last = (list.scroll_top() + list.client_height()) as usize / ROW_HEIGHT;
    let shown_rows: Vec<_> = (first..=last).filter_map(|position| Some((position, songs.row(position)?))).collect();
    set_child_count(&rows, shown_rows.len());
    for (index, (position, shown)) in shown_rows.into_iter().enumerate() {
        let row = rows.children().item(index as u32).expect("there is one for each");
        let is_selected = position == songs.selected();
        // Tells a screen reader about another chart of the same song too.
        let id = format!("song-{position}-{}", shown.position);
        for (name, value) in [
            ("id", id.as_str()),
            ("style", &format!("top: {}px", position * ROW_HEIGHT)),
            ("aria-posinset", &(position + 1).to_string()),
            ("aria-setsize", &songs.row_count().to_string()),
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
    let position = if songs.row_count() == 0 { 0 } else { songs.selected() + 1 };
    let count = format!("{position} / {}{scanning}", songs.row_count());
    element::<HtmlElement>("count").set_text_content(Some(&count));

    let (order, _) = ORDERS.into_iter().find(|(_, order)| *order == songs.order()).expect("each has an option");
    element::<HtmlSelectElement>("order").set_value(order);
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
