//! The error for a full sync given two directions at once.
//!
//! `--up-only` and `--down-only` name one half each, and a run can only be one of them. The two
//! `sync-all` commands refuse the pair before they reach the Vault, so the refusal says the same
//! thing in both.

use mingling::{
    Grouped,
    macros::{buffer, r_eprintln, renderer},
    res::ResExitCode,
};
use rorolala_errors::Failure;
use rorolala_utils_cli_theme::{err_line, help_line};
use rust_i18n::t;

use crate::exit_codes::EC_ERR_SYNC_ARGUMENT;
use crate::failure::failure;

/// Error: a full sync was given both `--up-only` and `--down-only`.
#[derive(Grouped)]
pub struct ErrorSyncDirection;

impl Failure for ErrorSyncDirection {
    fn name(&self) -> &'static str {
        "error_sync_direction"
    }

    fn reason(&self) -> String {
        t!("error.direction.err_direction_both").trim().to_string()
    }
}

failure!(ErrorSyncDirection);

#[renderer(buffer)]
pub fn render_error_sync_direction(error: ErrorSyncDirection, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!(
        "{}",
        help_line!(t!("error.direction.err_direction_both_help").trim())
    );
    ec.exit_code = EC_ERR_SYNC_ARGUMENT;
}
