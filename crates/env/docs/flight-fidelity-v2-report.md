# SpaceBench v2 (`feat/flight-fidelity-v2`) — Flight-Fidelity Engineering & V&V Report

**Branch / Worktree:** `feat/flight-fidelity-v2` (`/home/boxes/spacebench-wt/flight-fidelity-v2`, branched from `main` @ `bb7b6d7`; local only — not merged to `main`, not pushed publicly).
**Contract & Isolation:** `CONTRACT_VERSION = 2`, `REPLAY_VERSION = 2`. Frozen Halo Competition v1 crates (`crates/{core,dock,ffi,text,labels,export}`) are untouched (`0` bytes diff vs `main`), and the full v1 `scripts/check.sh` regression gate passes **6/6** (`180/180` certification flights).
**Scope Honesty:** SpaceBench v2 models a **Dragon-class visiting vehicle** approaching ISS Node 2 Forward IDA-2 using public NASA/IDSS/IRSIS/NTRS literature. It never cites restricted/ITAR documents (`SSP 50808` is strictly excluded) and never claims 100% exact proprietary SpaceX hardware or flight software. Phase 3 (relative navigation sensors) and Phase 4 (6-DOF compliant soft-capture hexapod) are delivered as quantitative engineering specifications reconciled with `TASK-5`; current `crates/dock2` implements a pre-contact plane-crossing referee against `IDSS Rev F Table 3.3.1.1-2` (including Note 1 CG lateral speed).

---

## 1. Deliverables & Architecture Overview

| Deliverable | Repository Path | Shared File Space Path | Status |
|---|---|---|---|
| **Phase 0 (`E2.0`) Quantitative Error Budget** | `crates/env/docs/flight-fidelity-error-budget.md` + `crates/env/examples/error_budget_e20.rs` | `flight-fidelity-error-budget.md` | Verified & Published |
| **Phase 1 `#![no_std]` Orbital & Attitude Environment** | `crates/env` (`spacebench-env`, `#![forbid(unsafe_code)]`) | — (in repo branch) | Verified (`18/18` tests) |
| **Phase 2 `#![no_std]` Real-Life Docking Simulator v2** | `crates/dock2` (`spacebench-dock2`, `#![forbid(unsafe_code)]`) | — (in repo branch) | Verified (`7/7` tests, `30/30` MC) |
| **Native ↔ `wasm32` Determinism Harness** | `crates/wasm2` + `scripts/wasm2_parity.mjs` | — (in repo branch) | Verified (`14/14` bit-exact) |
| **Phase 3 & 4 Design Specs + Matthews Fig. 8 CSV** | `crates/dock2/docs/sensor_and_soft_capture_spec.md` + `crates/dock2/docs/matthews_fig8_shape_target.csv` | — (in repo branch) | Reconciled with `TASK-5` |
| **Constant Provenance Ledger** | `crates/env/docs/provenance_ledger.json` (`44` crate constants) | — (in repo branch) | Validated JSON, zero `SSP 50808` |
| **`NASA-STD-7009B` Credibility Matrix** | `crates/env/docs/nasa-std-7009b-credibility-matrix.md` | `nasa-std-7009b-credibility-matrix.md` | Verified & Published |
| **Final Flight-Fidelity v2 Report** | `crates/env/docs/flight-fidelity-v2-report.md` | `flight-fidelity-v2-report.md` | Verified & Published |

### Key Implementation Properties
- **Strict `#![no_std]` Determinism:** Zero heap allocation in hot paths, pinned `libm = "=0.2.16"` (`default-features = false`), zero `std` float math, zero `mul_add`, zero `f64::min`/`f64::max`, `#![forbid(unsafe_code)]` in `crates/env` and `crates/dock2` (`crates/wasm2` contains only 3 `#[unsafe(no_mangle)]` C-ABI exports and zero `unsafe` blocks).
- **Orbital & Attitude Environment (`crates/env`):**
  - Full-state 6-DOF RK4 with Encke formulation (`f(q)` Battin stabilization) + zonal gravity `J2/J3/J4` (EGM96/WGS-84) + Earth-corotating exponential atmosphere calibrated to NRLMSIS-2.0-class Solar Low/Mean/High bands + cannonball SRP with both cylindrical and conical umbra/penumbra shadow functions (`R_E/cos(alpha)` tangent-cone geometry) + gravity-gradient torque + ISS TEA-biased docking frame (`Q_D0_TO_LVLH = [0.5, -0.5, 0.5, -0.5]`, `+x_D = -T`, `+y_D = -N`, `+z_D = +R`, placing the passive IDA-2 ring at `+5 m` on `+V-bar` at zero TEA) + exact non-planar LVLH angular rate (`lvlh_from_eci_with_accel`).
  - Zero-allocation `#![no_std]` CCSDS NASA/JSC/FOD/TOPO ISS OEM ephemeris parser (`crates/env/src/oem.rs`) with finite & calendar bounds checks.
- **Dragon-Class Actuation & Docking v2 (`crates/dock2`):**
  - 16-Draco (`400 N`, `Isp = 300 s`, `v_e = 2941.995 m/s`, `35 ms` / 7-tick MIB = `14.0 N·s`) forward-bulkhead & service-section 4-pod layout with full 6-DOF allocation (`dispatch_wrench_6dof`, single-jet fault tolerant).
  - Solenoid valve open/close dynamics (`10 ms` rise, `10 ms` fall, asymmetric tail-off mode), Madonna Table 11 dispersions (`5%` mass/inertia, `0.01°` cant, `5 mm` nozzle position, `2%` thrust), and exact Tsiolkovsky propellant mass-depletion + Steiner parallel-axis CoM/inertia update (`consume_impulse` returns exact `delivered_scale in [0, 1]` scaling throttles, wrench, plume, and impulse to zero when tanks deplete).
  - Free-molecular / continuum-transitional thruster plume impingement force/torque evaluator (`plume.rs`) on the IDA-2 target structure with body CoM lever arm.
  - Pre-contact plane-crossing referee (`evaluate_idss_precontact_referee`) enforcing every `IDSS Rev F Table 3.3.1.1-2` limit including **Note 1 vehicle-CG lateral speed (`<= 0.04 m/s`)** and strict port-centered `IRSIS 2019` `±10°` approach cone (`range >= 0 && lat <= max(0.10 m, range * tan(10°))`).

---

## 2. Quantitative Verification & Empirical Validation Receipts

### 2.1 Phase 0 (`E2.0`) Perturbation Error Budget (250 m → 0 m, 1 full ISS orbit = 5,560 s)
| Perturbation | 1-Orbit Relative Drift vs 2B/CW | Decision |
|---|---:|---|
| Differential Atmospheric Drag (Solar Mean / Max) | `14.23 m` / `50.90 m` | **REQUIRED** (`crates/env`) |
| `J2` Oblateness Differential Gravity | `1.07 m` | **REQUIRED** (`crates/env`) |
| Nonlinear Kepler vs Linearized CW (`250 m`) | `0.157 m` | **REQUIRED** (Encke) |
| Differential SRP + Eclipse | `0.0295 m` | **INCLUDED** (for eclipse illumination & Day/Night sensor coupling) |
| `J3 + J4` Higher Zonal Gravity | `0.00208 m` | **INCLUDED** (negligible cost, improves OEM accuracy) |
| Gravity-Gradient Attitude Libration (1 orbit) | `0.81 deg` (`3.59 N·m` peak) | **REQUIRED** (`crates/env`) |
| Draco Valve Lag / `35 ms` MIB (`14 N·s`) | `1.17 mm/s` Δv quantum | **REQUIRED** (`crates/dock2`) |

### 2.2 Automated Rust V&V Suite (`25/25` PASS) + Independent Cross-Checks
- **`crates/env` (`18/18` tests PASS):**
  - Kepler 10-orbit conservation: `rel_E = 2.680e-14`, `rel_h = 1.349e-14`, `return_pos_rel = 2.574e-12`.
  - NESC Check Case 2 (`28,800 s`, `TASK-5 VV-2`): `max_rel_E = 2.552e-14`, `max_rel_h = 1.294e-14`.
  - NESC Check Case 3A `J2` nodal regression (`TASK-5 VV-3`): `-5.0348 deg/day` vs `-5.0480 deg/day` (`0.261%` err).
  - Internal Encke vs Cowell 1-orbit agreement: `4.178e-7 m` position, `4.817e-10 m/s` velocity.
  - **Independent Python Cartesian Cowell RK4 cross-check (`cross_check_cowell.py`, 1 full orbit = `5,560 s`, full `J2–J4 + Drag + Conical SRP`):** target ECI residual `7.857e-6 m`, relative position residual `5.660e-6 m` (gate `< 1.0 m/orbit`, **PASS**).
  - Step-refinement self-consistency (`86,400 s`, `1.0 s` vs `0.25 s`, `TASK-5 VV-5` initial state): `3.878e-6 m` (2B), `1.071e-4 m` (`J2–J4`).
  - Euler torque-free polhode (`TASK-5 VV-7`): `rel_T = 1.79e-15`, `rel_H = 1.51e-15`, `lambda_err = 1.33e-16 rad/s`.
  - Gravity-gradient libration frequency: `0.00190%` error vs closed form.
  - Cylindrical eclipse (`beta* = 69.8691°`, entry/exit error `<= 0.0030 s < DT`) and conical eclipse (`415 km, beta = 0°`: `35.913 min` umbra + `16.41 s` total penumbra).
  - Non-planar `J2` LVLH angular rate vs central finite difference: `9.75e-14 rad/s` max error.
  - Full 6-DOF + quaternion attitude RK4 order (`TASK-5 VV-10`): `p12 = 3.969`, `p23 = 3.990` (gate `>= 3.9`).
  - **External Empirical Validation vs Live NASA/JSC/FOD/TOPO ISS OEM (`2026-12-04T12:00:00Z`, `MASS=477610 kg`, `DRAG_AREA=1378.30 m²`, `DRAG_COEFF=1.70`):**
    - 1-orbit (`92 min`): Two-body `26,010.79 m` → `J2–J4` `683.01 m` → `J2–J4 + OEM Drag` **`648.79–680.38 m`** (**38×–40× reduction**).
    - 1-day (`24 hr`): Two-body `373,009.15 m` → `J2–J4` `25,785.15 m` → `J2–J4 + OEM Drag` **`17,702.60–25,173.02 m`** (**15×–21× reduction**).
- **`crates/dock2` (`7/7` tests PASS):**
  - 16-Draco 6-DOF controllability (12/12 pure axes `< 4.2e-5`) and single-jet fault tolerance (`< 1e-3`).
  - Solenoid valve MIB exactness (`1.78e-15 N·s` error) + asymmetric tail-off.
  - Tsiolkovsky rocket equation (`rel_err = 2.46e-12`) + propellant exhaustion / dispersed-thrust mass-impulse conservation (`rel_err = 2.17e-15`, zero thrust/plume on empty tanks).
  - Plume impingement scaling + CoM lever-arm torque.
  - IDSS Rev F Note 1 CG lateral speed rejection (`> 0.04 m/s`) + strict `±10°` `IRSIS 2019` approach corridor enforcement.
  - **30-Flight Nominal Dispersed Monte Carlo (`VV_MONTE_CARLO_30`):** **30/30 contacted**, **30/30 IDSS pre-contact passed**, **30/30 strict `±10°` corridor ok**, `mean_v_close = 0.0759 m/s`, `max_lat_off = 0.0139 m`, `max_py = 0.092 deg`, `mean_prop = 1.414 kg`, `peak_IDA_plume = 226.155 N`.

### 2.3 Cross-Target Determinism, Clippy, and Frozen v1 Regression Gates
- **Native `x86_64` ↔ `wasm32-unknown-unknown` Parity (`scripts/wasm2_parity.mjs`):** **14/14 BIT-EXACT FNV-1a MATCHES** (ABI probe + 7 `crates/env` including eclipse-crossing seed `999` + 6 `crates/dock2` up to 48,000 ticks hashing full state, propellant, valves, commanded mask, plume wrench, and referee verdict).
- **Clippy (`-D warnings`):** 0 warnings on both native (`--all-targets`) and `wasm32-unknown-unknown` (`--lib`) across `spacebench-env`, `spacebench-dock2`, and `spacebench-wasm2`.
- **Frozen v1 Isolation & `scripts/check.sh`:**
  - `git diff --quiet main -- crates/core crates/dock crates/ffi crates/text crates/labels crates/export`: **`FROZEN_V1_CRATES_UNTOUCHED`** (0 bytes changed).
  - Full v1 `scripts/check.sh`: **6/6 PASS** (`PASS physics`, `PASS clippy`, `PASS determinism`, `PASS dock_parity`, `PASS text_parity`, `PASS certification = 180/180`).
- **Disk Hygiene:** `19 GB` free on `/` (`>= 8 GB` requirement satisfied).

---

## 3. Independent Technical Audit (`pv-sol-high`) & Disposition

An independent cross-lab read-only audit (`pv-sol-high`) reviewed every file in `crates/env`, `crates/dock2`, `crates/wasm2`, `scripts/wasm2_parity.mjs`, and the documentation/ledger. It reported **0 CRITICAL**, **4 HIGH**, **6 MEDIUM**, and **3 LOW** findings, confirming the core Encke/zonal/drag/GG/valve/Steiner math was sound. **All 13 findings (4 HIGH, 6 MEDIUM, 3 LOW) were resolved and covered by new regression tests before commit:**
- **HIGH-1:** Aligned `Q_D0_TO_LVLH` with `TASK-5 §1` (`+x_D = -T`, `+y_D = -N`, `+z_D = +R`, passive IDA-2 ring at `+5 m` on `+V-bar`) and updated CW Coriolis feedforward sign.
- **HIGH-2:** Added `IDSS Rev F Table 3.3.1.1-2 Note 1` vehicle-CG lateral speed (`<= 0.04 m/s`) and final-step crossing adjudication; labeled the referee accurately as pre-contact plane-crossing.
- **HIGH-3:** Enforced strict port-centered `±10°` `IRSIS 2019` cone (`range >= 0 && lat <= max(0.10 m, range * tan(10°))`).
- **HIGH-4:** Computed requested scalar impulse from dispersed forces and scaled throttles/wrench/plume/impulse by `delivered_scale in [0, 1]` from `consume_impulse` (zero thrust/plume when depleted).
- **MEDIUM-1..6 & LOW-1..3:** Passed body CoM to plume torque + unit `d_hat`; synced chaser drag/SRP mass to `m_eff`; added non-planar LVLH precession term (`9.75e-14 rad/s` vs finite diff); fixed conical tangent-cone `R_E/cos(alpha)` intercept; added quaternion attitude error to RK4 order norm (`3.969 / 3.990`); expanded `wasm2` parity to 14/14 with eclipse-crossing & plume/referee hashing; aligned provenance ledger tags (`J2–J4 = DERIVED`, atmosphere = `ESTIMATE`, IDSS mass = `Table 3.3.1.2-1`); added `oem.rs` finite/calendar validation and `draco.rs` `window_ticks < min_pulse_ticks` guard.

---

## 4. Remaining Planned Work (Phases 3 & 4)
1. **Phase 3 (`crates/dock2/src/sensors.rs`):** Implement `DragonEyeFlightRealistic` (`5 Hz`, `128×128`, `0.38°/px`, NESC `NASA/TM-2013-217992` noise + `0.34 m` saturation + `20 s` dropout), IDA-2 PDT (`NTRS 20150001899`), eclipse/sun-in-FOV coupling, and 12-state ES-EKF per `crates/dock2/docs/sensor_and_soft_capture_spec.md` §1; run sensor-in-the-loop and failed-jet Monte Carlo suites.
2. **Phase 4 (`crates/dock2/src/soft_capture.rs`):** Implement the 6-strut compliant passive Stewart hexapod soft-capture mechanism (`Ø1200 mm` IDSS Rev F ring, `IDSS Table 3.3.1.4-1` load limits, 6-microswitch shear-bounce persistence, `IRSIS 2019` Free Drift) per `sensor_and_soft_capture_spec.md` §2 and validate against `crates/dock2/docs/matthews_fig8_shape_target.csv`.
