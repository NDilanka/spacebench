#!/usr/bin/env python3
"""Convert Halo SpaceBench Dock evaluate_docking.py JSONL trajectories into viewer replay JSONs.

Usage:
  # Convert selected episodes from a Halo eval JSONL into SpaceBench viewer replay JSON files:
  python3 web/scripts/convert_eval_trajectory.py \
      --input /tmp/stage_b_review/stage-b-qwen3-4b/seed0.jsonl \
      --output-dir web/public/replays \
      --episodes t1_s2008,t3_s2006,t4_s2002,t6_s2004 \
      --label "Qwen3-4B Base (Stage B)" \
      --pilot-kind llm

  # Convert a single episode to a standalone replay JSON file:
  python3 web/scripts/convert_eval_trajectory.py \
      --input eval_sft.jsonl \
      --episode t6_s2004 \
      --output sft_t6_s2004.json \
      --label "Qwen3-4B SFT"

  # Also generate matching deterministic classical / rule:4 baseline replays via SpaceBench FFI:
  python3 web/scripts/convert_eval_trajectory.py \
      --input /tmp/stage_b_review/stage-b-qwen3-4b/seed0.jsonl \
      --output-dir web/public/replays \
      --episodes t1_s2008,t3_s2006,t4_s2002,t6_s2004 \
      --with-baselines classical,rule:4 \
      --write-manifest
"""

from __future__ import annotations

import argparse
import ctypes
import json
import sys
from pathlib import Path
from typing import Any

OUTCOME_SLUGS = {
    0: "in_flight",
    1: "docked",
    2: "contact_out_of_limits",
    3: "hull_collision",
    4: "corridor_breach",
    5: "fuel_exhausted",
    6: "timeout",
}

TIER_NAMES = {
    1: "Tier 1 · Idealised Aligned",
    2: "Tier 2 · Idealised 6-DOF",
    3: "Tier 3 · Noisy 6-DOF",
    4: "Tier 4 · Stuck-On Fault",
    5: "Tier 5 · Failed-Off Jets",
    6: "Tier 6 · Orbital + Tumble",
}


def extract_turn_annotations(turn_log: list[dict[str, Any]]) -> dict[str, Any]:
    """Group rejected/invalid attempts that occurred immediately before each accepted turn."""
    accepted_notes: list[dict[str, Any]] = []
    pending_rejections: list[dict[str, Any]] = []
    for entry in turn_log:
        if entry.get("accepted"):
            note: dict[str, Any] = {}
            raw_text = entry.get("raw_text")
            if isinstance(raw_text, str) and raw_text:
                note["raw_text"] = raw_text
            if pending_rejections:
                note["rejected_before"] = pending_rejections
                pending_rejections = []
            accepted_notes.append(note)
        else:
            pending_rejections.append(
                {
                    "status": entry.get("status", "rejected"),
                    "raw_text": str(entry.get("raw_text", ""))[:240],
                    "error": entry.get("error_message") or entry.get("status"),
                }
            )
    return {
        "accepted_notes": accepted_notes,
        "trailing_rejections": pending_rejections,
    }


def convert_halo_episode(
    ep: dict[str, Any],
    meta: dict[str, Any],
    *,
    label: str | None = None,
    pilot_kind: str = "llm",
    notes: str = "",
) -> dict[str, Any]:
    """Convert one Halo evaluate_docking.py episode record into SpaceBenchReplayV1."""
    info = ep.get("info", {})
    tier = int(info.get("tier", ep.get("tier", 1)))
    seed = int(info.get("seed", ep.get("seed", 0)))
    encoding = str(info.get("encoding", meta.get("env_kwargs", {}).get("encoding", "ladder16"))).lower()
    model_name = str(meta.get("model") or ep.get("model") or "unknown-model")
    actions = [str(a) for a in info.get("executed_actions", [])]

    turn_log = info.get("turn_log") or []
    ann = extract_turn_annotations(turn_log) if turn_log else {"accepted_notes": [], "trailing_rejections": []}

    # Keep only turns that actually have rejections or differ from the canonical action text to keep JSON tiny.
    turn_events: dict[str, Any] = {}
    for idx, note in enumerate(ann["accepted_notes"]):
        rej = note.get("rejected_before")
        raw = note.get("raw_text")
        action = actions[idx] if idx < len(actions) else ""
        if rej or (raw and raw.strip() != action.strip()):
            item: dict[str, Any] = {}
            if raw and raw.strip() != action.strip():
                item["raw_text"] = raw[:240]
            if rej:
                item["rejected_before"] = rej
            turn_events[str(idx + 1)] = item

    outcome_code = int(info.get("outcome", 0))
    replay_id = f"t{tier}_s{seed}_{pilot_kind}"
    if label:
        slug = "".join(ch.lower() if ch.isalnum() else "_" for ch in label).strip("_")
        while "__" in slug:
            slug = slug.replace("__", "_")
        replay_id = f"t{tier}_s{seed}_{slug[:32]}"

    out: dict[str, Any] = {
        "schema": "spacebench.replay.v1",
        "id": replay_id,
        "label": label or model_name,
        "model": model_name,
        "pilot_kind": pilot_kind,
        "tier": tier,
        "tier_name": TIER_NAMES.get(tier, f"Tier {tier}"),
        "seed": seed,
        "encoding": encoding,
        "actions": actions,
        "summary": {
            "outcome": OUTCOME_SLUGS.get(outcome_code, "in_flight"),
            "outcome_code": outcome_code,
            "strict_success": bool(info.get("strict_success", False)),
            "turns_taken": int(info.get("turns_taken", len(actions))),
            "elapsed_ticks": int(info.get("elapsed_ticks", 0)),
            "total_impulse_n_s": float(info.get("total_impulse_n_s", 0.0)),
            "holds_completed": [bool(h) for h in info.get("holds_completed", [False, False, False])],
            "safety_violations": int(info.get("safety_violations", 0)),
            "invalid_actions": int(info.get("invalid_actions", 0)),
            "termination_reason": str(info.get("termination_reason", "")),
        },
        "expected_hashes": info.get("hashes"),
    }
    if notes:
        out["notes"] = notes
    if turn_events:
        out["turn_events"] = turn_events
    if ann["trailing_rejections"]:
        out["trailing_rejections"] = ann["trailing_rejections"]
    return out


class _SbHashes(ctypes.Structure):
    _fields_ = [
        ("config", ctypes.c_uint64),
        ("truth", ctypes.c_uint64),
        ("display", ctypes.c_uint64),
        ("command", ctypes.c_uint64),
        ("outcome", ctypes.c_uint64),
    ]


class _SbMetrics(ctypes.Structure):
    _fields_ = [
        ("elapsed_ticks", ctypes.c_uint64),
        ("total_impulse_n_s", ctypes.c_double),
        ("remaining_impulse_n_s", ctypes.c_double),
        ("turns_taken", ctypes.c_uint32),
        ("safety_violations", ctypes.c_uint32),
        ("outcome", ctypes.c_int32),
        ("holds_completed", ctypes.c_uint8 * 3),
        ("strict_success", ctypes.c_uint8),
    ]


class _SbTurn(ctypes.Structure):
    _fields_ = [
        ("elapsed_turn_ticks", ctypes.c_uint32),
        ("interrupt", ctypes.c_int32),
        ("interrupt_arg", ctypes.c_int32),
        ("outcome", ctypes.c_int32),
        ("detail", ctypes.c_int32),
    ]


def _load_ffi(lib_path: Path) -> ctypes.CDLL:
    lib = ctypes.CDLL(str(lib_path))
    lib.sb_new.argtypes = [ctypes.c_uint32, ctypes.c_uint64, ctypes.c_uint32, ctypes.POINTER(ctypes.c_uint64)]
    lib.sb_new.restype = ctypes.c_int32
    lib.sb_free.argtypes = [ctypes.c_uint64]
    lib.sb_free.restype = ctypes.c_int32
    lib.sb_teacher_action_text.argtypes = [
        ctypes.c_uint64,
        ctypes.c_uint32,
        ctypes.c_uint32,
        ctypes.c_uint32,
        ctypes.c_void_p,
        ctypes.c_size_t,
        ctypes.POINTER(ctypes.c_size_t),
    ]
    lib.sb_teacher_action_text.restype = ctypes.c_int32
    lib.sb_step_text.argtypes = [
        ctypes.c_uint64,
        ctypes.c_uint32,
        ctypes.c_char_p,
        ctypes.c_size_t,
        ctypes.POINTER(_SbTurn),
    ]
    lib.sb_step_text.restype = ctypes.c_int32
    lib.sb_metrics.argtypes = [ctypes.c_uint64, ctypes.POINTER(_SbMetrics)]
    lib.sb_metrics.restype = ctypes.c_int32
    lib.sb_hashes.argtypes = [ctypes.c_uint64, ctypes.POINTER(_SbHashes)]
    lib.sb_hashes.restype = ctypes.c_int32
    return lib


def generate_baseline_replay(
    lib: ctypes.CDLL,
    tier: int,
    seed: int,
    teacher: str,
    encoding: str = "ladder16",
    max_turns: int = 2000,
) -> dict[str, Any]:
    """Fly a deterministic SpaceBench baseline (classical or rule:4) through libspacebench_dock_ffi.so."""
    enc_code = 1 if encoding == "ladder16" else 0
    if teacher == "classical":
        t_kind, t_param = 0, 0
        label = f"Classical Pilot ({encoding})"
        pilot_kind = "classical"
    elif teacher.startswith("rule:"):
        t_kind, t_param = 1, int(teacher.split(":", 1)[1])
        label = f"Rule:{t_param} Teacher ({encoding})"
        pilot_kind = f"rule{t_param}"
    else:
        raise ValueError(f"unsupported baseline teacher: {teacher}")

    handle = ctypes.c_uint64()
    rc = lib.sb_new(tier, seed, 1, ctypes.byref(handle))
    if rc != 0:
        raise RuntimeError(f"sb_new({tier}, {seed}) failed with {rc}")

    buf = ctypes.create_string_buffer(256)
    written = ctypes.c_size_t()
    turn_info = _SbTurn()
    actions: list[str] = []

    try:
        for _ in range(max_turns):
            rc = lib.sb_teacher_action_text(handle, t_kind, t_param, enc_code, buf, len(buf), ctypes.byref(written))
            if rc == -9:  # SB_ERR_NO_REFERENCE -> fallback to classical
                rc = lib.sb_teacher_action_text(handle, 0, 0, enc_code, buf, len(buf), ctypes.byref(written))
            if rc != 0:
                raise RuntimeError(f"sb_teacher_action_text failed with {rc}")
            action = buf.raw[: written.value].decode("utf-8")
            step_rc = lib.sb_step_text(
                handle,
                enc_code,
                action.encode("utf-8"),
                len(action),
                ctypes.byref(turn_info),
            )
            if step_rc != 0:
                raise RuntimeError(f"sb_step_text({action!r}) failed with {step_rc} detail={turn_info.detail}")
            actions.append(action)
            if turn_info.outcome != 0:
                break

        metrics = _SbMetrics()
        hashes = _SbHashes()
        lib.sb_metrics(handle, ctypes.byref(metrics))
        lib.sb_hashes(handle, ctypes.byref(hashes))
    finally:
        lib.sb_free(handle)

    outcome_code = int(metrics.outcome)
    return {
        "schema": "spacebench.replay.v1",
        "id": f"t{tier}_s{seed}_{pilot_kind}",
        "label": label,
        "model": teacher,
        "pilot_kind": pilot_kind,
        "tier": tier,
        "tier_name": TIER_NAMES.get(tier, f"Tier {tier}"),
        "seed": seed,
        "encoding": encoding,
        "actions": actions,
        "summary": {
            "outcome": OUTCOME_SLUGS.get(outcome_code, "in_flight"),
            "outcome_code": outcome_code,
            "strict_success": bool(metrics.strict_success),
            "turns_taken": int(metrics.turns_taken),
            "elapsed_ticks": int(metrics.elapsed_ticks),
            "total_impulse_n_s": float(metrics.total_impulse_n_s),
            "holds_completed": [bool(metrics.holds_completed[i]) for i in range(3)],
            "safety_violations": int(metrics.safety_violations),
            "invalid_actions": 0,
            "termination_reason": f"sim_{OUTCOME_SLUGS.get(outcome_code, 'in_flight')}",
        },
        "expected_hashes": {
            "config": f"{hashes.config:016x}",
            "truth": f"{hashes.truth:016x}",
            "display": f"{hashes.display:016x}",
            "command": f"{hashes.command:016x}",
            "outcome": f"{hashes.outcome:016x}",
        },
    }


def load_halo_jsonl(path: Path) -> tuple[dict[str, Any], list[dict[str, Any]]]:
    meta: dict[str, Any] = {}
    episodes: list[dict[str, Any]] = []
    with path.open("r", encoding="utf-8") as fh:
        for line in fh:
            line = line.strip()
            if not line:
                continue
            obj = json.loads(line)
            if obj.get("type") == "meta":
                meta = obj
            elif obj.get("type") == "episode" or "info" in obj:
                episodes.append(obj)
    return meta, episodes


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Convert SpaceBench Dock Halo eval JSONL to browser replay JSON.")
    parser.add_argument("--input", required=True, help="Input Halo evaluate_docking.py trajectory JSONL file.")
    parser.add_argument("--output", default=None, help="Single output replay JSON file (requires --episode).")
    parser.add_argument("--output-dir", default=None, help="Directory to write replay JSON files.")
    parser.add_argument("--episode", default=None, help="Single episode ID to extract (e.g. t6_s2004).")
    parser.add_argument("--episodes", default=None, help="Comma-separated episode IDs (e.g. t1_s2008,t3_s2006).")
    parser.add_argument("--label", default=None, help="Human-readable pilot label for the viewer.")
    parser.add_argument("--pilot-kind", default="llm", help="Pilot category tag (llm, sft, dagger, classical, rule4).")
    parser.add_argument(
        "--with-baselines",
        default="",
        help="Comma-separated deterministic baselines to also generate per seed (e.g. classical,rule:4).",
    )
    parser.add_argument(
        "--ffi-lib",
        default=str(Path(__file__).resolve().parents[2] / "target" / "release" / "libspacebench_dock_ffi.so"),
        help="Path to libspacebench_dock_ffi.so (needed only for --with-baselines).",
    )
    parser.add_argument("--write-manifest", action="store_true", help="Write manifest.json inside --output-dir.")
    args = parser.parse_args(argv)

    in_path = Path(args.input)
    meta, episodes = load_halo_jsonl(in_path)
    by_id = {}
    for ep in episodes:
        ep_id = ep.get("id") or f"t{ep['info']['tier']}_s{ep['info']['seed']}"
        by_id[ep_id] = ep

    selected_ids: list[str]
    if args.episode:
        selected_ids = [args.episode.strip()]
    elif args.episodes:
        selected_ids = [x.strip() for x in args.episodes.split(",") if x.strip()]
    else:
        selected_ids = list(by_id.keys())

    missing = [eid for eid in selected_ids if eid not in by_id]
    if missing:
        print(f"error: episodes not found in {in_path}: {missing}", file=sys.stderr)
        return 1

    if args.output:
        if len(selected_ids) != 1:
            print("error: --output requires exactly one --episode", file=sys.stderr)
            return 2
        replay = convert_halo_episode(by_id[selected_ids[0]], meta, label=args.label, pilot_kind=args.pilot_kind)
        out_path = Path(args.output)
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_text(json.dumps(replay, separators=(",", ":")) + "\n", encoding="utf-8")
        print(f"Wrote {out_path} ({out_path.stat().st_size} bytes)")
        return 0

    if not args.output_dir:
        print("error: provide --output or --output-dir", file=sys.stderr)
        return 2

    out_dir = Path(args.output_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    baselines = [b.strip() for b in args.with_baselines.split(",") if b.strip()]
    ffi_lib = _load_ffi(Path(args.ffi_lib)) if baselines else None

    manifest_entries: list[dict[str, Any]] = []
    total_bytes = 0

    for eid in selected_ids:
        ep = by_id[eid]
        replay = convert_halo_episode(ep, meta, label=args.label, pilot_kind=args.pilot_kind)
        fname = f"{replay['id']}.json"
        fpath = out_dir / fname
        fpath.write_text(json.dumps(replay, separators=(",", ":")) + "\n", encoding="utf-8")
        sz = fpath.stat().st_size
        total_bytes += sz
        manifest_entries.append(
            {
                "id": replay["id"],
                "file": f"replays/{fname}",
                "label": replay["label"],
                "model": replay["model"],
                "pilot_kind": replay["pilot_kind"],
                "tier": replay["tier"],
                "tier_name": replay["tier_name"],
                "seed": replay["seed"],
                "encoding": replay["encoding"],
                "summary": replay["summary"],
            }
        )
        print(f"  wrote {fname:36s} {sz:7d} B  [{replay['summary']['outcome']}, {replay['summary']['turns_taken']} turns]")

        if ffi_lib is not None:
            for teacher in baselines:
                brep = generate_baseline_replay(
                    ffi_lib,
                    replay["tier"],
                    replay["seed"],
                    teacher,
                    encoding=replay["encoding"],
                )
                bfname = f"{brep['id']}.json"
                bfpath = out_dir / bfname
                bfpath.write_text(json.dumps(brep, separators=(",", ":")) + "\n", encoding="utf-8")
                bsz = bfpath.stat().st_size
                total_bytes += bsz
                manifest_entries.append(
                    {
                        "id": brep["id"],
                        "file": f"replays/{bfname}",
                        "label": brep["label"],
                        "model": brep["model"],
                        "pilot_kind": brep["pilot_kind"],
                        "tier": brep["tier"],
                        "tier_name": brep["tier_name"],
                        "seed": brep["seed"],
                        "encoding": brep["encoding"],
                        "summary": brep["summary"],
                    }
                )
                print(
                    f"  wrote {bfname:36s} {bsz:7d} B  [{brep['summary']['outcome']}, {brep['summary']['turns_taken']} turns]"
                )

    if args.write_manifest:
        # Curated default showcase pairs for 1-click Side-by-Side Comparison Mode
        presets = [
            {
                "id": "tier6-orbital-tumble",
                "title": "Tier 6 · Orbital + Tumble (Seed 2004)",
                "subtitle": "Base Qwen3-4B corridor breach vs Rule:4 strict dock on CW tumbling station",
                "tier": 6,
                "seed": 2004,
                "leftId": f"t6_s2004_{manifest_entries[-3]['id'].split('t6_s2004_')[1]}"
                if any(e["id"].startswith("t6_s2004_") for e in manifest_entries)
                else "",
                "rightId": "t6_s2004_rule4",
            },
            {
                "id": "tier4-stuck-thruster",
                "title": "Tier 4 · Stuck-On Fault (Seed 2002)",
                "subtitle": "Base Qwen3-4B blown out of corridor in 30 turns vs Classical fault recovery",
                "tier": 4,
                "seed": 2002,
                "leftId": next((e["id"] for e in manifest_entries if e["tier"] == 4 and e["pilot_kind"] == args.pilot_kind), ""),
                "rightId": "t4_s2002_classical",
            },
            {
                "id": "tier3-noisy-6dof",
                "title": "Tier 3 · Noisy 6-DOF (Seed 2006)",
                "subtitle": "Base Qwen3-4B spinning off-axis vs Rule:4 clean 3-hold docking",
                "tier": 3,
                "seed": 2006,
                "leftId": next((e["id"] for e in manifest_entries if e["tier"] == 3 and e["pilot_kind"] == args.pilot_kind), ""),
                "rightId": "t3_s2006_rule4",
            },
            {
                "id": "tier1-aligned-contact",
                "title": "Tier 1 · Idealised Aligned (Seed 2008)",
                "subtitle": "Base Qwen3-4B passive coast ContactOutOfLimits vs Rule:4 strict dock",
                "tier": 1,
                "seed": 2008,
                "leftId": next((e["id"] for e in manifest_entries if e["tier"] == 1 and e["pilot_kind"] == args.pilot_kind), ""),
                "rightId": "t1_s2008_rule4",
            },
        ]
        # Fix tier 6 leftId cleanly
        presets[0]["leftId"] = next(
            (e["id"] for e in manifest_entries if e["tier"] == 6 and e["pilot_kind"] == args.pilot_kind), ""
        )
        manifest = {
            "schema": "spacebench.manifest.v1",
            "presets": [p for p in presets if p["leftId"] and p["rightId"]],
            "replays": manifest_entries,
        }
        mpath = out_dir / "manifest.json"
        mpath.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        print(f"  wrote manifest.json ({mpath.stat().st_size} B); total bundle = {total_bytes / 1024:.1f} KiB")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
