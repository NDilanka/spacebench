//! `sb_labels`: flies labelled SpaceBench Dock flights and writes the flight and decision logs.
//!
//! Contract status: argument grammar and output columns only. `main` is `todo!()`.
//!
//! Usage:
//!
//! ```text
//! sb_labels --teacher <classical|rule:N|random|oracle> --tiers <list> --seed-start <u64>
//!           --seed-count <u64> --threads <n> --flights <csv path>
//!           [--decisions <jsonl path>] [--encoding ticks|ladder16]
//! ```
//!
//! Arguments. `--teacher classical` is `Teacher::Classical`. `--teacher rule:N` is
//! `Teacher::CoastRule` with `multiplier` `N`, where `N` is a `u32` of at least 1. `--teacher
//! random` is `Teacher::Random` with the flight seed as its seed. `--teacher oracle` is
//! `Teacher::BudgetOracle(DEFAULT_ORACLE_BUDGET)`.
//!
//! `--tiers` is a comma-separated list of tier numbers from 1 to 6, flown in the order given, with
//! no duplicates, for example `1,3,6`. `--seed-start` and `--seed-count` give the flights: for
//! each tier, the seeds `start` up to but not including `start + count`. `count` is at least 1,
//! and a range that overflows `u64` is an error. `--threads` is the number of worker threads, at
//! least 1. The output is identical for every thread count. `--flights` names the CSV file, which
//! is overwritten. `--decisions` is optional and names the JSON-lines file, which is overwritten.
//! `--encoding` is `ticks` (the default) or `ladder16`, and it sets the action text.
//!
//! Output order: flights in `--tiers` order, then seed ascending. Decision lines follow the same
//! flight order, then turn ascending.
//!
//! Flight CSV. One header row, then one row per flight, with these columns in this order:
//!
//! ```text
//! tier,seed,teacher,strict,outcome,turns,ticks,impulse_n_s,holds_completed,safety_violations,
//! config_hash,truth_hash,display_hash,command_hash,outcome_hash
//! ```
//!
//! `teacher` is `classical`, `rule:N`, `random` or `oracle`. `strict` is `1` or `0`. `outcome` is
//! `docked`, `contact_out_of_limits`, `hull_collision`, `corridor_breach`, `fuel_exhausted`,
//! `timeout`, or `in_flight` when the flight reached `MAX_TURNS_PER_FLIGHT`. `holds_completed` is a
//! decimal bitmask in which bit `i` is set when hold `i` (250 m, 30 m, 10 m) completed.
//! `impulse_n_s` is written with `Display` for `f64`. Each hash is 16 lowercase hex digits.
//!
//! Decision JSON lines. One object per decision, with these keys in this order: `tier` (number),
//! `seed` (decimal string), `turn` (number), `display` (the display text, with `\n` escapes),
//! `action` (`teacher_cmd` in the chosen encoding), and `executed` (`executed_cmd` in the chosen
//! encoding).
//!
//! Exit status: 0 on success, 2 for an argument error, and 1 for an I/O error.

fn main() {
    todo!()
}
