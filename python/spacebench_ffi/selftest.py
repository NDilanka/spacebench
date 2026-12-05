#!/usr/bin/env python3
"""Self-test of the spacebench_ffi wrapper against one built library.

Usage: python3 python/spacebench_ffi/selftest.py PATH_TO_LIBRARY

Prints one PASS or FAIL line per check, one INFO line for timing (not a gate), and a SUMMARY
line. The exit status is 0 only if every check passes. Standard library only. The file is ASCII.
"""

import ctypes
import os
import sys
import threading
import time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), os.pardir))

import spacebench_ffi as sb  # imported after the sys.path line above

MAX_TURNS = 8000

# Pinned classical-teacher flights at seed 0, one per tier:
# (elapsed ticks, turns, config, truth, display, command, outcome), hashes as 16 hex digits.
PINS = {
    1: (85529, 332, "7f3a9208632078b5", "f8b75dc385d9d9e0", "99a1ad9c44fed90e",
        "c0c4d7890b4dc09a", "7998f479f37da269"),
    2: (88764, 347, "14543565e542a8df", "bbd5555ee3aee67f", "283f4adc73773783",
        "bf0b55def95b7d12", "cac6759d411314e4"),
    3: (89276, 349, "85121f646b69a479", "ed1d715a8dbbb40b", "fe9ca6c15401ee03",
        "763a5a6f01b91a56", "d83e19c13ae3d0cb"),
    4: (87930, 360, "2e39aa2bafbcb172", "ccc1e44a26d068d8", "1b77036fb0013ca0",
        "fb16e91521c6c500", "bcd8f340537da331"),
    5: (90876, 358, "eb5479a1c641c89c", "98be11f7ad49e4f8", "c52e09485a1e5207",
        "1b9560ac17d36613", "84db01d8ffed216f"),
    6: (95373, 415, "a0609fb41265648d", "fef658d54898e6b3", "17abe8b625560741",
        "150595d26c2569e9", "0116e82ef7078dbd"),
}


def hash_hex(hashes):
    """Returns the five hashes of an SbHashes as 16-digit hex strings, in struct order."""
    return tuple(f"{getattr(hashes, name):016x}"
                 for name in ("config", "truth", "display", "command", "outcome"))


def match_pin(tier, metrics, hashes):
    """Raises AssertionError unless the flight's ticks, turns and hashes equal the pins."""
    ticks, turns, *pinned = PINS[tier]
    got = (metrics.elapsed_ticks, metrics.turns_taken, *hash_hex(hashes))
    want = (ticks, turns, *pinned)
    if got != want:
        raise AssertionError(f"got {got}, pinned {want}")
    return f"{ticks} ticks, {turns} turns"


def run_to_end(flight, encoding=sb.ENCODING_TICKS):
    """Steps a flight with the classical teacher until the terminal outcome; returns metrics."""
    for _ in range(MAX_TURNS):
        action = flight.teacher_action(sb.TEACHER_CLASSICAL, encoding=encoding)
        flight.step(action, encoding=encoding)
        metrics = flight.metrics()
        if metrics.outcome != 0:
            return metrics
    raise RuntimeError(f"no terminal outcome after {MAX_TURNS} turns")


def fly(lib, tier):
    """Flies seed 0 of one tier with the classical teacher; returns (metrics, hashes)."""
    flight = sb.Flight(tier, 0, teacher=True, lib=lib)
    try:
        metrics = run_to_end(flight)
        return metrics, flight.hashes()
    finally:
        flight.close()


def main(argv):
    if len(argv) != 2:
        print("usage: selftest.py PATH_TO_LIBRARY", file=sys.stderr)
        return 2
    path = argv[1]
    results = []

    def check(name, body):
        try:
            note = body()
        except Exception as exc:  # each failure is reported, then the run goes on
            results.append(False)
            print(f"FAIL {name}: {type(exc).__name__}: {exc}", flush=True)
            return
        results.append(True)
        print(f"PASS {name}" + (f": {note}" if note else ""), flush=True)

    try:
        lib = sb.load_library(path)
    except Exception as exc:
        print(f"FAIL load {path}: {type(exc).__name__}: {exc}", flush=True)
        return 1

    def abi_version():
        version = lib.sb_abi_version()
        if version != sb.ABI_VERSION:
            raise AssertionError(f"library reports {version}")
        return f"ABI {version}"

    def no_path_raises():
        saved = os.environ.pop(sb.LIBRARY_ENV, None)
        try:
            sb.load_library()
        except sb.SpaceBenchError as exc:
            return f"status {exc.status}: {exc.message}"
        finally:
            if saved is not None:
                os.environ[sb.LIBRARY_ENV] = saved
        raise AssertionError("load_library() with no path and no environment variable returned")

    def missing_file_raises():
        missing = os.path.join(os.path.dirname(os.path.abspath(path)), "no-such-dir", "none.so")
        try:
            sb.load_library(missing)
        except OSError as exc:
            return type(exc).__name__
        raise AssertionError("loading a missing file did not raise OSError")

    def text_is_ascii():
        flight = sb.Flight(1, 0, lib=lib)
        try:
            brief = flight.brief()
            brief_ladder = flight.brief(sb.ENCODING_LADDER16)
            display = flight.display()
        finally:
            flight.close()
        for name, text in (("brief", brief), ("brief ladder16", brief_ladder), ("display", display)):
            if not text or any(ord(ch) > 127 for ch in text):
                raise AssertionError(f"{name} is empty or not ASCII")
        lines = display.splitlines()
        if len(lines) != 15:
            raise AssertionError(f"display has {len(lines)} lines, expected 15")
        return f"brief {len(brief)} chars, ladder16 brief {len(brief_ladder)} chars, display 15 lines"

    def bad_action_raises():
        flight = sb.Flight(1, 0, lib=lib)
        try:
            before = bytes(flight.hashes())
            try:
                flight.step("bogus")
            except sb.SpaceBenchError as exc:
                if exc.status != sb.SB_ERR_ACTION_PARSE:
                    raise AssertionError(f"status {exc.status}, expected -6") from exc
                if not isinstance(exc.detail, int) or not 1 <= exc.detail <= 12:
                    raise AssertionError(f"detail {exc.detail!r} is out of range") from exc
                if not exc.message:
                    raise AssertionError("no message text")
                note = f"status {exc.status}, detail {exc.detail}: {exc.message}"
            else:
                raise AssertionError("step('bogus') did not raise")
            if bytes(flight.hashes()) != before or flight.metrics().turns_taken != 0:
                raise AssertionError("a rejected action changed the flight")
            return note
        finally:
            flight.close()

    def clone_is_independent():
        a = sb.Flight(2, 0, teacher=True, lib=lib)
        b = a.clone()
        try:
            start = bytes(a.hashes())
            if start != bytes(b.hashes()):
                raise AssertionError("clone differs at the start")
            ta = a.teacher_action(sb.TEACHER_CLASSICAL)
            tb = b.teacher_action(sb.TEACHER_CLASSICAL)
            if ta != tb:
                raise AssertionError(f"clone gives a different action: {ta!r} vs {tb!r}")
            b.step(tb)
            if bytes(a.hashes()) != start or a.metrics().turns_taken != 0:
                raise AssertionError("stepping the clone changed the original")
            if bytes(b.hashes()) == start:
                raise AssertionError("stepping the clone changed nothing")
            a.step(ta)
            if bytes(a.hashes()) != bytes(b.hashes()):
                raise AssertionError("the two handles disagree after the same turn")
            return f"first action {ta!r}"
        finally:
            a.close()
            b.close()

    def close_then_use():
        flight = sb.Flight(1, 0, lib=lib)
        flight.close()
        flight.close()
        try:
            flight.display()
        except sb.SpaceBenchError as exc:
            if exc.status != sb.SB_ERR_BAD_HANDLE:
                raise AssertionError(f"status {exc.status}, expected -1") from exc
            return f"second close did nothing; use after close: status {exc.status}: {exc.message}"
        raise AssertionError("display after close did not raise")

    def teacher_needs_flag():
        flight = sb.Flight(1, 0, lib=lib)
        try:
            flight.teacher_action(sb.TEACHER_CLASSICAL)
        except sb.SpaceBenchError as exc:
            if exc.status != sb.SB_ERR_NO_TEACHER:
                raise AssertionError(f"status {exc.status}, expected -8") from exc
            return f"status {exc.status}: {exc.message}"
        finally:
            flight.close()
        raise AssertionError("teacher_action without the flag did not raise")

    def teacher_after_end():
        flight = sb.Flight(1, 0, teacher=True, lib=lib)
        try:
            run_to_end(flight)
            try:
                flight.teacher_action(sb.TEACHER_CLASSICAL)
            except sb.SpaceBenchError as exc:
                if exc.status != sb.SB_ERR_EPISODE_ENDED:
                    raise AssertionError(f"status {exc.status}, expected -12") from exc
                return f"status {exc.status}: {exc.message}"
            raise AssertionError("teacher_action after the outcome did not raise")
        finally:
            flight.close()

    def ladder16_flight():
        flight = sb.Flight(1, 0, teacher=True, lib=lib)
        try:
            metrics = run_to_end(flight, sb.ENCODING_LADDER16)
        finally:
            flight.close()
        return f"outcome {metrics.outcome} after {metrics.turns_taken} turns (no pin)"

    def threads_fly_to_pins():
        tiers = (1, 2, 3, 4)
        out = {}
        errors = []

        def work(tier):
            try:
                out[tier] = fly(lib, tier)
            except Exception as exc:
                errors.append(f"tier {tier}: {type(exc).__name__}: {exc}")

        workers = [threading.Thread(target=work, args=(tier,)) for tier in tiers]
        for worker in workers:
            worker.start()
        for worker in workers:
            worker.join()
        if errors:
            raise AssertionError("; ".join(errors))
        for tier in tiers:
            match_pin(tier, *out[tier])
        return "tiers 1 to 4, one thread each"

    def struct_layout():
        expect = {
            sb.SbHashes: (40, {"config": 0, "truth": 8, "display": 16,
                               "command": 24, "outcome": 32}),
            sb.SbMetrics: (40, {"elapsed_ticks": 0, "total_impulse_n_s": 8,
                                "remaining_impulse_n_s": 16, "turns_taken": 24,
                                "safety_violations": 28, "outcome": 32,
                                "holds_completed": 36, "strict_success": 39}),
            sb.SbTurn: (20, {"elapsed_turn_ticks": 0, "interrupt": 4, "interrupt_arg": 8,
                             "outcome": 12, "detail": 16}),
        }
        for cls, (size, offsets) in expect.items():
            if ctypes.sizeof(cls) != size:
                raise AssertionError(f"{cls.__name__} is {ctypes.sizeof(cls)} bytes, expected {size}")
            for field, offset in offsets.items():
                actual = getattr(cls, field).offset
                if actual != offset:
                    raise AssertionError(f"{cls.__name__}.{field} at {actual}, expected {offset}")
        return "sizes 40, 40, 20; offsets as in the C header"

    check("abi version", abi_version)
    check("no path and no environment variable raises SpaceBenchError", no_path_raises)
    check("missing library file raises OSError", missing_file_raises)
    for tier in range(1, 7):
        check(f"tier {tier} seed 0 classical teacher ends at the pins",
              lambda tier=tier: match_pin(tier, *fly(lib, tier)))
    check("brief and display are ASCII text, display has 15 lines", text_is_ascii)
    check("rejected action raises with status, detail and message; nothing advances",
          bad_action_raises)
    check("clone is independent and starts equal", clone_is_independent)
    check("second close does nothing; use after close gives SB_ERR_BAD_HANDLE", close_then_use)
    check("teacher_action without the flag gives SB_ERR_NO_TEACHER", teacher_needs_flag)
    check("teacher_action after the outcome gives SB_ERR_EPISODE_ENDED", teacher_after_end)
    check("tier 1 classical teacher with the ladder16 encoding reaches an outcome", ladder16_flight)
    check("four Python threads fly tiers 1 to 4 to their pins", threads_fly_to_pins)
    check("struct sizes and offsets match the C header", struct_layout)

    started = time.perf_counter()
    metrics, _ = fly(lib, 1)
    elapsed = time.perf_counter() - started
    print(f"INFO timing: tier 1 seed 0 flight, {metrics.turns_taken} turns in {elapsed:.3f} s, "
          f"{metrics.turns_taken / elapsed:.0f} turns per second, Python loop included (not a gate)",
          flush=True)

    passed = sum(results)
    print(f"SUMMARY {passed} of {len(results)} checks passed", flush=True)
    return 0 if passed == len(results) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
