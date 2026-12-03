//! Canonical text form of the SpaceBench Dock brief, display and action, and the parser from
//! action text to `Command`.
//!
//! Contract status: signatures, types, constants and doc comments only. Every function body is
//! `todo!()`, so nothing in this crate is working yet.
//!
//! Classical, model and human pilots all read and write this text. Rendering writes into a
//! `core::fmt::Write`, and nothing allocates. The crate is `no_std` with no heap and
//! `#![forbid(unsafe_code)]`. Logarithms go through the pinned `libm`. Text is ASCII.

#![no_std]
#![forbid(unsafe_code)]

pub mod action;
pub mod brief;
pub mod display;

pub use action::{
    ActionEncoding, ActionParseError, ActionRenderError, COAST_LADDER16, ON_LADDER16,
    describe_action_parse_error, describe_command_error, parse_action, project_to_ladder16,
    render_action,
};
pub use brief::render_brief;
pub use display::{
    DisplayParseError, DisplayRenderError, FieldCause, MAX_FIXED_INTEGER, PrecisionError,
    parse_display, render_display,
};

/// Version of this text form, written into the brief text and into replay headers.
pub const TEXT_VERSION: u32 = 1;
