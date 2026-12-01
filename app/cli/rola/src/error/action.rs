use librorolala::protocol::ActionError;
use mingling::{
    macros::{buffer, import_type, r_eprintln, renderer},
    res::ResExitCode,
};
use rorolala_utils_cli_theme::{err_line, help_line};
use rust_i18n::t;

use crate::exit_codes::{
    EC_ERR_ACTION_ADDR, EC_ERR_ACTION_AUTH, EC_ERR_ACTION_CODEC, EC_ERR_ACTION_IO,
    EC_ERR_ACTION_JSON, EC_ERR_ACTION_LOCAL_FILE, EC_ERR_ACTION_MISSING_OBJECT,
    EC_ERR_ACTION_MISSING_VALUE, EC_ERR_ACTION_NO_CHANNEL, EC_ERR_ACTION_STORE,
    EC_ERR_ACTION_TRANSPORT, EC_ERR_ACTION_UNKNOWN, EC_ERR_ACTION_VALUE_TOO_LARGE,
    EC_ERR_INCOMPATIBLE_VERSION,
};

// The error is foreign to this crate, so it is imported: that is what lets `?` route it
// here from a command, and what names the entry it routes to.
import_type!(ErrorAction = librorolala::protocol::ActionError);

// What the failure is written as when a run is read rather than watched is the library's own,
// it is where the failure is known, but the registration is this program's, since that is
// where a program's types are registered. Without it the failure would be read as nothing at
// all, which is what a run asked for `--json` would print where the failure was.
::mingling::macros::structural!(ErrorAction);

/// Renders an action that could not run.
///
/// An [`ActionError`] is what the client side raises rather than something a command builds,
/// so it arrives through `?`: a command written with `routeify` sends it here instead of
/// saying what went wrong itself. Each way of failing is named in its own words and given an
/// exit code of its own, since which one it was is the whole of what a caller can act on.
#[renderer(buffer)]
pub fn render_error_action(err: ErrorAction, ec: &mut ResExitCode) {
    match err {
        ActionError::NoChannel => {
            r_eprintln!("{}", err_line!(t!("error.action.err_no_channel").trim()));
            r_eprintln!(
                "{}",
                help_line!(t!("error.action.err_no_channel_help").trim())
            );
            ec.exit_code = EC_ERR_ACTION_NO_CHANNEL;
        }
        ActionError::MissingValue => {
            r_eprintln!("{}", err_line!(t!("error.action.err_missing_value").trim()));
            r_eprintln!(
                "{}",
                help_line!(t!("error.action.err_missing_value_help").trim())
            );
            ec.exit_code = EC_ERR_ACTION_MISSING_VALUE;
        }
        ActionError::MissingObject => {
            r_eprintln!(
                "{}",
                err_line!(t!("error.action.err_missing_object").trim())
            );
            r_eprintln!(
                "{}",
                help_line!(t!("error.action.err_missing_object_help").trim())
            );
            ec.exit_code = EC_ERR_ACTION_MISSING_OBJECT;
        }
        ActionError::Store(source) => {
            r_eprintln!(
                "{}",
                err_line!(t!("error.action.err_store", reason = source).trim())
            );
            r_eprintln!("{}", help_line!(t!("error.action.err_store_help").trim()));
            ec.exit_code = EC_ERR_ACTION_STORE;
        }
        // A file this side had to read or write, which is a place rather than a peer: the words and
        // the way out are the store's own, since what a reader does about either is the same.
        ActionError::LocalFile(source) => {
            r_eprintln!(
                "{}",
                err_line!(t!("error.action.err_local_file", reason = source.to_string()).trim())
            );
            r_eprintln!(
                "{}",
                help_line!(t!("error.action.err_local_file_help").trim())
            );
            ec.exit_code = EC_ERR_ACTION_LOCAL_FILE;
        }
        ActionError::ValueTooLarge => {
            r_eprintln!(
                "{}",
                err_line!(t!("error.action.err_value_too_large").trim())
            );
            r_eprintln!(
                "{}",
                help_line!(t!("error.action.err_value_too_large_help").trim())
            );
            ec.exit_code = EC_ERR_ACTION_VALUE_TOO_LARGE;
        }
        ActionError::Io(source) => {
            r_eprintln!(
                "{}",
                err_line!(t!("error.action.err_io", reason = source.to_string()).trim())
            );
            r_eprintln!("{}", help_line!(t!("error.action.err_io_help").trim()));
            ec.exit_code = EC_ERR_ACTION_IO;
        }
        ActionError::Codec(source) => {
            r_eprintln!(
                "{}",
                err_line!(t!("error.action.err_codec", reason = source.to_string()).trim())
            );
            r_eprintln!("{}", help_line!(t!("error.action.err_codec_help").trim()));
            ec.exit_code = EC_ERR_ACTION_CODEC;
        }
        ActionError::UnknownAction(id) => {
            r_eprintln!(
                "{}",
                err_line!(t!("error.action.err_unknown_action", id = id).trim())
            );
            r_eprintln!(
                "{}",
                help_line!(t!("error.action.err_unknown_action_help").trim())
            );
            ec.exit_code = EC_ERR_ACTION_UNKNOWN;
        }
        // The one failure that is not about this exchange but about the pair making it: the
        // versions were compared before an action was named, and there was none to name.
        ActionError::NoCommonVersion { .. } => {
            r_eprintln!(
                "{}",
                err_line!(t!("error.action.err_no_common_version").trim())
            );
            r_eprintln!(
                "{}",
                help_line!(t!("error.action.err_no_common_version_help").trim())
            );
            ec.exit_code = EC_ERR_INCOMPATIBLE_VERSION;
        }
        ActionError::Json { message, .. } => {
            r_eprintln!(
                "{}",
                err_line!(t!("error.action.err_json", reason = message).trim())
            );
            r_eprintln!("{}", help_line!(t!("error.action.err_json_help").trim()));
            ec.exit_code = EC_ERR_ACTION_JSON;
        }
        ActionError::Addr(source) => {
            r_eprintln!(
                "{}",
                err_line!(t!("error.action.err_addr", target = source.target()).trim())
            );
            r_eprintln!("{}", help_line!(t!("error.action.err_addr_help").trim()));
            ec.exit_code = EC_ERR_ACTION_ADDR;
        }
        ActionError::Auth(source) => {
            r_eprintln!(
                "{}",
                err_line!(t!("error.action.err_auth", reason = source.to_string()).trim())
            );
            r_eprintln!("{}", help_line!(t!("error.action.err_auth_help").trim()));
            ec.exit_code = EC_ERR_ACTION_AUTH;
        }
        // The leg that reaches the Vault, rather than the exchange over it: what it says is a
        // sentence naming which of them failed, so it is reported as it is rather than wrapped in
        // words that would only repeat it.
        ActionError::Transport(reason) => {
            r_eprintln!(
                "{}",
                err_line!(t!("error.action.err_transport", reason = reason).trim())
            );
            r_eprintln!(
                "{}",
                help_line!(t!("error.action.err_transport_help").trim())
            );
            ec.exit_code = EC_ERR_ACTION_TRANSPORT;
        }
        // A key the other side took but cannot produce again. It is told apart from the words of
        // `MissingObject` because a reader acts on it differently, there the object was nowhere to
        // begin with, here it was written and did not land, while what a caller can do about it is
        // the same, which is why it is the same exit code rather than a subject of its own.
        ActionError::NotConfirmed(key) => {
            r_eprintln!("{}", err_line!(t!("error.action.err_not_confirmed").trim()));
            r_eprintln!(
                "{}",
                help_line!(t!("error.action.err_not_confirmed_help", key = key.as_str()).trim())
            );
            ec.exit_code = EC_ERR_ACTION_MISSING_OBJECT;
        }
    }
}
