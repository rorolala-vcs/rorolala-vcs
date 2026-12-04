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
}

impl Default for Options {
    fn default() -> Self {
        Self {
            message: true,
            creator: true,
            max_message_length: DEFAULT_MESSAGE_LENGTH,
            source: true,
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

    rows.iter()
        .enumerate()
        .map(|(index, row)| render_row(index, row, &lanes, widest, result, options, &names, glyphs))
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
    /// The seven characters the row shows.
    label: String,
    /// Who made it, or nothing when the run leaves that out.
    creator: String,
    /// What it says, already cut to the length the run asked for.
    message: String,
    /// The variant it merges in, as a hash.
    join: Option<String>,
    /// Whether the variant it merges in is drawn as a row of its own.
    join_drawn: bool,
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
            for merged in &level.merged {
                group.push(variant_row(merged, options, false));
            }
        }
        for unjoined in result.unjoined.iter().filter(|one| one.number == number) {
            group.push(variant_row(&unjoined.variant, options, false));
        }
        if let Some(level) = level {
            produced.insert(number.saturating_add(1), rows.len() + group.len());
            group.push(variant_row(&level.variant, options, true));
        }

        rows.append(&mut group);
    }

    if let Some(first) = &result.first {
        produced.insert(0, rows.len());
        rows.push(variant_row(first, options, true));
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
fn variant_row(variant: &VariantView, options: &Options, spine: bool) -> Row {
    Row {
        hash: variant.hash.clone(),
        label: short_hash(&variant.hash).to_owned(),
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
}

/// The lanes the rows open, top to bottom.
fn lanes(rows: &[Row]) -> Vec<Lane> {
    let spines: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.spine || row.mood.is_some())
        .map(|(index, _)| index)
        .collect();

    let mut lanes = Vec::new();
    let mut id = 1;

    for (index, row) in rows.iter().enumerate() {
        if row.spine || row.mood.is_some() {
            continue;
        }

        // A branch opens at the spine row above it and closes into the spine row below it, so its
        // line runs beside the chain for exactly the rows between the two.
        let open = spines
            .iter()
            .rev()
            .find(|at| **at < index)
            .copied()
            .unwrap_or(index);
        let close = spines
            .iter()
            .find(|at| **at > index)
            .copied()
            .unwrap_or_else(|| rows.len().saturating_sub(1));

        lanes.push(Lane {
            id,
            open,
            close,
            nodes: vec![index],
        });
        id += 1;
    }

    // A recorded merge runs from the row that records it down to the row it merged in. A branch
    // already opens that lane when the target is its own spine, so only the ones left over are
    // opened here.
    let position: HashMap<&str, usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| !row.hash.is_empty())
        .map(|(index, row)| (row.hash.as_str(), index))
        .collect();
    for (source, row) in rows.iter().enumerate() {
        let Some(join) = &row.join else {
            continue;
        };
        let Some(&target) = position.get(join.as_str()) else {
            continue;
        };
        if target <= source {
            continue;
        }

        let covered = lanes.iter().any(|lane| {
            lane.close == target && (lane.nodes.contains(&source) || lane.open == source)
        });
        if covered {
            continue;
        }

        lanes.push(Lane {
            id,
            open: source,
            close: target,
            nodes: Vec::new(),
        });
        id += 1;
    }

    lanes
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

/// The source capsule a row carries, when it carries one.
fn source_of<'a>(row: &Row, result: &'a ResultVcsIndexLookback) -> Option<SourceRef<'a>> {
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
        if let Some(top) = result.levels.first()
            && let Some(entry) = result
                .sources
                .iter()
                .find(|entry| entry.variant == top.variant.hash && entry.side == "local")
        {
            return Some(SourceRef {
                side: Side::Local,
                path: &entry.path,
            });
        }

        return local.map(|path| SourceRef {
            side: Side::Local,
            path,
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

        if let Some(local_entry) = local_entry {
            if let Some(origin_entry) = origin_entry
                && origin_entry.uuid == local_entry.uuid
            {
                return Some(SourceRef {
                    side: Side::Same,
                    path: &local_entry.path,
                });
            }

            return Some(SourceRef {
                side: Side::Local,
                path: &local_entry.path,
            });
        }

        return origin_entry.map(|entry| SourceRef {
            side: Side::Origin,
            path: &entry.path,
        });
    }

    if row.origin
        && local_row
        && !pending
        && let Some(path) = local
    {
        return Some(SourceRef {
            side: Side::Same,
            path,
        });
    }

    if row.origin
        && let Some(path) = origin
    {
        return Some(SourceRef {
            side: Side::Origin,
            path,
        });
    }

    if local_row
        && !pending
        && let Some(path) = local
    {
        return Some(SourceRef {
            side: Side::Local,
            path,
        });
    }

    None
}

/// How many times each file name is used by the capsules, so a repeated one is written with its
/// directory.
fn capsule_names(rows: &[Row], result: &ResultVcsIndexLookback) -> HashMap<String, usize> {
    let mut names = HashMap::new();

    for row in rows {
        let Some(source) = source_of(row, result) else {
            continue;
        };

        let name = Path::new(source.path).file_name().map_or_else(
            || source.path.to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        *names.entry(name).or_insert(0) += 1;
    }

    names
}

/// The path a capsule shows: the file's name, a repeated name's directory too, and `./NAME` when
/// there is no directory above it.
fn shown_path(path: &str, names: &HashMap<String, usize>) -> String {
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
                horizontal: '-',
            },
            ThemeChoice::Text | ThemeChoice::Simple | ThemeChoice::DesktopFriendly => Self {
                open: '.',
                close: '\'',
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

/// Draws one row: its hash, its lane glyphs, its source, and its words.
// A row needs the drawing it stands in, the lanes around it, the sources it may name, and the words
// the run asked for, so the count is what the line is made of rather than a signature written long.
#[allow(clippy::too_many_arguments)]
fn render_row(
    index: usize,
    row: &Row,
    lanes: &[Lane],
    widest: usize,
    result: &ResultVcsIndexLookback,
    options: &Options,
    names: &HashMap<String, usize>,
    glyphs: Glyphs,
) -> String {
    let mut line: Vec<Cell> = Vec::new();
    write(&mut line, 0, &row.label, Ink::hash());

    let start = HASH + 1;
    let width = widest * 2 + 1;
    let mut graph = vec![Cell::blank(); width];

    let branch = !row.spine && row.mood.is_none();
    if row.mood.is_some() {
        put(&mut graph, 0, '*', Ink::work());
    } else if branch {
        put(&mut graph, 0, '|', Ink::line(Tone::lane(0)));
    } else {
        put(&mut graph, 0, 'o', Ink::node(Tone::lane(0)));
    }

    for lane in lanes {
        let ink = Ink::line(Tone::lane(lane.id));
        let node = Ink::node(Tone::lane(lane.id));
        let at = lane.id * 2;

        if index == lane.open && lane.open < lane.close {
            // The runs stand between the lanes, so a corner another lane has already drawn is not
            // overwritten: `o-╮-╮`, never `o---╮`.
            for column in (1..at).step_by(2) {
                put(&mut graph, column, glyphs.horizontal, ink);
            }
            put(&mut graph, at, glyphs.open, ink);
        } else if index == lane.close {
            for column in (1..at).step_by(2) {
                put(&mut graph, column, glyphs.horizontal, ink);
            }
            put(&mut graph, at, glyphs.close, ink);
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
    if options.source
        && let Some(source) = source_of(row, result)
    {
        let path = shown_path(source.path, names);
        let capsule = match source.side {
            Side::Local => format!("(LOCAL:{path})"),
            Side::Origin => format!("(ORIGIN:{path})"),
            Side::Same => format!("({path})"),
        };
        at = write(&mut line, at + 1, &capsule, Ink::source(source.side));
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
    use librorolala::vcs::{LevelView, TopKind, VariantView};
    use rorolala_utils_cli_theme::ThemeChoice;

    use super::{Glyphs, Options, draw_with};
    use crate::vcs_index::cmd_vcs_index_lookback::ResultVcsIndexLookback;

    /// A variant named by `hash` that says `message`.
    fn variant(hash: &str, creator: &str, message: &str) -> VariantView {
        VariantView {
            hash: hash.to_owned(),
            join: None,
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
        ResultVcsIndexLookback {
            levels,
            top: TopKind::Version,
            origin: None,
            first,
            unjoined: Vec::new(),
            standing: None,
            local: None,
            sources: Vec::new(),
        }
    }

    /// The drawing, with the box-drawing glyphs, as the plain text of each line.
    fn shown(result: &ResultVcsIndexLookback) -> Vec<String> {
        draw_with(result, &Options::default(), Glyphs::of(ThemeChoice::Pretty))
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

        assert_eq!(shown(&result), ["a3f1c2d o Weicao: Add"]);
    }

    #[test]
    fn a_branch_opens_above_its_node_and_closes_into_the_spine() {
        let result = chain(
            vec![
                level(2, variant("b2c4e6f", "Weicao", "Add"), Vec::new()),
                level(
                    1,
                    variant("c1e9a3b", "Weicao", "Base"),
                    vec![variant("d4b7c8e", "SmallFox", "Fix")],
                ),
            ],
            None,
        );

        assert_eq!(
            shown(&result),
            [
                "b2c4e6f o-╮ Weicao: Add",
                "d4b7c8e | o SmallFox: Fix",
                "c1e9a3b o-╯ Weicao: Base",
            ]
        );
    }
}
