//! `sb_export`: writes one versioned replay artifact for a flight (see the `spacebench_export`
//! crate documentation for the record layout).
//!
//! Contract status: argument grammar only. `main` is `todo!()`.
//!
//! Usage:
//!
//! ```text
//! sb_export --tier <1..6> --seed <u64> (--pilot classical|random | --commands <path>) --out <path>
//! ```
//!
//! `--tier` is the tier number from 1 to 6. `--seed` is the scenario seed. Give exactly one of
//! `--pilot classical`, `--pilot random` (the random pilot is seeded with the flight seed), or
//! `--commands <path>`, which names a command log read with `parse_command_log`. `--out` names the
//! JSON-lines file, which is overwritten.
//!
//! Exit status: 0 on success, 2 for an argument error, 1 for an I/O error, and 3 for a refused
//! command or a bad command log.

fn main() {
    todo!()
}
