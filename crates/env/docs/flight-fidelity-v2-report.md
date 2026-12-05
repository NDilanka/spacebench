# SpaceBench v2 (`feat/flight-fidelity-v2`) — Flight-Fidelity Engineering & V&V Report

**Branch / Worktree:** `feat/flight-fidelity-v2` (`/home/boxes/spacebench-wt/flight-fidelity-v2`, branched from `main` @ `bb7b6d7`; local only — not merged to `main`, not pushed publicly).
**Contract & Isolation:** `CONTRACT_VERSION = 2`, `REPLAY_VERSION = 2`. Frozen Halo Competition v1 crates (`crates/{core,dock,ffi,text,labels,export}`) are untouched (`0` bytes diff vs `main`), and the full v1 `scripts/check.sh` regression gate passes **6/6** (`180/180` certification flights).
**Scope Honesty:** SpaceBench v2 models a **Dragon-class visiting vehicle** approaching, navigating, and capturing ISS Node 2 Forward IDA-2 using public NASA/IDSS/IRSIS/NTRS literature. It never cites restricted/ITAR documents (`SSP 50808` is strictly excluded) and never claims 100% exact proprietary SpaceX hardware or flight software. All redacted/proprietary mechanism stiffness, damping, capture-funnel, sensor-ramp, and GNC tuning parameters are explicitly tagged `ESTIMATE`, and Matthews et al. (2020) Figure 8 is treated honestly as a **dimensionless response-shape calibration target** rather than absolute flight telemetry.

---

## 1. Deliverables & Architecture Overview (Phases 0–5 Complete & Audited)

| Deliverable | Repository Path | Shared File Space Path | Status |
|---|---|---|---|
| **Phase 0 (`E2.0`) Quantitative Error Budget** | `crates/env/docs/flight-fidelity-error-budget.md` + `crates/env/examples/error_budget_e20.rs` | `flight-fidelity-error-budget.md` | Verified & Published |
| **Phase 1 `#![no_std]` Orbital & Attitude Environment** | `crates/env` (`spacebench-env`, `#![forbid(unsafe_code)]`) | — (in repo branch) | Verified (`18/18` tests, audited) |
| **Phase 2 `#![no_std]` Real-Life Docking Simulator v2** | `crates/dock2` (`spacebench-dock2`, `#![forbid(unsafe_code)]`) | — (in repo branch) | Verified (`7/7` tests, `30/30` MC, audited) |
| **Phase 3 `#![no_std]` Relative Navigation Sensors** | `crates/dock2/src/sensors.rs` + `crates/dock2/tests/vv_sensors.rs` | — (in repo branch) | Verified (`4/4` tests, audited) |
| **Phase 4 `#![no_std]` 6-DOF Passive Hexapod Soft-Capture** | `crates/dock2/src/soft_capture.rs` + `crates/dock2/tests/vv_soft_capture.rs` | — (in repo branch) | Verified (`5/5` tests, `30+12` MC, audited) |
| **Phase 5a `#![no_std]` 12-State Joseph-Form ES-EKF / MEKF** | `crates/dock2/src/esekf.rs` + `crates/dock2/tests/vv_esekf.rs` | — (in repo branch) | Verified (`5/5` tests, audited) |
| **Phase 5b `#![no_std]` End-to-End Closed-Loop GNC Runner** | `crates/dock2/src/closed_loop.rs` + `crates/dock2/tests/vv_closed_loop.rs` | — (in repo branch) | Verified (`7/7` tests, `20+10+10` MC + hero/eclipse/abort, audited) |
| **Native ↔ `wasm32` Determinism Harness** | `crates/wasm2` + `scripts/wasm2_parity.mjs` | — (in repo branch) | Verified (**27/27** bit-exact) |
| **Phase 3 & 4 Design Specs + Matthews Fig. 8 CSV** | `crates/dock2/docs/sensor_and_soft_capture_spec.md` + `crates/dock2/docs/matthews_fig8_shape_target.csv` | — (in repo branch) | Reconciled with `TASK-5` |
| **Constant Provenance Ledger** | `crates/env/docs/provenance_ledger.json` | — (in repo branch) | Validated JSON, zero `SSP 50808` |
| **`NASA-STD-7009B` Credibility Matrix (v3)** | `crates/env/docs/nasa-std-7009b-credibility-matrix.md` | `nasa-std-7009b-credibility-matrix.md` | Updated & Published (v3) |
| **Final Flight-Fidelity v2 Report (v3)** | `crates/env/docs/flight-fidelity-v2-report.md` | `flight-fidelity-v2-report.md` | Updated & Published (v3) |

### Key Implementation Properties
- **Strict `#![no_std]` Determinism:** Zero heap allocation in hot paths, pinned `libm = "=0.2.16"` (`default-features = false`), zero `std` float math, zero `mul_add`, zero `f64::min`/`f64::max`, `#![forbid(unsafe_code)]` in `crates/env` and `crates/dock2` (`crates/wasm2` contains only 6 `#[unsafe(no_mangle)]` C-ABI exports and zero `unsafe` blocks).
- **Phase 1 — Orbital & Attitude Environment (`crates/env`):** Encke RK4 (`f(q)` Battin), zonal `J2–J4`, corotating exponential atmosphere (Solar Low/Mean/High), cannonball SRP with cylindrical & conical umbra/penumbra shadow functions (`R_E/cos(alpha)`), gravity-gradient torque, ISS TEA-biased forward `+V-bar` docking frame, exact non-planar LVLH angular rate, and `#![no_std]` NASA ISS OEM parser.
- **Phase 2 — Dragon-Class Actuation & Pre-Contact Docking (`crates/dock2`):** 16-Draco 6-DOF allocation (`400 N`, `35 ms` / `14 N·s` MIB, single-jet fault tolerant), solenoid valve lag + asymmetric tail-off, Madonna Table 11 dispersions, Tsiolkovsky depletion + Steiner inertia update (`delivered_scale` zeroing thrust/plume on empty tanks), plume impingement force/torque, and IDSS Rev F Note 1 + strict `±10°` `IRSIS 2019` approach corridor referee.
- **Phase 3 — Relative Navigation Sensor Suite (`crates/dock2/src/sensors.rs`):** DragonEye 3D Flash LIDAR (`5 Hz`, `128×128`, `0.38°/px`, `0.34 m` near-range saturation floor), IDA-2 Optical PDT coupled to `crates/env` conical eclipse (`Sunlit`/`Penumbra`/`Umbra` + `< 30 m` floodlight) & Sun-in-FOV blinding (`< 10°`/`< 25°`), zenith Star Tracker (`+z_B = +R`, exact `asin(R_E/|r|) + 25°` Earth limb & `35°` Sun keepouts), and `200 Hz` FOG/MEMS IMU with Gauss-Markov bias instability and deterministic fault-injection hooks.
- **Phase 4 — 6-DOF Passive Stewart-Gough Hexapod Soft-Capture Mechanism (`crates/dock2/src/soft_capture.rs`):** 6-strut compliant hexapod (`Ø1200 mm` IDSS Rev F ring, globally `C1`-smooth crank continuation, rotary springs + eddy-current dampers, coupled 4-stage RK4), 3-petal striker alignment & unilateral bounce contact, 6 plunger microswitches with separate capture (`0.50 s`) and loss (`0.15 s`) persistence, duration-aware `IDSS Table 3.3.1.4-1` resultant load enforcement (`<= 6,500 N` dynamic for `<= 0.10 s`, `<= 3,500 N` static), physical bulkhead retraction (`+0.35 m`), and verified 12-hook Hard-Capture (`97,150 N` seal closure).
- **Phase 5a — 12-State Joseph-Form ES-EKF / MEKF (`crates/dock2/src/esekf.rs`):**
  - Tracks Chaser Center-of-Mass state in Target Docking Frame `D` (`[p_com_d, v_com_d, q_body_to_d, b_g]`), eliminating lever-arm approximations from `F` while computing exact Euler frame acceleration (`-omega_d_dot x p_com`) and exact CoM-to-ring measurement Jacobians (`H_lidar`, `H_optical_pos`).
  - Zero-delay IMU interval propagation (`(t_{prev}, t_k]` with exact packet-gap freshness accounting), exact 3×3 Cholesky SPD innovation solves (`spd_cholesky_3_inv_and_nis`), Mahalanobis chi-squared gating, Joseph-form covariance updates, first-order MEKF attitude reset `G`, exact `12×12` Cholesky SPD verification (`is_cov_spd` / `compute_nees_com`), and full-field `hash_esekf_state`.
- **Phase 5b — Truth-Isolated End-to-End Closed-Loop GNC (`crates/dock2/src/closed_loop.rs`):**
  - Couples Phases 1–5 with strict flight-software truth isolation: onboard guidance uses only `GncNavEstimate`, nominal `dragon2_draco_layout()`, onboard `MassPropertyState::dragon_nominal()` + onboard valve bookkeeper, and optional explicit `OnboardInitialPrior` / `onboard_known_failed_mask` inputs.
  - Navigation-health Safe Abort (`ticks_since_rel_update >= 400` or `pos_sigma_rss_m > 0.30 m` inside `4.5 m`) and estimated IDSS contact-envelope gating (`nav_within_estimated_idss_envelope`) strictly outrank Free Drift entry (`free_drift_range_m = 0.35 m`).
  - Resolves physical contact on a single unified leading-petal contact event matching `soft_capture.rs::evaluate_contact_entry`, requiring verified `free_drift_entered && max_valve_fraction_at_contact == 0.0` before passive `SoftCaptureState` handoff and requiring true `idss_precontact_passed && hexapod_idss_loads_ok` to report `ClosedLoopMissionPhase::HardMated`.

---

## 2. Quantitative Verification & Empirical Validation Receipts

### 2.1 Automated Rust V&V Suite (**46/46 PASS**) + Independent Cross-Checks
- **`crates/env` (`18/18` tests PASS):**
  - Kepler 10-orbit (`rel_E = 2.680e-14`), NESC CC2 (`2.552e-14`), NESC CC3A `J2` (`0.261%`), Python Cowell RK4 cross-check (`5.660e-6 m/orbit` relative), Euler polhode (`1.79e-15`), GG libration (`0.00190%`), conical eclipse (`35.913 min` umbra + `16.41 s` penumbra), non-planar LVLH rate (`9.75e-14 rad/s`), RK4 order (`p12 = 3.969`, `p23 = 3.990`).
  - **External Empirical Validation vs Live NASA/JSC/FOD/TOPO ISS OEM (`2026-12-04T12:00:00Z`):** 1-orbit `26,010.8 m` → **`648.8–680.4 m`** (`38×–40×` reduction); 1-day `373,009 m` → **`17,703–25,173 m`** (`15×–21×` reduction).
- **`crates/dock2::vv_dock2` (`7/7` tests PASS — Phase 2):**
  - 16-Draco 12/12 axes `< 4.2e-5` & single-jet fault tolerance; valve MIB `1.78e-15 N·s`; Tsiolkovsky `2.46e-12`; dispersed exhaustion `2.17e-15`; IDSS Note 1 & strict `±10°` cone; **30/30** nominal dispersed MC IDSS pass.
- **`crates/dock2::vv_sensors` (`4/4` tests PASS — Phase 3):**
  - DragonEye `5 Hz` / `128×128` / `0.34 m` saturation; `IRSIS 2019` 3-sigma RSS & 3,000-tick orbital sunrise (`Umbra -> Penumbra -> Sunlit`) + seed `999` floodlight; zenith Star Tracker exact `asin(R_E/r) + 25°` Earth & `35°` Sun keepouts + 200 Hz IMU; fault hooks & full-field packet hash.
- **`crates/dock2::vv_soft_capture` (`5/5` tests PASS — Phase 4):**
  - Undamped energy `1.438e-11`, `C1` stop-crossing `1.305e-6`, coupled RK4 `p = 4.028–4.046`; Matthews Fig. 8 dimensionless calibration (`pearson_r = 0.8597`, `38.21%` overshoot, `ζ = 0.293`, `[2,2,2,2,2,2]` pulses, `719.8 N` comp, `16.89 s` hard mate, `97,150 N` seal); dynamic compression & rebound; **30/30** nominal (incl. exact simultaneous IDSS corners) + **12/12** off-nominal rejected.
- **`crates/dock2::vv_esekf` (`5/5` tests PASS — Phase 5a):**
  - `vv_p5_esekf_finite_difference_jacobians`: central finite-difference check with nonzero lever/rate/Euler accel yields **`max_F_err = 1.145e-6`, `max_H_lidar_err = 2.726e-9`, `max_H_opt_err = 1.028e-9`**.
  - `vv_p5_esekf_nees_chi_squared_consistency_20_mc`: `N = 20` independent runs, exact same-epoch CoM NEES **`nees@5s = 11.933`, `nees@10s = 11.462`, `nees@15s = 9.951`** — all inside exact 95% two-sided `chi^2(240)/20` band **`[9.94919, 14.24012]`**, converged **`mean_pos_err = 1.29 mm`**, **`mean_att_err = 0.00130°`**.
  - `vv_p5_esekf_eclipse_and_lidar_dropout_recovery_and_spike_gating`: 20 s complete blackout in umbra (`pre_sig = 0.0933 m` → `end_20s_sig = 0.6332 m` with `err = 0.3244 m` → `recov_sig = 0.0617 m`, `err = 0.0413 m`), strict Cholesky SPD & 3-sigma per-axis verified every 100 ticks across the entire blackout; `+0.34 m` LIDAR spike gated at exact `dragoneye_range_sigma_m(2.0) = 0.045 m`; non-finite inputs rejected.
  - `vv_p5_esekf_zero_delay_thrust_step_and_gap_accounting`: exact `a * DT` update at tick 1 (zero 1-tick lag) + exact 20-tick gap freshness accounting.
  - `vv_p5_esekf_full_field_hash_coverage`: 26/26 field mutations verified (including all 9 `config` fields, `last_tick`, `last_imu`, `cov`, and counters).
- **`crates/dock2::vv_closed_loop` (`7/7` tests PASS — Phase 5b):**
  - `vv_p5_full_250m_approach_to_hard_mate_hero_flight`: Full **`250 m`** approach → `HardMated` in `606.3 s` + `16.8 s` capture (`v_c = 0.0751 m/s`, `lat = 13.6 mm`, `py = 0.027°`, `est_err = 1.0 mm`, `max_vf = 0.0`, `peak_comp = 673.2 N`, `prop = 15.27 kg`, `12` hooks, `97,150 N` seal).
  - `vv_p5_nominal_closed_loop_monte_carlo_20_flights`: **20/20** `HardMated`, **20/20** IDSS, **20/20** `±10°` corridor, **20/20** Free Drift, **20/20** `valves_zero`, `max_comp = 680.6 N`, `max_shear = 134.8 N`, `max_contact_est_err = 2.3 mm`, `mean_prop = 2.76 kg`.
  - `vv_p5_single_jet_failed_off_monte_carlo_10_flights`: **10/10** `HardMated` under mid-approach single-jet hard failed-off faults (`t = 15 s`, `0.25 s` FDI delay, 10 distinct forward/aft jets, `max_comp = 686.0 N`, `max_lat = 15.6 mm`).
  - `vv_p5_sensor_fault_monte_carlo_10_flights`: **10/10** `HardMated` across 20 s LIDAR blackouts, complete Optical PDT failures, and forced `+0.34 m` LIDAR saturation spikes + 15% optical dropouts (`max_contact_est_err = 4.0 mm`, `max_comp = 679.7 N`).
  - `vv_p5_orbital_eclipse_transit_closed_loop_hard_mate`: True orbital sunset crossing (`sunlit_ticks = 2,904` → `eclipse_ticks = 40,632`) reaching `HardMated` (`v_c = 0.0753 m/s`, `lat = 13.6 mm`, `est_err = 0.4 mm`, `all_valves_closed_at_contact = true`).
  - `vv_p5_simultaneous_sensor_blackout_safe_abort`: Close-range dual LIDAR+Optical blackout latches Safe Abort before Free Drift and actively retreats to `final_sep = 14.38 m` (`!contacted`, `!free_drift_entered`).
  - `vv_p5_powered_contact_out_of_envelope_and_explicit_prior_guards`: Verifies (1) residual non-zero valve fraction rejection even after Free Drift entry, (2) out-of-envelope `0.13 m/s` abort retreat before Free Drift, (3) explicit zero-truth `OnboardInitialPrior` + `onboard_known_failed_mask`, and (4) `-3°` yaw leading-petal physical first contact resolving ~31 mm before center-plane crossing.

### 2.2 Cross-Target Determinism, Clippy, and Frozen v1 Regression Gates
- **Native `x86_64` ↔ `wasm32-unknown-unknown` Parity (`scripts/wasm2_parity.mjs`):** **27/27 BIT-EXACT FNV-1a MATCHES** (ABI probe + 7 `env` + 6 `dock2` + 4 `sensors` + 4 `soft_capture` + 5 `closed_loop` incl. nominal, failed-jet seed `101`, LIDAR blackout seed `202`, and dual-blackout Safe Abort seed `303`).
- **Clippy (`-D warnings`):** 0 warnings on both native (`--all-targets`) and `wasm32-unknown-unknown` (`--lib`) across `spacebench-env`, `spacebench-dock2`, and `spacebench-wasm2`.
- **Frozen v1 Isolation & `scripts/check.sh`:**
  - `git diff --quiet main -- crates/core crates/dock crates/ffi crates/text crates/labels crates/export`: **`FROZEN_V1_CRATES_UNTOUCHED`** (`0` bytes changed).
  - Full v1 `scripts/check.sh`: **6/6 PASS** (`physics`, `clippy`, `determinism`, `dock_parity`, `text_parity`, `certification = 180/180`).
- **Disk Hygiene:** `19 GB` free on `/` (`>= 8 GB` requirement satisfied).

---

## 3. Independent Technical Audits (`pv-sol-high`) & Dispositions

1. **Phases 0–2 Audit (TASK-8, `179bbc1756`):** `0 CRITICAL, 4 HIGH, 6 MEDIUM, 3 LOW` — all 13 findings resolved & regression-tested.
2. **Phases 3–4 Audit (TASK-9, `06ca0d5b68`):** `0 CRITICAL, 5 HIGH, 7 MEDIUM, 3 LOW` — all 15 findings resolved & regression-tested.
3. **Phase 5 Audit (TASK-11):** `0 CRITICAL, 4 HIGH, 4 MEDIUM, 2 LOW` — all 10 findings resolved & verified across follow-up reviews (strict truth-isolated onboard models + explicit `OnboardInitialPrior`/`onboard_known_failed_mask`; unified leading-petal physical contact event matching `soft_capture.rs` with verified `0.0` valves and tilted-ring regression test; estimated IDSS envelope gating on Free Drift + blackout Safe Abort priority + true IDSS mission adjudication; CoM ES-EKF state & exact finite-diff-verified Jacobians; zero-delay IMU interval propagation + packet-gap accounting; same-epoch 20-run NEES & full-blackout 3-sigma SPD checks; true Sunlit→Penumbra/Umbra orbital sunset closed-loop flight; full per-tick sensor packet + valve + receipt hashing; 3×3 Cholesky SPD innovation solve + `is_cov_spd()` + exact close-range LIDAR spike sigma).
