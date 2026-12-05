#!/usr/bin/env python3
"""
V1 Automated Photometric & Distribution Scoring Harness (SpaceBench Track 3).

Passes BOTH real NASA/SpaceX corpus frames and rendered SpaceBench WebGL frames
through the IDENTICAL resize + H.264 encode/decode pipeline (ffmpeg libx264 crf=23 yuv420p)
so neither set has resolution, aspect-ratio, or codec artifact shortcuts.

Computes per-frame & set-level metrics:
  1. Log-luminance histogram EMD (1D Wasserstein distance vs real corpus, overall & phase-matched)
  2. Clipped (>0.99) & pure-black (<0.01) pixel fractions
  3. RMS contrast & Michelson dynamic range
  4. White-patch color temperature / chromaticity offset (R/G, B/G)
  5. Flat-patch heteroscedastic linear sensor noise fit (a, b) for Var(residual) = a*S + b
  6. Edge acutance (Sobel mean/p90 & Laplacian variance)
  7. Cross-validated C2ST (Classifier Two-Sample Test: LogisticRegression + RandomForest)
     on 64-dim multi-scale image features (50% = indistinguishable, 100% = trivially separable),
     plus a Real-vs-Real ~50% sanity control.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import io
import json
import math
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Any

import numpy as np
from PIL import Image
from scipy import ndimage
from scipy.stats import wasserstein_distance
from sklearn.ensemble import RandomForestClassifier
from sklearn.linear_model import LogisticRegression
from sklearn.model_selection import StratifiedKFold, cross_val_score
from sklearn.pipeline import make_pipeline
from sklearn.preprocessing import StandardScaler

CORPUS_DIR = Path("/tmp/orbital_corpus")
MANIFEST_PATH = CORPUS_DIR / "orbital-real-corpus-manifest.json"
CACHE_PATH = CORPUS_DIR / "real_features_v1_cache.json"

NORM_W = 768
NORM_H = 432


def srgb_to_linear(x: np.ndarray) -> np.ndarray:
    return np.where(x <= 0.04045, x / 12.92, np.power(np.clip((x + 0.055) / 1.055, 0.0, 1.0), 2.4))


def normalize_via_h264(img_path: Path, use_h264: bool = True) -> tuple[np.ndarray, np.ndarray]:
    """
    Returns (pre_codec_rgb_f32, post_h264_rgb_f32), both shape (NORM_H, NORM_W, 3) in [0, 1].
    Both real and simulated images pass through the exact same resize/crop + libx264 crf=23 yuv420p cycle.
    """
    im = Image.open(img_path).convert("RGB")
    # Aspect-preserving center-crop resize to NORM_W x NORM_H (identical for all images)
    src_aspect = im.width / max(1, im.height)
    dst_aspect = NORM_W / NORM_H
    if src_aspect > dst_aspect:
        new_h = NORM_H
        new_w = max(NORM_W, int(round(NORM_H * src_aspect)))
    else:
        new_w = NORM_W
        new_h = max(NORM_H, int(round(NORM_W / src_aspect)))
    im = im.resize((new_w, new_h), Image.Resampling.LANCZOS)
    x0 = (new_w - NORM_W) // 2
    y0 = (new_h - NORM_H) // 2
    im = im.crop((x0, y0, x0 + NORM_W, y0 + NORM_H))
    pre = np.asarray(im, dtype=np.float32) / 255.0

    if not use_h264:
        return pre, pre

    with tempfile.TemporaryDirectory(prefix="sb_h264_") as td:
        tdp = Path(td)
        in_png = tdp / "in.png"
        mp4 = tdp / "enc.mp4"
        out_png = tdp / "out.png"
        im.save(in_png, format="PNG")
        cmd_enc = [
            "ffmpeg", "-y", "-loglevel", "error",
            "-i", str(in_png),
            "-c:v", "libx264", "-crf", "23", "-preset", "medium",
            "-pix_fmt", "yuv420p", "-frames:v", "1",
            str(mp4),
        ]
        cmd_dec = [
            "ffmpeg", "-y", "-loglevel", "error",
            "-i", str(mp4),
            "-frames:v", "1",
            str(out_png),
        ]
        subprocess.run(cmd_enc, check=True)
        subprocess.run(cmd_dec, check=True)
        post_im = Image.open(out_png).convert("RGB")
        post = np.asarray(post_im, dtype=np.float32) / 255.0
    return pre, post


def fit_heteroscedastic_noise(rgb_f32: np.ndarray) -> tuple[float, float, int]:
    """
    Fits Brooks et al. (2019) linear-light heteroscedastic sensor noise model:
        Var(noise) = a * S + b
    on flat 8x8 patches (bottom 35% Sobel energy, excluding pure black & clipped highlights).
    Returns (a_shot, b_read, num_patches).
    """
    lin = srgb_to_linear(rgb_f32)
    y_lin = 0.2126 * lin[:, :, 0] + 0.7152 * lin[:, :, 1] + 0.0722 * lin[:, :, 2]

    # High-pass noise residual via 3x3 local mean subtraction (normalized so white-noise Var is preserved)
    # For independent noise var v, residual r = x - mean_3x3(x) has Var(r) = (8/9) * v.
    smooth = ndimage.uniform_filter(y_lin, size=3)
    resid = (y_lin - smooth) * math.sqrt(9.0 / 8.0)

    gx = ndimage.sobel(y_lin, axis=1)
    gy = ndimage.sobel(y_lin, axis=0)
    grad = np.hypot(gx, gy)

    h, w = y_lin.shape
    ps = 8
    ph, pw = h // ps, w // ps
    y_p = y_lin[: ph * ps, : pw * ps].reshape(ph, ps, pw, ps).transpose(0, 2, 1, 3)
    r_p = resid[: ph * ps, : pw * ps].reshape(ph, ps, pw, ps).transpose(0, 2, 1, 3)
    g_p = grad[: ph * ps, : pw * ps].reshape(ph, ps, pw, ps).transpose(0, 2, 1, 3)

    means = y_p.mean(axis=(2, 3)).ravel()
    variances = r_p.var(axis=(2, 3)).ravel()
    grad_e = g_p.mean(axis=(2, 3)).ravel()

    valid = (means > 0.0025) & (means < 0.92) & np.isfinite(variances)
    if np.sum(valid) < 20:
        return 0.0, 0.0, int(np.sum(valid))

    g_thresh = np.percentile(grad_e[valid], 35)
    flat = valid & (grad_e <= g_thresh)
    if np.sum(flat) < 12:
        flat = valid

    S = means[flat]
    V = variances[flat]
    # Robust trim top 10% outlier variances (textured patches that slipped through)
    v_cap = np.percentile(V, 90)
    keep = V <= v_cap
    S = S[keep]
    V = V[keep]
    if len(S) < 8:
        return 0.0, float(np.median(V)) if len(V) else 0.0, len(S)

    # Fit V = a*S + b with non-negative constraints
    X = np.vstack([S, np.ones_like(S)]).T
    coef, _, _, _ = np.linalg.lstsq(X, V, rcond=None)
    a = max(0.0, float(coef[0]))
    b = max(0.0, float(coef[1]))
    # If unconstrained slope was negative, refit constant b = median(V)
    if coef[0] < 0:
        a = 0.0
        b = max(0.0, float(np.median(V)))
    return a, b, int(len(S))


def extract_frame_metrics_and_features(img_path: Path, use_h264: bool = True) -> dict[str, Any]:
    pre, post = normalize_via_h264(img_path, use_h264=use_h264)

    # All distribution / C2ST features computed on the IDENTICAL H.264-normalized image `post`
    r, g, b = post[:, :, 0], post[:, :, 1], post[:, :, 2]
    luma = 0.2126 * r + 0.7152 * g + 0.0722 * b

    # 1. Log-luminance histogram (32 bins in [-4.0, 0.0])
    log_luma = np.log10(np.clip(luma, 1e-4, 1.0))
    hist, _ = np.histogram(log_luma, bins=32, range=(-4.0, 0.0), density=False)
    hist_prob = (hist.astype(np.float64) / max(1, hist.sum())).tolist()

    # 2. Clipped (>0.99) and Pure-black (<0.01) fractions
    clipped_frac = float(np.mean(luma > 0.99))
    black_frac = float(np.mean(luma < 0.01))
    mean_luma = float(np.mean(luma))
    std_luma = float(np.std(luma))
    rms_contrast = float(std_luma / max(mean_luma, 1e-3))
    p01, p50, p95, p99 = [float(x) for x in np.percentile(luma, [1, 50, 95, 99])]
    michelson_dr = float((p99 - p01) / (p99 + p01 + 1e-6))

    # 3. White-patch chromaticity / color temperature proxy (R/G, B/G on bright near-neutral pixels)
    cmax = np.maximum(np.maximum(r, g), b)
    cmin = np.minimum(np.minimum(r, g), b)
    sat = (cmax - cmin) / np.maximum(cmax, 1e-4)
    wp_mask = (luma > 0.65) & (luma < 0.985) & (sat < 0.22) & (g > 0.1)
    if np.sum(wp_mask) >= 30:
        wp_rg = float(np.median(r[wp_mask] / g[wp_mask]))
        wp_bg = float(np.median(b[wp_mask] / g[wp_mask]))
    else:
        # Fallback top 5% brightest non-clipped pixels
        bright = (luma > np.percentile(luma, 95)) & (g > 0.02)
        if np.any(bright):
            wp_rg = float(np.median(r[bright] / g[bright]))
            wp_bg = float(np.median(b[bright] / g[bright]))
        else:
            wp_rg, wp_bg = 1.0, 1.0

    # 4. Flat-patch heteroscedastic linear noise (measured on pre-codec AND post-codec!)
    noise_a_pre, noise_b_pre, n_patches_pre = fit_heteroscedastic_noise(pre)
    noise_a_post, noise_b_post, _ = fit_heteroscedastic_noise(post)

    # 5. Edge acutance (Sobel & Laplacian on post-H.264 normalized luma)
    gx = ndimage.sobel(luma, axis=1)
    gy = ndimage.sobel(luma, axis=0)
    sobel_mag = np.hypot(gx, gy)
    sobel_mean = float(np.mean(sobel_mag))
    sobel_p90 = float(np.percentile(sobel_mag, 90))
    lap = ndimage.laplace(luma)
    lap_var = float(np.var(lap))

    # 6. Multi-scale bandpass pyramid energies (4 scales: sigma=1,2,4,8 -> 8 features: mean abs & std)
    bandpass_feats: list[float] = []
    prev = luma
    for sig in (1.0, 2.0, 4.0, 8.0):
        blurred = ndimage.gaussian_filter(luma, sigma=sig)
        diff = prev - blurred
        bandpass_feats.append(float(np.mean(np.abs(diff))))
        bandpass_feats.append(float(np.std(diff)))
        prev = blurred

    # 7. Color / Earthshine / chromaticity features (8 features)
    lit_mask = luma > 0.05
    if np.any(lit_mask):
        rb_lit = r[lit_mask] - b[lit_mask]
        rg_lit = r[lit_mask] - g[lit_mask]
        sat_lit = sat[lit_mask]
        col_feats = [
            float(np.mean(rb_lit)),
            float(np.std(rb_lit)),
            float(np.mean(rg_lit)),
            float(np.mean(sat_lit)),
            float(np.percentile(sat_lit, 90)),
            float(np.mean(rb_lit < -0.08)),  # cool/blue Earthshine fraction
            float(np.mean(rb_lit > 0.10)),   # warm/amber terminator/SAW fraction
            float(np.mean(luma > 0.50)),     # high-key fraction
        ]
    else:
        col_feats = [0.0] * 8

    # 8. Local patch contrast stats (8 features across 16x16 blocks)
    ph, pw = NORM_H // 16, NORM_W // 16
    blocks = luma[: ph * 16, : pw * 16].reshape(ph, 16, pw, 16).transpose(0, 2, 1, 3)
    b_std = blocks.std(axis=(2, 3)).ravel()
    b_mean = blocks.mean(axis=(2, 3)).ravel()
    local_feats = [
        float(np.mean(b_std)),
        float(np.std(b_std)),
        float(np.percentile(b_std, 75)),
        float(np.percentile(b_std, 95)),
        float(np.mean(b_mean < 0.02)),
        float(np.mean(b_mean > 0.80)),
        float(np.percentile(b_mean, 90)),
        float(np.std(b_mean)),
    ]

    # Assemble 64-dim C2ST feature vector (strictly post-H.264 so zero codec leakage!)
    vec = (
        hist_prob  # 32
        + [
            clipped_frac, black_frac, mean_luma, std_luma, rms_contrast, michelson_dr,
            wp_rg, wp_bg,
            math.log10(noise_a_post + 1e-8), math.log10(noise_b_post + 1e-8),
            sobel_mean, sobel_p90, math.log10(lap_var + 1e-8),
            p50, p95, p99,
        ]  # 16
        + bandpass_feats  # 8
        + col_feats  # 8
        # Total = 64 dims!
    )
    assert len(vec) == 64

    return {
        "path": str(img_path),
        "hist_log_luma": hist_prob,
        "clipped_frac": clipped_frac,
        "black_frac": black_frac,
        "mean_luma": mean_luma,
        "std_luma": std_luma,
        "rms_contrast": rms_contrast,
        "michelson_dr": michelson_dr,
        "wp_rg": wp_rg,
        "wp_bg": wp_bg,
        "noise_a_pre": noise_a_pre,
        "noise_b_pre": noise_b_pre,
        "noise_a_post": noise_a_post,
        "noise_b_post": noise_b_post,
        "noise_patches": n_patches_pre,
        "sobel_mean": sobel_mean,
        "sobel_p90": sobel_p90,
        "lap_var": lap_var,
        "local_feats": local_feats,
        "feature_vec": vec,
    }


def load_or_build_real_cache(use_h264: bool = True) -> list[dict[str, Any]]:
    manifest = json.loads(MANIFEST_PATH.read_text(encoding="utf-8"))
    frames = manifest["frames"]
    sig = hashlib.sha256(
        json.dumps([(f["id"], f["sha256_16"]) for f in frames] + [use_h264]).encode()
    ).hexdigest()[:16]

    if CACHE_PATH.exists():
        cached = json.loads(CACHE_PATH.read_text(encoding="utf-8"))
        if cached.get("sig") == sig and len(cached.get("items", [])) == len(frames):
            return cached["items"]

    print(f"Extracting V1 H.264-matched features for {len(frames)} real corpus frames...", file=sys.stderr)
    def proc(f: dict[str, Any]) -> dict[str, Any]:
        m = extract_frame_metrics_and_features(Path(f["frame_path"]), use_h264=use_h264)
        m["id"] = f["id"]
        m["source"] = f["source"]
        m["lighting_phase"] = f["lighting_phase"]
        m["camera_type"] = f["camera_type"]
        m["range_band"] = f["range_band"]
        m["ev100"] = f["exif"].get("ev100")
        return m

    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as ex:
        items = list(ex.map(proc, frames))

    CACHE_PATH.write_text(json.dumps({"sig": sig, "items": items}), encoding="utf-8")
    return items


def aggregate_metrics(items: list[dict[str, Any]]) -> dict[str, Any]:
    if not items:
        return {}
    hists = np.array([x["hist_log_luma"] for x in items], dtype=np.float64)
    mean_hist = hists.mean(axis=0)
    keys = [
        "clipped_frac", "black_frac", "mean_luma", "std_luma", "rms_contrast",
        "michelson_dr", "wp_rg", "wp_bg", "noise_a_pre", "noise_b_pre",
        "noise_a_post", "noise_b_post", "sobel_mean", "sobel_p90", "lap_var",
    ]
    summary: dict[str, Any] = {"count": len(items), "mean_hist": mean_hist.tolist()}
    for k in keys:
        vals = np.array([x[k] for x in items], dtype=np.float64)
        summary[k] = {
            "mean": float(np.mean(vals)),
            "median": float(np.median(vals)),
            "p10": float(np.percentile(vals, 10)),
            "p90": float(np.percentile(vals, 90)),
        }
    return summary


def compute_c2st(real_vecs: np.ndarray, sim_vecs: np.ndarray, seed: int = 42) -> dict[str, float]:
    """
    Balanced 5-fold stratified C2ST over 5 random real subsamples matched to len(sim_vecs)
    (so class balance is strictly 50/50 and random chance is exactly 0.500!).
    """
    rng = np.random.default_rng(seed)
    n_sim = len(sim_vecs)
    n_real = len(real_vecs)
    n_use = min(n_sim, n_real)
    n_splits = min(5, max(2, n_use // 2))

    lr_accs, rf_accs, lr_aucs = [], [], []
    for rep in range(5):
        r_idx = rng.choice(n_real, size=n_use, replace=False)
        s_idx = rng.choice(n_sim, size=n_use, replace=False)
        X = np.vstack([real_vecs[r_idx], sim_vecs[s_idx]])
        y = np.concatenate([np.ones(n_use, dtype=int), np.zeros(n_use, dtype=int)])
        cv = StratifiedKFold(n_splits=n_splits, shuffle=True, random_state=seed + rep)

        lr = make_pipeline(StandardScaler(), LogisticRegression(C=0.25, max_iter=1000))
        rf = RandomForestClassifier(n_estimators=120, max_depth=4, random_state=seed + rep)
        lr_accs.append(float(np.mean(cross_val_score(lr, X, y, cv=cv, scoring="accuracy"))))
        lr_aucs.append(float(np.mean(cross_val_score(lr, X, y, cv=cv, scoring="roc_auc"))))
        rf_accs.append(float(np.mean(cross_val_score(rf, X, y, cv=cv, scoring="accuracy"))))

    # Real-vs-Real sanity control (should sit near 50%)
    ctrl_accs = []
    if n_real >= 2 * n_use:
        for rep in range(5):
            perm = rng.permutation(n_real)
            X_c = np.vstack([real_vecs[perm[:n_use]], real_vecs[perm[n_use : 2 * n_use]]])
            y_c = np.concatenate([np.ones(n_use, dtype=int), np.zeros(n_use, dtype=int)])
            cv = StratifiedKFold(n_splits=n_splits, shuffle=True, random_state=seed + 100 + rep)
            lr = make_pipeline(StandardScaler(), LogisticRegression(C=0.25, max_iter=1000))
            ctrl_accs.append(float(np.mean(cross_val_score(lr, X_c, y_c, cv=cv, scoring="accuracy"))))

    return {
        "n_per_class": int(n_use),
        "c2st_lr_acc": round(float(np.mean(lr_accs)), 4),
        "c2st_lr_auc": round(float(np.mean(lr_aucs)), 4),
        "c2st_rf_acc": round(float(np.mean(rf_accs)), 4),
        "real_vs_real_control_acc": round(float(np.mean(ctrl_accs)), 4) if ctrl_accs else 0.5,
    }


def evaluate_sim_dir(sim_dir: Path, label: str, phase_filter: str | None, use_h264: bool) -> dict[str, Any]:
    real_all = load_or_build_real_cache(use_h264=use_h264)
    real_items = [x for x in real_all if (phase_filter is None or x["lighting_phase"] == phase_filter)]

    sim_paths = sorted(
        [p for p in sim_dir.iterdir() if p.suffix.lower() in (".png", ".jpg", ".jpeg", ".webp")]
    )
    if not sim_paths:
        raise SystemExit(f"No images found in {sim_dir}")

    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as ex:
        sim_items = list(ex.map(lambda p: extract_frame_metrics_and_features(p, use_h264=use_h264), sim_paths))

    real_agg = aggregate_metrics(real_items)
    sim_agg = aggregate_metrics(sim_items)

    # 1D Wasserstein (EMD) between mean log-luminance histograms over bin centers in [-4, 0]
    bin_centers = np.linspace(-4.0 + 4.0 / 64.0, 0.0 - 4.0 / 64.0, 32)
    emd_log_luma = float(wasserstein_distance(bin_centers, bin_centers, real_agg["mean_hist"], sim_agg["mean_hist"]))

    # Phase-stratified EMD if filenames contain _day_, _terminator_, _night_
    phase_emds: dict[str, float] = {}
    for ph in ("day", "terminator", "night"):
        ph_sim = [x for x in sim_items if f"_{ph}" in Path(x["path"]).stem.lower()]
        ph_real = [x for x in real_all if x["lighting_phase"] == ph]
        if ph_sim and ph_real:
            h_s = np.mean([x["hist_log_luma"] for x in ph_sim], axis=0)
            h_r = np.mean([x["hist_log_luma"] for x in ph_real], axis=0)
            phase_emds[ph] = round(float(wasserstein_distance(bin_centers, bin_centers, h_r, h_s)), 4)

    # Scalar metric gaps
    clip_err = abs(sim_agg["clipped_frac"]["mean"] - real_agg["clipped_frac"]["mean"])
    black_err = abs(sim_agg["black_frac"]["mean"] - real_agg["black_frac"]["mean"])
    rms_err = abs(sim_agg["rms_contrast"]["median"] - real_agg["rms_contrast"]["median"])
    wp_err = math.hypot(
        sim_agg["wp_rg"]["median"] - real_agg["wp_rg"]["median"],
        sim_agg["wp_bg"]["median"] - real_agg["wp_bg"]["median"],
    )
    # Noise log10 gap (pre-codec linear shot+read noise)
    noise_a_gap = abs(
        math.log10(sim_agg["noise_a_pre"]["median"] + 1e-7)
        - math.log10(real_agg["noise_a_pre"]["median"] + 1e-7)
    )
    noise_b_gap = abs(
        math.log10(sim_agg["noise_b_pre"]["median"] + 1e-7)
        - math.log10(real_agg["noise_b_pre"]["median"] + 1e-7)
    )
    acutance_rel_err = abs(sim_agg["sobel_mean"]["median"] - real_agg["sobel_mean"]["median"]) / max(
        real_agg["sobel_mean"]["median"], 1e-4
    )

    real_vecs = np.array([x["feature_vec"] for x in real_items], dtype=np.float64)
    sim_vecs = np.array([x["feature_vec"] for x in sim_items], dtype=np.float64)
    c2st = compute_c2st(real_vecs, sim_vecs)

    # Composite Photometric Realism Distance (LOWER IS BETTER; 0.0 = exact statistical match)
    c2st_excess = max(0.0, 0.5 * (c2st["c2st_lr_acc"] + c2st["c2st_rf_acc"]) - 0.5)
    composite_distance = (
        1.50 * emd_log_luma
        + 4.00 * clip_err
        + 1.00 * black_err
        + 0.35 * rms_err
        + 2.50 * wp_err
        + 0.25 * (noise_a_gap + noise_b_gap)
        + 0.40 * acutance_rel_err
        + 2.00 * c2st_excess
    )

    return {
        "label": label,
        "phase_filter": phase_filter or "all",
        "h264_matched": use_h264,
        "real_count": len(real_items),
        "sim_count": len(sim_items),
        "composite_distance": round(composite_distance, 4),
        "emd_log_luma": round(emd_log_luma, 4),
        "phase_emds": phase_emds,
        "c2st": c2st,
        "gaps": {
            "clipped_frac_err": round(clip_err, 5),
            "black_frac_err": round(black_err, 4),
            "rms_contrast_err": round(rms_err, 4),
            "white_patch_chroma_err": round(wp_err, 4),
            "noise_log10_a_gap": round(noise_a_gap, 4),
            "noise_log10_b_gap": round(noise_b_gap, 4),
            "acutance_rel_err": round(acutance_rel_err, 4),
        },
        "real_stats": {
            "clipped_frac_mean": round(real_agg["clipped_frac"]["mean"], 5),
            "clipped_frac_p90": round(real_agg["clipped_frac"]["p90"], 5),
            "black_frac_mean": round(real_agg["black_frac"]["mean"], 4),
            "rms_contrast_med": round(real_agg["rms_contrast"]["median"], 4),
            "michelson_dr_med": round(real_agg["michelson_dr"]["median"], 4),
            "wp_rg_med": round(real_agg["wp_rg"]["median"], 4),
            "wp_bg_med": round(real_agg["wp_bg"]["median"], 4),
            "noise_a_pre_med": real_agg["noise_a_pre"]["median"],
            "noise_b_pre_med": real_agg["noise_b_pre"]["median"],
            "sobel_mean_med": round(real_agg["sobel_mean"]["median"], 5),
            "lap_var_med": round(real_agg["lap_var"]["median"], 6),
        },
        "sim_stats": {
            "clipped_frac_mean": round(sim_agg["clipped_frac"]["mean"], 5),
            "clipped_frac_p90": round(sim_agg["clipped_frac"]["p90"], 5),
            "black_frac_mean": round(sim_agg["black_frac"]["mean"], 4),
            "rms_contrast_med": round(sim_agg["rms_contrast"]["median"], 4),
            "michelson_dr_med": round(sim_agg["michelson_dr"]["median"], 4),
            "wp_rg_med": round(sim_agg["wp_rg"]["median"], 4),
            "wp_bg_med": round(sim_agg["wp_bg"]["median"], 4),
            "noise_a_pre_med": sim_agg["noise_a_pre"]["median"],
            "noise_b_pre_med": sim_agg["noise_b_pre"]["median"],
            "sobel_mean_med": round(sim_agg["sobel_mean"]["median"], 5),
            "lap_var_med": round(sim_agg["lap_var"]["median"], 6),
        },
    }


def main() -> None:
    ap = argparse.ArgumentParser(description="SpaceBench V1 Photometric & C2ST Realism Benchmark")
    ap.add_argument("--sim-dir", type=Path, required=True, help="Directory of rendered WebGL canvas frames")
    ap.add_argument("--label", type=str, required=True, help="Experiment label (e.g. baseline_7f8d1a0)")
    ap.add_argument("--phase", type=str, default=None, choices=["day", "terminator", "night"], help="Optional real corpus phase filter")
    ap.add_argument("--no-h264", action="store_true", help="Disable H.264 encode/decode matching (debug only)")
    ap.add_argument("--out", type=Path, default=None, help="Optional JSON output file")
    args = ap.parse_args()

    res = evaluate_sim_dir(args.sim_dir, args.label, args.phase, use_h264=not args.no_h264)
    out_text = json.dumps(res, indent=2)
    print(out_text)
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(out_text, encoding="utf-8")


if __name__ == "__main__":
    main()
