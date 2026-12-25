//! The page that replaces the command line in a browser: lets the player pick files and options, and starts the game.

#![cfg(target_arch = "wasm32")]

mod files;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use bevy::prelude::{App, AppExit, Last, MessageReader, Res};
use ryg_app::Snapshot;
use ryg_chart::Chart;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Document, Event, HtmlElement, HtmlFieldSetElement, HtmlInputElement, HtmlOptionElement, HtmlSelectElement};

use crate::files::PickedFiles;

#[wasm_bindgen(inline_js = "export const painted = () => new Promise((resolve) => requestAnimationFrame(() => setTimeout(resolve)));")]
extern "C" {
    /// Waits until the browser has shown what is on the page now.
    async fn painted();
}

#[derive(Default)]
struct Page {
    files: RefCell<Rc<PickedFiles>>,
    /// The charts in the selected chart file.
    charts: RefCell<Vec<Chart>>,
    /// Counts the selections of a chart file, to tell when a load is about an earlier one.
    selection: Cell<u32>,
}

#[wasm_bindgen(start)]
fn start() {
    ryg_app::init_logging();

    let page = Rc::new(Page::default());
    for (id, other_id) in [("folder", "files"), ("files", "folder")] {
        let page = page.clone();
        listen(id, "change", move |_| {
            element::<HtmlInputElement>(other_id).set_value("");
            pick_files(&page, &element(id));
        });
    }
    listen("chart-file", "change", {
        let page = page.clone();
        move |_| spawn_local(load_charts(page.clone()))
    });
    listen("form", "submit", move |event| {
        event.prevent_default();
        spawn_local(play(page.clone()));
    });

    element::<HtmlFieldSetElement>("controls").set_disabled(false);
    show_status("");
}

fn pick_files(page: &Rc<Page>, input: &HtmlInputElement) {
    let files = input.files().map(|list| PickedFiles::new(&list)).unwrap_or_default();
    set_options("chart-file", files.chart_files().map(|(path, label)| (label, path.to_owned())));
    page.files.replace(Rc::new(files));

    spawn_local(load_charts(page.clone()));
}

async fn load_charts(page: Rc<Page>) {
    let selection = page.selection.get() + 1;
    page.selection.set(selection);
    page.charts.take();
    set_options("chart", []);

    let path = element::<HtmlSelectElement>("chart-file").value();
    if path.is_empty() {
        show_error("There is no chart file (.bms, .bme, .bml, .pms, .ojn, .pak, .vos) among the picked files.");
        return;
    }
    show_status("Reading the song…");
    painted().await;

    let files = page.files.borrow().clone();
    let result = files.load(&path).await;
    if page.selection.get() != selection {
        return;
    }
    match result {
        Ok(charts) => {
            let label = |chart: &Chart| format!("{chart} {} lanes, {} notes", chart.lane_count, chart.notes.len());
            set_options("chart", charts.iter().enumerate().map(|(index, chart)| (label(chart), index.to_string())));
            page.charts.replace(charts);
            show_status("");
        }
        Err(error) => show_error(&format!("{error:#}")),
    }
}

async fn play(page: Rc<Page>) {
    element::<HtmlFieldSetElement>("controls").set_disabled(true);
    show_status("Preparing the song…");
    painted().await;

    match prepare(&page).await {
        Ok(mut app) => {
            show_status("");
            element::<HtmlElement>("setup").set_hidden(true);
            app.add_systems(Last, return_to_setup).run();
        }
        Err(error) => {
            show_error(&format!("{error:#}"));
            enable_controls();
        }
    }
}

async fn prepare(page: &Page) -> anyhow::Result<App> {
    let index = element::<HtmlSelectElement>("chart").selected_index() as usize;
    let chart = page.charts.borrow()[index].clone();
    let soundfont = match element::<HtmlInputElement>("soundfont").files().and_then(|files| files.get(0)) {
        Some(file) => Some(files::read(&file).await?.into()),
        None => None,
    };
    let options = ryg_app::Options {
        autoplay: element::<HtmlInputElement>("autoplay").checked(),
        settings: ryg_app::Settings {
            speed: element::<HtmlInputElement>("speed").value_as_number() as f32,
            volume: element::<HtmlInputElement>("volume").value_as_number() as f32,
        },
        soundfont,
    };

    Ok(ryg_app::app(chart, options)?)
}

fn return_to_setup(mut exits: MessageReader<AppExit>, snapshot: Res<Snapshot>) {
    if exits.read().next().is_none() {
        return;
    }

    if let Ok(Some(canvas)) = document().query_selector("canvas") {
        canvas.remove();
    }
    element::<HtmlInputElement>("speed").set_value_as_number(snapshot.settings.speed.into());
    element::<HtmlInputElement>("volume").set_value_as_number(snapshot.settings.volume.into());
    element::<HtmlElement>("setup").set_hidden(false);
    enable_controls();
}

fn enable_controls() {
    element::<HtmlFieldSetElement>("controls").set_disabled(false);
    // Disabling them has taken the focus away from the button.
    element::<HtmlElement>("play").focus().expect("focusing does not throw");
}

fn show_status(text: &str) {
    element::<HtmlElement>("status").set_text_content(Some(text));
    element::<HtmlElement>("error").set_text_content(None);
}

fn show_error(text: &str) {
    element::<HtmlElement>("status").set_text_content(None);
    element::<HtmlElement>("error").set_text_content(Some(text));
}

/// Replaces the options of a select element by (label, value) pairs.
fn set_options(id: &str, options: impl IntoIterator<Item = (String, String)>) {
    let select = element::<HtmlSelectElement>(id);
    select.set_length(0);
    for (label, value) in options {
        let option = HtmlOptionElement::new_with_text_and_value(&label, &value).expect("option elements can be created");
        select.append_child(&option).expect("select elements take options");
    }
}

fn listen(id: &str, event: &str, handler: impl Fn(Event) + 'static) {
    let handler = Closure::<dyn Fn(Event)>::new(handler).into_js_value();
    element::<HtmlElement>(id)
        .add_event_listener_with_callback(event, handler.unchecked_ref())
        .expect("listeners can be added");
}

fn element<T: JsCast>(id: &str) -> T {
    document()
        .get_element_by_id(id)
        .and_then(|element| element.dyn_into().ok())
        .unwrap_or_else(|| panic!("index.html has no such element: {id}"))
}

fn document() -> Document {
    web_sys::window().and_then(|window| window.document()).expect("this runs in a page")
}
