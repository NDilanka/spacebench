# SpaceBench v2 — Phase 3 & Phase 4 Engineering Design Specification & V&V Test Plan

**Status:** Engineering Design Specification & Verification Plan (reconciled 1:1 with `TASK-5` single source of truth `nasa-spacex-flight-physics-spec.md` & `flight-physics-params.json`)
**Contract:** `CONTRACT_VERSION = 2` (Phase 3 & 4 extend `crates/dock2` behind deterministic configuration flags without modifying frozen v1 Halo crates)
**Provenance Discipline:** Every parameter is explicitly tagged `PRIMARY-SOURCED`, `DERIVED`, or `ESTIMATE`. No proprietary or restricted documents (including `SSP 50808`) are cited or used. This specification models a **Dragon-class visiting vehicle** adhering to public NASA/IDSS/IRSIS standards and never claims 100% exact SpaceX proprietary flight software or hardware parameters.

---

## 1. Phase 3 — Relative Navigation & Sensor Suite Specification

### 1.1 Flight-Heritage Primary Sources (Reconciled with TASK-5)
| Component | Primary Public Source | URL | Verified Public Flight Facts Used |
|---|---|---|---|
| **DragonEye 3D Flash LIDAR** | NESC `NASA/TM-2013-217992` (`NTRS 20130013460`) & Christian & Cryan (`NTRS 20140000616`) | https://ntrs.nasa.gov/citations/20130013460 ; https://ntrs.nasa.gov/citations/20140000616 | `128 × 128` (`16,384 px`) InGaAs APD flash array; **`5 Hz`** DTO flight operating rate; `8 – 1,000 m` range bin (`~750 m` RGPS→LIDAR handoff matching `IRSIS 2019` §3.3.2); **`0.38 deg/px`** IFOV (`~48.6°` FOV, whole-pixel bearing quantization `0.38°/√12 ≈ 0.110°`); measured flight horizontal bearing std **`0.10°–0.15°`** (`90% CI: 0.146°–0.150°`), vertical **`0.10°–0.38°`**; range std **`0.202–0.347 m`**; saturated pixel range spike up to **`0.34 m`**; reflector-8 dropout **`20 s`**; NESC requirement refs: range noise `±0.15 m` (`7–50 m`), `±1.00 m` (`50–500 m`), `±3.00 m` (`500–1500 m`), bearing `±0.176°`, range bias `0.10 m + 1%` (`7–50 m`). |
| **IDA-2 Peripheral Docking Target (PDT)** | Foster, Blaschak, Eldridge, Brazzel, Spehar (2015), `NTRS 20150001899` | https://ntrs.nasa.gov/citations/20150001899 | Passive retroreflector array on IDA-2 perimeter: circular fiducials **`Ø76.2 mm` OD** (`AnoBlack Cr`, `ε = 0.64–0.74`, `α_s ≈ 0.94`) / **`Ø25.4 mm` ID** (`3M 3000X` retroreflective tape under Schott `GG-395`/`RG-1000` glass, reflectance `> 90%`), `50.8 × 12.7 mm` crosshairs on `AZ-93` white plate. |
| **Optical & LWIR Thermal Cameras** | NASA AR&D Common Sensor Spec (`NTRS 20150002825`) & `IRSIS 2019` Table 3.3.2.1-1 | https://ntrs.nasa.gov/citations/20150002825 | Visible camera `400–700 nm`, `5–10 Hz`, `< 300 µrad/px` (prox ops), `> 1000:1` DR (drops out in umbra); LWIR thermal camera `8–14 µm`, `3–5 Hz`, lighting-independent across eclipse. `IRSIS` SSDS close-range limits: `≤ 2 cm` 3σ pose, `≤ 0.5°` 3σ attitude, `≥ 1 Hz`, operational with Sun in FOV. |
| **Solar Illumination & Eclipse Coupling** | `crates/env::srp_eclipse::evaluate_eclipse` (IAU 2012/2015 + WGS 84 tangent-cone shadow with linear-in-radius penumbra ramp) | `crates/env/src/srp_eclipse.rs` | Provides `Sunlit`, `Penumbra`, and `Umbra` regime + fractional illumination `nu in [0, 1]` and Earth-to-Sun vector `sun_dir_eci` at every tick (`h = 415 km`, `beta* = 69.87°`, `beta = 0°`: cylindrical `36.05 min`, conical umbra `35.91 min` + `~8 s` penumbra transitions). |

### 1.2 Selectable Sensor Fidelity Modes (`crates/dock2/src/sensors.rs`, `#![no_std]`)
All Phase 3 sensors use `libm = "=0.2.16"` and deterministic SplitMix64 / Xoshiro256** PRNG seeded solely from `(scenario_seed, tick, sensor_id)` (zero OS entropy, zero heap allocation, bit-exact Native ↔ `wasm32-unknown-unknown`):
1. **`SensorProfile::Madonna2025`** (`PRIMARY-SOURCED` simulation model): `10 Hz` fused sub-pixel model (`σ_⊥ = 0.0007502 + 0.0005095 R` → `0.029°–0.034°`, `σ_LOS = -0.03352 + 0.03858 R^0.24`, `σ_att = 0.17°`), retained for backwards comparison with SpaceBench v1 benchmarks.
2. **`SensorProfile::DragonEyeFlightRealistic`** (`PRIMARY-SOURCED` NESC `NASA/TM-2013-217992` + `IRSIS 2019` SSDS):
   - **`5 Hz` cadence** (`every 40 ticks` at `DT = 0.005 s`), `128 × 128` pixel grid with `0.38 deg/px` IFOV quantization (`±0.110°` quantization floor), horizontal bearing std `0.125°` (`0.10°–0.15°`), vertical bearing std `0.145°` (`0.10°–0.38°`), range-tiered noise (`±0.15 m` for `7–50 m`, `±1.00 m` for `50–500 m`, `±3.00 m` for `500–1500 m`), and close-range fused PDT lock (`≤ 2 cm` 3σ pose, `≤ 0.5°` 3σ attitude inside `20 m` per `IRSIS 2019` Table 3.3.2.1-1).
   - **Eclipse & Sun-in-FOV Coupling:** Queries `evaluate_eclipse(&r_chaser_eci, &sun_dir_eci, EclipseModel::Conical)`:
     - In `Umbra` (`nu == 0.0`): Visible camera emits `Dropout::EclipseDarkness`; Flash LIDAR and LWIR thermal camera remain **nominal** (`IRSIS RDV-SSDS-112`).
     - In `Sunlit`/`Penumbra` with solar boresight angle `phi_sun < 20 deg` (`ESTIMATE`): Visible camera blinds (`Dropout::SunBlinding`); Flash LIDAR degrades smoothly under glare (`phi_sun in [10°, 25°]`) and injects optional NESC-calibrated saturation range spikes (`+0.34 m`).
   - **Historical Fault Injection Hooks (`PRIMARY-SOURCED` flight anomalies):**
     - `LidarDropout { start_s, duration_s: 20.0 }` (NESC STS-127 reflector-8 20 s dropout).
     - `LidarSaturationSpike { bias_m: 0.34 }` (NESC saturated pixel range spike).
     - `RgpsHandoff { range_m: 750.0 }` (`IRSIS 2019` §3.3.2 RGPS→SSDS transition).
   - **200 Hz FOG IMU + 12-State Error-State EKF (`ESTIMATE`):** Nav-grade FOG IMU (`ARW 0.005 deg/√hr`, bias `0.01 deg/hr`, white rate `0.005 deg/s`, accel bias `50 µg`) propagates `[delta_r, delta_v, delta_theta, delta_b_gyro]` at `200 Hz` and fuses `5 Hz` LIDAR/PDT fixes via Joseph-form covariance update (`P = (I - K H) P (I - K H)^T + K R K^T`).

### 1.3 Phase 3 V&V Test Plan
| Test ID | Objective | Pass Gate |
|---|---|---|
| `P3-V1` | Zero-noise IDA-2 PDT (`Ø76.2/25.4 mm`) 3-retroreflector Kabsch/PnP exact pose recovery | Position error `< 1e-11 m`, attitude error `< 1e-11 rad` across 100 poses |
| `P3-V2` | Full `beta = 0°` orbit eclipse & sun-in-FOV transition (`crates/env::evaluate_eclipse`) | Visible camera drops out across conical umbra (`35.91 min`, vs `36.05 min` cylindrical) and ramps across `~8 s` penumbra; Flash LIDAR & LWIR remain nominal in umbra; sun-cone blinding activates strictly when `nu > 0` and `phi_sun < 20°` |
| `P3-V3` | ES-EKF NEES consistency under `DragonEyeFlightRealistic` noise + `20 s` reflector-8 dropout | Mean 12-DOF NEES inside 95% χ² bounds `[10.8, 13.3]`; `3σ` close-range pose `< 0.02 m`, attitude `< 0.5°` (meeting `IRSIS Table 3.3.2.1-1`) |
| `P3-V4` | Sensor-in-the-loop As-Flown ISS Monte Carlo (30 flights + NESC `0.34 m` spike + `20 s` dropout) | `>= 29/30` IDSS Rev F pass rate; bit-exact Native ↔ `wasm32` FNV-1a parity |

---

## 2. Phase 4 — Compliant 6-DOF Passive Hexapod Soft-Capture Mechanism Specification

### 2.1 Flight-Heritage Primary Sources & Provenance Boundary (Reconciled with TASK-5)
- **Primary Mechanism Source:** Jaret Matthews, Caitlin Driscoll, Edward Fouad, Andrew Welter (SpaceX), Marc Jarmulowicz, Jessica Ipnar (Dynamic Concepts), *"The Development of the SpaceX Docking System"*, **45th Aerospace Mechanisms Symposium**, NASA JSC, 2020, pp. 483–496 (`https://www.esmats.eu/amspapers/pastpapers/pdfs/2020/matthews.pdf`, PUBLIC).
- **Primary Load & Geometry Standard:** **IDSS IDD Revision F** (`NTRS 20220011643`, Approved for Public Release):
  - **SCS Ring Geometry (`PRIMARY-SOURCED`):** 3 inward-pointing guide petals (`120°` spacing), conic outline intersects SCS mating plane at **`Ø1200.0 mm` (`r = 0.600 m`)** (replaces v1's `0.65 m` proxy); striker `B = 114.0 +0/-0.2 mm`, `E = 2.0 +0.5/-0 mm`.
  - **SCS Max Interface Loads (`Table 3.3.1.4-1`, `PRIMARY-SOURCED`):** Tension `3,900 N`, Static compression **`3,500 N`**, Dynamic compression ($\le 0.1\text{ s}$) **`6,500 N`**, Shear `3,200 N`, Bending `2,800 N·m`, Torsion `1,500 N·m`.
  - **SCS Max Component Loads (`Table 3.3.1.4-2`, `PRIMARY-SOURCED`):** Mech. latch tension `3,000 N`, Ring-to-ring compression `3,000 N`, Petal edge contact `3,500 / 2,300 / 2,300 / 1,000 N` at `0 / 10 / 60 / 80%`.
  - **HCS Hard Capture (`Sec. 3.2.3.4` & `Table 3.3.2.1-1`, `PRIMARY-SOURCED`):** `12` hooks with preload `31,300–44,340 N` (design limit `50,000 N`), seal closure `97,150 N`, `3` separation springs `< 2,670 N` total (`39.2–47.5 N·m` stored energy).
  - **Free Drift at Contact (`IRSIS 2019` §3.1.3.1 & App. B, `PRIMARY-SOURCED`):** Both target and visiting vehicle inhibit thrusters, CMGs, and magnetic torquers at docking contact/latching.
- **Explicit Separation from Boeing/NASA NDS Block 1:** Crew Dragon uses a **fully passive** 6-strut Stewart hexapod with rotary spring + **eddy-current damper (ECD)** attenuator arms retracted by **3 dual-wound linear actuators** (`8 cm/s` design contact speed, `~4%` of Dragon 2 mass, `> 450` SDTS tests, 5-flight reusable). Boeing/NASA NDS Block 1 (`JSC-65795 Rev H`) uses 6 active electromechanical actuators (`0.03–0.06 m/s`) and is NOT substituted here.
- **Explicit Provenance Honesty:** Matthews et al. (2020) intentionally redacts all numeric values of rotary spring stiffness, preload, eddy-current damping, crank lengths, and Figure 8 axis tick labels. Every numerical stiffness/damping constant below is tagged **`ESTIMATE`** and bounded directly from kinetic energy balance, IDSS Table 3.3.1.4-1 load ceilings, and TASK-5's visual digitization of Matthews Figure 8.

### 2.2 6-DOF Passive Stewart-Gough Hexapod Dynamics (`crates/dock2/src/soft_capture.rs`)

#### 2.2.1 Geometry & Kinematics (`PRIMARY-SOURCED` ring radius + `ESTIMATE` strut layout)
- **Active Soft-Capture Ring (SCR):** Mating plane radius **`R_ring = 0.600 m`** (`Ø1200.0 mm`, `PRIMARY-SOURCED` IDSS Rev F), SCR rigid-body mass `m_scr = 85.0 kg` (`ESTIMATE`, subset of `~4%` docking mechanism mass), deployed ready-to-capture axial stroke `x_ext = +0.35 m` (`ESTIMATE`, matching TASK-5 §4.2 stroke envelope).
- **6 Struts Organized as 3 Units × `(Left, Right)` (`PRIMARY-SOURCED` Matthews Fig. 8 architecture):**
  - Base bulkhead anchor pairs at `(0° ± 12°, 120° ± 12°, 240° ± 12°)` on radius `R_base = 0.70 m` (`ESTIMATE`).
  - Upper SCR joint pairs at `(60° ± 12°, 180° ± 12°, 300° ± 12°)` on radius `R_ring = 0.600 m`.
  - **Opposing Polarity Sign Convention (`PRIMARY-SOURCED` Fig. 8):** Within each Unit `u in {1, 2, 3}`, `Left` rotary attenuator arm encoder `theta_{u,L}` deflects **negative** upon axial compression while `Right` arm `theta_{u,R}` deflects **positive**:
    ```text
    theta_{u,L} = -asin(clamp((L_nom - L_{u,L}) / r_arm, -0.95, 0.95))
    theta_{u,R} = +asin(clamp((L_nom - L_{u,R}) / r_arm, -0.95, 0.95))
    ```
    with crank-arm radius `r_arm = 0.14 m` (`ESTIMATE`).

#### 2.2.2 Rotary Helical Spring + Eddy-Current Damper Law (`ESTIMATE`, Calibrated to Matthews Fig. 8)
Each attenuator arm `i in 0..6` produces rotary torque:
```text
tau_arm_i = -tau_preload * tanh(theta_i / 0.01) - k_theta * theta_i - c_eddy * theta_dot_i - tau_stop(theta_i)
```
**Physics-Bounded Parameter Sizing (Reconciled with TASK-5 §4.2):**
- Reduced two-body mass: `m_eff = (12,519 * 477,610) / (12,519 + 477,610) = 12,199.2 kg` (or `11,705.9 kg` at `12,000 kg` class; `DERIVED`).
- Nominal Demo-1 kinetic energy at `v_c = 0.08 m/s`: `E_nom = 38.9–40.1 J` (`15.6–62.6 J` over `0.05–0.10 m/s` IDSS range).
- **Matthews Fig. 8 Underdamped Logarithmic Decrement (`DERIVED` from visual digitization in TASK-5 §4.2):**
  - First peak at `~0.35–0.45` horizontal grid units (`100%` peak); first opposite-sign overshoot at `~0.8–0.9` grid units at **`M_p = 30–45%`** of peak amplitude → effective damping ratio:
    $$\zeta = \frac{-\ln M_p}{\sqrt{\pi^2 + \ln^2 M_p}} \in [0.25, 0.35] \quad (\text{nominal } \zeta = 0.30)$$
- Bounded axial & per-arm `ESTIMATE` parameters satisfying both `ζ = 0.30` and IDSS Table 3.3.1.4-1 load limits (`< 3,500 N` static / `< 6,500 N` dynamic):
  - Effective axial stiffness **`k_ax = 12,000 N/m`** (within `[8,000, 20,000] N/m`, peak axial stroke `~0.08 m < 0.35 m`, peak axial force `~1,150 N << 3,500 N`) → per-arm rotary stiffness `k_theta = 49.0 N·m/rad` (`ESTIMATE`).
  - Effective axial damping **`c_ax = 2 * 0.30 * sqrt(12,000 * 12,199.2) = 7,260 N·s/m`** → per-arm rotary eddy-current damping `c_eddy = 29.6 N·m·s/rad` (`ESTIMATE`).
  - Caged helical spring preload `tau_preload = 1.2 N·m` (`ESTIMATE`); hard-stop stiffness `k_stop = 2,500 N·m/rad` beyond `|theta_i| > 1.05 rad`.

#### 2.2.3 Petal Camming, Striker-Plate Latches & Microswitch Persistence Counter
At `DT = 0.005 s` (10 RK4 sub-steps at `dt_sub = 0.0005 s` during active contact):
1. **3-Petal Contact:** Penalty normal contact (`k_c = 2.5e5 N/m`, `c_c = 1.2e3 N·s/m`) + sliding friction (`μ_f = 0.12`), reporting instantaneous 6-DOF interface loads checked against **IDSS Table 3.3.1.4-1** (`Tension ≤ 3,900 N`, `Static Comp ≤ 3,500 N`, `Dyn Comp ≤ 6,500 N`, `Shear ≤ 3,200 N`, `Bending ≤ 2,800 N·m`, `Torsion ≤ 1,500 N·m`).
2. **Passive Latch Pawls & 6 Microswitches (`PRIMARY-SOURCED` Matthews 2020 + `ESTIMATE` debounce):**
   - Each of the 3 petals hosts passive striker-plate latch pawls (`B = 114.0 mm`, `E = 2.0 mm`) and **2 plunger microswitches** (`6` total), plus binary travel limit switches (`0/1` pulses per arm matching Matthews Fig. 8: `1–3` crisp pulses during the first half of attenuation).
   - **Shear-Bounce Persistence Counter (`PRIMARY-SOURCED` Matthews 2020 flight-software lesson):** Requires continuous microswitch persistence across `N_persist = 100` ticks (`0.50 s`, `ESTIMATE`) on `3/3` petals before declaring `SOFT_CAPTURE`, eliminating false latch declarations from momentary shear bounce.
   - **Free-Drift & Failed-Capture Retreat:** Upon first contact, `crates/dock2` enforces `IRSIS 2019` Free Drift (inhibiting chaser RCS and ISS CMGs). If `SOFT_CAPTURE` is not achieved within `T_timeout = 8.0 s` or separation rebound exceeds `0.05 m`, the state machine transitions to `FAILED_CAPTURE_RETREAT`.

### 2.3 Matthews et al. (2020) Figure 8 Quantitative Shape Validation Protocol (`VV-8`)
Reference file: `crates/dock2/docs/matthews_fig8_shape_target.csv` (`ESTIMATE` dimensionless envelope anchored to TASK-5's visual digitization of Matthews Fig. 8's 6-division time grid `g_t in [0.0, 6.0]` and normalized arm deflection `theta_norm = theta / |theta_peak|`):
1. **Opposing Polarity Check:** For Units 1–3, `Left` arms reach negative peak (`-1.0`) while `Right` arms reach positive peak (`+1.0`).
2. **Underdamped Overshoot Ratio (`M_p`):** First peak at `g_t in [0.35, 0.45]`; first opposite-sign overshoot at `g_t in [0.80, 0.95]` with amplitude **`30% – 45%`** (`ζ in [0.25, 0.35]`).
3. **Settling & Limit-Switch Signature:** Oscillations decay to `< 5%` of peak by `g_t = 3.0` (flat equilibrium across `[3.0, 6.0]`), with **`1–3` crisp `0/1` travel limit-switch pulses** per arm in `[0.0, 3.0]`.
4. **Energy Balance & IDSS Load Compliance:** Analytical energy balance error `< 1e-8`; peak axial compression `< 3,500 N` (`IDSS Table 3.3.1.4-1`); `3/3` petals latched & debounced across all IDSS Rev F corners; out-of-envelope contact (`v_c = 0.18 m/s` or `lat = 0.16 m`) triggers `FAILED_CAPTURE_RETREAT`.
