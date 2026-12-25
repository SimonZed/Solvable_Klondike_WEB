//! The bank of prepared deals that comes with the site.
//!
//! `examples/gen_bank.rs` writes it: one file per draw mode and level in
//! `assets/deals`, and `index.json`, the numbers of all these deals. The index is
//! part of the program, so the game always knows how many deals are left. A file
//! of deals, which holds their solutions, is only fetched when its level is
//! wanted, and its deals then join the pool. If it cannot be fetched, the pool
//! goes on without it and the next request tries again.

use std::sync::OnceLock;

use crate::pool::{Pool, PoolItem};
use crate::state::DRAW_ONE;

const INDEX: &str = include_str!("../assets/deals/index.json");

fn slot(draw: u8, level: u8) -> (usize, usize) {
    (usize::from(draw != DRAW_ONE), usize::from(level.clamp(1, 5) - 1))
}

/// The numbers of the bank deals of a draw mode and level.
pub fn numbers(draw: u8, level: u8) -> &'static [u64] {
    static NUMBERS: OnceLock<[[Vec<u64>; 5]; 2]> = OnceLock::new();
    let (mode, level) = slot(draw, level);
    &NUMBERS.get_or_init(|| serde_json::from_str(INDEX).unwrap_or_default())[mode][level]
}

/// Where a file of deals is on the site.
fn path(draw: u8, level: u8) -> String {
    let (mode, level) = slot(draw, level);
    format!("deals/draw{}-level{}.json", [1, 3][mode], level + 1)
}

#[derive(Default)]
enum File {
    #[default]
    NotAsked,
    Loading(fetch::Fetch),
    Loaded,
}

/// Which files of the bank are in the pool.
#[derive(Default)]
pub struct Bank {
    files: [[File; 5]; 2],
}

impl Bank {
    /// Fetch the deals of a level, unless they are there or on their way.
    /// `wake` is called when they arrive.
    pub fn want(&mut self, draw: u8, level: u8, wake: impl Fn() + 'static) {
        let (mode, at) = slot(draw, level);
        let file = &mut self.files[mode][at];
        if matches!(file, File::NotAsked) {
            *file = File::Loading(fetch::Fetch::start(&path(draw, level), wake));
        }
    }

    pub fn is_loading(&self, draw: u8, level: u8) -> bool {
        let (mode, at) = slot(draw, level);
        matches!(self.files[mode][at], File::Loading(_))
    }

    /// Put the deals that have arrived in the pool.
    pub fn deliver(&mut self, pool: &mut Pool) {
        for file in self.files.iter_mut().flatten() {
            let File::Loading(fetch) = file else { continue };
            let Some(text) = fetch.answer() else { continue };
            let items = text.and_then(|text| serde_json::from_str::<Vec<PoolItem>>(&text).ok());
            *file = match items {
                Some(items) => {
                    pool.add_bank(items);
                    File::Loaded
                }
                None => File::NotAsked,
            };
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod fetch {
    use std::cell::RefCell;
    use std::rc::Rc;

    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::{spawn_local, JsFuture};

    pub struct Fetch {
        slot: Rc<RefCell<Option<Option<String>>>>,
    }

    impl Fetch {
        pub fn start(path: &str, wake: impl Fn() + 'static) -> Self {
            let slot = Rc::new(RefCell::new(None));
            let (answer, path) = (slot.clone(), path.to_string());
            spawn_local(async move {
                *answer.borrow_mut() = Some(text(&path).await.ok().flatten());
                wake();
            });
            Self { slot }
        }

        /// Nothing while it is on its way, then the text or its absence.
        pub fn answer(&self) -> Option<Option<String>> {
            self.slot.borrow_mut().take()
        }
    }

    async fn text(path: &str) -> Result<Option<String>, JsValue> {
        let window = web_sys::window().ok_or(JsValue::NULL)?;
        let response: web_sys::Response =
            JsFuture::from(window.fetch_with_str(path)).await?.dyn_into()?;
        if !response.ok() {
            return Ok(None);
        }
        Ok(JsFuture::from(response.text()?).await?.as_string())
    }
}

/// A native build, used by the tests, reads the files of the project.
#[cfg(not(target_arch = "wasm32"))]
mod fetch {
    pub struct Fetch {
        text: Option<String>,
    }

    impl Fetch {
        pub fn start(path: &str, _wake: impl Fn() + 'static) -> Self {
            let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");
            Self { text: std::fs::read_to_string(format!("{folder}/{path}")).ok() }
        }

        pub fn answer(&self) -> Option<Option<String>> {
            Some(self.text.clone())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::DRAW_THREE;
    use std::collections::HashSet;

    /// Replays every solution of the bank to a win.
    #[test]
    fn every_deal_of_the_bank_can_be_won() {
        let mut seen = HashSet::new();
        for draw in [DRAW_ONE, DRAW_THREE] {
            for level in 1..=5 {
                let text = fetch::Fetch::start(&path(draw, level), || ()).answer().unwrap();
                let items: Vec<PoolItem> = serde_json::from_str(&text.unwrap()).unwrap();
                assert_eq!(items.len(), 250);
                let listed: Vec<u64> = items.iter().map(|item| item.number).collect();
                assert_eq!(listed, numbers(draw, level));
                for item in items {
                    assert!((item.draw, item.level) == (draw, level) && item.verify());
                    assert!(seen.insert((item.number, item.draw)));
                }
            }
        }
        assert_eq!(seen.len(), 2_500);
    }

    #[test]
    fn a_delivered_level_joins_the_pool_without_its_won_deals() {
        let mut pool = Pool::default();
        pool.import_starter();
        let before = pool.remaining(DRAW_ONE, 2);
        let won = numbers(DRAW_ONE, 2)[0];
        assert!(pool.mark_won(won, DRAW_ONE));
        assert_eq!(pool.remaining(DRAW_ONE, 2), before - 1);

        let mut bank = Bank::default();
        bank.want(DRAW_ONE, 2, || ());
        assert!(bank.is_loading(DRAW_ONE, 2));
        bank.deliver(&mut pool);
        assert!(!bank.is_loading(DRAW_ONE, 2));
        assert!(!pool.contains(won, DRAW_ONE));
        // The same deals are counted, now that their solutions are there.
        assert_eq!(pool.remaining(DRAW_ONE, 2), before - 1);
        assert_eq!(pool.count(DRAW_ONE, 2), before - 1);
    }
}
