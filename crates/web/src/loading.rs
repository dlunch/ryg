//! What the page shows of a song while it is loaded. The browser has fonts for titles in any language, unlike the game on its canvas.

use js_sys::{Array, Error, Uint8Array};
use ryg_chart::ChartInfo;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, HtmlElement, HtmlImageElement, Url};

use crate::element;

pub fn show(info: &ChartInfo) {
    for (id, text) in [
        ("loading-title", &info.title),
        ("loading-artist", &info.artist),
        ("loading-chart", &format!("{}  {}K", info.name, info.lane_count)),
    ] {
        element::<HtmlElement>(id).set_text_content(Some(text));
    }
    element::<HtmlElement>("picture").set_hidden(true);
    element::<HtmlElement>("loading").set_hidden(false);
}

pub fn hide() {
    element::<HtmlElement>("loading").set_hidden(true);
    element::<HtmlImageElement>("picture").set_src("");
}

/// Shows the image file with the given contents, once the browser has decoded it.
pub async fn show_picture(contents: &[u8]) {
    let contents = Array::of1(&Uint8Array::from(contents));
    let file = Blob::new_with_u8_array_sequence(&contents).expect("bytes make a blob");
    let picture = element::<HtmlImageElement>("picture");
    let url = Url::create_object_url_with_blob(&file).expect("a blob has a URL");
    picture.set_src(&url);
    let decoded = JsFuture::from(picture.decode()).await;
    Url::revoke_object_url(&url).expect("revoking does not throw");

    match decoded {
        Ok(_) => picture.set_hidden(false),
        Err(error) => tracing::warn!("the picture of the song is left out: {}", error.unchecked_into::<Error>().message()),
    }
}
