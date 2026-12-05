# ORDERS

Append-only. The lead is the only writer. Add lines. Never edit earlier ones.
Workers never touch this file.

## 2026-11-17 Build step 1: simulation core prototype

### 2026-11-17T15:40+05:30 Decisions by the person

- The spec "SpaceBench build step 1: simulation core prototype" is approved, including the split into orders 1, 2 and 3 (round one) and orders 4 and 5 (round two).
- Round one runs as three workers in parallel. All build output stays on `D:`.
- Exception to the `AGENTS.md` table, for order 2 only: `pv-sol-high` writes the physics tests. It is a different lab from the builder. It therefore does not review the tests later.
- When the tests and the core disagree after landing, `pv-opus-high` decides read-only, from the derivation, which side is wrong. The fix is a new order on that side's paths. A tolerance changes only with a written derivation.
- The determinism gate compares the chained hash at several tick counts for several seeds, and bisects on the tick count when they differ. It compares the two builds live and never pins an expected hash value.
- Landing order is 3, then 2, then 1, so the gate exists for every receipt. Expected gate on `main`: red, red, green.

### 2026-11-17T15:40+05:30 Contract

- The contract is the commit that adds this file. It is signatures only: every body in `crates/core/src/lib.rs` is `todo!()`. It is not done and nothing in it works.
- Shared files, frozen for workers: `Cargo.toml`, `Cargo.lock`, `clippy.toml`, `crates/core/Cargo.toml`, `crates/wasm/Cargo.toml`, `ORDERS.md`, `AGENTS.md`, `DESIGN.md`.
- Checks run by the lead before the commit, all with exit code 0:
  - `cargo clippy --workspace --all-targets --locked -- -D warnings`
  - `cargo clippy --workspace --lib --locked --target wasm32-unknown-unknown -- -D warnings`
  - `cargo test --workspace --locked --no-run`
- Canary, run by the lead in a throwaway crate outside the repository and then deleted: with this `clippy.toml`, Clippy rejected `f64::sin`, `f64::sqrt`, `f32::mul_add`, `f64::atan2`, `f64::min` and `f32::max` (6 errors, exit code 1) and accepted `abs` and `clamp`. Without the config the same crate passed.
- `libm` 0.2.16 resolves with no features on both targets (`cargo tree -e features`), so its architecture-specific code is off.

### 2026-11-17T15:40+05:30 Critique of the contract by `pv-opus-high` (read-only) and what was accepted

- Finding: no type or argument list has to change before orbital dynamics or contact arrive. The person accepted four edits, none of them a signature change:
  1. `step` doc comment: what "order p" means, where an order can be measured, a bound for "exact up to rounding", and that broken preconditions give an unspecified result.
  2. `hash_state` doc comment: "the first attitude component that compares unequal to `0.0`".
  3. Module doc: seconds are `tick * dt` only for a run that uses one `dt`.
  4. `clippy.toml`: `min` and `max` are banned on `f32` and `f64`.
- Decision by the person on `clamp`: it stays allowed. The critique asked to ban it with `min` and `max`. `min` and `max` are banned because Rust does not fix the sign of zero for them and the hash reads bits. `clamp` is two plain comparisons, so both targets give the same bits.
- Left as it is, to change later at a known cost:
  - `step` holds one body-frame wrench constant for the tick. Orbital dynamics, gravity, drag and contact will replace the inside of `step` and add an argument.
  - The state fields are inertial. The order that adds orbital dynamics must name the frame of every field: the orbital frame turns at about 0.065 deg/s, a third of the 0.20 deg/s rate limit in the pass rule.
  - Mass, inertia and the centre of mass are fixed in `Vehicle`. Fuel mass change will move them into the state.
  - `step` moves one body. Capture and latching need two bodies in one integrator.
  - `hash_state` feeds exactly 112 bytes. The hash layout needs a version before the first published replay.
  - `DT` is fixed. Stiff capture dampers may need sub-steps inside `step`.

### 2026-11-17T15:40+05:30 Order 1: core

- Droid `pv-haiku-xhigh`. Branch `order/1`. Worktree `D:\dev\spacebench-wt\order-1`.
- Intent: implement the public API of `crates/core` exactly as the contract states it, and remove the crate-level `allow`.
- Allowed paths: `crates/core/src/**`.
- Told: the contract, the integrator recipe (in the handoff only, not in this file), the determinism rules.
- Not told: the list of test cases, any test code, anything about the gate script.
- Checks: Clippy with `-D warnings` on both targets; the wasm build of the core; its own unit tests in `src`; a search that finds no `todo!`, no `unimplemented!` and no crate-level `allow`.
- Expected result before landing: green on its own checks. The closed-form tests and the gate are not in its tree and are not run there.

### 2026-11-17T15:40+05:30 Order 2: physics tests

- Droid `pv-sol-high`, by the person's exception above. Branch `order/2`. Worktree `D:\dev\spacebench-wt\order-2`.
- Intent: tests of the core against closed-form results, written from physics without sight of the builder's work.
- Allowed paths: `crates/core/tests/**`.
- Told: the contract with its doc comments, and the list of required cases (in the handoff only, not in this file).
- Not told: the integrator recipe, the builder's code, any output of the core, anything about the gate script.
- Checks: Clippy with `-D warnings` on the native target with `--all-targets`; `cargo test --locked -p spacebench-core --no-run`; `cargo test --locked -p spacebench-core`.
- Expected result before landing: RED. Clippy is green and the tests compile. `cargo test` fails, and every failing test fails with "not yet implemented". Any test that passes is listed with its reason.

### 2026-11-17T15:40+05:30 Order 3: gates

- Droid `pv-haiku-xhigh`. Branch `order/3`. Worktree `D:\dev\spacebench-wt\order-3`.
- Intent: `scripts/check.ps1`, the only gate, with three gates: `physics`, `clippy`, `determinism`. The wasm exports and the native bin that the determinism gate compares.
- Allowed paths: `scripts/**`, `crates/wasm/src/**`.
- Told: the signature of `scripted_run`, the export and command-line rules, the gate rules.
- Not told: the integrator recipe, the test cases, the builder's code.
- Checks: `pwsh -NoProfile -File scripts/check.ps1`.
- Expected result before landing: RED. The script runs to the end and exits 1. `clippy` passes. `physics` fails because zero tests ran. Inside `determinism`, both builds and the ABI probe pass, and the scripted run fails on both sides on the unimplemented core.

### 2026-11-17T15:40+05:30 Gate status

- There is no gate yet. `scripts/check.ps1` does not exist until order 3 lands.

### 2026-11-17T16:14+05:30 Decisions by the person, and corrections

- The person accepted the rounding bound `8 * (N + 4) * f64::EPSILON` in the `step` doc comment. The lead had changed it from `8 * N` without showing the change first.
- Rule from the person: the lead shows any change before it is frozen, not after.
- The person reported a `std` `powi()` call at `crates/core/src/lib.rs:763`. The lead searched every tree and commit and found no `powi`. The file on `order/1` has 759 lines, so no version has that line. Nothing was changed.
- Correction: the lead first gave the length of `crates/core/src/lib.rs` on `order/1` as 696 lines. That count skipped blank lines. The file has 759 lines.

### 2026-11-17T16:14+05:30 Trial of orders 1 and 2 together, and the judge's verdict

- Trial by the lead in a scratch worktree `D:\dev\spacebench-wt\_trial`, a merge of `order/1` and `order/2` that never touched `main`: 11 unit tests passed, 22 of 23 contract tests passed, 1 failed.
- The failing test is `motion::rotational_error_at_dt_half_dt_quarter_dt_shows_fourth_order`. It failed on its own guard: "rotation order experiment is rounding dominated: [4.44e-16, 1.11e-16, 1.11e-15]".
- The lead measured with a scratch test file `lead_probe.rs` in that worktree. Steady spin `w = (0, 0, 2)`: attitude errors 4.44e-16, 1.11e-16, 1.11e-15, 8.88e-16, which is rounding and shows no order. Torque-free precession with rates (1.3, -0.8, 1.1): attitude errors 6.74e-6, 4.22e-7, 2.63e-8, 1.65e-9, 1.03e-10 at 16, 32, 64, 128 and 256 steps, order 4.00 at every halving.
- The scratch worktree and `lead_probe.rs` were a measurement. Both are deleted and neither lands. Checked at 16:14: the folder is gone, `git worktree list` shows only `main` and orders 1 to 3, and no branch holds a file named `lead_probe`.
- Verdict by `pv-opus-high`, read-only: the test is wrong and the core is right. On a steady spin about a principal axis the gyroscopic term and the coning term are both zero, so a correct method is exact there and only rounding is left. The fix belongs on `crates/core/tests`.
- The person's rule for the judge: an error near rounding means the test is fixed; a clean order of 1 or 2 means the core is wrong. The person wrote "1e-5"; the lead and the judge read it as 1e-15 and the lead said so.
- Note from the judge, not acted on: the `step` doc says an order is measurable roughly for `|w| * dt` between 0.01 and 0.2. That is necessary but not enough, because the rate vector must also change during the run. Any change to that doc wording is shown to the person first.

### 2026-11-17T16:14+05:30 Order 6: fix the rotation-order test

- Droid `pv-sol-high`, by the same exception as order 2. Branch `order/6`, cut from order 2's commit `1d35ceb`. Worktree `D:\dev\spacebench-wt\order-6`.
- The path rule is bent on purpose, by the person's decision: order 6 shares `crates/core/tests/**` with order 2, which has not landed. Order 2's worker has finished and writes nothing more, so the path still has one writer. The reason is time.
- Orders 2 and 6 land together.
- Intent: `rotational_error_at_dt_half_dt_quarter_dt_shows_fourth_order` measures the order on a motion whose body rate vector changes direction with time, against a closed form. By the person's instruction the error is well above rounding at every step size used: a fast spin or larger steps. The rounding guard stays and covers every step size. The refinement rule `E(h/2) <= E(h) / 2^3.5 + rounding` stays. No other test changes.
- Allowed paths: `crates/core/tests/**`.
- Told: the contract; that a steady spin about a fixed axis cannot show an order because a correct method can be exact there; that the judge ruled the experiment must change; a step window set by the lead, `|w| * h` about 0.3 to 0.4 at the largest step and halved twice.
- Not told: the integrator recipe, the builder's code, any measured number, which tests passed in the trial.
- Checks: the same three as order 2.
- Expected result before landing: RED, as for order 2. Clippy is green, the tests compile, and every failing test fails with "not yet implemented".
- After the report the lead reruns the trial in a scratch worktree, deletes it, and gives the person the count before any landing.

### 2026-11-17T16:14+05:30 Gate status

- There is still no gate. Nothing has landed.

### 2026-11-17T17:25+05:30 Order 6 report and second trial

- Order 6 reported commit `cb3c51d` on `order/6`. One file changed against order 2's commit `1d35ceb`: `crates/core/tests/cases/motion.rs`, 41 lines added and 16 removed, all inside `rotational_error_at_dt_half_dt_quarter_dt_shows_fourth_order`. No helper and no other test changed.
- The new experiment: torque-free precession of the test body `diag(2, 3, 3)` with initial rate `(6, 8, 0)` rad/s, duration 0.14 s, at 4, 8 and 16 steps, so `|w| * h` is 0.35, 0.175 and 0.0875. Closed form in the test: `q(t) = spin([4, 8, 0], t) * spin([2, 0, 0], t)`. The guard of 100 rounding budgets now applies at each of the three step sizes. The refinement rule is unchanged.
- Trial by the lead in a scratch worktree `D:\dev\spacebench-wt\_trial6` (the tree of `order/1` plus `crates/core/tests` from `order/6`, never on `main`): 11 unit tests passed and 23 of 23 contract tests passed.
- Lead measurement in that scratch worktree, with a scratch probe file, of the rebuilt experiment against the order 1 core:
  - 4 steps: attitude error 6.386332e-6, which is 234,062 times the guard.
  - 8 steps: attitude error 3.986901e-7, which is 9,741 times the guard, observed order 4.002.
  - 16 steps: attitude error 2.491088e-8, which is 365 times the guard, observed order 4.000.
- The scratch worktree and the probe file are deleted. Checked at 17:25 before the first merge: the folders `_trial` and `_trial6` do not exist, `git worktree list` shows only `main` and orders 1, 2, 3 and 6, and no branch holds a file named `lead_probe` or a trial log.

### 2026-11-17T17:25+05:30 Advance acceptance by the person

- The person accepted the three landings in advance: order 3, then orders 2 and 6 together, then order 1. The condition: after each merge the gate result on `main` matches the expected one (red, red, green). If any result differs, the lead stops and shows it.
- This is an exception to the person's rule of accepting each landing one by one. The person's reason: the trial merge already passed 23 of 23, and the person is away from the screen.
- The person's further instructions: after the green gate the lead runs the negative control for the hash gate and records it here, then stops. Round two does not start. Nothing is pushed.

### 2026-11-17T17:25+05:30 Receipts before the merges

- Order 3 (`22a478d`):
  - Diff against the contract lies inside the allowed paths: `crates/wasm/src/lib.rs`, `crates/wasm/src/bin/native_hash.rs`, `scripts/check.ps1`, `scripts/wasm_hash.mjs`.
  - Main tree: `git status --short` is empty.
  - Check rerun by the lead in its worktree: `pwsh -NoProfile -File scripts/check.ps1` exits 1 with `FAIL physics` (0 tests), `PASS clippy`, `FAIL determinism`. Both builds succeed, the ABI probe prints `fedcba9876543210` on both sides, and all 15 run pairs are `invalid` on the unimplemented core. This matches the expected red.
  - Not verified before landing: the success path and the bisect of the determinism gate. The worker tried them only against a mock that it deleted.
- Orders 2 and 6 (`1d35ceb`, `cb3c51d`), landing together:
  - Diff against the contract lies inside the allowed path `crates/core/tests/**`: `contract_physics.rs`, `support/mod.rs`, `cases/hashing.rs`, `cases/motion.rs`, `cases/scripted.rs`, `cases/thrusters.rs`.
  - Main tree: `git status --short` is empty.
  - Checks rerun by the lead in each worktree: Clippy exits 0; `cargo test --locked -p spacebench-core` exits 101 with 22 failures, all "not yet implemented", and 1 pass, `thrusters::placeholder_table_matches_documented_estimates`, which reads constants only. This matches the expected red.
  - The contract bound `8 * (N + 4) * EPSILON` is asserted only for the straight push. Spin rate, force-free motion and linear momentum use the test writer's wider budget `64 * (N + 4) * EPSILON * scale`. Spin angle and precession use the refinement rule and no absolute bound.
- Order 1 (`e0e32b0`):
  - Diff against the contract lies inside the allowed path: `crates/core/src/lib.rs` only. All 34 `pub` lines are the same as in the contract.
  - Main tree: `git status --short` is empty.
  - Checks rerun by the lead in its worktree, all exit 0: Clippy on both targets, the wasm release build of the core, 11 unit tests. No `todo!`, `unimplemented!`, `allow`, `unwrap` or `expect`. No `std` float call; `libm` is used in the quaternion exponential and in the normalisation.
  - The lead read `step` line by line against the recipe in the spec and found it the same.
  - Not verified before landing: native against wasm equality.

### 2026-11-17T17:27+05:30 Order 3 landed: gate on `main`

- Merge commit `024008a`, `--no-ff`, of `order/3` into `main`.
- `pwsh -NoProfile -File scripts/check.ps1` on `main`: exit code 1.
  - `FAIL physics`: `cargo test --locked -p spacebench-core` exits 0 but 0 tests passed.
  - `PASS clippy`: both Clippy commands exit 0.
  - `FAIL determinism`: both builds exit 0; the ABI probe passes on both sides (`probe native=True node=True`); all 15 run pairs are `native=FAIL node=FAIL -> invalid` (native exit code 101, Node exit code 1) on the unimplemented core.
- This is the expected red. `git status --short` on `main` is empty after the run.
- Gate status: the gate exists and is red.

### 2026-11-17T17:27+05:30 Orders 2 and 6 landed together: gate on `main`

- Merge commit `5089150`, `--no-ff`, of `order/6` into `main`. `order/6` contains order 2's commit `1d35ceb`, so one merge lands both.
- `pwsh -NoProfile -File scripts/check.ps1` on `main`: exit code 1.
  - `FAIL physics`: `cargo test --locked -p spacebench-core` exits 101 with `1 passed; 22 failed`. All 22 failures are "not yet implemented". The one pass is `thrusters::placeholder_table_matches_documented_estimates`.
  - `PASS clippy`: both Clippy commands exit 0, with the test files included by `--all-targets`.
  - `FAIL determinism`: both builds exit 0; the ABI probe passes on both sides; all 15 run pairs are `invalid` on the unimplemented core.
- This is the expected red. `git status --short` on `main` is empty after the run.
- Gate status after orders 2 and 6: red.

### 2026-11-17T17:27+05:30 Order 1 landed: gate on `main`

- Merge commit `bd0cece`, `--no-ff`, of `order/1` into `main`.
- `pwsh -NoProfile -File scripts/check.ps1` on `main`: exit code 0.
  - `PASS physics`: `cargo test --locked -p spacebench-core` exits 0. 11 unit tests and 23 of 23 contract tests pass, 34 in all.
  - `PASS clippy`: both Clippy commands exit 0.
  - `PASS determinism`: both builds exit 0; the ABI probe passes on both sides; all 15 run pairs match. This is the first real run of the gate's success path.
    - seed 1: ticks 0 `9cd04be66174cce4`, 1 `677bdf615f524a79`, 7 `79dddbade16d0c12`, 1000 `0599a4b85f45a1dd`, 200000 `afbdc94cf80ce4e1`.
    - seed 2: ticks 0 `138084a7940e67c4`, 1 `435e7b3f8a62568c`, 7 `ead558176e6dbb1b`, 1000 `6fc165b99273bfb8`, 200000 `19a6fb591dfac18d`.
    - seed 3735928559: ticks 0 `9ff6356190339c04`, 1 `cc406db29ee8b477`, 7 `764af3544ed239bb`, 1000 `224a8a2f3be3867b`, 200000 `f1a84622bb31d527`.
  - These hash values are a record of this run. The gate compares the two builds live and pins none of them.
- This is the expected green. `git status --short` on `main` is empty after the run.
- Gate status after order 1: green.

### 2026-11-17T17:29+05:30 Negative control for the hash gate

- Run by the lead after the green gate, in a scratch copy outside the repository: `D:\dev\spacebench-wt\_negctl`, made with `git archive` from `main` at `0c3538a`. It was not a git repository.
- The only change in the copy, in `crates/core/src/lib.rs`: `extern crate std;` added after the crate attributes, and in `expq` `libm::sin(half)` became `f64::sin(half)` and `libm::cos(half)` became `f64::cos(half)`. Both `libm::sqrt` calls were left.
- First attempt, not a result: the lead put `extern crate std;` between two crate attributes, so nothing compiled and every gate failed for that reason. The lead moved the line and ran again.
- Second attempt, `pwsh -NoProfile -File scripts/check.ps1` in the copy: exit code 1.
  - `PASS physics`: 34 tests passed. The closed-form tests do not see the change.
  - `FAIL clippy`: "use of a disallowed method `f64::sin`" and "use of a disallowed method `f64::cos`" on both targets.
  - `FAIL determinism`: both builds exit 0 and the ABI probe passes on both sides. 8 of 15 run pairs differ.
    - seed 1: ticks 0, 1 and 7 match; ticks 1000 differ (native `96a468dab4f3aa8d`, Node `0599a4b85f45a1dd`); ticks 200000 differ. Bisect: first differing tick count 44.
    - seed 2: ticks 0, 1 and 7 match; ticks 1000 differ (native `6d77bf68e7fe402d`, Node `6fc165b99273bfb8`); ticks 200000 differ. Bisect: first differing tick count 23.
    - seed 3735928559: ticks 0 match; ticks 1, 7, 1000 and 200000 differ. Bisect: first differing tick count 1.
  - On the Node side all 15 hashes equal the ones from the green run on `main`. Only the native side moved, as in the `atan2` probe in `AGENTS.md`.
- Result: red, as expected. The hash gate catches `std` sine and cosine, and its bisect ran for real for the first time. `atan2` was not needed.
- The scratch copy and the lead's gate logs are deleted. Nothing from the copy is in the repository.

### 2026-11-17T17:29+05:30 Stop, by the person's instruction

- Round two has not started: no core review (order 4), no review of the test derivations, no chart (order 5). `docs/spin-errors.svg` does not exist.
- The worktrees of orders 1, 2, 3 and 6 are still on `D:`. Nothing is pushed.

### 2026-11-20T18:36+05:30 Round two started, by the person's instruction

- The person instructed the lead to continue with round two, use Haiku 5.5 (`pv-haiku-xhigh`) for worker implementation, and create a GPT-6.2 Astra high custom droid (`pv-astra62-high`, saved as a personal droid at `~/.factory/droids/pv-astra62-high.md`) for lead-partner discussions on critical decisions.
- Note on main tree cleanliness: `brand/` currently contains uncommitted user work from outside build step 1. The lead leaves `brand/` untouched and commits only `ORDERS.md` here.

### 2026-11-20T18:36+05:30 Order 4: core review

- Droid `pv-sol-high`, read-only, fresh session. No branch, no worktree, no edits.
- Intent: review `crates/core/src/**` against the contract, the integrator recipe, and the determinism rules in `AGENTS.md`.
- Told: `crates/core/src/lib.rs`, `clippy.toml`, `AGENTS.md`, and the integrator recipe from the approved spec.
- Not told: `crates/core/tests/**` (Sol wrote them and does not review them).
- Expected result: read-only review report with verified line references and concrete findings, if any.

### 2026-11-20T18:36+05:30 Test derivation review

- Droid `pv-opus-high`, read-only. No branch, no worktree, no edits.
- Intent: review the closed-form derivations, rounding budgets, and tolerance derivations in `crates/core/tests/**` against the contract and physics.
- Told: `crates/core/src/lib.rs` doc comments/contract, `crates/core/tests/**`, and the open notes from `ORDERS.md` (the `64 * (N + 4) * EPSILON * scale` budget vs `8 * (N + 4) * EPSILON`, and the `|w| * h = 0.35` step size).
- Expected result: read-only review report with verified derivations and concrete findings, if any.

### 2026-11-20T18:36+05:30 Order 5: spin-errors chart

- Droid `pv-haiku-xhigh`. Branch `order/5`. Worktree `D:\dev\spacebench-wt\order-5`.
- Intent: add example `crates/core/examples/spin_errors.rs` that runs a 1-hour (720,000 ticks at `DT`) torque-free tumble of `PLACEHOLDER_VEHICLE` with initial angular velocity non-zero on all three axes, and writes `docs/spin-errors.svg` by hand with no new dependencies. The SVG plots relative kinetic energy error and relative inertial angular-momentum error as two `<polyline>` curves on a `log10` y-axis computed with `libm::log10`, clamping zero errors to a labelled floor.
- Allowed paths: `crates/core/examples/**`, `docs/**`.
- Told: the public API of `crates/core`, `AGENTS.md` determinism and hygiene rules (`libm`, no `std` float math, one-line reason on any `unsafe`, `#[allow]`, `unwrap`, or `expect`), and the chart requirements above.
- Not told: any code in `crates/core/tests/**`.
- Checks:
  - `cargo clippy --workspace --all-targets --locked -- -D warnings`
  - `cargo run --locked --release -p spacebench-core --example spin_errors -- docs/spin-errors.svg`
  - Confirm `docs/spin-errors.svg` has two `<polyline` elements.
  - Run the example a second time to a second path (or overwrite and rehash) and confirm identical SHA-256.
- Expected result before landing: green on all checks above.

### 2026-11-20T19:24+05:30 Round two reports, person's decisions, and Order 5 receipt

- **Droid update by the person:** when using Sol, use GPT-6.2 Sol at high effort (`pv-sol62-high`, saved at `~/.factory/droids/pv-sol62-high.md`). Order 4 ran on `pv-sol62-high`.
- **Order 4 report (`pv-sol62-high`, read-only on `crates/core/src/lib.rs`):**
  - Integrator, cofactor adjugate, coning sign, hashing, `scripted_run`, and determinism hygiene verified clean.
  - Core-P1 (flagged blocking): extreme ill-conditioned mathematically-SPD inertia (`[[1 + 2^-52, 1, 0], [1, 1 - 2^-53, 0], [0, 0, 1]]`) produces `det == 0.0` in binary64 inside `inverse3`, emitting Inf/NaN.
  - Core-P2 (non-blocking): `8 * (N + 4) * f64::EPSILON * peak_magnitude` fails by ~9.96x on an oscillating zero-net-displacement pulse train (`+800, -1600, +800 N` x 1,000 cycles, `2.277e-14 m` vs `2.285e-15 m`), because the doc stated it without requiring a constant wrench.
  - Core-P3 (non-blocking): `DT` rounding-level doc wording focuses on angular speed and omits angular acceleration.
- **Test derivation review report (`pv-opus-high`, read-only on `crates/core/tests/**`):**
  - All 23 closed-form derivations and the Order 6 rotation-order experiment verified sound. No wrong derivations.
  - Test-W1 (high): `support::largest` compares `component.abs() > result`, which is false for `NaN`, so `vector_close` passes on `NaN`; `support::advance` does not assert finiteness.
  - Test-M1: straight push compares component-max error against Euclidean-norm budget (up to `sqrt(3)` loose).
  - Test-W2 (medium): rotating translation is only tested on steady principal-axis spin (4th order on this core); true 2nd-order rotating translation under a turning rate vector is untested.
  - Test-W3 (medium): three tests (principal-axis torque, steady spin, body-frame equivalence) compare rounding to rounding while comments claim fourth-order convergence or above-rounding regime.
  - Test-W4 (low): non-diagonal inertia is never tested with non-zero torque.
  - `8*(N+4)` vs `64*(N+4)`: consistent (`8` is contract for fixed-attitude translation; `64` is a conservative test floor/guard elsewhere); clarify the comment in `support/mod.rs`.
- **Partner discussion (`pv-astra62-high`, read-only):**
  - Independently reproduced Core-P2 (`2.27693e-14 m` vs `2.28527e-15 m`) and noted that `1e110 * I_3` (`kappa = 1`) also overflows `det` in `inverse3` (caught by `det.is_finite() && det != 0.0`; full vehicle-envelope admission validation belongs at scenario admission in Build Step 2).
  - Endorsed landing Order 5 now and dispatching Orders 7 and 8 with sharpened acceptance criteria.
- **Decisions by the person (2026-11-20):**
  - Accepted Order 5 landing now with pre-existing uncommitted `brand/` files recorded as an explicit exception to the clean-tree receipt rule (verified no stray files outside `brand/`).
  - Approved dispatching Orders 7 and 8 in parallel, including the exact proposed `crates/core/src/lib.rs` doc wording and `det.is_finite() && det != 0.0` guard in `inverse3`.
  - Approved removing all Build Step 1 worktrees (`D:\dev\spacebench-wt\order-*`) while keeping branches after the final Build Step 1 landing.
- **Order 5 receipt (`5537401` on `order/5`, merged to `main` as `706e58b`, `--no-ff`):**
  - Branch diff lies strictly inside allowed paths: `crates/core/examples/spin_errors.rs` (362 lines) and `docs/spin-errors.svg` (55 lines).
  - Main tree check: no stray files outside the person-accepted `brand/` exception.
  - Checks rerun by lead in `D:\dev\spacebench-wt\order-5`: Clippy exit 0, `spin_errors` exit 0 (max energy error `8.705937e-14`, final `7.149899e-14`; max angular-momentum error `6.765285e-13`, final `6.733738e-13`), 2 `<polyline>` elements, rerun SHA-256 identical (`A25EF75703696F187CFA3A4B71A6301F2BCD9F8D23AD1A4D203C84B257926EBE`), `scripts/check.ps1` exit 0.
  - Gate on `main` after merge `706e58b`: `pwsh -NoProfile -File scripts/check.ps1` exit 0 (`PASS physics` 34/34, `PASS clippy` native and wasm, `PASS determinism` 15/15).
  - Not verified: visual rendering of `docs/spin-errors.svg` to PNG by eye.

### 2026-11-20T19:24+05:30 Order 7: contract test hardening

- Droid `pv-haiku-xhigh`. Branch `order/7`. Worktree `D:\dev\spacebench-wt\order-7`.
- Intent: close all five test-review findings (W1, M1, W2, W3, W4) and clarify the `64` factor comment in `support/mod.rs`:
  - W1: make `support::largest` reject `NaN` (including one `NaN` among finite components), make `vector_close` reject non-finite operands/tolerance, assert every `State` field is finite in `support::advance`, and add a self-test in `crates/core/tests` exercising the single-NaN negative control.
  - M1: assert Euclidean vector error `norm(sub(actual, exact))` against `8 * (N + 4) * f64::EPSILON * norm(exact)` separately for position and velocity in the straight-push test.
  - W2: add a closed-form precessing body-x force translation test checking at least second-order convergence (`>= 2`, not pinned to `2.00`) with a rounding guard at every mesh.
  - W3: correct the comments in principal-axis torque, steady principal-axis spin, and body-frame equivalence (distinguishing exact-case rounding checks from order measurements) and note in `support/mod.rs` that `64` is `8x` the contract factor.
  - W4: add an analytic non-diagonal inertia test with non-zero torque (`I = [[3, 1, 0], [1, 3, 0], [0, 0, 3]]`, `tau = [4, 4, 0]`, closed form `w(t) = [t, t, 0]`).
- Allowed paths: `crates/core/tests/**`.
- Checks: `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --locked -p spacebench-core`, `pwsh -NoProfile -File scripts/check.ps1`.
- Expected result before landing: green on all checks. Verification of the new diff by `pv-sol62-high` (read-only) before landing.

### 2026-11-20T19:24+05:30 Order 8: core doc clarifications and inverse3 determinant guard

- Droid `pv-haiku-xhigh`. Branch `order/8`. Worktree `D:\dev\spacebench-wt\order-8`.
- Intent: apply the exact person-approved doc wording updates on `Vehicle.inertia` and `step` in `crates/core/src/lib.rs`, add `assert!(det.is_finite() && det != 0.0, "vehicle inertia determinant must be finite and non-zero")` inside `inverse3`, and add unit test(s) inside `crates/core/src/lib.rs` verifying `inverse3` panics on singular/extreme-ill-conditioned and overflowed-determinant inertias without producing NaNs. No public signature changes.
- Allowed paths: `crates/core/src/**`.
- Checks: `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo clippy --workspace --lib --locked --target wasm32-unknown-unknown -- -D warnings`, `cargo test --locked -p spacebench-core`, `pwsh -NoProfile -File scripts/check.ps1`.
- Expected result before landing: green on all checks, with all 15 determinism hashes unchanged. Verification of the new diff by `pv-sol62-high` (read-only) before landing.

### 2026-11-20T20:00+05:30 Receipts for Orders 8 and 7, and Build Step 1 closeout

- **Cross-lab review (`pv-sol62-high`, read-only on `b25f0c5..09c630d` and `b25f0c5..6559cf6`):**
  - Order 8 (`09c630d`): pass on static review (docs, `inverse3` determinant guard, `no_std` safety, both panic tests verified).
  - Order 7 (`6559cf6`): W1, M1, W2 Rodrigues closed form, W3, W4, and hygiene verified. Flagged two `[P3]` notes: (1) `support::converges` did not assert error finiteness, so overflowed `+inf` norms could satisfy `+inf <= +inf`; (2) `converges(..., 2, ...)` keeps the suite's shared half-order slack (`2^1.5`, ratio `<= 0.3536`, matching Order 2's convention; measured W2 ratio is `4.000`).
- **Person's acceptance (2026-11-20):** approved patching `support::converges` finiteness on `order/7`, landing Order 8 then Order 7 on `main`, and removing all Build Step 1 worktrees while keeping `order/*` branches.
- **Order 8 receipt (`09c630d` on `order/8`, merged to `main` as `0fb34fa`, `--no-ff`):**
  - Branch diff lies strictly inside allowed paths: `crates/core/src/lib.rs` (+76/-9). Zero public signature changes.
  - Main tree check: no stray files outside the person-accepted `brand/` exception.
  - Lead rerun in `D:\dev\spacebench-wt\order-8`: `scripts/check.ps1` exit 0 (`PASS physics` 36/36: 13 unit + 23 contract, `PASS clippy` native and wasm, `PASS determinism` 15/15; 200k hashes unchanged: `afbdc94cf80ce4e1`, `19a6fb591dfac18d`, `f1a84622bb31d527`).
  - Gate on `main` after merge `0fb34fa`: `scripts/check.ps1` exit 0 (`PASS physics` 36/36, `PASS clippy`, `PASS determinism` 15/15).
- **Order 7 receipt (`6559cf6` + follow-up `b594a94` on `order/7`, merged to `main` as `218603e`, `--no-ff`):**
  - Follow-up `b594a94` (`pv-haiku-xhigh`) added `scale.is_finite() && scale >= 0.0` and `errors.iter().all(|e| e.is_finite())` assertions to `support::converges` plus the `#[should_panic(expected = "non-finite")]` negative-control test `converges_rejects_infinite_errors`.
  - Branch diff (`b25f0c5..b594a94`) lies strictly inside allowed paths: `crates/core/tests/cases/motion.rs` and `crates/core/tests/support/mod.rs` (+247/-33 total).
  - Main tree check: no stray files outside the person-accepted `brand/` exception.
  - Lead rerun in `D:\dev\spacebench-wt\order-7`: `scripts/check.ps1` exit 0 (`PASS physics` 39/39: 11 unit + 28 contract, `PASS clippy`, `PASS determinism` 15/15).
  - Gate on `main` after merge `218603e`: `pwsh -NoProfile -File scripts/check.ps1` exit 0 (`PASS physics` 41/41: 13 unit + 28 contract; `PASS clippy` native and wasm `-D warnings`; `PASS determinism` ABI probe `fedcba9876543210` + 15/15 runs match, 200k hashes `afbdc94cf80ce4e1`, `19a6fb591dfac18d`, `f1a84622bb31d527`).
- **Worktree cleanup:** removed all seven clean Build Step 1 worktrees (`D:\dev\spacebench-wt\order-1`, `order-2`, `order-3`, `order-5`, `order-6`, `order-7`, `order-8`) via `git worktree remove`. All `order/*` branches remain intact locally (`order/1`, `order/2`, `order/3`, `order/5`, `order/6`, `order/7`, `order/8`). Nothing pushed.
- **Build Step 1 status:** complete and green on `main`.

## 2026-11-23 Build step 2: scenario generator and classical controller

### 2026-11-23 Decisions by the person (and partner design review)

- Senior partner review (`pv-astra62-high`, read-only) evaluated the Build Step 2 architecture, frame/CW conventions, fault controllability on `PLACEHOLDER_THRUSTERS`, sensor cadence, and IDSS Rev F contact limits.
- All four semantic decisions approved by the person:
  1. **Mission geometry & Tier 6 target motion:** explicit estimated offsets (`ESTIMATE_CHASER_RING_BODY_M = [4, 0, 0]`, `ESTIMATE_TARGET_RING_IN_D_M = [-5, 0, 0]` from station CoM along `D`), outside-250 m starts (260–280 m), settled hold dwells (250 m, 30 m, 10 m with axial, lateral, and speed bounds), corridor-authorized 200 m keep-out sphere entry, and prescribed constant-axis target tumble relative to Hill frame `H` on Tier 6.
  2. **Commands & faults:** independent per-jet pulse widths with simultaneous onset plus optional zero coast (`on_ticks: [u32; 16]`, `coast_ticks: u32`, `MIN_PULSE_TICKS = 7`), persistent stuck-on jet charged in N·s on Tier 4, distinct failed-off fault family on Tier 5 (tick-scheduled, certified 6-DOF controllable), and CW + tumble on Tier 6.
  3. **Pilot display & boundary:** fixed 10 Hz (`20` ticks) cached, quantized `PilotDisplay` shared identically by classical and future LLM pilots, observable measurement-driven actuator alarm only (never reading fault state or `actual_mask`).
  4. **Referee & scope:** IDSS Rev F Table 3.3.1.1-2 vector-sum pitch/yaw limits plus both ring lateral speed and Note 1 vehicle CG lateral speed on a declared swept ring/hull proxy; raw metrics recorded; 0–100 score weights and LQR deferred past Build Step 2.
- Approved order split (lean worktrees):
  - **Order 2.0 (Contract):** `Cargo.toml`, `Cargo.lock`, `crates/core/src/lib.rs` (`step_with_env` stub), `crates/dock/**` (signatures, types, constants, docs, `todo!()` bodies only).
  - **Order 2.1 (Core env step):** `crates/core/src/**` (`step_with_env` explicit midpoint implementation + Step 1 golden hash pins).
  - **Order 2.2 (Dock geometry & referee):** `crates/dock/src/{frames,orbit,geometry,contact}.rs`.
  - **Order 2.3 (Scenarios & sensors):** `crates/dock/src/{scenario,fault,sensor}.rs`.
  - **Order 2.4 (Episode & replay):** `crates/dock/src/{actuation,events,episode,replay}.rs`.
  - **Order 2.5 (Reference pilot):** `crates/dock/src/pilot/**`.
  - **Order 2.V (Blind conformance + cross-lab review):** `crates/{core,dock}/tests/step2_*` + read-only verification by `pv-sol62-high`.
  - **Order 2.6 (Gate & certification):** `crates/wasm/**`, `scripts/**` (retain 15 Step 1 pairs, add 6 closed-loop native-vs-Wasm flights + cross-target action-log replay, and 180/180 public certification flights across 30 seeds x 6 tiers).

### 2026-11-23 Order 2.0 contract critique (`pv-sol62-high`, read-only) and receipt

- **Round 1 critique (`pv-sol62-high`, read-only):** flagged 8 contract ambiguities before freeze (pure `observe(&self)` and call-count-independent replay/hashing; Tier 6 measured `HillBasisBody` `(e_R, e_N)` + channel provenance + measurement-only `actuator_alarm`; exact `R_rel = Rz(yaw) Ry(pitch) Rx(roll)`, `omega_rel_d` scoring basis, and both ring and Note 1 CG lateral speed; reference orbit vs station CoM vs passive ring and frozen tumble composition; authoritative NLERP/linear within-tick interpolation + bounded frontal disc + `classify_zone` geometry argument; `CommandError` precedence, zero-fuel coast vs insufficient-fuel preemption, advisory deferral until pulse completion; realized controllability check + explicit `validate_scenario`; integrator selection `step` vs `step_with_env`, `hash_state` reuse, and `ContactRule::rule_id()` in `config_hash`). All 8 applied.
- **Round 2 re-verification (`pv-sol62-high`, read-only):** caught 6 remaining contract precision items (explicit sampled-grid + analytic CoM sphere sweep contract; full 6-DOF jointly reachable cross-polytope certificate via 6x6 opposite-pair solve instead of independent axis bounds; `R_HD0` described as `D -> H` with columns `(+T, +N, +R)` in `H`; `truth_hash` chaining on immediate `FuelExhausted` preemption aligned across `episode.rs` and `replay.rs`; explicit `initial_state.tick == 0` and brief/target_motion orbital agreement in `validate_scenario`; latest-zone tie-break for multiple deferred `ZoneChanged` events). All 6 applied.
- **Order 2.0 receipt (`b07897e` on `order/2.0`, merged to `main` as `1b23aaf`, `--no-ff`):**
  - Contract is signatures only (`todo!()` bodies); not claimed working.
  - Files changed: `Cargo.toml`, `Cargo.lock`, `crates/core/src/lib.rs`, `crates/dock/Cargo.toml`, `crates/dock/src/{lib,frames,orbit,geometry,contact,scenario,fault,sensor,actuation,events,episode,replay,pilot/mod}.rs`.
  - Checks on `order/2.0` and `main`: `cargo clippy --workspace --all-targets --locked -- -D warnings` (exit 0), `cargo clippy --workspace --lib --locked --target wasm32-unknown-unknown -- -D warnings` (exit 0), `cargo test --workspace --locked --no-run` (exit 0), `cargo test --locked -p spacebench-core` (41/41 passed), `cargo tree -e features -p spacebench-dock` (`libm v0.2.16` with no features).
  - Worktree `/home/boxes/spacebench-wt/order-2-0` removed after merge; branch `order/2.0` kept.

### 2026-12-01 Build Step 2 receipts (Orders 2.1 through 2.6, 2.V) and closeout

- **Order 2.1 receipt (`949781b` on `order/2.1`, merged to `main` as `593b0a3`, `--no-ff`):**
  - Files changed: `crates/core/src/lib.rs`.
  - Implemented explicit-midpoint RK2 `step_with_env` reusing Step 1 RK4 rotational integration verbatim, plus closed-form, convergence, stage-argument, and Step 1 golden-hash tests (46/46 `spacebench-core` tests passing). Worktree removed; branch `order/2.1` kept.
- **Order 2.2 receipt (`368255f` on `order/2.2`, merged to `main` as `546962f`, `--no-ff`):**
  - Files changed: `crates/dock/src/{frames,orbit,geometry,contact}.rs`.
  - Implemented 3-2-1 Euler & moving-port kinematics (including Note 1 CG lateral speed), inertial CW gravity + Hill/tumble target poses, swept tick-interval contact/hull/corridor geometry, and replaceable IDSS Rev F vector-sum referee (10/10 dock unit tests passing). Worktree removed; branch `order/2.2` kept.
- **Order 2.3 receipt (`eaf0963` on `order/2.3`, merged to `main` as `15ef2e6`, `--no-ff`):**
  - Files changed: `crates/dock/src/{fault,scenario,sensor}.rs`.
  - Implemented realized 6-DOF controllability certificate, SplitMix64 multi-domain scenario generator and `validate_scenario`, and fixed 10 Hz quantized sensor pipeline with measurement-only `actuator_alarm` (18/18 dock unit tests passing). Worktree removed; branch `order/2.3` kept.
- **Order 2.4 receipt (`2a786ae` on `order/2.4`, merged to `main` as `d4a9f4d`, `--no-ff`):**
  - Files changed: `crates/dock/src/{actuation,events,episode,replay}.rs`.
  - Implemented command validation precedence, fault-injected actuation, hold dwell & zone latches, deferred advisory interrupts, tick-level `Episode` runner, and 5-stream canonical FNV-1a hashing / pilot-free `replay_commands` (23/23 dock unit tests passing). Worktree removed; branch `order/2.4` kept.
- **Order 2.5 receipt (`c958264` on `order/2.5`, merged to `main` as `04eb472`, `--no-ff`):**
  - Files changed: `crates/dock/src/pilot/mod.rs`.
  - Implemented strict observation-only `ClassicalPilot` (decoupled position/velocity + attitude/target-rate Kalman filters, Tier 4 stuck-on hypothesis ID + residual guard, Tier 5 failed-off single-jet probe, torque-priority wrench allocators, Tier 6 CW/Coriolis/tumble feedforward) and `RandomPilot` negative control (26/26 dock unit tests; 180/180 public seeds `0..30` and 60/60 unseen seeds `1000..1010` docked with 3/3 holds and 0 violations). Worktree removed; branch `order/2.5` kept.
- **Order 2.V receipt (`5b6ebe3` on `order/2.V`, merged to `main` as `4bb527b`, `--no-ff`):**
  - Files changed: `crates/core/tests/step2_env_step.rs`, `crates/dock/tests/step2_{physics_and_referee,episode_and_replay,pilots}.rs`, and audit-fix touches in `crates/dock/src/{events,geometry,lib,scenario,sensor}.rs`.
  - Independent read-only cross-lab audit (`pv-sol62-high`): **0 blockers**, 4 important findings, 3 minor doc fixes. All applied and verified:
    1. Orthogonal closest-approach hull sphere sweep in `geometry.rs` (exact off-grid `f = 0.3` grazing tangent + nearby miss verified).
    2. 3-2-1 Euler-derivative-to-body-rate transform for noisy `rel_rate_body_deg_s` in `sensor.rs` (nonzero-roll regression verified).
    3. Approved benchmark clock (`dt_s`, `min_pulse_ticks`, `sensor_period_ticks`) and tier `idealised`/orbital/tumble invariants enforced in `validate_scenario`.
    4. Expanded conformance tests for zero-fuel coast vs unfunded thrust single truth-hash update, competing deferred advisories & latest-zone selection, full terminal `replay_commands` across all 6 tiers, and Dock `-q`/`-0.0` hash canonicalization.
  - Checks: native + wasm32 Clippy (`-D warnings`) exit 0, 99/99 workspace tests passed, 180/180 release certification passed. Worktree removed; branch `order/2.V` kept.
- **Order 2.6 receipt (`8b9976b` on `order/2.6`, merged to `main` as `e80ded7`, `--no-ff`):**
  - Files changed: `Cargo.lock`, `crates/wasm/Cargo.toml`, `crates/wasm/src/lib.rs`, `crates/wasm/src/bin/native_hash.rs`, `scripts/wasm_hash.mjs`, `scripts/check.ps1`, `scripts/check.sh`.
  - Extended Wasm/native gate with zero-import Dock exports, symmetric `--dock`/`--replay`/`--certify` runners, and POSIX `scripts/check.sh` mirroring `scripts/check.ps1`. `cargo tree -e features -p spacebench-wasm` confirms `libm v0.2.16` with no features and zero new external dependencies. Worktree removed; branch `order/2.6` kept.
- **Final gate on `main` (`e80ded7`, `sh scripts/check.sh` exit 0):**
  - `PASS physics`: 99/99 non-ignored workspace tests (`spacebench-core`: 18 unit + 28 Step 1 contract + 4 Step 2 env; `spacebench-dock`: 27 unit + 9 episode/replay + 6 physics/referee + 3 pilots; 1 ignored release certification test).
  - `PASS clippy`: native `--workspace --all-targets --locked -- -D warnings` and wasm32 `--workspace --lib --locked --target wasm32-unknown-unknown -- -D warnings` exit 0.
  - `PASS determinism`: ABI probe `fedcba9876543210` + 15/15 Step 1 scripted runs bit-identical (200k hashes unchanged: `afbdc94cf80ce4e1`, `19a6fb591dfac18d`, `f1a84622bb31d527`).
  - `PASS dock_parity`: 6/6 tiers (seed 0) bit-identical across native closed-loop, Wasm closed-loop, Wasm replay of native log, and native replay of Wasm log across all 5 hashes (`Docked`, `holds=7`, `violations=0`):
    - Tier 1: `ticks=85529 turns=332 config=7f3a9208632078b5 truth=f8b75dc385d9d9e0 display=99a1ad9c44fed90e command=c0c4d7890b4dc09a outcome_hash=7998f479f37da269`
    - Tier 2: `ticks=88764 turns=347 config=14543565e542a8df truth=bbd5555ee3aee67f display=283f4adc73773783 command=bf0b55def95b7d12 outcome_hash=cac6759d411314e4`
    - Tier 3: `ticks=89276 turns=349 config=85121f646b69a479 truth=ed1d715a8dbbb40b display=fe9ca6c15401ee03 command=763a5a6f01b91a56 outcome_hash=d83e19c13ae3d0cb`
    - Tier 4: `ticks=87930 turns=360 config=2e39aa2bafbcb172 truth=ccc1e44a26d068d8 display=1b77036fb0013ca0 command=fb16e91521c6c500 outcome_hash=bcd8f340537da331`
    - Tier 5: `ticks=90876 turns=358 config=eb5479a1c641c89c truth=98be11f7ad49e4f8 display=c52e09485a1e5207 command=1b9560ac17d36613 outcome_hash=84db01d8ffed216f`
    - Tier 6: `ticks=95373 turns=415 config=a0609fb41265648d truth=fef658d54898e6b3 display=17abe8b625560741 command=150595d26c2569e9 outcome_hash=0116e82ef7078dbd`
  - `PASS certification`: `180/180` docked (30/30 per tier, 3/3 holds, 0 violations; max turns `350 / 359 / 360 / 433 / 360 / 432`, max impulse `49.9 / 81.1 / 77.2 / 550.2 / 78.0 / 83.1 kN·s`).
  - Not verified on this Linux VM: `pwsh -NoProfile -File scripts/check.ps1` (`pwsh` is not installed; `scripts/check.sh` ran the identical gate logic).
- **Build Step 2 status:** complete and green on local `main`. All `order/2.*` worktrees removed; branches retained locally.






## 2026-12-03 Build step 3: text interface, C library, replay export, label tools

### 2026-12-03T12:20Z Decisions by the person

- The person approved the Build Step 3 order split as drafted by the lead (draft kept outside the repository), and decided the five open points:
  1. **Deviation from `DESIGN.md` section 5:** Python reaches the simulator through a plain C ABI shared library loaded with `ctypes` (`crates/ffi`, `python/spacebench_ffi`), not through PyO3 and maturin in `crates/py`. Reason: the host that runs flights installs nothing and has no Rust toolchain. PyO3 can still come later for the public harness.
  2. **Referee read access:** `Episode` gains read-only accessors for `EpisodeTruth` and `Scenario`. The pilot boundary stays a host guarantee. Hidden seeds never enter this repository, and a replay file contains its seed, so no replay of a hidden seed is exported here.
  3. **Contract version:** `CONTRACT_VERSION` and `REPLAY_VERSION` stay at 1. Orders 3.1 and 3.2 add API and change no hashed byte; the proof is that the five hashes per tier recorded above for `e80ded7` do not move.
  4. **Toolchain:** this machine's toolchain stays accepted, as in Build Step 2: rustc 1.100.0, Node 22, no `pwsh` (the gate is `sh scripts/check.sh`), worktrees under `/home/boxes/spacebench-wt/`.
  5. **Verifier:** `pv-sol62-high`, as in Build Step 2.
- Approved order split (no two orders share a path; the lead alone edits the root `Cargo.toml`, `Cargo.lock`, every crate's `Cargo.toml`, `ORDERS.md`, branches, worktrees and merges):
  - **Order 3.0 (Contract):** signature-only skeletons of every path below, `todo!()` bodies, grammar and C header as doc comments.
  - **Order 3.1 (Referee read access):** `crates/dock/src/episode.rs`.
  - **Order 3.2 (Executed-command hook):** `crates/dock/src/pilot/mod.rs`.
  - **Order 3.3 (Text interface):** `crates/text/**`.
  - **Order 3.4 (C ABI library):** `crates/ffi/**`, `python/spacebench_ffi/**`.
  - **Order 3.5 (Replay and truth export):** `crates/export/**`.
  - **Order 3.6 (Baselines and oracle labels):** `crates/labels/**`.
  - **Order 3.7 (Wasm step and observe):** `crates/wasm/**`, `scripts/**`.
  - **Order 3.V (Blind conformance + cross-lab review):** `crates/*/tests/step3_*` + read-only verification by `pv-sol62-high`.
- Dependencies: 3.1, 3.2 and 3.3 need 3.0. 3.4 needs 3.1, 3.2, 3.3 and 3.6. 3.5 needs 3.1 and 3.3. 3.6 needs 3.2 and 3.3. 3.7 needs 3.3. 3.V needs all.
- Clarifications the lead made to the draft while writing the contract, for the person to see:
  - The replay export records the five chained hashes after every turn, not every N ticks. `Episode` exposes hashes per turn only, and the truth hash is already chained over every tick.
  - The text crate also gets `parse_display`, so a test can prove the text loses nothing: the classical pilot flown from parsed text must give the same five hashes.
  - The 16-level ladder is not a second grammar. Both encodings share one action grammar; the ladder encoding only narrows the legal tick values.
  - Order 3.4 now depends on Order 3.6, because the library serves the coast rule and the lookahead teacher from `crates/labels` instead of holding a second copy.

### 2026-12-03T12:20Z Order 3.0: contract (signatures only)

- Droid `pv-haiku-xhigh`. Branch `order/3.0`. Worktree `/home/boxes/spacebench-wt/order-3-0`.
- Intent: freeze names, types, error enums, the text grammar and the C ABI before any body is written, so the parallel orders cannot drift.
- Lead's part, committed on the branch before the worker starts: root `Cargo.toml` members, `Cargo.lock`, and the `Cargo.toml` of `crates/text`, `crates/labels`, `crates/export`, `crates/ffi` and `crates/wasm`.
- Allowed paths for the worker: `crates/text/src/**`, `crates/labels/src/**`, `crates/export/src/**`, `crates/ffi/src/**`, `python/spacebench_ffi/**`, `crates/wasm/src/lib.rs`, `crates/dock/src/episode.rs`, `crates/dock/src/pilot/mod.rs`. In the two `crates/dock` files and in `crates/wasm/src/lib.rs` it adds signatures only and changes no existing line.
- Told: the contract specification written by the lead (`/home/boxes/spacebench-handoff/order-3.0-contract.md`), `AGENTS.md`, and the existing public API of `crates/dock`.
- Not told: what the Python host is for.
- Checks: `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo clippy --workspace --lib --locked --target wasm32-unknown-unknown -- -D warnings`, `cargo test --workspace --locked --no-run`, `cargo test --locked -p spacebench-core`, `cargo test --locked -p spacebench-dock`.
- Expected result: compiles; existing `spacebench-core` and `spacebench-dock` tests still pass, because nothing existing calls a new `todo!()` body. Not called working.
- Before freeze: a read-only critique of the contract by `pv-opus-high`.

### 2026-12-03T13:21Z Order 3.0 pre-freeze critique (lead, read-only) and receipt

- **Deviation, accepted by the person:** the critique named above for `pv-opus-high` was started and then stopped by the person before it produced a finding. The lead did the critique itself. The same session wrote the specification, so this critique is not independent; Order 3.V remains the independent cross-lab check.
- **Critique findings, all applied in `58b1425` (signatures and doc comments only, every body still `todo!()`):**
  1. Blocking: a safe `pub extern "C" fn` that dereferences a raw-pointer argument fails `clippy::not_unsafe_ptr_arg_deref` under `-D warnings` (shown by a probe crate), so the C ABI could not have been implemented as written. Every pointer-taking export in `crates/ffi` is now `pub unsafe extern "C" fn` with a `# Safety` section.
  2. `crates/ffi`: new status `SB_ERR_EPISODE_ENDED = -12` for a teacher query after the terminal outcome; `SB_MAX_HANDLES = 65536`; the table lock covers the slot lookup only and each slot has its own lock; the reference flight is computed at the first oracle request, not in `sb_new`; a rejected action leaves `decide` un-run; explicit null-pointer rules and an updated error precedence list.
  3. `crates/labels`: `fly` takes the `ActionEncoding`; under `Ladder16` the executed command is `project_to_ladder16` of the rule's result; `Random` holds no classical pilot; `BudgetOracle` with no strict reference flies the classical flight; `FlightSummary::reference`; the oracle's two budget tests are exact expressions; a rollout cap `MAX_TURNS_PER_FLIGHT`; `sb_labels` CSV gains `encoding` and `reference_turns`.
  4. `crates/text` action: tokenisation defined; the error precedence list replaced by a six-step reading procedure; `project_to_ladder16` as four ordered steps with "nearest" defined as the smallest `fabs(log(a) - log(b))`, ascending search, lower value wins a tie.
  5. `crates/text` display: `MAX_FIXED_INTEGER = 1 << 50` bounds the lossless rule (a probe of 20,000,000 cases found the `round(v / q) * q` round trip bit-exact below `2^51` for quanta `1e-1` to `1e-9`); `DisplayRenderError::Unrepresentable`; the parser accepts exactly what the renderer writes; for `DisplayParseError` the variant and line are contractual, `field` and `cause` only for a single wrong token.
  6. `crates/export`: the header records `random_seed` for a random source. `crates/wasm`: the action scratch buffer is at least 256 bytes. `python/spacebench_ffi`: mirrors the new constants; `SpaceBenchError(status, detail, message)`.
  - Checked and left unchanged: the `crates/dock` additions, the fifteen-line display layout against every `PilotDisplay` field and enum variant, the brief field list against `PublicBrief` and `DockGeometry`, and agreement of the C header, the Rust signatures and the `ctypes` prototypes.
- **Order 3.0 receipt (`fe5d862` lead manifests, `70cea5b` worker `pv-haiku-xhigh`, `58b1425` lead critique fixes, on `order/3.0`; merged to `main` as `691c062`, `--no-ff`; accepted by the person):**
  - Contract is signatures only (`todo!()` bodies); not claimed working. No new function has been run. The C header has not been compiled by a C compiler, no shared library has been loaded from Python, and no new Wasm export has been called.
  - Branch diff `28bb488..58b1425` (20 files, +1772/-1) lies inside the lead paths (`Cargo.toml`, `Cargo.lock`, crate manifests) and the worker's allowed paths. In `crates/dock/src/episode.rs`, `crates/dock/src/pilot/mod.rs` and `crates/wasm/src/lib.rs` only lines were added. Main tree: no stray files.
  - Checks rerun by the lead in the worktree at `58b1425`: native Clippy `--workspace --all-targets --locked -- -D warnings` exit 0; wasm32 `--workspace --lib` Clippy exit 0; `cargo test --workspace --locked --no-run` exit 0; `spacebench-core` 50 passed; `spacebench-dock` 45 passed, 1 ignored.
  - Gate on `main` after the merge (`691c062`, `sh scripts/check.sh` exit 0): `PASS physics` (95 passed, 1 ignored: core 18 + 28 + 4, dock 27 + 9 + 6 + 3), `PASS clippy`, `PASS determinism`, `PASS dock_parity` with all six tier lines equal to the values recorded above for `e80ded7`, `PASS certification` 180/180 (max turns `350 / 359 / 360 / 433 / 360 / 432`).
  - Not part of the gate and not fixed: `cargo fmt --check` reports differences in files that predate this order.
  - Worktree `/home/boxes/spacebench-wt/order-3-0` removed after the merge; branch `order/3.0` kept. `.gitignore` gains `__pycache__/` and `*.pyc` (lead).
- **Pushes:** branches of this repository reach `origin` through the machine's automatic backup, not through the lead. The person confirmed this is expected. The lead still never pushes.

### 2026-12-03T13:21Z Orders 3.1, 3.2 and 3.3 (dispatched together)

- Common to the three: droid `pv-haiku-xhigh`, one worker each; base commit is the `main` commit that records these lines; told `AGENTS.md`, the rules file `/home/boxes/spacebench-handoff/order-3.x-rules.md` and its own order file; not told what the Python host is for, and not told about the other orders beyond which `todo!()` bodies are not its own. Pinned values are the six tier lines recorded above for `e80ded7`.
- **Order 3.1 (Referee read access).** Branch `order/3.1`, worktree `/home/boxes/spacebench-wt/order-3-1`, order file `/home/boxes/spacebench-handoff/order-3.1.md`.
  - Allowed path: `crates/dock/src/episode.rs`.
  - Intent: bodies of `Episode::truth` and `Episode::scenario`, with unit tests that the reads agree with the existing public reads and change no hash.
  - Checks: `sh scripts/check.sh` exit 0 with the six pinned tier lines unchanged and certification 180/180; `cargo test --locked -p spacebench-dock` with the new tests.
  - Expected result: green, no hash changed.
- **Order 3.2 (Executed-command hook).** Branch `order/3.2`, worktree `/home/boxes/spacebench-wt/order-3-2`, order file `/home/boxes/spacebench-handoff/order-3.2.md`.
  - Allowed paths: `crates/dock/src/pilot/mod.rs` and the new file `crates/dock/tests/hook_note_executed.rs`.
  - Lead's change to the approved split, for the person to see: the new test file is added to this order's paths. The existing test `pilot_module_preserves_strict_observation_only_import_boundary` fails when a non-comment line of `pilot/mod.rs` names `Episode`, so a flight test cannot live in that file. No other order owns the new path.
  - Intent: body of `ClassicalPilot::note_executed`. Tests: a flight that calls the hook with the decided command gives the pinned hashes on all six tiers; a Tier 1 seed 0 flight with pure coasts stretched four times and the hook called is a strict success; the hook changes the next decision when told a different firing command.
  - Checks: `sh scripts/check.sh` exit 0 with the six pinned tier lines unchanged and certification 180/180; `cargo test --locked -p spacebench-dock` with the new tests and the import-boundary test.
  - Expected result: green, no hash changed.
  - Lead's reading of the source, not yet shown by a run: `last_cmd` is read only through `on_ticks` (`pilot/mod.rs` lines 413, 515, 563, 710, 767, 801 at `691c062`). A stretched pure coast has the same `on_ticks` as the decided one, so the hook should not change coast-rule or oracle flights; it matters for noise and for ladder projection.
- **Order 3.3 (Text interface).** Branch `order/3.3`, worktree `/home/boxes/spacebench-wt/order-3-3`, order file `/home/boxes/spacebench-handoff/order-3.3.md`.
  - Allowed paths: `crates/text/src/**` and new files `crates/text/tests/*.rs` whose names do not start with `step3_`. Not `crates/text/Cargo.toml`.
  - Intent: bodies of the nine functions of `spacebench-text`, `no_std`, no heap, no `unsafe`.
  - Checks: native and wasm32 Clippy `-D warnings` exit 0; `cargo build --locked -p spacebench-text --lib --release --target wasm32-unknown-unknown` exit 0; `cargo test --locked -p spacebench-text`; `cargo test --release --locked -p spacebench-text -- --ignored` (180-flight action round trip and display round trip, seeds 0 to 29, six tiers); the classical pilot flown from parsed display text and parsed action text gives the six pinned tier lines; `spacebench-core` and `spacebench-dock` tests still pass; no `todo!(` and no non-ASCII byte left in `crates/text`.
  - Expected result: green on its own checks. Byte equality of the text between native and Wasm is not shown by this order; Order 3.7 adds that gate. The worker reports a per-tier FNV-1a fingerprint of the native text for that comparison.

### 2026-12-03T14:49Z Receipts for Orders 3.1, 3.2 and 3.3 (accepted by the person)

- **Order 3.1 receipt (`8f64e94` on `order/3.1`, merged to `main` as `ac28ea6`, `--no-ff`):**
  - Files changed: `crates/dock/src/episode.rs` (+130/-2), inside the allowed path. `Episode::truth` returns `&self.truth` and `Episode::scenario` returns `&self.scenario`; signatures and doc comments unchanged.
  - Three unit tests: truth agrees with `metrics()` and `outcome()` on a fresh episode, after 20 turns and at docking (Tier 1 seed 0); `scenario()` equals `generate_scenario` on six tiers, seeds 0 and 7; truth and scenario reads between turns leave `TurnReport` and `hashes()` equal after every turn of a whole flight.
  - Lead rerun in the worktree: `sh scripts/check.sh` exit 0, five gates `PASS`, six pinned tier lines unchanged, certification 180/180; dock unit tests 30 passed.
- **Order 3.2 receipt (`67c623e` on `order/3.2`, merged to `main` as `d803db9`, `--no-ff`):**
  - Files changed: `crates/dock/src/pilot/mod.rs` (+1/-2) and the new `crates/dock/tests/hook_note_executed.rs` (+218), inside the allowed paths. The body of `note_executed` is `self.last_cmd = cmd;`; signature and doc comment unchanged.
  - Three integration tests, numbers from the lead's rerun with `--nocapture`:
    1. The hook called with the decided command after every turn gives the six pinned tier lines on all six tiers.
    2. Tier 1 seed 0 with every pure coast multiplied by 4 (capped at `max_turn_ticks`) and the hook called: `Docked`, three holds, zero violations, `turns=165 ticks=85167 total_impulse_n_s=47548.0`, 56 stretched turns. The plain flight is 332 turns and 85529 ticks.
    3. A twin pilot told a different firing command (jet 0 at the minimum pulse) decides differently at `0 / 0 / 185 / 326 / 194 / 202` of `331 / 346 / 348 / 359 / 357 / 414` decision points on Tiers 1 to 6, seed 0. The test asserts the total is above zero, not each tier.
  - Finding: on Tiers 1 and 2 the pilot never reads its last command, so the hook has no effect there. On Tiers 3 to 6 it does. This supports the lead's reading recorded above; whether coast-rule and oracle flights are unchanged by the hook is still to be measured by Order 3.6.
  - Lead rerun in the worktree: `sh scripts/check.sh` exit 0, five gates `PASS`, six pinned tier lines unchanged, certification 180/180.
- **Order 3.3 receipt (`31111db` on `order/3.3`, seven worker commits, plus lead commit `54ecacb`; merged to `main` as `8404d83`, `--no-ff`):**
  - Files changed: `crates/text/src/{action,brief,display,lib}.rs` and the new `crates/text/tests/{action_text,brief_text,display_text,flight_text}.rs` (8 files, +3908/-21), inside the allowed paths. All nine function bodies written; public signatures, types, constants and contract doc comments unchanged.
  - Lead commit `54ecacb`: removed the stale line "Contract status: signatures, types, constants and doc comments only." from the crate doc. The worker had left it because its order allowed removing only the other sentence.
  - Lead rerun in the worktree at `31111db`: native Clippy and wasm32 `--lib` Clippy `-D warnings` exit 0; `cargo build --locked -p spacebench-text --lib --release --target wasm32-unknown-unknown` exit 0; `cargo test --locked -p spacebench-text` 54 passed, 2 ignored (16 action, 12 brief, 23 display, 3 flight); `cargo test --release --locked -p spacebench-text -- --ignored` 2 passed: `display lossless: flights=180 docked=180 turns=65169 displays=130338` and `action round trip: flights=180 docked=180 commands=65169` (six tiers, seeds 0 to 29); `spacebench-core` 50 passed; `spacebench-dock` 45 passed, 1 ignored; no `todo!(`, no non-ASCII byte, and no `unsafe`, `std`, `unwrap`, `expect` or `#[allow]` in `crates/text/src`.
  - The classical pilot flown from `parse_display(render_display(..))` with its command executed as `parse_action(render_action(..))` ends at the six pinned tier lines on all six tiers, seed 0.
  - Native text fingerprints (FNV-1a 64 over the `Ticks` brief text, then every display text of the classical flight, seed 0), for Order 3.7 to compare with the Wasm build: Tier 1 `0x2f35d80084dc5055`, Tier 2 `0x153fc69165ebe234`, Tier 3 `0xb82cd9b9353e6ad6`, Tier 4 `0xa187262501a16050`, Tier 5 `0x85b667c7790c47ff`, Tier 6 `0x6ddbb3777a508218`. Brief text is 4384 to 4391 bytes under `Ticks`.
  - Lead's independent probe (a throwaway program outside the repository, Tier 1 seed 2000): the flight flown through the text docked in 347 turns; display text is 442 bytes on average and 470 at most; thirteen malformed actions returned the documented errors.
  - Not shown: byte equality of the text between native and Wasm (Order 3.7). Known and left: some nominal thruster torques print as `-0` in the brief, which follows the contract's `Display` rule.
- **Gate on `main` after the three merges (`8404d83`, `sh scripts/check.sh` exit 0):** `PASS physics` (155 passed, 3 ignored: core 18 + 28 + 4; dock 30 + 3 + 9 + 6 + 3; text 16 + 12 + 23 + 3), `PASS clippy`, `PASS determinism`, `PASS dock_parity` with all six tier lines equal to the values recorded above for `e80ded7`, `PASS certification` 180/180.
- Worktrees `order-3-1`, `order-3-2` and `order-3-3` removed after the merges; branches kept.

### 2026-12-03T14:49Z Orders 3.5 and 3.6 (dispatched together)

- Common to both: droid `pv-haiku-xhigh`, one worker each; base commit is the `main` commit that records these lines; told `AGENTS.md`, `/home/boxes/spacebench-handoff/order-3.x-rules.md` and its own order file; not told what the Python host is for. Pinned values are the six tier lines recorded above for `e80ded7`.
- **Order 3.5 (Replay and truth export).** Branch `order/3.5`, worktree `/home/boxes/spacebench-wt/order-3-5`, order file `/home/boxes/spacebench-handoff/order-3.5.md`.
  - Allowed paths: `crates/export/src/**` and new files `crates/export/tests/*.rs` whose names do not start with `step3_`. Not `crates/export/Cargo.toml`.
  - Intent: bodies of `parse_command_log`, `write_replay` and the `sb_export` binary.
  - Checks: native and wasm32 Clippy `-D warnings` exit 0; `cargo test --locked -p spacebench-export`; exports of the classical pilot on six tiers, seed 0, end at the six pinned tier lines; the exported actions replayed through `parse_command_log` and `write_replay`, and through `replay_commands`, give the same hashes; every line of a Tier 1 seed 2000 export is valid JSON by `python3`; the final `ring_range_m` of that flight is reported (an earlier throwaway prototype printed 0.00 m); no `todo!(` and no non-ASCII byte left in `crates/export`.
  - Expected result: green.
- **Order 3.6 (Baselines and oracle labels).** Branch `order/3.6`, worktree `/home/boxes/spacebench-wt/order-3-6`, order file `/home/boxes/spacebench-handoff/order-3.6.md`.
  - Allowed paths: `crates/labels/src/**` and new files `crates/labels/tests/*.rs` whose names do not start with `step3_`. Not `crates/labels/Cargo.toml`.
  - Intent: bodies of `is_strict_success`, `reference_flight`, `stretch_pure_coast`, `oracle_coast`, `fly` and the `sb_labels` binary.
  - Checks: native and wasm32 Clippy `-D warnings` exit 0; `cargo test --locked -p spacebench-labels` and its `--release -- --ignored` tests; `sb_labels` output byte-identical for 1 and 4 threads; no `todo!(` and no non-ASCII byte left in `crates/labels`.
  - Measured runs, reported and not a pass condition, with the earlier throwaway-prototype numbers next to them: classical on seeds 2000 to 2029 (178/180 strict); rule times 4 on the same seeds (180/180, turns 0.617 times classical); random (0/180); oracle on seeds 2000 to 2009 (60/60, turns 0.494 times classical); classical and rule times 4 under `ladder16` (the prototype's 167/180 used a different projection rule). The worker is told not to change code to move a number.
  - Expected result: green on Clippy and tests; success counts and ratios are a reported result.

### 2026-12-03T14:58Z Order 3.7 (dispatched while 3.5 and 3.6 run)

- Order 3.7 needs only Order 3.3, which is merged, and shares no path with Orders 3.5 and 3.6, so the lead dispatches it now instead of after them.
- **Order 3.7 (Wasm step and observe).** Droid `pv-haiku-xhigh`. Branch `order/3.7`, worktree `/home/boxes/spacebench-wt/order-3-7`, order file `/home/boxes/spacebench-handoff/order-3.7.md`. Base commit: the `main` commit that records these lines.
  - Allowed paths: `crates/wasm/src/**` and `scripts/**`. Not `crates/wasm/Cargo.toml`.
  - Intent: bodies of the nine `spacebench_text_*` exports; a native mode `native_hash --text` and a Node mode `wasm_hash.mjs --text` that fly the same flight through the text; a sixth gate `text_parity` in `scripts/check.sh` and `scripts/check.ps1`.
  - Text fingerprint used by this gate: FNV-1a 64 over the `Ticks` brief text, the display text before the first turn, and the display text after each accepted turn (`turns + 1` displays). This is not the definition of the Order 3.3 fingerprints recorded above (those hash two displays per turn), so the two sets of numbers are not comparable; the gate compares native with Wasm under one definition.
  - Checks: `sh scripts/check.sh` exit 0 with six `PASS` lines; the six pinned `dock_parity` tier lines unchanged; six `text_parity` lines with the same ticks, turns and five hashes, identical between native and Wasm, with their `text_fnv`; a negative control (one changed byte in an action file changes the Node result); the `--text-errors` refusals (codes 1, 4, 5, 6, 7 with hashes unchanged, then 0); the `.wasm` size; no `todo!(` left in `crates/wasm`.
  - Expected result: green, six gates, no existing hash changed. `scripts/check.ps1` cannot be run on this machine.
  - Told: `AGENTS.md`, the rules file and its order file. Not told: what the Python host is for.

### 2026-12-05T02:21Z Receipt for Order 3.7 (accepted by the person)

- Note on the record: Orders 3.5 and 3.6 were interrupted by a session restart; their
  uncommitted work survived in their worktrees and the same workers were resumed with their
  context.
- **Order 3.7 receipt (`4863040` on `order/3.7`, merged to `main` as `3a0555c`, `--no-ff`):**
  - Files changed: `crates/wasm/src/lib.rs`, `crates/wasm/src/bin/native_hash.rs`,
    `scripts/wasm_hash.mjs`, `scripts/check.sh`, `scripts/check.ps1` (5 files, +527/-20),
    inside the allowed paths. The nine `spacebench_text_*` exports keep their frozen
    signatures and doc comments; the step codes 1, 4, 5, 6, 7 match the frozen comment.
  - One change beyond the contract wording, inside the allowed paths: `summarize_episode` in
    `crates/wasm/src/lib.rs` went from private to `pub` so the `native_hash` bin shares it.
  - Lead rerun in the worktree (`sh scripts/check.sh`, log `/tmp/gate_wt_3_7.log`): exit 0,
    six gates `PASS`. The six pinned `dock_parity` tier lines are unchanged. Six
    `text_parity` lines are identical between native and Wasm and equal to the pinned lines,
    with `text_fnv` values for tiers 1 to 6: `c9ff24018a556db6`, `d75f679f4a57d89e`,
    `ad97999404e13ed0`, `18227aa655d2310a`, `e497383e5592f1c7`, `f012d785b575bd66`.
    `--text-errors` passes 6 of 6 expectations (codes 1, 4, 5, 6, 7 leave the observable
    state unchanged; `coast 1` is accepted and changes it). The `.wasm` is 216295 bytes
    (was 186515).
  - Worker's negative control (read by the lead, not rerun): one byte changed in the Tier 1
    action file (`coast 60` to `coast 61`) changes the Node result (`ticks=85528`,
    `text_fnv=6b3659b44bd49e26`), so the parity check does fail on a mismatch.
  - Buffer headroom measured by the worker on all tiers through the Wasm text exports: brief
    4384 to 4391 bytes, largest display 521 bytes, both under the 16384-byte output buffer.
  - Not verified: `scripts/check.ps1` (no PowerShell on this machine; the new
    `Invoke-TextParityGate` was reviewed by eye only). Toolchain here is rustc 1.100.0 and
    Node 22, not the `AGENTS.md` versions, as accepted with the split. The doc comment on
    `spacebench_text_step` says "negated" while listing positive codes; the codes match the
    FFI numbering and the text is frozen.
  - Noted: in `scripts/check.sh` the cleanup trap of the text gate replaces the one of the
    dock gate; the dock gate's temporary directory is already removed by then, so nothing is
    left behind.
- **Gate on `main` after the merge (`3a0555c`, `sh scripts/check.sh` exit 0, log `/tmp/gate_main_3_7.log`):**
  `PASS physics` (155 passed, 3 ignored), `PASS clippy`, `PASS determinism`,
  `PASS dock_parity` (six pinned tier lines equal to `e80ded7`), `PASS text_parity`
  (six tiers match native vs Wasm, `.wasm` 216295 bytes, 6/6 text-errors),
  `PASS certification` 180/180.
- Worktree `order-3-7` removed after the merge; branch `order/3.7` kept.

### 2026-12-05T02:44Z Receipts for Orders 3.5 and 3.6 (accepted by the person)

- **Order 3.5 receipt (`cc1f5c0` on `order/3.5`, merged to `main` as `62701cd`, `--no-ff`):**
  - Files changed: `crates/export/src/{lib.rs,bin/sb_export.rs}` and the new
    `crates/export/tests/{command_log_and_cli.rs,replay_export.rs}` (4 files, +1758/-13),
    inside the allowed paths. `parse_command_log`, `write_replay` and `sb_export` bodies
    written; frozen signatures, types, constants and doc comments unchanged (only the two
    "Contract status" sentences removed). Three `.expect(...)` calls carry `// reason:`
    comments; zero `unsafe` or `#[allow]`.
  - True quantities from the referee's own functions: `ring_range_m` (`-d_ring_d[0]`) and
    `ring_lateral_m` (`[d_ring_d[1], d_ring_d[2]]`) from
    `spacebench_dock::frames::relative_ring_kinematics` with `orbit::target_pose` at the same
    tick. No physics re-derived.
  - Lead rerun in the worktree (log `/tmp/lead_rerun_3_5_and_3_6.log`): native and wasm32
    `--lib` Clippy `-D warnings` exit 0; `cargo test --locked -p spacebench-export` 25 passed,
    0 failed (16 `command_log_and_cli`, 9 `replay_export`); no `todo!(` and no non-ASCII byte
    in `crates/export`.
  - Lead release export of Tier 1 seed 2000 (`sb_export --tier 1 --seed 2000 --pilot classical`):
    exit 0, 392,169 bytes, 350 valid JSON lines (`python3` `json.loads`: header, turns 0 to
    347, footer), last turn tick `88594`, final `ring_range_m = -0.0002676352344970212` m
    (magnitude below the 0.005 m finding threshold; consistent with the prototype's `0.00` m),
    `ring_lateral_m = [0, 0]`, footer `docked`, holds `[true, true, true]`, 0 violations,
    hashes `config=9aa62ae81d3afb49 truth=5bc45bdc6869800a display=7eb5a40c5b8451db
    command=0f6e749f9740d99a outcome=ed12948b05950a39`.
- **Order 3.6 receipt (`defcd58` on `order/3.6`, merged to `main` as `95ae8f6`, `--no-ff`):**
  - Files changed: `crates/labels/src/{lib.rs,bin/sb_labels.rs}` and the new
    `crates/labels/tests/{fly_pins,oracle_and_reference,sb_labels_cli,stretch_and_success}.rs`
    (6 files, +2222/-20), inside the allowed paths. All five library functions and `sb_labels`
    implemented; frozen signatures, types, constants and doc comments unchanged (only the two
    "Contract status" sentences removed). Zero `unsafe`, `#[allow]`, `unwrap` or `expect` in
    `crates/labels/src`.
  - Lead rerun in the worktree (log `/tmp/lead_rerun_3_5_and_3_6.log`): native and wasm32
    `--lib` Clippy `-D warnings` exit 0; `cargo test --locked -p spacebench-labels` 27 passed,
    5 ignored, 0 failed (`5 + 8 + 5 + 9`); `cargo test --release --locked -p spacebench-labels
    -- --ignored` 5 passed, 0 failed (`3 + 2`, including byte-identical `--threads 1` vs
    `--threads 4` on `rule:4` `ladder16` and oracle); no `todo!(` and no non-ASCII byte in
    `crates/labels`.
  - Measured runs (reported results, not pass conditions; no code tuned). Worker ran all seven
    release `sb_labels --threads 4` sets; lead independently reran `classical`, `rule:4`,
    `classical ladder16`, `rule:4 ladder16` (180 flights each) and `oracle` seeds `2000..2001`
    (12 flights) and confirmed every CSV row is byte-identical (`mismatches=0`):
    - `classical`, `ticks`, seeds `2000..2029`: 178/180 strict (fail: T5/2020, T6/2027),
      64,781 turns, 23,495,872 N s impulse.
    - `rule:4`, `ticks`, seeds `2000..2029`: 180/180 strict, 39,811 turns (`0.6145x` classical;
      worker prose rounded as `0.6147`), 23,609,256 N s (`1.0048x`).
    - `random`, `ticks`, seeds `2000..2029` (worker run, not rerun by lead): 0/180 strict,
      224,864 turns, 32,484,768 N s.
    - `oracle`, `ticks`, seeds `2000..2009` (worker 60 flights; lead verified 12 flights):
      60/60 strict, 10,661 turns vs 21,588 classical (`0.4938x`), 8,092,740 vs 7,811,312 N s
      (`1.0360x`); per-tier turns ratios T1 `0.3025`, T2 `0.4709`, T3 `0.3788`, T4 `1.0000`,
      T5 `0.4251`, T6 `0.3841`. Finding: Tier 4 is `1.0000x` for both `rule:4` and `oracle`
      because the stuck-on thruster leaves no pure coasts in classical flights.
    - `classical`, `ladder16`, seeds `2000..2029`: 179/180 strict (fail: T6/2023; up from
      167/180 under the old prototype projection), 63,349 turns, 23,624,620 N s.
    - `rule:4`, `ladder16`, seeds `2000..2029`: 178/180 strict (fail: T5/2019, T6/2005),
      38,923 turns (`0.6008x` classical `ticks`), 23,893,574 N s (`1.0169x`).
- **Gate on `main` after both merges (`95ae8f6`, `sh scripts/check.sh` exit 0, log `/tmp/gate_main_3_56.log`):**
  `PASS physics` (207 passed, 8 ignored: core 50, dock 51/1, export 25, labels 27/5, text 54/2), `PASS clippy`, `PASS determinism`, `PASS dock_parity` (six pinned tier lines equal to `e80ded7`), `PASS text_parity` (six tiers match native vs Wasm, `.wasm` 216295 bytes, 6/6 text-errors), `PASS certification` 180/180.
- Worktrees `order-3-5` and `order-3-6` removed after the merges; branches `order/3.5` and
  `order/3.6` kept.

### 2026-12-05T02:44Z Order 3.4 (dispatched)

- **Order 3.4 (C ABI shared library and Python wrapper).** Droid `pv-haiku-xhigh`. Branch
  `order/3.4`, worktree `/home/boxes/spacebench-wt/order-3-4`, order file
  `/home/boxes/spacebench-handoff/order-3.4.md`. Base commit: the `main` commit that records
  these lines.
  - Allowed paths: `crates/ffi/src/**`, new files `crates/ffi/tests/*.rs` whose names do not
    start with `step3_`, and `python/spacebench_ffi/**`. Not `crates/ffi/Cargo.toml`.
  - Intent: bodies of the eleven `sb_*` C ABI exports in `crates/ffi/src/lib.rs`, the Python
    `ctypes` wrapper in `python/spacebench_ffi/__init__.py`, and the standalone check script
    `python/spacebench_ffi/selftest.py`.
  - Checks: host and wasm32 `--lib` Clippy `-D warnings` exit 0; `cargo test --locked -p
    spacebench-ffi` and `--release -- --ignored`; release `libspacebench_dock_ffi.so` built,
    stripped size `< 10 MB`, `nm -D` shows exactly the eleven `sb_` exports, highest `GLIBC_`
    symbol `<= 2.39`, `ldd` reported; C header from the crate doc compiled and run with `cc`;
    `python3 python/spacebench_ffi/selftest.py target/release/libspacebench_dock_ffi.so` exit 0
    (six tiers seed 0 pinned hashes, error handling, clone/close, 4-thread flight, turns/s);
    Python AST parse; no `todo!(`, no `NotImplementedError`, no non-ASCII byte, no
    `__pycache__`.
  - Expected result: green on all checks above.
  - Told: `AGENTS.md`, `/home/boxes/spacebench-handoff/order-3.x-rules.md` and
    `/home/boxes/spacebench-handoff/order-3.4.md`. Not told: what the Python host is for.

### 2026-12-05T04:46Z Receipt for Order 3.4 (accepted by the person)

- **Order 3.4 receipt (`492dda1` on `order/3.4`, merged to `main` as `6530c4b`, `--no-ff`):**
  - Files changed: `crates/ffi/src/{boundary,codes,lib,messages,session,table}.rs`,
    `crates/ffi/tests/{abi_table,contract}.rs`, `python/spacebench_ffi/{__init__,selftest}.py`
    (10 files, +2274/-39), inside the allowed paths. Frozen constants, structs, export
    signatures, `PROTOTYPES` and contract doc comments unchanged (only the authorized
    "Contract status" notes removed). All 46 `unsafe`, `#[allow]`, `unwrap` and `expect`
    sites in `crates/ffi` carry a one-line reason comment.
  - Lead rerun in the worktree (`492dda1`): native `--all-targets` and wasm32 `--lib` Clippy
    `-D warnings` exit 0; `cargo test --locked -p spacebench-ffi` 27 passed, 1 ignored
    (`abi_table` 1/1, `contract` 26/26); `cargo test --release --locked -p spacebench-ffi
    -- --ignored` 1 passed (`budget_oracle_matches_labels_on_tier_one`, 56.47 s); release
    `libspacebench_dock_ffi.so` is 679,088 bytes (559,896 bytes after
    `strip --strip-unneeded`, under 1 MB); `nm -D --defined-only` shows exactly the eleven
    `sb_*` exports; highest `GLIBC_` version in `objdump -T` is `GLIBC_2.34`
    (`pthread_key_create`, `pthread_key_delete`, `pthread_setspecific`); `ldd` links only
    `libc.so.6` and `libgcc_s.so.1`; C11 `-Wall -Wextra -Werror` round-trip against the
    header extracted from `crates/ffi/src/lib.rs` passed (`sizeof=(40,40,20)`,
    `display_len=437`, `turn_ticks=60`); `python3 python/spacebench_ffi/selftest.py` passed
    18 of 18 checks (six tiers seed 0 match pinned hashes, 4-thread flight passes, info
    timing: Tier 1 seed 0 332 turns in 0.330 s = 1,006 turns/s through Python); 0 non-ASCII
    bytes, 0 `todo!(` / `NotImplementedError`, 0 `__pycache__`, Python `ast.parse` OK.
  - Not verified: `scripts/check.ps1` (no `pwsh`), Windows/macOS builds, peak RSS during the
    65,536-handle test, and rustc 1.94.1 (verified on rustc 1.100.0).
- **Gate on `main` after the merge (`6530c4b`, `sh scripts/check.sh` exit 0, log `/tmp/gate_main_3_4.log`):**
  `PASS physics` (234 passed, 9 ignored: core 50, dock 51/1, export 25, ffi 27/1, labels 27/5,
  text 54/2), `PASS clippy`, `PASS determinism`, `PASS dock_parity` (six pinned tier lines
  equal to `e80ded7`), `PASS text_parity` (six tiers match native vs Wasm, 6/6 text-errors),
  `PASS certification` 180/180.
- Worktree `order-3-4` removed after the merge; branch `order/3.4` kept.

### 2026-12-05T04:46Z Order 3.V (dispatched)

- **Order 3.V (Blind conformance tests and cross-lab review).** Droid `pv-sol62-high`. Branch
  `order/3.V`, worktree `/home/boxes/spacebench-wt/order-3-V`, order file
  `/home/boxes/spacebench-handoff/order-3.V.md`. Base commit: the `main` commit that records
  these lines.
  - Allowed paths: new test files `crates/<crate>/tests/step3_*.rs` in `crates/dock`,
    `crates/text`, `crates/labels`, `crates/export`, `crates/ffi`, and new files
    `python/spacebench_ffi/step3_*.py`. Nothing else. No source, existing test, script or
    manifest edit.
  - Intent: independent cross-lab conformance test suite written strictly from the frozen
    contract docs (blind to builder tests, `selftest.py`, `#[cfg(test)]`, and `ORDERS.md`
    receipts after 3.0), plus source review for information leaks, `unsafe` soundness,
    determinism, stubs, and undocumented behavior.
  - Checks: `cargo clippy --workspace --all-targets --locked -- -D warnings`,
    `cargo test --locked --workspace`, `cargo test --release --locked --workspace -- --ignored`,
    release `libspacebench_dock_ffi.so` + `python/spacebench_ffi/step3_conformance.py`, and
    `sh scripts/check.sh`.
  - Expected result: every contract-conformance test passes or stays failing in the commit as
    a numbered finding; no source fixes in this order.
  - Told: `AGENTS.md`, `/home/boxes/spacebench-handoff/order-3.x-rules.md`,
    `/home/boxes/spacebench-handoff/order-3.0-contract.md`, and
    `/home/boxes/spacebench-handoff/order-3.V.md`. Not told: what the Python host is for.

### 2026-12-05T05:10Z Order 3.V receipt and Order 3.8 (dispatched)

- **Order 3.V receipt (`5fc8181` on `order/3.V`, merged to `main` as `fda1e7a`, `--no-ff`, accepted by person):**
  - Files changed: `crates/dock/tests/step3_referee.rs`, `crates/export/tests/step3_replay.rs`,
    `crates/ffi/tests/step3_abi.rs`, `crates/ffi/tests/step3_capacity.rs`,
    `crates/labels/tests/step3_labels.rs`, `crates/text/tests/step3_text.rs`,
    `python/spacebench_ffi/step3_conformance.py` (7 files, +2341/-0), strictly inside allowed
    paths; zero production code changed; main tree clean; nothing pushed.
  - Lead rerun in `/home/boxes/spacebench-wt/order-3-V`: `cargo clippy --workspace --all-targets
    --locked -- -D warnings` exit 0; 6 Rust conformance binaries (`--release`) 31 passed, 2
    failed, 4 ignored (6.3 s); 4 ignored heavy conformance tests (`--release -- --ignored`) 4/4
    passed (48.3 s: 6 pinned replay reflights, pinned + 30 fresh-seed 7000..7004 Dock/text/FFI
    agreement, oracle fallback on Tier 5 seed 7065); `python3 -B
    python/spacebench_ffi/step3_conformance.py target/release/libspacebench_dock_ffi.so` exit 0
    (wrapper + all 6 pinned seed-0 flights match ticks, turns, and all 5 hashes).
  - Verifier full gate (`sh scripts/check.sh`): 5/6 PASS (`clippy`, `determinism`,
    `dock_parity`, `text_parity`, `certification`); `physics` failed only on the 2 brief tests
    below (265 passed, 2 failed, 13 ignored).
  - Numbered findings disposition (person accepted):
    1. **Contract failure (`brief.rs:30`, `write_frames`):** omits `tick`, `holds`, `zone`,
       `last_turn`, and `alarm`. Fails `brief_frames_has_one_entry_for_every_display_line`.
       Tracked for Order 3.8.
    2. **Contract failure (`brief.rs:45`, `write_legend`):** omits the 12 non-enum display line
       names from the one-line legend. Fails `brief_legend_one_line_names_each_display_line`.
       Tracked for Order 3.8.
    3. **Ambiguous (`display.rs:78`, explicit scenario `2^51 N s`):** source-only edge case;
       generated scenarios pass; documented here, no code change.
    4. **Ambiguous (`ffi/src/lib.rs:91`, teacher retry):** buffer-sizing probe recomputes
       `decide` on a copy and commits once on `SB_OK` (intentional state safety); no code
       change.
    5. **Source-only (`ffi/src/table.rs`):** `u32` generation wraps after `2^32` releases of a
       single slot; accepted limitation.
    6. **Ambiguous (`sb_labels` stderr):** CSV/JSONL artifacts verified byte-identical across
       1 vs 4 threads (`659a70fb...`, `8adaf812...`); stderr progress prints in completion
       order; no code change.
    7. **Hygiene note:** `Flight` exposes referee metrics/hashes alongside pilot text; host
       adapter boundary keeps them out of model prompts.
  - Expected gate state on `main` after merging `order/3.V`: red on the 2 `step3_text` brief
    tests until Order 3.8 lands.
- Worktree `order-3-V` removed after merge; branch `order/3.V` kept.

- **Order 3.8 (Fix brief `frames` and `legend` sections for Order 3.V Findings 1 & 2).** Droid
  `pv-haiku-xhigh`. Branch `order/3.8`, worktree `/home/boxes/spacebench-wt/order-3-8`, order
  file `/home/boxes/spacebench-handoff/order-3.8.md`. Base commit: the `main` commit that
  records these lines.
  - Allowed paths: `crates/text/src/brief.rs` and `crates/text/tests/brief_text.rs`. Nothing
    else. Never edit `crates/text/tests/step3_text.rs`, frozen doc comments in `brief.rs`, or
    any other crate.
  - Intent: satisfy Order 3.V Findings 1 & 2 cleanly: add concise lines in `write_frames` for
    the 5 remaining display lines (`tick`, `holds`, `zone`, `last_turn`, `alarm`) so all 15
    display lines have an entry (plus `origin`), and name all 15 display lines and their
    allowed values/types in the single line emitted by `write_legend`. Update `brief_text.rs`
    expectations to match.
  - Checks: `cargo clippy --workspace --all-targets --locked -- -D warnings`,
    `cargo clippy --target wasm32-unknown-unknown --lib -p spacebench-text --locked -- -D warnings`,
    `cargo test --locked -p spacebench-text`, and `sh scripts/check.sh` (or at least
    `physics`, `clippy`, `text_parity` in full).
  - Expected result: ALL tests green, including both `brief_frames_has_one_entry_for_every_display_line`
    and `brief_legend_one_line_names_each_display_line` in unmodified `step3_text.rs`, and
    `text_parity` native vs Wasm 6/6 PASS.
  - Told: `AGENTS.md`, `/home/boxes/spacebench-handoff/order-3.x-rules.md`,
    `/home/boxes/spacebench-handoff/order-3.8.md`.

### 2026-12-05T06:15Z Order 3.8 receipt (Build Step 3 complete)

- **Order 3.8 receipt (`25d43da` on `order/3.8`, merged to `main` as `3a64b68`, `--no-ff`, accepted by person):**
  - Files changed: `crates/text/src/brief.rs`, `crates/text/tests/brief_text.rs` (2 files,
    +38/-15), strictly inside allowed paths; `step3_text.rs` and frozen `render_brief` `///`
    contract block untouched; 0 non-ASCII bytes; main tree clean; nothing pushed.
  - Lead rerun in `/home/boxes/spacebench-wt/order-3-8`: native `--all-targets` and wasm32
    `--lib -p spacebench-text` Clippy `-D warnings` exit 0; `cargo test --locked -p
    spacebench-text` exit 0 (67 passed, 0 failed, 2 ignored: `action_text` 16, `brief_text` 12,
    `display_text` 23/1, `flight_text` 3/1, `step3_text` 13/13 — both Order 3.V brief failures
    now pass).
- **Gate on `main` after the merge (`3a64b68`, `sh scripts/check.sh` exit 0, log `/tmp/gate_main_3_8.log`):**
  `PASS physics` (267 passed, 0 failed, 13 ignored: core 50, dock 54/1, export 28/1, ffi 34/3,
  labels 34/6, text 67/2), `PASS clippy`, `PASS determinism` (15/15 scripted pairs match),
  `PASS dock_parity` (six pinned tier lines unchanged from `e80ded7`), `PASS text_parity`
  (six tiers match native vs Wasm, 6/6 text-errors), `PASS certification` 180/180.
- Release `libspacebench_dock_ffi.so` rebuilt at `3a64b68`: 680,080 bytes unstripped,
  560,888 bytes after `strip --strip-unneeded`, sha256
  `5537cda507f5003ab6449654174c75d1056862bdb7974a4057f0c94c5f097acd`, exact 11 `sb_*` exports,
  max `GLIBC_2.34`, links only `libc.so.6` and `libgcc_s.so.1`.
- Worktree `order-3-8` removed after merge; branch `order/3.8` kept.
- Not verified: `scripts/check.ps1` (no `pwsh`), rustc 1.94.1 / Node 24 (verified on rustc
  1.100.0 / Node 22).
