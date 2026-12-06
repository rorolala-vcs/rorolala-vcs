//! Drawing a command's help from a usage language document.
//!
//! A help document is parsed by `mingling::usage_lang`, and this module lays the AST out
//! as tables. The untitled first section is the usage row, with the document description
//! beside it. Every other section starts with its title and a rule, then one row per item.
//! A row's left side is a name and its parameters, and every section shares the description
//! column, so the descriptions line up. Command and flag rows are set in, annotations span
//! the line, and an empty annotation keeps the groups of a section apart.
//!
//! Wrapping lives here rather than in the document because the width is known only at run
//! time, and because a document describes a command rather than the shape of the page it is
//! printed on. The two headings the usage language fixes, `FLAGS` and `COMMANDS`, are handed
//! in by the program: they are its catalogue's, not this crate's.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use mingling::usage_lang::{
    Argument, Flag, Group, GroupMode, Item, Section, Usage, UsageLang, UsagePart,
};
use unicode_width::UnicodeWidthChar as _;

/// The columns a command or flag row is set in from the left edge.
const INDENT: usize = 2;
/// The columns between a name, its parameters and the description that follows.
const GAP: usize = 2;
/// The narrowest description column a table is drawn with.
///
/// Below this the columns leave too little for the words, so the help falls back to setting
/// each description below its row instead.
const MIN_DESCRIPTION: usize = 16;
/// The narrowest layout drawn, so that aligned columns still exist on a narrow terminal.
const MIN_WIDTH: usize = 32;

/// The words a help page is laid out with, in the run's language.
///
/// A document states what a command takes and means; these are the headings it names
/// without describing, which each program says in its own catalogue.
pub struct Words {
    /// The heading of a section the document titles `FLAGS`.
    pub flags: String,
    /// The heading of a section the document titles `COMMANDS` or `SUBCOMMANDS`.
    pub commands: String,
}

/// Draws `source` as the help of `command_prefix`.
///
/// `command_prefix` is the run of command words in front of the command the document
/// describes, `"rola account current"` for the document of `ls`, for instance. It is
/// written before every usage line; an empty prefix is written as nothing, which is what
/// the program's own help asks for.
///
/// A document that does not parse is returned as it was written: help is what a failing
/// build must still be able to say, and a reader is better served by the source than by
/// an empty screen.
#[must_use]
pub fn render(source: &str, command_prefix: &str, words: &Words) -> String {
    render_with_width(source, command_prefix, words, terminal_width())
}

/// The width the help is laid out to.
fn terminal_width() -> usize {
    crate::table::terminal_width().max(MIN_WIDTH)
}

/// Draws `source` to `width` columns.
/// Draws `source` to `width` columns.
fn render_with_width(source: &str, command_prefix: &str, words: &Words, width: usize) -> String {
    let Ok(document) = UsageLang::try_from(source) else {
        return source.to_string();
    };

    let sections: Vec<SectionRows> = document
        .sections
        .iter()
        .enumerate()
        .map(|(index, section)| section_rows(section, index, command_prefix, words))
        .filter(|section| !section.rows.is_empty())
        .collect();

    let intro = sections.first().filter(|section| section.title.is_none());
    let body: Vec<&SectionRows> = sections
        .iter()
        .filter(|section| section.title.is_some())
        .collect();

    let mut body_width = 0;
    for section in &body {
        body_width = body_width.max(local_width(section));
    }
    let intro_width = intro.map_or(0, local_width);
    let intro_in_table = intro.is_some() && intro_width + GAP + MIN_DESCRIPTION <= width;
    let left_width = if intro_in_table {
        body_width.max(intro_width)
    } else {
        body_width
    };
    let description_width = width.saturating_sub(left_width + GAP);

    if description_width < MIN_DESCRIPTION {
        return render_stacked(&sections, width);
    }

    let mut out = String::new();
    let first = intro.is_none();
    if let Some(intro) = intro {
        if intro_in_table {
            out.push_str(&draw_table(intro, left_width, description_width));
        } else {
            out.push_str(&draw_stacked(intro, width));
        }
    }

    let mut first_body = true;
    for section in &body {
        if first_body {
            if !first {
                let tight = intro.is_some_and(|intro| {
                    let line_width = if intro_in_table {
                        description_width
                    } else {
                        width.saturating_sub(INDENT * 2)
                    };
                    description_lines(intro, line_width) > 1
                });
                out.push_str(if tight { "\n" } else { "\n\n" });
            }
        } else {
            out.push_str("\n\n");
        }
        out.push_str(&draw_table(section, left_width, description_width));
        first_body = false;
    }

    out
}

/// The columns a section's left side takes.
const fn local_width(section: &SectionRows) -> usize {
    section.indent_width
        + section.name_width
        + if section.params_width > 0 {
            GAP + section.params_width
        } else {
            0
        }
}

/// One section, ready to be drawn.
struct SectionRows {
    /// The title, or `None` for the untitled first section.
    title: Option<String>,
    /// The items, in source order.
    rows: Vec<Row>,
    /// The widest name among the entries.
    name_width: usize,
    /// The widest parameter run among the entries.
    params_width: usize,
    /// The columns a command or flag row starts after.
    indent_width: usize,
}

/// One line of a section.
enum Row {
    /// A line the document left empty.
    Blank,
    /// An annotation that spans the row.
    Span(String),
    /// A name, its parameters and the description beside them.
    Entry(Entry),
}

/// One entry in a section.
struct Entry {
    /// The command or flag name, in the theme's inline language.
    name: String,
    /// What follows the name, or nothing.
    params: String,
    /// The description, in the theme's inline language.
    description: Option<String>,
    /// Whether the row starts after [`INDENT`].
    indent: bool,
}

/// Turns one section into rows.
fn section_rows(section: &Section, index: usize, prefix: &str, words: &Words) -> SectionRows {
    let intro = index == 0 && section.title.is_none();
    let title = if intro {
        None
    } else {
        Some(section_title(section.title.as_deref().unwrap_or_default(), words).to_uppercase())
    };
    let rows = if intro {
        intro_rows(section, prefix)
    } else {
        body_rows(section)
    };

    let mut name_width = 0;
    let mut params_width = 0;
    let mut indent_width = 0;
    for row in &rows {
        if let Row::Entry(entry) = row {
            name_width = name_width.max(display_width(&entry.name));
            params_width = params_width.max(display_width(&entry.params));
            if entry.indent {
                indent_width = INDENT;
            }
        }
    }

    SectionRows {
        title,
        rows,
        name_width,
        params_width,
        indent_width,
    }
}

/// The untitled first section: the usage row and any annotations before it.
fn intro_rows(section: &Section, prefix: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut description = document_description(section);

    for item in &section.items {
        match item {
            Item::Usage(usage) => {
                rows.push(Row::Entry(Entry {
                    name: format_usage_name(prefix, usage),
                    params: format_usage_params(usage),
                    description: description.take().or_else(|| usage.description.clone()),
                    indent: false,
                }));
            }
            Item::Text(text) => {
                if text.is_empty() || text.starts_with("# ") {
                    continue;
                }
                rows.push(Row::Span(text.clone()));
            }
            _ => {
                if let Some(Row::Entry(mut entry)) = entry_row(item) {
                    entry.indent = false;
                    rows.push(Row::Entry(entry));
                }
            }
        }
    }

    rows
}

/// A titled section: every item in source order.
fn body_rows(section: &Section) -> Vec<Row> {
    let mut rows = Vec::new();

    for item in &section.items {
        if let Some(row) = entry_row(item) {
            rows.push(row);
            continue;
        }

        match item {
            Item::Text(text) if text.is_empty() => rows.push(Row::Blank),
            Item::Text(text) => rows.push(Row::Span(text.clone())),
            Item::Usage(usage) => rows.push(Row::Entry(Entry {
                name: format_usage_name("", usage),
                params: format_usage_params(usage),
                description: usage.description.clone(),
                indent: true,
            })),
            _ => {}
        }
    }

    rows
}

/// One flag, subcommand or listed usage with a description.
fn entry_row(item: &Item) -> Option<Row> {
    match item {
        Item::Flag(entry) => Some(Row::Entry(Entry {
            name: format_flag_names(&entry.flag),
            params: format_flag_params(&entry.flag),
            description: entry.description.clone(),
            indent: true,
        })),
        Item::Subcommand(subcommand) => Some(Row::Entry(Entry {
            name: format_names(&subcommand.names),
            params: String::new(),
            description: subcommand.description.clone(),
            indent: true,
        })),
        Item::Usage(usage)
            if usage
                .description
                .as_deref()
                .is_some_and(|description| !description.is_empty()) =>
        {
            Some(Row::Entry(Entry {
                name: format_usage_name("", usage),
                params: format_usage_params(usage),
                description: usage.description.clone(),
                indent: true,
            }))
        }
        _ => None,
    }
}

/// The description the first section names, either on its usage line or as a `#` annotation.
fn document_description(section: &Section) -> Option<String> {
    for item in &section.items {
        match item {
            Item::Usage(usage) => {
                if let Some(description) = &usage.description
                    && !description.is_empty()
                {
                    return Some(description.clone());
                }
            }
            Item::Text(text) => {
                if let Some(description) = text.strip_prefix("# ") {
                    return Some(description.to_owned());
                }
            }
            _ => {}
        }
    }
    None
}

/// The lines the description of a section's rows takes.
fn description_lines(section: &SectionRows, width: usize) -> usize {
    section
        .rows
        .iter()
        .filter_map(|row| match row {
            Row::Entry(entry) => entry.description.as_deref(),
            _ => None,
        })
        .map(|description| wrap(description, width).len())
        .max()
        .unwrap_or(0)
}

/// Draws the sections as tables.
fn draw_table(section: &SectionRows, left_width: usize, description_width: usize) -> String {
    let mut out = String::new();

    if let Some(title) = &section.title {
        let _ = writeln!(out, "**{title}**");
        out.push_str(&"─".repeat(left_width + GAP + description_width));
        out.push('\n');
    }

    for row in &section.rows {
        match row {
            Row::Blank => out.push('\n'),
            Row::Span(text) => {
                for line in span_lines(text, left_width + GAP + description_width) {
                    out.push_str(&line);
                    out.push('\n');
                }
            }
            Row::Entry(entry) => {
                let indent = if entry.indent { INDENT } else { 0 };
                let local = indent
                    + section.name_width
                    + if section.params_width > 0 {
                        GAP + section.params_width
                    } else {
                        0
                    };
                let global = left_width.saturating_sub(local);
                let name_padding = section
                    .name_width
                    .saturating_sub(display_width(&entry.name));
                let params_padding = section
                    .params_width
                    .saturating_sub(display_width(&entry.params));

                let mut left = spaces(indent);
                left.push_str(&entry.name);
                left.push_str(&spaces(name_padding));
                if section.params_width > 0 {
                    left.push_str(&spaces(GAP));
                    left.push_str(&entry.params);
                    left.push_str(&spaces(params_padding));
                }
                left.push_str(&spaces(global));

                let lines = entry
                    .description
                    .as_deref()
                    .map_or_default(|description| wrap(description, description_width));

                if let Some((first, rest)) = lines.split_first() {
                    out.push_str(&left);
                    out.push_str(&spaces(GAP));
                    out.push_str(first);
                    out.push('\n');
                    for line in rest {
                        out.push_str(&spaces(left_width + GAP));
                        out.push_str(line);
                        out.push('\n');
                    }
                } else {
                    out.push_str(left.trim_end());
                    out.push('\n');
                }
            }
        }
    }

    out.trim_end().to_owned()
}

/// Draws the sections one description below its row, for a narrow terminal.
fn render_stacked(sections: &[SectionRows], width: usize) -> String {
    let mut out = String::new();

    for (index, section) in sections.iter().enumerate() {
        if index > 0 {
            let tight = index == 1
                && sections[0].title.is_none()
                && description_lines(&sections[0], width.saturating_sub(INDENT * 2)) > 1;
            out.push_str(if tight { "\n" } else { "\n\n" });
        }
        out.push_str(&draw_stacked(section, width));
    }

    out
}

/// One section in the stacked layout.
fn draw_stacked(section: &SectionRows, width: usize) -> String {
    let mut out = String::new();

    if let Some(title) = &section.title {
        let _ = writeln!(out, "**{title}**");
        out.push_str(&"─".repeat(width));
        out.push('\n');
    }

    for row in &section.rows {
        match row {
            Row::Blank => out.push('\n'),
            Row::Span(text) => {
                for line in span_lines(text, width) {
                    out.push_str(&line);
                    out.push('\n');
                }
            }
            Row::Entry(entry) => {
                let indent = if entry.indent { INDENT } else { 0 };
                let mut left = entry.name.clone();
                if !entry.params.is_empty() {
                    left.push_str(&spaces(GAP));
                    left.push_str(&entry.params);
                }
                for (index, line) in wrap(&left, width.saturating_sub(indent).max(1))
                    .iter()
                    .enumerate()
                {
                    let hanging = if index == 0 { 0 } else { INDENT };
                    out.push_str(&spaces(indent + hanging));
                    out.push_str(line);
                    out.push('\n');
                }

                if let Some(description) = &entry.description {
                    let body_width = width.saturating_sub(INDENT * 2).max(1);
                    for line in wrap(description, body_width) {
                        out.push_str(&spaces(INDENT * 2));
                        out.push_str(&line);
                        out.push('\n');
                    }
                }
            }
        }
    }

    out.trim_end().to_owned()
}

/// The lines an annotation takes, keeping the theme's block language.
fn span_lines(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();

    for line in text.split('\n') {
        if line.is_empty() {
            lines.push(String::new());
            continue;
        }
        if line.starts_with('#') || line.starts_with(' ') {
            lines.push(line.to_owned());
            continue;
        }
        if let Some(quote) = line.strip_prefix('>') {
            let body = quote.strip_prefix(' ').unwrap_or(quote);
            if body.is_empty() {
                lines.push(String::from(">"));
            } else {
                for wrapped in wrap(body, width.saturating_sub(2)) {
                    lines.push(format!("> {wrapped}"));
                }
            }
            continue;
        }
        lines.extend(wrap(line, width));
    }

    lines
}

/// The heading of a section, named where the usage language fixes the title.
fn section_title(title: &str, words: &Words) -> String {
    if title.eq_ignore_ascii_case("FLAGS") {
        words.flags.clone()
    } else if title.eq_ignore_ascii_case("COMMANDS") || title.eq_ignore_ascii_case("SUBCOMMANDS") {
        words.commands.clone()
    } else {
        title.to_owned()
    }
}

/// Draws the names of a command, as a usage line and a listing both do.
fn format_names(names: &[String]) -> String {
    names
        .iter()
        .map(|name| format!("[[GREEN]]__{name}__[[/]]"))
        .collect::<Vec<_>>()
        .join(" | ")
}

/// The command names of a usage line, with the program prefix before them.
fn format_usage_name(prefix: &str, usage: &Usage) -> String {
    let names = format_names(&usage.commands);
    if prefix.is_empty() {
        names
    } else {
        format!("{prefix} {names}")
    }
}

/// What a usage line takes after its command names.
fn format_usage_params(usage: &Usage) -> String {
    usage
        .parts
        .iter()
        .map(format_part)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Draws one element of a usage shape.
fn format_part(part: &UsagePart) -> String {
    match part {
        UsagePart::Argument(argument) => format_argument(argument),
        UsagePart::Flag(flag) => format_usage_flag(flag),
        UsagePart::Group(group) => format_group(group),
    }
}

/// Draws a group of alternatives or a sequence, enclosed as the document marked it.
fn format_group(group: &Group) -> String {
    let separator = if group.mode == GroupMode::Alternatives {
        " | "
    } else {
        " "
    };
    let mut content = group
        .parts
        .iter()
        .map(format_bare)
        .collect::<Vec<_>>()
        .join(separator);
    if group.multiple {
        content.push_str("...");
    }
    if group.required {
        format!("<{content}>")
    } else {
        format!("[{content}]")
    }
}

/// Draws a part inside a group, where the group rather than the part adds the brackets.
fn format_bare(part: &UsagePart) -> String {
    match part {
        UsagePart::Argument(argument) => argument_body(argument),
        UsagePart::Flag(flag) => format_flag_body(flag),
        UsagePart::Group(group) => {
            let separator = if group.mode == GroupMode::Alternatives {
                " | "
            } else {
                " "
            };
            let mut content = group
                .parts
                .iter()
                .map(format_bare)
                .collect::<Vec<_>>()
                .join(separator);
            if group.multiple {
                content.push_str("...");
            }
            content
        }
    }
}

/// Draws an argument with the name the document wrote, in the case it wrote it.
fn format_argument(argument: &Argument) -> String {
    let body = argument_body(argument);
    if argument.required {
        format!("<{body}>")
    } else if argument.multiple {
        format!("[<{body}>]")
    } else {
        format!("[{body}]")
    }
}

/// The name, values and repetition mark of an argument, without its brackets.
fn argument_body(argument: &Argument) -> String {
    let mut body = argument.name.clone();
    if !argument.values.is_empty() {
        body.push(':');
        body.push_str(&argument.values.join("|"));
    }
    if argument.multiple {
        body.push_str("...");
    }
    body
}

/// Draws a flag in a usage line, enclosed when the document left it optional.
fn format_usage_flag(flag: &Flag) -> String {
    let body = format_flag_body(flag);
    if flag.required {
        body
    } else {
        format!("[{body}]")
    }
}

/// The names of a flag, drawn in the theme's inline language.
fn format_flag_names(flag: &Flag) -> String {
    let mut names = Vec::new();
    if let Some(short) = &flag.short {
        names.push(format!("__-{short}__"));
    }
    if let Some(long) = &flag.long {
        names.push(format!("__--{long}__"));
    }
    names.join(", ")
}

/// What a flag takes after its names.
fn format_flag_params(flag: &Flag) -> String {
    let mut params = flag.argument.as_ref().map_or_default(format_argument);
    if flag.multiple {
        params.push_str("...");
    }
    params
}

/// The names and the argument of a flag, without the brackets a usage line may add.
fn format_flag_body(flag: &Flag) -> String {
    let names = format_flag_names(flag);
    let params = format_flag_params(flag);

    if names.is_empty() {
        params
    } else if params.is_empty() {
        names
    } else {
        format!("{names} {params}")
    }
}

/// The visible width of a line written in the theme's inline language.
fn display_width(text: &str) -> usize {
    parse_chunks(text)
        .into_iter()
        .map(|chunk| match chunk {
            Chunk::Space => 1,
            Chunk::Atom(atom) => atom.width,
        })
        .sum()
}

/// A piece of a line, as the wrapper reads it.
enum Chunk {
    /// A run of whitespace, which is where a line may break.
    Space,
    /// Text drawn as it is written, with the width it takes on screen.
    Atom(Atom),
}

/// One word or one styled span, which a line does not break inside of.
struct Atom {
    /// The text as it is written, markers and all.
    raw: String,
    /// The columns the text takes on screen.
    width: usize,
    /// Whether a line may start with this atom.
    break_before: bool,
    /// Whether a line may end after this atom.
    break_after: bool,
}

/// Splits a line into the spaces it may break at and the spans it may not.
fn parse_chunks(text: &str) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    let mut position = 0;

    while position < text.len() {
        let rest = &text[position..];
        let Some(character) = rest.chars().next() else {
            break;
        };

        if character.is_whitespace() {
            position += character.len_utf8();
            while let Some(next) = text[position..].chars().next() {
                if !next.is_whitespace() {
                    break;
                }
                position += next.len_utf8();
            }
            chunks.push(Chunk::Space);
            continue;
        }

        if let Some(escape) = escape(rest) {
            chunks.push(Chunk::Atom(Atom {
                raw: rest[..escape.raw_len].to_owned(),
                width: escape.width,
                break_before: true,
                break_after: true,
            }));
            position += escape.raw_len;
            continue;
        }

        if let Some(span) = span(rest) {
            chunks.push(Chunk::Atom(Atom {
                raw: rest[..span.raw_len].to_owned(),
                width: span.width,
                break_before: true,
                break_after: true,
            }));
            position += span.raw_len;
            continue;
        }

        if let Some(width) = character.width().filter(|width| *width > 1) {
            chunks.push(Chunk::Atom(Atom {
                raw: character.to_string(),
                width,
                break_before: !is_closing(character),
                break_after: !is_opening(character),
            }));
            position += character.len_utf8();
            continue;
        }

        let start = position;
        while position < text.len() {
            let tail = &text[position..];
            let Some(next) = tail.chars().next() else {
                break;
            };
            if next.is_whitespace()
                || escape(tail).is_some()
                || span(tail).is_some()
                || next.width().is_some_and(|width| width > 1)
            {
                break;
            }
            position += next.len_utf8();
        }

        let raw = text[start..position].to_owned();
        let width = raw.chars().map(|ch| ch.width().unwrap_or(1)).sum();
        let break_before = !matches!(raw.chars().next(), Some(']' | ')' | '}' | '|'));
        let break_after = !matches!(raw.chars().next_back(), Some('[' | '(' | '{' | '|'));
        chunks.push(Chunk::Atom(Atom {
            raw,
            width,
            break_before,
            break_after,
        }));
    }

    chunks
}

/// A span of text drawn in one style, and the columns it takes.
struct Span {
    /// How many bytes of the line the span takes, markers and all.
    raw_len: usize,
    /// The columns the span takes on screen.
    width: usize,
}

/// Reads the styled span at the start of `text`, if there is one.
fn span(text: &str) -> Option<Span> {
    if text.starts_with("[[") {
        return directive(text);
    }

    if let Some(body) = text.strip_prefix('`') {
        let end = body.find('`')?;
        return Some(Span {
            raw_len: end + 2,
            width: literal_width(&body[..end]) + 2,
        });
    }

    if let Some(body) = text.strip_prefix('<') {
        let end = body.find('>')?;
        if end == 0 {
            return None;
        }
        return Some(Span {
            raw_len: end + 2,
            width: literal_width(&body[..end]) + 2,
        });
    }

    for delimiter in ["***", "**", "__", "~~", "*"] {
        if let Some(body) = text.strip_prefix(delimiter) {
            let end = body.find(delimiter)?;
            return Some(Span {
                raw_len: delimiter.len() + end + delimiter.len(),
                width: display_width(&body[..end]),
            });
        }
    }

    None
}

/// Reads a `[[...]]` directive and everything it draws, up to its `[[/]]`.
fn directive(text: &str) -> Option<Span> {
    let opening = text.find("]]")? + 2;
    if text.starts_with("[[/]]") {
        return None;
    }

    let mut depth = 1_usize;
    let mut cursor = opening;
    while cursor < text.len() {
        let rest = &text[cursor..];
        if rest.starts_with("[[/]]") {
            depth -= 1;
            cursor += 5;
            if depth == 0 {
                let inner = &text[opening..cursor - 5];
                return Some(Span {
                    raw_len: cursor,
                    width: display_width(inner),
                });
            }
        } else if rest.starts_with("[[") {
            let nested = rest.find("]]")? + 2;
            depth += 1;
            cursor += nested;
        } else {
            let character = rest.chars().next()?;
            cursor += character.len_utf8();
        }
    }

    None
}

/// Reads a backslash escape at the start of `text`, if there is one.
fn escape(text: &str) -> Option<Span> {
    let mut characters = text.chars();
    if characters.next()? != '\\' {
        return None;
    }
    let escaped = characters.next()?;
    if !matches!(escaped, '*' | '_' | '~' | '\\') {
        return None;
    }
    Some(Span {
        raw_len: 1 + escaped.len_utf8(),
        width: 1,
    })
}

/// The columns a span of literal text takes, markers left as they are.
fn literal_width(text: &str) -> usize {
    text.chars().map(|ch| ch.width().unwrap_or(1)).sum()
}

/// Whether a wide character is closing punctuation, which a line does not start with.
const fn is_closing(character: char) -> bool {
    matches!(
        character,
        '，' | '。'
            | '、'
            | '；'
            | '：'
            | '！'
            | '？'
            | '）'
            | '》'
            | '」'
            | '』'
            | '】'
            | '”'
            | '’'
            | '〕'
            | '〉'
    )
}

/// Whether a wide character is opening punctuation, which a line does not end after.
const fn is_opening(character: char) -> bool {
    matches!(
        character,
        '（' | '《' | '「' | '『' | '【' | '“' | '‘' | '〔' | '〈'
    )
}

/// Wraps `text` to `width` columns, one line per `\n` in it.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();

    for paragraph in text.split('\n') {
        if paragraph.is_empty() {
            lines.push(String::new());
            continue;
        }
        wrap_paragraph(&mut lines, paragraph, width);
    }

    lines
}

/// Wraps one paragraph, breaking at spaces and between wide characters.
fn wrap_paragraph(lines: &mut Vec<String>, text: &str, width: usize) {
    let mut current = String::new();
    let mut current_width = 0;
    let mut pending_space = false;
    let mut break_after = true;

    for chunk in parse_chunks(text) {
        match chunk {
            Chunk::Space => {
                if !current.is_empty() {
                    pending_space = true;
                }
            }
            Chunk::Atom(atom) => {
                let space_width = usize::from(pending_space);
                if !current.is_empty()
                    && break_after
                    && atom.break_before
                    && current_width + space_width + atom.width > width
                {
                    lines.push(std::mem::take(&mut current));
                    current_width = 0;
                    pending_space = false;
                }
                if pending_space {
                    current.push(' ');
                    current_width += 1;
                    pending_space = false;
                }
                current.push_str(&atom.raw);
                current_width += atom.width;
                break_after = atom.break_after;
            }
        }
    }

    if !current.is_empty() {
        lines.push(current);
    } else if lines.is_empty() {
        lines.push(String::new());
    }
}

/// [`count`] spaces.
fn spaces(count: usize) -> String {
    " ".repeat(count)
}

/// One usage-language document under a program's translation files.
pub struct Document {
    /// The file it was read from.
    pub file: PathBuf,
    /// The line the block starts on, counted from one.
    pub line: usize,
    /// The document as it is written, without the block's common indentation.
    pub source: String,
}

/// Reads every usage-language document under `directory`.
///
/// A program's catalogue is YAML: a document is a block scalar under a `help` or `*_help`
/// key, once per language, and this reads the blocks written as documents rather than as
/// hints. A program checks its own catalogue with it, so that a document which stopped
/// parsing is found before a reader meets it.
///
/// # Errors
///
/// Returns an error when `directory` or a file in it cannot be read.
pub fn documents_in(directory: &Path) -> io::Result<Vec<Document>> {
    let mut documents = Vec::new();

    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.extension().and_then(OsStr::to_str) != Some("yml") {
            continue;
        }

        let text = fs::read_to_string(&path)?;
        for (line, source) in help_blocks(&text) {
            documents.push(Document {
                file: path.clone(),
                line,
                source,
            });
        }
    }

    Ok(documents)
}

/// Every help document under a `help` or `*_help` key, with its first line number.
fn help_blocks(text: &str) -> Vec<(usize, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut blocks = Vec::new();
    let mut index = 0;

    while index < lines.len() {
        let key = lines[index]
            .strip_prefix("  ")
            .and_then(|line| line.strip_suffix(':'))
            .filter(|key| !key.contains(':') && key.ends_with("help"));
        let Some(_key) = key else {
            index += 1;
            continue;
        };

        let key_line = index + 1;
        index += 1;
        while index < lines.len() && !is_top_level(lines[index]) {
            let line = lines[index];
            let marker = line.trim_start();
            if line.starts_with("    ")
                && (marker.starts_with("en: |") || marker.starts_with("zh-CN: |"))
            {
                let indent = line.len() - marker.len();
                let mut end = index + 1;
                while end < lines.len() {
                    let candidate = lines[end];
                    if !candidate.trim().is_empty() {
                        let candidate_indent = candidate.len() - candidate.trim_start().len();
                        if candidate_indent <= indent {
                            break;
                        }
                    }
                    end += 1;
                }
                let source = dedent(&lines[index + 1..end]);
                if is_help_document(&source) {
                    blocks.push((key_line, source));
                }
                index = end;
                continue;
            }
            index += 1;
        }
    }

    blocks
}

/// Whether a block scalar is written as a help document rather than a hint.
fn is_help_document(source: &str) -> bool {
    let first = source.trim_start();
    first.starts_with(['#', '{', '"', ':'])
        || first.starts_with("**Usage")
        || first.starts_with("**用法")
}

/// A YAML block scalar without its common indentation and its trailing blank lines.
fn dedent(lines: &[&str]) -> String {
    let indent = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);

    let mut text: Vec<&str> = lines
        .iter()
        .map(|line| {
            if line.trim().is_empty() {
                ""
            } else {
                &line[indent..]
            }
        })
        .collect();
    while text.last().is_some_and(|line| line.is_empty()) {
        text.pop();
    }
    text.join("\n")
}

/// Whether `line` is the next key of the map the help block sits in.
fn is_top_level(line: &str) -> bool {
    line.starts_with("  ")
        && !line.starts_with("   ")
        && !line.trim_start().starts_with('-')
        && line.trim_end().ends_with(':')
}

#[cfg(test)]
mod tests {
    use super::{Words, display_width, render_with_width};

    /// The words a help page is drawn with, in English.
    fn words() -> Words {
        Words {
            flags: "Flags".to_owned(),
            commands: "Commands".to_owned(),
        }
    }

    /// The document drawn as `rola` help at `width` columns.
    fn drawn(source: &str, width: usize) -> String {
        render_with_width(source, "rola", &words(), width)
    }

    #[test]
    fn a_document_is_drawn_with_the_words_it_is_given() {
        let source = "\
\"# Align\"
{align} <PATH> [--full]

:FLAGS
(--full) \"Read every object\"";

        let text = drawn(source, 80);
        let lines: Vec<&str> = text.lines().collect();

        assert_eq!(
            lines[0],
            "rola [[GREEN]]__align__[[/]]  <PATH> [__--full__]  Align"
        );
        assert_eq!(lines[1], "");
        assert_eq!(lines[2], "**FLAGS**");
        assert_eq!(lines[3], "─".repeat(80));
        assert_eq!(
            lines[4],
            "  __--full__                     Read every object"
        );
    }

    #[test]
    fn a_description_wraps_to_the_terminal() {
        let source = ":FLAGS\n(--long) \"one two three four five six seven\"";
        let text = drawn(source, 32);

        assert!(
            text.lines().count() > 2,
            "the description should wrap: {text:?}"
        );
        for line in text.lines() {
            assert!(
                display_width(line) <= 32,
                "{line:?} is wider than the terminal"
            );
        }
    }

    #[test]
    fn chinese_wraps_between_characters() {
        let source = ":FLAGS\n(--x) \"这是一个很长的描述用来测试换行\"";
        let text = drawn(source, 20);

        for line in text.lines() {
            assert!(
                display_width(line) <= 20,
                "{line:?} is wider than the terminal"
            );
        }
    }

    #[test]
    fn a_styled_span_is_not_broken_across_lines() {
        let source = ":FLAGS\n(--x) \"before **two words** after\"";
        let text = drawn(source, 24);

        for line in text.lines() {
            assert_eq!(
                line.matches("**").count() % 2,
                0,
                "{line:?} opens a style it does not close"
            );
        }
    }

    #[test]
    fn an_alternative_group_keeps_one_pair_of_brackets() {
        let text = render_with_width("{bind} <LINK|DIR> [NAME]", "", &words(), 80);
        assert!(text.contains("<LINK | DIR>"), "{text:?}");
    }

    #[test]
    fn a_repeated_optional_argument_keeps_its_angles() {
        let text = render_with_width("{reset} [<PATH>...]", "", &words(), 80);
        assert!(text.contains("[<PATH...>]"), "{text:?}");
    }

    #[test]
    fn markers_do_not_take_columns() {
        assert_eq!(display_width("__--full__"), 6);
        assert_eq!(display_width("<PATH>"), 6);
        assert_eq!(display_width("`42`"), 4);
        assert_eq!(display_width("[[GREEN]]run[[/]]"), 3);
        assert_eq!(display_width("**bold**"), 4);
    }
}
