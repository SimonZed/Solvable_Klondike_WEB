//! Long work done away from the interface: checking a deal the player asked for,
//! finding out whether a position can still be won, and preparing the music.
//!
//! In a browser the work runs in a Web Worker, a separate copy of the program
//! (`src/bin/worker.rs`) that shares no memory with the page. Requests and
//! answers travel as JSON text, except the music, which travels as numbers. The
//! worker says `READY` once it can listen; only then is the request sent,
//! because an earlier message would be lost.
//!
//! In a native build, used by the tests, the same work runs in a thread.
//!
//! A `Helper` does one job at a time. Dropping it, or giving it another job
//! before it answers, cancels the job. In a browser that stops the worker at
//! once; a native thread finishes, and its answer is ignored.

use std::sync::atomic::AtomicBool;

use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::deal_request::{create_deal, DealRequest};
use crate::deals::Deal;
use crate::moves::{encode_solution, replay};
use crate::outlook::{analyse, Outlook, MAX_POSITIONS};
use crate::solver::{solve, SolveConfig};
use crate::state::State;

/// The first message of a worker.
pub const READY: &str = "ready";

const STOPPED: &str = "The verifier stopped unexpectedly.";

/// What the page can ask of a worker.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum WorkerRequest {
    /// Answered with a `DealOutcome`.
    Deal(DealRequest),
    /// Can this position still be won? Answered with an `Outlook`.
    Outlook(State),
    /// Prepare a piece of music, by its place in `TUNES`. Answered with two
    /// arrays of samples, left and right, not with text.
    Music(usize),
    /// Solve one numbered deal with a limit in positions only, so that the
    /// answer does not depend on the speed of the machine. Used by the tests
    /// that compare the browser with the native build.
    Solve { number: u64, draw: u8, max_nodes: usize },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolveReport {
    pub number: u64,
    pub draw: u8,
    pub expanded: usize,
    pub exhausted: bool,
    /// The solution, when one was found and replays to a win.
    pub solution: Option<String>,
}

pub fn solve_report(number: u64, draw: u8, max_nodes: usize) -> Result<SolveReport, String> {
    let state = Deal::numbered(number, draw)?.initial_state()?;
    let result = solve(&state, SolveConfig { max_nodes, max_ms: u128::MAX });
    if let Some(moves) = &result.solution {
        replay(&state, moves)?;
    }
    Ok(SolveReport {
        number,
        draw: state.draw,
        expanded: result.expanded,
        exhausted: result.exhausted,
        solution: result.solution.map(|moves| encode_solution(&moves)),
    })
}

/// The answer to a request, both as JSON.
pub fn answer(request: &str) -> String {
    let text = match serde_json::from_str(request) {
        Ok(WorkerRequest::Deal(request)) => serde_json::to_string(&create_deal(request)),
        Ok(WorkerRequest::Solve { number, draw, max_nodes }) => {
            serde_json::to_string(&solve_report(number, draw, max_nodes))
        }
        Ok(WorkerRequest::Outlook(state)) => {
            let outlook = analyse(&state, MAX_POSITIONS, &AtomicBool::new(false));
            serde_json::to_string(&Ok::<_, String>(outlook.unwrap_or(Outlook::Uncertain)))
        }
        Ok(WorkerRequest::Music(_)) => serde_json::to_string(&Err::<(), _>("Not a text answer.")),
        Err(error) => serde_json::to_string(&Err::<(), _>(error.to_string())),
    };
    text.unwrap_or_else(|_| format!("{{\"Err\":\"{STOPPED}\"}}"))
}

/// Does one job at a time, away from the interface.
#[derive(Default)]
pub struct Helper {
    running: Option<running::Running>,
    /// A worker that has answered, kept to answer again without starting anew.
    idle: Option<running::Running>,
}

impl Helper {
    /// Start a job; the one in progress, if any, is cancelled. `wake` is called
    /// when the answer is there.
    pub fn ask(&mut self, request: &WorkerRequest, wake: impl Fn() + Clone + Send + 'static) {
        let text = serde_json::to_string(request).unwrap_or_default();
        self.running = None;
        self.running = Some(running::Running::start(self.idle.take(), text, wake));
    }

    pub fn is_busy(&self) -> bool {
        self.running.is_some()
    }

    /// Stop the job in progress.
    pub fn cancel(&mut self) {
        self.running = None;
    }

    /// The answer, once, when it is there.
    pub fn answer<T: DeserializeOwned>(&mut self) -> Option<Result<T, String>> {
        let text = self.running.as_ref()?.answer()?;
        let running = self.running.take();
        match text.map(|text| serde_json::from_str(&text)) {
            Some(Ok(answer)) => {
                self.idle = running;
                Some(answer)
            }
            // The worker crashed or made no sense: the next job gets a new one.
            _ => Some(Err(STOPPED.into())),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod running {
    use std::sync::mpsc::{self, Receiver, TryRecvError};

    pub struct Running {
        rx: Receiver<String>,
    }

    impl Running {
        pub fn start(_idle: Option<Self>, text: String, wake: impl Fn() + Send + 'static) -> Self {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(super::answer(&text));
                wake();
            });
            Self { rx }
        }

        /// Nothing while the work goes on; then the answer, or its absence when
        /// the work crashed.
        pub fn answer(&self) -> Option<Option<String>> {
            match self.rx.try_recv() {
                Ok(text) => Some(Some(text)),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(None),
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod running {
    use std::cell::RefCell;
    use std::rc::Rc;

    use wasm_bindgen::JsValue;

    use super::web::WebWorker;

    pub struct Running {
        worker: WebWorker,
        slot: Rc<RefCell<Option<Option<String>>>>,
    }

    impl Running {
        pub fn start(idle: Option<Self>, text: String, wake: impl Fn() + Clone + 'static) -> Self {
            let slot = Rc::new(RefCell::new(None));
            let answer = slot.clone();
            let on_answer = move |value: Option<JsValue>| {
                *answer.borrow_mut() = Some(value.and_then(|value| value.as_string()));
                wake();
            };
            let worker = match idle {
                Some(idle) => idle.worker.again(text, on_answer),
                None => WebWorker::start(text, on_answer),
            };
            Self { worker, slot }
        }

        pub fn answer(&self) -> Option<Option<String>> {
            self.slot.borrow_mut().take()
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub mod web {
    //! A Web Worker, seen from the page.

    use wasm_bindgen::{closure::Closure, JsCast, JsValue};
    use web_sys::{Event, MessageEvent, Worker};

    use super::READY;

    /// The script that Trunk writes next to the page for `src/bin/worker.rs`.
    const SCRIPT: &str = "./worker_loader.js";

    /// Stops when it is dropped.
    pub struct WebWorker {
        worker: Option<Worker>,
        // The worker calls these for as long as it lives.
        _on_message: Closure<dyn FnMut(MessageEvent)>,
        _on_error: Closure<dyn FnMut(Event)>,
    }

    impl WebWorker {
        /// Start a worker and give it a request. `on_answer` gets its answer, or
        /// nothing when the worker cannot start or crashes.
        pub fn start(request: String, on_answer: impl FnMut(Option<JsValue>) + Clone + 'static) -> Self {
            Self::listen(Worker::new(SCRIPT).ok(), request, false, on_answer)
        }

        /// Give another request to a worker that has answered the last one.
        pub fn again(
            mut self,
            request: String,
            on_answer: impl FnMut(Option<JsValue>) + Clone + 'static,
        ) -> Self {
            Self::listen(self.worker.take(), request, true, on_answer)
        }

        fn listen(
            worker: Option<Worker>,
            request: String,
            ready: bool,
            mut on_answer: impl FnMut(Option<JsValue>) + Clone + 'static,
        ) -> Self {
            let send = |worker: &Worker, request: &str| {
                let _ = worker.post_message(&JsValue::from_str(request));
            };
            if ready {
                if let Some(worker) = &worker {
                    send(worker, &request);
                }
            }
            let (target, mut answered) = (worker.clone(), on_answer.clone());
            let on_message = Closure::new(move |event: MessageEvent| {
                let message = event.data();
                if message.as_string().as_deref() != Some(READY) {
                    answered(Some(message));
                } else if let Some(worker) = &target {
                    send(worker, &request);
                }
            });
            let mut failed = on_answer.clone();
            let on_error = Closure::new(move |_: Event| failed(None));
            match &worker {
                Some(worker) => {
                    worker.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
                    worker.set_onerror(Some(on_error.as_ref().unchecked_ref()));
                }
                None => on_answer(None),
            }
            Self { worker, _on_message: on_message, _on_error: on_error }
        }
    }

    impl Drop for WebWorker {
        fn drop(&mut self) {
            if let Some(worker) = &self.worker {
                worker.set_onmessage(None);
                worker.set_onerror(None);
                worker.terminate();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deal_request::DealOutcome;

    #[test]
    fn a_request_and_its_answer_survive_the_trip_as_text() {
        let request = WorkerRequest::Solve { number: 1, draw: 1, max_nodes: 200_000 };
        let text = answer(&serde_json::to_string(&request).unwrap());
        let report: Result<SolveReport, String> = serde_json::from_str(&text).unwrap();
        assert_eq!(report, solve_report(1, 1, 200_000));

        let request = WorkerRequest::Deal(DealRequest::Number { number: 1, draw: 1 });
        let text = answer(&serde_json::to_string(&request).unwrap());
        let outcome: Result<DealOutcome, String> = serde_json::from_str(&text).unwrap();
        let outcome = outcome.unwrap();
        assert!(outcome.item.verify() && outcome.item.state().unwrap() == outcome.state);

        let state = outcome.state;
        let text = answer(&serde_json::to_string(&WorkerRequest::Outlook(state)).unwrap());
        let outlook: Result<Outlook, String> = serde_json::from_str(&text).unwrap();
        assert_eq!(outlook, Ok(Outlook::Winnable));

        let refused: Result<DealOutcome, String> = serde_json::from_str(&answer("?")).unwrap();
        assert!(refused.is_err());
    }
}
