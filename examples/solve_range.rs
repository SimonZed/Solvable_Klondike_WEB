//! Developer tool: solve numbered deals with a limit in positions only and write
//! one JSON report per line. The browser gives the same reports through the Web
//! Worker, so the two builds can be compared.
//!
//! Run with: cargo run --release --example solve_range -- DRAW FIRST COUNT

use solvable_klondike::jobs::solve_report;

fn main() {
    let args: Vec<u64> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let [draw, first, count] = args[..] else {
        eprintln!("Usage: solve_range DRAW FIRST COUNT");
        return;
    };
    for number in first..first + count {
        let report = solve_report(number, draw as u8, 200_000).expect("a valid deal number");
        println!("{}", serde_json::to_string(&report).unwrap());
    }
}
