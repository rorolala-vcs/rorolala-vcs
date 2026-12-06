//! The `rola support` command: what this build can read, and what the place it runs in states.
//!
//! A run that fails on a version this build does not read is asked what the two versions are, so
//! this answers both in one place: the actions this build answers to and the model versions of the
//! stores and Layouts it writes, then what the Workspace or the Vault the run stands in states for
//! itself. Nothing is opened and nothing is reached: a daemon is not asked, and a Layout this build
//! would refuse is reported as the version it states rather than failing the run.
//!
//! `rola support` is the command a person reads and a script calls, and the two sections of its
//! output are the two things that can disagree. The first is fixed when the build is made, the
//! second is read from the directory the run is in.

use std::path::Path;

use librorolala::APIS;
use librorolala::layout::{LAYOUT_MODEL_VERSION, stated_version};
use librorolala::storage::{RorolalaStorage, STORAGE_MODEL_VERSION};
use mingling::{
    Grouped, LazyRes, ShellContext, StructuralData, Suggest,
    consts::UNMATCHED,
    macros::{
        buffer, chain, command, completion, help, metadata, r_eprintln, r_println, renderer,
        routeify, suggest,
    },
    metadata::Description,
    picker::EntryPicker,
    res::ResExitCode,
};
use rorolala_cli_setups::{ResVault, ResWorkspace};
use rorolala_errors::Failure;
use rorolala_utils_cli_theme::{Cell, Column, Table, err_line, help_line, trd};
use rorolala_utils_location::Locate as _;
use rust_i18n::t;
use serde::Serialize;

use crate::Next;
use crate::exit_codes::{EC_ERR_CONFIG_UNREADABLE, EC_ERR_INCOMPATIBLE_VERSION, EC_HELP};
use crate::failure::failure;
use crate::table;

#[help(buffer)]
pub fn help_support(_: EntrySupport, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("support.help"), "rola")).trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntrySupport)]
pub fn desc_support() -> Description {
    t!("support.description").to_string().into()
}

/// Completes what `rola support` can be given next.
///
/// The command names no argument of its own, so there is nothing to answer.
#[completion(EntrySupport)]
pub fn complete_support(_ctx: ShellContext) -> Suggest {
    suggest!()
}

/// Shows what this build can read, and what the place it runs in states
///
/// The protocol section is the actions this build answers to, by id. The two version lines are the
/// newest model versions this build reads, and a place whose own versions are above them is one this
/// build cannot read.
#[command(node = "support", entry = EntrySupport)]
pub fn support(args: EntrySupport) -> Next {
    // The command names nothing, so a word it was given is one it does not have.
    let picked = args.pick(&UNMATCHED).to_result();
    let unmatched = match picked {
        Ok(unmatched) => unmatched,
        Err(next) => return next,
    };

    if let Some(next) = crate::unmatched::refused(&unmatched, "support") {
        return next;
    }

    StateSupport.into()
}

/// The state `rola support` starts in: it names nothing.
#[derive(Grouped)]
pub struct StateSupport;

#[chain(routeify)]
pub fn handle_support(
    _: StateSupport,
    workspace: &mut LazyRes<ResWorkspace>,
    vault: &mut LazyRes<ResVault>,
    ec: &mut ResExitCode,
) -> Next {
    let result = gather(workspace.get_ref(), vault.get_ref())?;

    // A version this build does not read is the one thing a caller branches on here, and it is the
    // same thing whether the run is drawn or read as data, so the status is set here rather than
    // only where it is drawn.
    let (storage, layout) = above_this_build(&result);
    if storage || layout {
        ec.exit_code = EC_ERR_INCOMPATIBLE_VERSION;
    }

    result.into()
}

/// Result: what this build is, and what the place the run stands in states.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultSupport {
    /// Every action this build answers to, by id.
    protocol: Vec<SupportedAction>,
    /// The newest model version of a store this build reads.
    storage_max_version: u16,
    /// The newest model version of a Layout this build reads.
    layout_max_version: u16,
    /// The Workspace and the Vault the run stands in, in that order.
    places: Vec<SupportedPlace>,
}

/// One action this build answers to.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct SupportedAction {
    /// The id the action is reached by.
    id: u16,
    /// The API the action is one version of.
    api: String,
    /// Which version of that API the action is.
    version: u16,
}

/// What one place states about the versions it is written in.
#[derive(Clone, Grouped, StructuralData, Serialize)]
pub struct SupportedPlace {
    /// Which kind of place it is, `WORKSPACE` or `VAULT`.
    kind: String,
    /// The root of the place, as the run reaches it.
    path: String,
    /// The model version the place's store states.
    storage_version: u16,
    /// The model version the place's Layout states.
    layout_version: u16,
}

/// What this build is, and what the place the run stands in states.
///
/// # Errors
///
/// Returns [`ErrorSupportUnreadable`] when a place's store or Layout states a version that cannot be
/// read.
fn gather(
    workspace: &ResWorkspace,
    vault: &ResVault,
) -> Result<ResultSupport, ErrorSupportUnreadable> {
    let mut protocol: Vec<SupportedAction> = APIS
        .iter()
        .map(|(api, version, id)| SupportedAction {
            id: *id,
            api: (*api).to_owned(),
            version: *version,
        })
        .collect();
    // The table is laid out by name, since that is how the API is chosen; a reader of this list
    // wants the ids in the order a slot can be looked up in.
    protocol.sort_by_key(|action| action.id);

    let mut places = Vec::new();
    if let Some(workspace) = workspace.as_ref() {
        places.push(place(
            "WORKSPACE",
            workspace.get_root(),
            workspace.get_current_rola_storage(),
            &workspace.layout_dir(),
        )?);
    }
    if let Some(vault) = vault.as_ref() {
        places.push(place(
            "VAULT",
            vault.get_root(),
            vault.get_current_rola_storage(),
            &vault.layout_dir(),
        )?);
    }

    Ok(ResultSupport {
        protocol,
        storage_max_version: STORAGE_MODEL_VERSION,
        layout_max_version: LAYOUT_MODEL_VERSION,
        places,
    })
}

/// What `root` states, reading the store and the Layout without opening either.
///
/// A store that is not there is read as the version this build would make it in, since that is what
/// a write into it would produce. A Layout that is not there is read the same way by
/// [`stated_version`], so the two lines always say what a reader would find after a run that writes.
///
/// # Errors
///
/// Returns [`ErrorSupportUnreadable`] when either version is stated and cannot be read.
fn place(
    kind: &str,
    root: &Path,
    storage: Option<RorolalaStorage>,
    layout_dir: &Path,
) -> Result<SupportedPlace, ErrorSupportUnreadable> {
    let storage_version = match storage {
        Some(store) => store
            .model_version()
            .map_err(|error| ErrorSupportUnreadable::new(error.to_string()))?,
        None => STORAGE_MODEL_VERSION,
    };
    let layout_version = stated_version(layout_dir)
        .map_err(|error| ErrorSupportUnreadable::new(error.to_string()))?;

    Ok(SupportedPlace {
        kind: kind.to_owned(),
        path: root.to_string_lossy().into_owned(),
        storage_version,
        layout_version,
    })
}

/// Whether a store and a Layout above what this build reads were found: storage, then layout.
fn above_this_build(result: &ResultSupport) -> (bool, bool) {
    (
        result
            .places
            .iter()
            .any(|place| place.storage_version > STORAGE_MODEL_VERSION),
        result
            .places
            .iter()
            .any(|place| place.layout_version > LAYOUT_MODEL_VERSION),
    )
}

/// One version as a place's line draws it: the number, and whether this build reads it.
///
/// The two `max` values are passed rather than read here because the store and the Layout count
/// their versions apart, and a line that named the wrong one would say the run supports something it
/// does not.
fn supported_line(version: u16, max: u16) -> String {
    if version <= max {
        format!("{version}, {}", t!("support.supported").trim())
    } else {
        format!("{version}, {}", t!("support.unsupported", max = max).trim())
    }
}

#[renderer(buffer)]
pub fn render_result_support(result: ResultSupport, ec: &mut ResExitCode) {
    let mut protocol = Table::new([
        Column::auto(t!("common.table.id")),
        Column::auto(t!("common.table.api")),
    ]);

    for action in &result.protocol {
        protocol.row([
            table::muted(&format!("{:04}", action.id)),
            Cell::text(&action.api),
        ]);
    }

    r_println!("{}:", t!("support.protocol").trim());
    r_println!("{}", protocol.render());

    r_println!("");
    r_println!(
        "{}: {}",
        t!("support.storage_max_version").trim(),
        result.storage_max_version
    );
    r_println!(
        "{}: {}",
        t!("support.layout_max_version").trim(),
        result.layout_max_version
    );

    for place in &result.places {
        r_println!("");
        r_println!("{}: {}", place.kind, place.path);
        r_println!(
            "  {}: {}",
            t!("support.storage_version").trim(),
            supported_line(place.storage_version, result.storage_max_version)
        );
        r_println!(
            "  {}: {}",
            t!("support.layout_version").trim(),
            supported_line(place.layout_version, result.layout_max_version)
        );
    }

    let (storage, layout) = above_this_build(&result);
    if storage {
        r_println!(
            "{}: {}",
            t!("support.hint").trim(),
            t!("support.hint_storage").trim()
        );
    }
    if layout {
        r_println!(
            "{}: {}",
            t!("support.hint").trim(),
            t!("support.hint_layout").trim()
        );
    }

    if storage || layout {
        ec.exit_code = EC_ERR_INCOMPATIBLE_VERSION;
    }
}

/// Error: what a place states about the versions it is written in cannot be read.
#[derive(Grouped)]
pub struct ErrorSupportUnreadable {
    /// What the read failed with, in the library's own words.
    reason: String,
}

impl ErrorSupportUnreadable {
    /// The failure, about what the read said.
    fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

impl Failure for ErrorSupportUnreadable {
    fn name(&self) -> &'static str {
        "error_support_unreadable"
    }

    fn reason(&self) -> String {
        t!("support.err_unreadable", reason = self.reason)
            .trim()
            .to_string()
    }
}

failure!(ErrorSupportUnreadable);

#[renderer(buffer)]
pub fn render_error_support_unreadable(error: ErrorSupportUnreadable, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("support.err_unreadable_help").trim()));
    ec.exit_code = EC_ERR_CONFIG_UNREADABLE;
}

#[cfg(test)]
mod tests {
    use super::{ResultSupport, SupportedAction, SupportedPlace, above_this_build, supported_line};
    use librorolala::layout::LAYOUT_MODEL_VERSION;
    use librorolala::storage::STORAGE_MODEL_VERSION;

    /// A reading with one place at the versions it is handed.
    fn reading(storage: u16, layout: u16) -> ResultSupport {
        ResultSupport {
            protocol: vec![SupportedAction {
                id: 0,
                api: "handshake".to_owned(),
                version: 1,
            }],
            storage_max_version: STORAGE_MODEL_VERSION,
            layout_max_version: LAYOUT_MODEL_VERSION,
            places: vec![SupportedPlace {
                kind: "WORKSPACE".to_owned(),
                path: "/w".to_owned(),
                storage_version: storage,
                layout_version: layout,
            }],
        }
    }

    #[test]
    fn a_version_this_build_reads_is_drawn_as_supported() {
        let line = supported_line(STORAGE_MODEL_VERSION, STORAGE_MODEL_VERSION);

        assert!(
            line.starts_with(&STORAGE_MODEL_VERSION.to_string()),
            "{line}"
        );
        assert!(line.ends_with("supported"), "{line}");
    }

    #[test]
    fn a_version_above_this_build_is_drawn_with_what_it_reads() {
        let line = supported_line(STORAGE_MODEL_VERSION + 1, STORAGE_MODEL_VERSION);

        assert!(
            line.contains(&format!("up to {STORAGE_MODEL_VERSION}")),
            "{line}"
        );
    }

    #[test]
    fn each_version_is_judged_against_its_own_ceiling() {
        let storage = above_this_build(&reading(STORAGE_MODEL_VERSION + 1, LAYOUT_MODEL_VERSION));
        assert_eq!(storage, (true, false));

        let layout = above_this_build(&reading(STORAGE_MODEL_VERSION, LAYOUT_MODEL_VERSION + 1));
        assert_eq!(layout, (false, true));
    }

    #[test]
    fn a_place_at_both_versions_this_build_reads_asks_for_no_hint() {
        assert_eq!(
            above_this_build(&reading(STORAGE_MODEL_VERSION, LAYOUT_MODEL_VERSION)),
            (false, false)
        );
    }
}
