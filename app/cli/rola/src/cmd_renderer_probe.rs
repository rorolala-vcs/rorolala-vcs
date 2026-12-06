//! `rola renderer-probe`: fabricated data drawn by the CLI's own renderers.
//!
//! Available only in a development build. The commands exist to look at drawings that would
//! otherwise need a Workspace, a Vault and an index to produce, so each builds a result by hand and
//! gives it to the renderer that already owns its shape. `TYPE` chooses which shape is drawn.

// `#[chain]` hands the state to the handler by value, which is how a command's parsed arguments are
// passed on; each handler below reads one field out of it.
#![allow(clippy::needless_pass_by_value)]

use mingling::{
    Grouped, Suggest,
    consts::UNMATCHED,
    macros::{
        arg, buffer, chain, command, completion, dispatcher, help, metadata, r_eprintln, renderer,
        suggest,
    },
    metadata::Description,
    picker::{EntryPicker, value::Flag},
    res::ResExitCode,
};
use rorolala_utils_cli_theme::{err_line, help_line, trd};
use rust_i18n::t;

use crate::Next;
use crate::exit_codes::{EC_HELP, EC_UNKNOWN_COMMAND};
use crate::vcs_index::cmd_vcs_index_lookback::{
    ARG_MAX_MESSAGE_LENGTH, ARG_NO_CREATOR, ARG_NO_MESSAGE, ARG_NO_SOURCE, ResLookback,
};

/// The first word every renderer probe is reached by.
pub const NODE: &str = "renderer-probe";

/// Result: a renderer probe was asked of a build that does not carry the probes.
#[derive(Grouped)]
pub struct ResultRendererProbeUnavailable;

/// Says that the renderer probes belong to a development build.
fn say_unavailable(ec: &mut ResExitCode) {
    eprintln!("{}", err_line!(t!("renderer_probe.unavailable").trim()));
    eprintln!(
        "{}",
        help_line!(t!("renderer_probe.unavailable_help").trim())
    );
    ec.exit_code = EC_UNKNOWN_COMMAND;
}

#[renderer(buffer)]
pub fn render_result_renderer_probe_unavailable(
    _: ResultRendererProbeUnavailable,
    ec: &mut ResExitCode,
) {
    say_unavailable(ec);
}

dispatcher!("renderer-probe", EntryRendererProbe);

#[help(buffer)]
pub fn help_renderer_probe(_: EntryRendererProbe, ec: &mut ResExitCode) {
    if cfg!(feature = "develop") {
        r_eprintln!(
            "{}",
            trd!(crate::help::render(&t!("renderer_probe.help"), "rola")).trim()
        );
        ec.exit_code = EC_HELP;
    } else {
        say_unavailable(ec);
    }
}

#[metadata(EntryRendererProbe)]
pub fn desc_renderer_probe() -> Description {
    t!("renderer_probe.description").to_string().into()
}

/// Answers a run that named the namespace without one of its words.
#[chain]
pub fn handle_renderer_probe(_: EntryRendererProbe) -> Next {
    if !cfg!(feature = "develop") {
        return ResultRendererProbeUnavailable.into();
    }

    ResultRendererProbeHelp.into()
}

/// Result: what the namespace holds was asked for.
#[derive(Grouped)]
pub struct ResultRendererProbeHelp;

#[renderer(buffer)]
pub fn render_result_renderer_probe_help(_: ResultRendererProbeHelp, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("renderer_probe.help"), "rola")).trim()
    );
    ec.exit_code = EC_HELP;
}

#[help(buffer)]
pub fn help_renderer_probe_status_workspace(
    _: EntryRendererProbeStatusWorkspace,
    ec: &mut ResExitCode,
) {
    if cfg!(feature = "develop") {
        r_eprintln!(
            "{}",
            trd!(crate::help::render(
                &t!("renderer_probe.status_workspace.help"),
                "rola renderer-probe"
            ))
            .trim()
        );
        ec.exit_code = EC_HELP;
    } else {
        say_unavailable(ec);
    }
}

#[metadata(EntryRendererProbeStatusWorkspace)]
pub fn desc_renderer_probe_status_workspace() -> Description {
    t!("renderer_probe.status_workspace.description")
        .to_string()
        .into()
}

#[completion(EntryRendererProbeStatusWorkspace)]
pub fn complete_renderer_probe_status_workspace() -> Suggest {
    suggest!()
}

/// Draws a fabricated workspace status through the real renderer
///
/// `TYPE` picks the canned case. A number the cases do not name draws case 0.
#[command(node = "renderer-probe.status-workspace", entry = EntryRendererProbeStatusWorkspace)]
pub fn renderer_probe_status_workspace(args: EntryRendererProbeStatusWorkspace) -> Next {
    if !cfg!(feature = "develop") {
        return ResultRendererProbeUnavailable.into();
    }

    let picked = args.pick(arg![Option<String>]).pick(&UNMATCHED).to_result();
    let (kind, unmatched) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };

    if let Some(next) = crate::unmatched::refused(&unmatched, "renderer-probe status-workspace") {
        return next;
    }

    StateRendererProbeStatusWorkspace {
        kind: kind.and_then(|kind| kind.parse().ok()).unwrap_or(0),
    }
    .into()
}

/// The case `rola renderer-probe status-workspace` was asked to draw.
#[derive(Grouped)]
pub struct StateRendererProbeStatusWorkspace {
    /// The case number.
    kind: usize,
}

#[chain]
pub fn handle_renderer_probe_status_workspace(state: StateRendererProbeStatusWorkspace) -> Next {
    let StateRendererProbeStatusWorkspace { kind } = state;

    crate::cmd_status::probe_status_workspace(kind).into()
}

#[help(buffer)]
pub fn help_renderer_probe_status_file(_: EntryRendererProbeStatusFile, ec: &mut ResExitCode) {
    if cfg!(feature = "develop") {
        r_eprintln!(
            "{}",
            trd!(crate::help::render(
                &t!("renderer_probe.status_file.help"),
                "rola renderer-probe"
            ))
            .trim()
        );
        ec.exit_code = EC_HELP;
    } else {
        say_unavailable(ec);
    }
}

#[metadata(EntryRendererProbeStatusFile)]
pub fn desc_renderer_probe_status_file() -> Description {
    t!("renderer_probe.status_file.description")
        .to_string()
        .into()
}

#[completion(EntryRendererProbeStatusFile)]
pub fn complete_renderer_probe_status_file() -> Suggest {
    suggest!()
}

/// Draws a fabricated file chain through the real renderer
///
/// `TYPE` picks the canned case. A number the cases do not name draws case 0.
#[command(node = "renderer-probe.status-file", entry = EntryRendererProbeStatusFile)]
pub fn renderer_probe_status_file(
    args: EntryRendererProbeStatusFile,
    lookback: &mut ResLookback,
) -> Next {
    if !cfg!(feature = "develop") {
        return ResultRendererProbeUnavailable.into();
    }

    let picked = args
        .pick(ARG_NO_SOURCE)
        .pick(ARG_NO_MESSAGE)
        .pick(ARG_NO_CREATOR)
        .pick(ARG_MAX_MESSAGE_LENGTH)
        .pick(arg![Option<String>])
        .pick(&UNMATCHED)
        .to_result();
    let (no_source, no_message, no_creator, max_message_length, kind, unmatched) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };

    if let Some(next) = crate::unmatched::refused(&unmatched, "renderer-probe status-file") {
        return next;
    }

    lookback.asked(
        no_source,
        no_message,
        no_creator,
        max_message_length,
        Flag::Inactive,
    );

    StateRendererProbeStatusFile {
        kind: kind.and_then(|kind| kind.parse().ok()).unwrap_or(0),
    }
    .into()
}

/// The case `rola renderer-probe status-file` was asked to draw.
#[derive(Grouped)]
pub struct StateRendererProbeStatusFile {
    /// The case number.
    kind: usize,
}

#[chain]
pub fn handle_renderer_probe_status_file(state: StateRendererProbeStatusFile) -> Next {
    let StateRendererProbeStatusFile { kind } = state;

    crate::vcs_index::cmd_vcs_index_lookback::probe_status_file(kind).into()
}

#[help(buffer)]
pub fn help_renderer_probe_status_tree(_: EntryRendererProbeStatusTree, ec: &mut ResExitCode) {
    if cfg!(feature = "develop") {
        r_eprintln!(
            "{}",
            trd!(crate::help::render(
                &t!("renderer_probe.status_tree.help"),
                "rola renderer-probe"
            ))
            .trim()
        );
        ec.exit_code = EC_HELP;
    } else {
        say_unavailable(ec);
    }
}

#[metadata(EntryRendererProbeStatusTree)]
pub fn desc_renderer_probe_status_tree() -> Description {
    t!("renderer_probe.status_tree.description")
        .to_string()
        .into()
}

#[completion(EntryRendererProbeStatusTree)]
pub fn complete_renderer_probe_status_tree() -> Suggest {
    suggest!()
}

/// Draws a fabricated tree status through the real renderer
///
/// `TYPE` picks the canned case. A number the cases do not name draws case 0.
#[command(node = "renderer-probe.status-tree", entry = EntryRendererProbeStatusTree)]
pub fn renderer_probe_status_tree(args: EntryRendererProbeStatusTree) -> Next {
    if !cfg!(feature = "develop") {
        return ResultRendererProbeUnavailable.into();
    }

    let picked = args.pick(arg![Option<String>]).pick(&UNMATCHED).to_result();
    let (kind, unmatched) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };

    if let Some(next) = crate::unmatched::refused(&unmatched, "renderer-probe status-tree") {
        return next;
    }

    StateRendererProbeStatusTree {
        kind: kind.and_then(|kind| kind.parse().ok()).unwrap_or(0),
    }
    .into()
}

/// The case `rola renderer-probe status-tree` was asked to draw.
#[derive(Grouped)]
pub struct StateRendererProbeStatusTree {
    /// The case number.
    kind: usize,
}

#[chain]
pub fn handle_renderer_probe_status_tree(state: StateRendererProbeStatusTree) -> Next {
    let StateRendererProbeStatusTree { kind } = state;

    crate::cmd_status::probe_status_tree(kind).into()
}

#[help(buffer)]
pub fn help_renderer_probe_opslog(_: EntryRendererProbeOpslog, ec: &mut ResExitCode) {
    if cfg!(feature = "develop") {
        r_eprintln!(
            "{}",
            trd!(crate::help::render(
                &t!("renderer_probe.opslog.help"),
                "rola renderer-probe"
            ))
            .trim()
        );
        ec.exit_code = EC_HELP;
    } else {
        say_unavailable(ec);
    }
}

#[metadata(EntryRendererProbeOpslog)]
pub fn desc_renderer_probe_opslog() -> Description {
    t!("renderer_probe.opslog.description").to_string().into()
}

#[completion(EntryRendererProbeOpslog)]
pub fn complete_renderer_probe_opslog() -> Suggest {
    suggest!()
}

/// Draws a fabricated operation log through the real renderer
///
/// `TYPE` picks the canned case. A number the cases do not name draws case 0.
#[command(node = "renderer-probe.opslog", entry = EntryRendererProbeOpslog)]
pub fn renderer_probe_opslog(args: EntryRendererProbeOpslog) -> Next {
    if !cfg!(feature = "develop") {
        return ResultRendererProbeUnavailable.into();
    }

    let picked = args.pick(arg![Option<String>]).pick(&UNMATCHED).to_result();
    let (kind, unmatched) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };

    if let Some(next) = crate::unmatched::refused(&unmatched, "renderer-probe opslog") {
        return next;
    }

    StateRendererProbeOpslog {
        kind: kind.and_then(|kind| kind.parse().ok()).unwrap_or(0),
    }
    .into()
}

/// The case `rola renderer-probe opslog` was asked to draw.
#[derive(Grouped)]
pub struct StateRendererProbeOpslog {
    /// The case number.
    kind: usize,
}

#[chain]
pub fn handle_renderer_probe_opslog(state: StateRendererProbeOpslog) -> Next {
    let StateRendererProbeOpslog { kind } = state;

    crate::cmd_opslog::probe_opslog(kind).into()
}
