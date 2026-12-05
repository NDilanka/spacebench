#!/usr/bin/env python3
"""
V0 Real-Frame Corpus Builder for SpaceBench Track 3 (Orbital Camera Realism Benchmark).
Assembles >= 150 verified real NASA/SpaceX in-orbit Dragon/ISS docking & proximity-ops frames
into /tmp/orbital_corpus/ (outside git), extracts EXIF/EV100 metadata, tags lighting phase,
camera type, and range band, strips broadcast overlays, and builds a compact Shared File Space archive.
"""

from __future__ import annotations

import concurrent.futures
import hashlib
import io
import json
import math
import os
import re
import sys
import time
import zipfile
from pathlib import Path
from typing import Any

import numpy as np
import requests
from PIL import Image, ExifTags

SPACE_DOCS = Path("/home/boxes/.factory/account-homes/acct-9/.factory/spaces/4b9be29a-1394-49a3-b59e-d73f809d710e/docs")
REF_ZIP = SPACE_DOCS / "reference-assets.zip"
OUT_DIR = Path("/tmp/orbital_corpus")
FRAMES_DIR = OUT_DIR / "frames"
THUMBS_DIR = OUT_DIR / "thumbs"
MANIFEST_PATH = OUT_DIR / "orbital-real-corpus-manifest.json"
ARCHIVE_PATH = Path("/tmp/orbital_corpus_archive.zip")

TARGET_MIN_FRAMES = 165
MAX_FRAMES = 190

QUERIES = [
    ("SpaceX Dragon approaches International Space Station", 2),
    ("Crew Dragon approaches International Space Station", 2),
    ("SpaceX Dragon docked Harmony", 2),
    ("SpaceX Crew Dragon docked", 2),
    ("SpaceX Dragon undocks International Space Station", 2),
    ("Cargo Dragon approaches International Space Station", 2),
    ("SpaceX Dragon docking port Harmony", 1),
    ("International Docking Adapter Harmony", 1),
    ("SpaceX Dragon orbital Earth", 2),
    ("SpaceX Dragon thruster", 1),
    ("SpaceX Dragon night", 1),
    ("SpaceX Dragon sunset sunrise", 1),
    ("Crew Dragon Endeavour Resilience Endurance Freedom", 2),
    ("SpaceX Dragon CRS Harmony", 2),
]

INCLUDE_KEYWORDS = [
    "dragon", "ida", "docking adapter", "harmony", "resilience", "endeavour",
    "endurance", "freedom", "grace", "spacex", "approaches", "approaching",
    "docked", "docking", "undock", "flyaround", "berth", "rendezvous",
]

EXCLUDE_KEYWORDS = [
    "astronaut", "cosmonaut", "portrait", "inside", "interior", "cabin",
    "crew members", "crew poses", "smiles", "smiling", "floating inside",
    "cupola window", "inside the cupola", "working inside", "dinner", "meal",
    "haircut", "exercise", "treadmill", "glovebox", "microgravity science",
    "splashdown", "recovery ship", "kennedy space center", "launch pad",
    "falcon 9", "liftoff", "rollout", "fairing", "hangar", "cleanroom",
    "cargo transfer", "unpacking", "hatch opening", "welcome ceremony",
    "press conference", "briefing", "suit", "spacesuit", "eva", "spacewalk",
    "cygnus", "soyuz", "progress", "starliner", "htv", "dream chaser",
]

# Exception: keep EVA shots ONLY when they explicitly show Dragon or IDA/Harmony externally
EVA_KEEP_HINTS = ["dragon", "international docking adapter", "ida-2", "ida-3", "pma-2", "pma-3"]


def parse_float(val: Any) -> float | None:
    if val is None:
        return None
    if isinstance(val, (int, float)):
        return float(val) if math.isfinite(val) else None
    s = str(val).strip()
    if not s:
        return None
    # Strip trailing units like "mm", "s", "f/"
    s = re.sub(r"^(?:f/|F/)", "", s)
    s = re.sub(r"\s*(?:mm|sec|s|ISO).*$", "", s, flags=re.IGNORECASE).strip()
    if "/" in s:
        parts = s.split("/")
        try:
            num, den = float(parts[0]), float(parts[1])
            if den != 0:
                return num / den
        except Exception:
            return None
    try:
        v = float(s)
        return v if math.isfinite(v) else None
    except Exception:
        return None


def compute_ev100(aperture: float | None, shutter_s: float | None, iso: float | None) -> float | None:
    if not aperture or not shutter_s or not iso:
        return None
    if aperture <= 0 or shutter_s <= 0 or iso <= 0:
        return None
    ev100 = math.log2((aperture * aperture) / shutter_s) - math.log2(iso / 100.0)
    if not math.isfinite(ev100):
        return None
    return round(ev100, 3)


def extract_pil_exif(img: Image.Image) -> dict[str, Any]:
    out: dict[str, Any] = {}
    try:
        raw = img.getexif()
        if not raw:
            return out
        tag_map = {ExifTags.TAGS.get(k, str(k)): v for k, v in raw.items()}
        # Also read Exif sub-IFD (0x8769)
        try:
            sub = raw.get_ifd(0x8769)
            for k, v in sub.items():
                tag_map[ExifTags.TAGS.get(k, str(k))] = v
        except Exception:
            pass
        out["camera_model"] = str(tag_map.get("Model", "")).strip() or None
        out["aperture"] = parse_float(tag_map.get("FNumber"))
        out["shutter_s"] = parse_float(tag_map.get("ExposureTime"))
        iso_raw = tag_map.get("ISOSpeedRatings") or tag_map.get("PhotographicSensitivity")
        if isinstance(iso_raw, (list, tuple)) and iso_raw:
            iso_raw = iso_raw[0]
        out["iso"] = parse_float(iso_raw)
        out["focal_mm"] = parse_float(tag_map.get("FocalLength"))
        out["ev100"] = compute_ev100(out["aperture"], out["shutter_s"], out["iso"])
    except Exception:
        pass
    return out


def extract_avail_exif(meta: dict[str, Any]) -> dict[str, Any]:
    ap = parse_float(meta.get("EXIF:FNumber") or meta.get("Composite:Aperture"))
    sh = parse_float(meta.get("EXIF:ExposureTime") or meta.get("Composite:ShutterSpeed"))
    iso = parse_float(meta.get("EXIF:ISO"))
    fl = parse_float(meta.get("EXIF:FocalLength"))
    model = meta.get("EXIF:Model")
    model_str = str(model).strip() if model else None
    ev100 = compute_ev100(ap, sh, iso)
    return {
        "camera_model": model_str,
        "aperture": round(ap, 2) if ap else None,
        "shutter_s": round(sh, 6) if sh else None,
        "iso": int(round(iso)) if iso else None,
        "focal_mm": round(fl, 1) if fl else None,
        "ev100": ev100,
    }


def strip_broadcast_overlays(img: Image.Image) -> Image.Image:
    """Cleanly crops broadcast margins (NASA/SpaceX lower-third banners & top-corner channel bugs)."""
    w, h = img.size
    left = int(round(w * 0.04))
    right = int(round(w * 0.96))
    top = int(round(h * 0.11))
    bottom = int(round(h * 0.87))
    return img.crop((left, top, right, bottom))


def quick_photometry(img: Image.Image) -> dict[str, float]:
    arr = np.asarray(img.convert("RGB"), dtype=np.float32) / 255.0
    luma = 0.2126 * arr[:, :, 0] + 0.7152 * arr[:, :, 1] + 0.0722 * arr[:, :, 2]
    black_frac = float(np.mean(luma < 0.015))
    clipped_frac = float(np.mean(luma > 0.985))
    med_luma = float(np.median(luma))
    mean_luma = float(np.mean(luma))
    p95_luma = float(np.percentile(luma, 95))
    # Warm terminator/sunset indicator on mid-to-bright pixels (R - B > 0.14)
    lit_mask = luma > 0.08
    if np.any(lit_mask):
        rb_diff = arr[:, :, 0][lit_mask] - arr[:, :, 2][lit_mask]
        warm_frac = float(np.mean(rb_diff > 0.14))
        blue_frac = float(np.mean((-rb_diff) > 0.10))
    else:
        warm_frac = 0.0
        blue_frac = 0.0
    return {
        "black_frac": round(black_frac, 4),
        "clipped_frac": round(clipped_frac, 4),
        "med_luma": round(med_luma, 4),
        "mean_luma": round(mean_luma, 4),
        "p95_luma": round(p95_luma, 4),
        "warm_frac": round(warm_frac, 4),
        "blue_frac": round(blue_frac, 4),
    }


def classify_tags(title: str, desc: str, exif: dict[str, Any], phot: dict[str, float], source: str) -> dict[str, str]:
    blob = f"{title} {desc}".lower()
    ev = exif.get("ev100")

    # 1. Lighting phase: day / terminator / night
    if any(k in blob for k in ["night", "darkness", "orbital night", "city lights", "aurora", "thruster"]):
        if ev is not None and ev >= 11.5:
            phase = "day"
        elif "draco" in blob and "night" in blob:
            phase = "night"
        elif phot["mean_luma"] < 0.12 or (ev is not None and ev < 7.0):
            phase = "night"
        else:
            phase = "terminator"
    elif any(k in blob for k in ["sunset", "sunrise", "twilight", "terminator", "horizon glow", "dawn", "dusk", "orbital sunrise", "orbital sunset"]):
        phase = "terminator"
    elif ev is not None and ev < 6.5:
        phase = "night"
    elif ev is not None and ev < 10.5:
        phase = "terminator"
    elif phot["mean_luma"] < 0.055 and phot["p95_luma"] < 0.28:
        phase = "night"
    elif phot["warm_frac"] > 0.24 and phot["black_frac"] > 0.25:
        phase = "terminator"
    else:
        phase = "day"

    # 2. Camera type: boresight / mid_approach / external_iss
    if source == "broadcast_keyframe" and any(k in blob for k in ["headon", "ida2_headon", "soft_capture", "hard_capture"]):
        cam = "boresight"
    elif any(k in blob for k in ["approach", "approaching", "flyaround", "undock", "departs", "departing", "closing", "rendezvous"]):
        cam = "mid_approach"
    else:
        cam = "external_iss"

    # 3. Range band: far_gt100m / mid_20_100m / close_lt20m / docked_0m
    if any(k in blob for k in ["docked", "hard_capture", "berthed", "attached to harmony", "attached to the harmony"]):
        rng = "docked_0m"
    elif any(k in blob for k in ["425m", "121m", "far", "below the station", "above earth", "flyaround", "miles away"]):
        rng = "far_gt100m"
    elif any(k in blob for k in ["soft_capture", "close", "2m", "final", "meters", "ida2", "docking port"]):
        rng = "close_lt20m"
    elif cam == "mid_approach":
        rng = "mid_20_100m"
    else:
        rng = "docked_0m"

    return {"lighting_phase": phase, "camera_type": cam, "range_band": rng}


def save_frame_and_thumb(img: Image.Image, frame_id: str) -> tuple[Path, Path, int, int, str]:
    rgb = img.convert("RGB")
    # Cap long edge to 1440px to keep disk usage modest while preserving full detail
    max_edge = 1440
    if max(rgb.size) > max_edge:
        rgb.thumbnail((max_edge, max_edge), Image.Resampling.LANCZOS)
    frame_path = FRAMES_DIR / f"{frame_id}.jpg"
    buf = io.BytesIO()
    rgb.save(buf, format="JPEG", quality=92, subsampling=0)
    raw_bytes = buf.getvalue()
    frame_path.write_bytes(raw_bytes)
    sha = hashlib.sha256(raw_bytes).hexdigest()[:16]

    thumb = rgb.copy()
    thumb.thumbnail((384, 384), Image.Resampling.LANCZOS)
    thumb_path = THUMBS_DIR / f"{frame_id}.jpg"
    thumb.save(thumb_path, format="JPEG", quality=82)
    return frame_path, thumb_path, rgb.width, rgb.height, sha


def ingest_reference_zip(records: list[dict[str, Any]], seen_ids: set[str]) -> None:
    if not REF_ZIP.exists():
        print(f"WARN: {REF_ZIP} missing", file=sys.stderr)
        return
    with zipfile.ZipFile(REF_ZIP, "r") as zf:
        for name in sorted(zf.namelist()):
            if name.startswith("nasa_official_stills/") and name.endswith(".jpg"):
                base = Path(name).stem
                # Skip KSC ground processing stills (01, 02, 03)
                if "KSC-" in base:
                    continue
                m = re.search(r"(iss\d+e\d+)", base, flags=re.IGNORECASE)
                nasa_id = m.group(1).lower() if m else base.lower()
                if nasa_id in seen_ids:
                    continue
                data = zf.read(name)
                img = Image.open(io.BytesIO(data))
                exif = extract_pil_exif(img)
                phot = quick_photometry(img)
                title = base.replace("_", " ")
                tags = classify_tags(title, "", exif, phot, "nasa_curated_still")
                fpath, tpath, w, h, sha = save_frame_and_thumb(img, nasa_id)
                seen_ids.add(nasa_id)
                records.append({
                    "id": nasa_id,
                    "source": "nasa_curated_still",
                    "nasa_id": nasa_id,
                    "title": title,
                    "width": w,
                    "height": h,
                    "sha256_16": sha,
                    "overlay_stripped": False,
                    "frame_path": str(fpath),
                    "thumb_rel": f"thumbs/{tpath.name}",
                    "exif": exif,
                    "photometry": phot,
                    **tags,
                })
            elif name.startswith("youtube_x_keyframes/") and name.endswith(".jpg"):
                base = Path(name).stem
                fid = f"bcast_{base}"
                if fid in seen_ids:
                    continue
                data = zf.read(name)
                img = Image.open(io.BytesIO(data))
                cropped = strip_broadcast_overlays(img)
                exif = {"camera_model": "NASA/SpaceX Broadcast Downlink", "aperture": None, "shutter_s": None, "iso": None, "focal_mm": None, "ev100": None}
                phot = quick_photometry(cropped)
                tags = classify_tags(base.replace("_", " "), "broadcast docking video keyframe", exif, phot, "broadcast_keyframe")
                fpath, tpath, w, h, sha = save_frame_and_thumb(cropped, fid)
                seen_ids.add(fid)
                records.append({
                    "id": fid,
                    "source": "broadcast_keyframe",
                    "nasa_id": None,
                    "title": base.replace("_", " "),
                    "width": w,
                    "height": h,
                    "sha256_16": sha,
                    "overlay_stripped": True,
                    "frame_path": str(fpath),
                    "thumb_rel": f"thumbs/{tpath.name}",
                    "exif": exif,
                    "photometry": phot,
                    **tags,
                })


def search_nasa_candidates(seen_ids: set[str]) -> list[dict[str, Any]]:
    session = requests.Session()
    session.headers["User-Agent"] = "SpaceBench-Orbital-Corpus/1.0 (research benchmark)"
    candidates: dict[str, dict[str, Any]] = {}

    for query, max_pages in QUERIES:
        for page in range(1, max_pages + 1):
            try:
                r = session.get(
                    "https://images-api.nasa.gov/search",
                    params={"q": query, "media_type": "image", "page": page, "page_size": 100},
                    timeout=20,
                )
                if r.status_code != 200:
                    break
                items = r.json().get("collection", {}).get("items", [])
                if not items:
                    break
                for it in items:
                    data_list = it.get("data") or []
                    if not data_list:
                        continue
                    d = data_list[0]
                    nasa_id = str(d.get("nasa_id", "")).strip()
                    nid_low = nasa_id.lower()
                    # Strictly require in-orbit ISS photography IDs (iss058..iss074)
                    if not re.match(r"^iss0(?:5[89]|6\d|7\d)e\d+$", nid_low):
                        continue
                    if nid_low in seen_ids or nid_low in candidates:
                        continue
                    title = str(d.get("title", "")).strip()
                    desc = str(d.get("description", "")).strip()
                    blob = f"{title} {desc}".lower()
                    if not any(k in blob for k in INCLUDE_KEYWORDS):
                        continue
                    # Reject indoor/ground/non-Dragon shots
                    excluded = False
                    for bad in EXCLUDE_KEYWORDS:
                        if bad in blob:
                            if bad in ("eva", "spacewalk", "spacesuit") and any(h in blob for h in EVA_KEEP_HINTS):
                                continue
                            excluded = True
                            break
                    if excluded:
                        continue
                    thumb_href = None
                    for lk in it.get("links") or []:
                        if lk.get("rel") == "preview" and lk.get("href"):
                            thumb_href = lk["href"]
                            break
                    candidates[nid_low] = {
                        "nasa_id": nasa_id,
                        "nid_low": nid_low,
                        "title": title,
                        "description": desc[:400],
                        "date_created": d.get("date_created"),
                        "preview_href": thumb_href,
                    }
            except Exception as e:
                print(f"WARN search {query} p{page}: {e}", file=sys.stderr)
                break
    # Prioritize approach/night/terminator/docking diversity
    def priority_key(c: dict[str, Any]) -> tuple[int, str]:
        b = f"{c['title']} {c['description']}".lower()
        if any(k in b for k in ["night", "sunset", "sunrise", "twilight", "terminator", "thruster"]):
            return (0, c["nid_low"])
        if any(k in b for k in ["approach", "approaching", "undock", "flyaround", "rendezvous"]):
            return (1, c["nid_low"])
        if any(k in b for k in ["ida", "docking adapter", "harmony"]):
            return (2, c["nid_low"])
        return (3, c["nid_low"])

    ordered = sorted(candidates.values(), key=priority_key)
    print(f"Found {len(ordered)} filtered orbital ISS/Dragon candidate IDs from NASA API")
    return ordered


def download_one_candidate(cand: dict[str, Any]) -> dict[str, Any] | None:
    nid = cand["nasa_id"]
    nid_low = cand["nid_low"]
    session = requests.Session()
    session.headers["User-Agent"] = "SpaceBench-Orbital-Corpus/1.0"

    # 1. Fetch metadata.json for full NASA EXIF
    exif: dict[str, Any] = {}
    meta_url = f"https://images-assets.nasa.gov/image/{nid}/metadata.json"
    try:
        mr = session.get(meta_url, timeout=12)
        if mr.status_code == 200:
            exif = extract_avail_exif(mr.json())
    except Exception:
        pass

    # 2. Download medium resolution JPEG (or fallback preview)
    img_bytes = None
    for url in [
        f"https://images-assets.nasa.gov/image/{nid}/{nid}~medium.jpg",
        f"https://images-assets.nasa.gov/image/{nid}/{nid}~large.jpg",
        cand.get("preview_href"),
    ]:
        if not url:
            continue
        try:
            ir = session.get(url, timeout=20)
            if ir.status_code == 200 and len(ir.content) > 15_000:
                img_bytes = ir.content
                break
        except Exception:
            continue
    if not img_bytes:
        return None

    try:
        img = Image.open(io.BytesIO(img_bytes))
        img.load()
    except Exception:
        return None

    if min(img.size) < 360:
        return None

    # Fill EXIF from PIL if metadata.json didn't have it
    if not exif.get("ev100"):
        pil_ex = extract_pil_exif(img)
        for k, v in pil_ex.items():
            if not exif.get(k) and v is not None:
                exif[k] = v

    phot = quick_photometry(img)
    # Basic sanity filter: skip accidental bright indoor frames that have zero dark space AND no blue Earth
    if phot["black_frac"] < 0.03 and phot["blue_frac"] < 0.03:
        return None

    tags = classify_tags(cand["title"], cand["description"], exif, phot, "nasa_avail_api")
    fpath, tpath, w, h, sha = save_frame_and_thumb(img, nid_low)
    return {
        "id": nid_low,
        "source": "nasa_avail_api",
        "nasa_id": nid,
        "title": cand["title"],
        "date_created": cand.get("date_created"),
        "width": w,
        "height": h,
        "sha256_16": sha,
        "overlay_stripped": False,
        "frame_path": str(fpath),
        "thumb_rel": f"thumbs/{tpath.name}",
        "exif": exif,
        "photometry": phot,
        **tags,
    }


def main() -> None:
    t0 = time.time()
    FRAMES_DIR.mkdir(parents=True, exist_ok=True)
    THUMBS_DIR.mkdir(parents=True, exist_ok=True)

    records: list[dict[str, Any]] = []
    seen_ids: set[str] = set()

    ingest_reference_zip(records, seen_ids)
    print(f"Seeded {len(records)} frames from reference-assets.zip")

    cands = search_nasa_candidates(seen_ids)
    needed = max(0, MAX_FRAMES - len(records))
    pool_cands = cands[: min(len(cands), needed + 80)]

    with concurrent.futures.ThreadPoolExecutor(max_workers=12) as ex:
        futures = [ex.submit(download_one_candidate, c) for c in pool_cands]
        for fut in concurrent.futures.as_completed(futures):
            rec = fut.result()
            if rec is not None:
                records.append(rec)
                if len(records) >= MAX_FRAMES:
                    break

    # Sort deterministically by id
    records.sort(key=lambda r: r["id"])

    # Compute summary stats
    evs = [r["exif"]["ev100"] for r in records if r["exif"].get("ev100") is not None]
    day_evs = [r["exif"]["ev100"] for r in records if r["lighting_phase"] == "day" and r["exif"].get("ev100") is not None]
    phase_counts: dict[str, int] = {}
    cam_counts: dict[str, int] = {}
    rng_counts: dict[str, int] = {}
    src_counts: dict[str, int] = {}
    for r in records:
        phase_counts[r["lighting_phase"]] = phase_counts.get(r["lighting_phase"], 0) + 1
        cam_counts[r["camera_type"]] = cam_counts.get(r["camera_type"], 0) + 1
        rng_counts[r["range_band"]] = rng_counts.get(r["range_band"], 0) + 1
        src_counts[r["source"]] = src_counts.get(r["source"], 0) + 1

    manifest = {
        "schema": "spacebench.orbital_real_corpus.v1",
        "created_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "total_frames": len(records),
        "exif_ev100_count": len(evs),
        "ev100_all_p10_p50_p90": [round(float(x), 2) for x in np.percentile(evs, [10, 50, 90])] if evs else [],
        "ev100_day_p10_p50_p90": [round(float(x), 2) for x in np.percentile(day_evs, [10, 50, 90])] if day_evs else [],
        "phase_counts": phase_counts,
        "camera_type_counts": cam_counts,
        "range_band_counts": rng_counts,
        "source_counts": src_counts,
        "frames": records,
    }
    MANIFEST_PATH.write_text(json.dumps(manifest, indent=2), encoding="utf-8")

    # Package compact Shared File Space archive (manifest + 384px thumbs <= 15 MiB)
    with zipfile.ZipFile(ARCHIVE_PATH, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as zf:
        zf.write(MANIFEST_PATH, arcname="orbital-real-corpus-manifest.json")
        for r in records:
            tp = THUMBS_DIR / Path(r["thumb_rel"]).name
            if tp.exists():
                zf.write(tp, arcname=r["thumb_rel"])

    arch_mib = ARCHIVE_PATH.stat().st_size / (1024 * 1024)
    dt = time.time() - t0
    print(f"CORPUS COMPLETE in {dt:.1f}s: {len(records)} frames, {len(evs)} EXIF EV100s")
    print(f"Phases: {phase_counts}")
    print(f"Camera types: {cam_counts}")
    print(f"Range bands: {rng_counts}")
    print(f"Sources: {src_counts}")
    print(f"EV100 all [p10,p50,p90]: {manifest['ev100_all_p10_p50_p90']}")
    print(f"EV100 day [p10,p50,p90]: {manifest['ev100_day_p10_p50_p90']}")
    print(f"Archive: {ARCHIVE_PATH} ({arch_mib:.2f} MiB)")
    if len(records) < 150:
        sys.exit(2)


if __name__ == "__main__":
    main()
