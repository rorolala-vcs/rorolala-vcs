//! The `rola vcs-index lookback` command: draw the chain an object sits at the top of.
//!
//! [`read_chain`] walks the chain and says what is there, one level a version, each with the variant
//! its version points at and the variants merged in beside it, and the variant itself at the top when
//! the hash named one. What `--json` prints is [`ResultVcsIndexLookback`], which is what the drawing is
//! made from: [`crate::graph`] lays the rows out and colours them.
//!
//! A version is what a message belongs to: it points at one variant, and that variant carries who
//! made it and what it says, both by hash, at a [`Creator`](librorolala::vcs::Creator) and a
//! [`Message`](librorolala::vcs::Message) in the index. The drawing is
//! [rola status](crate::cmd_status)'s too: what it draws for a file is this, with a row for the work
//! that was never recorded over it.

use std::collections::HashMap;

use librorolala::storage::{Blake3Hash, Key};
use librorolala::vcs::{
    BasedVariant, LevelView, LookbackError, Origin, TopKind, VCSIndex, VariantView, read_chain,
    short_hash,
};
use mingling::{
    Grouped, LazyRes, ProgramCollect, Routable, ShellContext, StructuralData, Suggest,
    consts::UNMATCHED,
    macros::{
        arg, buffer, chain, command, completion, help, metadata, r_eprintln, r_println, renderer,
        routeify, suggest,
    },
    metadata::Description,
    picker::{EntryPicker, PickerArg, value::Flag},
    res::ResExitCode,
    setup::ProgramSetup,
};
use rorolala_cli_setups::ResVCSIndex;
use rorolala_errors::Failure as _;
use rorolala_utils_cli_theme::{Colorize as _, trd};
use rust_i18n::t;
use serde::Serialize;

use crate::Next;
use crate::complete::{
    IndexObject, filling_flag, index_hashes, index_keys, offer, positional, strip_written,
    typing_flag,
};
use crate::exit_codes::EC_HELP;
use crate::graph::{self, Options};
use crate::vcs_index::{
    ErrorVcsIndexArgument, ErrorVcsIndexNoIndex, ErrorVcsIndexRead, hash_of, runtime,
};

/// How much of a message a drawing shows before it is cut short, when the run names no length.
pub const DEFAULT_MESSAGE_LENGTH: usize = 64;

/// Hide the source capsule a row carries.
pub const ARG_NO_SOURCE: PickerArg<'static, Flag> = arg![no_source: Flag];

/// Leave out what each version says.
pub const ARG_NO_MESSAGE: PickerArg<'static, Flag> = arg![no_message: Flag];

/// Leave out who made each version.
pub const ARG_NO_CREATOR: PickerArg<'static, Flag> = arg![no_creator: Flag];

/// How much of a message is shown before it is cut short.
pub const ARG_MAX_MESSAGE_LENGTH: PickerArg<'static, Option<usize>> =
    arg![max_message_length: Option<usize>];

/// Draw the variants that have not been joined too.
pub const ARG_SHOW_UNJOINED_VARIANTS: PickerArg<'static, Flag> = arg![show_unjoined_variants: Flag];

/// Draw each row's variant hash to the left of its version hash.
pub const ARG_SHOW_VARIANT_HASH: PickerArg<'static, Flag> = arg![show_variant_hash: Flag];

/// What a lookback is drawn as, by the run that asked for it.
///
/// A resource rather than state, since it is read where the drawing is made, the renderer, and
/// set where the run's flags are read, which for `rola status` is a command that draws a lookback
/// only when it was given something to look back from.
// The fields are the flags a run names, one each, and they are independent of one another: a drawing
// with no versions between them may still say who made each, and a file may be shown without its
// chain. A bitfield or an enum of shapes would say less than the run asked for.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone)]
pub struct ResLookback {
    /// Whether what each version says is shown.
    message: bool,
    /// Whether who made each version is shown.
    creator: bool,
    /// How much of a message is shown before it is cut short.
    max_message_length: usize,
    /// Whether the source capsule a row carries is drawn.
    source: bool,
    /// Whether the lines that say where the file comes from and how it stands are drawn.
    hint: bool,
    /// Whether the variants that have not been joined are drawn too.
    unjoined: bool,
    /// Whether each row's variant hash is drawn left of its version hash.
    variant_hash: bool,
}

impl Default for ResLookback {
    fn default() -> Self {
        Self {
            message: true,
            creator: true,
            max_message_length: DEFAULT_MESSAGE_LENGTH,
            source: true,
            hint: true,
            unjoined: false,
            variant_hash: false,
        }
    }
}

impl ResLookback {
    /// Whether what each version says is shown.
    #[must_use]
    pub const fn message(&self) -> bool {
        self.message
    }

    /// Whether who made each version is shown.
    #[must_use]
    pub const fn creator(&self) -> bool {
        self.creator
    }

    /// How much of a message is shown before it is cut short.
    #[must_use]
    pub const fn max_message_length(&self) -> usize {
        self.max_message_length
    }

    /// Whether the source capsule a row carries is drawn.
    #[must_use]
    pub const fn source(&self) -> bool {
        self.source
    }

    /// Whether the lines that say where the file comes from and how it stands are drawn.
    #[must_use]
    pub const fn hint(&self) -> bool {
        self.hint
    }

    /// Whether the variants that have not been joined are drawn too.
    #[must_use]
    pub const fn unjoined(&self) -> bool {
        self.unjoined
    }

    /// Whether each row's variant hash is drawn left of its version hash.
    #[must_use]
    pub const fn variant_hash(&self) -> bool {
        self.variant_hash
    }

    /// Takes whether the variants that have not been joined are to be drawn.
    pub const fn asked_unjoined(&mut self, show_unjoined_variants: Flag) {
        self.unjoined = matches!(show_unjoined_variants, Flag::Active);
    }

    /// Takes what `rola status` asked for from the two flags only it has.
    ///
    /// A chain drawn by a hash has no file to say anything about, so neither line is ever drawn for
    /// one however these are set.
    pub const fn asked_status(&mut self, no_hint: Flag) {
        self.hint = !matches!(no_hint, Flag::Active);
    }

    /// Takes what the run asked for from the flags it gave.
    ///
    /// It is what a command calls as it is reached, so that the drawing a renderer makes is the one
    /// the run named, whichever of the two commands that draw a lookback it was.
    pub fn asked(
        &mut self,
        no_source: Flag,
        no_message: Flag,
        no_creator: Flag,
        max_message_length: Option<usize>,
        show_variant_hash: Flag,
    ) {
        self.source = !matches!(no_source, Flag::Active);
        self.message = !matches!(no_message, Flag::Active);
        self.creator = !matches!(no_creator, Flag::Active);
        self.variant_hash = matches!(show_variant_hash, Flag::Active);

        if let Some(length) = max_message_length {
            self.max_message_length = length;
        }
    }
}

/// A [`ProgramSetup`] that gives every run a lookback to draw with.
pub struct LookbackSetup;

impl<ThisProgram> ProgramSetup<ThisProgram> for LookbackSetup
where
    ThisProgram: ProgramCollect<Enum = ThisProgram>,
{
    fn setup(self, program: &mut mingling::Program<ThisProgram>) {
        program.with_resource(ResLookback::default());
    }
}

#[help(buffer)]
pub fn help_vcs_index_lookback(_: EntryVcsIndexLookback, ec: &mut ResExitCode) {
    r_eprintln!(
        "{}",
        trd!(crate::help::render(
            &t!("vcs_index_lookback.help"),
            "rola vcs-index"
        ))
        .trim()
    );
    ec.exit_code = EC_HELP;
}

#[metadata(EntryVcsIndexLookback)]
pub fn desc_vcs_index_lookback() -> Description {
    t!("vcs_index_lookback.description").to_string().into()
}

/// Completes what `rola vcs-index lookback` can be given next.
///
/// The hash is the top of a chain, which is a version or a variant, a variant sits over the version
/// it is based on, so both kinds are offered. `--max-message-length` takes a number, which no list
/// of hashes answers.
#[completion(EntryVcsIndexLookback)]
pub fn complete_vcs_index_lookback(ctx: ShellContext, index: &mut LazyRes<ResVCSIndex>) -> Suggest {
    if typing_flag(&ctx) {
        return strip_written(
            &ctx,
            suggest! {
                ARG_NO_SOURCE: t!("vcs_index_lookback.complete.no_source"),
                ARG_NO_MESSAGE: t!("vcs_index_lookback.complete.no_message"),
                ARG_NO_CREATOR: t!("vcs_index_lookback.complete.no_creator"),
                ARG_MAX_MESSAGE_LENGTH: t!("vcs_index_lookback.complete.max_message_length"),
                ARG_SHOW_UNJOINED_VARIANTS: t!("vcs_index_lookback.complete.show_unjoined_variants"),
                ARG_SHOW_VARIANT_HASH: t!("vcs_index_lookback.complete.show_variant_hash"),
            },
        );
    }

    if filling_flag(&ctx, &ARG_MAX_MESSAGE_LENGTH) || positional(&ctx, "lookback") != 0 {
        return suggest!();
    }

    let held = index.get_ref().as_ref();
    let names = index_hashes(held, IndexObject::Chain);

    offer(&ctx, names)
}

/// Draws the chain one index object sits at the top of
///
/// A Version is drawn at the top, and the chain walked back to the first version, the root, a
/// version of its own, is never drawn: a row is a variant, and the oldest version's variant is the
/// last one. A Variant names the same chain from the other side, and is drawn as its top row.
///
/// Each row carries who made the variant and what it says. `--no-creator` and `--no-message` leave
/// one of them out, `--max-message-length` cuts a message short, `--no-source` hides the source
/// capsule, and `--show-unjoined-variants` adds the variants based on a version of the chain that no
/// link reaches.
///
/// # Errors
///
/// Renders [`ErrorVcsIndexNoIndex`] when the run is nowhere an index is,
/// [`ErrorVcsIndexHash`](crate::vcs_index::ErrorVcsIndexHash) when the hash does not read, [`ErrorVcsIndexArgument`] when
/// `--max-message-length` does not read, and [`ErrorVcsIndexRead`] when the chain cannot be read.
#[command(node = "vcs-index.lookback", entry = EntryVcsIndexLookback)]
pub fn vcs_index_lookback(args: EntryVcsIndexLookback, lookback: &mut ResLookback) -> Next {
    let picked = args
        .pick(ARG_NO_SOURCE)
        .pick(ARG_NO_MESSAGE)
        .pick(ARG_NO_CREATOR)
        .pick(ARG_MAX_MESSAGE_LENGTH)
        .pick(ARG_SHOW_UNJOINED_VARIANTS)
        .pick(ARG_SHOW_VARIANT_HASH)
        .pick_or_route(arg![String], || {
            ErrorVcsIndexArgument {
                argument: "HASH".to_owned(),
            }
            .to_chain()
        })
        .pick(&UNMATCHED)
        .to_result();
    let (
        no_source,
        no_message,
        no_creator,
        max_message_length,
        unjoined,
        variant_hash,
        hash,
        unmatched,
    ) = match picked {
        Ok(picked) => picked,
        Err(next) => return next,
    };

    if let Some(next) = crate::unmatched::refused(&unmatched, "vcs-index lookback") {
        return next;
    }

    lookback.asked(
        no_source,
        no_message,
        no_creator,
        max_message_length,
        variant_hash,
    );
    lookback.asked_unjoined(unjoined);

    StateVcsIndexLookback { hash }.into()
}

/// The state a lookback starts in.
#[derive(Grouped)]
pub struct StateVcsIndexLookback {
    /// The hash of the object to look back from.
    hash: String,
}

#[chain(routeify)]
pub fn handle_vcs_index_lookback(
    state: StateVcsIndexLookback,
    index: &mut LazyRes<ResVCSIndex>,
    lookback: &ResLookback,
) -> Next {
    let StateVcsIndexLookback { hash } = state;
    let Some(index) = index.get_ref().as_ref() else {
        return ErrorVcsIndexNoIndex.into();
    };
    let key = match hash_of(&hash, || index_keys(Some(index), IndexObject::Chain)) {
        Ok(key) => key,
        Err(error) => return error.into(),
    };
    let runtime = match runtime() {
        Ok(runtime) => runtime,
        Err(error) => return error.into(),
    };

    match from_object(index, &runtime, key, None, lookback.unjoined()) {
        Ok(result) => result.into(),
        Err(cause) => ErrorVcsIndexRead { cause }.into(),
    }
}

/// The chain the index object `key` names sits at the top of.
///
/// A Version is the top of the chain. A Variant is the top itself, over the version it is based on;
/// anything else starts no chain. `origin` is the version a Vault's own Layout records for the
/// entry being drawn, with the Vault's name, so that where the Vault stands in the chain can be
/// marked; a chain drawn by name alone names no Vault and marks nothing. `unjoined` asks for the
/// variants based on a version of the chain that no link reaches, which only a drawing reads.
///
/// # Errors
///
/// Returns why the object is not the top of a chain, or why the chain or its unjoined variants could
/// not be read.
pub fn from_object(
    index: &VCSIndex,
    runtime: &tokio::runtime::Runtime,
    key: Key,
    origin: Option<(&str, Blake3Hash)>,
    unjoined: bool,
) -> Result<ResultVcsIndexLookback, String> {
    let chain = read_chain(index, runtime, key, origin).map_err(|error| match error {
        LookbackError::NotAChain => t!("vcs_index_lookback.err_not_a_chain").trim().to_string(),
        LookbackError::Broken => t!("vcs_index_lookback.err_broken").trim().to_string(),
        LookbackError::Read(error) => error.reason(),
    })?;

    let unjoined = if unjoined {
        chain
            .unjoined_variants(index, runtime)
            .map_err(|error| match error {
                LookbackError::NotAChain => {
                    t!("vcs_index_lookback.err_not_a_chain").trim().to_string()
                }
                LookbackError::Broken => t!("vcs_index_lookback.err_broken").trim().to_string(),
                LookbackError::Read(error) => error.reason(),
            })?
    } else {
        Vec::new()
    };

    Ok(ResultVcsIndexLookback {
        levels: chain.levels,
        top: chain.top,
        origin: chain.origin,
        first: chain.first,
        version_hashes: chain.version_hashes,
        unjoined,
        standing: None,
        local: None,
        owner: None,
        sources: Vec::new(),
        refs: Vec::new(),
    })
}

/// How the file a chain was drawn for stands, as `rola status` reads it.
///
/// It is the data behind the two lines drawn above the chain, where the file is mapped from and how
/// it stands, so a `--json` run reads the same thing a person is shown, and the words are put to it
/// where it is drawn rather than here.
#[derive(Serialize)]
pub struct Standing {
    /// The Vault the entry is tracked in.
    pub vault: String,
    /// The path the Vault's own Layout names it by, when it names one.
    pub source: Option<String>,
    /// Who holds it in the Vault, as a name; nothing when nobody does.
    pub holder: Option<String>,
    /// Whether the run's own account is the holder.
    pub mine: bool,
    /// Whether the tree holds changes the Layout does not name.
    pub modified: bool,
    /// How the version this Layout is at stands beside the Vault's.
    pub relation: StandingRelation,
    /// How many versions apart the two are, when one is below the other and that chain is here to be walked.
    ///
    /// It is nothing for the ordinary way of being behind: a fetch brings the Vault's Layout and never its
    /// versions, so the version the Vault is at is one this side has never had, and the chain that would count
    /// the gap is the Vault's own.
    pub distance: Option<u64>,
    /// The variant waiting to be joined into this file, when the work is in a merge.
    pub merging: Option<MergeHint>,
}

/// A variant waiting to be joined into the file a chain was drawn for.
#[derive(Serialize)]
pub struct MergeHint {
    /// The variant's hash, as hex.
    pub variant: String,
    /// The path its file lies at.
    pub path: String,
}

/// How the version a Layout is at stands beside the Vault's.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StandingRelation {
    /// Both are at the same version.
    Same,
    /// The Vault's version is on the chain below this one.
    Ahead,
    /// This version is on the chain below the Vault's, or the Vault's is not here to be walked at all.
    Behind,
    /// Neither is below the other.
    Apart,
    /// The index does not hold the version this Layout records, so how far apart the two are is not known here.
    Unknown,
}

/// Result: the chain, one level a version, the highest version's first.
///
/// It is what a drawing needs, a level's number, the variant its version points at, and the variants
/// merged in beside it, what the top of the chain is, and the merges that came in from outside it, so
/// what a `--json` run prints is the graph itself and what a terminal shows is drawn from the same
/// thing.
#[derive(StructuralData, Serialize, Grouped)]
pub struct ResultVcsIndexLookback {
    /// The levels, the highest version's first.
    pub(crate) levels: Vec<LevelView>,
    /// What the top of the chain is.
    pub(crate) top: TopKind,
    /// The version a Vault records for the entry, when one was named and this chain holds it.
    pub(crate) origin: Option<Origin>,
    /// The variant that made the oldest version, when the chain has one.
    ///
    /// It is the one based on the root, which is drawn at no level and so is not among the levels;
    /// it is drawn as the last row, since a row is a variant.
    pub(crate) first: Option<VariantView>,
    /// The full hash of each version in the chain, by the version's number.
    ///
    /// The drawing is by variant, but the hash a reader is shown is the version's. The map is what
    /// lets `--json` answer the same hash the terminal names.
    #[serde(default)]
    pub(crate) version_hashes: HashMap<u64, String>,
    /// The variants based on a version of the chain that no link reaches, when they were asked for.
    #[serde(skip)]
    pub(crate) unjoined: Vec<BasedVariant>,
    /// How the file the chain was drawn for stands, when it was drawn for one.
    pub(crate) standing: Option<Standing>,
    /// The path this side names the file by, when the chain was drawn for an entry.
    #[serde(skip)]
    pub(crate) local: Option<String>,
    /// Who holds the entry the chain was drawn for, when one was named and this build knows.
    ///
    /// A path of the Layout is answered from the Layout, and a position of a tree from the record
    /// the position carries; the Layout is what wins when it names the same `Uuid`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) owner: Option<String>,
    /// The entries the graph window names, which are the sources a row's capsule shows.
    #[serde(skip)]
    pub(crate) sources: Vec<SourceEntry>,
    /// The local names that point at the tree this chain is drawn for, by the version shown.
    #[serde(default)]
    pub(crate) refs: Vec<StatusRef>,
}

/// A local name pointing at the tree a chain is drawn for.
#[derive(Debug, Clone, Serialize)]
pub struct StatusRef {
    /// The name.
    pub(crate) name: String,
    /// The version the name stands at, as hex.
    pub(crate) version: String,
    /// Whether it is the pending `current` name rather than a ref.
    pub(crate) current: bool,
}

/// One Layout entry that names a variant, as a row's source capsule reads it.
pub struct SourceEntry {
    /// The variant the entry's version fixes, as hex.
    pub(crate) variant: String,
    /// The side it is named on: `local` or the Vault's own name.
    pub(crate) side: String,
    /// The path it is at, as the Layout names it.
    pub(crate) path: String,
    /// The `Uuid` it is held by, so the two sides can be told to be the same entry.
    pub(crate) uuid: String,
}

impl ResultVcsIndexLookback {
    /// Says the highest version is being edited, over the chain as it was recorded.
    ///
    /// It is what `rola status` says of a file whose changes were never recorded: the work is on its
    /// way to a version the index does not have, and drawing that is drawing a row of its own over
    /// the chain the file's own version sits at.
    pub const fn editing(&mut self) {
        self.top = TopKind::Editing;
    }

    /// Says how the file the chain was drawn for stands, for the two lines drawn above it.
    pub fn standing(&mut self, standing: Standing) {
        self.standing = Some(standing);
    }
}

#[renderer(buffer)]
pub fn render_result_vcs_index_lookback(result: ResultVcsIndexLookback, lookback: &ResLookback) {
    // Who holds the entry is said before the chain it pins: the chain is what the entry stands on,
    // and the holder is who the standing is for.
    if let Some(owner) = &result.owner {
        r_println!("{}", t!("status.entry_owner", owner = owner).trim());
        r_println!("");
    }

    let hints = if lookback.hint() {
        hints(&result)
    } else {
        Vec::new()
    };

    // The lines above the chain, one blank line apart, and one more between them and the chain
    // itself, so what a file is reads apart from the versions it has.
    for (at, hint) in hints.iter().enumerate() {
        if at > 0 {
            r_println!("");
        }

        r_println!("{hint}");
    }

    if !hints.is_empty() {
        r_println!("");
    }

    for line in graph::draw(&result, &Options::of(lookback)) {
        r_println!("{line}");
    }
}

/// The lines drawn above the chain: where the file is mapped from, and how it stands.
///
/// A chain drawn by a hash has no file behind it and says neither. The state is drawn in a colour of
/// its own (white when the two sides stand as they should, bright yellow when they do not) so what
/// is wrong reads before the words do.
fn hints(result: &ResultVcsIndexLookback) -> Vec<String> {
    let Some(standing) = &result.standing else {
        return Vec::new();
    };

    let mut lines = Vec::with_capacity(3);

    if let Some(source) = &standing.source {
        lines.push(
            t!("status.source", vault = standing.vault, path = source)
                .trim()
                .to_owned(),
        );
    }

    lines.push(standing_state(standing));

    // A variant waiting to be joined is drawn last: it is what the next `rola track` would record,
    // so it reads below how the file stands rather than before it.
    if let Some(merging) = &standing.merging {
        lines.push(
            t!(
                "status.merging_into",
                variant = short_hash(&merging.variant),
                path = &merging.path
            )
            .trim()
            .to_owned(),
        );
    }

    lines
}

/// How the file stands, as the words that go beside its chain, in the colour of whether it should.
fn standing_state(standing: &Standing) -> String {
    let said = state_words(standing);

    if anomalous(standing) {
        said.bright_yellow().to_string()
    } else {
        said.white().to_string()
    }
}

/// What the state line says, from who holds the file and how it stands.
fn state_words(standing: &Standing) -> String {
    let holder = holder_words(standing);

    // Being behind is ordinarily without a count: a fetch brings the Vault's Layout and never its versions,
    // so the chain that would measure the gap is the Vault's own and is not here. The direction is said on
    // its own, since the count a reader would otherwise be given is the one thing that is not known, and a
    // zero there would read as the two sides being in step.
    if matches!(standing.relation, StandingRelation::Behind) && standing.distance.is_none() {
        return match (standing.mine, standing.modified) {
            (true, false) => t!("status.state_mine_behind_untold").trim().to_owned(),
            (true, true) => t!("status.state_mine_behind_untold_changed")
                .trim()
                .to_owned(),
            (false, false) => t!("status.state_held_behind_untold", holder = holder)
                .trim()
                .to_owned(),
            (false, true) => t!("status.state_held_behind_untold_changed", holder = holder)
                .trim()
                .to_owned(),
        };
    }

    let distance = standing.distance.unwrap_or(0);

    let said = match (standing.mine, standing.relation, standing.modified) {
        (true, StandingRelation::Same, false) => t!("status.state_mine_same"),
        (true, StandingRelation::Same | StandingRelation::Unknown, true) => {
            t!("status.state_mine_changed")
        }
        (true, StandingRelation::Unknown, false) => t!("status.state_mine_only"),
        (true, StandingRelation::Ahead, false) => {
            t!("status.state_mine_ahead", distance = distance)
        }
        (true, StandingRelation::Ahead, true) => {
            t!("status.state_mine_ahead_changed", distance = distance)
        }
        (true, StandingRelation::Behind, false) => {
            t!("status.state_mine_behind", distance = distance)
        }
        (true, StandingRelation::Behind, true) => {
            t!("status.state_mine_behind_changed", distance = distance)
        }
        (true, StandingRelation::Apart, false) => t!("status.state_mine_apart"),
        (true, StandingRelation::Apart, true) => t!("status.state_mine_apart_changed"),
        (false, StandingRelation::Same, false) => {
            t!("status.state_held_same", holder = holder)
        }
        (false, StandingRelation::Same | StandingRelation::Unknown, true) => {
            t!("status.state_held_changed", holder = holder)
        }
        (false, StandingRelation::Unknown, false) => {
            t!("status.state_held_only", holder = holder)
        }
        (false, StandingRelation::Ahead, false) => {
            t!(
                "status.state_held_ahead",
                holder = holder,
                distance = distance
            )
        }
        (false, StandingRelation::Ahead, true) => t!(
            "status.state_held_ahead_changed",
            holder = holder,
            distance = distance
        ),
        (false, StandingRelation::Behind, false) => {
            t!(
                "status.state_held_behind",
                holder = holder,
                distance = distance
            )
        }
        (false, StandingRelation::Behind, true) => t!(
            "status.state_held_behind_changed",
            holder = holder,
            distance = distance
        ),
        (false, StandingRelation::Apart, false) => t!("status.state_held_apart", holder = holder),
        (false, StandingRelation::Apart, true) => {
            t!("status.state_held_apart_changed", holder = holder)
        }
    };

    said.trim().to_owned()
}

/// Who holds the file, as the clause the state line begins with.
fn holder_words(standing: &Standing) -> String {
    standing.holder.as_ref().map_or_else(
        || t!("status.holder_nobody").trim().to_owned(),
        |holder| t!("status.holder_held", holder = holder).trim().to_owned(),
    )
}

/// Whether the state is one the two sides should not be in.
///
/// Holding something the Vault is ahead on, or that has diverged from it, is not how it should be;
/// neither is not holding something this side is ahead on, apart on, or has changed.
fn anomalous(standing: &Standing) -> bool {
    if standing.mine {
        return matches!(
            standing.relation,
            StandingRelation::Behind | StandingRelation::Apart
        );
    }

    standing.modified
        || matches!(
            standing.relation,
            StandingRelation::Ahead | StandingRelation::Apart
        )
}

/// A fabricated chain for `rola renderer-probe status-file`.
///
/// Number 0 is a settled chain, 1 is one whose top is being edited and whose work waits to be
/// joined, and 2 adds the variants no link reaches.
#[must_use]
pub fn probe_status_file(kind: usize) -> ResultVcsIndexLookback {
    let variant = |hash: &str, creator: &str, message: &str| VariantView {
        hash: hash.to_owned(),
        join: None,
        base: None,
        creator: creator.to_owned(),
        message: message.to_owned(),
    };

    let mut result = ResultVcsIndexLookback {
        levels: vec![
            LevelView {
                number: 3,
                variant: variant("a3f1c2d", "Weicao", "Add the shadow pass"),
                merged: Vec::new(),
            },
            LevelView {
                number: 2,
                variant: variant("b2c4e6f", "SmallFox", "Round the edge"),
                merged: vec![variant("m2d8b1a", "wzc35418", "Tune the edge")],
            },
            LevelView {
                number: 1,
                variant: variant("c1e9a3b", "Weicao", "Import the first render"),
                merged: Vec::new(),
            },
        ],
        top: TopKind::Version,
        origin: Some(Origin {
            number: 2,
            vault: "localhost".to_owned(),
        }),
        first: Some(variant("f0a2d4c", "Weicao", "Start the chain")),
        version_hashes: HashMap::from([
            (0, "a6d4e5f".to_owned()),
            (1, "f5c3d4e".to_owned()),
            (2, "e4b2c3d".to_owned()),
            (3, "d3a1b2c".to_owned()),
        ]),
        unjoined: Vec::new(),
        local: Some("Assets/hero.psd".to_owned()),
        owner: None,
        sources: vec![
            SourceEntry {
                variant: "a3f1c2d".to_owned(),
                side: "local".to_owned(),
                path: "Assets/hero.psd".to_owned(),
                uuid: "u1".to_owned(),
            },
            SourceEntry {
                variant: "b2c4e6f".to_owned(),
                side: "localhost".to_owned(),
                path: "Assets/old-hero.psd".to_owned(),
                uuid: "u1".to_owned(),
            },
            SourceEntry {
                variant: "u9c1e7b".to_owned(),
                side: "localhost".to_owned(),
                path: "Assets/unjoined.psd".to_owned(),
                uuid: "u2".to_owned(),
            },
        ],
        standing: Some(Standing {
            vault: "localhost".to_owned(),
            source: Some("Assets/hero.psd".to_owned()),
            holder: Some("Weicao".to_owned()),
            mine: true,
            modified: false,
            relation: StandingRelation::Same,
            distance: None,
            merging: None,
        }),
        refs: Vec::new(),
    };

    match kind {
        1 => {
            result.top = TopKind::Editing;
            if let Some(standing) = &mut result.standing {
                standing.modified = true;
                standing.relation = StandingRelation::Ahead;
                standing.distance = Some(2);
                standing.merging = Some(MergeHint {
                    variant: "d4b7c8e".to_owned(),
                    path: "Assets/hero.psd.variant".to_owned(),
                });
            }
        }
        2 => {
            result.unjoined = vec![BasedVariant {
                number: 2,
                version: "e4b2c3d".to_owned(),
                variant: variant("u9c1e7b", "wzc35418", "Unjoined experiment"),
            }];
        }
        _ => {}
    }

    result
}

#[cfg(test)]
mod tests {
    use rust_i18n::t;

    use super::{Standing, StandingRelation, holder_words, state_words};

    /// A file this side holds, standing as told.
    fn ours(relation: StandingRelation, distance: Option<u64>) -> Standing {
        Standing {
            vault: "it.vault".to_owned(),
            source: None,
            holder: Some("alice".to_owned()),
            mine: false,
            modified: false,
            relation,
            distance,
            merging: None,
        }
    }

    /// Being behind is said with the count the chain gave, and without a count when it did not give one.
    ///
    /// The second is the ordinary one, a fetch brings the Vault's Layout and never its versions, and what it
    /// must not say is a number: the count is the one thing that is not known, and a zero there would read as
    /// the two sides being in step.
    #[test]
    fn being_behind_is_said_with_the_count_the_chain_gave() {
        let counted = ours(StandingRelation::Behind, Some(3));
        let untold = ours(StandingRelation::Behind, None);

        assert_eq!(
            state_words(&counted),
            t!(
                "status.state_held_behind",
                holder = holder_words(&counted),
                distance = 3
            )
            .trim()
        );
        assert_eq!(
            state_words(&untold),
            t!(
                "status.state_held_behind_untold",
                holder = holder_words(&untold)
            )
            .trim()
        );
        assert_ne!(state_words(&counted), state_words(&untold));
    }
}
