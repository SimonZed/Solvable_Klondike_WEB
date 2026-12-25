//! The Web Worker program: long calculations, away from the page.
//!
//! The page starts it through the loader script that Trunk writes. It says
//! `READY`, then answers each request it receives, one at a time. The requests
//! and the work itself are in `src/jobs.rs`. Answers are text, except for the
//! music: two arrays of samples, left and right, handed over without a copy. The
//! page stops a worker by terminating it, so there is no message for that.
//!
//! It only makes sense in a browser; a native build does nothing.

#[cfg(target_arch = "wasm32")]
fn main() {
    use solvable_klondike::jobs::{answer, WorkerRequest, READY};
    use wasm_bindgen::{closure::Closure, JsCast, JsValue};
    use web_sys::{DedicatedWorkerGlobalScope, MessageEvent};

    let scope: DedicatedWorkerGlobalScope = js_sys::global().unchecked_into();
    let reply = scope.clone();
    let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
        let request = event.data().as_string().unwrap_or_default();
        let _ = match serde_json::from_str(&request) {
            Ok(WorkerRequest::Music(tune)) => {
                let sides = music(tune);
                let buffers: js_sys::Array = sides.iter().map(|side| side.buffer()).collect();
                let sides: js_sys::Array = sides.iter().collect();
                reply.post_message_with_transfer(&sides, &buffers)
            }
            _ => reply.post_message(&JsValue::from_str(&answer(&request))),
        };
    });
    scope.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    // The worker listens until the page terminates it.
    on_message.forget();
    let _ = scope.post_message(&JsValue::from_str(READY));
}

/// The samples of a piece, for the left and the right side, from -1 to 1.
#[cfg(target_arch = "wasm32")]
fn music(tune: usize) -> [js_sys::Float32Array; 2] {
    use solvable_klondike::{music, tunes::TUNES};

    let samples = music::render(&TUNES[tune.min(TUNES.len() - 1)]);
    [0, 1].map(|side| {
        let side: Vec<f32> =
            samples.iter().skip(side).step_by(2).map(|sample| *sample as f32 / 32_768.0).collect();
        js_sys::Float32Array::from(&side[..])
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("This program only runs in a browser, as a Web Worker.");
}
