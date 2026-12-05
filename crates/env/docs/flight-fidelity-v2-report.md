# SpaceBench v2 (`feat/flight-fidelity-v2`) — Flight-Fidelity Engineering & V&V Report

**Branch / Worktree:** `feat/flight-fidelity-v2` (`/home/boxes/spacebench-wt/flight-fidelity-v2`, branched from `main` @ `bb7b6d7`; local only — not merged to `main`, not pushed publicly).
**Contract & Isolation:** `CONTRACT_VERSION = 2`, `REPLAY_VERSION = 2`. Frozen Halo Competition v1 crates (`crates/{core,dock,ffi,text,labels,export}`) are untouched (`0` bytes diff vs `main`), and the full v1 `scripts/check.sh` regression gate passes **6/6** (`180/180` certification flights).
**Scope Honesty:** SpaceBench v2 models a **Dragon-class visiting vehicle** approaching and capturing ISS Node 2 Forward IDA-2 using public NASA/IDSS/IRSIS/NTRS literature. It never cites restricted/ITAR documents (`SSP 50808` is strictly excluded) and never claims 100% exact proprietary SpaceX hardware or flight software. All redacted/proprietary mechanism stiffness, damping, capture-funnel, and sensor-ramp parameters are explicitly tagged `ESTIMATE`, and Matthews et al. (2020) Figure 8 is treated honestly as a **dimensionless response-shape calibration target** rather than absolute flight telemetry.

---

## 1. Deliverables & Architecture Overview (Phases 0–4 Implemented & Audited)

| Deliverable | Repository Path | Shared File Space Path | Status |
|---|---|---|---|
| **Phase 0 (`E2.0`) Quantitative Error Budget** | `crates/env/docs/flight-fidelity-error-budget.md` + `crates/env/examples/error_budget_e20.rs` | `flight-fidelity-error-budget.md` | Verified & Published |
| **Phase 1 `#![no_std]` Orbital & Attitude Environment** | `crates/env` (`spacebench-env`, `#![forbid(unsafe_code)]`) | — (in repo branch) | Verified (`18/18` tests) |
| **Phase 2 `#![no_std]` Real-Life Docking Simulator v2** | `crates/dock2` (`spacebench-dock2`, `#![forbid(unsafe_code)]`) | — (in repo branch) | Verified (`7/7` tests, `30/30` MC) |
| **Phase 3 `#![no_std]` Relative Navigation Sensors** | `crates/dock2/src/sensors.rs` + `crates/dock2/tests/vv_sensors.rs` | — (in repo branch) | Verified (`4/4` tests, audited) |
| **Phase 4 `#![no_std]` 6-DOF Passive Hexapod Soft-Capture** | `crates/dock2/src/soft_capture.rs` + `crates/dock2/tests/vv_soft_capture.rs` | — (in repo branch) | Verified (`5/5` tests, `30+12` MC, audited) |
| **Native ↔ `wasm32` Determinism Harness** | `crates/wasm2` + `scripts/wasm2_parity.mjs` | — (in repo branch) | Verified (**22/22** bit-exact) |
| **Phase 3 & 4 Design Specs + Matthews Fig. 8 CSV** | `crates/dock2/docs/sensor_and_soft_capture_spec.md` + `crates/dock2/docs/matthews_fig8_shape_target.csv` | — (in repo branch) | Reconciled with `TASK-5` |
| **Constant Provenance Ledger** | `crates/env/docs/provenance_ledger.json` | — (in repo branch) | Validated JSON, zero `SSP 50808` |
| **`NASA-STD-7009B` Credibility Matrix** | `crates/env/docs/nasa-std-7009b-credibility-matrix.md` | `nasa-std-7009b-credibility-matrix.md` | Updated & Published |
| **Final Flight-Fidelity v2 Report** | `crates/env/docs/flight-fidelity-v2-report.md` | `flight-fidelity-v2-report.md` | Updated & Published |

### Key Implementation Properties
- **Strict `#![no_std]` Determinism:** Zero heap allocation in hot paths, pinned `libm = "=0.2.16"` (`default-features = false`), zero `std` float math, zero `mul_add`, zero `f64::min`/`f64::max`, `#![forbid(unsafe_code)]` in `crates/env` and `crates/dock2` (`crates/wasm2` contains only 5 `#[unsafe(no_mangle)]` C-ABI exports and zero `unsafe` blocks).
- **Phase 1 — Orbital & Attitude Environment (`crates/env`):** Encke RK4 (`f(q)` Battin), zonal `J2–J4`, corotating exponential atmosphere (Solar Low/Mean/High), cannonball SRP with cylindrical & conical umbra/penumbra shadow functions (`R_E/cos(alpha)`), gravity-gradient torque, ISS TEA-biased forward `+V-bar` docking frame, exact non-planar LVLH angular rate, and `#![no_std]` NASA ISS OEM parser.
- **Phase 2 — Dragon-Class Actuation & Pre-Contact Docking (`crates/dock2`):** 16-Draco 6-DOF allocation (`400 N`, `35 ms` / `14 N·s` MIB, single-jet fault tolerant), solenoid valve lag + asymmetric tail-off, Madonna Table 11 dispersions, Tsiolkovsky depletion + Steiner inertia update (`delivered_scale` zeroing thrust/plume on empty tanks), plume impingement force/torque, and IDSS Rev F Note 1 + strict `±10°` `IRSIS 2019` approach corridor referee.
- **Phase 3 — Relative Navigation Sensor Suite (`crates/dock2/src/sensors.rs`):**
  - **DragonEye 3D Flash LIDAR (`5 Hz`, `128×128`, `0.38°/px`):** `NASA/TM-2013-217992` & `NTRS 20100024461` (STS-127 / STS-133 flight demos) range/bearing/pose noise (`0.025 m` / `0.02°` @ `10 m`), `0.34 m` near-range saturation floor, square FOV clamping, and daylight/eclipse immunity.
  - **IDA-2 Optical PDT Camera (`NTRS 20150001899`):** Coupled directly to `crates/env` conical eclipse (`Sunlit`, `Penumbra`, `Umbra` with `< 30 m` floodlight-assisted degradation vs `EclipseBlinded`), Sun-in-FOV blinding (`< 10°` `SunBlinded`, `< 25°` `Degraded`), and `IRSIS 2019` 3-sigma RSS accuracy (`<= 2 cm` @ `10 m`, `<= 0.5°` @ `80 m`; `200 m` range & ramps tagged `ESTIMATE`).
  - **Zenith Star Tracker (`+z_B = +R`) + `200 Hz` FOG/MEMS IMU:** Exact apparent Earth angular radius `asin(R_E / |r|)` + `25°` Earth-limb keepout and `35°` Sun keepout; `200 Hz` IMU ARW/VRW + Gauss-Markov bias instability with tick idempotency guard; deterministic `52-bit` SplitMix64 Box-Muller RNG, fault-injection hooks (`dropout`, `bias`, `stuck-value`), and full-field `hash_sensor_packet`.
- **Phase 4 — 6-DOF Passive Stewart-Gough Hexapod Soft-Capture Mechanism (`crates/dock2/src/soft_capture.rs`):**
  - **6-Strut Compliant Hexapod (`Ø1200 mm` IDSS Rev F ring, 3 units × Left/Right opposing encoder polarity):** Globally `C1`-smooth `crank_angle_and_deriv` (exact `asin` for `|s| <= 0.92`, exact tangent continuation beyond) with rotary spring (`k_theta = 90.0 N·m/rad`, `ESTIMATE`), smooth caged preload, hard stops (`theta_stop = 1.05 rad`), and velocity-proportional eddy-current damper (`c_eddy = 55.6 N·m·s/rad`, `ESTIMATE`), integrated with classical coupled 4-stage RK4 on 6-DOF position/velocity/quaternion/rate.
  - **3-Petal Striker Geometry, Microswitches & IDSS Load Enforcement:** Per-petal 3-point striker alignment check rejecting large roll (`30°`) and excessive lateral/angular rates; unilateral 3-petal bounce contact with physical ring-overlap check (zero phantom wall on ring miss, realistic off-center bending/torsion); 6 plunger microswitches (2 per petal) with separate capture (`0.50 s`) and loss-of-capture (`0.15 s`) persistence; duration-aware `IDSS Rev F Table 3.3.1.4-1` resultant interface load enforcement (`<= 6,500 N` dynamic for `<= 0.10 s`, `<= 3,500 N` static); `IRSIS 2019` Free Drift on first contact; aborted/breached captures release latches and rebound cleanly outward into `FailedBounceRetreat`.
  - **Physical Retraction & Hard-Capture Mate:** `Retracting` physically translates `pos_com_d` (`+0.35 m`) and aligns `q_body_to_d` onto the hard mating flange; `HardCaptured` verifies bulkhead gap (`<= 1 mm`), lateral offset (`<= 2 mm`), tilt (`<= 0.1°`), `3/3` latches, and `idss_loads_ok` before engaging 12 hard-capture hooks (`37,800 N` nominal preload) and `97,150 N` seal closure load. Full-field `hash_soft_capture_state`.

---

## 2. Quantitative Verification & Empirical Validation Receipts

### 2.1 Automated Rust V&V Suite (**34/34 PASS**) + Independent Cross-Checks
- **`crates/env` (`18/18` tests PASS):**
  - Kepler 10-orbit: `rel_E = 2.680e-14`, `rel_h = 1.349e-14`, `return_pos_rel = 2.574e-12`.
  - NESC CC2 (`28,800 s`): `max_rel_E = 2.552e-14`, `max_rel_h = 1.294e-14`; NESC CC3A `J2`: `0.261%` err.
  - Independent Python Cowell RK4 cross-check (`5,560 s`, full `J2–J4 + Drag + Conical SRP`): target `7.857e-6 m`, relative `5.660e-6 m`.
  - Euler polhode (`rel_T = 1.79e-15`, `lambda_err = 1.33e-16 rad/s`), GG libration (`0.00190%`), conical eclipse (`35.913 min` umbra + `16.41 s` penumbra), non-planar LVLH rate (`9.75e-14 rad/s`), RK4 order (`p12 = 3.969`, `p23 = 3.990`).
  - **External Empirical Validation vs Live NASA/JSC/FOD/TOPO ISS OEM (`2026-12-04T12:00:00Z`):** 1-orbit `26,010.8 m` → **`648.8–680.4 m`** (`38×–40×` reduction); 1-day `373,009 m` → **`17,703–25,173 m`** (`15×–21×` reduction).
- **`crates/dock2::vv_dock2` (`7/7` tests PASS):**
  - 16-Draco 12/12 axes `< 4.2e-5` & single-jet fault tolerance; valve MIB `1.78e-15 N·s`; Tsiolkovsky `2.46e-12`; dispersed exhaustion conservation `2.17e-15`; IDSS Note 1 CG lateral speed & strict `±10°` cone; **30/30** nominal dispersed MC IDSS pass (`mean_v_close = 0.0759 m/s`, `max_lat = 0.0139 m`).
- **`crates/dock2::vv_sensors` (`4/4` tests PASS — Phase 3):**
  - `vv_p3_dragoneye_noise_statistics_and_cadence`: `5 Hz` cadence, `0.34 m` near-range saturation, `128×128` FOV clamping, and empirical mean/std matching theoretical sigmas across `2,000` samples.
  - `vv_p3_eclipse_and_sun_glint_blinding_exact_boundaries`: `IRSIS 2019` 3-sigma RSS `<= 2 cm @ 10 m` & `<= 0.5° @ 80 m`; exact `< 10°` `SunBlinded` / `< 25°` `Degraded` boundaries; 3,000-tick orbital sunrise fixture verifies `Umbra (>500 ticks) -> Penumbra (>500 ticks) -> Sunlit (>400 ticks)` + seed `999` floodlight-assisted umbra (`0` `EclipseBlinded`).
  - `vv_p3_star_tracker_keepouts_and_imu_statistics`: zenith `+z_B = +R` mounting, exact apparent Earth angular radius `asin(R_E / r)` + `25°` limb margin & `35°` Sun keepout across LEO/GEO altitudes, `200 Hz` IMU ARW/VRW/Gauss-Markov bias statistics, and tick idempotency.
  - `vv_p3_fault_injection_hash_coverage_and_repeatability`: exact `0/1` dropout endpoints, bias/stuck-value injection, repeatability, and mutation sensitivity on every field of `hash_sensor_packet`.
- **`crates/dock2::vv_soft_capture` (`5/5` tests PASS — Phase 4):**
  - `vv_p4_energy_conservation_stop_crossing_and_monotonic_eddy_dissipation`: undamped `rel_err = 1.438e-11`, `C1` stop-crossing `rel_err = 1.305e-6`, damped balance `9.666e-11`, axial 8 s energy remaining `1.03%`.
  - `vv_p4_rk4_convergence_order_ge_3_9`: coupled 6-DOF + quaternion RK4 order **`p12 = 4.046`, `p23 = 4.028`**.
  - `vv_p4_demo1_matthews_fig8_calibration_and_hard_mate_pose`: Demo-1 axial calibration vs dimensionless Matthews Fig. 8 target achieves **`peak = 0.2563 rad (t = 1.445 s)`, `overshoot = 38.21%`, `ζ = 0.293`, `pearson_r = 0.8597`, `pulses = [2,2,2,2,2,2]`, `peak_comp = 719.8 N`, `hard_mate_t = 16.89 s`** with verified bulkhead pose & `97,150 N` seal closure.
  - `vv_p4_idss_dynamic_compression_abort_rebound_and_hash_coverage`: verifies duration-aware `<= 0.10 s` `6,500 N` dynamic compression pass vs `> 6,500 N` breach & clean outward rebound (`FailedBounceRetreat`), `30°` roll rejection, off-center bending load & zero phantom wall on ring miss, and mutation sensitivity on every field of `hash_soft_capture_state`.
  - `vv_p4_monte_carlo_capture_and_rejection_envelope`: **30/30** nominal contacts (including both exact simultaneous `IDSS Rev F Table 3.3.1.1-2` worst-case boundary corners) reach `HardCaptured` within every IDSS Table 3.3.1.4-1 resultant load limit (**`max_comp = 1,043.1 N`, `max_shear = 2,805.1 N`, `max_bend = 1,031.8 N·m`**), and **12/12** off-nominal contacts are cleanly rejected (`FailedBounceRetreat`).

### 2.2 Cross-Target Determinism, Clippy, and Frozen v1 Regression Gates
- **Native `x86_64` ↔ `wasm32-unknown-unknown` Parity (`scripts/wasm2_parity.mjs`):** **22/22 BIT-EXACT FNV-1a MATCHES** (ABI probe + 7 `crates/env` + 6 `crates/dock2` up to 48,000 ticks + 4 `sensors` incl. 3,000-tick sunrise & seed `999` floodlight + 4 `soft_capture` incl. hard-mate & bounce).
- **Clippy (`-D warnings`):** 0 warnings on both native (`--all-targets`) and `wasm32-unknown-unknown` (`--lib`) across `spacebench-env`, `spacebench-dock2`, and `spacebench-wasm2`.
- **Frozen v1 Isolation & `scripts/check.sh`:**
  - `git diff --quiet main -- crates/core crates/dock crates/ffi crates/text crates/labels crates/export`: **`FROZEN_V1_CRATES_UNTOUCHED`** (`0` bytes changed).
  - Full v1 `scripts/check.sh`: **6/6 PASS** (`physics`, `clippy`, `determinism`, `dock_parity`, `text_parity`, `certification = 180/180`).
- **Disk Hygiene:** `19 GB` free on `/` (`>= 8 GB` requirement satisfied).

---

## 3. Independent Technical Audits (`pv-sol-high`) & Dispositions

1. **Phases 0–2 Audit:** `0 CRITICAL, 4 HIGH, 6 MEDIUM, 3 LOW` — all 13 findings resolved and covered by regression tests before TASK-8 commit (`179bbc1756`).
2. **Phases 3–4 Audit (TASK-9):** `0 CRITICAL, 5 HIGH, 7 MEDIUM, 3 LOW` — all 5 HIGH findings (physical retraction & verified hard-mate tolerances, 3-point striker alignment & unilateral bounce with zero phantom wall + separate capture/loss persistence, globally `C1`-smooth crank continuation preserving stop-crossing energy, zenith Star Tracker with exact `asin(R_E/r)` apparent Earth radius, full-field state hashing), all material MEDIUM findings (duration-aware IDSS dynamic compression, clean outward rebound on abort, coupled 4-stage RK4 on quaternion state, 3,000-tick sunrise eclipse fixture, `IRSIS 2019` 3-sigma RSS calibration, exact simultaneous IDSS boundary-corner Monte Carlo calibration), and all 3 LOW findings (52-bit `rand_u01` + exact `0/1` dropout + two-round `seed_stream`, IMU tick idempotency, square `128×128` FOV & STS-133 attribution) were resolved and verified by new regression tests prior to commit.

---

## 4. Remaining Future Work (Phase 5 GNC Integration)
- Couple `sensors.rs` into an `#![no_std]` 12-state ES-EKF estimator closing the loop through `dock2` 16-Draco allocation and handing off seamlessly into `soft_capture.rs` under `IRSIS 2019` Free Drift, enabling full closed-loop sensor-in-the-loop and failed-jet Monte Carlo campaigns.
