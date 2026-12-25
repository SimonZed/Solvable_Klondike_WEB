//! Plays the background music in a browser, with the Web Audio functions.
//!
//! A Web Worker prepares the piece, which takes a few seconds, and hands its
//! samples over; the browser then plays them in a loop. A browser refuses any
//! sound before the player's first click or key, so nothing starts before that.
//!
//! Turning the music off and on again goes on from the same place. Another piece
//! starts from its beginning, and replaces the last one in memory. When anything
//! about the sound fails, the game stays silent.
//!
//! It has the same functions as `audio.rs`, which the native build uses.

use std::cell::RefCell;
use std::rc::Rc;

use eframe::egui;
use wasm_bindgen::prelude::*;
use web_sys::{AudioBuffer, AudioBufferSourceNode, AudioContext, AudioContextState, GainNode};

use solvable_klondike::jobs::{web::WebWorker, WorkerRequest};
use solvable_klondike::music::SAMPLE_RATE;

/// Kept low: the music stays behind the game.
const VOLUME: f32 = 0.22;
/// A sudden start or stop would click.
const FADE: f64 = 0.6;

#[wasm_bindgen]
extern "C" {
    /// `AudioBuffer`, for a copy that does not go through the program's memory.
    type Samples;
    #[wasm_bindgen(method, catch, js_name = copyToChannel)]
    fn copy_to_channel(
        this: &Samples,
        source: &js_sys::Float32Array,
        channel: u32,
    ) -> Result<(), JsValue>;
}

/// What the worker answered: the two sides of the piece, or a failure.
type Answer = Rc<RefCell<Option<Option<JsValue>>>>;

struct Preparing {
    tune: usize,
    answer: Answer,
    _worker: WebWorker,
}

struct Piece {
    tune: usize,
    buffer: AudioBuffer,
    /// Where to go on, in seconds from the beginning.
    place: f64,
}

struct Playing {
    source: AudioBufferSourceNode,
    volume: GainNode,
    /// The clock of the sound when the piece would have been at its beginning.
    beginning: f64,
}

pub struct Music {
    ctx: egui::Context,
    sound: Option<AudioContext>,
    preparing: Option<Preparing>,
    piece: Option<Piece>,
    playing: Option<Playing>,
    /// A piece that could not be prepared or played: it is not tried again.
    failed: Option<usize>,
}

impl Music {
    pub fn new(ctx: &egui::Context) -> Self {
        Self {
            ctx: ctx.clone(),
            sound: None,
            preparing: None,
            piece: None,
            playing: None,
            failed: None,
        }
    }

    /// Called at each frame with the player's choice, as a place in `TUNES`.
    pub fn set(&mut self, choice: Option<usize>) {
        self.receive();
        if self.playing.is_some() && choice != self.piece.as_ref().map(|piece| piece.tune) {
            self.stop();
        }
        let Some(tune) = choice else {
            self.preparing = None;
            self.failed = None;
            return;
        };
        if self.failed == Some(tune) {
            return;
        }
        if self.piece.as_ref().is_some_and(|piece| piece.tune == tune) {
            self.preparing = None;
        } else if self.preparing.as_ref().is_none_or(|preparing| preparing.tune != tune) {
            self.piece = None;
            self.prepare(tune);
        }
        self.allow();
        if self.playing.is_none() && self.start().is_err() {
            self.failed = Some(tune);
        }
    }

    fn prepare(&mut self, tune: usize) {
        let answer = Answer::default();
        let (slot, ctx) = (answer.clone(), self.ctx.clone());
        let request = serde_json::to_string(&WorkerRequest::Music(tune)).unwrap_or_default();
        let worker = WebWorker::start(request, move |samples| {
            *slot.borrow_mut() = Some(samples);
            ctx.request_repaint();
        });
        self.preparing = Some(Preparing { tune, answer, _worker: worker });
    }

    fn receive(&mut self) {
        let Some(preparing) = &self.preparing else { return };
        let Some(answer) = preparing.answer.borrow_mut().take() else { return };
        let tune = preparing.tune;
        self.preparing = None;
        match answer.and_then(|sides| load(&sides).ok()) {
            Some(buffer) => self.piece = Some(Piece { tune, buffer, place: 0.0 }),
            None => self.failed = Some(tune),
        }
    }

    /// Open the sound on the player's first click or key, and again if the
    /// browser paused it.
    fn allow(&mut self) {
        let acted = self.ctx.input(|input| {
            input.pointer.any_pressed()
                || input.pointer.any_released()
                || input.events.iter().any(|event| matches!(event, egui::Event::Key { .. }))
        });
        if !acted {
            return;
        }
        if self.sound.is_none() {
            self.sound = AudioContext::new().ok();
        }
        if let Some(sound) = &self.sound {
            if sound.state() == AudioContextState::Suspended {
                let _ = sound.resume();
            }
        }
    }

    fn start(&mut self) -> Result<(), JsValue> {
        let (Some(sound), Some(piece)) = (&self.sound, &self.piece) else {
            return Ok(());
        };
        let now = sound.current_time();
        let volume = sound.create_gain()?;
        volume.gain().set_value_at_time(0.0, now)?;
        volume.gain().linear_ramp_to_value_at_time(VOLUME, now + FADE)?;
        volume.connect_with_audio_node(&sound.destination())?;
        let source = sound.create_buffer_source()?;
        source.set_buffer(Some(&piece.buffer));
        source.set_loop(true);
        source.connect_with_audio_node(&volume)?;
        source.start_with_when_and_grain_offset(now, piece.place)?;
        self.playing = Some(Playing { source, volume, beginning: now - piece.place });
        Ok(())
    }

    fn stop(&mut self) {
        let (Some(sound), Some(playing)) = (&self.sound, self.playing.take()) else { return };
        let now = sound.current_time();
        if let Some(piece) = &mut self.piece {
            piece.place = (now - playing.beginning) % piece.buffer.duration();
        }
        let gain = playing.volume.gain();
        let _ = gain.cancel_scheduled_values(now);
        let _ = gain.set_value_at_time(gain.value(), now);
        let _ = gain.linear_ramp_to_value_at_time(0.0, now + FADE);
        #[allow(deprecated)]
        let _ = playing.source.stop_with_when(now + FADE);
    }
}

fn load(sides: &JsValue) -> Result<AudioBuffer, JsValue> {
    let sides: Vec<js_sys::Float32Array> = js_sys::Array::from(sides)
        .iter()
        .map(|side| side.dyn_into())
        .collect::<Result<_, _>>()?;
    let length = sides.first().ok_or(JsValue::NULL)?.length();
    let options = web_sys::AudioBufferOptions::new(length, SAMPLE_RATE as f32);
    options.set_number_of_channels(sides.len() as u32);
    let buffer = AudioBuffer::new(&options)?;
    for (channel, side) in (0..).zip(&sides) {
        buffer.unchecked_ref::<Samples>().copy_to_channel(side, channel)?;
    }
    Ok(buffer)
}
