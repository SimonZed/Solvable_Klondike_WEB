//! Deals asked for by the player: a number, a random deal, or a level whose
//! prepared deals are all won.
//!
//! `create_deal` finds the deal, solves it, replays the solution to a win and
//! grades its difficulty. A deal that fails is refused with a message that
//! tells "proved impossible" from "not verified within the search budget".
//! `jobs` runs it away from the interface.

use serde::{Deserialize, Serialize};

use crate::deals::{new_random_seed, Deal};
use crate::moves::replay;
use crate::pool::PoolItem;
use crate::solver::{solve, SolveConfig};
use crate::state::State;

/// A verified deal, ready to play.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DealOutcome {
    pub item: PoolItem,
    pub state: State,
}

/// What the player asked for in the New deal dialog.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum DealRequest {
    Level { level: u8, draw: u8 },
    Number { number: u64, draw: u8 },
    Random { draw: u8 },
}

fn make_item(
    state: &State,
    number: u64,
    source: &str,
    config: SolveConfig,
) -> Result<PoolItem, (String, bool)> {
    let result = solve(state, config);
    let Some(moves) = result.solution else {
        let message = if result.exhausted {
            "The solver proved that this deal cannot be won.".to_string()
        } else {
            "The solver could not verify this deal within the search budget.".to_string()
        };
        return Err((message, result.exhausted));
    };
    if moves.is_empty() {
        return Err(("This position is already won.".to_string(), false));
    }
    if replay(state, &moves).is_err() {
        return Err(("The solver's solution did not replay correctly.".into(), false));
    }
    let difficulty = crate::difficulty::score(state, result.expanded, moves.len());
    Ok(PoolItem {
        number,
        draw: state.draw,
        level: difficulty.level,
        score: difficulty.score,
        expanded: result.expanded.min(u32::MAX as usize) as u32,
        solution_length: moves.len() as u32,
        solution: crate::moves::encode_solution(&moves),
        source: source.to_string(),
    })
}

/// Look for a deal that answers the request, and solve it. This can take several
/// seconds, so it never runs on the thread that draws the interface.
pub fn create_deal(request: DealRequest) -> Result<DealOutcome, String> {
    let config = SolveConfig {
        max_nodes: 240_000,
        max_ms: 5_000,
    };
    match request {
        DealRequest::Level { level, draw } => {
            for attempt in 0..24 {
                let number = 1 + (new_random_seed() % 999_000);
                let state = Deal::numbered(number, draw)?.initial_state()?;
                let result = solve(
                    &state,
                    SolveConfig {
                        max_nodes: 180_000,
                        max_ms: 3_500,
                    },
                );
                if let Some(moves) = result.solution {
                    if replay(&state, &moves).is_ok() {
                        let difficulty =
                            crate::difficulty::score(&state, result.expanded, moves.len());
                        if difficulty.level == level {
                            return Ok(DealOutcome {
                                item: PoolItem {
                                    number,
                                    draw: state.draw,
                                    level: difficulty.level,
                                    score: difficulty.score,
                                    expanded: result.expanded.min(u32::MAX as usize) as u32,
                                    solution_length: moves.len() as u32,
                                    solution: crate::moves::encode_solution(&moves),
                                    source: "level".into(),
                                },
                                state,
                            });
                        }
                    }
                }
                if attempt == 23 {
                    break;
                }
            }
            Err(format!(
                "No solvable Level {} deal was found this time. Please try again.",
                level
            ))
        }
        DealRequest::Number { number, draw } => {
            let state = Deal::numbered(number, draw)?.initial_state()?;
            let item = make_item(&state, number, "number", config)
                .map_err(|(message, _)| message)?;
            Ok(DealOutcome { item, state })
        }
        DealRequest::Random { draw } => {
            let mut last_error = String::new();
            for _ in 0..18 {
                let number = 1 + (new_random_seed() % 999_000);
                let state = Deal::numbered(number, draw)?.initial_state()?;
                match make_item(&state, number, "random", config) {
                    Ok(item) => return Ok(DealOutcome { item, state }),
                    Err((message, _)) => last_error = message,
                }
            }
            Err(if last_error.is_empty() {
                "No solvable random deal was found. Please try again.".into()
            } else {
                last_error
            })
        }
    }
}
