//! Native CLI driver mirroring `scripts/wasm2_parity.mjs` for 100% bit-exact
//! Native <-> `wasm32-unknown-unknown` whole-state FNV-1a hash parity testing.

use spacebench_wasm2::{
    spacebench_v2_abi_probe, spacebench_v2_closed_loop_run, spacebench_v2_dock2_run,
    spacebench_v2_env_run, spacebench_v2_sensors_run, spacebench_v2_soft_capture_run,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--probe" => {
            println!("{:016x}", spacebench_v2_abi_probe());
        }
        [mode, seed_s, ticks_s] if mode == "--env" => {
            // reason: CLI arguments are validated integers from parity test harness
            let seed: u64 = seed_s.parse().expect("valid u64 seed");
            // reason: CLI arguments are validated integers from parity test harness
            let ticks: u32 = ticks_s.parse().expect("valid u32 ticks");
            println!("{:016x}", spacebench_v2_env_run(seed, ticks));
        }
        [mode, seed_s, ticks_s] if mode == "--dock2" => {
            // reason: CLI arguments are validated integers from parity test harness
            let seed: u64 = seed_s.parse().expect("valid u64 seed");
            // reason: CLI arguments are validated integers from parity test harness
            let ticks: u64 = ticks_s.parse().expect("valid u64 ticks");
            println!("{:016x}", spacebench_v2_dock2_run(seed, ticks));
        }
        [mode, seed_s, ticks_s] if mode == "--sensors" => {
            // reason: CLI arguments are validated integers from parity test harness
            let seed: u64 = seed_s.parse().expect("valid u64 seed");
            // reason: CLI arguments are validated integers from parity test harness
            let ticks: u32 = ticks_s.parse().expect("valid u32 ticks");
            println!("{:016x}", spacebench_v2_sensors_run(seed, ticks));
        }
        [mode, seed_s, ticks_s] if mode == "--soft-capture" => {
            // reason: CLI arguments are validated integers from parity test harness
            let seed: u64 = seed_s.parse().expect("valid u64 seed");
            // reason: CLI arguments are validated integers from parity test harness
            let ticks: u32 = ticks_s.parse().expect("valid u32 ticks");
            println!("{:016x}", spacebench_v2_soft_capture_run(seed, ticks));
        }
        [mode, seed_s, ticks_s] if mode == "--closed-loop" => {
            // reason: CLI arguments are validated integers from parity test harness
            let seed: u64 = seed_s.parse().expect("valid u64 seed");
            // reason: CLI arguments are validated integers from parity test harness
            let ticks: u64 = ticks_s.parse().expect("valid u64 ticks");
            println!("{:016x}", spacebench_v2_closed_loop_run(seed, ticks));
        }
        _ => {
            eprintln!("usage: native_v2_hash (--probe | --env <seed> <ticks> | --dock2 <seed> <ticks> | --sensors <seed> <ticks> | --soft-capture <seed> <ticks> | --closed-loop <seed> <ticks>)");
            std::process::exit(2);
        }
    }
}
