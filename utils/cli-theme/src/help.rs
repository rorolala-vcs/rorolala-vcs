//! Drawing a command's help from a usage language document.
//!
//! A help document is parsed by `mingling::usage_lang`, and this module lays the AST out
//! for a terminal: annotations keep the theme's inline language, commands are green,
//! flags are underlined, and descriptions line up in a column and wrap to the width the
//! terminal has. Wrapping lives here rather than in the document because the width is
//! known only at run time, and because a document describes a command rather than the
//! shape of the page it is printed on.
//!
//! The words the layout inserts, the headings, the colon after one and the gap before a
//! usage shape, are handed in by the program: they are its catalogue's, not this crate's.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use mingling::usage_lang::{
    Argument, Flag, Group, GroupMode, Item, Section, Usage, UsageLang, UsagePart,
};
use unicode_width::UnicodeWidthChar as _;

/// The columns a flag or a listed command is set in from the left edge.
const INDENT: usize = 2;
/// The columns between a label and the description that follows it.
const GAP: usize = 4;
/// The columns a description is given before it is moved below its label instead.
const MIN_DESCRIPTION: usize = 24;
/// The columns a usage line is set in when the `Usage` label has a line of its own.
const USAGE_INDENT: usize = 4;
/// The width assumed when the terminal cannot be asked how wide it is.
const ASSUMED_WIDTH: usize = 80;
/// The narrowest layout drawn, so that aligned columns still exist on a narrow terminal.
const MIN_WIDTH: usize = 32;

/// The words a help page is laid out with, in the run's language.
///
/// A document states what a command takes and means; these are the labels around it,
/// which each program says in its own catalogue.
pub struct Words {
    /// The heading a usage line is introduced by.
    pub usage: String,
    /// The heading of a section the document titles `FLAGS`.
    pub flags: String,
    /// The heading of a section the document titles `COMMANDS` or `SUBCOMMANDS`.
    pub commands: String,
    /// The colon that follows a heading.
    pub colon: String,
    /// The gap between a heading and the usage shape it introduces.
    pub gap: String,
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
    console::Term::stderr()
        .size_checked()
        .map_or(ASSUMED_WIDTH, |(_, columns)| usize::from(columns))
        .max(MIN_WIDTH)
}

/// Draws `source` to `width` columns.
fn render_with_width(source: &str, command_prefix: &str, words: &Words, width: usize) -> String {
    let Ok(document) = UsageLang::try_from(source) else {
        return source.to_string();
    };

    let flag_width = widest_flag(&document, width);
    let listing_width = widest_listing(&document, width);
    let mut lines = Vec::new();

    for (index, section) in document.sections.iter().enumerate() {
        if index == 0 {
            draw_intro(
                &mut lines,
                section,
                command_prefix,
                flag_width,
                width,
                words,
            );
        } else {
            draw_section(&mut lines, section, flag_width, listing_width, width, words);
        }
    }

    lines.join("\n")
}

/// The widest flag label that leaves room for a description beside it.
fn widest_flag(document: &UsageLang, width: usize) -> usize {
    let limit = label_limit(width);
    document
        .sections
        .iter()
        .flat_map(|section| section.items.iter())
        .filter_map(|item| match item {
            Item::Flag(entry) => Some(display_width(&format_flag_label(&entry.flag))),
            _ => None,
        })
        .filter(|label| *label <= limit)
        .max()
        .unwrap_or(0)
}

/// The widest listed command label that leaves room for a description beside it.
fn widest_listing(document: &UsageLang, width: usize) -> usize {
    let limit = label_limit(width);
    document
        .sections
        .iter()
        .enumerate()
        .flat_map(|(index, section)| section.items.iter().map(move |item| (index, item)))
        .filter_map(|(index, item)| match item {
            Item::Usage(usage) if index > 0 => Some(display_width(&format_usage("", usage))),
            Item::Subcommand(subcommand) => Some(display_width(&format_names(&subcommand.names))),
            _ => None,
        })
        .filter(|label| *label <= limit)
        .max()
        .unwrap_or(0)
}

/// The widest label a description is set beside rather than below.
///
/// A label half the terminal wide is the point where the column it would make leaves
/// too little of the line for the words, so a longer label gets a line of its own.
fn label_limit(width: usize) -> usize {
    (width / 2).max(16)
}

/// Draws the untitled first section: the annotations and the command's usage lines.
fn draw_intro(
    lines: &mut Vec<String>,
    section: &Section,
    command_prefix: &str,
    flag_width: usize,
    width: usize,
    words: &Words,
) {
    let usage_count = section
        .items
        .iter()
        .filter(|item| matches!(item, Item::Usage(_)))
        .count();
    let labelled = section.items.iter().any(|item| match item {
        Item::Usage(usage) => usage
            .description
            .as_deref()
            .is_some_and(|description| !description.is_empty()),
        _ => false,
    });
    let mut seen_usage = 0;

    for item in &section.items {
        match item {
            Item::Text(text) => push_text(lines, text, width),
            Item::Usage(usage) => {
                let inline = if labelled {
                    let title = usage
                        .description
                        .as_deref()
                        .filter(|description| !description.is_empty())
                        .map_or_else(|| words.usage.clone(), str::to_owned);
                    Some(format!("{}{}", heading(&title, words), words.gap))
                } else if usage_count == 1 {
                    Some(format!("{}{}", heading(&words.usage, words), words.gap))
                } else {
                    None
                };

                if inline.is_none() && seen_usage == 0 {
                    lines.push(heading(&words.usage, words));
                }

                let shape = format_usage(command_prefix, usage);
                match inline {
                    Some(label) => push_prefixed(lines, &label, &shape, width),
                    None => {
                        for line in wrap(&shape, width.saturating_sub(USAGE_INDENT)) {
                            lines.push(format!("{}{}", spaces(USAGE_INDENT), line));
                        }
                    }
                }
                seen_usage += 1;
            }
            Item::Flag(entry) => push_entry(
                lines,
                &format_flag_label(&entry.flag),
                flag_width,
                entry.description.as_deref(),
                width,
            ),
            Item::Subcommand(subcommand) => push_entry(
                lines,
                &format_names(&subcommand.names),
                0,
                subcommand.description.as_deref(),
                width,
            ),
        }
    }
}

/// Draws a titled section: a heading and the flags, commands or annotations under it.
fn draw_section(
    lines: &mut Vec<String>,
    section: &Section,
    flag_width: usize,
    listing_width: usize,
    width: usize,
    words: &Words,
) {
    if let Some(title) = section.title.as_deref()
        && !title.is_empty()
    {
        lines.push(heading(&section_title(title, words), words));
    }

    for item in &section.items {
        match item {
            Item::Text(text) => push_text(lines, text, width),
            Item::Flag(entry) => push_entry(
                lines,
                &format_flag_label(&entry.flag),
                flag_width,
                entry.description.as_deref(),
                width,
            ),
            Item::Usage(usage) => push_entry(
                lines,
                &format_usage("", usage),
                listing_width,
                usage.description.as_deref(),
                width,
            ),
            Item::Subcommand(subcommand) => push_entry(
                lines,
                &format_names(&subcommand.names),
                listing_width,
                subcommand.description.as_deref(),
                width,
            ),
        }
    }
}

/// Draws one aligned entry: a label, then its description held in the columns after it.
fn push_entry(
    lines: &mut Vec<String>,
    label: &str,
    label_width: usize,
    description: Option<&str>,
    width: usize,
) {
    let description = description.unwrap_or("").trim();
    let visible = display_width(label);
    let padding = label_width.saturating_sub(visible);

    if description.is_empty() {
        lines.push(format!("{}{}", spaces(INDENT), label));
        return;
    }

    let column = INDENT + label_width + GAP;
    if visible <= label_width && column + MIN_DESCRIPTION <= width {
        let wrapped = wrap(description, width - column);
        let mut rest = wrapped.into_iter();
        let first = rest.next().unwrap_or_default();
        lines.push(format!(
            "{}{}{}{}{}",
            spaces(INDENT),
            label,
            spaces(padding),
            spaces(GAP),
            first
        ));
        for line in rest {
            lines.push(format!("{}{}", spaces(column), line));
        }
    } else {
        lines.push(format!("{}{}", spaces(INDENT), label));
        for line in wrap(description, width.saturating_sub(INDENT * 2)) {
            lines.push(format!("{}{}", spaces(INDENT * 2), line));
        }
    }
}

/// Draws a usage line, wrapping it under the column its text starts in.
fn push_prefixed(lines: &mut Vec<String>, prefix: &str, text: &str, width: usize) {
    let prefix_width = display_width(prefix);
    let wrapped = wrap(text, width.saturating_sub(prefix_width).max(1));
    let mut rest = wrapped.into_iter();
    let first = rest.next().unwrap_or_default();
    lines.push(format!("{prefix}{first}"));
    for line in rest {
        lines.push(format!("{}{}", spaces(prefix_width), line));
    }
}

/// Draws a free-form annotation, which keeps the theme's block language.
fn push_text(lines: &mut Vec<String>, text: &str, width: usize) {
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

/// A bold heading followed by the colon the run's language uses.
fn heading(title: &str, words: &Words) -> String {
    format!("**{title}**{}", words.colon)
}

/// Draws the names of a command, as a usage line and a listing both do.
fn format_names(names: &[String]) -> String {
    names
        .iter()
        .map(|name| format!("[[GREEN]]__{name}__[[/]]"))
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Draws a usage shape without the description a document may attach to it.
fn format_usage(prefix: &str, usage: &Usage) -> String {
    let mut text = String::new();
    if !prefix.is_empty() {
        text.push_str(prefix);
        text.push(' ');
    }
    text.push_str(&format_names(&usage.commands));
    for part in &usage.parts {
        text.push(' ');
        text.push_str(&format_part(part));
    }
    text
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

/// Draws the label of a flag listed under a `FLAGS` heading.
fn format_flag_label(flag: &Flag) -> String {
    format_flag_body(flag)
}

/// The names and the argument of a flag, without the brackets a usage line may add.
fn format_flag_body(flag: &Flag) -> String {
    let mut names = Vec::new();
    if let Some(short) = &flag.short {
        names.push(format!("__-{short}__"));
    }
    if let Some(long) = &flag.long {
        names.push(format!("__--{long}__"));
    }

    let mut label = names.join(", ");
    if let Some(argument) = &flag.argument {
        if !label.is_empty() {
            label.push(' ');
        }
        label.push_str(&format_argument(argument));
    }
    if flag.multiple {
        label.push_str("...");
    }
    label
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
            usage: "Usage".to_owned(),
            flags: "Flags".to_owned(),
            commands: "Commands".to_owned(),
            colon: ":".to_owned(),
            gap: " ".to_owned(),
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

        assert_eq!(lines[0], "# Align");
        assert_eq!(
            lines[1],
            "**Usage**: rola [[GREEN]]__align__[[/]] <PATH> [__--full__]"
        );
        assert_eq!(lines[2], "**Flags**:");
        assert_eq!(lines[3], "  __--full__    Read every object");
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
