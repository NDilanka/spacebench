//! Experiment E2.0: Quantitative Fidelity Error Budget for SpaceBench v2.
//!
//! Quantifies exact 10-minute (600 s) and 30-minute (1,800 s) free-drift
//! relative position & velocity impacts from 250 m, 30 m, and 10 m V-bar
//! approach positions for every physical perturbation independently.

use spacebench_core::{Vec3, Wrench};
use spacebench_env::atmosphere::SolarActivity;
use spacebench_env::attitude_env::{gravity_gradient_torque_body, lvlh_from_eci};
use spacebench_env::constants::{
    DRACO_THRUST_VAC_N, ESTIMATE_DRAGON_INERTIA_KG_M2, ESTIMATE_DRAGON_MASS_KG,
    ESTIMATE_DRACO_ISP_S, ESTIMATE_DRACO_MIB_N_S, ESTIMATE_DRACO_MIN_ON_TIME_S,
    ESTIMATE_ISS_INERTIA_KG_M2, G0_M_S2, MU_EARTH_M3_S2,
};
use spacebench_env::gravity::GravityConfig;
use spacebench_env::math::{
    quat_conj, quat_from_axis_angle, quat_mul, quat_normalize, vec_add, vec_cross, vec_norm,
    vec_scale, vec_sub,
};
use spacebench_env::oem::parse_oem_line;
use spacebench_env::propagator::{
    Relative6DofState, RelativeEnvModel, RelativeGravityMode, rk4_step_relative_6dof,
};
use spacebench_env::srp_eclipse::EclipseModel;

const OEM_FIRST_LINE: &str =
    "2026-12-04T12:00:00.000 -3439.960504700850 -3514.320228331340 4675.675449786010 6.60543032277921 -2.64182495691606 2.86254050433212";

fn make_vbar_state(r_t: Vec3, v_t: Vec3, range_m: f64, pitch_err_deg: f64) -> Relative6DofState {
    let lvlh = lvlh_from_eci(&r_t, &v_t);
    let rho = vec_scale(&lvlh.e_t, -range_m);
    let v_rho = vec_cross(&lvlh.omega_lvlh_eci, &rho);
    let q_d0_to_lvlh = [0.5, 0.5, 0.5, 0.5];
    let q_pitch = quat_from_axis_angle(&[0.0, 1.0, 0.0], pitch_err_deg * core::f64::consts::PI / 180.0);
    let q_b_to_eci = quat_normalize(&quat_mul(
        &quat_mul(&lvlh.q_lvlh_to_eci, &q_d0_to_lvlh),
        &q_pitch,
    ));
    let omega_b = [0.0, vec_norm(&lvlh.omega_lvlh_eci), 0.0];
    Relative6DofState {
        tick: 0,
        target_position: r_t,
        target_velocity: v_t,
        rel_position: rho,
        rel_velocity: v_rho,
        attitude: q_b_to_eci,
        angular_velocity: omega_b,
    }
}

fn propagate(
    init: &Relative6DofState,
    model: &RelativeEnvModel,
    duration_s: f64,
    dt: f64,
) -> Relative6DofState {
    let steps = libm::round(duration_s / dt) as u64;
    let zero_w = Wrench {
        force: [0.0; 3],
        torque: [0.0; 3],
    };
    let mut s = *init;
    for _ in 0..steps {
        s = rk4_step_relative_6dof(
            &s,
            ESTIMATE_DRAGON_MASS_KG,
            &ESTIMATE_DRAGON_INERTIA_KG_M2,
            &zero_w,
            model,
            dt,
        );
    }
    s
}

fn diff_rel(a: &Relative6DofState, b: &Relative6DofState) -> (f64, f64) {
    let dp = vec_norm(&vec_sub(&a.rel_position, &b.rel_position));
    let dv = vec_norm(&vec_sub(&a.rel_velocity, &b.rel_velocity));
    (dp, dv)
}

fn quat_angle_deg(a: &[f64; 4], b: &[f64; 4]) -> f64 {
    let q_err = quat_mul(&quat_conj(a), b);
    let w = q_err[0].abs().clamp(0.0, 1.0);
    2.0 * libm::acos(w) * (180.0 / core::f64::consts::PI)
}

fn main() {
    // reason: hardcoded first line of live NASA ISS OEM 2026-12-04T12:00:00Z is syntactically valid
    let oem0 = parse_oem_line(OEM_FIRST_LINE).expect("valid OEM line");
    let r_t0 = oem0.position_m;
    let v_t0 = oem0.velocity_m_s;
    let dt = 0.5_f64;
    let sun_dir = [0.0, -0.6, 0.8];

    println!("=== SpaceBench v2 Experiment E2.0: Quantitative Fidelity Error Budget ===");
    println!(
        "Target initial state: NASA ISS OEM 2026-12-04T12:00:00Z |r|={:.3} km, |v|={:.6} km/s",
        vec_norm(&r_t0) * 1e-3,
        vec_norm(&v_t0) * 1e-3
    );

    // Step-size discretization check (dt = 0.5 s vs dt = 0.25 s at 250 m, 30 min full model)
    let init250 = make_vbar_state(r_t0, v_t0, 250.0, 0.0);
    let full_m = RelativeEnvModel::full_nominal(SolarActivity::Mean, sun_dir);
    let s_half = propagate(&init250, &full_m, 1800.0, 0.5);
    let s_qtr = propagate(&init250, &full_m, 1800.0, 0.25);
    let (disc_p, disc_v) = diff_rel(&s_half, &s_qtr);
    println!(
        "Discretization sanity (full model 250 m, 30 min, dt=0.5 vs 0.25 s): dPos={disc_p:.3e} m, dVel={disc_v:.3e} m/s\n"
    );

    for &range_m in &[250.0_f64, 30.0, 10.0] {
        println!("--- Range = {range_m:.0} m (V-bar -T) ---");
        let init = make_vbar_state(r_t0, v_t0, range_m, 0.0);

        let base_2b = RelativeEnvModel::two_body_only();
        let mut cw_model = RelativeEnvModel::two_body_only();
        cw_model.rel_gravity_mode = RelativeGravityMode::LinearizedCw;
        let mut j2_model = RelativeEnvModel::two_body_only();
        j2_model.gravity = GravityConfig::J2_ONLY;
        let mut j23_model = j2_model;
        j23_model.gravity.enable_j3 = true;
        let mut j234_model = j23_model;
        j234_model.gravity.enable_j4 = true;
        let mut drag_low = RelativeEnvModel::two_body_only();
        drag_low.enable_drag = true;
        drag_low.solar_activity = SolarActivity::Low;
        let mut drag_mean = drag_low;
        drag_mean.solar_activity = SolarActivity::Mean;
        let mut drag_high = drag_low;
        drag_high.solar_activity = SolarActivity::High;
        let mut srp_model = RelativeEnvModel::two_body_only();
        srp_model.enable_srp = true;
        srp_model.sun_dir_eci = sun_dir;
        srp_model.eclipse_model = EclipseModel::Conical;

        let dv_mib = ESTIMATE_DRACO_MIB_N_S / ESTIMATE_DRAGON_MASS_KG;
        let lvlh0 = lvlh_from_eci(&r_t0, &v_t0);
        let mut init_mib = init;
        init_mib.rel_velocity = vec_add(&init.rel_velocity, &vec_scale(&lvlh0.e_t, dv_mib));

        for &dur_s in &[600.0_f64, 1800.0] {
            let s_2b = propagate(&init, &base_2b, dur_s, dt);
            let s_mib = propagate(&init_mib, &base_2b, dur_s, dt);
            let s_cw = propagate(&init, &cw_model, dur_s, dt);
            let s_j2 = propagate(&init, &j2_model, dur_s, dt);
            let s_j23 = propagate(&init, &j23_model, dur_s, dt);
            let s_j234 = propagate(&init, &j234_model, dur_s, dt);
            let s_dlow = propagate(&init, &drag_low, dur_s, dt);
            let s_dmean = propagate(&init, &drag_mean, dur_s, dt);
            let s_dhigh = propagate(&init, &drag_high, dur_s, dt);
            let s_srp = propagate(&init, &srp_model, dur_s, dt);

            let (p_mib, v_mib) = diff_rel(&s_mib, &s_2b);
            let (p_nl, v_nl) = diff_rel(&s_2b, &s_cw);
            let (p_j2, v_j2) = diff_rel(&s_j2, &s_2b);
            let (p_j3, v_j3) = diff_rel(&s_j23, &s_j2);
            let (p_j4, v_j4) = diff_rel(&s_j234, &s_j23);
            let (p_dl, v_dl) = diff_rel(&s_dlow, &s_2b);
            let (p_dm, v_dm) = diff_rel(&s_dmean, &s_2b);
            let (p_dh, v_dh) = diff_rel(&s_dhigh, &s_2b);
            let (p_srp, v_srp) = diff_rel(&s_srp, &s_2b);

            println!("  Duration = {:.0} min ({dur_s:.0} s):", dur_s / 60.0);
            println!("    1. 1x Draco MIB (14 N s)       : dPos = {p_mib:10.6} m | dVel = {v_mib:10.6} m/s");
            println!("    2. Nonlinear 2-body minus CW   : dPos = {p_nl:10.6} m | dVel = {v_nl:10.6} m/s");
            println!("    3. Differential J2             : dPos = {p_j2:10.6} m | dVel = {v_j2:10.6} m/s");
            println!("    4. Differential J3 (margin)    : dPos = {p_j3:10.6} m | dVel = {v_j3:10.6} m/s");
            println!("    5. Differential J4 (margin)    : dPos = {p_j4:10.6} m | dVel = {v_j4:10.6} m/s");
            println!("    6a. Diff Drag (Solar Min)      : dPos = {p_dl:10.6} m | dVel = {v_dl:10.6} m/s");
            println!("    6b. Diff Drag (Solar Mean)     : dPos = {p_dm:10.6} m | dVel = {v_dm:10.6} m/s");
            println!("    6c. Diff Drag (Solar Max)      : dPos = {p_dh:10.6} m | dVel = {v_dh:10.6} m/s");
            println!("    7. Differential SRP (sunlit)   : dPos = {p_srp:10.6} m | dVel = {v_srp:10.6} m/s");
        }
        println!();
    }

    // 8. Nonlinear integrated Gravity-Gradient attitude drift on Dragon-class chaser
    println!("--- 8. Gravity-Gradient Torque (Exact Integrated Nonlinear 6-DOF Attitude Drift) ---");
    let no_gg = RelativeEnvModel::two_body_only();
    let mut with_gg = RelativeEnvModel::two_body_only();
    with_gg.enable_gravity_gradient = true;
    for &pitch_deg in &[0.0_f64, 5.0, 45.0] {
        let init_att = make_vbar_state(r_t0, v_t0, 250.0, pitch_deg);
        let tau0 = gravity_gradient_torque_body(
            &vec_add(&init_att.target_position, &init_att.rel_position),
            &init_att.attitude,
            &ESTIMATE_DRAGON_INERTIA_KG_M2,
            MU_EARTH_M3_S2,
        );
        let s10_no = propagate(&init_att, &no_gg, 600.0, dt);
        let s10_gg = propagate(&init_att, &with_gg, 600.0, dt);
        let s30_no = propagate(&init_att, &no_gg, 1800.0, dt);
        let s30_gg = propagate(&init_att, &with_gg, 1800.0, dt);
        let ang10 = quat_angle_deg(&s10_no.attitude, &s10_gg.attitude);
        let ang30 = quat_angle_deg(&s30_no.attitude, &s30_gg.attitude);
        let rate10 = vec_norm(&vec_sub(&s10_gg.angular_velocity, &s10_no.angular_velocity))
            * (180.0 / core::f64::consts::PI);
        let rate30 = vec_norm(&vec_sub(&s30_gg.angular_velocity, &s30_no.angular_velocity))
            * (180.0 / core::f64::consts::PI);
        println!(
            "  Dragon pitch={pitch_deg:4.1} deg: |tau_0|={:.6} N m | 10 min dTheta={ang10:7.4} deg (dW={rate10:.5} deg/s) | 30 min dTheta={ang30:7.4} deg (dW={rate30:.5} deg/s)",
            vec_norm(&tau0)
        );
    }
    let lvlh0 = lvlh_from_eci(&r_t0, &v_t0);
    let q_iss_45 = quat_normalize(&quat_mul(
        &lvlh0.q_lvlh_to_eci,
        &quat_from_axis_angle(&[0.0, 1.0, 0.0], 45.0 * core::f64::consts::PI / 180.0),
    ));
    let tau_iss_45 = gravity_gradient_torque_body(
        &r_t0,
        &q_iss_45,
        &ESTIMATE_ISS_INERTIA_KG_M2,
        MU_EARTH_M3_S2,
    );
    let q_iss_tea = quat_normalize(&quat_mul(
        &lvlh0.q_lvlh_to_eci,
        &quat_from_axis_angle(&[0.0, 1.0, 0.0], 2.0 * core::f64::consts::PI / 180.0),
    ));
    let tau_iss_tea = gravity_gradient_torque_body(
        &r_t0,
        &q_iss_tea,
        &ESTIMATE_ISS_INERTIA_KG_M2,
        MU_EARTH_M3_S2,
    );
    println!(
        "  ISS-class GG torque: at 2 deg pitch = {:.3} N m | at 45 deg pitch = {:.3} N m (CMG-held at TEA)",
        vec_norm(&tau_iss_tea),
        vec_norm(&tau_iss_45)
    );
    println!();

    // 9. Propellant mass depletion (Isp = 300 s)
    println!("--- 9. Propellant Mass Depletion (Isp = {ESTIMATE_DRACO_ISP_S:.0} s) ---");
    let v_e = ESTIMATE_DRACO_ISP_S * G0_M_S2;
    let mdot_1jet = DRACO_THRUST_VAC_N / v_e;
    for &(label, impulse_n_s) in &[
        ("1x MIB pulse (0.035 s)", ESTIMATE_DRACO_MIB_N_S),
        ("Typical V-bar final approach (~71 kN s)", 71_000.0_f64),
        ("Full rendezvous + docking (~200 kN s)", 200_000.0_f64),
    ] {
        let dm_kg = impulse_n_s / v_e;
        let frac_pct = 100.0 * dm_kg / ESTIMATE_DRAGON_MASS_KG;
        let dv_const_m = impulse_n_s / ESTIMATE_DRAGON_MASS_KG;
        let dv_tsiolkovsky =
            v_e * libm::log(ESTIMATE_DRAGON_MASS_KG / (ESTIMATE_DRAGON_MASS_KG - dm_kg));
        let dv_err = dv_tsiolkovsky - dv_const_m;
        println!(
            "  {label:<40}: dm = {dm_kg:7.4} kg ({frac_pct:6.4}%) | dV_err = {dv_err:.6} m/s | 10m drift = {:.4} m",
            dv_err * 600.0
        );
    }
    println!(
        "  Single Draco mass flow rate: {:.6} kg/s ({:.6} kg per {:.3} s MIB pulse)",
        mdot_1jet,
        mdot_1jet * ESTIMATE_DRACO_MIN_ON_TIME_S,
        ESTIMATE_DRACO_MIN_ON_TIME_S
    );
}
