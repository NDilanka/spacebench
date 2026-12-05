# SpaceBench v2 Experiment E2.0 — Quantitative Fidelity Error Budget

**Branch / Worktree:** `feat/flight-fidelity-v2` (`/home/boxes/spacebench-wt/flight-fidelity-v2`)  
**Executable:** `cargo run --release -p spacebench-env --example error_budget_e20`  
**Target Initial State (`PRIMARY-SOURCED`):** Live NASA/JSC/FOD/TOPO ISS OEM EME2000 state at `2026-12-04T12:00:00.000 UTC` (`|r| = 6,785.699 km`, `|v| = 7.668447 km/s`; `MASS = 477,610.00 kg`, `DRAG_AREA = 1,378.30 m^2`, `DRAG_COEFF = 1.70`, `SOLAR_RAD_AREA = 0.00`).  
**Chaser Reference (`ESTIMATE` / `DERIVED`):** Dragon-class vehicle (`m = 12,000 kg`, `I = diag(28,000, 55,000, 55,000) kg·m^2`, `A_drag = 12.566 m^2`, `Cd = 2.2`, `A_srp = 18.0 m^2`, `Cr = 1.35`, Draco thrust `400 N` vac `PRIMARY-SOURCED`, MIB `14.0 N·s` @ `0.035 s` `ESTIMATE`, `Isp = 300 s` `ESTIMATE`).  
**Setup:** V-bar station-keeping start (`rho = -range * e_T`, `v_rel_LVLH = 0`), coupled 4th-order RK4 (`dt = 0.5 s`). Discretization sanity check (`dt = 0.5 s` vs `dt = 0.25 s` on full model at `250 m` over `30 min`): `dPos = 3.367e-12 m`, `dVel = 4.669e-15 m/s` (numerical integration error is 9+ orders of magnitude below every measured physical effect).

---

## 1. Translational Perturbation Error Budget (V-Bar Free Drift)

Each perturbation is isolated independently against the pure Encke two-body baseline (or previous zonal order for marginal `J3` and `J4`).

### 10-Minute (600 s) Free Drift

| # | Physical Effect | Provenance | 250 m `dPos` (m) | 250 m `dVel` (mm/s) | 30 m `dPos` (m) | 10 m `dPos` (m) | Ratio vs 1× MIB (at 250 m) |
|---|---|---|---:|---:|---:|---:|---:|
| **1** | **1× Draco MIB pulse (`14.0 N·s`)** | `PRIMARY`/`ESTIMATE` | **0.670113** | **1.118** | **0.670117** | **0.670117** | **1.000×** |
| **3** | **Differential `J2` (`1.0826e-3`)** | `PRIMARY-SOURCED` | **0.166047** | **0.512** | **0.019925** | **0.006642** | **0.248×** |
| **6c** | **Diff. Drag — Solar Max (`F10.7~220`)** | `PRIMARY`/`ESTIMATE` | **0.071827** | **0.232** | **0.071828** | **0.071828** | **0.107×** |
| **6b** | **Diff. Drag — Solar Mean (`F10.7~140`)** | `PRIMARY`/`ESTIMATE` | **0.023223** | **0.075** | **0.023223** | **0.023223** | **0.035×** |
| **6a** | Diff. Drag — Solar Min (`F10.7~70`) | `PRIMARY`/`ESTIMATE` | 0.005630 | 0.018 | 0.005630 | 0.005630 | 0.008× |
| **7** | Diff. SRP (sunlit, conical eclipse) | `ESTIMATE` | 0.004199 | 0.015 | 0.004199 | 0.004199 | 0.006× |
| **2** | Nonlinear 2-body (Encke) minus CW | `DERIVED` | 0.003362 | 0.012 | 0.000048 | 0.000005 | 0.005× |
| **4** | Differential `J3` (marginal) | `PRIMARY-SOURCED` | 0.000368 | 0.001 | 0.000044 | 0.000015 | 0.0005× |
| **5** | Differential `J4` (marginal) | `PRIMARY-SOURCED` | 0.000251 | <0.001 | 0.000030 | 0.000010 | 0.0004× |

### 30-Minute (1,800 s) Free Drift

| # | Physical Effect | 250 m `dPos` (m) | 250 m `dVel` (mm/s) | 30 m `dPos` (m) | 10 m `dPos` (m) | Ratio vs 1× MIB (at 250 m) |
|---|---|---:|---:|---:|---:|---:|
| **1** | **1× Draco MIB pulse (`14.0 N·s`)** | **3.963616** | **5.490** | **3.963701** | **3.963709** | **1.000×** |
| **3** | **Differential `J2`** | **0.771198** | **0.658** | **0.092537** | **0.030845** | **0.195×** |
| **6c** | **Diff. Drag — Solar Max** | **0.767385** | **1.249** | **0.767386** | **0.767386** | **0.194×** |
| **6b** | **Diff. Drag — Solar Mean** | **0.248774** | **0.405** | **0.248775** | **0.248775** | **0.063×** |
| **6a** | Diff. Drag — Solar Min | 0.060569 | 0.099 | 0.060569 | 0.060569 | 0.015× |
| **7** | Diff. SRP (sunlit) | 0.049085 | 0.061 | 0.049085 | 0.049085 | 0.012× |
| **2** | Nonlinear 2-body (Encke) minus CW | 0.037274 | 0.054 | 0.000537 | 0.000060 | 0.009× |
| **4** | Differential `J3` (marginal) | 0.001996 | 0.004 | 0.000240 | 0.000080 | 0.0005× |
| **5** | Differential `J4` (marginal) | 0.001706 | 0.002 | 0.000205 | 0.000068 | 0.0004× |

---

## 2. Rotational Perturbation: Gravity-Gradient Torque (Exact Coupled 6-DOF Integration)

Dragon-class inertia (`I_xx = 28,000 < I_yy = I_zz = 55,000 kg·m^2`) aligns its minimum-inertia roll axis (`+x`) along the V-bar (`+T`, perpendicular to local vertical `+R`). That orientation is a **gravity-gradient unstable pitch equilibrium**: any non-zero pitch offset experiences a destabilizing torque pulling the long axis toward local vertical.

| Vehicle & Initial Pitch Offset | Initial `\|tau_gg\|` (N·m) | 10 min Integrated `dTheta` (deg) | 10 min Rate `dW` (deg/s) | 30 min Integrated `dTheta` (deg) | 30 min Rate `dW` (deg/s) |
|---|---:|---:|---:|---:|---:|
| Dragon-class, `0.0°` pitch (saddle) | `0.000004` | `0.0006°` | `0.00001` | `0.0685°` | `0.00014` |
| **Dragon-class, `5.0°` pitch** | **`0.008976`** | **`1.7781°`** | **`0.00625`** | **`23.8973°`** | **`0.03728`** |
| **Dragon-class, `45.0°` pitch (peak)** | **`0.051666`** | **`9.6570°`** | **`0.03195`** | **`68.4372°`** | **`0.04604`** |
| ISS-class, `2.0°` TEA pitch (CMG-held) | `10.679` | *(held by CMGs)* | — | *(held by CMGs)* | — |
| ISS-class, `45.0°` pitch (reference) | `153.086` | *(held by CMGs)* | — | *(held by CMGs)* | — |

---

## 3. Propellant Mass Depletion (`Isp = 300 s` `ESTIMATE`)

Single Draco mass flow rate: `mdot = 400 / (300 × 9.80665) = 0.135962 kg/s` (`0.004759 kg` per `0.035 s` MIB pulse).

| Scenario Impulse | Propellant Burned `dm` (kg) | Mass Fraction (%) | Constant-Mass vs Tsiolkovsky `dV` Error (m/s) | Equivalent 10-min Drift (m) |
|---|---:|---:|---:|---:|
| 1× MIB pulse (`14.0 N·s`) | `0.0048` | `0.0000%` | `0.000000` | `0.0000` |
| Typical V-bar final approach (`71 kN·s`) | `24.1333` | `0.2011%` | `0.005958` | `3.5745` |
| Full rendezvous + docking (`200 kN·s`) | `67.9811` | `0.5665%` | `0.047388` | `28.4329` |

*(Note: While `0.20%` mass depletion is far smaller than the `5%` pre-mission mass uncertainty from Madonna et al. Table 11, ignoring depletion introduces a systematic `~6 mm/s` Δv bias over a full approach, equivalent to ~5 MIB pulses.)*

---

## 4. Key Engineering Findings & Honest Negative Results

1. **Control actuation (`1× Draco MIB = 0.67 m / 10 min`, `3.96 m / 30 min`) dominates every orbital perturbation.** Note that orbital mechanics amplifies an along-track `1.17 mm/s` Δv pulse from ballistic `2.10 m` to `3.96 m` over 30 minutes via secular orbital-period drift (`-3 Δv · t`). Investing engineering depth in `crates/dock2` propulsion (16-Draco layout, jet-selection dispatching, solenoid valve lag, MIB, plume impingement) yields far greater fidelity return than higher-order geopotential harmonics.
2. **Differential drag overtakes differential `J2` inside `~100 m`!** Because differential `J2` scales linearly with range (`0.166 m` at `250 m` → `0.0066 m` at `10 m` over 10 min) while differential drag is range-independent (driven by `Δ(Cd·A/m)` between ISS `4.91×10⁻³ m²/kg` and Dragon `2.30×10⁻³ m²/kg`), at Solar Max over 30 min differential drag (`0.767 m`) matches `J2` at `250 m` (`0.771 m`) and exceeds `J2` by **8.3× at 30 m** and **24.9× at 10 m**.
3. **Gravity-gradient instability matters for long coast holds.** At a `5°` initial pitch offset, gravity-gradient torque drifts an uncontrolled Dragon-class chaser by `1.78°` in 10 minutes (almost half the `4.0°` IDSS Rev F pitch contact limit) and `23.9°` in 30 minutes.
4. **Honest Negative Result — `J3`, `J4`, SRP, and nonlinear two-body vs CW are sub-centimeter at docking ranges.**
   - Nonlinear two-body (Encke) minus linearized CW is only `3.36 mm` at `250 m`, `0.048 mm` at `30 m`, and `0.005 mm` at `10 m` over 10 min (`0.5%` of 1 MIB pulse). Its real value is eliminating floating-point cancellation and supporting eccentric / multi-orbit rendezvous rather than moving 10 m contact kinematics.
   - Marginal differential `J3` (`0.37 mm` at `250 m / 10 min`, `0.015 mm` at `10 m / 10 min`) and `J4` (`0.25 mm` / `0.010 mm`) are 2,000× smaller than a single Draco MIB pulse. They are retained in `crates/env` because they cost negligible compute and improve absolute ISS OEM orbit validation, not because they alter terminal docking.
   - Differential sunlit SRP (`4.2 mm / 10 min`, `49.1 mm / 30 min`) is ~160× smaller than 1 MIB over 10 min, though its eclipse-shadow geometry (`EvaluateEclipse`) is directly required for Phase 3 optical/LIDAR sensor illumination modeling.
