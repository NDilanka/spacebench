//! Deterministic `#![no_std]` linear algebra, quaternion math, and canonical
//! FNV-1a bit-hashing helpers backed strictly by pinned `libm`.

use spacebench_core::{FNV_PRIME, Mat3, Quat, Vec3, fnv1a64};

/// Vector addition `a + b`.
#[inline]
pub fn vec_add(a: &Vec3, b: &Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// Vector subtraction `a - b`.
#[inline]
pub fn vec_sub(a: &Vec3, b: &Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Scalar multiplication `s * v`.
#[inline]
pub fn vec_scale(v: &Vec3, s: f64) -> Vec3 {
    [v[0] * s, v[1] * s, v[2] * s]
}

/// Dot product `a . b`.
#[inline]
pub fn vec_dot(a: &Vec3, b: &Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Cross product `a x b`.
#[inline]
pub fn vec_cross(a: &Vec3, b: &Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Squared Euclidean norm `|v|^2`.
#[inline]
pub fn vec_norm_sq(v: &Vec3) -> f64 {
    vec_dot(v, v)
}

/// Euclidean norm `|v|` using `libm::sqrt`.
#[inline]
pub fn vec_norm(v: &Vec3) -> f64 {
    libm::sqrt(vec_norm_sq(v))
}

/// Unit vector in direction of `v`, or `[0.0; 3]` if norm is zero/non-finite.
#[inline]
pub fn vec_normalize(v: &Vec3) -> Vec3 {
    let n = vec_norm(v);
    if n == 0.0 || !n.is_finite() {
        return [0.0; 3];
    }
    [v[0] / n, v[1] / n, v[2] / n]
}

/// Matrix-vector product `m * v` (row-major `m`).
#[inline]
pub fn mat_vec(m: &Mat3, v: &Vec3) -> Vec3 {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// Inverse of a 3x3 matrix via adjugate / determinant.
pub fn mat3_inverse(m: &Mat3) -> Mat3 {
    let c00 = m[1][1] * m[2][2] - m[1][2] * m[2][1];
    let c01 = m[1][2] * m[2][0] - m[1][0] * m[2][2];
    let c02 = m[1][0] * m[2][1] - m[1][1] * m[2][0];
    let c10 = m[0][2] * m[2][1] - m[0][1] * m[2][2];
    let c11 = m[0][0] * m[2][2] - m[0][2] * m[2][0];
    let c12 = m[0][1] * m[2][0] - m[0][0] * m[2][1];
    let c20 = m[0][1] * m[1][2] - m[0][2] * m[1][1];
    let c21 = m[0][2] * m[1][0] - m[0][0] * m[1][2];
    let c22 = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    let det = m[0][0] * c00 + m[0][1] * c01 + m[0][2] * c02;
    assert!(
        det.is_finite() && det != 0.0,
        "3x3 matrix determinant must be finite and non-zero"
    );
    [
        [c00 / det, c10 / det, c20 / det],
        [c01 / det, c11 / det, c21 / det],
        [c02 / det, c12 / det, c22 / det],
    ]
}

/// Hamilton quaternion product `a * b`, scalar first `[w, x, y, z]`.
#[inline]
pub fn quat_mul(a: &Quat, b: &Quat) -> Quat {
    [
        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
    ]
}

/// Quaternion conjugate `[w, -x, -y, -z]`.
#[inline]
pub fn quat_conj(q: &Quat) -> Quat {
    [q[0], -q[1], -q[2], -q[3]]
}

/// Normalizes a quaternion to unit length.
#[inline]
pub fn quat_normalize(q: &Quat) -> Quat {
    let n = libm::sqrt(q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]);
    if n == 0.0 || !n.is_finite() {
        return [1.0, 0.0, 0.0, 0.0];
    }
    [q[0] / n, q[1] / n, q[2] / n, q[3] / n]
}

/// Rotates `v` from body to inertial using unit quaternion `q`: `q * (0, v) * conj(q)`.
#[inline]
pub fn quat_rotate(q: &Quat, v: &Vec3) -> Vec3 {
    let pure = [0.0, v[0], v[1], v[2]];
    let r = quat_mul(&quat_mul(q, &pure), &quat_conj(q));
    [r[1], r[2], r[3]]
}

/// Rotates `v` from inertial to body using unit quaternion `q`: `conj(q) * (0, v) * q`.
#[inline]
pub fn quat_rotate_inv(q: &Quat, v: &Vec3) -> Vec3 {
    quat_rotate(&quat_conj(q), v)
}

/// Exponential map of a rotation vector `p` to a unit quaternion.
#[inline]
pub fn quat_exp(p: &Vec3) -> Quat {
    let theta = vec_norm(p);
    let half = 0.5 * theta;
    let s = if theta >= 1e-8 {
        libm::sin(half) / theta
    } else {
        0.5 - theta * theta / 48.0
    };
    [libm::cos(half), s * p[0], s * p[1], s * p[2]]
}

/// Unit quaternion representing a rotation of `angle_rad` about `axis`.
pub fn quat_from_axis_angle(axis: &Vec3, angle_rad: f64) -> Quat {
    let n = vec_norm(axis);
    if n == 0.0 || !n.is_finite() {
        return [1.0, 0.0, 0.0, 0.0];
    }
    let half = 0.5 * angle_rad;
    let s = libm::sin(half) / n;
    [libm::cos(half), axis[0] * s, axis[1] * s, axis[2] * s]
}

/// Converts a proper orthonormal rotation matrix `R` (columns `c0, c1, c2`,
/// mapping local frame into inertial frame) into a unit scalar-first quaternion.
pub fn quat_from_basis(c0: &Vec3, c1: &Vec3, c2: &Vec3) -> Quat {
    // Row-major entries r_ij = col_j[i]
    let r00 = c0[0];
    let r01 = c1[0];
    let r02 = c2[0];
    let r10 = c0[1];
    let r11 = c1[1];
    let r12 = c2[1];
    let r20 = c0[2];
    let r21 = c1[2];
    let r22 = c2[2];

    let trace = r00 + r11 + r22;
    let q = if trace > 0.0 {
        let s = 2.0 * libm::sqrt(trace + 1.0);
        [0.25 * s, (r21 - r12) / s, (r02 - r20) / s, (r10 - r01) / s]
    } else if r00 > r11 && r00 > r22 {
        let s = 2.0 * libm::sqrt(1.0 + r00 - r11 - r22);
        [(r21 - r12) / s, 0.25 * s, (r01 + r10) / s, (r02 + r20) / s]
    } else if r11 > r22 {
        let s = 2.0 * libm::sqrt(1.0 + r11 - r00 - r22);
        [(r02 - r20) / s, (r01 + r10) / s, 0.25 * s, (r12 + r21) / s]
    } else {
        let s = 2.0 * libm::sqrt(1.0 + r22 - r00 - r11);
        [(r10 - r01) / s, (r02 + r20) / s, (r12 + r21) / s, 0.25 * s]
    };
    quat_normalize(&q)
}

/// Replaces `-0.0` with `+0.0` for canonical hashing.
#[inline]
pub fn canonical_zero(x: f64) -> f64 {
    if x == 0.0 { 0.0 } else { x }
}

/// Canonicalizes quaternion sign (first non-zero component positive) and `-0.0 -> +0.0`.
pub fn canonical_quat(q: &Quat) -> Quat {
    let mut out = *q;
    let leading_neg = out.iter().find(|c| **c != 0.0).is_some_and(|c| *c < 0.0);
    if leading_neg {
        out = [-out[0], -out[1], -out[2], -out[3]];
    }
    [
        canonical_zero(out[0]),
        canonical_zero(out[1]),
        canonical_zero(out[2]),
        canonical_zero(out[3]),
    ]
}

/// Feeds a single canonicalized `f64` into an FNV-1a hash.
#[inline]
pub fn hash_f64(hash: u64, val: f64) -> u64 {
    fnv1a64(hash, &canonical_zero(val).to_bits().to_le_bytes())
}

/// Feeds a `u64` into an FNV-1a hash.
#[inline]
pub fn hash_u64(hash: u64, val: u64) -> u64 {
    fnv1a64(hash, &val.to_le_bytes())
}

/// Feeds a `Vec3` into an FNV-1a hash.
#[inline]
pub fn hash_vec3(hash: u64, v: &Vec3) -> u64 {
    let h = hash_f64(hash, v[0]);
    let h = hash_f64(h, v[1]);
    hash_f64(h, v[2])
}

/// Feeds a sign-canonicalized `Quat` into an FNV-1a hash.
#[inline]
pub fn hash_quat(hash: u64, q: &Quat) -> u64 {
    let cq = canonical_quat(q);
    let mut h = hash;
    for c in cq {
        h = fnv1a64(h, &c.to_bits().to_le_bytes());
    }
    h
}

/// Deterministic minimum of two finite floats without using `f64::min`.
#[inline]
pub fn f64_min(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}

/// Deterministic maximum of two finite floats without using `f64::max`.
#[inline]
pub fn f64_max(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}

/// Extends an FNV-1a hash with a single byte (for compact tags).
#[inline]
pub fn hash_byte(hash: u64, b: u8) -> u64 {
    (hash ^ u64::from(b)).wrapping_mul(FNV_PRIME)
}
