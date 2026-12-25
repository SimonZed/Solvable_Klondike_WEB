//! The verified deal pool and its list of won deals.
//!
//! The pool starts with the starter pack, which is part of the program. The
//! deals of the bank (`bank.rs`) join it when their level is wanted, and so do
//! the deals the player asks for. Every one of them comes with a solution found
//! by the solver and replayed to a win, so a deal can be verified again
//! instantly when it is offered.
//!
//! A deal leaves the pool when the player wins it, and only then: starting,
//! losing, abandoning or restarting a deal keeps it available. (An item whose
//! stored solution no longer replays is also dropped, as a safety check.) Won
//! deals are remembered by number and draw mode, and never come back, whether
//! from the starter pack, from the bank or from a request by number. The same
//! number in the other draw mode is a different deal and is not affected.
//!
//! `reset` forgets the won deals and the added ones.
//!
//! Only the list of won deals and the deals the player added are stored; the
//! rest comes with the site.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use web_time::{SystemTime, UNIX_EPOCH};

use crate::bank;
use crate::deals::{seed_from_number, Deal};
use crate::difficulty::{self, Difficulty};
use crate::moves::{decode_solution, encode_solution, replay, Move};
use crate::solver::{solve, SolveConfig};
use crate::state::{normalize_draw, State};
use crate::storage;

pub const STARTER_JSON: &str = include_str!("starter_deals.json");

/// The `source` of the deals that come with the site and are not stored.
const SITE_SOURCES: [&str; 2] = ["starter", "bank"];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PoolItem {
    pub number: u64,
    pub draw: u8,
    pub level: u8,
    pub score: u32,
    pub expanded: u32,
    pub solution_length: u32,
    pub solution: String,
    #[serde(default)]
    pub source: String,
}

impl PoolItem {
    pub fn moves(&self) -> Result<Vec<Move>, String> {
        decode_solution(&self.solution)
    }

    pub fn state(&self) -> Result<State, String> {
        Deal::numbered(self.number, self.draw)?.initial_state()
    }

    /// Replay the stored solution; this is the last check before offering it.
    pub fn verify(&self) -> bool {
        match (self.state(), self.moves()) {
            (Ok(state), Ok(moves)) => {
                !moves.is_empty() && replay(&state, &moves).is_ok()
            }
            _ => false,
        }
    }

    pub fn difficulty(&self) -> Difficulty {
        Difficulty {
            score: self.score,
            level: self.level.max(1).min(5),
        }
    }

    pub fn label(&self) -> String {
        format!("Solvable deal #{}", self.number)
    }
}

/// A deal the player has won. The draw mode is part of its identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WonDeal {
    pub number: u64,
    pub draw: u8,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Pool {
    #[serde(default)]
    pub items: Vec<PoolItem>,
    /// Deals already won; they never return to `items`.
    #[serde(default)]
    pub won: Vec<WonDeal>,
}

impl Pool {
    pub fn load_or_default() -> Self {
        let mut pool: Pool = storage::load(storage::POOL, |_| true).unwrap_or_default();
        pool.items.retain(|item| item.verify());
        pool.import_starter();
        pool
    }

    /// Store the won deals and the deals the player added.
    pub fn save(&self) {
        let added = self
            .items
            .iter()
            .filter(|item| !SITE_SOURCES.contains(&item.source.as_str()))
            .cloned()
            .collect();
        storage::save(storage::POOL, &Pool { items: added, won: self.won.clone() });
    }

    pub fn import_starter(&mut self) {
        let mut starter: Vec<PoolItem> = serde_json::from_str(STARTER_JSON).unwrap_or_default();
        starter.retain(|item| item.verify());
        for item in starter {
            self.insert(item);
        }
    }

    /// Add deals of the bank. Their solutions were replayed when the bank was
    /// made, and each one is again when it is offered, so not all at once here.
    pub fn add_bank(&mut self, items: Vec<PoolItem>) {
        let known = self.known();
        self.items
            .extend(items.into_iter().filter(|item| !known.contains(&(item.number, item.draw))));
    }

    /// The deals that are in the pool or already won.
    fn known(&self) -> HashSet<(u64, u8)> {
        let here = self.items.iter().map(|item| (item.number, item.draw));
        here.chain(self.won.iter().map(|deal| (deal.number, deal.draw))).collect()
    }

    /// Go back to the pool of a first visit: starter deals only and no won deals.
    pub fn reset(&mut self) {
        *self = Pool::default();
        self.import_starter();
    }

    pub fn contains(&self, number: u64, draw: u8) -> bool {
        self.items
            .iter()
            .any(|item| item.number == number && item.draw == normalize_draw(draw))
    }

    pub fn remove(&mut self, number: u64, draw: u8) {
        let draw = normalize_draw(draw);
        self.items
            .retain(|item| !(item.number == number && item.draw == draw));
    }

    pub fn is_won(&self, number: u64, draw: u8) -> bool {
        let draw = normalize_draw(draw);
        self.won
            .iter()
            .any(|deal| deal.number == number && deal.draw == draw)
    }

    /// Record a won deal and take it out of the pool. Returns false, and
    /// changes nothing, when the win was already recorded.
    pub fn mark_won(&mut self, number: u64, draw: u8) -> bool {
        if self.is_won(number, draw) {
            return false;
        }
        self.won.push(WonDeal {
            number,
            draw: normalize_draw(draw),
        });
        self.remove(number, draw);
        true
    }

    /// Add a deal whose solution replays. A deal already in the pool, or
    /// already won, is refused.
    pub fn insert(&mut self, item: PoolItem) -> bool {
        if self.is_won(item.number, item.draw) {
            return false;
        }
        if !item.verify() {
            return false;
        }
        if self.contains(item.number, item.draw) {
            return false;
        }
        self.items.push(item);
        true
    }

    pub fn count(&self, draw: u8, level: u8) -> usize {
        let draw = normalize_draw(draw);
        self.items
            .iter()
            .filter(|item| item.draw == draw && item.level == level)
            .count()
    }

    /// The deals of a level that can still be played: those of the pool, and
    /// those of the bank that have not been fetched yet.
    pub fn remaining(&self, draw: u8, level: u8) -> usize {
        let known = self.known();
        let unfetched = bank::numbers(draw, level)
            .iter()
            .filter(|number| !known.contains(&(**number, normalize_draw(draw))))
            .count();
        self.count(draw, level) + unfetched
    }

    /// A deal of this level, the next one each time `cursor` grows.
    pub fn pick(&self, draw: u8, level: u8, cursor: usize) -> Option<PoolItem> {
        let draw = normalize_draw(draw);
        let mut matches: Vec<&PoolItem> = self
            .items
            .iter()
            .filter(|item| item.draw == draw && item.level == level)
            .collect();
        if matches.is_empty() {
            return None;
        }
        matches.sort_by_key(|item| item.score);
        Some(matches[cursor % matches.len()].clone())
    }

}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Verify an arbitrary state and return a pool item when a solution is found.
pub fn verify_state(
    state: &State,
    number: u64,
    config: SolveConfig,
) -> Result<PoolItem, String> {
    let result = solve(state, config);
    let moves = result
        .solution
        .ok_or_else(|| "No solution found within the search budget.".to_string())?;
    replay(state, &moves)?;
    let difficulty = difficulty::score(state, result.expanded, moves.len());
    Ok(PoolItem {
        number,
        draw: state.draw,
        level: difficulty.level,
        score: difficulty.score,
        expanded: result.expanded.min(u32::MAX as usize) as u32,
        solution_length: moves.len() as u32,
        solution: encode_solution(&moves),
        source: "single".into(),
    })
}

/// Seed of a numbered pool deal, kept here so other modules do not need to
/// know how numbering is derived.
pub fn seed_for(item: &PoolItem) -> u64 {
    seed_from_number(item.number)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{DRAW_ONE, DRAW_THREE};

    #[test]
    fn starter_deals_are_solvable() {
        let items: Vec<PoolItem> = serde_json::from_str(STARTER_JSON).unwrap();
        assert!(!items.is_empty(), "starter deals must be present");
        for item in items.iter().take(8) {
            assert!(item.verify(), "starter deal {} must replay", item.number);
        }
    }

    fn starter_items() -> Vec<PoolItem> {
        serde_json::from_str(STARTER_JSON).unwrap()
    }

    #[test]
    fn winning_removes_the_deal_and_records_it_once() {
        let mut pool = Pool::default();
        pool.import_starter();
        let total = pool.items.len();
        let item = pool.items[0].clone();

        assert!(pool.mark_won(item.number, item.draw));
        assert!(!pool.contains(item.number, item.draw));
        assert_eq!(pool.items.len(), total - 1);

        assert!(!pool.mark_won(item.number, item.draw));
        assert_eq!(pool.won.len(), 1);
        assert_eq!(pool.items.len(), total - 1);
    }

    #[test]
    fn a_won_starter_deal_does_not_come_back_after_a_reload() {
        let mut pool = Pool::default();
        pool.import_starter();
        let total = pool.items.len();
        let item = pool.items[0].clone();
        pool.mark_won(item.number, item.draw);

        // A deal the player asked for by number is stored too.
        let mut added = pool.items[0].clone();
        pool.remove(added.number, added.draw);
        added.source = "number".into();
        assert!(pool.insert(added.clone()));

        pool.save();
        let stored: Pool = storage::load(storage::POOL, |_| true).unwrap();
        assert_eq!((stored.items.len(), stored.won.len()), (1, 1));
        let reloaded = Pool::load_or_default();
        assert!(reloaded.contains(added.number, added.draw));
        assert!(reloaded.is_won(item.number, item.draw));
        assert!(!reloaded.contains(item.number, item.draw));
        assert_eq!(reloaded.items.len(), total - 1);
    }

    #[test]
    fn insert_refuses_a_won_deal() {
        let item = starter_items().remove(0);
        let mut pool = Pool::default();
        assert!(pool.mark_won(item.number, item.draw));
        assert!(!pool.insert(item));
        assert_eq!(pool.items.len(), 0);
    }

    #[test]
    fn winning_in_one_draw_mode_leaves_the_other_alone() {
        let item = starter_items().remove(0);
        let other = if item.draw == DRAW_ONE { DRAW_THREE } else { DRAW_ONE };
        let mut pool = Pool::default();
        assert!(pool.insert(item.clone()));
        assert!(pool.mark_won(item.number, other));
        assert!(pool.contains(item.number, item.draw));
        assert!(!pool.is_won(item.number, item.draw));
    }

    #[test]
    fn a_pool_saved_without_won_deals_still_loads() {
        let item = serde_json::to_string(&starter_items()[0]).unwrap();
        let pool: Pool = serde_json::from_str(&format!(r#"{{"items":[{item}]}}"#)).unwrap();
        assert_eq!(pool.items.len(), 1);
        assert!(pool.won.is_empty());
    }

    #[test]
    fn a_reset_restores_the_starter_pool() {
        let mut fresh = Pool::default();
        fresh.import_starter();

        let mut pool = fresh.clone();
        let won = pool.items[0].clone();
        pool.mark_won(won.number, won.draw);
        // Stands for a deal the player added.
        let mut extra = pool.items[0].clone();
        extra.number = 999_999;
        pool.items.push(extra);

        pool.reset();
        assert!(pool.won.is_empty());
        assert!(pool.contains(won.number, won.draw));
        let keys = |pool: &Pool| -> Vec<(u64, u8)> {
            pool.items.iter().map(|item| (item.number, item.draw)).collect()
        };
        assert_eq!(keys(&pool), keys(&fresh));
    }
}
