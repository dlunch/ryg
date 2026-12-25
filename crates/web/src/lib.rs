//! The page that replaces the command line in a browser: lets the player pick files and options, and starts the songs they choose.

#![cfg(target_arch = "wasm32")]

mod files;
mod list;
mod loading;

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    iter, mem,
    path::PathBuf,
    pin::pin,
    rc::Rc,
};

use bevy::prelude::{AppExit, Last, MessageReader, NonSend, Res};
use futures_util::{
    StreamExt,
    future::{self, AbortHandle},
    stream,
};
use js_sys::{Array, Date, Error};
use ryg_app::{Game, ListInput, ListedChart, Snapshot, Songs};
use ryg_vfs::FilePath;
use wasm_bindgen::{convert::FromWasmAbi, prelude::*};
use wasm_bindgen_futures::spawn_local;
use web_sys::{Document, DragEvent, Event, File, HtmlElement, HtmlFieldSetElement, HtmlInputElement, KeyboardEvent, MouseEvent};

use crate::{files::PickedFiles, list::Click};

/// Milliseconds between additions to the list while files are scanned.
const LIST_UPDATE_TIME: f64 = 100.0;

#[wasm_bindgen(module = "/src/page.js")]
extern "C" {
    async fn painted();
    #[wasm_bindgen(js_name = droppedFiles, catch)]
    async fn dropped_files(event: &DragEvent) -> Result<Array, JsValue>;
}

#[derive(Default)]
struct Page {
    /// Replaced by another one to clear it.
    library: RefCell<Rc<Library>>,
    /// Whether a song is loaded or played.
    is_playing: Cell<bool>,
    /// Stops the loading of the song.
    loading: RefCell<Option<AbortHandle>>,
}

/// What the player has added.
#[derive(Default)]
struct Library {
    files: RefCell<Rc<PickedFiles>>,
    songs: RefCell<Songs>,
    /// Paths of the files that are still to be scanned.
    to_scan: RefCell<VecDeque<FilePath>>,
}

#[wasm_bindgen(start)]
fn start() {
    // This runs in the worker that decodes images too, which has no page.
    if web_sys::window().is_none() {
        return;
    }
    ryg_app::init_logging();

    let page = Rc::new(Page::default());
    for id in ["folder", "files"] {
        listen(id, "change", &page, move |page, _: Event| {
            let list = element::<HtmlInputElement>(id).files();
            add_files(page, list.iter().flat_map(files::from_input));
        });
    }
    listen("clear", "click", &page, |page, _: Event| {
        // Its scan ends with the files that are being read.
        page.library.take().to_scan.take();
        for id in ["folder", "files", "search"] {
            element::<HtmlInputElement>(id).set_value("");
        }
        list::change_order(&mut page.library().songs.borrow_mut());
        show_status("");
    });
    listen("form", "submit", &page, |page, event: Event| {
        event.prevent_default();
        spawn_local(play(page.clone()));
    });
    listen_to_list(&page);
    listen("page", "keydown", &page, |page, event: KeyboardEvent| {
        if event.code() == "Escape"
            && let Some(loading) = page.loading.take()
        {
            loading.abort();
        }
    });
    // Without this the browser leaves the page to open what is dropped.
    listen("page", "dragover", &page, |_, event: DragEvent| event.prevent_default());
    listen("page", "drop", &page, |page, event: DragEvent| {
        event.prevent_default();
        let page = page.clone();
        spawn_local(async move {
            match dropped_files(&event).await {
                Ok(files) => add_files(&page, files::from_drop(&files)),
                Err(error) => show_error(&format!("cannot read what was dropped: {}", error.unchecked_into::<Error>().message())),
            }
        });
    });

    element::<HtmlFieldSetElement>("controls").set_disabled(false);
    list::show(&page.library().songs.borrow());
    show_status("");
}

fn listen_to_list(page: &Rc<Page>) {
    listen("songs", "scroll", page, |page, _: Event| list::show(&page.library().songs.borrow()));
    listen("songs", "keydown", page, |page, event: KeyboardEvent| {
        if event.ctrl_key() || event.alt_key() || event.meta_key() {
            return;
        }
        if let Some(input) = ryg_app::for_list(&event.code(), event.repeat()) {
            event.prevent_default();
            list::select(&mut page.library().songs.borrow_mut(), input);
            if matches!(input, ListInput::Play) {
                spawn_local(play(page.clone()));
            }
            return;
        }
        if event.code() == "Escape" {
            leave_search(page);
        } else if event.code() == "Backspace" || event.key().chars().count() == 1 || event.key() == "Process" {
            // Which then gets what is typed. "Process" stands for a key that an input method has taken.
            element::<HtmlInputElement>("search").focus().expect("focusing does not throw");
        }
    });
    listen("search", "input", page, |page, _: Event| {
        let text = element::<HtmlInputElement>("search").value();
        list::search(&mut page.library().songs.borrow_mut(), text);
    });
    listen("search", "keydown", page, |page, event: KeyboardEvent| {
        // An input method has the same keys for its own list.
        if event.is_composing() {
            return;
        }
        if event.code() == "Escape" {
            event.prevent_default();
            leave_search(page);
            return;
        }
        // The other keys of the list move in the text, and Enter submits the form.
        if let Some(input @ (ListInput::Up | ListInput::Down | ListInput::PageUp | ListInput::PageDown | ListInput::Order)) =
            ryg_app::for_list(&event.code(), event.repeat())
        {
            event.prevent_default();
            list::select(&mut page.library().songs.borrow_mut(), input);
        }
    });
    listen("order", "change", page, |page, _: Event| {
        list::change_order(&mut page.library().songs.borrow_mut());
    });
    listen("songs", "click", page, |page, event: MouseEvent| {
        let library = page.library();
        let mut songs = library.songs.borrow_mut();
        match list::clicked(&event) {
            Some(Click::Row(row)) => {
                songs.select_row(row);
                list::show(&songs);
            }
            Some(Click::Arrow(input)) => list::select(&mut songs, input),
            None => {}
        }
    });
    listen("songs", "dblclick", page, |page, event: MouseEvent| {
        if let Some(Click::Row(_)) = list::clicked(&event) {
            spawn_local(play(page.clone()));
        }
    });
}

fn leave_search(page: &Page) {
    element::<HtmlInputElement>("search").set_value("");
    list::leave_search(&mut page.library().songs.borrow_mut());
    element::<HtmlElement>("songs").focus().expect("focusing does not throw");
}

impl Page {
    fn library(&self) -> Rc<Library> {
        self.library.borrow().clone()
    }
}

fn add_files(page: &Rc<Page>, files: impl IntoIterator<Item = (String, File)>) {
    let library = page.library();
    let chart_files = Rc::make_mut(&mut library.files.borrow_mut()).add(files);
    library.to_scan.borrow_mut().extend(chart_files);
    show_status("");

    spawn_local(scan(page.clone()));
}

/// Lists the charts in the files that are to be scanned. Stops when a song is played, as the page has only one thread.
async fn scan(page: Rc<Page>) {
    let library = page.library();
    if mem::replace(&mut library.songs.borrow_mut().is_scanning, true) {
        return;
    }
    let next = || {
        if page.is_playing.get() {
            None
        } else {
            library.to_scan.borrow_mut().pop_front()
        }
    };

    // Files that are added while the last ones are scanned need another round.
    while let Some(first) = next() {
        let paths = iter::once(first).chain(iter::from_fn(next));
        let scans = stream::iter(paths).map(async |path| {
            let files = library.files.borrow().clone();
            let infos = files.scan(&path).await;

            (path, infos)
        });
        let mut scans = pin!(scans.buffer_unordered(files::CONCURRENT_READS));

        let mut charts = Vec::new();
        let mut updated = Date::now();
        while let Some((path, infos)) = scans.next().await {
            match infos {
                Ok(infos) => {
                    let infos = infos.into_iter().enumerate();
                    charts.extend(infos.map(|(index, info)| ListedChart::new(PathBuf::from(path.as_str()), index, info)));
                }
                Err(error) => tracing::warn!("{path} is left out: {error:#}"),
            }
            if Date::now() - updated > LIST_UPDATE_TIME {
                add_charts(&page, &library, mem::take(&mut charts));
                updated = Date::now();
            }
        }
        add_charts(&page, &library, charts);
    }
    library.songs.borrow_mut().is_scanning = false;
    list::show(&page.library().songs.borrow());
}

fn add_charts(page: &Page, library: &Rc<Library>, charts: Vec<ListedChart>) {
    // The player may have cleared the list meanwhile.
    if Rc::ptr_eq(library, &page.library.borrow()) {
        list::add(&mut library.songs.borrow_mut(), charts);
    }
}

async fn play(page: Rc<Page>) {
    let library = page.library();
    let selected = library
        .songs
        .borrow()
        .selected_chart()
        .map(|chart| (chart.file.clone(), chart.index, chart.info.clone()));
    let Some((file, index, info)) = selected else {
        show_error("There is no song in the list. Add files with charts (.bms, .bme, .bml, .pms, .ojn, .pak, .vos).");
        return;
    };
    if page.is_playing.replace(true) {
        return;
    }
    show_status("");
    element::<HtmlFieldSetElement>("controls").set_disabled(true);
    element::<HtmlElement>("setup").set_hidden(true);
    loading::show(&info);

    let files = library.files.borrow().clone();
    let path = FilePath::from(&*file.to_string_lossy());
    let (load, handle) = future::abortable(prepare(&files, &path, index));
    page.loading.replace(Some(handle));
    let result = load.await;
    page.loading.take();
    loading::hide();

    if let Ok(Ok(game)) = result {
        ryg_app::app(game).insert_non_send(page).add_systems(Last, return_to_setup).run();
        return;
    }
    element::<HtmlElement>("setup").set_hidden(false);
    if let Ok(Err(error)) = result {
        show_error(&format!("{error:#}"));
    }
    enable_controls(&page);
}

async fn prepare(files: &PickedFiles, path: &FilePath, index: usize) -> anyhow::Result<Game> {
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

    let chart = files.load(path, index, loading::show_picture).await?;
    // The page stands still while the sounds are decoded.
    painted().await;
    let game = Game::new(chart, &options)?;
    // Hears of an Esc that was pressed meanwhile.
    painted().await;

    Ok(game)
}

fn return_to_setup(mut exits: MessageReader<AppExit>, snapshot: Res<Snapshot>, page: NonSend<Rc<Page>>) {
    if exits.read().next().is_none() {
        return;
    }

    if let Ok(Some(canvas)) = document().query_selector("canvas") {
        canvas.remove();
    }
    element::<HtmlInputElement>("speed").set_value_as_number(snapshot.settings.speed.into());
    element::<HtmlInputElement>("volume").set_value_as_number(snapshot.settings.volume.into());
    element::<HtmlElement>("setup").set_hidden(false);
    enable_controls(&page);
}

/// Lets the player choose again after a song.
fn enable_controls(page: &Rc<Page>) {
    page.is_playing.set(false);
    element::<HtmlFieldSetElement>("controls").set_disabled(false);
    list::show_selected(&page.library().songs.borrow());
    element::<HtmlElement>("songs").focus().expect("focusing does not throw");

    spawn_local(scan(page.clone()));
}

fn show_status(text: &str) {
    element::<HtmlElement>("status").set_text_content(Some(text));
    element::<HtmlElement>("error").set_text_content(None);
}

fn show_error(text: &str) {
    element::<HtmlElement>("status").set_text_content(None);
    element::<HtmlElement>("error").set_text_content(Some(text));
}

fn listen<E: FromWasmAbi + 'static>(id: &str, event: &str, page: &Rc<Page>, handler: impl Fn(&Rc<Page>, E) + 'static) {
    let page = page.clone();
    let handler = Closure::<dyn Fn(E)>::new(move |event| handler(&page, event)).into_js_value();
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
