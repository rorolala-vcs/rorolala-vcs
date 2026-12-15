//! The version chain as the terminal draws it.
//!
//! One row per variant: a seven character variant hash, the lane glyphs that tie it to the rows
//! around it, the sources that name it, who made it, and what it says. The chain itself is lane 0;
//! a variant merged in opens a lane, and the lane closes into the version it left.
//!
//! A source is a capsule between the lane and the words: `(LOCAL:PATH)` for this side,
//! `(ORIGIN:PATH)` for a fetched Vault's copy, and `(PATH)` when the two name the same version. The
//! path is the file's name alone; a name the drawing holds twice is written with the directory
//! above it, and one with no directory above it is written as `./NAME`.

use std::collections::HashMap;
use std::path::Path;

use librorolala::vcs::{TopKind, VariantView, short_hash};
use rorolala_utils_cli_theme::{Colorize as _, ThemeChoice, theme_choice};

use unicode_width::UnicodeWidthChar as _;

use crate::vcs_index::cmd_vcs_index_lookback::{
    DEFAULT_MESSAGE_LENGTH, ResLookback, ResultVcsIndexLookback,
};

/// How many columns a variant hash takes.
const HASH: usize = 7;

/// What a drawing shows, as the run that asked for it.
// The fields are the flags a run names, one each, and they are independent: a drawing may leave out
// the message and the creator while keeping the source and the variant hash. A bitfield or an enum
// would say less than the run asked for.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Whether what each variant says is drawn.
    pub message: bool,
    /// Whether who made each variant is drawn.
    pub creator: bool,
    /// How much of a message is drawn before it is cut short.
    pub max_message_length: usize,
    /// Whether the source capsule a row carries is drawn.
    pub source: bool,
    /// Whether each row's variant hash is drawn left of its version hash.
    pub variant_hash: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            message: true,
            creator: true,
            max_message_length: DEFAULT_MESSAGE_LENGTH,
            source: true,
            variant_hash: false,
        }
    }
}

impl Options {
    /// What a lookback run asked for.
    pub(crate) fn of(lookback: &ResLookback) -> Self {
        Self {
            message: lookback.message(),
            creator: lookback.creator(),
            max_message_length: lookback.max_message_length(),
            source: lookback.source(),
            variant_hash: lookback.variant_hash(),
        }
    }
}

/// Draws `result` as the lines a terminal shows.
pub fn draw(result: &ResultVcsIndexLookback, options: &Options) -> Vec<String> {
    draw_with(result, options, Glyphs::of(theme_choice()))
}

/// Draws `result` with the lines `glyphs` names, which a test states rather than leaving to the terminal.
fn draw_with(result: &ResultVcsIndexLookback, options: &Options, glyphs: Glyphs) -> Vec<String> {
    let rows = rows(result, options);
    let lanes = lanes(&rows);
    let widest = lanes.iter().map(|lane| lane.id).max().unwrap_or(0);
    let names = capsule_names(&rows, result);

    let mut under = false;
    rows.iter()
        .enumerate()
        .map(|(index, row)| {
            let drawn = render_row(
                index, row, &lanes, widest, under, result, options, &names, glyphs,
            );
            under = under || row.spine || row.mood.is_some();
            drawn
        })
        .collect()
}

/// What is not recorded: the work being edited, or a merge waiting to be made.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mood {
    /// Changes that were never recorded.
    Editing,
    /// A variant waiting to be joined into the file.
    Joining,
}

/// One row of the drawing.
struct Row {
    /// The hash the index names it by, or nothing for the unrecorded work.
    hash: String,
    /// The seven characters of the version hash the row shows.
    label: String,
    /// The seven characters of the variant hash, drawn when the run asks for it.
    variant_label: String,
    /// Who made it, or nothing when the run leaves that out.
    creator: String,
    /// What it says, already cut to the length the run asked for.
    message: String,
    /// The variant it merges in, as a hash.
    join: Option<String>,
    /// Whether the variant it merges in is drawn as a row of its own.
    join_drawn: bool,
    /// The variant its base version points at, as a hash, when that version is not the root.
    base: Option<String>,
    /// What it is, when it is not a recorded variant.
    mood: Option<Mood>,
    /// Whether the hash is the version the Vault records.
    origin: bool,
    /// Whether it is the variant the chain itself continues down from.
    spine: bool,
}

/// The rows a result draws, top to bottom.
fn rows(result: &ResultVcsIndexLookback, options: &Options) -> Vec<Row> {
    let mut rows = Vec::new();

    if let Some(mood) = mood(result) {
        rows.push(Row {
            hash: String::new(),
            label: "???????".to_owned(),
            variant_label: "???????".to_owned(),
            creator: if options.creator {
                "???".to_owned()
            } else {
                String::new()
            },
            message: if options.message {
                "???".to_owned()
            } else {
                String::new()
            },
            join: pending(result),
            join_drawn: false,
            base: None,
            mood: Some(mood),
            origin: false,
            spine: false,
        });
    }

    // One group per version the chain or its merges name, the highest first.
    let mut numbers: Vec<u64> = result
        .levels
        .iter()
        .map(|level| level.number)
        .chain(result.unjoined.iter().map(|one| one.number))
        .collect();
    numbers.sort_unstable();
    numbers.dedup();
    numbers.reverse();

    // Where the variant that produced each version is drawn, so the Vault's version can be marked.
    let mut produced: HashMap<u64, usize> = HashMap::new();

    for number in numbers {
        let level = result.levels.iter().find(|level| level.number == number);
        let mut group: Vec<Row> = Vec::new();

        if let Some(level) = level {
            let version = result
                .version_hashes
                .get(&level.number)
                .map_or("", String::as_str);

            for merged in &level.merged {
                group.push(variant_row(merged, version, options, false));
            }
        }
        for unjoined in result.unjoined.iter().filter(|one| one.number == number) {
            group.push(variant_row(
                &unjoined.variant,
                &unjoined.version,
                options,
                false,
            ));
        }
        if let Some(level) = level {
            produced.insert(number.saturating_add(1), rows.len() + group.len());
            // The level's number is the version its spine variant is based on; the variant produced
            // the version numbered one above it.
            let version = result
                .version_hashes
                .get(&level.number.saturating_add(1))
                .map_or("", String::as_str);
            group.push(variant_row(&level.variant, version, options, true));
        }

        rows.append(&mut group);
    }

    if let Some(first) = &result.first {
        produced.insert(0, rows.len());
        rows.push(variant_row(
            first,
            result.version_hashes.get(&0).map_or("", String::as_str),
            options,
            true,
        ));
    }

    let drawn: std::collections::HashSet<String> = rows
        .iter()
        .filter(|row| !row.hash.is_empty())
        .map(|row| row.hash.clone())
        .collect();
    for row in &mut rows {
        row.join_drawn = row.join.as_ref().is_some_and(|join| drawn.contains(join));
    }

    if let Some(origin) = &result.origin
        && let Some(at) = produced.get(&origin.number)
        && let Some(row) = rows.get_mut(*at)
    {
        row.origin = true;
    }

    rows
}

/// One row for a variant, as the run asked for it.
fn variant_row(variant: &VariantView, version: &str, options: &Options, spine: bool) -> Row {
    Row {
        hash: variant.hash.clone(),
        label: if version.is_empty() {
            "???????".to_owned()
        } else {
            short_hash(version).to_owned()
        },
        variant_label: short_hash(&variant.hash).to_owned(),
        creator: if options.creator {
            variant.creator.clone()
        } else {
            String::new()
        },
        message: if options.message {
            truncate(&variant.message, options.max_message_length)
        } else {
            String::new()
        },
        join: variant.join.clone(),
        join_drawn: false,
        base: variant.base.clone(),
        mood: None,
        origin: false,
        spine,
    }
}

/// What is not recorded in this result, when anything is.
fn mood(result: &ResultVcsIndexLookback) -> Option<Mood> {
    if result
        .standing
        .as_ref()
        .is_some_and(|standing| standing.merging.is_some())
    {
        return Some(Mood::Joining);
    }

    (result.top == TopKind::Editing).then_some(Mood::Editing)
}

/// The variant waiting to be joined, when one is.
fn pending(result: &ResultVcsIndexLookback) -> Option<String> {
    result
        .standing
        .as_ref()
        .and_then(|standing| standing.merging.as_ref())
        .map(|merging| merging.variant.clone())
}

/// `text` cut to `longest` characters, ending in an ellipsis when it was cut.
fn truncate(text: &str, longest: usize) -> String {
    const ELLIPSIS: &str = "...";

    if text.chars().count() <= longest {
        return text.to_owned();
    }

    if longest <= ELLIPSIS.len() {
        return text.chars().take(longest).collect();
    }

    let kept: String = text.chars().take(longest - ELLIPSIS.len()).collect();

    format!("{kept}{ELLIPSIS}")
}

/// One lane a branch or a merge opens and closes.
struct Lane {
    /// The lane's place from the chain, which is the colour it cycles through.
    id: usize,
    /// The row the lane opens above.
    open: usize,
    /// The row it closes into.
    close: usize,
    /// The rows whose own node stands on it.
    nodes: Vec<usize>,
    /// The rows whose merge reaches a node of this lane, so the line runs through them rather than
    /// another line opening beside it.
    joins: Vec<usize>,
}

/// Whether a row is the chain itself rather than a branch beside it.
fn is_spine(rows: &[Row], at: usize) -> bool {
    rows[at].spine || rows[at].mood.is_some()
}

/// The lanes the rows open, top to bottom.
fn lanes(rows: &[Row]) -> Vec<Lane> {
    let position: HashMap<&str, usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| !row.hash.is_empty())
        .map(|(index, row)| (row.hash.as_str(), index))
        .collect();

    let base: Vec<Option<usize>> = rows
        .iter()
        .map(|row| {
            row.base
                .as_deref()
                .and_then(|hash| position.get(hash).copied())
        })
        .collect();

    let mut pending = Vec::new();
    let mut on = HashMap::new();
    merge_lanes(rows, &position, &base, &mut pending, &mut on);
    unreached_lanes(rows, &base, &mut pending, &mut on);

    pending.sort_by_key(|lane| (lane.open, lane.close));
    for (id, lane) in pending.iter_mut().enumerate() {
        lane.id = id + 1;
    }

    pending
}

/// The lanes recorded merges open: one per branch a chain row merges in, running down the versions
/// the branch is based on to the row the chain holds.
///
/// A merge into a variant the lane already carries joins it at its own row: the lane is kept from
/// the merge row down, so the line runs into that node rather than a second line opening beside it.
fn merge_lanes(
    rows: &[Row],
    position: &HashMap<&str, usize>,
    base: &[Option<usize>],
    pending: &mut Vec<Lane>,
    on: &mut HashMap<usize, usize>,
) {
    for (source, row) in rows.iter().enumerate() {
        // Only the chain's own rows record merges into it: a variant drawn beside the chain that
        // nothing reaches merges nothing in as far as this drawing says.
        if !row.spine && row.mood.is_none() {
            continue;
        }
        let Some(join) = &row.join else {
            continue;
        };
        let Some(&target) = position.get(join.as_str()) else {
            continue;
        };
        if target <= source {
            continue;
        }

        if let Some(&lane) = on.get(&target) {
            pending[lane].joins.push(source);
            continue;
        }

        // The tip of the branch is where the lane runs from: a row further up that grows into the
        // one the merge names is the tip, and the merge may have named a node below it.
        let mut top = target;
        while let Some(above) = (0..top).find(|at| !is_spine(rows, *at) && base[*at] == Some(top)) {
            top = above;
        }

        let mut nodes = Vec::new();
        let close;
        let mut at = top;
        loop {
            if is_spine(rows, at) {
                close = at;
                break;
            }
            nodes.push(at);
            if let Some(next) = base[at].filter(|next| *next > at) {
                at = next;
            } else {
                close = (at + 1..rows.len())
                    .find(|next| is_spine(rows, *next))
                    .unwrap_or(at);
                break;
            }
        }

        let lane = pending.len();
        for &node in &nodes {
            on.insert(node, lane);
        }
        pending.push(Lane {
            id: 0,
            open: source,
            close,
            nodes,
            joins: Vec::new(),
        });
    }
}

/// The lanes of branches no merge reaches.
///
/// Each follows the variants that grow straight out of each other, so a variant merely ahead of
/// another stays on the same column, and starts at its own top node. It closes into the row of the
/// variant its oldest node is based on, and the next spine row stands in when that row is not drawn.
/// Opening the lane at the spine row above would draw the corner a recorded merge draws, claiming a
/// join the chain does not hold.
fn unreached_lanes(
    rows: &[Row],
    base: &[Option<usize>],
    pending: &mut Vec<Lane>,
    on: &mut HashMap<usize, usize>,
) {
    for index in 0..rows.len() {
        if is_spine(rows, index) || on.contains_key(&index) {
            continue;
        }

        let mut nodes = vec![index];
        let mut at = index;
        let close = loop {
            let Some(next) = base[at].filter(|next| *next > at) else {
                break (at + 1..rows.len())
                    .find(|next| is_spine(rows, *next))
                    .unwrap_or(at);
            };
            if is_spine(rows, next) {
                break next;
            }
            if on.contains_key(&next) {
                break (at + 1..rows.len())
                    .find(|next| is_spine(rows, *next))
                    .unwrap_or(at);
            }
            nodes.push(next);
            at = next;
        };

        // Nothing merges this branch in, so its line starts at its own top node: a corner above it
        // would read as the merge into the chain above, which no variant recorded.
        let open = index;

        let lane = pending.len();
        for &node in &nodes {
            on.insert(node, lane);
        }
        pending.push(Lane {
            id: 0,
            open,
            close,
            nodes,
            joins: Vec::new(),
        });
    }
}

/// How a row is named by the sides it is recorded on.
#[derive(Clone, Copy)]
enum Side {
    /// This side names it.
    Local,
    /// A fetched Vault's copy names it.
    Origin,
    /// Both name the same version, and the local name is the one shown.
    Same,
}

/// One side's name for a row.
struct SourceRef<'a> {
    /// Which side names it.
    side: Side,
    /// The path it is at.
    path: &'a str,
}

/// Whether `row` is the row this side's file records.
fn is_local_row(result: &ResultVcsIndexLookback, row: &Row) -> bool {
    if row.mood.is_some() {
        return true;
    }

    result
        .levels
        .first()
        .is_some_and(|level| level.variant.hash == row.hash)
}

/// The source capsules a row carries, in the order they are drawn.
///
/// A row names both sides when each has its own entry for the variant: the local name first, the
/// remote's `ORIGIN` name beside it. When both sides name the same entry, the remote's name is
/// drawn once, since the local name of the Workspace root is the empty path while the remote names
/// it by the path it is known by there.
fn sources_of_row<'a>(row: &Row, result: &'a ResultVcsIndexLookback) -> Vec<SourceRef<'a>> {
    let local_row = is_local_row(result, row);
    let local = result.local.as_deref();
    let origin = result
        .standing
        .as_ref()
        .and_then(|standing| standing.source.as_deref());

    // The local name stands on the work that is not recorded yet, not on the version it is based
    // on: a row that has a pending row above it has handed its local name to that row.
    let pending = mood(result).is_some();

    // The unrecorded work is this side's file itself, and the graph has no entry for it. Its
    // capsule is the local entry of the version it continues, so it is written as that row's is.
    if row.mood.is_some() {
        let path = result
            .levels
            .first()
            .and_then(|top| {
                result
                    .sources
                    .iter()
                    .find(|entry| entry.variant == top.variant.hash && entry.side == "local")
            })
            .map(|entry| entry.path.as_str())
            .or(local);

        return path.map_or_default(|path| {
            vec![SourceRef {
                side: Side::Local,
                path,
            }]
        });
    }

    // A graph read from the workspaces carries the entries of every side, so the capsule is read
    // from the variant the row stands on rather than from the two lines above the chain.
    if !result.sources.is_empty() {
        let local_entry = if pending && local_row {
            None
        } else {
            result
                .sources
                .iter()
                .find(|entry| entry.variant == row.hash && entry.side == "local")
        };
        let origin_entry = result
            .sources
            .iter()
            .find(|entry| entry.variant == row.hash && entry.side != "local");

        return match (local_entry, origin_entry) {
            // Both sides name the same entry: one name, the remote's.
            (Some(local), Some(remote)) if local.uuid == remote.uuid => {
                vec![SourceRef {
                    side: Side::Same,
                    path: &remote.path,
                }]
            }
            // Each side has an entry of its own: both names are drawn, the local one first.
            (Some(local), Some(remote)) => vec![
                SourceRef {
                    side: Side::Local,
                    path: &local.path,
                },
                SourceRef {
                    side: Side::Origin,
                    path: &remote.path,
                },
            ],
            (Some(local), None) => vec![SourceRef {
                side: Side::Local,
                path: &local.path,
            }],
            (None, Some(remote)) => vec![SourceRef {
                side: Side::Origin,
                path: &remote.path,
            }],
            (None, None) => Vec::new(),
        };
    }

    if row.origin
        && local_row
        && !pending
        && let Some(path) = origin.or(local)
    {
        return vec![SourceRef {
            side: Side::Same,
            path,
        }];
    }

    if row.origin
        && let Some(path) = origin
    {
        return vec![SourceRef {
            side: Side::Origin,
            path,
        }];
    }

    if local_row
        && !pending
        && let Some(path) = local
    {
        return vec![SourceRef {
            side: Side::Local,
            path,
        }];
    }

    Vec::new()
}

/// How many times each file name is used by the capsules, so a repeated one is written with its
/// directory.
fn capsule_names(rows: &[Row], result: &ResultVcsIndexLookback) -> HashMap<String, usize> {
    let mut names = HashMap::new();

    for row in rows {
        for source in sources_of_row(row, result) {
            let name = Path::new(source.path).file_name().map_or_else(
                || source.path.to_owned(),
                |name| name.to_string_lossy().into_owned(),
            );
            *names.entry(name).or_insert(0) += 1;
        }
    }

    names
}

/// The path a capsule shows: the file's name, a repeated name's directory too, `./NAME` when there
/// is no directory above it, and `.` for the Workspace root, which names no component.
fn shown_path(path: &str, names: &HashMap<String, usize>) -> String {
    if path.is_empty() {
        return ".".to_owned();
    }

    let path = Path::new(path);
    let Some(name) = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
    else {
        return path.to_string_lossy().into_owned();
    };

    if names.get(&name).copied().unwrap_or(0) <= 1 {
        return name;
    }

    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or_else(
            || format!("./{name}"),
            |parent| format!("{}/{}", parent.to_string_lossy(), name),
        )
}

/// The lines a terminal is given, in the two shapes the themes allow.
#[derive(Clone, Copy)]
struct Glyphs {
    /// The corner a lane opens with.
    open: char,
    /// The corner a lane closes with.
    close: char,
    /// The crossing a row's merge makes where its line runs on down the lane.
    join: char,
    /// A lane's horizontal run.
    horizontal: char,
}

impl Glyphs {
    /// The glyphs `choice` draws with: box drawing where the terminal carries it, ASCII everywhere else.
    const fn of(choice: ThemeChoice) -> Self {
        match choice {
            ThemeChoice::Pretty => Self {
                open: '╮',
                close: '╯',
                join: '┤',
                horizontal: '-',
            },
            ThemeChoice::Text | ThemeChoice::Simple | ThemeChoice::DesktopFriendly => Self {
                open: '.',
                close: '\'',
                join: '+',
                horizontal: '-',
            },
        }
    }
}

/// The colour a lane cycles through, by its place from the chain.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    /// Nothing is drawn in a colour of its own.
    Plain,
    /// The first lane.
    Green,
    /// The second lane.
    Magenta,
    /// The third lane.
    Yellow,
    /// The fourth lane.
    Cyan,
    /// The hash and the local source.
    White,
}

impl Tone {
    /// The colour lane `id` stands on.
    const fn lane(id: usize) -> Self {
        match id % 4 {
            0 => Self::Green,
            1 => Self::Magenta,
            2 => Self::Yellow,
            _ => Self::Cyan,
        }
    }
}

/// What a colour is, and whether it is bright, bold or italic.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Ink {
    /// The colour.
    tone: Tone,
    /// Whether it is the bright one.
    bright: bool,
    /// Whether the text is bold.
    bold: bool,
    /// Whether the text is italic.
    italic: bool,
}

impl Ink {
    /// No colour at all.
    const fn plain() -> Self {
        Self {
            tone: Tone::Plain,
            bright: false,
            bold: false,
            italic: false,
        }
    }

    /// A variant's hash.
    const fn hash() -> Self {
        Self {
            tone: Tone::White,
            bright: true,
            bold: true,
            italic: false,
        }
    }

    /// What a variant says.
    const fn message() -> Self {
        Self {
            tone: Tone::Plain,
            bright: false,
            bold: false,
            italic: true,
        }
    }

    /// The unrecorded work.
    const fn work() -> Self {
        Self {
            tone: Tone::Cyan,
            bright: true,
            bold: false,
            italic: false,
        }
    }

    /// A lane's line.
    const fn line(tone: Tone) -> Self {
        Self {
            tone,
            bright: false,
            bold: false,
            italic: false,
        }
    }

    /// A lane's node.
    const fn node(tone: Tone) -> Self {
        Self {
            tone,
            bright: true,
            bold: false,
            italic: false,
        }
    }

    /// A source capsule.
    const fn source(side: Side) -> Self {
        Self {
            tone: match side {
                Side::Local => Tone::White,
                Side::Origin => Tone::Cyan,
                Side::Same => Tone::Green,
            },
            bright: true,
            bold: true,
            italic: false,
        }
    }
}

/// One column of a line.
#[derive(Clone, Copy)]
struct Cell {
    /// The character drawn here.
    ch: char,
    /// How it is drawn.
    ink: Ink,
    /// Whether the column is the second half of a wide character and is not drawn itself.
    covered: bool,
}

impl Cell {
    /// A column nothing is drawn in.
    const fn blank() -> Self {
        Self {
            ch: ' ',
            ink: Ink::plain(),
            covered: false,
        }
    }
}

/// Draws one row: its version hash, the variant hash when asked, its lane glyphs, its source, and
/// its words.
// A row needs the drawing it stands in, the lanes around it, the sources it may name, and the words
// the run asked for, so the count is what the line is made of rather than a signature written long.
#[allow(clippy::too_many_arguments)]
fn render_row(
    index: usize,
    row: &Row,
    lanes: &[Lane],
    widest: usize,
    under: bool,
    result: &ResultVcsIndexLookback,
    options: &Options,
    names: &HashMap<String, usize>,
    glyphs: Glyphs,
) -> String {
    let mut line: Vec<Cell> = Vec::new();
    let start = if options.variant_hash {
        let _ = write(&mut line, 0, &row.variant_label, Ink::hash());
        let _ = write(&mut line, HASH + 1, &row.label, Ink::hash());
        HASH * 2 + 2
    } else {
        let _ = write(&mut line, 0, &row.label, Ink::hash());
        HASH + 1
    };

    let width = widest * 2 + 1;
    let mut graph = vec![Cell::blank(); width];

    let branch = !row.spine && row.mood.is_none();
    if row.mood.is_some() {
        put(&mut graph, 0, '*', Ink::work());
    } else if branch {
        // A branch above the chain's first row has no spine to draw through it.
        if under {
            put(&mut graph, 0, '|', Ink::line(Tone::lane(0)));
        }
    } else {
        put(&mut graph, 0, 'o', Ink::node(Tone::lane(0)));
    }

    for lane in lanes {
        let ink = Ink::line(Tone::lane(lane.id));
        let node = Ink::node(Tone::lane(lane.id));
        let at = lane.id * 2;

        if index == lane.open && lane.open < lane.close && !lane.nodes.contains(&index) {
            run(&mut graph, at, glyphs.horizontal, ink);
            put(&mut graph, at, glyphs.open, ink);
        } else if index == lane.close {
            run(&mut graph, at, glyphs.horizontal, ink);
            put(&mut graph, at, glyphs.close, ink);
        } else if lane.joins.contains(&index) {
            run(&mut graph, at, glyphs.horizontal, ink);
            put(&mut graph, at, glyphs.join, ink);
        } else if lane.nodes.contains(&index) {
            put(&mut graph, at, 'o', node);
        } else if index > lane.open && index < lane.close {
            put(&mut graph, at, '|', ink);
        }
    }

    for (offset, cell) in graph.iter().enumerate() {
        put(&mut line, start + offset, cell.ch, cell.ink);
    }

    let mut at = start + width;
    if options.source {
        for source in sources_of_row(row, result) {
            let path = shown_path(source.path, names);
            let capsule = match (source.side, path.as_str()) {
                (Side::Local, ".") => "(LOCAL)".to_owned(),
                (Side::Local, _) => format!("(LOCAL:{path})"),
                (Side::Origin, ".") => "(ORIGIN)".to_owned(),
                (Side::Origin, _) => format!("(ORIGIN:{path})"),
                (Side::Same, _) => format!("({path})"),
            };
            at = write(&mut line, at + 1, &capsule, Ink::source(source.side));
        }
    }

    // The local names of the tree are drawn on the row of the version the chain records: a name is
    // this Workspace's label for the tree, not a fact about the variant it is drawn beside.
    if options.source
        && result
            .levels
            .first()
            .map(|level| level.variant.hash.as_str())
            .or_else(|| result.first.as_ref().map(|first| first.hash.as_str()))
            == Some(row.hash.as_str())
    {
        for status_ref in &result.refs {
            let capsule = if status_ref.current {
                format!("(current:{})", status_ref.name)
            } else {
                format!("(REF:{})", status_ref.name)
            };

            at = write(&mut line, at + 1, &capsule, Ink::source(Side::Local));
        }
    }

    if !row.creator.is_empty() {
        at = write(&mut line, at + 1, &row.creator, Ink::plain());
        put(&mut line, at, ':', Ink::plain());
        at += 1;
    }

    if !row.message.is_empty() {
        write(&mut line, at + 1, &row.message, Ink::message());
    }

    render(&line)
}

/// Fills the run from the spine to the lane at `at`, leaving what another lane has already drawn.
///
/// A corner or a line another lane stands on is kept, so runs meet at `o-╮-╮` rather than being
/// painted over, and a column a closed lane left empty is filled rather than left as a gap.
fn run(graph: &mut [Cell], at: usize, ch: char, ink: Ink) {
    for cell in graph.iter_mut().take(at).skip(1) {
        if cell.ch == ' ' && !cell.covered {
            *cell = Cell {
                ch,
                ink,
                covered: false,
            };
        }
    }
}

/// Puts `ch` at `column`, growing the line as far as it has to.
fn put(line: &mut Vec<Cell>, column: usize, ch: char, ink: Ink) {
    while line.len() <= column {
        line.push(Cell::blank());
    }

    if line[column].covered {
        return;
    }

    line[column] = Cell {
        ch,
        ink,
        covered: false,
    };
}

/// Writes `text` from `column`, and answers the column just after it.
fn write(line: &mut Vec<Cell>, column: usize, text: &str, ink: Ink) -> usize {
    let mut at = column;

    for ch in text.chars() {
        let wide = ch.width().unwrap_or(1).max(1);
        put(line, at, ch, ink);

        if wide > 1 {
            while line.len() <= at + 1 {
                line.push(Cell::blank());
            }
            line[at + 1] = Cell {
                ch: ' ',
                ink,
                covered: true,
            };
        }

        at += wide;
    }

    at
}

/// One line of the drawing as the terminal is given it.
fn render(line: &[Cell]) -> String {
    let end = line
        .iter()
        .rposition(|cell| cell.covered || cell.ch != ' ')
        .map_or(0, |at| at + 1);

    let mut said = String::new();
    let mut at = 0;
    while at < end {
        let ink = line[at].ink;
        let mut run = String::new();
        while at < end && line[at].ink == ink {
            if !line[at].covered {
                run.push(line[at].ch);
            }
            at += 1;
        }

        if !run.is_empty() {
            said.push_str(&styled(&run, ink));
        }
    }

    said
}

/// `text` in `ink`, as the terminal is given it.
fn styled(text: &str, ink: Ink) -> String {
    if text.is_empty() {
        return String::new();
    }

    let mut painted = text.normal();
    painted = match (ink.tone, ink.bright) {
        (Tone::Plain, _) => painted,
        (Tone::Green, false) => painted.green(),
        (Tone::Green, true) => painted.bright_green(),
        (Tone::Magenta, false) => painted.magenta(),
        (Tone::Magenta, true) => painted.bright_magenta(),
        (Tone::Yellow, false) => painted.yellow(),
        (Tone::Yellow, true) => painted.bright_yellow(),
        (Tone::Cyan, false) => painted.cyan(),
        (Tone::Cyan, true) => painted.bright_cyan(),
        (Tone::White, false) => painted.white(),
        (Tone::White, true) => painted.bright_white(),
    };
    if ink.bold {
        painted = painted.bold();
    }
    if ink.italic {
        painted = painted.italic();
    }

    painted.to_string()
}

#[cfg(test)]
mod tests {
    use librorolala::vcs::{BasedVariant, LevelView, TopKind, VariantView};
    use rorolala_utils_cli_theme::ThemeChoice;

    use super::{Glyphs, Options, draw_with};
    use crate::vcs_index::cmd_vcs_index_lookback::{ResultVcsIndexLookback, SourceEntry};

    /// A variant named by `hash` that says `message`.
    fn variant(hash: &str, creator: &str, message: &str) -> VariantView {
        VariantView {
            hash: hash.to_owned(),
            join: None,
            base: None,
            creator: creator.to_owned(),
            message: message.to_owned(),
        }
    }

    /// A variant named by `hash`, over `base`, merging in `join` when one is named.
    fn based(
        hash: &str,
        base: &str,
        join: Option<&str>,
        creator: &str,
        message: &str,
    ) -> VariantView {
        VariantView {
            hash: hash.to_owned(),
            join: join.map(str::to_owned),
            base: Some(base.to_owned()),
            creator: creator.to_owned(),
            message: message.to_owned(),
        }
    }

    /// A level: its version's number, its spine, and what it merges in.
    fn level(number: u64, spine: VariantView, merged: Vec<VariantView>) -> LevelView {
        LevelView {
            number,
            variant: spine,
            merged,
        }
    }

    /// The chain a test draws, without a file behind it.
    fn chain(levels: Vec<LevelView>, first: Option<VariantView>) -> ResultVcsIndexLookback {
        let top = levels
            .iter()
            .map(|level| level.number.saturating_add(1))
            .chain(first.as_ref().map(|_| 0))
            .max()
            .unwrap_or(0);
        let version_hashes = (0..=top)
            .map(|version| (version, format!("{:07x}", 0x0100_0000 + version)))
            .collect();

        ResultVcsIndexLookback {
            levels,
            top: TopKind::Version,
            origin: None,
            first,
            version_hashes,
            unjoined: Vec::new(),
            standing: None,
            local: None,
            owner: None,
            sources: Vec::new(),
            refs: Vec::new(),
        }
    }

    /// The drawing, with the box-drawing glyphs, as the plain text of each line.
    fn shown(result: &ResultVcsIndexLookback) -> Vec<String> {
        shown_with(result, &Options::default())
    }

    /// The drawing with the options a test states, as the plain text of each line.
    fn shown_with(result: &ResultVcsIndexLookback, options: &Options) -> Vec<String> {
        draw_with(result, options, Glyphs::of(ThemeChoice::Pretty))
            .iter()
            .map(|line| plain(line))
            .collect()
    }

    /// A line without the codes the terminal is given.
    fn plain(line: &str) -> String {
        let mut said = String::new();
        let mut skipping = false;
        for ch in line.chars() {
            if skipping {
                skipping = ch != 'm';
                continue;
            }
            if ch == '\u{1b}' {
                skipping = true;
                continue;
            }
            said.push(ch);
        }

        said
    }

    #[test]
    fn a_chain_is_a_hash_a_node_and_its_words() {
        let result = chain(
            vec![level(1, variant("a3f1c2d", "Weicao", "Add"), Vec::new())],
            None,
        );

        assert_eq!(shown(&result), ["1000002 o Weicao: Add"]);
    }

    #[test]
    fn the_variant_hash_is_drawn_left_of_the_version_hash_when_asked() {
        let result = chain(
            vec![level(1, variant("a3f1c2d", "Weicao", "Add"), Vec::new())],
            None,
        );
        let options = Options {
            variant_hash: true,
            ..Options::default()
        };

        assert_eq!(
            shown_with(&result, &options),
            ["a3f1c2d 1000002 o Weicao: Add"]
        );
    }

    /// A row both sides name takes the remote's path, since the local name of a root is empty.
    #[test]
    fn a_row_both_sides_name_takes_the_remote_name() {
        let mut result = chain(
            vec![level(1, variant("a3f1c2d", "Weicao", "Add"), Vec::new())],
            None,
        );
        result.local = Some(String::new());
        result.sources = vec![
            SourceEntry {
                variant: "a3f1c2d".to_owned(),
                side: "local".to_owned(),
                path: String::new(),
                uuid: "one".to_owned(),
            },
            SourceEntry {
                variant: "a3f1c2d".to_owned(),
                side: "origin".to_owned(),
                path: "dev".to_owned(),
                uuid: "one".to_owned(),
            },
        ];

        assert_eq!(shown(&result), ["1000002 o (dev) Weicao: Add"]);
    }

    /// Two entries with different identities are both named, the local one first.
    #[test]
    fn a_row_named_by_each_side_alone_draws_both_names() {
        let mut result = chain(
            vec![level(1, variant("a3f1c2d", "Weicao", "Add"), Vec::new())],
            None,
        );
        result.sources = vec![
            SourceEntry {
                variant: "a3f1c2d".to_owned(),
                side: "local".to_owned(),
                path: "art.psd".to_owned(),
                uuid: "one".to_owned(),
            },
            SourceEntry {
                variant: "a3f1c2d".to_owned(),
                side: "origin".to_owned(),
                path: "dev.psd".to_owned(),
                uuid: "two".to_owned(),
            },
        ];

        assert_eq!(
            shown(&result),
            ["1000002 o (LOCAL:art.psd) (ORIGIN:dev.psd) Weicao: Add"]
        );
    }

    /// A root named only here is drawn as the root rather than as nothing.
    #[test]
    fn a_local_root_row_names_the_root() {
        let mut result = chain(
            vec![level(1, variant("a3f1c2d", "Weicao", "Add"), Vec::new())],
            None,
        );
        result.sources = vec![SourceEntry {
            variant: "a3f1c2d".to_owned(),
            side: "local".to_owned(),
            path: String::new(),
            uuid: "one".to_owned(),
        }];

        assert_eq!(shown(&result), ["1000002 o (LOCAL) Weicao: Add"]);
    }

    #[test]
    fn a_branch_opens_above_its_node_and_closes_into_the_spine() {
        let result = chain(
            vec![
                level(
                    2,
                    based("b2c4e6f", "c1e9a3b", Some("d4b7c8e"), "Weicao", "Add"),
                    Vec::new(),
                ),
                level(
                    1,
                    variant("c1e9a3b", "Weicao", "Base"),
                    vec![based("d4b7c8e", "c1e9a3b", None, "SmallFox", "Fix")],
                ),
            ],
            None,
        );

        assert_eq!(
            shown(&result),
            [
                "1000003 o-╮ Weicao: Add",
                "1000001 | o SmallFox: Fix",
                "1000002 o-╯ Weicao: Base",
            ]
        );
    }

    #[test]
    fn an_unjoined_variant_opens_at_its_own_node_and_closes_into_its_base_version() {
        let mut result = chain(
            vec![
                level(
                    4,
                    based("7dd7d44", "50d3d16", None, "Weicao", "NEXT"),
                    Vec::new(),
                ),
                level(
                    3,
                    based("50d3d16", "c23713a", None, "Weicao", "A"),
                    Vec::new(),
                ),
                level(
                    2,
                    based("c23713a", "d592307", None, "Weicao", "track"),
                    Vec::new(),
                ),
                level(
                    1,
                    based("d592307", "d10d15b", None, "Weicao", "First Init"),
                    Vec::new(),
                ),
                level(
                    0,
                    based("d10d15b", "2abe3b2", None, "Weicao", "OK"),
                    Vec::new(),
                ),
            ],
            Some(variant("2abe3b2", "Weicao", "First")),
        );
        result.unjoined = vec![
            BasedVariant {
                number: 4,
                version: "db8118".to_owned(),
                variant: based("f1142bf", "50d3d16", None, "Weicao", "fine"),
            },
            BasedVariant {
                number: 3,
                version: "51cfb4".to_owned(),
                variant: based("3c8d795", "c23713a", None, "Weicao", "ok"),
            },
        ];

        assert_eq!(
            shown(&result),
            [
                "db8118    o   Weicao: fine",
                "1000005 o |   Weicao: NEXT",
                "51cfb4  | | o Weicao: ok",
                "1000004 o-╯ | Weicao: A",
                "1000003 o---╯ Weicao: track",
                "1000002 o     Weicao: First Init",
                "1000001 o     Weicao: OK",
                "1000000 o     Weicao: First",
            ]
        );
    }

    #[test]
    fn a_merge_into_a_branch_runs_down_that_branch_to_where_it_grew_from() {
        let result = chain(
            vec![
                level(
                    2,
                    based(
                        "79ccb06",
                        "7ef67b8",
                        Some("63d7af8"),
                        "Weicao",
                        "Merge the appended text",
                    ),
                    Vec::new(),
                ),
                level(
                    1,
                    based("7ef67b8", "cd03996", Some("15055f4"), "Weicao", "Merge"),
                    vec![based(
                        "63d7af8",
                        "15055f4",
                        None,
                        "SmallFox",
                        "Check the new build",
                    )],
                ),
                level(
                    0,
                    based(
                        "cd03996",
                        "c19ea80",
                        None,
                        "SmallFox",
                        "Derive from the read-only copy",
                    ),
                    vec![based(
                        "15055f4",
                        "c19ea80",
                        None,
                        "SmallFox",
                        "Branch from the first version",
                    )],
                ),
            ],
            Some(variant("c19ea80", "Weicao", "Add the first README")),
        );

        assert_eq!(
            shown(&result),
            [
                "1000003 o-╮ Weicao: Merge the appended text",
                "1000001 | o SmallFox: Check the new build",
                "1000002 o-┤ Weicao: Merge",
                "1000000 | o SmallFox: Branch from the first version",
                "1000001 o | SmallFox: Derive from the read-only copy",
                "1000000 o-╯ Weicao: Add the first README",
            ]
        );
    }

    #[test]
    fn a_real_chain_top_row_names_the_top_version() {
        use librorolala::vcs::{
            ComputeBlake3 as _, Creator, Message, VCSIndex, Version, read_chain, short_hash,
        };

        let dir = std::env::temp_dir().join(format!("rola-cov-graph-real-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let index = VCSIndex::create(dir.clone());
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let creator = Creator::try_from("me").unwrap();
        let message = Message::try_from("did").unwrap();
        runtime.block_on(index.write(creator.clone())).unwrap();
        runtime.block_on(index.write(message.clone())).unwrap();
        runtime.block_on(index.write(Version::root())).unwrap();
        let first = Version::root().new_variant(
            [1_u8; 32],
            creator.compute_blake3(),
            message.compute_blake3(),
        );
        runtime.block_on(index.write(first.clone())).unwrap();
        let first_version = first.new_version();
        runtime
            .block_on(index.write(first_version.clone()))
            .unwrap();
        let second = first_version.new_variant(
            [2_u8; 32],
            creator.compute_blake3(),
            message.compute_blake3(),
        );
        runtime.block_on(index.write(second.clone())).unwrap();
        let second_version_key = runtime.block_on(index.write(second.new_version())).unwrap();

        let lookback = read_chain(&index, &runtime, second_version_key, None).unwrap();
        let result = ResultVcsIndexLookback {
            levels: lookback.levels,
            top: lookback.top,
            origin: lookback.origin,
            first: lookback.first,
            version_hashes: lookback.version_hashes,
            unjoined: Vec::new(),
            standing: None,
            local: None,
            owner: None,
            sources: Vec::new(),
            refs: Vec::new(),
        };

        let top = *result.version_hashes.keys().max().unwrap();
        let lines = shown(&result);
        assert!(lines[0].starts_with(short_hash(&result.version_hashes[&top])));
        assert!(
            lines
                .last()
                .unwrap()
                .starts_with(short_hash(&result.version_hashes[&0]))
        );
        assert_ne!(result.version_hashes[&top], result.version_hashes[&0]);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
