//! One-line English texts for `sb_status_text`.

use crate::{
    SB_ERR_ACTION_PARSE, SB_ERR_BAD_ARGUMENT, SB_ERR_BAD_HANDLE, SB_ERR_BUFFER_TOO_SMALL,
    SB_ERR_COMMAND, SB_ERR_EPISODE_ENDED, SB_ERR_NO_REFERENCE, SB_ERR_NO_TEACHER,
    SB_ERR_NOT_UTF8, SB_ERR_NULL_POINTER, SB_ERR_PANIC, SB_ERR_TABLE_FULL, SB_OK,
};

/// The text for `status` and, for the two detailed statuses, `detail`. `None` for an unknown
/// status or an out-of-range detail. `detail` is ignored for the other statuses.
pub(crate) fn status_line(status: i32, detail: i32) -> Option<&'static str> {
    Some(match status {
        SB_OK => "ok",
        SB_ERR_BAD_HANDLE => "bad handle: the handle is zero, freed or unknown",
        SB_ERR_NULL_POINTER => "null pointer: a required pointer argument is null",
        SB_ERR_BUFFER_TOO_SMALL => "buffer too small: out_len holds the length needed",
        SB_ERR_BAD_ARGUMENT => {
            "bad argument: a tier, encoding, teacher, flag or parameter is out of range"
        }
        SB_ERR_NOT_UTF8 => "not UTF-8: the action bytes are not valid UTF-8",
        SB_ERR_ACTION_PARSE => return parse_line(detail),
        SB_ERR_COMMAND => return command_line(detail),
        SB_ERR_NO_TEACHER => "no teacher: the handle was not created with the teacher flag",
        SB_ERR_NO_REFERENCE => "no reference: the reference flight is not a strict success",
        SB_ERR_PANIC => "panic: an internal failure was caught at the boundary",
        SB_ERR_TABLE_FULL => "table full: the handle table has no free slot",
        SB_ERR_EPISODE_ENDED => "episode ended: the teacher has nothing to say after the outcome",
        _ => return None,
    })
}

fn parse_line(detail: i32) -> Option<&'static str> {
    Some(match detail {
        1 => "action parse error 1: the action is empty",
        2 => "action parse error 2: the first word is neither coast nor fire",
        3 => "action parse error 3: fire has no jet pulse",
        4 => "action parse error 4: a jet pulse is not of the form jet:ticks",
        5 => "action parse error 5: the jet number is out of range",
        6 => "action parse error 6: a jet is named more than once",
        7 => "action parse error 7: the tick count is not a number",
        8 => "action parse error 8: a jet pulse has zero ticks",
        9 => "action parse error 9: the coast keyword or its tick count is missing",
        10 => "action parse error 10: text follows the coast count",
        11 => "action parse error 11: a jet pulse is not on the Ladder16 values",
        12 => "action parse error 12: the coast is not on the Ladder16 values",
        _ => return None,
    })
}

fn command_line(detail: i32) -> Option<&'static str> {
    Some(match detail {
        1 => "command error 1: the command lasts zero ticks",
        2 => "command error 2: a jet pulse is below the minimum pulse",
        3 => "command error 3: the duration overflows",
        4 => "command error 4: the command is longer than the turn cap",
        5 => "command error 5: the episode has already ended",
        _ => return None,
    })
}
