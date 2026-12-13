//! The exit codes the program ends with.
//!
//! Each constant states a number and carries the `i18n/exit_codes.yml` key that says what
//! it means, written above it. `build.rs` reads the keys and generates `explain.rs` beside
//! this file, which is what turns a number back into words, so the words live in the
//! locale files and the keys live here, and neither is written twice.
//!
//! The numbers are laid out a block to a subject, ten apart, in the order a run meets them:
//! what ended without doing anything wrong first, then the shapes of a run, where it is,
//! who it is, what it reaches, then the content it moves, then the version control
//! surfaces, then the machinery and tools. A block is held whole rather than packed against
//! the one before it, so a subject grows by taking the next number in its own block instead
//! of pushing every block after it along.

mod explain;

pub use explain::*;

// Informational, a run that ended without doing anything wrong

/// `exit_codes.help`
pub const EC_HELP: i32 = 2;

/// `exit_codes.cancelled`
pub const EC_CANCELLED: i32 = 3;

// General

/// `exit_codes.already_exist`
pub const EC_ALREADY_EXIST: i32 = 10;

/// `exit_codes.not_exist`
pub const EC_NOT_EXIST: i32 = 11;

/// `exit_codes.unknown_command`
pub const EC_UNKNOWN_COMMAND: i32 = 12;

/// `exit_codes.external_failed`
pub const EC_ERR_EXTERNAL_FAILED: i32 = 13;

// A command was given words it has no use for. They are one code rather than one per area: what
// the words are is drawn, and the command they were given to is named beside them, so the code
// says the same thing whichever command it was.

/// `exit_codes.unmatched`
pub const EC_ERR_UNMATCHED: i32 = 14;

// Skills, installing or removing what this build carries in the user's own directory. The blocks
// a subject of its own would have are past the byte an exit status is, so these take the two
// numbers the general block has left.

/// `exit_codes.skills_no_dir`
pub const EC_ERR_SKILLS_NO_DIR: i32 = 15;

/// `exit_codes.skills_failed`
pub const EC_ERR_SKILLS_FAILED: i32 = 16;

// Creation

/// `exit_codes.creation_workspace`
pub const EC_ERR_CREATION_WORKSPACE: i32 = 20;

/// `exit_codes.creation_vault`
pub const EC_ERR_CREATION_VAULT: i32 = 21;

/// `exit_codes.creation_argument`
pub const EC_ERR_CREATION_ARGUMENT: i32 = 22;

/// `exit_codes.creation_storage`
pub const EC_ERR_CREATION_STORAGE: i32 = 23;

// Placement, where a run has to be

/// `exit_codes.should_in_workspace`
pub const EC_ERR_SHOULD_IN_WORKSPACE: i32 = 30;

/// `exit_codes.should_in_vault`
pub const EC_ERR_SHOULD_IN_VAULT: i32 = 31;

/// `exit_codes.no_remote_vault`
pub const EC_ERR_NO_REMOTE_VAULT: i32 = 32;

// Configuration

/// `exit_codes.config_unreadable`
pub const EC_ERR_CONFIG_UNREADABLE: i32 = 40;

// Keys

/// `exit_codes.keygen_no_openssl`
pub const EC_ERR_KEYGEN_NO_OPENSSL: i32 = 50;

/// `exit_codes.keygen_failed`
pub const EC_ERR_KEYGEN_FAILED: i32 = 51;

/// `exit_codes.keygen_no_key_dir`
pub const EC_ERR_KEYGEN_NO_KEY_DIR: i32 = 52;

/// `exit_codes.keygen_install_failed`
pub const EC_ERR_KEYGEN_INSTALL_FAILED: i32 = 53;

/// `exit_codes.key_argument`
pub const EC_ERR_KEY_ARGUMENT: i32 = 54;

// Accounts

/// `exit_codes.account_not_found`
pub const EC_ERR_ACCOUNT_NOT_FOUND: i32 = 60;

/// `exit_codes.account_no_dir`
pub const EC_ERR_ACCOUNT_NO_DIR: i32 = 61;

/// `exit_codes.account_not_bound`
pub const EC_ERR_ACCOUNT_NOT_BOUND: i32 = 62;

// Vaults

/// `exit_codes.vault_argument`
pub const EC_ERR_VAULT_ARGUMENT: i32 = 70;

/// `exit_codes.vault_not_bound`
pub const EC_ERR_VAULT_NOT_BOUND: i32 = 71;

/// `exit_codes.vault_not_admin`
pub const EC_ERR_VAULT_NOT_ADMIN: i32 = 72;

// Storage, writing, reading back, and listing what a store holds

/// `exit_codes.storage_write_file_argument`
pub const EC_ERR_STORAGE_WRITE_FILE_ARGUMENT: i32 = 80;

/// `exit_codes.storage_write_file_no_storage`
pub const EC_ERR_STORAGE_WRITE_FILE_NO_STORAGE: i32 = 81;

/// `exit_codes.storage_write_file_not_a_file`
pub const EC_ERR_STORAGE_WRITE_FILE_NOT_A_FILE: i32 = 82;

/// `exit_codes.storage_write_file_failed`
pub const EC_ERR_STORAGE_WRITE_FILE_FAILED: i32 = 83;

/// `exit_codes.storage_extract_file_argument`
pub const EC_ERR_STORAGE_EXTRACT_FILE_ARGUMENT: i32 = 84;

/// `exit_codes.storage_extract_file_no_storage`
pub const EC_ERR_STORAGE_EXTRACT_FILE_NO_STORAGE: i32 = 85;

/// `exit_codes.storage_extract_file_bad_hash`
pub const EC_ERR_STORAGE_EXTRACT_FILE_BAD_HASH: i32 = 86;

/// `exit_codes.storage_extract_file_exists`
pub const EC_ERR_STORAGE_EXTRACT_FILE_EXISTS: i32 = 87;

/// `exit_codes.storage_extract_file_failed`
pub const EC_ERR_STORAGE_EXTRACT_FILE_FAILED: i32 = 88;

/// `exit_codes.storage_ls_storaged_no_storage`
pub const EC_ERR_STORAGE_LS_STORAGED_NO_STORAGE: i32 = 89;

/// `exit_codes.storage_ls_storaged_failed`
pub const EC_ERR_STORAGE_LS_STORAGED_FAILED: i32 = 90;

/// `exit_codes.storage_ls_manifests_no_storage`
pub const EC_ERR_STORAGE_LS_MANIFESTS_NO_STORAGE: i32 = 91;

/// `exit_codes.storage_ls_manifests_failed`
pub const EC_ERR_STORAGE_LS_MANIFESTS_FAILED: i32 = 92;

/// `exit_codes.storage_bind`
pub const EC_ERR_STORAGE_BIND: i32 = 93;

// Trees

/// `exit_codes.tree_argument`
pub const EC_ERR_TREE_ARGUMENT: i32 = 94;

/// `exit_codes.tree_not_a_tree`
pub const EC_ERR_TREE_NOT_A_TREE: i32 = 95;

/// `exit_codes.tree_init_staged`
pub const EC_ERR_TREE_INIT_STAGED: i32 = 96;

/// `exit_codes.tree_failed`
pub const EC_ERR_TREE_FAILED: i32 = 99;

// Packing

/// `exit_codes.pack_no_storage`
pub const EC_ERR_PACK_NO_STORAGE: i32 = 100;

/// `exit_codes.pack_failed`
pub const EC_ERR_PACK_FAILED: i32 = 101;

/// `exit_codes.pack_locked`
pub const EC_ERR_PACK_LOCKED: i32 = 102;

/// `exit_codes.pack_nothing_to_pack`
pub const EC_ERR_PACK_NOTHING_TO_PACK: i32 = 103;

/// `exit_codes.pack_gc_failed`
pub const EC_ERR_PACK_GC_FAILED: i32 = 104;

/// `exit_codes.pack_gc_no_layout`
pub const EC_ERR_PACK_GC_NO_LAYOUT: i32 = 105;

/// `exit_codes.pack_gc_merging`
pub const EC_ERR_PACK_GC_MERGING: i32 = 106;

/// `exit_codes.pack_argument`
pub const EC_ERR_PACK_ARGUMENT: i32 = 107;

// File operations

/// `exit_codes.fs_ops_argument`
pub const EC_ERR_FS_OPS_ARGUMENT: i32 = 110;

/// `exit_codes.fs_ops_failed`
pub const EC_ERR_FS_OPS_FAILED: i32 = 111;

// Version control index

/// `exit_codes.vcs_index_no_index`
pub const EC_ERR_VCS_INDEX_NO_INDEX: i32 = 120;

/// `exit_codes.vcs_index_read`
pub const EC_ERR_VCS_INDEX_READ: i32 = 121;

/// `exit_codes.vcs_index_write`
pub const EC_ERR_VCS_INDEX_WRITE: i32 = 122;

/// `exit_codes.vcs_index_argument`
pub const EC_ERR_VCS_INDEX_ARGUMENT: i32 = 123;

/// `exit_codes.vcs_index_not_found`
pub const EC_ERR_VCS_INDEX_NOT_FOUND: i32 = 124;

// Version control inverse index

/// `exit_codes.inv_idx_no_index`
pub const EC_ERR_INV_IDX_NO_INDEX: i32 = 130;

/// `exit_codes.inv_idx_read`
pub const EC_ERR_INV_IDX_READ: i32 = 131;

/// `exit_codes.inv_idx_argument`
pub const EC_ERR_INV_IDX_ARGUMENT: i32 = 132;

/// `exit_codes.inv_idx_not_found`
pub const EC_ERR_INV_IDX_NOT_FOUND: i32 = 133;

/// `exit_codes.inv_idx_kind`
pub const EC_ERR_INV_IDX_KIND: i32 = 134;

// Actions, what the exchange between two ends fails with

/// `exit_codes.action_no_channel`
pub const EC_ERR_ACTION_NO_CHANNEL: i32 = 140;

/// `exit_codes.action_missing_value`
pub const EC_ERR_ACTION_MISSING_VALUE: i32 = 141;

/// `exit_codes.action_value_too_large`
pub const EC_ERR_ACTION_VALUE_TOO_LARGE: i32 = 142;

/// `exit_codes.action_io`
pub const EC_ERR_ACTION_IO: i32 = 143;

/// `exit_codes.action_codec`
pub const EC_ERR_ACTION_CODEC: i32 = 144;

/// `exit_codes.action_unknown`
pub const EC_ERR_ACTION_UNKNOWN: i32 = 145;

/// `exit_codes.action_json`
pub const EC_ERR_ACTION_JSON: i32 = 146;

/// `exit_codes.action_addr`
pub const EC_ERR_ACTION_ADDR: i32 = 147;

/// `exit_codes.action_auth`
pub const EC_ERR_ACTION_AUTH: i32 = 148;

/// `exit_codes.action_missing_object`
pub const EC_ERR_ACTION_MISSING_OBJECT: i32 = 149;

/// `exit_codes.action_store`
pub const EC_ERR_ACTION_STORE: i32 = 150;

// The action block is ten apart from 140, and the store's number is the first of the block after it:
// 151 is the last number between them, so a file that could not be read or written takes it rather
// than a block of its own.

/// `exit_codes.action_local_file`
pub const EC_ERR_ACTION_LOCAL_FILE: i32 = 151;

// The connection to a Vault is the subject after it, and the number is the first one left: 152 is
// where a leg that could not be reached, no `ssh` here, no `rola-daemon` there, a session the far
// side refused, is told apart from an exchange that failed once it was open.

/// `exit_codes.action_transport`
pub const EC_ERR_ACTION_TRANSPORT: i32 = 152;

// Explain

/// `exit_codes.explain_unknown`
pub const EC_ERR_EXPLAIN_UNKNOWN: i32 = 160;

/// `exit_codes.explain_no_lastec`
pub const EC_ERR_EXPLAIN_NO_LASTEC: i32 = 161;

// Desktop

/// `exit_codes.desktop_not_found`
pub const EC_ERR_DESKTOP_NOT_FOUND: i32 = 170;

/// `exit_codes.desktop_launch_failed`
pub const EC_ERR_DESKTOP_LAUNCH_FAILED: i32 = 171;

/// `exit_codes.desktop_ended`
pub const EC_ERR_DESKTOP_ENDED: i32 = 172;

/// `exit_codes.desktop_window_style`
pub const EC_ERR_DESKTOP_WINDOW_STYLE: i32 = 173;

/// `exit_codes.desktop_called`
pub const EC_DESKTOP_CALLED: i32 = 174;

// The two things `rola desktop` can be told about a frame are a question and a choice, and a run that
// wrote both asked for two runs. It is refused rather than answered, since which of the two was meant is
// the caller's to say and a run that quietly dropped one would be answering a question nobody asked.
/// `exit_codes.desktop_query_style`
pub const EC_ERR_DESKTOP_QUERY_STYLE: i32 = 175;

// `--ready` asks the window to say when it is up, so a run that wrote it asked for a window; asking how a
// frame is drawn opens none. The same judgement as the number above, one step further: two runs written
// as one are refused rather than one of them being dropped.
/// `exit_codes.desktop_query_ready`
pub const EC_ERR_DESKTOP_QUERY_READY: i32 = 176;

// Output, how a result is drawn when it is written

/// `exit_codes.format`
pub const EC_ERR_FORMAT: i32 = 180;

// Layouts, the places a Workspace or a Vault works in

/// `exit_codes.layout`
pub const EC_ERR_LAYOUT: i32 = 190;

/// `exit_codes.layout_argument`
pub const EC_ERR_LAYOUT_ARGUMENT: i32 = 191;

/// `exit_codes.layout_not_cached`
pub const EC_ERR_LAYOUT_NOT_CACHED: i32 = 192;

/// `exit_codes.layout_ownership`
pub const EC_ERR_LAYOUT_OWNERSHIP: i32 = 193;

/// `exit_codes.layout_no_current`
pub const EC_ERR_LAYOUT_NO_CURRENT: i32 = 194;

// Tracking, writing content and recording it in a Layout

/// `exit_codes.track`
pub const EC_ERR_TRACK: i32 = 200;

/// `exit_codes.track_argument`
pub const EC_ERR_TRACK_ARGUMENT: i32 = 201;

/// `exit_codes.track_ownership`
pub const EC_ERR_TRACK_OWNERSHIP: i32 = 202;

// Editing, a message a run cannot be told in one argument

/// `exit_codes.editor`
pub const EC_ERR_EDITOR: i32 = 210;

/// `exit_codes.abort`
pub const EC_ABORT: i32 = 211;

// Aligning, bringing the tree and the Layout back into agreement

/// `exit_codes.align`
pub const EC_ERR_ALIGN: i32 = 220;

/// `exit_codes.align_argument`
pub const EC_ERR_ALIGN_ARGUMENT: i32 = 221;

// Syncing, moving a Layout's work to and from the Vault it tracks

/// `exit_codes.sync`
pub const EC_ERR_SYNC: i32 = 230;

/// `exit_codes.sync_argument`
pub const EC_ERR_SYNC_ARGUMENT: i32 = 231;

// Bringing what the Vault holds into the Layout being worked in

/// `exit_codes.bring`
pub const EC_ERR_BRING: i32 = 240;

/// `exit_codes.bring_argument`
pub const EC_ERR_BRING_ARGUMENT: i32 = 241;

// The content a fetch brings is the same traffic as a bring, in the other direction, so these sit
// in that block: 242 was meant for a word that named no entry, which a fetch passes over, and the
// index having no chain for one is what a caller branches on instead.

/// `exit_codes.fetch_with_chain`
pub const EC_ERR_FETCH_WITH_CHAIN: i32 = 242;

/// `exit_codes.fetch_with_incomplete`
pub const EC_ERR_FETCH_WITH_INCOMPLETE: i32 = 243;

/// `exit_codes.fetch_with_failed`
pub const EC_ERR_FETCH_WITH_FAILED: i32 = 244;

/// `exit_codes.fetch_with_hash`
pub const EC_ERR_FETCH_WITH_HASH: i32 = 245;

// Checking, what a store still holds and what it does not

/// `exit_codes.fsck`
pub const EC_ERR_FSCK: i32 = 246;

/// `exit_codes.fsck_no_storage`
pub const EC_ERR_FSCK_NO_STORAGE: i32 = 247;

/// `exit_codes.fsck_failed`
pub const EC_ERR_FSCK_FAILED: i32 = 248;

// Retracking, moving a file's version pointer back

/// `exit_codes.retrack`
pub const EC_ERR_RETRACK: i32 = 250;

/// `exit_codes.retrack_argument`
pub const EC_ERR_RETRACK_ARGUMENT: i32 = 251;

/// `exit_codes.retrack_dirty`
pub const EC_ERR_RETRACK_DIRTY: i32 = 253;

// Adjusting a chain's history, rebuilding what follows the point adjusted. The block a subject of
// its own would have had is past the byte an exit status is, so the one number this block has left
// is what a refused adjustment ends on.

/// `exit_codes.tweak`
pub const EC_ERR_TWEAK: i32 = 249;

// Offline, a run that may not reach the Vault

// The decade this block would have had is past the byte an exit status is: 260 is read as 4 by
// everything that reads a status, so the block takes the next number there is instead.

/// `exit_codes.offline`
pub const EC_ERR_OFFLINE: i32 = 252;

// Docs, the built-in book, read or searched

// The subject after offline would have had a block of its own, but the byte an exit status is has
// two numbers left and no more: 254 is the book or the article, and 255 is a repository or a peer
// that is newer than this build. Every subject after that is past the byte, so a version that this
// build cannot read takes the last number there is, and what a caller does about it is the same
// whichever of the three versions it was.

/// `exit_codes.docs`
pub const EC_ERR_DOCS: i32 = 254;

/// `exit_codes.incompatible_version`
pub const EC_ERR_INCOMPATIBLE_VERSION: i32 = 255;
