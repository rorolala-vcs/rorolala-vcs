//! The `rola vcs-index` namespace: the version control index, read and written.
//!
//! The index holds four kinds of object (a Variant and a Version, a Creator and a Message) under
//! the hashes they are named by, and every command here speaks in those hashes: what a listing
//! prints is a hash to hand to another command, and what a write prints is the hash of what it
//! stored.
//!
//! Each command is a module of its own beside this one, see the `cmd_vcs_index_*` files, so that
//! adding one is adding a file rather than reshaping this one. What stands here is what they share:
//! the failures any of them can reach for, the hash of what a write stored, and the little that
//! reading a hash and driving the index takes.

pub mod cmd_vcs_index_can_retrack_offline;
pub mod cmd_vcs_index_create_rootver;
pub mod cmd_vcs_index_lookback;
pub mod cmd_vcs_index_ls_remote_str;
pub mod cmd_vcs_index_ls_remote_variants;
pub mod cmd_vcs_index_ls_remote_versions;
pub mod cmd_vcs_index_ls_str;
pub mod cmd_vcs_index_ls_variants;
pub mod cmd_vcs_index_ls_versions;
pub mod cmd_vcs_index_my_creator_hash;
pub mod cmd_vcs_index_print_rootver;
pub mod cmd_vcs_index_read;
pub mod cmd_vcs_index_read_remote;
pub mod cmd_vcs_index_search_source;
pub mod cmd_vcs_index_sync_all;
pub mod cmd_vcs_index_write_creator;
pub mod cmd_vcs_index_write_msg;
pub mod cmd_vcs_index_write_variant;
pub mod cmd_vcs_index_write_version;

use std::str::FromStr as _;

use librorolala::auth::Account;
use librorolala::daemon::{
    ListRemoteIndexRequest, ReadRemoteIndexRequest, action_list_remote_index_async,
    action_read_remote_index_async,
};
use librorolala::layout::{Layout, LayoutPath};
use librorolala::protocol::ActionError;
use librorolala::status::Target;
use librorolala::storage::{Key, ShortHash};
use librorolala::vcs::{VCSIndex, VCSIndexKind, VCSIndexObject};
use librorolala::workspace::Workspace;
use mingling::{
    Grouped, StructuralData,
    macros::{buffer, chain, dispatcher, help, metadata, r_eprintln, r_print, r_println, renderer},
    metadata::Description,
    res::ResExitCode,
};
use rorolala_errors::Failure;
use rorolala_utils_cli_theme::{Colorize as _, err_line, help_line, trd};
use rorolala_utils_progress::Progress;
use rust_i18n::t;
use serde::Serialize;

use crate::Next;
use crate::complete::{IndexObject, index_keys};
use crate::exit_codes::{
    EC_ERR_FORMAT, EC_ERR_NO_REMOTE_VAULT, EC_ERR_VCS_INDEX_ARGUMENT, EC_ERR_VCS_INDEX_NO_INDEX,
    EC_ERR_VCS_INDEX_NOT_FOUND, EC_ERR_VCS_INDEX_READ, EC_ERR_VCS_INDEX_WRITE, EC_HELP,
};
use crate::failure::failure;
use crate::format::ResFormat;
use crate::hash::{HashMiss, resolve};

/// How a listing of hashes is drawn when no template is named.
///
/// One hash a line, which is what the `ls-*` commands have always printed. The hashes are the one
/// field of the result, `string_hashes`, the same name `--json` writes them by.
pub const DEFAULT_FORMAT_HASHES: &str = "{{ string_hashes }}";

/// How a single hash is drawn when no template is named.
///
/// The one line the command has always printed, and the one field of the result: `hash`.
pub const DEFAULT_FORMAT_HASH: &str = "{{ hash }}";

dispatcher!("vcs-index", EntryVcsIndex);

#[help(buffer)]
pub fn help_vcs_index(_: EntryVcsIndex, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("vcs_index.help"), "rola")).trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryVcsIndex)]
pub fn desc_vcs_index() -> Description {
    t!("vcs_index.cmd_vcs_index_description").to_string().into()
}

/// Names what `vcs-index` holds.
///
/// A command the namespace has is matched before this is reached, so what arrives here is a run
/// that named none of them, or one it does not have. Either is a question about the namespace
/// rather than about a command of it, and both are answered the way [`help_vcs_index`] answers.
#[chain]
pub fn handle_vcs_index(_: EntryVcsIndex) -> Next {
    ResultVcsIndexHelp.into()
}

/// Result: what `vcs-index` holds was named.
///
/// The same answer [`help_vcs_index`] gives, since a run that reached `vcs-index` with nothing and
/// a run that asked it for help are asking the same thing.
#[derive(Grouped)]
pub struct ResultVcsIndexHelp;

#[renderer(buffer)]
pub fn render_result_vcs_index_help(_: ResultVcsIndexHelp, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(&t!("vcs_index.help"), "rola")).trim()
    );
    ec.exit_code = EC_HELP;
}

/// The hash as the hex a listing prints and a write answers with.
pub fn hex(digest: &[u8; 32]) -> String {
    Key::new(*digest).hex()
}

/// The `(store:..)` and, when it is a merge, `(join:..)` a variant is listed with.
///
/// What a variant points at, the storage entry its content sits in, and what it merges in are
/// both hashes the reader may want next, so both are named beside the variant itself.
pub fn variant_tail(storage: &[u8; 32], join: Option<&[u8; 32]>) -> String {
    let mut tail = String::new();

    for (label, hash) in [("store", Some(storage)), ("join", join)] {
        let Some(hash) = hash else {
            continue;
        };

        tail.push(' ');
        tail.push_str(
            &format!("({label}:{})", hex(hash))
                .bright_yellow()
                .bold()
                .to_string(),
        );
    }

    tail
}

/// The hash `text` names, or the failure for a word that names no one.
///
/// A whole hash is taken as it is, whether or not the index holds it: a write records hashes it
/// was never asked to check. Only the head of one is resolved, and then among `candidates`.
pub fn hash_of(
    text: &str,
    candidates: impl FnOnce() -> Vec<Key>,
) -> Result<Key, ErrorVcsIndexHash> {
    resolve(text, candidates).map_err(|miss| ErrorVcsIndexHash {
        hash: text.to_owned(),
        miss,
    })
}

/// What `word` names: an object of the index, or an entry of the Layout being worked in.
///
/// A word written as hex is a key, a whole one or the head of one, and anything else is a path. The
/// two cannot be told apart by looking at them alone: a path written entirely in hex digits is read
/// as a key, which is the price of one argument list carrying both.
///
/// # Errors
///
/// Renders [`ErrorVcsIndexHash`] when a word written as a hash names no one object,
/// [`ErrorVcsIndexTarget`] when a word names no Layout entry or a key that is neither a variant nor
/// a version, and [`ErrorVcsIndexRead`] when the index cannot say what a key holds.
pub fn target_of(
    word: &str,
    layout: &Layout,
    index: &VCSIndex,
    runtime: &tokio::runtime::Runtime,
) -> Result<Target, Next> {
    if let Ok(key) = Key::from_str(word) {
        return classified(key, index, runtime);
    }

    // A head of a hash is resolved among what the index holds. A word too short to be one, or one
    // with a character that is not a hex digit, is a path.
    if ShortHash::new(word).is_ok() {
        let key = match resolve(word, || index_keys(Some(index), IndexObject::Any)) {
            Ok(key) => key,
            Err(miss) => {
                return Err(ErrorVcsIndexHash {
                    hash: word.to_owned(),
                    miss,
                }
                .into());
            }
        };

        return classified(key, index, runtime);
    }

    let path = LayoutPath::new(word).map_err(|_| {
        let next: Next = ErrorVcsIndexTarget {
            target: word.to_owned(),
        }
        .into();

        next
    })?;

    if layout.id_of(&path).is_none() {
        return Err(ErrorVcsIndexTarget {
            target: word.to_owned(),
        }
        .into());
    }

    Ok(Target::Entry(path))
}

/// The target a key names, from what the index holds under it.
fn classified(
    key: Key,
    index: &VCSIndex,
    runtime: &tokio::runtime::Runtime,
) -> Result<Target, Next> {
    let kind = runtime.block_on(index.kind_of(&key)).map_err(|error| {
        let next: Next = ErrorVcsIndexRead {
            cause: error.to_string(),
        }
        .into();

        next
    })?;

    Ok(match kind {
        Some(VCSIndexKind::Variant) => Target::Variant(key),
        Some(VCSIndexKind::Version) => Target::Version(key),
        // A whole key the index does not hold is still a target: whether its content is here is
        // what the reading answers, and that reading is what the run asked for.
        None => Target::Unknown(key),
        Some(_) => {
            return Err(ErrorVcsIndexTarget { target: key.hex() }.into());
        }
    })
}

/// The runtime a command drives the index with, or the failure to make one.
pub fn runtime() -> Result<tokio::runtime::Runtime, ErrorVcsIndexRead> {
    tokio::runtime::Runtime::new().map_err(|error| ErrorVcsIndexRead {
        cause: error.to_string(),
    })
}

/// Rebuilds the inverse index from the objects `index` holds
///
/// A write leaves the records describing an index that is one object older than the one now there,
/// so rebuilding them is what `--rebuild` asks a write to do besides writing. It is done
/// deliberately rather than by the index itself: the records are derived data, and a run that does
/// not ask for them kept in step pays nothing for them.
pub fn rebuild_inverse_index(index: &VCSIndex) -> Result<(), ErrorVcsIndexWrite> {
    let runtime = tokio::runtime::Runtime::new().map_err(|error| ErrorVcsIndexWrite {
        cause: error.to_string(),
    })?;
    let inverse = librorolala::inverse_index::InverseIndex::at(index.clone());

    runtime
        .block_on(inverse.rebuild())
        .map(|_report| ())
        .map_err(|error| ErrorVcsIndexWrite {
            cause: error.reason(),
        })
}

/// Rebuilds the inverse index of the Vault or Workspace the run is inside
///
/// The counterpart of [`rebuild_inverse_index`] for a command that
/// works through a Workspace rather than an index it holds: the index is the one the run's own
/// directory is inside, found the way every other command finds it.
pub fn rebuild_inverse_index_here() -> Result<(), ErrorVcsIndexWrite> {
    let cwd = std::env::current_dir().map_err(|error| ErrorVcsIndexWrite {
        cause: error.to_string(),
    })?;
    let Some(inverse) = librorolala::inverse_index::InverseIndex::locate(&cwd) else {
        return Err(ErrorVcsIndexWrite {
            cause: "this run is nowhere a version control index is".to_owned(),
        });
    };

    let runtime = tokio::runtime::Runtime::new().map_err(|error| ErrorVcsIndexWrite {
        cause: error.to_string(),
    })?;

    runtime
        .block_on(inverse.rebuild())
        .map(|_report| ())
        .map_err(|error| ErrorVcsIndexWrite {
            cause: error.reason(),
        })
}

/// Error: the run is nowhere an index is.
#[derive(Grouped)]
pub struct ErrorVcsIndexNoIndex;

impl Failure for ErrorVcsIndexNoIndex {
    fn name(&self) -> &'static str {
        "error_vcs_index_no_index"
    }

    fn reason(&self) -> String {
        t!("vcs_index_ls_str.err_no_index").trim().to_string()
    }
}

failure!(ErrorVcsIndexNoIndex);

#[renderer(buffer)]
pub fn render_error_vcs_index_no_index(error: ErrorVcsIndexNoIndex, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!(
        "{}",
        help_line!(t!("vcs_index_ls_str.err_no_index_help").trim())
    );
    ec.exit_code = EC_ERR_VCS_INDEX_NO_INDEX;
}

/// Error: the index could not be read.
#[derive(Grouped)]
pub struct ErrorVcsIndexRead {
    /// Why the index would not read.
    cause: String,
}

impl ErrorVcsIndexRead {
    /// The failure of an index that would not read, for `cause`.
    #[must_use]
    pub fn new(cause: String) -> Self {
        Self { cause }
    }
}

impl Failure for ErrorVcsIndexRead {
    fn name(&self) -> &'static str {
        "error_vcs_index_read"
    }

    fn reason(&self) -> String {
        t!("vcs_index_ls_str.err_read", reason = self.cause)
            .trim()
            .to_string()
    }
}

failure!(ErrorVcsIndexRead);

#[renderer(buffer)]
pub fn render_error_vcs_index_read(error: ErrorVcsIndexRead, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!(
        "{}",
        help_line!(t!("vcs_index_ls_str.err_read_help").trim())
    );
    ec.exit_code = EC_ERR_VCS_INDEX_READ;
}

/// Error: the index could not be written.
#[derive(Grouped)]
pub struct ErrorVcsIndexWrite {
    /// Why the index would not write.
    cause: String,
}

impl Failure for ErrorVcsIndexWrite {
    fn name(&self) -> &'static str {
        "error_vcs_index_write"
    }

    fn reason(&self) -> String {
        t!("vcs_index.err_write", reason = self.cause)
            .trim()
            .to_string()
    }
}

failure!(ErrorVcsIndexWrite);

#[renderer(buffer)]
pub fn render_error_vcs_index_write(error: ErrorVcsIndexWrite, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("vcs_index.err_write_help").trim()));
    ec.exit_code = EC_ERR_VCS_INDEX_WRITE;
}

/// Error: an argument the command needs was not given.
#[derive(Grouped)]
pub struct ErrorVcsIndexArgument {
    /// The argument that was missing.
    argument: String,
}

impl Failure for ErrorVcsIndexArgument {
    fn name(&self) -> &'static str {
        "error_vcs_index_argument"
    }

    fn reason(&self) -> String {
        t!("vcs_index.err_argument", argument = self.argument)
            .trim()
            .to_string()
    }
}

failure!(ErrorVcsIndexArgument);

#[renderer(buffer)]
pub fn render_error_vcs_index_argument(error: ErrorVcsIndexArgument, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("vcs_index.err_argument_help").trim()));
    ec.exit_code = EC_ERR_VCS_INDEX_ARGUMENT;
}

/// Error: an argument does not read as a hash, or names no one object.
#[derive(Grouped)]
pub struct ErrorVcsIndexHash {
    /// What was given instead of a hash.
    hash: String,
    /// Why it named no one hash.
    miss: HashMiss,
}

impl Failure for ErrorVcsIndexHash {
    fn name(&self) -> &'static str {
        "error_vcs_index_hash"
    }

    fn reason(&self) -> String {
        self.miss.reason(&self.hash, || {
            t!("vcs_index.err_bad_hash", hash = self.hash)
                .trim()
                .to_string()
        })
    }
}

failure!(ErrorVcsIndexHash);

#[renderer(buffer)]
pub fn render_error_vcs_index_hash(error: ErrorVcsIndexHash, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    let malformed = t!("vcs_index.err_bad_hash_help").trim().to_string();
    r_eprintln!("{}", help_line!(error.miss.help(&malformed)));
    ec.exit_code = EC_ERR_VCS_INDEX_ARGUMENT;
}

/// Error: what was asked for is not in the index.
///
/// One object is named and it is not there. It is told apart from [`ErrorVcsIndexRead`], which is a
/// read that could not be finished: this is one that was finished, and had nothing to answer.
#[derive(Grouped)]
pub struct ErrorVcsIndexNotFound {
    /// What was looked for, as hex.
    hash: String,
}

impl Failure for ErrorVcsIndexNotFound {
    fn name(&self) -> &'static str {
        "error_vcs_index_not_found"
    }

    fn reason(&self) -> String {
        t!("vcs_index.err_not_found", hash = self.hash)
            .trim()
            .to_string()
    }
}

failure!(ErrorVcsIndexNotFound);

#[renderer(buffer)]
pub fn render_error_vcs_index_not_found(error: ErrorVcsIndexNotFound, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("vcs_index.err_not_found_help").trim()));
    ec.exit_code = EC_ERR_VCS_INDEX_NOT_FOUND;
}

/// Error: a word names no object this run can check.
///
/// It is told apart from [`ErrorVcsIndexNotFound`], which is an object the index was asked about
/// and does not hold: this is a word that names neither a key nor a path of the Layout being worked
/// in, so nothing was asked.
#[derive(Grouped)]
pub struct ErrorVcsIndexTarget {
    /// The word, as it was written.
    target: String,
}

impl Failure for ErrorVcsIndexTarget {
    fn name(&self) -> &'static str {
        "error_vcs_index_target"
    }

    fn reason(&self) -> String {
        t!("vcs_index.err_target", target = self.target)
            .trim()
            .to_string()
    }
}

failure!(ErrorVcsIndexTarget);

#[renderer(buffer)]
pub fn render_error_vcs_index_target(error: ErrorVcsIndexTarget, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(error.reason()));
    r_eprintln!("{}", help_line!(t!("vcs_index.err_target_help").trim()));
    ec.exit_code = EC_ERR_VCS_INDEX_ARGUMENT;
}

/// Error: the Workspace has bound no Vault a search could ask.
///
/// A search asks every Vault the Workspace knows, and a Workspace that knows none has nowhere to
/// ask: the answer would be "no Vault holds it" about a set of no Vaults, which is not an answer.
#[derive(Grouped)]
pub struct ErrorVcsIndexNoVault;

impl Failure for ErrorVcsIndexNoVault {
    fn name(&self) -> &'static str {
        "error_vcs_index_no_vault"
    }

    fn reason(&self) -> String {
        t!("vcs_index.err_no_vault").trim().to_string()
    }
}

failure!(ErrorVcsIndexNoVault);

#[renderer(buffer)]
pub fn render_error_vcs_index_no_vault(_error: ErrorVcsIndexNoVault, ec: &mut ResExitCode) {
    r_eprintln!("{}", err_line!(t!("vcs_index.err_no_vault").trim()));
    r_eprintln!("{}", help_line!(t!("vcs_index.err_no_vault_help").trim()));
    ec.exit_code = EC_ERR_NO_REMOTE_VAULT;
}

/// Result: the hash of what was written.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultVcsIndexHash {
    /// The hash, as hex.
    hash: String,
}

#[renderer(buffer)]
pub fn render_result_vcs_index_hash(
    result: ResultVcsIndexHash,
    format: &ResFormat,
    ec: &mut ResExitCode,
) {
    if format.is_structured() {
        return mingling::RenderResult::default();
    }

    if let Some(drawn) = format.drawn() {
        match drawn {
            Ok(text) => r_print!("{text}"),
            Err(error) => {
                r_eprintln!(
                    "{}",
                    err_line!(t!("format.err_format", reason = error).trim())
                );
                ec.exit_code = EC_ERR_FORMAT;
            }
        }
    } else {
        r_println!("{}", result.hash);
    }
}

/// Result: the hashes a listing named.
///
/// A remote listing names hashes and nothing else, what each one holds is read with
/// `rola vcs-index read-remote`, so the same result answers every one of them, and a hash read
/// here is one to hand straight on. The field is the same one
/// [`ls-str`](crate::vcs_index::cmd_vcs_index_ls_str) writes, since what is held is the same thing:
/// a list of hashes, each as hex.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultHashes {
    /// The hashes, as hex.
    pub(crate) string_hashes: Vec<String>,
}

#[renderer(buffer)]
pub fn render_result_vcs_index_hashes(
    result: ResultHashes,
    format: &ResFormat,
    ec: &mut ResExitCode,
) {
    if format.is_structured() {
        return mingling::RenderResult::default();
    }

    if let Some(drawn) = format.drawn() {
        match drawn {
            Ok(text) => r_print!("{text}"),
            Err(error) => {
                r_eprintln!(
                    "{}",
                    err_line!(t!("format.err_format", reason = error).trim())
                );
                ec.exit_code = EC_ERR_FORMAT;
            }
        }
    } else {
        for hash in &result.string_hashes {
            r_println!("{hash}");
        }
    }
}

/// The hashes a listing printed, one a line.
pub fn keys_of(listing: &str) -> Vec<String> {
    listing
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Lists what the other end's index holds, by the kind `which` names.
///
/// It is the requesting half of [`ActionListRemoteIndex`](librorolala::daemon::ActionListRemoteIndex):
/// the Vault is asked and answers, and nothing but the listing moves. What comes back is named the
/// way the local `ls-*` names it, one hash a line.
///
/// # Errors
///
/// Returns an [`ActionError`] when the exchange fails or the runtime cannot be built.
pub fn list_remote_hashes(
    workspace: &Workspace,
    account: &Account,
    target: &str,
    which: &str,
) -> Result<ResultHashes, ActionError> {
    let runtime = tokio::runtime::Runtime::new().map_err(|error| ActionError::Io(error.into()))?;
    let listing = runtime.block_on(action_list_remote_index_async(
        workspace,
        account,
        target.to_owned(),
        ListRemoteIndexRequest {
            which: which.to_owned(),
        },
        Progress::silent(),
    ))?;

    Ok(ResultHashes {
        string_hashes: keys_of(&listing),
    })
}

/// Reads one object from the other end's index.
///
/// It is the requesting half of [`ActionReadRemoteIndex`](librorolala::daemon::ActionReadRemoteIndex):
/// the Vault reads the object under `hash` from its own index and answers with it. A Version comes
/// back with the number the Vault's index traced it to, since the chain is there and not here.
///
/// # Errors
///
/// Returns an [`ActionError`] when the exchange fails or the runtime cannot be built.
pub fn read_remote(
    workspace: &Workspace,
    account: &Account,
    target: &str,
    hash: &str,
) -> Result<VCSIndexObject, ActionError> {
    let runtime = tokio::runtime::Runtime::new().map_err(|error| ActionError::Io(error.into()))?;

    runtime.block_on(action_read_remote_index_async(
        workspace,
        account,
        target.to_owned(),
        ReadRemoteIndexRequest {
            hash: hash.to_owned(),
        },
        Progress::silent(),
    ))
}
