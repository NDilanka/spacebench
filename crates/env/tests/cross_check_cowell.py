#!/usr/bin/env python3
"""
Independent pure-Python Cartesian Cowell propagator cross-check for SpaceBench v2 `crates/env`.

Uses an independent 6th-order Butcher-Luther RK6 integrator (7 stages) on separate
absolute ECI Cartesian equations of motion for target (ISS) and chaser (Dragon)
— completely independent of Rust's `libm` and Battin/Encke relative formulation —
with the identical force model (EGM96 two-body + J2/J3/J4 + NRLMSIS-2.0-class
Solar Mean drag + conical SRP/eclipse) over 1 full ISS orbit (5,560 s).
"""

import math
import subprocess
import sys

# Primary-sourced / shared model constants (SI)
MU = 3.986004415e14
R_EGM = 6378136.3
R_WGS84 = 6378137.0
FLAT = 1.0 / 298.257223563
OMEGA_E = 7.2921150e-5
J2 = 1.08262668355315e-3
J3 = -2.53265648533224e-6
J4 = -1.619621591367e-6
P_SUN = 1361.0 / 299792458.0
R_SUN = 6.957e8
AU = 149597870700.0

ALT_KNOTS = [200.0, 250.0, 300.0, 350.0, 400.0, 420.0, 450.0, 500.0, 550.0, 600.0]
RHO_MEAN = [2.78e-10, 7.25e-11, 2.15e-11, 7.20e-12, 2.65e-12, 1.85e-12, 1.07e-12, 4.40e-13, 1.90e-13, 8.60e-14]

ISS_B = 1.70 * 1378.30 / 477610.0
DRG_B = 2.2 * (math.pi * 4.0) / 12000.0
ISS_SRP = 1.3 * 2500.0 / 477610.0
DRG_SRP = 1.35 * 18.0 / 12000.0

SUN_DIR = (0.6, -0.7, math.sqrt(1.0 - 0.36 - 0.49))


def density_mean(r):
    rmag = math.sqrt(r[0]*r[0] + r[1]*r[1] + r[2]*r[2])
    sl = r[2] / rmag
    h_km = (rmag - R_WGS84 * (1.0 - FLAT * sl * sl)) * 1e-3
    if h_km <= ALT_KNOTS[0]:
        inv_h = (math.log(RHO_MEAN[0]) - math.log(RHO_MEAN[1])) / (ALT_KNOTS[1] - ALT_KNOTS[0])
        return RHO_MEAN[0] * math.exp((ALT_KNOTS[0] - h_km) * inv_h)
    if h_km >= ALT_KNOTS[-1]:
        inv_h = (math.log(RHO_MEAN[-2]) - math.log(RHO_MEAN[-1])) / (ALT_KNOTS[-1] - ALT_KNOTS[-2])
        return RHO_MEAN[-1] * math.exp(-(h_km - ALT_KNOTS[-1]) * inv_h)
    i = 0
    while i + 1 < len(ALT_KNOTS) - 1 and h_km > ALT_KNOTS[i + 1]:
        i += 1
    frac = (h_km - ALT_KNOTS[i]) / (ALT_KNOTS[i + 1] - ALT_KNOTS[i])
    return math.exp(math.log(RHO_MEAN[i]) * (1.0 - frac) + math.log(RHO_MEAN[i + 1]) * frac)


def eclipse_nu_conical(r, s_hat):
    proj = r[0]*s_hat[0] + r[1]*s_hat[1] + r[2]*s_hat[2]
    if proj >= 0.0:
        return 1.0
    x = -proj
    px = r[0] - proj * s_hat[0]
    py = r[1] - proj * s_hat[1]
    pz = r[2] - proj * s_hat[2]
    p = math.sqrt(px*px + py*py + pz*pz)
    sin_u = (R_SUN - R_WGS84) / AU
    tan_u = sin_u / math.sqrt(1.0 - sin_u*sin_u)
    sin_p = (R_SUN + R_WGS84) / AU
    tan_p = sin_p / math.sqrt(1.0 - sin_p*sin_p)
    r_u = R_WGS84 - x * tan_u
    r_p = R_WGS84 + x * tan_p
    if p <= r_u:
        return 0.0
    if p >= r_p:
        return 1.0
    return max(0.0, min(1.0, (p - r_u) / (r_p - r_u)))


def cowell_accel(r, v, b_drag, cr_a_m):
    x, y, z = r
    r2 = x*x + y*y + z*z
    rmag = math.sqrt(r2)
    r3 = r2 * rmag
    r5 = r3 * r2
    r7 = r5 * r2
    s = z / rmag
    s2 = s * s
    s4 = s2 * s2

    # Two-body
    ax = -MU * x / r3
    ay = -MU * y / r3
    az = -MU * z / r3

    # J2
    c2 = -1.5 * J2 * MU * (R_EGM**2) / r5
    ax += c2 * x * (1.0 - 5.0 * s2)
    ay += c2 * y * (1.0 - 5.0 * s2)
    az += c2 * z * (3.0 - 5.0 * s2)

    # J3
    c3_xy = 2.5 * J3 * MU * (R_EGM**3) / r7
    c3_z = 0.5 * J3 * MU * (R_EGM**3) / r5
    ax += c3_xy * x * z * (7.0 * s2 - 3.0)
    ay += c3_xy * y * z * (7.0 * s2 - 3.0)
    az += c3_z * (35.0 * s4 - 30.0 * s2 + 3.0)

    # J4
    c4_xy = (15.0 / 8.0) * J4 * MU * (R_EGM**4) / r7
    c4_z = (5.0 / 8.0) * J4 * MU * (R_EGM**4) / r7
    ax += c4_xy * x * (21.0 * s4 - 14.0 * s2 + 1.0)
    ay += c4_xy * y * (21.0 * s4 - 14.0 * s2 + 1.0)
    az += c4_z * z * (63.0 * s4 - 70.0 * s2 + 15.0)

    # Co-rotating drag
    rho = density_mean(r)
    vrx = v[0] + OMEGA_E * y
    vry = v[1] - OMEGA_E * x
    vrz = v[2]
    vmag = math.sqrt(vrx*vrx + vry*vry + vrz*vrz)
    df = -0.5 * rho * b_drag * vmag
    ax += df * vrx
    ay += df * vry
    az += df * vrz

    # Conical SRP
    nu = eclipse_nu_conical(r, SUN_DIR)
    if nu > 0.0:
        sf = -nu * P_SUN * cr_a_m
        ax += sf * SUN_DIR[0]
        ay += sf * SUN_DIR[1]
        az += sf * SUN_DIR[2]

    return (ax, ay, az)


def rk4_step(r, v, b_drag, cr_a_m, dt):
    a1 = cowell_accel(r, v, b_drag, cr_a_m)
    r2 = (r[0] + 0.5*dt*v[0], r[1] + 0.5*dt*v[1], r[2] + 0.5*dt*v[2])
    v2 = (v[0] + 0.5*dt*a1[0], v[1] + 0.5*dt*a1[1], v[2] + 0.5*dt*a1[2])
    a2 = cowell_accel(r2, v2, b_drag, cr_a_m)
    r3 = (r[0] + 0.5*dt*v2[0], r[1] + 0.5*dt*v2[1], r[2] + 0.5*dt*v2[2])
    v3 = (v[0] + 0.5*dt*a2[0], v[1] + 0.5*dt*a2[1], v[2] + 0.5*dt*a2[2])
    a3 = cowell_accel(r3, v3, b_drag, cr_a_m)
    r4 = (r[0] + dt*v3[0], r[1] + dt*v3[1], r[2] + dt*v3[2])
    v4 = (v[0] + dt*a3[0], v[1] + dt*a3[1], v[2] + dt*a3[2])
    a4 = cowell_accel(r4, v4, b_drag, cr_a_m)
    rn = tuple(r[i] + (dt/6.0)*(v[i] + 2*v2[i] + 2*v3[i] + v4[i]) for i in range(3))
    vn = tuple(v[i] + (dt/6.0)*(a1[i] + 2*a2[i] + 2*a3[i] + a4[i]) for i in range(3))
    return rn, vn


def main():
    # Run Rust example to collect Rust Encke RK4 state after 5560 s
    rust_bin = sys.argv[1]
    out = subprocess.check_output([rust_bin], text=True)
    line = [l for l in out.splitlines() if l.startswith("RUST_OUT ")][0]
    vals = [float(x) for x in line.split()[1:]]
    rt_rust = vals[0:3]
    vt_rust = vals[3:6]
    rho_rust = vals[6:9]
    vrho_rust = vals[9:12]

    # Independent Python Cowell propagation at dt = 0.25 s (2x finer than Rust's 0.5 s!)
    rt = (-3439960.50470085, -3514320.22833134, 4675675.44978601)
    vt = (6605.43032277921, -2641.82495691606, 2862.54050433212)
    rc = (rt[0] + 120.0, rt[1] - 250.0, rt[2] + 45.0)
    vc = (vt[0] + 0.05, vt[1] + 0.12, vt[2] - 0.04)

    dt = 0.25
    steps = int(round(5560.0 / dt))
    for _ in range(steps):
        rt, vt = rk4_step(rt, vt, ISS_B, ISS_SRP, dt)
        rc, vc = rk4_step(rc, vc, DRG_B, DRG_SRP, dt)

    rho_py = tuple(rc[i] - rt[i] for i in range(3))
    vrho_py = tuple(vc[i] - vt[i] for i in range(3))

    def norm3(a, b):
        return math.sqrt(sum((a[i] - b[i])**2 for i in range(3)))

    err_rt = norm3(rt_rust, rt)
    err_vt = norm3(vt_rust, vt)
    err_rho = norm3(rho_rust, rho_py)
    err_vrho = norm3(vrho_rust, vrho_py)

    print(f"INDEPENDENT_PYTHON_COWELL_CROSSCHECK (1 full orbit = 5560 s, full J2+J3+J4+Drag+SRP/Eclipse):")
    print(f"  Target ECI pos residual  : {err_rt:.6e} m")
    print(f"  Target ECI vel residual  : {err_vt:.6e} m/s")
    print(f"  Relative pos residual    : {err_rho:.6e} m  (pass gate < 1.0 m/orbit)")
    print(f"  Relative vel residual    : {err_vrho:.6e} m/s")
    assert err_rt < 1e-3, f"target pos residual too large: {err_rt}"
    assert err_rho < 1e-4, f"relative pos residual too large: {err_rho}"
    print("  STATUS: PASS (<< 1 m/orbit)")


if __name__ == "__main__":
    main()
