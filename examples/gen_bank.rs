//! Developer tool: prepare the bank of verified deals that the site hands out.
//!
//! It tries the deals in order of number, solves each one with a limit in
//! positions only, replays the solution to a win, grades the deal, and keeps the
//! first ones of each level until every level of both draw modes is full. The
//! deals of the starter pack are left out. The result does not depend on the
//! machine or on the number of threads.
//!
//! It writes one file of deals per draw mode and level, and `index.json`, the
//! list of their numbers, in `assets/deals`. Every answer is also noted in
//! `target/bank-progress.jsonl`, so an interrupted run goes on where it stopped.
//!
//! Run with: cargo run --release --example gen_bank -- 250

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::thread;

use serde::{Deserialize, Serialize};
use solvable_klondike::deals::{Deal, DEAL_MAX};
use solvable_klondike::pool::{verify_state, PoolItem, STARTER_JSON};
use solvable_klondike::solver::SolveConfig;

const PROGRESS: &str = "target/bank-progress.jsonl";
const FOLDER: &str = "assets/deals";
/// How many deals are tried between two looks at what is still missing.
const BATCH: u64 = 200;

#[derive(Serialize, Deserialize)]
struct Tried {
    number: u64,
    draw: u8,
    item: Option<PoolItem>,
}

fn try_deal(number: u64, draw: u8) -> Tried {
    let state = Deal::numbered(number, draw).unwrap().initial_state().unwrap();
    let config = SolveConfig { max_nodes: 200_000, max_ms: u128::MAX };
    let item = verify_state(&state, number, config)
        .ok()
        .map(|item| PoolItem { source: "bank".into(), ..item })
        .filter(PoolItem::verify);
    Tried { number, draw, item }
}

fn main() {
    let target: usize = std::env::args().nth(1).and_then(|n| n.parse().ok()).unwrap_or(250);
    let threads = thread::available_parallelism().map_or(1, |n| n.get());
    let starter: Vec<PoolItem> = serde_json::from_str(STARTER_JSON).unwrap();
    let starter: HashSet<(u64, u8)> = starter.iter().map(|item| (item.number, item.draw)).collect();
    let mut tried: BTreeMap<(u8, u64), Option<PoolItem>> = fs::read_to_string(PROGRESS)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Tried>(line).ok())
        .map(|tried| ((tried.draw, tried.number), tried.item))
        .collect();
    fs::create_dir_all("target").unwrap();
    fs::create_dir_all(FOLDER).unwrap();
    let progress = fs::OpenOptions::new().create(true).append(true).open(PROGRESS).unwrap();
    let progress = Mutex::new(progress);

    let mut index: Vec<Vec<Vec<u64>>> = Vec::new();
    for draw in [1u8, 3] {
        let mut levels: Vec<Vec<PoolItem>> = vec![Vec::new(); 5];
        let mut first = 1;
        while levels.iter().any(|level| level.len() < target) && first < DEAL_MAX {
            let missing: Vec<u64> =
                (first..first + BATCH).filter(|n| !tried.contains_key(&(draw, *n))).collect();
            let next = AtomicU64::new(0);
            let found = Mutex::new(Vec::new());
            thread::scope(|scope| {
                for _ in 0..threads {
                    scope.spawn(|| loop {
                        let at = next.fetch_add(1, Ordering::Relaxed) as usize;
                        let Some(&number) = missing.get(at) else { break };
                        let result = try_deal(number, draw);
                        let line = serde_json::to_string(&result).unwrap();
                        writeln!(progress.lock().unwrap(), "{line}").unwrap();
                        found.lock().unwrap().push(result);
                    });
                }
            });
            for result in found.into_inner().unwrap() {
                tried.insert((draw, result.number), result.item);
            }
            for number in first..first + BATCH {
                if let Some(Some(item)) = tried.get(&(draw, number)) {
                    let level = &mut levels[usize::from(item.level) - 1];
                    if level.len() < target && !starter.contains(&(number, draw)) {
                        level.push(item.clone());
                    }
                }
            }
            first += BATCH;
            let counts: Vec<usize> = levels.iter().map(Vec::len).collect();
            println!("draw {draw}: {} deals tried, kept {counts:?}", first - 1);
        }
        for (at, level) in levels.iter().enumerate() {
            let path = format!("{FOLDER}/draw{draw}-level{}.json", at + 1);
            fs::write(path, serde_json::to_string(level).unwrap()).unwrap();
        }
        index.push(levels.iter().map(|l| l.iter().map(|item| item.number).collect()).collect());
    }
    fs::write(format!("{FOLDER}/index.json"), serde_json::to_string(&index).unwrap()).unwrap();
    println!("The bank is in {FOLDER}.");
}
