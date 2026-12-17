//! A path argument read as the caller wrote it.

use std::path::PathBuf;

use mingling::{macros::arg, picker::PickerArg};

// WORKAROUND: `arg-picker` picks `PathBuf` through `just_fmt::fmt_path_str`, which drops a leading
// `..` when there is nothing before it to pop (rorolala-vcs/rorolala-vcs#23). Picking the raw
// string and converting here lets the command's own `normalize` keep the whole spelling. Remove
// this once `arg-picker` or `just_fmt` preserves a leading `..`.
/// A positional path argument as the caller typed it.
pub const ARG_PATH: PickerArg<'static, String> = arg![String];

/// The path a picked argument names, without normalising it.
///
/// The command adds the run's directory and normalises the path where it reads it.
#[must_use]
pub fn raw_path(raw: String) -> PathBuf {
    PathBuf::from(raw)
}
