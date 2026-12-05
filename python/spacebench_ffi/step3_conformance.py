"""Black-box conformance for the ctypes wrapper and the release shared library."""

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import sys

# This script is invoked directly, not as a module. Keep the working tree clean.
sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from spacebench_ffi import Flight, SpaceBenchError, load_library


PINS = (
    (85529, 332, "7f3a9208632078b5 f8b75dc385d9d9e0 99a1ad9c44fed90e c0c4d7890b4dc09a 7998f479f37da269"),
    (88764, 347, "14543565e542a8df bbd5555ee3aee67f 283f4adc73773783 bf0b55def95b7d12 cac6759d411314e4"),
    (89276, 349, "85121f646b69a479 ed1d715a8dbbb40b fe9ca6c15401ee03 763a5a6f01b91a56 d83e19c13ae3d0cb"),
    (87930, 360, "2e39aa2bafbcb172 ccc1e44a26d068d8 1b77036fb0013ca0 fb16e91521c6c500 bcd8f340537da331"),
    (90876, 358, "eb5479a1c641c89c 98be11f7ad49e4f8 c52e09485a1e5207 1b9560ac17d36613 84db01d8ffed216f"),
    (95373, 415, "a0609fb41265648d fef658d54898e6b3 17abe8b625560741 150595d26c2569e9 0116e82ef7078dbd"),
)


def error(call, status, detail=None, *, has_status_text=True):
    try:
        call()
    except SpaceBenchError as exc:
        assert (exc.status, exc.detail) == (status, detail), repr(exc)
        if has_status_text:
            assert exc.message and exc.message.isascii() and "\n" not in exc.message
    else:
        raise AssertionError(f"expected status {status}, detail {detail}")


def hashes(flight):
    h = flight.hashes()
    return " ".join(
        f"{getattr(h, name):016x}"
        for name in ("config", "truth", "display", "command", "outcome")
    )


def assert_display(flight, tick):
    display = flight.display()
    names = (
        "tick range_m lateral_m closing_m_s lateral_vel_m_s attitude_deg rel_rate_deg_s "
        "gyro_deg_s hill impulse_left_n_s holds zone corridor_margin_m last_turn alarm"
    ).split()
    assert display.isascii() and display.endswith("\n")
    assert [line.split()[0] for line in display.splitlines()] == names
    assert display.startswith(f"tick {tick} ")
    return display


def wrapper_errors_and_cloning(lib):
    error(lambda: Flight(7, 0, lib=lib), -4)
    subject = Flight(2, 0, teacher=True, lib=lib)
    no_teacher = Flight(2, 0, lib=lib)
    try:
        for encoding in (0, 1):
            brief = subject.brief(encoding)
            assert brief.isascii() and brief.startswith("version 1\n")
            assert brief.endswith("\n") and "seed" not in brief
        assert subject.brief(0) != subject.brief(1)
        snapshot = hashes(subject), assert_display(subject, 0)
        assert subject.metrics().turns_taken == 0
        error(lambda: subject.step("fire 0:7:1 coast 10"), -6, 7)
        error(lambda: subject.step("coast 0"), -7, 1)
        error(lambda: subject.step("coast 1", 1), -6, 12)
        error(lambda: subject.step("\ud800"), -5)
        error(lambda: subject.step("coast 1", 2), -4)
        error(lambda: subject.teacher_action(1, 0), -4)
        error(lambda: no_teacher.teacher_action(0), -8)
        assert (hashes(subject), subject.display()) == snapshot
        assert subject.teacher_action(0) == subject.teacher_action(0, (1 << 32) - 1)
        twin = subject.clone()
        try:
            assert hashes(twin) == snapshot[0]
            assert twin.teacher_action(0) == subject.teacher_action(0)
            with ThreadPoolExecutor(max_workers=2) as pool:
                longer = pool.submit(subject.step, "coast 31")
                shorter = pool.submit(twin.step, "coast 23")
                assert longer.result().elapsed_turn_ticks == 31
                assert shorter.result().elapsed_turn_ticks == 23
            assert_display(subject, 31)
            assert_display(twin, 23)
            assert hashes(subject) != hashes(twin)
        finally:
            twin.close()
    finally:
        no_teacher.close()
        subject.close()
        subject.close()
    error(subject.display, -1)
    print("PASS Python wrapper: text, errors, cached teacher, clone, threads, close")


def pinned_flight(lib, tier, pin):
    ticks, turns, expected_hashes = pin
    flight = Flight(tier, 0, teacher=True, lib=lib)
    try:
        elapsed = 0
        for turn_index in range(turns):
            assert_display(flight, elapsed)
            turn = flight.step(flight.teacher_action(0))
            elapsed += turn.elapsed_turn_ticks
            assert turn.outcome == (1 if turn_index == turns - 1 else 0)
        m = flight.metrics()
        assert (m.elapsed_ticks, m.turns_taken) == (ticks, turns)
        assert elapsed == ticks
        assert (m.outcome, m.strict_success, m.safety_violations) == (1, 1, 0)
        assert list(m.holds_completed) == [1, 1, 1]
        actual = hashes(flight)
        assert actual == expected_hashes, (tier, actual, expected_hashes)
        error(lambda: flight.teacher_action(0), -12)
        error(lambda: flight.step("coast 1"), -7, 5)
        assert hashes(flight) == actual
        print(f"PASS Python tier {tier}: ticks={ticks} turns={turns} hashes={actual}")
    finally:
        flight.close()


def main():
    if len(sys.argv) != 2:
        raise SystemExit("usage: step3_conformance.py PATH_TO_RELEASE_LIBRARY")
    lib = load_library(sys.argv[1])
    assert lib.sb_abi_version() == 1
    wrapper_errors_and_cloning(lib)
    for tier, pin in enumerate(PINS, 1):
        pinned_flight(lib, tier, pin)


if __name__ == "__main__":
    main()
