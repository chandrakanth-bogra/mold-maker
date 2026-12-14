//! Browser entry: `start_app("canvas-id")` from index.html. The geometry runs
//! in worker.js, which loads this same wasm and calls `run_job`.

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::app::{parse_script, MoldApp};
use crate::port::web::WorkerPort;

fn download(name: &str, bytes: Vec<u8>) {
    let run = || -> Result<(), JsValue> {
        let arr = js_sys::Uint8Array::from(&bytes[..]);
        let parts = js_sys::Array::of1(&arr);
        let opts = web_sys::BlobPropertyBag::new();
        opts.set_type("model/stl");
        let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob)?;
        let doc = web_sys::window().and_then(|w| w.document()).ok_or("no document")?;
        let a: web_sys::HtmlAnchorElement = doc.create_element("a")?.dyn_into()?;
        a.set_href(&url);
        a.set_download(name);
        a.click();
        web_sys::Url::revoke_object_url(&url)?;
        Ok(())
    };
    if let Err(e) = run() {
        web_sys::console::error_1(&e);
    }
}

#[wasm_bindgen]
pub async fn start_app(canvas_id: &str) -> Result<(), JsValue> {
    console_error_panic_hook::set_once();
    let doc = web_sys::window().and_then(|w| w.document()).ok_or("no document")?;
    let canvas: web_sys::HtmlCanvasElement =
        doc.get_element_by_id(canvas_id).ok_or("no canvas")?.dyn_into()?;
    // "#script=sample pawn;build shell" runs steps on load (demos)
    let script = web_sys::window()
        .and_then(|w| w.location().hash().ok())
        .and_then(|h| h.strip_prefix("#script=").map(|s| js_sys::decode_uri_component(s).ok().and_then(|s| s.as_string()).unwrap_or_default()))
        .and_then(|s| parse_script(&s).ok())
        .unwrap_or_default();
    let options = eframe::WebOptions::default();
    eframe::WebRunner::new()
        .start(
            canvas,
            options,
            Box::new(move |cc| {
                let port = WorkerPort::new(cc.egui_ctx.clone()).map_err(|e| format!("{e:?}"))?;
                Ok(Box::new(
                    MoldApp::new(Box::new(port), Box::new(download), "manifold-3d · WebGPU").with_script(script),
                ))
            }),
        )
        .await
}
