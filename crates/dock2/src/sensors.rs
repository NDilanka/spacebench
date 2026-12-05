//! SpaceBench v2 Phase 3 — Flight-Fidelity Relative Navigation Sensor Suite
//! (`#![no_std]`, `#![forbid(unsafe_code)]`).
//!
//! Models a Dragon-class visiting vehicle sensor suite approaching ISS Node 2
//! Forward IDA-2 using public NASA/NESC/IDSS/IRSIS literature. Every constant
//! is tagged `PRIMARY-SOURCED`, `DERIVED`, or `ESTIMATE`; no proprietary or
//! restricted documents (including `SSP 50808`) are cited.
//!
//! # Sensor Components
//! 1. **DragonEye-class 3D Flash LIDAR** (`PRIMARY-SOURCED`: NESC `NASA/TM-2013-217992`
//!    / `NTRS 20130013460`, Christian & Cryan `NTRS 20140000616`): `128x128` pixel
//!    array, `5 Hz` cadence (`40` ticks at `DT = 0.005 s`), `0.38 deg/px` IFOV,
//!    range-tiered Gaussian noise (`ESTIMATE` fitted to NESC vehicle requirement
//!    bands `0.15 m` / `1.00 m` / `3.00 m`), bearing noise (`0.125 deg` horiz,
//!    `0.145 deg` vert), optional `0.34 m` peak-selection saturation spike
//!    (`ESTIMATE` positive sign from NESC 34 cm scale), deterministic dropout
//!    (e.g. STS-133 reflector-8 `20 s` dropout, §7.2 / F-9), active illumination
//!    (nominal in Earth umbra).
//! 2. **IDA-2 Peripheral Optical Docking Target (PDT) Camera** (`PRIMARY-SOURCED`
//!    target geometry: Foster et al. `NTRS 20150001899`; camera parameters &
//!    `200 m` range cap tagged `ESTIMATE` calibrated to `IRSIS 2019` Table
//!    3.3.2.1-1 3-sigma RSS close-range limits): coupled directly to
//!    `crates/env`'s conical orbital eclipse state (`evaluate_eclipse`) and
//!    sun-in-FOV blinding geometry (drops out under direct solar glare or in
//!    unlit umbra beyond active docking floodlight range).
//! 3. **Star Tracker + FOG/MEMS IMU** (`ESTIMATE`): dorsal zenith-mounted (`+z_B`,
//!    matching `+z_D = +R` outward radial in docking frame) inertial attitude
//!    sensor with sun keep-out and exact apparent Earth-limb keep-out
//!    (`asin(R_E / r) + margin`), plus stateful deterministic 200 Hz gyro bias
//!    random walk (idempotent on repeated same-tick reads), ARW, and accel noise.
//! 4. **Deterministic Fault-Injection Hooks**: hard sensor failures, timed
//!    NESC-style reflector dropouts, saturation spikes, random per-sample
//!    dropout probabilities, and gyro bias step injection.

use crate::scenario2::Dock2Kinematics;
use spacebench_core::{DT, FNV_OFFSET, Quat, Vec3};
use spacebench_env::constants::R_EARTH_WGS84_M;
use spacebench_env::math::{
    f64_max, hash_byte, hash_f64, hash_quat, hash_u64, hash_vec3, quat_exp, quat_mul,
    quat_normalize, quat_rotate, vec_add, vec_dot, vec_norm, vec_normalize, vec_scale,
};
use spacebench_env::propagator::Relative6DofState;
use spacebench_env::srp_eclipse::{EclipseModel, EclipseRegime, EclipseSample, evaluate_eclipse};

const DEG_TO_RAD: f64 = core::f64::consts::PI / 180.0;
const ARCSEC_TO_RAD: f64 = core::f64::consts::PI / (180.0 * 3600.0);

/// PRIMARY-SOURCED (`NTRS 20130013460`, `NTRS 20140000616`). DragonEye 3D Flash
/// LIDAR focal-plane array dimension (`128 x 128` pixels).
pub const DRAGONEYE_ARRAY_DIM: u32 = 128;

/// PRIMARY-SOURCED (`NTRS 20130013460`). DragonEye DTO flight operating rate (`5 Hz`).
pub const DRAGONEYE_CADENCE_HZ: f64 = 5.0;

/// DERIVED (`1 / (5 Hz * 0.005 s)`). DragonEye update period in simulation ticks.
pub const DRAGONEYE_CADENCE_TICKS: u64 = 40;

/// PRIMARY-SOURCED (`NTRS 20130013460`). DragonEye instantaneous field of view (`0.38 deg/px`).
pub const DRAGONEYE_IFOV_RAD: f64 = 0.38 * DEG_TO_RAD;

/// DERIVED (`0.5 * 128 * 0.38 deg = 24.32 deg`). DragonEye square half-FOV angle per axis (rad).
pub const DRAGONEYE_HALF_FOV_RAD: f64 = 0.5 * (DRAGONEYE_ARRAY_DIM as f64) * DRAGONEYE_IFOV_RAD;

/// PRIMARY-SOURCED (`NTRS 20130013460`). DragonEye maximum acquisition range (m).
pub const DRAGONEYE_MAX_RANGE_M: f64 = 1_000.0;

/// PRIMARY-SOURCED (`NTRS 20130013460`). DragonEye horizontal bearing 1-sigma (`0.125 deg`,
/// midpoint of measured `0.10-0.15 deg` flight band).
pub const DRAGONEYE_SIGMA_AZ_RAD: f64 = 0.125 * DEG_TO_RAD;

/// PRIMARY-SOURCED (`NTRS 20130013460`). DragonEye vertical bearing 1-sigma (`0.145 deg`,
/// inside measured `0.10-0.38 deg` flight band).
pub const DRAGONEYE_SIGMA_EL_RAD: f64 = 0.145 * DEG_TO_RAD;

/// ESTIMATE (magnitude `PRIMARY-SOURCED` from NESC `NASA/TM-2013-217992` F-9 `0.34 m`
/// saturated-pixel peak-selection error scale; deterministic positive sign is a model estimate).
pub const DRAGONEYE_SATURATION_SPIKE_M: f64 = 0.34;

/// PRIMARY-SOURCED (`NTRS 20150001899`). IDA-2 Peripheral Docking Target circular
/// retroreflector outer diameter (`76.2 mm`) and inner tape diameter (`25.4 mm`).
pub const IDA2_PDT_FIDUCIAL_OD_M: f64 = 0.0762;
pub const IDA2_PDT_FIDUCIAL_ID_M: f64 = 0.0254;

/// ESTIMATE. Optical PDT camera cadence (`10 Hz` = `20` ticks at `DT = 0.005 s`),
/// within `NTRS 20150002825` `5-10 Hz` visible camera band.
pub const OPTICAL_PDT_CADENCE_TICKS: u64 = 20;

/// ESTIMATE (model assumption aligned with ISS Keep-Out Sphere `200 m`).
/// Close-range optical docking target maximum acquisition range (m).
pub const OPTICAL_PDT_MAX_RANGE_M: f64 = 200.0;

/// ESTIMATE. Optical PDT camera half-FOV (`25 deg`) and sun-in-FOV blinding cone (`20 deg`).
pub const OPTICAL_PDT_HALF_FOV_RAD: f64 = 25.0 * DEG_TO_RAD;
pub const OPTICAL_PDT_SUN_KEEPOUT_RAD: f64 = 20.0 * DEG_TO_RAD;

/// ESTIMATE. Maximum range (m) at which visiting-vehicle docking floodlights
/// illuminate the IDA-2 `3M 3000X` retroreflective PDT during Earth umbra.
pub const OPTICAL_PDT_FLOODLIGHT_RANGE_M: f64 = 30.0;

/// ESTIMATE. DragonEye Flash LIDAR solar glare onset (`25 deg`) and hard blinding (`10 deg`).
pub const DRAGONEYE_GLARE_ONSET_RAD: f64 = 25.0 * DEG_TO_RAD;
pub const DRAGONEYE_SUN_BLIND_RAD: f64 = 10.0 * DEG_TO_RAD;

/// ESTIMATE. Star tracker cadence (`5 Hz` = `40` ticks), noise, sun keep-out (`35 deg`),
/// and angular keep-out margin ABOVE the apparent Earth limb (`25 deg`).
pub const STAR_TRACKER_CADENCE_TICKS: u64 = 40;
pub const STAR_TRACKER_SIGMA_CROSS_RAD: f64 = 10.0 * ARCSEC_TO_RAD;
pub const STAR_TRACKER_SIGMA_ROLL_RAD: f64 = 60.0 * ARCSEC_TO_RAD;
pub const STAR_TRACKER_SUN_KEEPOUT_RAD: f64 = 35.0 * DEG_TO_RAD;
pub const STAR_TRACKER_EARTH_LIMB_MARGIN_RAD: f64 = 25.0 * DEG_TO_RAD;

/// ESTIMATE. Navigation-grade FOG IMU noise & bias parameters (`200 Hz`, every tick).
pub const IMU_GYRO_ARW_RAD_SQRT_S: f64 = 0.005 * DEG_TO_RAD / 60.0;
pub const IMU_GYRO_BIAS_RW_RAD_S32: f64 = 1.0e-8;
pub const IMU_ACCEL_VRW_M_S32: f64 = 1.0e-4;
pub const IMU_ACCEL_BIAS_1SIGMA_M_S2: f64 = 50.0e-6 * 9.806_65;

/// Discrete health / availability state for any SpaceBench v2 sensor sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SensorStatus {
    /// Nominal valid measurement produced on this tick.
    Nominal = 0,
    /// Measurement valid with degraded noise (penumbra, floodlight-only, or solar glare).
    Degraded = 1,
    /// Not sampled on this tick due to sensor cadence (zero-order hold between updates).
    NotUpdated = 2,
    /// Target outside sensor range acquisition limits or field of view.
    OutOfBounds = 3,
    /// Blinded by direct solar illumination inside the sensor keep-out cone.
    SunBlinded = 4,
    /// Blinded by Earth umbra darkness beyond active floodlight illumination range.
    EclipseBlinded = 5,
    /// Blinded by Earth disk or Earth-limb keep-out margin (`rho_Earth + margin`).
    EarthBlinded = 6,
    /// Dropped out by deterministic PRNG dropout or scheduled/injected fault.
    DroppedOut = 7,
    /// Sensor permanently failed off via fault injection.
    Failed = 8,
}

impl SensorStatus {
    /// Returns `true` when the measurement carries a usable fix (`Nominal` or `Degraded`).
    #[inline]
    pub const fn is_valid(self) -> bool {
        matches!(self, Self::Nominal | Self::Degraded)
    }
}

/// Fault-injection and degradation hooks for Monte Carlo sensor robustness sweeps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SensorFaultConfig {
    /// Hard-fail the DragonEye Flash LIDAR.
    pub lidar_failed: bool,
    /// Optional timed LIDAR dropout window `(start_s, end_s)` (e.g. NESC STS-133 `20 s` dropout).
    pub lidar_dropout_window_s: Option<(f64, f64)>,
    /// Per-update deterministic LIDAR random dropout probability in `[0.0, 1.0]`.
    pub lidar_random_dropout_prob: f64,
    /// Force NESC `0.34 m` saturation range spike on every valid LIDAR fix when true.
    pub force_lidar_saturation_spike: bool,
    /// Hard-fail the IDA-2 optical PDT camera.
    pub optical_failed: bool,
    /// Per-update deterministic optical random dropout probability in `[0.0, 1.0]`.
    pub optical_random_dropout_prob: f64,
    /// Hard-fail the star tracker.
    pub star_tracker_failed: bool,
    /// Additive gyro bias fault injection in body frame (rad/s).
    pub imu_gyro_bias_injection_rad_s: Vec3,
}

impl SensorFaultConfig {
    /// Nominal fault-free configuration.
    pub const NOMINAL: Self = Self {
        lidar_failed: false,
        lidar_dropout_window_s: None,
        lidar_random_dropout_prob: 0.0,
        force_lidar_saturation_spike: false,
        optical_failed: false,
        optical_random_dropout_prob: 0.0,
        star_tracker_failed: false,
        imu_gyro_bias_injection_rad_s: [0.0; 3],
    };
}

/// Configuration for the SpaceBench v2 Phase 3 relative navigation sensor suite.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SensorSuiteConfig {
    /// Deterministic scenario seed for all sensor PRNG streams.
    pub seed: u64,
    /// Enable bounded whole-pixel `0.38 deg/px` quantization on the `128x128` DragonEye detector.
    pub enable_lidar_quantization: bool,
    /// Maximum range (m) for docking floodlight illumination of the IDA-2 PDT in umbra.
    pub optical_floodlight_range_m: f64,
    /// Sun-in-FOV keep-out half-angle (rad) for the optical PDT camera.
    pub optical_sun_keepout_rad: f64,
    /// Star tracker boresight unit vector in chaser body frame (`ESTIMATE`: zenith `+z_B`,
    /// aligned with `+z_D = +R` outward radial away from Earth during nominal `+V-bar` approach).
    pub star_tracker_boresight_body: Vec3,
    /// Earth shadow model (`Conical` recommended for accurate penumbra ramp).
    pub eclipse_model: EclipseModel,
    /// Fault-injection hooks.
    pub faults: SensorFaultConfig,
}

impl SensorSuiteConfig {
    /// Default flight-realistic configuration for `seed`.
    pub const fn flight_realistic(seed: u64) -> Self {
        Self {
            seed,
            enable_lidar_quantization: true,
            optical_floodlight_range_m: OPTICAL_PDT_FLOODLIGHT_RANGE_M,
            optical_sun_keepout_rad: OPTICAL_PDT_SUN_KEEPOUT_RAD,
            // In docking frame D0 = (-T, -N, +R), +z_D points outward radial (zenith, away from Earth).
            star_tracker_boresight_body: [0.0, 0.0, 1.0],
            eclipse_model: EclipseModel::Conical,
            faults: SensorFaultConfig::NOMINAL,
        }
    }
}

/// One DragonEye-class 3D Flash LIDAR measurement sample (`5 Hz`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LidarMeasurement {
    /// Availability / health status.
    pub status: SensorStatus,
    /// Measured target range `r` (m). Zero when not valid.
    pub range_m: f64,
    /// Measured target azimuth in chaser body frame `atan2(y_b, x_b)` (rad).
    pub azimuth_rad: f64,
    /// Measured target elevation in chaser body frame `atan2(z_b, hypot(x_b, y_b))` (rad).
    pub elevation_rad: f64,
    /// Effective 1-sigma range noise applied on this sample (m).
    pub sigma_range_m: f64,
    /// Effective 1-sigma horizontal bearing noise applied on this sample (rad).
    pub sigma_az_rad: f64,
    /// Effective 1-sigma vertical bearing noise applied on this sample (rad).
    pub sigma_el_rad: f64,
    /// Whether the NESC `0.34 m` saturation spike was active on this sample.
    pub saturation_spike_active: bool,
}

/// One IDA-2 Peripheral Optical Docking Target (PDT) camera pose sample (`10 Hz`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpticalPdtMeasurement {
    /// Availability / health status (reflects eclipse darkness & sun-in-FOV blinding).
    pub status: SensorStatus,
    /// Measured active-minus-passive ring displacement `d_ring_d` in `D` (m).
    pub d_ring_d_meas: Vec3,
    /// Measured relative attitude quaternion `q_body_to_d`.
    pub q_body_to_d_meas: Quat,
    /// Effective 1-sigma per-axis position noise (m).
    pub sigma_pos_m: f64,
    /// Effective 1-sigma per-axis attitude noise (rad).
    pub sigma_att_rad: f64,
    /// Whether docking floodlights were providing illumination in umbra.
    pub floodlight_active: bool,
}

/// One Star Tracker inertial attitude measurement (`5 Hz`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarTrackerMeasurement {
    /// Availability / health status (reflects sun & apparent Earth-limb keep-out cones).
    pub status: SensorStatus,
    /// Measured inertial attitude `q_body_to_eci`.
    pub q_body_to_eci_meas: Quat,
    /// Sun-to-boresight angle (rad).
    pub sun_angle_rad: f64,
    /// Earth-nadir-to-boresight angle (rad).
    pub earth_angle_rad: f64,
    /// Apparent Earth angular radius `asin(R_E / |r|)` at current altitude (rad).
    pub earth_apparent_radius_rad: f64,
}

/// One FOG/MEMS IMU sample (`200 Hz`, every tick).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImuMeasurement {
    /// Measured body angular velocity (rad/s).
    pub omega_body_meas: Vec3,
    /// Measured non-gravitational specific force in body frame (m/s^2).
    pub specific_force_body_meas: Vec3,
    /// Current internal gyro bias state (rad/s, for telemetry / verification).
    pub gyro_bias_rad_s: Vec3,
}

/// Full multi-sensor packet emitted on each simulation tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SensorPacket {
    /// Simulation tick index.
    pub tick: u64,
    /// Conical (or cylindrical) orbital eclipse evaluation at chaser ECI position.
    pub eclipse: EclipseSample,
    /// Angle between docking sensor boresight (`+x_B`) and Earth-to-Sun vector (rad).
    pub dock_sun_angle_rad: f64,
    /// DragonEye-class 3D Flash LIDAR sample.
    pub lidar: LidarMeasurement,
    /// IDA-2 Peripheral Optical Docking Target camera sample.
    pub optical_pdt: OpticalPdtMeasurement,
    /// Star tracker inertial attitude sample.
    pub star_tracker: StarTrackerMeasurement,
    /// 200 Hz FOG/MEMS IMU sample.
    pub imu: ImuMeasurement,
}

/// Stateful deterministic sensor suite preserving IMU bias random walk across ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RelNavSensorSuite {
    /// Suite configuration.
    pub config: SensorSuiteConfig,
    /// Evolving gyro bias state (rad/s).
    pub gyro_bias_rad_s: Vec3,
    /// Constant turn-on accelerometer bias (m/s^2).
    pub accel_bias_m_s2: Vec3,
    /// Last tick at which IMU bias random walk was stepped (guards against duplicate-tick calls).
    pub last_imu_tick: Option<u64>,
}

#[inline]
fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Strictly domain-separated counter-based stream mixer across `(seed, sensor_tag, tick)`.
/// Two full SplitMix64 rounds ensure distinct `sensor_tag` streams never alias for any `tick`.
#[inline]
fn seed_stream(seed: u64, tick: u64, sensor_tag: u64) -> u64 {
    let mut s = seed ^ sensor_tag.wrapping_mul(0xD1B5_4A32_D192_ED03);
    let mixed = splitmix64(&mut s);
    let mut s2 = mixed ^ tick.wrapping_mul(0x94D0_49BB_1331_11EB) ^ sensor_tag;
    splitmix64(&mut s2)
}

/// Strict open-interval `(0.0, 1.0)` uniform draw using 52 random bits + exact half-ULP
/// midpoint `(k + 0.5) / 2^52`: guaranteed `0.0 < u < 1.0` in IEEE-754 binary64
/// (never rounds to `0.0` or `1.0`).
#[inline]
fn rand_u01(rng: &mut u64) -> f64 {
    let z = splitmix64(rng) >> 12; // 52-bit integer in [0, 2^52 - 1]
    ((z as f64) + 0.5) * (1.0 / 4_503_599_627_370_496.0)
}

/// Evaluates a deterministic Bernoulli dropout draw with exact endpoint handling (`p <= 0` -> false, `p >= 1` -> true).
#[inline]
fn draw_dropout(rng: &mut u64, prob: f64) -> bool {
    if prob <= 0.0 {
        false
    } else if prob >= 1.0 {
        true
    } else {
        rand_u01(rng) < prob
    }
}

/// Deterministic Box-Muller pair `(z0, z1)` of independent `N(0, 1)` draws via `libm`.
#[inline]
fn rand_normal_pair(rng: &mut u64) -> (f64, f64) {
    let u1 = rand_u01(rng);
    let u2 = rand_u01(rng);
    let r = libm::sqrt(-2.0 * libm::log(u1));
    let phi = 2.0 * core::f64::consts::PI * u2;
    (r * libm::cos(phi), r * libm::sin(phi))
}

/// Analytical DragonEye-class range 1-sigma (m) as a function of true range `range_m`.
///
/// `ESTIMATE` Gaussian noise ramp calibrated to NESC `NASA/TM-2013-217992` vehicle
/// requirement bands (`±0.15 m` for `7-50 m`, `±1.00 m` for `50-500 m`, `±3.00 m`
/// for `500-1000 m`) and close-range PDT-assisted lock below `7 m`.
pub fn dragoneye_range_sigma_m(range_m: f64) -> f64 {
    let r = if range_m < 0.0 { 0.0 } else { range_m };
    if r < 7.0 {
        0.003 + (0.147 / 7.0) * r
    } else if r <= 50.0 {
        0.15
    } else if r <= 500.0 {
        0.15 + (0.85 / 450.0) * (r - 50.0)
    } else {
        1.00 + (2.00 / 500.0) * (r - 500.0)
    }
}

/// Analytical IDA-2 optical PDT per-axis position & attitude 1-sigma at `range_m` (`ESTIMATE`).
///
/// Calibrated so **3-sigma RSS** (`3 * sqrt(3) * sigma_axis`) satisfies `IRSIS 2019`
/// Table 3.3.2.1-1 close-range limits (`3-sigma RSS <= 0.02 m` inside `10 m`:
/// `3*sqrt(3)*0.0035 = 18.2 mm`; `3-sigma RSS <= 0.50 deg` inside `80 m`:
/// `3*sqrt(3)*0.088 deg = 0.457 deg`).
pub fn optical_pdt_sigmas(range_m: f64) -> (f64, f64) {
    let r = if range_m < 0.0 { 0.0 } else { range_m };
    let sigma_pos_m = 0.001 + 0.000_25 * r;
    let sigma_att_rad = (0.04 + 0.000_6 * r) * DEG_TO_RAD;
    (sigma_pos_m, sigma_att_rad)
}

/// Apparent angular radius of Earth `asin(R_E / |r|)` (rad) from ECI position `r_eci`.
pub fn earth_apparent_radius_rad(r_eci: &Vec3) -> f64 {
    let r = vec_norm(r_eci);
    if r <= R_EARTH_WGS84_M {
        core::f64::consts::FRAC_PI_2
    } else {
        libm::asin((R_EARTH_WGS84_M / r).clamp(0.0, 1.0))
    }
}

impl RelNavSensorSuite {
    /// Initializes a deterministic sensor suite with seeded turn-on IMU biases.
    pub fn new(config: SensorSuiteConfig) -> Self {
        let mut rng = seed_stream(config.seed, 0, 0x1001);
        let (g0, g1) = rand_normal_pair(&mut rng);
        let (g2, a0) = rand_normal_pair(&mut rng);
        let (a1, a2) = rand_normal_pair(&mut rng);
        // Initial turn-on gyro bias ~0.01 deg/hr (`ESTIMATE` nav-grade FOG)
        let sigma_g0 = 0.01 * DEG_TO_RAD / 3600.0;
        Self {
            config,
            gyro_bias_rad_s: [g0 * sigma_g0, g1 * sigma_g0, g2 * sigma_g0],
            accel_bias_m_s2: [
                a0 * IMU_ACCEL_BIAS_1SIGMA_M_S2,
                a1 * IMU_ACCEL_BIAS_1SIGMA_M_S2,
                a2 * IMU_ACCEL_BIAS_1SIGMA_M_S2,
            ],
            last_imu_tick: None,
        }
    }

    /// Samples all sensors at `tick` given true orbital/docking state, non-gravitational
    /// specific force in chaser body frame (`thrust / m + drag_b + srp_b`), and unit
    /// Earth-to-Sun vector `sun_dir_eci`.
    pub fn sample(
        &mut self,
        state: &Relative6DofState,
        kin: &Dock2Kinematics,
        specific_force_body_m_s2: &Vec3,
        sun_dir_eci: &Vec3,
        tick: u64,
    ) -> SensorPacket {
        let r_chaser_eci = vec_add(&state.target_position, &state.rel_position);
        let s_hat = vec_normalize(sun_dir_eci);
        let eclipse = evaluate_eclipse(&r_chaser_eci, &s_hat, self.config.eclipse_model);

        // Chaser docking sensor boresight is +x_B (pointing from chaser ring toward IDA-2):
        let dock_boresight_eci = quat_rotate(&state.attitude, &[1.0, 0.0, 0.0]);
        let dock_sun_angle_rad = libm::acos(vec_dot(&dock_boresight_eci, &s_hat).clamp(-1.0, 1.0));

        let lidar = self.sample_lidar(kin, &eclipse, dock_sun_angle_rad, tick);
        let optical_pdt = self.sample_optical_pdt(kin, &eclipse, dock_sun_angle_rad, tick);
        let star_tracker = self.sample_star_tracker(state, &r_chaser_eci, &s_hat, &eclipse, tick);
        let imu = self.sample_imu(state, specific_force_body_m_s2, tick);

        SensorPacket {
            tick,
            eclipse,
            dock_sun_angle_rad,
            lidar,
            optical_pdt,
            star_tracker,
            imu,
        }
    }

    fn sample_lidar(
        &self,
        kin: &Dock2Kinematics,
        eclipse: &EclipseSample,
        dock_sun_angle_rad: f64,
        tick: u64,
    ) -> LidarMeasurement {
        let empty = |status: SensorStatus| LidarMeasurement {
            status,
            range_m: 0.0,
            azimuth_rad: 0.0,
            elevation_rad: 0.0,
            sigma_range_m: 0.0,
            sigma_az_rad: 0.0,
            sigma_el_rad: 0.0,
            saturation_spike_active: false,
        };

        if self.config.faults.lidar_failed {
            return empty(SensorStatus::Failed);
        }
        if !tick.is_multiple_of(DRAGONEYE_CADENCE_TICKS) {
            return empty(SensorStatus::NotUpdated);
        }

        let t_s = (tick as f64) * DT;
        if let Some((t0, t1)) = self.config.faults.lidar_dropout_window_s
            && t_s >= t0
            && t_s < t1
        {
            return empty(SensorStatus::DroppedOut);
        }

        // Vector from chaser active ring to passive IDA-2 ring in chaser body frame:
        let target_in_d = vec_scale(&kin.d_ring_d, -1.0);
        let target_in_b = spacebench_env::math::quat_rotate_inv(&kin.q_body_to_d, &target_in_d);
        let range_true = vec_norm(&target_in_b);
        if range_true > DRAGONEYE_MAX_RANGE_M || target_in_b[0] < 0.0 {
            return empty(SensorStatus::OutOfBounds);
        }

        // Square 128x128 focal-plane FOV check along both azimuth and elevation axes:
        let horiz = libm::hypot(target_in_b[0], target_in_b[1]);
        let az_true = libm::atan2(target_in_b[1], target_in_b[0]);
        let el_true = libm::atan2(target_in_b[2], horiz);
        if az_true.abs() > DRAGONEYE_HALF_FOV_RAD || el_true.abs() > DRAGONEYE_HALF_FOV_RAD {
            return empty(SensorStatus::OutOfBounds);
        }

        // Solar glare / blinding check (only active when Sun is visible: illumination > 0).
        // In Umbra (illumination == 0), active Flash LIDAR remains strictly Nominal.
        let mut status = SensorStatus::Nominal;
        let mut glare_scale = 1.0_f64;
        let mut glare_spike = false;
        if eclipse.illumination > 0.0 {
            if dock_sun_angle_rad < DRAGONEYE_SUN_BLIND_RAD {
                return empty(SensorStatus::SunBlinded);
            }
            if dock_sun_angle_rad < DRAGONEYE_GLARE_ONSET_RAD {
                status = SensorStatus::Degraded;
                let frac = (DRAGONEYE_GLARE_ONSET_RAD - dock_sun_angle_rad)
                    / (DRAGONEYE_GLARE_ONSET_RAD - DRAGONEYE_SUN_BLIND_RAD);
                glare_scale = 1.0 + 2.0 * eclipse.illumination * frac;
                if frac > 0.5 {
                    glare_spike = true;
                }
            }
        }

        let mut rng = seed_stream(self.config.seed, tick, 0x2002);
        if draw_dropout(&mut rng, self.config.faults.lidar_random_dropout_prob) {
            return empty(SensorStatus::DroppedOut);
        }

        let sigma_r = dragoneye_range_sigma_m(range_true) * glare_scale;
        let sigma_az = DRAGONEYE_SIGMA_AZ_RAD * glare_scale;
        let sigma_el = DRAGONEYE_SIGMA_EL_RAD * glare_scale;

        let (nr, naz) = rand_normal_pair(&mut rng);
        let (nel, _) = rand_normal_pair(&mut rng);

        let spike_active = self.config.faults.force_lidar_saturation_spike || glare_spike;
        let spike_m = if spike_active {
            DRAGONEYE_SATURATION_SPIKE_M
        } else {
            0.0
        };

        let mut r_meas = range_true + sigma_r * nr + spike_m;
        if r_meas < 0.0 {
            r_meas = 0.0;
        }
        let mut az_meas = az_true + sigma_az * naz;
        let mut el_meas = el_true + sigma_el * nel;

        if self.config.enable_lidar_quantization {
            let max_half_px = 0.5 * (DRAGONEYE_ARRAY_DIM as f64);
            let az_px = libm::round(az_meas / DRAGONEYE_IFOV_RAD).clamp(-max_half_px, max_half_px);
            let el_px = libm::round(el_meas / DRAGONEYE_IFOV_RAD).clamp(-max_half_px, max_half_px);
            az_meas = az_px * DRAGONEYE_IFOV_RAD;
            el_meas = el_px * DRAGONEYE_IFOV_RAD;
        }

        LidarMeasurement {
            status,
            range_m: r_meas,
            azimuth_rad: az_meas,
            elevation_rad: el_meas,
            sigma_range_m: sigma_r,
            sigma_az_rad: sigma_az,
            sigma_el_rad: sigma_el,
            saturation_spike_active: spike_active,
        }
    }

    fn sample_optical_pdt(
        &self,
        kin: &Dock2Kinematics,
        eclipse: &EclipseSample,
        dock_sun_angle_rad: f64,
        tick: u64,
    ) -> OpticalPdtMeasurement {
        let empty = |status: SensorStatus| OpticalPdtMeasurement {
            status,
            d_ring_d_meas: [0.0; 3],
            q_body_to_d_meas: [1.0, 0.0, 0.0, 0.0],
            sigma_pos_m: 0.0,
            sigma_att_rad: 0.0,
            floodlight_active: false,
        };

        if self.config.faults.optical_failed {
            return empty(SensorStatus::Failed);
        }
        if !tick.is_multiple_of(OPTICAL_PDT_CADENCE_TICKS) {
            return empty(SensorStatus::NotUpdated);
        }

        let target_in_d = vec_scale(&kin.d_ring_d, -1.0);
        let target_in_b = spacebench_env::math::quat_rotate_inv(&kin.q_body_to_d, &target_in_d);
        let range_true = vec_norm(&target_in_b);
        if range_true > OPTICAL_PDT_MAX_RANGE_M || target_in_b[0] < 0.0 {
            return empty(SensorStatus::OutOfBounds);
        }
        let off_axis = if range_true > 0.0 {
            libm::acos((target_in_b[0] / range_true).clamp(-1.0, 1.0))
        } else {
            0.0
        };
        if off_axis > OPTICAL_PDT_HALF_FOV_RAD {
            return empty(SensorStatus::OutOfBounds);
        }

        // Direct coupling to orbital eclipse state and sun-in-FOV blinding geometry:
        let mut status = SensorStatus::Nominal;
        let mut snr_scale = 1.0_f64;
        let mut floodlight_active = false;

        if eclipse.illumination > 0.0 && dock_sun_angle_rad < self.config.optical_sun_keepout_rad {
            return empty(SensorStatus::SunBlinded);
        }

        match eclipse.regime {
            EclipseRegime::Umbra => {
                if range_true > self.config.optical_floodlight_range_m {
                    return empty(SensorStatus::EclipseBlinded);
                }
                status = SensorStatus::Degraded;
                floodlight_active = true;
                snr_scale = 1.3;
            }
            EclipseRegime::Penumbra => {
                status = SensorStatus::Degraded;
                snr_scale = 1.0 / libm::sqrt(f64_max(eclipse.illumination, 0.1));
            }
            EclipseRegime::Sunlit => {}
        }

        let mut rng = seed_stream(self.config.seed, tick, 0x3003);
        if draw_dropout(&mut rng, self.config.faults.optical_random_dropout_prob) {
            return empty(SensorStatus::DroppedOut);
        }

        let (base_pos, base_att) = optical_pdt_sigmas(range_true);
        let sigma_pos = base_pos * snr_scale;
        let sigma_att = base_att * snr_scale;

        let (nx, ny) = rand_normal_pair(&mut rng);
        let (nz, ax) = rand_normal_pair(&mut rng);
        let (ay, az) = rand_normal_pair(&mut rng);

        let d_ring_d_meas = [
            kin.d_ring_d[0] + sigma_pos * nx,
            kin.d_ring_d[1] + sigma_pos * ny,
            kin.d_ring_d[2] + sigma_pos * nz,
        ];
        let dq = quat_exp(&[sigma_att * ax, sigma_att * ay, sigma_att * az]);
        let q_body_to_d_meas = quat_normalize(&quat_mul(&kin.q_body_to_d, &dq));

        OpticalPdtMeasurement {
            status,
            d_ring_d_meas,
            q_body_to_d_meas,
            sigma_pos_m: sigma_pos,
            sigma_att_rad: sigma_att,
            floodlight_active,
        }
    }

    fn sample_star_tracker(
        &self,
        state: &Relative6DofState,
        r_chaser_eci: &Vec3,
        s_hat: &Vec3,
        eclipse: &EclipseSample,
        tick: u64,
    ) -> StarTrackerMeasurement {
        let st_bore_b = vec_normalize(&self.config.star_tracker_boresight_body);
        let st_bore_eci = quat_rotate(&state.attitude, &st_bore_b);
        let sun_angle_rad = libm::acos(vec_dot(&st_bore_eci, s_hat).clamp(-1.0, 1.0));
        let earth_dir_eci = vec_scale(&vec_normalize(r_chaser_eci), -1.0);
        let earth_angle_rad = libm::acos(vec_dot(&st_bore_eci, &earth_dir_eci).clamp(-1.0, 1.0));
        let earth_rho = earth_apparent_radius_rad(r_chaser_eci);

        let empty = |status: SensorStatus| StarTrackerMeasurement {
            status,
            q_body_to_eci_meas: [1.0, 0.0, 0.0, 0.0],
            sun_angle_rad,
            earth_angle_rad,
            earth_apparent_radius_rad: earth_rho,
        };

        if self.config.faults.star_tracker_failed {
            return empty(SensorStatus::Failed);
        }
        if !tick.is_multiple_of(STAR_TRACKER_CADENCE_TICKS) {
            return empty(SensorStatus::NotUpdated);
        }
        if eclipse.illumination > 0.0 && sun_angle_rad < STAR_TRACKER_SUN_KEEPOUT_RAD {
            return empty(SensorStatus::SunBlinded);
        }
        // Reject sightlines intersecting Earth's apparent disk OR within keep-out margin of the limb:
        if earth_angle_rad < earth_rho + STAR_TRACKER_EARTH_LIMB_MARGIN_RAD {
            return empty(SensorStatus::EarthBlinded);
        }

        let mut rng = seed_stream(self.config.seed, tick, 0x4004);
        let (n0, n1) = rand_normal_pair(&mut rng);
        let (n2, _) = rand_normal_pair(&mut rng);

        let ref_v = if st_bore_b[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let e1 = vec_normalize(&spacebench_env::math::vec_cross(&st_bore_b, &ref_v));
        let e2 = spacebench_env::math::vec_cross(&st_bore_b, &e1);
        let err_b = vec_add(
            &vec_add(
                &vec_scale(&e1, STAR_TRACKER_SIGMA_CROSS_RAD * n0),
                &vec_scale(&e2, STAR_TRACKER_SIGMA_CROSS_RAD * n1),
            ),
            &vec_scale(&st_bore_b, STAR_TRACKER_SIGMA_ROLL_RAD * n2),
        );
        let dq = quat_exp(&err_b);
        let q_body_to_eci_meas = quat_normalize(&quat_mul(&state.attitude, &dq));

        StarTrackerMeasurement {
            status: SensorStatus::Nominal,
            q_body_to_eci_meas,
            sun_angle_rad,
            earth_angle_rad,
            earth_apparent_radius_rad: earth_rho,
        }
    }

    fn sample_imu(
        &mut self,
        state: &Relative6DofState,
        specific_force_body_m_s2: &Vec3,
        tick: u64,
    ) -> ImuMeasurement {
        let mut rng = seed_stream(self.config.seed, tick, 0x5005);
        let (bw0, bw1) = rand_normal_pair(&mut rng);
        let (bw2, nw0) = rand_normal_pair(&mut rng);
        let (nw1, nw2) = rand_normal_pair(&mut rng);
        let (na0, na1) = rand_normal_pair(&mut rng);
        let (na2, _) = rand_normal_pair(&mut rng);

        // Advance gyro bias random walk only when tick strictly advances (scaled by elapsed ticks):
        let elapsed_ticks = match self.last_imu_tick {
            None => {
                self.last_imu_tick = Some(tick);
                1_u64
            }
            Some(prev) if tick > prev => {
                self.last_imu_tick = Some(tick);
                tick - prev
            }
            Some(_) => 0_u64,
        };
        if elapsed_ticks > 0 {
            let sqrt_elapsed = libm::sqrt((elapsed_ticks as f64) * DT);
            self.gyro_bias_rad_s[0] += IMU_GYRO_BIAS_RW_RAD_S32 * sqrt_elapsed * bw0;
            self.gyro_bias_rad_s[1] += IMU_GYRO_BIAS_RW_RAD_S32 * sqrt_elapsed * bw1;
            self.gyro_bias_rad_s[2] += IMU_GYRO_BIAS_RW_RAD_S32 * sqrt_elapsed * bw2;
        }

        let sqrt_dt = libm::sqrt(DT);
        let sigma_w = IMU_GYRO_ARW_RAD_SQRT_S / sqrt_dt;
        let sigma_a = IMU_ACCEL_VRW_M_S32 / sqrt_dt;
        let inj = self.config.faults.imu_gyro_bias_injection_rad_s;

        let omega_body_meas = [
            state.angular_velocity[0] + self.gyro_bias_rad_s[0] + inj[0] + sigma_w * nw0,
            state.angular_velocity[1] + self.gyro_bias_rad_s[1] + inj[1] + sigma_w * nw1,
            state.angular_velocity[2] + self.gyro_bias_rad_s[2] + inj[2] + sigma_w * nw2,
        ];
        let specific_force_body_meas = [
            specific_force_body_m_s2[0] + self.accel_bias_m_s2[0] + sigma_a * na0,
            specific_force_body_m_s2[1] + self.accel_bias_m_s2[1] + sigma_a * na1,
            specific_force_body_m_s2[2] + self.accel_bias_m_s2[2] + sigma_a * na2,
        ];

        ImuMeasurement {
            omega_body_meas,
            specific_force_body_meas,
            gyro_bias_rad_s: self.gyro_bias_rad_s,
        }
    }
}

/// Feeds EVERY canonicalized field of a [`SensorPacket`] into an FNV-1a hash
/// for 100% whole-state bit-exact Native <-> `wasm32-unknown-unknown` verification.
pub fn hash_sensor_packet(hash: u64, p: &SensorPacket) -> u64 {
    let mut h = hash_u64(hash, p.tick);
    h = hash_byte(h, p.eclipse.regime as u8);
    h = hash_f64(h, p.eclipse.illumination);
    h = hash_f64(h, p.dock_sun_angle_rad);

    // Complete LidarMeasurement fields
    h = hash_byte(h, p.lidar.status as u8);
    h = hash_f64(h, p.lidar.range_m);
    h = hash_f64(h, p.lidar.azimuth_rad);
    h = hash_f64(h, p.lidar.elevation_rad);
    h = hash_f64(h, p.lidar.sigma_range_m);
    h = hash_f64(h, p.lidar.sigma_az_rad);
    h = hash_f64(h, p.lidar.sigma_el_rad);
    h = hash_byte(h, u8::from(p.lidar.saturation_spike_active));

    // Complete OpticalPdtMeasurement fields
    h = hash_byte(h, p.optical_pdt.status as u8);
    h = hash_vec3(h, &p.optical_pdt.d_ring_d_meas);
    h = hash_quat(h, &p.optical_pdt.q_body_to_d_meas);
    h = hash_f64(h, p.optical_pdt.sigma_pos_m);
    h = hash_f64(h, p.optical_pdt.sigma_att_rad);
    h = hash_byte(h, u8::from(p.optical_pdt.floodlight_active));

    // Complete StarTrackerMeasurement fields
    h = hash_byte(h, p.star_tracker.status as u8);
    h = hash_quat(h, &p.star_tracker.q_body_to_eci_meas);
    h = hash_f64(h, p.star_tracker.sun_angle_rad);
    h = hash_f64(h, p.star_tracker.earth_angle_rad);
    h = hash_f64(h, p.star_tracker.earth_apparent_radius_rad);

    // Complete ImuMeasurement fields
    h = hash_vec3(h, &p.imu.omega_body_meas);
    h = hash_vec3(h, &p.imu.specific_force_body_meas);
    hash_vec3(h, &p.imu.gyro_bias_rad_s)
}

/// Summary statistics emitted by [`run_sensors_eclipse_fixture`] confirming
/// that the parity trajectory actually traverses Sunlit -> Penumbra -> Umbra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SensorFixtureSummary {
    pub state_hash: u64,
    pub sunlit_ticks: u32,
    pub penumbra_ticks: u32,
    pub umbra_ticks: u32,
    pub optical_nominal_count: u32,
    pub optical_degraded_count: u32,
    pub optical_eclipse_blinded_count: u32,
    pub lidar_nominal_in_umbra_count: u32,
    pub star_tracker_nominal_count: u32,
}

/// Runs the deterministic Phase 3 eclipse-crossing fixture over `ticks` at
/// `DT = 0.005 s`, traversing **Sunlit -> Penumbra -> Umbra** with an off-Sun
/// docking boresight (`> 30 deg` from Sun) so optical PDT transitions cleanly
/// `Nominal -> Degraded -> EclipseBlinded` (or floodlight-assisted when `seed == 999`
/// starts at `20 m < 30 m` floodlight range) while Flash LIDAR stays `Nominal`.
pub fn run_sensors_eclipse_fixture(seed: u64, ticks: u32) -> SensorFixtureSummary {
    use crate::scenario2::{
        ESTIMATE_CHASER_RING_BODY_M, ESTIMATE_TARGET_RING_IN_D_M, compute_dock2_kinematics,
        generate_as_flown_scenario,
    };
    use spacebench_core::Wrench;
    use spacebench_env::attitude_env::evaluate_iss_tea_attitude_with_accel;
    use spacebench_env::constants::MU_EARTH_M3_S2;
    use spacebench_env::gravity::total_gravity_accel;
    use spacebench_env::math::{vec_cross, vec_sub};
    use spacebench_env::propagator::rk4_step_relative_6dof;

    // Seed 999 exercises close-range (20 m) floodlight-assisted umbra tracking;
    // all other seeds exercise 60 m optical eclipse blinding beyond floodlight range.
    let init_range_m = if seed == 999 { 20.0 } else { 60.0 };
    let mut sc = generate_as_flown_scenario(seed, init_range_m);

    // Circular 415 km orbital sunrise transit exiting Earth's conical shadow
    // (Umbra -> Penumbra -> Sunlit) over 3,000 ticks (15 s):
    // At orbital sunrise on the -x nightside, +T points in +x/+y, so the chaser's
    // docking boresight (-T) points ~160 deg away from the Sun (zero sun glare),
    // while +z_B = +R points zenith (180 deg from Earth nadir, ~110 deg from Sun).
    let r_orb = R_EARTH_WGS84_M + 415_000.0;
    let v_orb = libm::sqrt(MU_EARTH_M3_S2 / r_orb);
    let sun_dir = [1.0, 0.0, 0.0];
    sc.env_model.sun_dir_eci = sun_dir;

    let y0 = R_EARTH_WGS84_M - 18_000.0;
    let x0 = -libm::sqrt(r_orb * r_orb - y0 * y0);
    // Exact circular tangent with r . v = 0 carrying spacecraft from Umbra (+y) into Sunlit:
    let target_pos = [x0, y0, 0.0];
    let target_vel = [(y0 / r_orb) * v_orb, (-x0 / r_orb) * v_orb, 0.0];

    let a_t0 = total_gravity_accel(&target_pos, &sc.env_model.gravity);
    let iss0 =
        evaluate_iss_tea_attitude_with_accel(&target_pos, &target_vel, &a_t0, 0.0, &sc.iss_tea);
    let com = sc.mass_state.com_body_m();
    let r_ring_b = vec_sub(&ESTIMATE_CHASER_RING_BODY_M, &com);
    let d_ring_d = [-init_range_m, 0.3, -0.2];
    let p_com_d = vec_sub(&vec_add(&ESTIMATE_TARGET_RING_IN_D_M, &d_ring_d), &r_ring_b);
    let rel_position = quat_rotate(&iss0.q_d_to_eci, &p_com_d);

    let v_passive_d = vec_cross(&iss0.omega_d_in_d, &ESTIMATE_TARGET_RING_IN_D_M);
    let v_active_d = vec_add(
        &vec_add(&[0.10, 0.0, 0.0], &vec_cross(&iss0.omega_d_in_d, &d_ring_d)),
        &v_passive_d,
    );
    let v_active_i = quat_rotate(&iss0.q_d_to_eci, &v_active_d);
    let v_rot_i = quat_rotate(&iss0.q_d_to_eci, &vec_cross(&iss0.omega_d_in_d, &r_ring_b));
    let rel_velocity = vec_sub(&v_active_i, &v_rot_i);

    let mut state = Relative6DofState {
        tick: 0,
        target_position: target_pos,
        target_velocity: target_vel,
        rel_position,
        rel_velocity,
        attitude: iss0.q_d_to_eci,
        angular_velocity: iss0.omega_d_in_d,
    };

    let mut cfg = SensorSuiteConfig::flight_realistic(seed);
    cfg.faults.lidar_random_dropout_prob = 0.05;
    let mut suite = RelNavSensorSuite::new(cfg);

    let mass_kg = sc.mass_state.total_mass_kg();
    let inertia = sc.mass_state.inertia_about_com_kg_m2();
    let zero_wrench = Wrench {
        force: [0.0; 3],
        torque: [0.0; 3],
    };

    let mut summary = SensorFixtureSummary {
        state_hash: FNV_OFFSET,
        sunlit_ticks: 0,
        penumbra_ticks: 0,
        umbra_ticks: 0,
        optical_nominal_count: 0,
        optical_degraded_count: 0,
        optical_eclipse_blinded_count: 0,
        lidar_nominal_in_umbra_count: 0,
        star_tracker_nominal_count: 0,
    };

    for tick in 0..u64::from(ticks) {
        let t_s = (tick as f64) * DT;
        let a_t = total_gravity_accel(&state.target_position, &sc.env_model.gravity);
        let kin = compute_dock2_kinematics(&state, t_s, &sc.iss_tea, &com, &a_t);
        let pkt = suite.sample(&state, &kin, &[0.0, 0.0, 0.0], &sun_dir, tick);
        summary.state_hash = hash_sensor_packet(summary.state_hash, &pkt);

        match pkt.eclipse.regime {
            EclipseRegime::Sunlit => summary.sunlit_ticks += 1,
            EclipseRegime::Penumbra => summary.penumbra_ticks += 1,
            EclipseRegime::Umbra => {
                summary.umbra_ticks += 1;
                if pkt.lidar.status == SensorStatus::Nominal {
                    summary.lidar_nominal_in_umbra_count += 1;
                }
            }
        }
        match pkt.optical_pdt.status {
            SensorStatus::Nominal => summary.optical_nominal_count += 1,
            SensorStatus::Degraded => summary.optical_degraded_count += 1,
            SensorStatus::EclipseBlinded => summary.optical_eclipse_blinded_count += 1,
            _ => {}
        }
        if pkt.star_tracker.status == SensorStatus::Nominal {
            summary.star_tracker_nominal_count += 1;
        }

        state = rk4_step_relative_6dof(&state, mass_kg, &inertia, &zero_wrench, &sc.env_model, DT);
    }
    summary
}

/// Deterministic seeded Phase 3 sensor-suite parity driver returning the chained
/// whole-state FNV-1a hash of every emitted [`SensorPacket`].
pub fn scripted_sensors_run(seed: u64, ticks: u32) -> u64 {
    run_sensors_eclipse_fixture(seed, ticks).state_hash
}
