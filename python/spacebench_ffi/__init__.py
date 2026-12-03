"""Thin ctypes wrapper over the SpaceBench Dock C ABI (library spacebench_dock_ffi).

Contract status: the structures, constants, prototypes and the Flight class below are the
contract. Every function and method that would call the library raises NotImplementedError, so
nothing here is working yet. Importing this module never loads the library.

Only the standard library is used. The file is ASCII. The constants and layouts mirror the C
header in crates/ffi/src/lib.rs.

The library path is the argument to load_library(), else the environment variable
SPACEBENCH_DOCK_LIB. If neither is given, load_library() raises SpaceBenchError.
"""

from __future__ import annotations

import ctypes

LIBRARY_ENV = "SPACEBENCH_DOCK_LIB"

ABI_VERSION = 1

# Status codes. Exact numbers are frozen in crates/ffi/src/lib.rs.
SB_OK = 0
SB_ERR_BAD_HANDLE = -1
SB_ERR_NULL_POINTER = -2
SB_ERR_BUFFER_TOO_SMALL = -3
SB_ERR_BAD_ARGUMENT = -4
SB_ERR_NOT_UTF8 = -5
SB_ERR_ACTION_PARSE = -6
SB_ERR_COMMAND = -7
SB_ERR_NO_TEACHER = -8
SB_ERR_NO_REFERENCE = -9
SB_ERR_PANIC = -10
SB_ERR_TABLE_FULL = -11
SB_ERR_EPISODE_ENDED = -12

MAX_HANDLES = 65536

FLAG_TEACHER = 1

ENCODING_TICKS = 0
ENCODING_LADDER16 = 1

TEACHER_CLASSICAL = 0
TEACHER_COAST_RULE = 1
TEACHER_BUDGET_ORACLE = 2


class SbHashes(ctypes.Structure):
    """Mirror of the C struct SbHashes: the five canonical hashes, as unsigned 64-bit integers."""

    _fields_ = [
        ("config", ctypes.c_uint64),
        ("truth", ctypes.c_uint64),
        ("display", ctypes.c_uint64),
        ("command", ctypes.c_uint64),
        ("outcome", ctypes.c_uint64),
    ]


class SbMetrics(ctypes.Structure):
    """Mirror of the C struct SbMetrics, read by Flight.metrics()."""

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


class SbTurn(ctypes.Structure):
    """Mirror of the C struct SbTurn, written by Flight.step()."""

    _fields_ = [
        ("elapsed_turn_ticks", ctypes.c_uint32),
        ("interrupt", ctypes.c_int32),
        ("interrupt_arg", ctypes.c_int32),
        ("outcome", ctypes.c_int32),
        ("detail", ctypes.c_int32),
    ]


class SpaceBenchError(Exception):
    """A non-OK status from the library.

    The attribute status is the SB_ERR_* code. For SB_ERR_ACTION_PARSE and SB_ERR_COMMAND, the
    attribute detail is the SbTurn.detail number described in crates/ffi/src/lib.rs. Otherwise
    detail is None. The attribute message is the text of sb_status_text, or "" if none was read.
    """

    def __init__(self, status: int, detail: int | None = None, message: str = "") -> None:
        super().__init__(status, detail, message)
        self.status = status
        self.detail = detail
        self.message = message


# Prototypes that load_library() applies to the loaded library: (name, argtypes, restype).
PROTOTYPES = (
    ("sb_abi_version", (), ctypes.c_uint32),
    (
        "sb_new",
        (ctypes.c_uint32, ctypes.c_uint64, ctypes.c_uint32,
         ctypes.POINTER(ctypes.c_uint64)),
        ctypes.c_int32,
    ),
    ("sb_free", (ctypes.c_uint64,), ctypes.c_int32),
    ("sb_clone", (ctypes.c_uint64, ctypes.POINTER(ctypes.c_uint64)), ctypes.c_int32),
    (
        "sb_brief_text",
        (ctypes.c_uint64, ctypes.c_uint32, ctypes.c_void_p, ctypes.c_size_t,
         ctypes.POINTER(ctypes.c_size_t)),
        ctypes.c_int32,
    ),
    (
        "sb_display_text",
        (ctypes.c_uint64, ctypes.c_void_p, ctypes.c_size_t, ctypes.POINTER(ctypes.c_size_t)),
        ctypes.c_int32,
    ),
    (
        "sb_step_text",
        (ctypes.c_uint64, ctypes.c_uint32, ctypes.c_char_p, ctypes.c_size_t,
         ctypes.POINTER(SbTurn)),
        ctypes.c_int32,
    ),
    ("sb_metrics", (ctypes.c_uint64, ctypes.POINTER(SbMetrics)), ctypes.c_int32),
    ("sb_hashes", (ctypes.c_uint64, ctypes.POINTER(SbHashes)), ctypes.c_int32),
    (
        "sb_teacher_action_text",
        (ctypes.c_uint64, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p,
         ctypes.c_size_t, ctypes.POINTER(ctypes.c_size_t)),
        ctypes.c_int32,
    ),
    (
        "sb_status_text",
        (ctypes.c_int32, ctypes.c_int32, ctypes.c_void_p, ctypes.c_size_t,
         ctypes.POINTER(ctypes.c_size_t)),
        ctypes.c_int32,
    ),
)


def load_library(path: str | None = None) -> ctypes.CDLL:
    """Loads the shared library, checks ABI_VERSION, and applies PROTOTYPES.

    Raises SpaceBenchError if no path is given and SPACEBENCH_DOCK_LIB is unset, or if the
    library reports a different ABI version.
    """
    raise NotImplementedError("contract only: load_library is not implemented")


class Flight:
    """One live episode in the shared library, owned through its handle.

    Use one thread at a time per Flight. Different Flight objects may be used from different
    threads. close() frees the handle, and a second close() does nothing.
    """

    def __init__(
        self,
        tier: int,
        seed: int,
        *,
        teacher: bool = False,
        lib: ctypes.CDLL | None = None,
    ) -> None:
        """Creates the episode for tier 1 to 6 and seed. teacher=True sets FLAG_TEACHER.

        Raises SpaceBenchError on a non-OK status.
        """
        raise NotImplementedError("contract only: Flight.__init__ is not implemented")

    def brief(self, encoding: int = ENCODING_TICKS) -> str:
        """Returns the brief text, with the action grammar in the given encoding."""
        raise NotImplementedError("contract only: Flight.brief is not implemented")

    def display(self) -> str:
        """Returns the current display text, the text of Episode::observe."""
        raise NotImplementedError("contract only: Flight.display is not implemented")

    def step(self, action: str, encoding: int = ENCODING_TICKS) -> SbTurn:
        """Steps the episode with one action line and returns the turn.

        The action is encoded as UTF-8. A rejected action raises SpaceBenchError with status
        SB_ERR_ACTION_PARSE or SB_ERR_COMMAND and the detail number. A rejected action advances
        nothing.
        """
        raise NotImplementedError("contract only: Flight.step is not implemented")

    def metrics(self) -> SbMetrics:
        """Returns the metrics of the episode so far."""
        raise NotImplementedError("contract only: Flight.metrics is not implemented")

    def hashes(self) -> SbHashes:
        """Returns the five canonical hashes of the episode so far."""
        raise NotImplementedError("contract only: Flight.hashes is not implemented")

    def teacher_action(
        self,
        teacher: int,
        param: int = 0,
        encoding: int = ENCODING_TICKS,
    ) -> str:
        """Returns the action text of the teacher's command for the current turn.

        teacher is one of TEACHER_CLASSICAL, TEACHER_COAST_RULE or TEACHER_BUDGET_ORACLE, and param
        is as described in crates/ffi/src/lib.rs. Requires teacher=True in the constructor. After
        the terminal outcome it raises SpaceBenchError with status SB_ERR_EPISODE_ENDED.
        """
        raise NotImplementedError("contract only: Flight.teacher_action is not implemented")

    def clone(self) -> Flight:
        """Returns a new, independent Flight with the same state."""
        raise NotImplementedError("contract only: Flight.clone is not implemented")

    def close(self) -> None:
        """Frees the handle. Calling it again does nothing."""
        raise NotImplementedError("contract only: Flight.close is not implemented")
