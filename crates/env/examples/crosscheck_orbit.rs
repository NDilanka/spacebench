//! Prints exact 1-orbit (5560 s) target inertial and Encke relative states
//! for independent Python Cartesian Cowell cross-check (`tests/cross_check_cowell.py`).

use spacebench_core::Wrench;
use spacebench_env::atmosphere::SolarActivity;
use spacebench_env::constants::{ESTIMATE_DRAGON_INERTIA_KG_M2, ESTIMATE_DRAGON_MASS_KG};
use spacebench_env::oem::parse_oem_line;
use spacebench_env::propagator::{
    Relative6DofState, RelativeEnvModel, rk4_step_relative_6dof,
};

const OEM_FIRST_LINE: &str =
    "2026-12-04T12:00:00.000 -3439.960504700850 -3514.320228331340 4675.675449786010 6.60543032277921 -2.64182495691606 2.86254050433212";

fn main() {
    // reason: hardcoded valid NASA ISS OEM line
    let oem0 = parse_oem_line(OEM_FIRST_LINE).expect("valid OEM");
    let init = Relative6DofState {
        tick: 0,
        target_position: oem0.position_m,
        target_velocity: oem0.velocity_m_s,
        rel_position: [120.0, -250.0, 45.0],
        rel_velocity: [0.05, 0.12, -0.04],
        attitude: [1.0, 0.0, 0.0, 0.0],
        angular_velocity: [0.0; 3],
    };
    let sun_dir = [0.6, -0.7, 0.387_298_334_620_741_7];
    let mut model = RelativeEnvModel::full_nominal(SolarActivity::Mean, sun_dir);
    model.enable_gravity_gradient = false; // Pure translational cross-check

    let zero_w = Wrench {
        force: [0.0; 3],
        torque: [0.0; 3],
    };
    let dt = 0.5_f64;
    let steps = 11_120_u64; // 5560 s ~ 1 full ISS orbit
    let mut st = init;
    for _ in 0..steps {
        st = rk4_step_relative_6dof(
            &st,
            ESTIMATE_DRAGON_MASS_KG,
            &ESTIMATE_DRAGON_INERTIA_KG_M2,
            &zero_w,
            &model,
            dt,
        );
    }
    println!(
        "RUST_OUT {:.17e} {:.17e} {:.17e} {:.17e} {:.17e} {:.17e} {:.17e} {:.17e} {:.17e} {:.17e} {:.17e} {:.17e}",
        st.target_position[0],
        st.target_position[1],
        st.target_position[2],
        st.target_velocity[0],
        st.target_velocity[1],
        st.target_velocity[2],
        st.rel_position[0],
        st.rel_position[1],
        st.rel_position[2],
        st.rel_velocity[0],
        st.rel_velocity[1],
        st.rel_velocity[2],
    );
}
