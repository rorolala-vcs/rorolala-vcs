//! `cli`: what the `rola` program does when someone runs it.
//!
//! A program rather than a set of tests cargo runs, because what it checks is a program a caller
//! meets: the built `rola`, started the way a terminal starts it, told things and read back. What
//! is checked is what it exits with and what it says on each of the two streams, never how the
//! library under it is shaped, which is the business of the module suites.
//!
//! Everything happens inside one sandbox, and the places the program keeps for the user are
//! pointed into it as well: `ROLA_DATA_HOME`, `XDG_DATA_HOME`, `HOME` and `ROLA_HOME` are the
//! sandbox's own, so a run here reads and writes nothing of the machine's. The first of those is
//! what makes that true on Windows too: the machine's data directory is a known folder there, and
//! `XDG_DATA_HOME` is a name no Windows program reads. The language is pinned to English, since
//! what is read back is text; the check that is about the language says so itself.
//!
//! The commands are grouped the way a caller meets them: what the program is, making a place to
//! work, the local work that needs no Vault, the user's own keys, and the ways a run fails.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use rorolala_book_search::{SourceArticle, encode};
use rorolala_utils_sandbox::{Guard, Ran, command, run};
use serde_json::Value as JsonValue;

/// The language every run is made in, so what is read back is a known text.
const EN: &str = "en";

fn main() {
    let sandbox = Guard::new("cli");

    let home = sandbox.join("home");
    let data = sandbox.join("data");
    let rola_home = sandbox.join("rola-home");
    let empty = sandbox.join("empty");
    let plain = sandbox.join("plain");
    let initme = sandbox.join("initme");
    let files = sandbox.join("files");
    let ws = sandbox.join("ws");
    let bindme = sandbox.join("bindme");
    let vault = sandbox.join("vault");
    let held = sandbox.join("held");
    let claimed = sandbox.join("claimed");
    let cached = sandbox.join("cached");
    let ignoreme = sandbox.join("ignoreme");
    let switching = sandbox.join("switching");
    let soft = sandbox.join("soft");
    let tweaked = sandbox.join("tweaked");
    let from_origin = sandbox.join("from-origin");
    let collapsed = sandbox.join("collapsed");
    let cut_dir = sandbox.join("cutting");
    let joining = sandbox.join("joining");
    let git_rola = sandbox.join("git-rola");
    let tree_project = sandbox.join("git-rola-tree");
    let gcws = sandbox.join("gcws");
    let gcvault = sandbox.join("gcvault");
    let gcchain = sandbox.join("gcchain");
    let foreign = sandbox.join("foreign");
    let copying = sandbox.join("copying");
    let records = sandbox.join("records");
    let undone = sandbox.join("undone");
    let entries = sandbox.join("entries");
    let history = sandbox.join("history");
    let moves = sandbox.join("moves");
    let folding = sandbox.join("folding");
    let refreshing = sandbox.join("refreshing");
    let aligning = sandbox.join("aligning");
    let reading = sandbox.join("reading");

    for dir in [
        &home,
        &data,
        &rola_home,
        &empty,
        &plain,
        &initme,
        &files,
        &held,
        &claimed,
        &cached,
        &ignoreme,
        &switching,
        &soft,
        &tweaked,
        &from_origin,
        &collapsed,
        &cut_dir,
        &joining,
        &git_rola,
        &tree_project,
        &gcws,
        &gcvault,
        &gcchain,
        &foreign,
        &copying,
        &records,
        &undone,
        &entries,
        &history,
        &moves,
        &folding,
        &refreshing,
        &aligning,
        &reading,
    ] {
        fs::create_dir_all(dir).expect("a sandbox directory");
    }

    let rola = Rola {
        home,
        data,
        rola_home,
    };

    // The built-in book `rola docs` reads, laid where an install lays it: under the sandbox root,
    // which every run's directory is below.
    book(sandbox.dir());

    let mut checked = Checked::default();

    identity(&rola, &empty, &mut checked);
    runtime_logs(&rola, &empty, &mut checked);
    migrate(&rola, &empty, &mut checked);
    docs(&rola, &empty, &mut checked);
    creation(&rola, &empty, &initme, &ws, &vault, &mut checked);
    support(&rola, &empty, &ws, &vault, &mut checked);
    placement(&rola, &empty, &vault, &ws, &mut checked);
    binding(&rola, &empty, &bindme, &mut checked);
    workspace(&rola, &ws, &mut checked);
    layouts(&rola, &ws, &vault, &mut checked);
    storage(&rola, &ws, &files, &mut checked);
    index(&rola, &ws, &mut checked);
    existence(&rola, &ws, &files, &mut checked);
    movement(&rola, &plain, &files, &mut checked);
    git_rola_move(&rola, &git_rola, &mut checked);
    git_rola_tree(&rola, &tree_project, &mut checked);
    accounts(&rola, &plain, &ws, &mut checked);
    lookback(&rola, &ws, &mut checked);
    tree_entries(&rola, &entries, &mut checked);
    tree_history(&rola, &history, &mut checked);
    tree_moves(&rola, &moves, &mut checked);
    tree_init_folds(&rola, &folding, &mut checked);
    tree_refresh_entries(&rola, &refreshing, &mut checked);
    tree_align(&rola, &aligning, &mut checked);
    merging(&rola, &ws, &files, &mut checked);
    shared_history(&rola, &joining, &files, &mut checked);
    ignore_rules(&rola, &ignoreme, &mut checked);
    vaults(&rola, &ws, &mut checked);
    explain(&rola, &ws, &mut checked);
    desktop(&rola, &ws, &mut checked);
    output(&rola, &ws, &mut checked);
    language(&rola, &ws, &mut checked);
    held_by_another(&rola, &held, &mut checked);
    copying_a_path(&rola, &copying, &mut checked);
    ownership(&rola, &claimed, &mut checked);
    empty_cache(&rola, &cached, &mut checked);
    uuid_switch(&rola, &switching, &mut checked);
    soft_delete(&rola, &soft, &mut checked);
    tweaking(&rola, &tweaked, &mut checked);
    tweaking_from_origin(&rola, &from_origin, &mut checked);
    collapsing(&rola, &collapsed, &files, &mut checked);
    cutting(&rola, &cut_dir, &files, &mut checked);
    logging(&rola, &records, &mut checked);
    undoing(&rola, &undone, &mut checked);
    foreign_storage(&rola, &foreign, &mut checked);
    status_reading(&rola, &reading, &mut checked);

    // Collecting is last, since the tracked work it makes acts as an account and installs a key,
    // which is machine state the scenarios about accounts read: what runs after it would meet a
    // current account that collecting chose.
    collecting(&rola, &empty, &gcws, &gcvault, &gcchain, &mut checked);

    checked.report();
}

/// What the program says it is, and what it does with a run that names nothing.
fn identity(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["--version"]);
    checked.exits("`--version` ends successfully", &ran, 0);
    checked.stdout_has(
        "`--version` draws the banner and the build",
        &ran,
        "Rorolala",
    );
    checked.stdout_has("the version line is there", &ran, "rola ");

    let ran = rola.run(dir, &["-V"]);
    checked.exits("`-V` ends successfully", &ran, 0);

    // The version is a command's result, so the output settings apply to it as they do to any
    // other: what `--json` answers with is the reference the build wrote, not the banner.
    let ran = rola.run(dir, &["--json", "-V"]);
    checked.exits("`--json -V` ends successfully", &ran, 0);
    checked.wants(
        "`--json -V` answers with the build's own fields",
        json(&ran).is_some_and(|value| {
            value.get("version").is_some()
                && value.get("commit_hash").is_some()
                && value.get("rustc_version").is_some()
        }),
        &said(&ran),
    );

    let ran = rola.run(dir, &[]);
    checked.exits("a run that names nothing ends with the help code", &ran, 2);
    checked.stdout_empty("a run that names nothing writes no result", &ran);
    checked.stderr_has("a run that names nothing is greeted", &ran, "Welcome");
    checked.stderr_has(
        "a run that names nothing points at the help",
        &ran,
        "rola -h",
    );

    let ran = rola.run(dir, &["-h"]);
    checked.exits("`-h` shows the help", &ran, 2);
    checked.stderr_has("the help lists the commands", &ran, "create");

    let ran = rola.run(dir, &["bogus"]);
    checked.exits("a word that names no command is refused", &ran, 12);
    checked.stderr_has("the refusal names what was typed", &ran, "bogus");
    checked.stdout_empty("the refusal is not a result", &ran);
}

/// What a run says about itself on standard error when `RUST_LOG` asks it to.
fn runtime_logs(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let mut command = rola.command(dir, &["--version"]);
    command.env("RUST_LOG", "rola=debug");
    let ran = run(&mut command);
    checked.exits(
        "a run asked for diagnostics still ends successfully",
        &ran,
        0,
    );
    checked.stdout_has(
        "a run asked for diagnostics still answers on standard output",
        &ran,
        "rola ",
    );
    checked.stderr_has("`RUST_LOG=rola=debug` shows debug lines", &ran, "Debug: ");

    let mut command = rola.command(dir, &["--no-log", "--version"]);
    command.env("RUST_LOG", "rola=debug");
    let ran = run(&mut command);
    checked.exits("`--no-log` ends successfully", &ran, 0);
    checked.wants(
        "`--no-log` silences the diagnostics",
        !ran.stderr.contains("Debug: "),
        &said(&ran),
    );

    let mut command = rola.command(dir, &["--version"]);
    command.env("RUST_LOG", "rola=info");
    let ran = run(&mut command);
    checked.wants(
        "`RUST_LOG=rola=info` shows no debug lines",
        !ran.stderr.contains("Debug: "),
        &said(&ran),
    );

    let ran = rola.run(dir, &["--version"]);
    checked.wants(
        "a run that asked for nothing shows no debug lines",
        !ran.stderr.contains("Debug: "),
        &said(&ran),
    );
    checked.wants(
        "a run that asked for nothing shows no trace lines",
        !ran.stderr.contains("Trace: "),
        &said(&ran),
    );

    let mut command = rola.command(dir, &["--theme-choice=simple", "--version"]);
    command
        .env("CLICOLOR_FORCE", "1")
        .env("RUST_LOG", "rola=debug")
        .env_remove("NO_COLOR")
        .env_remove("CLICOLOR");
    let ran = run(&mut command);
    checked.stderr_has(
        "a terminal draws the level word in colour",
        &ran,
        "\u{1b}[90mDebug:",
    );

    let mut command = rola.command(dir, &["--theme-choice=simple", "--no-color", "--version"]);
    command
        .env("CLICOLOR_FORCE", "1")
        .env("RUST_LOG", "rola=debug")
        .env_remove("NO_COLOR")
        .env_remove("CLICOLOR");
    let ran = run(&mut command);
    checked.wants(
        "`--no-color` writes the level word plain",
        !ran.stderr.contains('\u{1b}'),
        &said(&ran),
    );
    checked.stderr_has("`--no-color` keeps the line itself", &ran, "Debug: ");
}

/// What the program beside `rola` answers when a run names a migration tool.
///
/// `migrate` is not a command of `rola`'s: the word is handed to `rola-migrate` beside it, which
/// answers in its own words and ends the run with its own code.
fn migrate(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["migrate"]);
    checked.exits(
        "`rola migrate` is answered by the program beside it",
        &ran,
        0,
    );
    checked.stdout_has("the program states its usage", &ran, "rola migrate <tool>");
    checked.stdout_has(
        "the tools it carries are named",
        &ran,
        "Tools this build carries:",
    );

    let ran = rola.run(dir, &["migrate", "no-such-tool"]);
    checked.exits("a word that names no tool is refused", &ran, 2);
    checked.stderr_has("the refusal names the word", &ran, "no-such-tool");
    checked.stdout_empty("the refusal is not a result", &ran);

    let ran = rola.run(dir, &["migrate", "--help"]);
    checked.exits("`rola migrate --help` is answered by the program", &ran, 0);
    checked.stdout_has(
        "the help states the usage",
        &ran,
        "Usage: rola migrate <tool>",
    );
}

/// The book `rola docs` reads, written into the sandbox's own `docs/`.
///
/// The sandbox root is above every directory a run here is made in, so the program finds the book
/// by walking up from where it was run, the same way an installed program finds the one beside it.
fn book(sandbox: &Path) {
    let docs = sandbox.join("docs");
    fs::create_dir_all(&docs).expect("the book's directory");

    let articles = vec![
        SourceArticle {
            name: "install".to_owned(),
            title: "Installing Rorolala".to_owned(),
            description: "How to put the program on a machine".to_owned(),
            keywords: vec!["install".to_owned(), "setup".to_owned()],
            markdown: "# Installing\n\nInstall it from the release page, then bind a vault."
                .to_owned(),
            plain: "Installing Install it from the release page, then bind a vault.".to_owned(),
        },
        SourceArticle {
            name: "workspace".to_owned(),
            title: "The Workspace".to_owned(),
            description: "What a workspace is".to_owned(),
            keywords: Vec::new(),
            markdown: "# The Workspace\n\nA workspace is the local copy of the layout you work in."
                .to_owned(),
            plain: "The Workspace A workspace is the local copy of the layout you work in."
                .to_owned(),
        },
    ];

    fs::write(
        docs.join("builtin.book"),
        encode(&articles).expect("the fixture book encodes"),
    )
    .expect("the fixture book is written");
}

/// The built-in book: an article read, a query searched, and both as JSON.
fn docs(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["docs", "install"]);
    checked.exits("`docs` reads the article named", &ran, 0);
    checked.stdout_has(
        "the article is printed",
        &ran,
        "Install it from the release page",
    );
    checked.stdout_has("the article's heading is drawn", &ran, "Installing");

    let ran = rola.run(dir, &["--json", "docs", "install"]);
    checked.exits("`--json docs` reads the article named", &ran, 0);
    checked.wants(
        "the article's JSON is its title, description, keywords and content",
        json(&ran).as_ref().is_some_and(|value| {
            value.get("title").and_then(JsonValue::as_str) == Some("Installing Rorolala")
                && value
                    .get("description")
                    .and_then(JsonValue::as_str)
                    .is_some()
                && value
                    .get("keywords")
                    .and_then(JsonValue::as_array)
                    .is_some()
                && value.get("content").and_then(JsonValue::as_str).is_some()
                && value.get("name").is_none()
        }),
        &said(&ran),
    );

    let ran = rola.run(dir, &["docs", "--search", "install"]);
    checked.exits("`docs --search` searches", &ran, 0);
    checked.wants(
        "a search with one answer is given the article rather than a table",
        !ran.stdout.contains("ARTICLE") && ran.stdout.contains("Installing"),
        &said(&ran),
    );

    let ran = rola.run(dir, &["docs", "--raw", "install"]);
    checked.exits("`--raw` reads the article", &ran, 0);
    checked.wants(
        "`--raw` writes the article as it was written",
        ran.stdout.contains("# Installing"),
        &said(&ran),
    );

    let ran = rola.run(dir, &["docs", "--raw", "--search", "install"]);
    checked.exits("`--raw --search` reads the one article", &ran, 0);
    checked.wants(
        "the one article is written as it was written",
        ran.stdout.contains("# Installing") && !ran.stdout.contains("ARTICLE"),
        &said(&ran),
    );

    let ran = rola.run(dir, &["docs", "--search", "the"]);
    checked.exits(
        "a search with several answers still tabulates them",
        &ran,
        0,
    );
    checked.stdout_has("the search's table names its columns", &ran, "ARTICLE");
    checked.stdout_has("the table also names the description", &ran, "DESCRIPTION");
    checked.stdout_has("the table names the article", &ran, "install");
    checked.stdout_has("the table names the other article", &ran, "workspace");
    checked.stdout_has(
        "the table holds the article's description",
        &ran,
        "How to put the program",
    );
    checked.wants(
        "the table fills the width it was drawn at",
        ran.stdout.lines().all(|line| line.chars().count() == 100),
        &said(&ran),
    );

    let ran = rola.run(dir, &["docs", "--search", "the", "--limit", "1"]);
    checked.exits("a search limited to one answer is answered", &ran, 0);
    checked.wants(
        "a search limited to one article is given the article rather than a table",
        !ran.stdout.contains("ARTICLE") && !ran.stdout.trim().is_empty(),
        &said(&ran),
    );

    let ran = rola.run(dir, &["docs", "--search", "install", "release"]);
    checked.exits("several search words are searched together", &ran, 0);
    checked.wants(
        "all search words have to be in the one article",
        !ran.stdout.contains("ARTICLE") && ran.stdout.contains("Installing"),
        &said(&ran),
    );

    let ran = rola.run(dir, &["--json", "docs", "--search", "install", "release"]);
    checked.exits("several search words answer as a search", &ran, 0);
    checked.wants(
        "the words are one query, and only the article holding both answers",
        json(&ran).as_ref().is_some_and(|value| {
            value
                .get("entries")
                .and_then(JsonValue::as_array)
                .is_some_and(|entries| {
                    entries.len() == 1
                        && entries[0].get("name").and_then(JsonValue::as_str) == Some("install")
                })
        }),
        &said(&ran),
    );

    let ran = rola.run(dir, &["docs", "install", "workspace"]);
    checked.exits("a second article name is refused", &ran, 14);

    let ran = rola.run(dir, &["docs", "--search", "install", "--bogus"]);
    checked.exits("an unknown search option is refused", &ran, 14);

    let ran = rola.run(dir, &["--json", "docs", "--search", "stall"]);
    checked.exits("a substring of a word finds it", &ran, 0);
    checked.wants(
        "the substring is marked inside the word it was found in",
        json(&ran).as_ref().is_some_and(|value| {
            value
                .get("entries")
                .and_then(JsonValue::as_array)
                .is_some_and(|entries| {
                    entries.iter().any(|entry| {
                        entry.get("name").and_then(JsonValue::as_str) == Some("install")
                            && entry
                                .get("snippets")
                                .and_then(JsonValue::as_array)
                                .is_some_and(|snippets| {
                                    snippets.iter().any(|snippet| {
                                        snippet
                                            .get("text")
                                            .and_then(JsonValue::as_str)
                                            .is_some_and(|text| text.contains("stall"))
                                            && snippet
                                                .get("ranges")
                                                .and_then(JsonValue::as_array)
                                                .is_some_and(|ranges| {
                                                    ranges.iter().any(|range| {
                                                        range
                                                            .get("length")
                                                            .and_then(JsonValue::as_u64)
                                                            == Some(5)
                                                    })
                                                })
                                    })
                                })
                    })
                })
        }),
        &said(&ran),
    );

    let ran = rola.run(dir, &["--json", "docs", "--search", "INSTAL"]);
    checked.exits("a query ignores case", &ran, 0);
    checked.wants(
        "the case-insensitive query finds the word",
        json(&ran).as_ref().is_some_and(|value| {
            value
                .get("entries")
                .and_then(JsonValue::as_array)
                .is_some_and(|entries| {
                    entries.iter().any(|entry| {
                        entry.get("name").and_then(JsonValue::as_str) == Some("install")
                    })
                })
        }),
        &said(&ran),
    );

    let ran = rola.run(dir, &["--json", "docs", "--search", "install"]);
    checked.exits("`--json docs --search` searches", &ran, 0);
    checked.wants(
        "the search's JSON is an entry list with marked fragments",
        json(&ran).as_ref().is_some_and(|value| {
            value
                .get("entries")
                .and_then(JsonValue::as_array)
                .is_some_and(|entries| {
                    entries.iter().any(|entry| {
                        entry.get("name").and_then(JsonValue::as_str) == Some("install")
                            && entry
                                .get("snippets")
                                .and_then(JsonValue::as_array)
                                .is_some_and(|snippets| {
                                    snippets.iter().any(|snippet| {
                                        snippet
                                            .get("ranges")
                                            .and_then(JsonValue::as_array)
                                            .is_some_and(|ranges| !ranges.is_empty())
                                    })
                                })
                    })
                })
        }),
        &said(&ran),
    );

    let ran = rola.run(
        dir,
        &["--json", "docs", "--search", "install", "--limit", "1"],
    );
    checked.exits("`--limit` caps the answers", &ran, 0);
    checked.wants(
        "the answers are the ones the limit asked for",
        json(&ran).as_ref().is_some_and(|value| {
            value
                .get("entries")
                .and_then(JsonValue::as_array)
                .is_some_and(|entries| entries.len() == 1)
        }),
        &said(&ran),
    );

    let ran = rola.run(dir, &["docs", "--search"]);
    checked.exits("`--search` with no text is refused", &ran, 14);
    checked.stderr_has("the refusal says a query is needed", &ran, "search");

    let ran = rola.run(dir, &["docs", "--limit", "2", "install"]);
    checked.exits("`--limit` without `--search` is refused", &ran, 14);

    let ran = rola.run(dir, &["docs", "nowhere"]);
    checked.exits("a name that matches no article is refused", &ran, 254);
    checked.stderr_has("the refusal names the article", &ran, "nowhere");

    let ran = rola.run(dir, &["docs"]);
    checked.exits("`docs` with no text shows the help", &ran, 2);
    checked.stderr_has("the help states the usage", &ran, "rola docs");

    let ran = rola.run(dir, &["--no-pager", "docs", "install"]);
    checked.exits("`--no-pager` is honoured", &ran, 0);
}

/// Making a place to work: a Workspace, a Vault, and the refusals of both.
fn creation(
    rola: &Rola,
    empty: &Path,
    initme: &Path,
    ws: &Path,
    vault: &Path,
    checked: &mut Checked,
) {
    let ran = rola.run(empty, &["create", &text(ws)]);
    checked.exits("a Workspace is made", &ran, 0);
    checked.wants(
        "the creation names where it was made",
        names(&ran.stdout, ws),
        &said(&ran),
    );
    checked.wants(
        "the Workspace holds its data directory",
        ws.join(".rola/workspace.toml").is_file(),
        &said(&ran),
    );

    let ran = rola.run(empty, &["create", &text(ws)]);
    checked.exits("a Workspace that is already there is refused", &ran, 10);
    checked.stderr_has(
        "the refusal says it is already there",
        &ran,
        "already exists",
    );
    checked.stdout_empty("the refusal is not a result", &ran);

    let ran = rola.run(empty, &["create"]);
    checked.exits("a creation with no path is refused", &ran, 22);
    checked.stderr_has(
        "the refusal says what is missing",
        &ran,
        "Path not provided",
    );
    checked.stdout_empty("a refusal is not written to stdout", &ran);

    let ran = rola.run(initme, &["init"]);
    checked.exits("`init` makes a Workspace where it is run", &ran, 0);
    checked.wants(
        "the Workspace is made in the current directory",
        initme.join(".rola/workspace.toml").is_file(),
        &said(&ran),
    );

    // And with the rules it ignores by, which is what keeps the platforms' own files out of the work
    // a run is told to confirm.
    let defaults = initme.join(".rola/info/ignore/default");
    checked.wants(
        "the Workspace is made with the rules it ignores by",
        fs::read_to_string(&defaults)
            .is_ok_and(|rules| rules.contains("nul") && rules.contains(".DS_Store")),
        &said(&ran),
    );

    let ran = rola.run(empty, &["--vault", "create", &text(vault)]);
    checked.exits("a Vault is made", &ran, 0);
    checked.wants(
        "the creation names where it was made",
        names(&ran.stdout, vault),
        &said(&ran),
    );
    checked.wants(
        "the Vault holds its configuration",
        vault.join("vault.toml").is_file(),
        &said(&ran),
    );

    // And the rules it hands down, which a Workspace fetching it begins by ignoring the platforms'
    // own files with rather than by reading them as work.
    let handed = vault.join("info/ignore/default-ignore-rule");
    checked.wants(
        "the Vault holds the rules it hands down",
        fs::read_to_string(&handed)
            .is_ok_and(|rules| rules.contains("nul") && rules.contains(".DS_Store")),
        &said(&ran),
    );

    let ran = rola.run(empty, &["--vault", "create", &text(vault)]);
    checked.exits("a Vault that is already there is refused", &ran, 10);
    checked.stderr_has(
        "the refusal says it is already there",
        &ran,
        "already exists",
    );

    // A Vault is what others sit inside, so one asked for from within a Vault is made under its
    // `vaults/` and named rather than pathed.
    let ran = rola.run(vault, &["--vault", "create", "alpha"]);
    checked.exits("a Vault inside a Vault is made by name", &ran, 0);
    checked.wants(
        "the made Vault is named under vaults",
        names(&ran.stdout, Path::new("vaults/alpha")),
        &said(&ran),
    );

    let ran = rola.run(vault, &["--vault", "create", "alpha"]);
    checked.exits(
        "a Vault inside a Vault is refused the second time",
        &ran,
        10,
    );

    let ran = rola.run(vault, &["--vault", "create", &text(vault)]);
    checked.exits("a path does not name a Vault inside a Vault", &ran, 22);

    let outer = empty.join("relative-create");
    let inner = outer.join("inner");
    fs::create_dir_all(&inner).expect("a directory to create from below");
    let ran = rola.run(&inner, &["create", "../made"]);
    checked.exits("a creation may name a parent path", &ran, 0);
    checked.wants(
        "the created Workspace is beside the run",
        outer.join("made/.rola/workspace.toml").is_file(),
        &said(&ran),
    );
}

/// What `rola support` says, and what a place stating a newer version makes it say.
///
/// The two sections are read together: the build's own ceilings are what the place is compared
/// with, so a check of one without the other would not say which side was newer.
fn support(rola: &Rola, empty: &Path, ws: &Path, vault: &Path, checked: &mut Checked) {
    // Outside any place the build answers for itself alone: every action it serves, and the two
    // model versions it writes.
    let ran = rola.run(empty, &["support"]);
    checked.exits("`support` ends successfully", &ran, 0);
    checked.stdout_has("the protocol section is named", &ran, "ROLA_PROTOCOL:");
    checked.stdout_has(
        "an action is listed by its four-digit id",
        &ran,
        "0000  handshake",
    );
    checked.stdout_has(
        "the action that negotiates is listed",
        &ran,
        "0021  capabilities",
    );
    checked.stdout_has(
        "the storage ceiling is named",
        &ran,
        "STORAGE_MAX_VERSION: 1",
    );
    checked.stdout_has("the Layout ceiling is named", &ran, "LAYOUT_MAX_VERSION: 1");
    checked.wants(
        "a run outside a place names no place",
        !ran.stdout.contains("WORKSPACE: ") && !ran.stdout.contains("VAULT: "),
        &said(&ran),
    );

    // A Workspace states both versions, and both are the ones this build writes.
    let ran = rola.run(ws, &["support"]);
    checked.exits("`support` ends successfully in a Workspace", &ran, 0);
    checked.wants(
        "the Workspace is named by the path it is at",
        names(&ran.stdout, ws),
        &said(&ran),
    );
    checked.stdout_has(
        "the Workspace's store is read as the version this build writes",
        &ran,
        "  STORAGE_VERSION: 1, supported",
    );
    checked.stdout_has(
        "the Workspace's Layout is read as the version this build writes",
        &ran,
        "  LAYOUT_VERSION: 1, supported",
    );

    // A Vault states the same two, under its own heading.
    let ran = rola.run(vault, &["support"]);
    checked.exits("`support` ends successfully in a Vault", &ran, 0);
    checked.wants(
        "the Vault is named by the path it is at",
        names(&ran.stdout, vault),
        &said(&ran),
    );
    checked.stdout_has(
        "the Vault's store is read as the version this build writes",
        &ran,
        "  STORAGE_VERSION: 1, supported",
    );
    checked.stdout_has(
        "the Vault's Layout is read as the version this build writes",
        &ran,
        "  LAYOUT_VERSION: 1, supported",
    );

    // A store written by a newer build is named with what this build reads, and the run ends with
    // the version code rather than with success.
    let store = ws.join(".rola/storage/rolast.toml");
    let stored = written(&store);
    fs::create_dir_all(store.parent().expect("the store's directory"))
        .expect("the store's directory");
    fs::write(&store, "version = 2\n").expect("stating a newer store version");

    let ran = rola.run(ws, &["support"]);
    checked.exits(
        "a store above this build ends with the version code",
        &ran,
        255,
    );
    checked.stdout_has(
        "the newer store version is named with what this build reads",
        &ran,
        "  STORAGE_VERSION: 2, unsupported, this build supports up to 1",
    );
    checked.stdout_has(
        "the way out names the store version",
        &ran,
        "HINT: update rola to a build that supports this storage version",
    );
    checked.stdout_has(
        "the Layout is still read",
        &ran,
        "  LAYOUT_VERSION: 1, supported",
    );
    restore(&store, stored);

    // The same for the Layout, which is judged against its own ceiling rather than the store's.
    let layout = ws.join(".rola/layout/model-version");
    let stated = written(&layout);
    fs::create_dir_all(layout.parent().expect("the Layout's directory"))
        .expect("the Layout's directory");
    fs::write(&layout, "2\n").expect("stating a newer Layout version");

    let ran = rola.run(ws, &["support"]);
    checked.exits(
        "a Layout above this build ends with the version code",
        &ran,
        255,
    );
    checked.stdout_has(
        "the newer Layout version is named with what this build reads",
        &ran,
        "  LAYOUT_VERSION: 2, unsupported, this build supports up to 1",
    );
    checked.stdout_has(
        "the way out names the Layout version",
        &ran,
        "HINT: update rola to a build that supports this layout version",
    );
    checked.stdout_has(
        "the store is still read",
        &ran,
        "  STORAGE_VERSION: 1, supported",
    );
    restore(&layout, stated);

    // `--json` answers the same reading as data, which is what a program asking reads.
    let ran = rola.run(ws, &["support", "--json"]);
    checked.exits("`support --json` ends successfully", &ran, 0);
    checked.wants(
        "`support --json` answers with the ceilings and the place's versions",
        json(&ran).is_some_and(|value| {
            value.get("storage_max_version").is_some()
                && value.get("layout_max_version").is_some()
                && value.get("places").is_some_and(|places| {
                    places.as_array().is_some_and(|places| {
                        places.first().is_some_and(|place| {
                            place.get("storage_version").is_some()
                                && place.get("layout_version").is_some()
                        })
                    })
                })
        }),
        &said(&ran),
    );
}

/// What a file holds, when it is there.
///
/// A version file this run writes is one the program may not have written yet, so putting it back
/// means removing it when there was none.
fn written(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}

/// Puts a file back the way it was found.
fn restore(path: &Path, held: Option<String>) {
    match held {
        Some(text) => fs::write(path, text).expect("putting the file back"),
        None => fs::remove_file(path).expect("removing the file this run wrote"),
    }
}

/// Where a run has to be: inside a Workspace for some commands, inside a Vault for others.
fn placement(rola: &Rola, empty: &Path, vault: &Path, ws: &Path, checked: &mut Checked) {
    let ran = rola.run(empty, &["status"]);
    checked.exits("a command that needs a place says there is none", &ran, 190);

    let ran = rola.run(vault, &["--vault", "status"]);
    checked.exits(
        "a command that works on a Workspace is refused inside a Vault",
        &ran,
        30,
    );
    checked.stderr_has("the refusal says where to run it", &ran, "Workspace");

    let ran = rola.run(empty, &["--workspace-dir", &text(ws), "layout", "ls"]);
    checked.exits(
        "a Workspace is reached from outside by `--workspace-dir`",
        &ran,
        0,
    );
}

/// The local work a Workspace does: what is unrecorded, and what is asked of it before an
/// account is named.
fn workspace(rola: &Rola, ws: &Path, checked: &mut Checked) {
    // A Workspace has one Layout and it is made with it, so it can be worked in at once.
    let ran = rola.run(ws, &["status"]);
    checked.exits("a fresh Workspace has nothing unrecorded", &ran, 0);
    checked.stdout_has("it says so", &ran, "nothing unrecorded");

    let ran = rola.run(ws, &["layout", "ls"]);
    checked.exits("the one Layout is listed", &ran, 0);
    checked.stdout_has("the Layout it works in is there", &ran, "main");

    // A Workspace without its Layout has nothing to answer with, which is a state an older or a
    // broken Workspace can be in rather than one a run makes.
    let layout = ws.join(".rola/layout");
    let aside = ws.join(".rola/layout.aside");
    fs::rename(&layout, &aside).expect("the Layout moved aside");

    let ran = rola.run(ws, &["status"]);
    checked.exits(
        "a Workspace holding no Layout cannot be worked in",
        &ran,
        194,
    );
    checked.stderr_has(
        "the refusal says there is no Layout",
        &ran,
        "no Layout to work in",
    );
    checked.stdout_empty("the refusal is not a result", &ran);

    fs::rename(&aside, &layout).expect("the Layout put back");

    let ran = rola.run(ws, &["status", "--json"]);
    checked.exits("`status --json` ends successfully", &ran, 0);
    checked.wants(
        "a clean status writes no record",
        jsonl(&ran).is_empty(),
        &said(&ran),
    );

    let ran = rola.run(ws, &["entries", "--json"]);
    checked.exits("a Layout's entries are listed", &ran, 0);
    checked.wants(
        "an empty Layout lists no entries",
        jsonl(&ran).is_empty(),
        &said(&ran),
    );

    // A file that is there and not recorded is what a status is for.
    let file = ws.join("file.txt");
    fs::write(&file, "work\n").expect("a file to work on");

    let ran = rola.run(ws, &["status"]);
    checked.exits("a Workspace with an unrecorded file still answers", &ran, 0);
    checked.stdout_has("the unrecorded file is named", &ran, "file.txt");

    // Recording a file is acting as someone, so without an account it is refused before anything
    // is read or written.
    let ran = rola.run(ws, &["track", &text(&file)]);
    checked.exits("tracking without an account is refused", &ran, 62);
    checked.stderr_has("the refusal says what is missing", &ran, "account");

    let ran = rola.run(ws, &["retrack", &text(&file)]);
    checked.exits(
        "retracking a path the Layout does not name is refused",
        &ran,
        251,
    );

    let ran = rola.run(ws, &["pack"]);
    checked.exits("packing what the store holds is made", &ran, 0);
}

/// Binding a Vault address as a name, which is what puts a fresh Workspace to work.
fn binding(rola: &Rola, empty: &Path, ws: &Path, checked: &mut Checked) {
    let ran = rola.run(empty, &["create", &text(ws)]);
    checked.exits("a Workspace to bind into is made", &ran, 0);

    let ran = rola.run(ws, &["bind"]);
    checked.exits("binding with no address is refused", &ran, 70);
    checked.stderr_has("the refusal says what is missing", &ran, "address");

    // The name is one thing said once: the Vault is bound under it and the Layout being worked in
    // is pointed at it, and the Workspace reaches for the Vault.
    let ran = rola.run(ws, &["bind", "rola://127.0.0.1:7001/"]);
    checked.exits("an address is bound as `origin`", &ran, 0);
    checked.stdout_has("the binding names the name", &ran, "origin");
    checked.stdout_has("the binding names the address", &ran, "127.0.0.1:7001");
    checked.stdout_has("it says the Layout tracks it", &ran, "tracks");
    checked.wants(
        "the one Layout is the directory a run works in",
        ws.join(".rola/layout").is_dir() && !ws.join(".rola/layouts").exists(),
        &said(&ran),
    );
    checked.wants(
        "the Layout tracks the Vault of the same name",
        fs::read_to_string(ws.join(".rola/layout/TRACK")).is_ok_and(|it| it.trim() == "origin"),
        &said(&ran),
    );

    let ran = rola.run(ws, &["vault"]);
    checked.exits("the bound Vault is listed", &ran, 0);
    checked.stdout_has("the bound Vault is the one reached for", &ran, "origin");

    let ran = rola.run(ws, &["layout", "ls", "--json"]);
    checked.exits("the Layout is listed as data", &ran, 0);
    checked.wants(
        "the one Layout is marked as the one worked in",
        json(&ran).is_some_and(|value| {
            layout_of(&value, "main").and_then(|item| item.get("is_current"))
                == Some(&serde_json::Value::Bool(true))
        }),
        &said(&ran),
    );

    let ran = rola.run(ws, &["status"]);
    checked.exits("the Workspace is now one that can be worked in", &ran, 0);

    // Binding it again under the same name is how the address is changed, the same as
    // `rola vault bind`: the Layout that tracks it is the one this binding made, so it is the same
    // binding said again rather than a name in the way.
    let ran = rola.run(ws, &["bind", "rola://127.0.0.1:7002/"]);
    checked.exits("binding a name that is there changes it", &ran, 0);
    checked.stdout_has("the new address is named", &ran, "127.0.0.1:7002");
    checked.wants(
        "the changed address is written down",
        fs::read_to_string(ws.join(".rola/workspace.toml")).is_ok_and(|it| it.contains("7002")),
        &said(&ran),
    );

    // A name is normalised the way a name used as a directory key is, so what is bound is the
    // kebab-case form of what was written.
    let ran = rola.run(ws, &["bind", "rola://127.0.0.1:7004/", "Up Stream"]);
    checked.exits("a name is normalised", &ran, 0);
    checked.stdout_has("the normalised name is named", &ran, "up-stream");
    checked.wants(
        "the Vault is bound under the normalised name",
        fs::read_to_string(ws.join(".rola/workspace.toml"))
            .is_ok_and(|it| it.contains("up-stream")),
        &said(&ran),
    );
    checked.wants(
        "the Layout goes on tracking the Vault it tracked",
        fs::read_to_string(ws.join(".rola/layout/TRACK")).is_ok_and(|it| it.trim() == "origin"),
        &said(&ran),
    );

    // A name that holds no name at all is refused: it cannot be a directory. The word is one the
    // parser reads as a positional, so what is refused is the name rather than a flag in its place.
    let ran = rola.run(ws, &["bind", "rola://127.0.0.1:7005/", "."]);
    checked.exits("a name that is not one is refused", &ran, 190);
    checked.stderr_has(
        "the refusal says it is not a name",
        &ran,
        "name a Vault may be bound under",
    );
    checked.stdout_empty("the refusal is not a result", &ran);
    checked.wants(
        "the refused address was not written down",
        !fs::read_to_string(ws.join(".rola/workspace.toml"))
            .unwrap_or_default()
            .contains("7005"),
        &said(&ran),
    );

    // An address that will not read is refused the way `rola vault bind` refuses one.
    let ran = rola.run(ws, &["bind", "not an address", "other"]);
    checked.exits("an address that is not one is refused", &ran, 70);
    checked.stderr_has(
        "the refusal says it is not an address",
        &ran,
        "not an address",
    );

    let ran = rola.run(empty, &["bind", "rola://127.0.0.1:7006/"]);
    checked.exits("binding outside a Workspace is refused", &ran, 11);
    checked.stdout_empty("the refusal is not a result", &ran);

    // `--no-set-default-vault` binds the address without choosing the Vault to reach for; the
    // Layout still tracks the Vault it tracked, since what the work goes to is not this command's
    // to change out from under it.
    fs::remove_dir_all(ws).expect("the Workspace that was bound into");
    let ran = rola.run(empty, &["create", &text(ws)]);
    checked.exits("a third Workspace is made", &ran, 0);

    let ran = rola.run(ws, &["bind", "rola://127.0.0.1:7007/"]);
    checked.exits("a binding points the Layout at the Vault", &ran, 0);
    checked.stdout_has("it says the Layout tracks it", &ran, "tracks");
    checked.wants(
        "the Layout tracks it",
        fs::read_to_string(ws.join(".rola/layout/TRACK")).is_ok_and(|it| it.trim() == "origin"),
        &said(&ran),
    );

    let ran = rola.run(ws, &["status"]);
    checked.exits("the Workspace is one that can be worked in", &ran, 0);

    // `--no-set-default-vault` binds the address without choosing the Vault to reach for.
    fs::remove_dir_all(ws).expect("the Workspace that was bound into");
    let ran = rola.run(empty, &["create", &text(ws)]);
    checked.exits("a fourth Workspace is made", &ran, 0);

    let ran = rola.run(
        ws,
        &["bind", "rola://127.0.0.1:7008/", "--no-set-default-vault"],
    );
    checked.exits("a binding may leave the default Vault alone", &ran, 0);
    checked.stdout_has("the Layout is still tracking a Vault", &ran, "tracks");

    let ran = rola.run(ws, &["vault", "default"]);
    checked.exits("no default Vault was chosen", &ran, 0);
    checked.stdout_empty("nothing is named as the default Vault", &ran);
}

/// The one Layout a Workspace works in, and a Vault's one.
fn layouts(rola: &Rola, ws: &Path, vault: &Path, checked: &mut Checked) {
    let ran = rola.run(ws, &["layout", "ls"]);
    checked.exits("the Layout is listed", &ran, 0);
    checked.stdout_has("the Layout it works in is there", &ran, "main");

    let ran = rola.run(ws, &["layout", "ls", "--json"]);
    checked.exits("the Layout is listed as data", &ran, 0);
    checked.wants(
        "the listing names the one Layout and says it is the one worked in",
        json(&ran).is_some_and(|value| {
            layout_of(&value, "main").and_then(|item| item.get("is_current"))
                == Some(&serde_json::Value::Bool(true))
        }),
        &said(&ran),
    );

    let ran = rola.run(ws, &["layout", "entry", "create"]);
    checked.exits(
        "a layout command without its arguments is refused",
        &ran,
        191,
    );

    let ran = rola.run(vault, &["--vault", "layout", "ls"]);
    checked.exits("a Vault's one Layout is listed", &ran, 0);
    checked.stdout_has("the Vault's Layout is named truth", &ran, "truth");
}

/// The store a Workspace keeps, written to and read back by hand.
fn storage(rola: &Rola, ws: &Path, files: &Path, checked: &mut Checked) {
    let source = files.join("a.txt");
    fs::write(&source, "hello storage\n").expect("a file to store");

    let ran = rola.run(ws, &["storage", "ls-storaged"]);
    checked.exits("a fresh store is listed", &ran, 0);
    checked.wants(
        "a fresh store holds nothing",
        ran.stdout.trim().is_empty(),
        &said(&ran),
    );

    let ran = rola.run(ws, &["storage", "write-file", &text(&source)]);
    checked.exits("a file's content is stored", &ran, 0);
    let key = ran.stdout.trim().to_owned();
    checked.wants(
        "what is stored is named by its hash",
        key.starts_with("blake3:") && key.len() == "blake3:".len() + 64,
        &said(&ran),
    );

    let ran = rola.run(ws, &["storage", "ls-storaged", "--json"]);
    checked.wants(
        "the stored key is listed",
        jsonl(&ran)
            .iter()
            .any(|value| value.as_str() == Some(key.as_str())),
        &said(&ran),
    );

    let ran = rola.run(ws, &["storage", "ls-storaged", "--json"]);
    checked.wants(
        "the listing is one key a line",
        jsonl(&ran) == [serde_json::Value::String(key.clone())],
        &said(&ran),
    );

    let ran = rola.run(ws, &["storage", "write-file", &text(&source), "--json"]);
    checked.exits("storing answers as data when asked", &ran, 0);
    checked.wants(
        "the answer names the hash and whether it was cut",
        json(&ran)
            .is_some_and(|value| value.get("hash").is_some() && value.get("chunked").is_some()),
        &said(&ran),
    );

    let ran = rola.run(
        ws,
        &["storage", "write-file", &text(&files.join("missing.txt"))],
    );
    checked.exits("a path that is not a file is refused", &ran, 82);
    checked.stderr_has("the refusal says it is not a file", &ran, "not a file");

    // What is written out is written under its own hash, in the directory named.
    let extracted = files.join("out");
    fs::create_dir_all(&extracted).expect("a directory to write into");
    let ran = rola.run(ws, &["storage", "extract-file", &key, &text(&extracted)]);
    checked.exits("stored content is written out", &ran, 0);
    let written = extracted.join(key.trim_start_matches("blake3:"));
    checked.wants(
        "what was written out is what was stored",
        fs::read_to_string(&written).ok().as_deref() == Some("hello storage\n"),
        &said(&ran),
    );

    // The head of the hash names the same content, since nothing here starts with it.
    let head = &key.trim_start_matches("blake3:")[..8];
    let by_head = files.join("out-by-head");
    fs::create_dir_all(&by_head).expect("a directory to write into");
    let ran = rola.run(ws, &["storage", "extract-file", head, &text(&by_head)]);
    checked.exits("a hash written by its head names the same content", &ran, 0);
    checked.wants(
        "what the head named wrote the same bytes",
        fs::read_to_string(by_head.join(key.trim_start_matches("blake3:")))
            .ok()
            .as_deref()
            == Some("hello storage\n"),
        &said(&ran),
    );

    let ran = rola.run(ws, &["storage", "extract-file", "1234"]);
    checked.exits("a head that names nothing is refused", &ran, 86);
    let ran = rola.run(ws, &["storage", "extract-file", "not-a-hash"]);
    checked.exits("a word that is not a hash at all is refused", &ran, 86);

    let ran = rola.run(ws, &["storage", "extract-file"]);
    checked.exits("extracting without a hash is refused", &ran, 84);

    // The store is checked as it stands, which is what `rola fsck` is for.
    let ran = rola.run(ws, &["fsck"]);
    checked.exits("a store that holds together is checked", &ran, 0);
    checked.stdout_has(
        "the check says the store holds together",
        &ran,
        "holds together",
    );

    let ran = rola.run(ws, &["fsck", "--json"]);
    checked.wants(
        "the check answers as data when asked",
        jsonl(&ran).first().is_some_and(|store| {
            store
                .get("broken_packs")
                .is_some_and(serde_json::Value::is_array)
                && store
                    .get("missing_packs")
                    .is_some_and(serde_json::Value::is_array)
                && store
                    .get("corrupt")
                    .is_some_and(serde_json::Value::is_array)
                && store
                    .get("checked_packs")
                    .is_some_and(serde_json::Value::is_number)
        }),
        &said(&ran),
    );

    let ran = rola.run(ws, &["fsck", "extra"]);
    checked.exits("a word fsck cannot use is refused", &ran, 14);
}

/// The version control index, written to and read back by hand.
fn index(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let ran = rola.run(ws, &["vcs-index", "ls-str"]);
    checked.exits("a fresh index is listed", &ran, 0);
    checked.wants(
        "a fresh index holds no text objects",
        ran.stdout.trim().is_empty(),
        &said(&ran),
    );

    let ran = rola.run(ws, &["vcs-index", "create-rootver"]);
    checked.exits("the root version is written", &ran, 0);
    let root = ran.stdout.trim().to_owned();
    checked.wants(
        "the root version is named by a hash",
        root.len() == 64 && root.chars().all(|character| character.is_ascii_hexdigit()),
        &said(&ran),
    );

    let ran = rola.run(ws, &["vcs-index", "print-rootver"]);
    checked.exits("the root version is printed", &ran, 0);
    checked.wants(
        "what is printed is what was written",
        ran.stdout.trim() == root,
        &said(&ran),
    );

    let ran = rola.run(ws, &["vcs-index", "write-creator", "artist"]);
    checked.exits("a Creator is written", &ran, 0);
    let creator = ran.stdout.trim().to_owned();

    let ran = rola.run(ws, &["vcs-index", "write-msg", "first cut"]);
    checked.exits("a Message is written", &ran, 0);
    let message = ran.stdout.trim().to_owned();

    let ran = rola.run(ws, &["vcs-index", "ls-str", "--json"]);
    checked.exits("the text objects are listed", &ran, 0);
    let listed = jsonl(&ran);
    checked.wants(
        "the Creator is listed",
        listed
            .iter()
            .any(|value| value.as_str() == Some(creator.as_str())),
        &said(&ran),
    );
    checked.wants(
        "the Message is listed",
        listed
            .iter()
            .any(|value| value.as_str() == Some(message.as_str())),
        &said(&ran),
    );

    let ran = rola.run(
        ws,
        &[
            "vcs-index",
            "ls-versions",
            "--format",
            "{{ versions.hash }}",
        ],
    );
    checked.stdout_has("the root version is listed among the versions", &ran, &root);

    let ran = rola.run(ws, &["vcs-index", "ls-versions", "--json"]);
    checked.exits("the versions are listed as records", &ran, 0);
    let listed = jsonl(&ran);
    checked.wants(
        "a version record names its own hash",
        listed
            .iter()
            .any(|value| value.get("hash").and_then(JsonValue::as_str) == Some(root.as_str())),
        &said(&ran),
    );

    let ran = rola.run(ws, &["vcs-index", "read", &root]);
    checked.exits("one index object is read back", &ran, 0);
    checked.stdout_has("what is read names the object", &ran, &root);

    // The head of the hash reads the same object, since only one here starts with it.
    let ran = rola.run(ws, &["vcs-index", "read", &root[..8]]);
    checked.exits("an index object is read by the head of its hash", &ran, 0);
    checked.stdout_has("what the head read names the object", &ran, &root);

    let ran = rola.run(ws, &["vcs-index", "read", "1234"]);
    checked.exits(
        "a head that names nothing in the index is refused",
        &ran,
        123,
    );

    // The inverse index is derived data: building it reads the objects, and a second build has
    // nothing left to read.
    let ran = rola.run(ws, &["inv-idx", "rebuild", "--json"]);
    checked.exits("the inverse index is built", &ran, 0);
    checked.wants(
        "a first build reads the objects",
        json(&ran).is_some_and(|value| {
            value.get("mode").and_then(JsonValue::as_str) == Some("full")
                && value.get("objects_read").and_then(JsonValue::as_u64) > Some(0)
        }),
        &said(&ran),
    );

    let ran = rola.run(ws, &["inv-idx", "rebuild", "--json"]);
    checked.wants(
        "a second build has nothing to read",
        json(&ran).is_some_and(|value| {
            value.get("mode").and_then(JsonValue::as_str) == Some("fresh")
                && value.get("objects_read").and_then(JsonValue::as_u64) == Some(0)
        }),
        &said(&ran),
    );

    let ran = rola.run(ws, &["inv-idx", "list", "--json"]);
    checked.exits("the inverse index is listed", &ran, 0);
    checked.wants(
        "the root version is listed as the root, numbered before the first",
        jsonl(&ran).iter().any(|row| {
            row.get("hash") == Some(&JsonValue::String(root.clone()))
                && row.get("is_root") == Some(&JsonValue::Bool(true))
                && row.get("number") == Some(&JsonValue::Null)
        }),
        &said(&ran),
    );

    let ran = rola.run(ws, &["inv-idx", "list", "--kind", "version", "--json"]);
    checked.exits("one kind of row is listed", &ran, 0);
    checked.wants(
        "the listing draws a kind and a hash a line",
        jsonl(&ran)
            .iter()
            .all(|row| row.get("kind").and_then(JsonValue::as_str) == Some("version")),
        &said(&ran),
    );

    let ran = rola.run(ws, &["inv-idx", "list", "--kind", "nope"]);
    checked.exits("a kind nothing is is refused", &ran, 134);
}

/// Whether a version's content is stored here, and which Vaults could provide it.
fn existence(rola: &Rola, ws: &Path, files: &Path, checked: &mut Checked) {
    let source = files.join("offline.txt");
    fs::write(&source, "the content a version names\n").expect("a file to store");

    let ran = rola.run(ws, &["storage", "write-file", &text(&source)]);
    checked.exits("content is stored for a variant", &ran, 0);
    let storage = ran.stdout.trim().to_owned();

    let ran = rola.run(ws, &["vcs-index", "print-rootver"]);
    checked.exits("the root version is known", &ran, 0);
    let root = ran.stdout.trim().to_owned();

    let ran = rola.run(ws, &["vcs-index", "write-creator", "artist"]);
    checked.exits("a Creator is written for the variant", &ran, 0);
    let creator = ran.stdout.trim().to_owned();

    let ran = rola.run(ws, &["vcs-index", "write-msg", "offline"]);
    checked.exits("a Message is written for the variant", &ran, 0);
    let message = ran.stdout.trim().to_owned();

    let ran = rola.run(
        ws,
        &[
            "vcs-index",
            "write-variant",
            &root,
            &storage,
            &creator,
            &message,
        ],
    );
    checked.exits("a variant is written over stored content", &ran, 0);
    let variant = ran.stdout.trim().to_owned();

    let ran = rola.run(ws, &["vcs-index", "write-version", &variant]);
    checked.exits("a version is written over the variant", &ran, 0);
    let version = ran.stdout.trim().to_owned();

    // The answers keep the order the targets were written in, and a root names no content.
    let ran = rola.run(ws, &["vcs-index", "can-retrack-offline", &version, &root]);
    checked.exits("a check answers every target", &ran, 0);
    checked.wants(
        "the answers keep the order asked",
        ran.stdout.lines().collect::<Vec<_>>() == [format!("{version} yes"), format!("{root} no")],
        &said(&ran),
    );

    // A whole hash the index does not hold is answered, not refused: the content is not here.
    let absent = "0".repeat(64);
    let ran = rola.run(ws, &["vcs-index", "can-retrack-offline", &absent]);
    checked.exits("a hash nothing holds is answered", &ran, 0);
    checked.stdout_has(
        "the answer says it is not here",
        &ran,
        &format!("{absent} no"),
    );

    let ran = rola.run(ws, &["vcs-index", "can-retrack-offline", "not-a-path.psd"]);
    checked.exits("a word that names nothing is refused", &ran, 123);

    let ran = rola.run(
        ws,
        &["vcs-index", "can-retrack-offline", &version, "--json"],
    );
    checked.exits("the check answers as data when asked", &ran, 0);
    checked.wants(
        "each answer is keyed by the target it is about",
        json(&ran).is_some_and(|value| {
            value
                .get("targets")
                .and_then(JsonValue::as_array)
                .is_some_and(|targets| {
                    targets.len() == 1
                        && targets[0].get("target").and_then(JsonValue::as_str)
                            == Some(version.as_str())
                        && targets[0].get("offline") == Some(&JsonValue::Bool(true))
                })
        }),
        &said(&ran),
    );

    // A search is the one thing here that reaches the network, and the two things it cannot do
    // are refused before it reaches anything.
    let ran = rola.run(ws, &["vcs-index", "search-source", &version, "--offline"]);
    checked.exits("an offline run may not search", &ran, 252);

    let ran = rola.run(ws, &["vcs-index", "search-source", &version]);
    checked.exits("a search acts as an account", &ran, 62);
}

/// Moving, copying and removing a path by hand.
fn movement(rola: &Rola, plain: &Path, files: &Path, checked: &mut Checked) {
    let one = files.join("one.txt");
    let two = files.join("two.txt");
    let three = files.join("three.txt");
    fs::write(&one, "one\n").expect("a file to move about");

    let ran = rola.run(plain, &["fs-ops", "cp", &text(&one), &text(&two)]);
    checked.exits("a path is copied", &ran, 0);
    checked.wants("the copy is there", two.is_file(), &said(&ran));

    let ran = rola.run(plain, &["fs-ops", "mv", &text(&two), &text(&three)]);
    checked.exits("a path is moved", &ran, 0);
    checked.wants(
        "the moved path is at its new name and not the old one",
        three.is_file() && !two.exists(),
        &said(&ran),
    );

    let ran = rola.run(plain, &["fs-ops", "rm", &text(&three)]);
    checked.exits("a path is removed", &ran, 0);
    checked.wants("the removed path is gone", !three.exists(), &said(&ran));

    // A destination that names a directory is the place the path is put into, under the name it
    // already has, so the directory a shell completes to works as an argument.
    let place = files.join("place");
    fs::create_dir_all(&place).expect("a directory to put paths into");
    let four = files.join("four.txt");
    fs::write(&four, "four\n").expect("a file to put into a directory");

    let ran = rola.run(plain, &["fs-ops", "cp", &text(&four), &text(&place)]);
    checked.exits("a path is copied into a directory", &ran, 0);
    checked.wants(
        "the copy lands inside the directory under its own name",
        place.join("four.txt").is_file(),
        &said(&ran),
    );

    let trailing = format!("{}{}", text(&place), std::path::MAIN_SEPARATOR);
    let ran = rola.run(plain, &["fs-ops", "mv", &text(&four), &trailing]);
    checked.exits("a path is moved into a directory", &ran, 0);
    checked.wants(
        "the moved path is inside the directory and not where it was",
        place.join("four.txt").is_file() && !four.exists(),
        &said(&ran),
    );

    // A path put onto itself changes nothing, and one put into the directory it holds would be read
    // while it is written.
    let ran = rola.run(
        plain,
        &[
            "fs-ops",
            "mv",
            &text(&place.join("four.txt")),
            &text(&place),
        ],
    );
    checked.exits("a move onto its own directory is refused", &ran, 111);

    let tree = files.join("tree");
    fs::create_dir_all(tree.join("sub")).expect("a tree to move into itself");
    let ran = rola.run(
        plain,
        &["fs-ops", "mv", &text(&tree), &text(&tree.join("sub"))],
    );
    checked.exits("a move into the source itself is refused", &ran, 111);

    let ran = rola.run(plain, &["fs-ops", "cp"]);
    checked.exits("a copy without its paths is refused", &ran, 110);

    // A Workspace's `.rola` data is left out of every operation unless the run says it may destroy
    // the Workspace it belongs to.
    let data = files.join("data");
    fs::create_dir_all(data.join(".rola/storage")).expect("a workspace data directory");
    fs::write(data.join(".rola/storage/one"), b"one\n").expect("its content");
    fs::write(data.join("work.txt"), b"work\n").expect("work beside it");

    let copied = files.join("data-copy");
    let ran = rola.run(plain, &["fs-ops", "cp", &text(&data), &text(&copied)]);
    checked.exits("a copy leaves the workspace data out", &ran, 0);
    checked.wants(
        "the copy holds the work and not the data",
        copied.join("work.txt").is_file() && !copied.join(".rola").exists(),
        &said(&ran),
    );

    let whole = files.join("data-whole");
    let ran = rola.run(
        plain,
        &[
            "fs-ops",
            "cp",
            &text(&data),
            &text(&whole),
            "--allow-destroy-workspace",
        ],
    );
    checked.exits("a copy may take the workspace data", &ran, 0);
    checked.wants(
        "the whole copy holds the data",
        whole.join(".rola/storage/one").is_file(),
        &said(&ran),
    );

    let moved = files.join("data-moved");
    let ran = rola.run(plain, &["fs-ops", "mv", &text(&data), &text(&moved)]);
    checked.exits("a move leaves the workspace data where it was", &ran, 0);
    checked.wants(
        "the work moved and the data stayed",
        moved.join("work.txt").is_file()
            && !moved.join(".rola").exists()
            && data.join(".rola/storage/one").is_file()
            && !data.join("work.txt").exists(),
        &said(&ran),
    );

    let ran = rola.run(plain, &["fs-ops", "rm", &text(&data)]);
    checked.exits("a removal leaves the workspace data", &ran, 0);
    checked.wants(
        "the data survives a removal without the flag",
        data.join(".rola/storage/one").is_file(),
        &said(&ran),
    );

    let ran = rola.run(
        plain,
        &["fs-ops", "rm", &text(&data), "--allow-destroy-workspace"],
    );
    checked.exits("a removal may take the workspace data", &ran, 0);
    checked.wants(
        "the data is gone with the flag",
        !data.join(".rola").exists(),
        &said(&ran),
    );

    // A relative path that starts with `..` is read from the run's directory, not flattened into
    // the current directory before the command sees it.
    let above = files.join("above");
    let inside = above.join("inside");
    fs::create_dir_all(&inside).expect("a directory to walk out of");
    let source = above.join("source.txt");
    fs::write(&source, "above\n").expect("a file above the run");

    let ran = rola.run(&inside, &["fs-ops", "mv", "../source.txt", "./moved.txt"]);
    checked.exits("a move may name a parent path", &ran, 0);
    checked.wants(
        "the moved file comes from above the run",
        inside.join("moved.txt").is_file() && !source.exists(),
        &said(&ran),
    );

    let to_copy = above.join("copy.txt");
    fs::write(&to_copy, "copy\n").expect("a file above the run to copy");
    let ran = rola.run(&inside, &["fs-ops", "cp", "../copy.txt", "./copied.txt"]);
    checked.exits("a copy may name a parent path", &ran, 0);
    checked.wants(
        "the copied file comes from above the run",
        inside.join("copied.txt").is_file() && to_copy.is_file(),
        &said(&ran),
    );

    let to_remove = above.join("same.txt");
    let decoy = inside.join("same.txt");
    fs::write(&to_remove, "above\n").expect("a file to remove above the run");
    fs::write(&decoy, "inside\n").expect("a file of the same name in the run");
    let ran = rola.run(&inside, &["fs-ops", "rm", "../same.txt"]);
    checked.exits("a removal may name a parent path", &ran, 0);
    checked.wants(
        "the removal takes the parent file and leaves the file beside the run",
        !to_remove.exists() && decoy.is_file(),
        &said(&ran),
    );
}

/// Separate stores: making one, binding it, and writing through it.
///
/// A Workspace binds a store beside it, writes into that store, and falls back to its own when the
/// bound one is moved away. The refusals are the ones a person meets: a store that is already one,
/// a path that is no store, a place that is a Workspace, and a store that is the place's own.
fn foreign_storage(rola: &Rola, root: &Path, checked: &mut Checked) {
    let store = root.join("shared");
    let ws = root.join("ws");
    let plain = root.join("plain");
    let init = root.join("init");
    fs::create_dir_all(&plain).expect("a plain directory");
    fs::create_dir_all(&init).expect("a directory to make a store in");

    let ran = rola.run(root, &["storage", "create", &text(&store)]);
    checked.exits("a store is made where none was", &ran, 0);
    checked.wants(
        "the store carries its configuration",
        store.join("rolast.toml").is_file(),
        &said(&ran),
    );

    let ran = rola.run(root, &["storage", "create", &text(&store)]);
    checked.exits("a directory that is a store already is refused", &ran, 10);

    let ran = rola.run(root, &["create", &text(&ws)]);
    checked.exits("a Workspace to bind the store to is made", &ran, 0);

    let ran = rola.run(&ws, &["bind", &text(&store)]);
    checked.exits("a store is bound to the Workspace", &ran, 0);
    let config = fs::read_to_string(ws.join(".rola").join("workspace.toml")).unwrap_or_default();
    checked.wants(
        "the Workspace configuration names the store",
        config.contains(&text(&store)),
        &config,
    );
    let record = fs::read_to_string(store.join("rolast.toml")).unwrap_or_default();
    checked.wants(
        "the store records the Workspace",
        record.contains(&text(&ws)),
        &record,
    );

    let source = ws.join("through.txt");
    fs::write(&source, "written through the binding\n").expect("a file to write");
    let ran = rola.run(&ws, &["storage", "write-file", "through.txt"]);
    checked.exits("a file is written", &ran, 0);
    checked.wants(
        "the content lands in the bound store",
        files_under(&store.join("obj")) == 1,
        &said(&ran),
    );
    checked.wants(
        "the Workspace's own store is left empty",
        files_under(&ws.join(".rola").join("storage").join("obj")) == 0,
        &said(&ran),
    );

    let moved = root.join("shared-moved");
    fs::rename(&store, &moved).expect("the store is moved away");
    let fallback = ws.join("fallback.txt");
    fs::write(&fallback, "written when the binding is gone\n").expect("a file to fall back with");
    let ran = rola.run(&ws, &["storage", "write-file", "fallback.txt"]);
    checked.exits("a write with the binding gone still ends", &ran, 0);
    checked.stderr_has(
        "the missing binding is said rather than silently skipped",
        &ran,
        "Skipping store",
    );
    checked.wants(
        "the write falls back to the Workspace's own store",
        files_under(&ws.join(".rola").join("storage").join("obj")) == 1,
        &said(&ran),
    );
    fs::rename(&moved, &store).expect("the store is put back");

    let ran = rola.run(&ws, &["bind", &text(&plain)]);
    checked.exits("a directory that is no store is refused", &ran, 11);

    let ran = rola.run(&ws, &["bind", &text(&root.join("missing-store"))]);
    checked.exits("a store that is not there is refused", &ran, 11);

    let ran = rola.run(&ws, &["bind", &text(&store)]);
    checked.exits("binding the same store again ends", &ran, 0);
    checked.stdout_has(
        "binding it again says it is already in the list",
        &ran,
        "already",
    );

    let ran = rola.run(&ws, &["bind", &text(&ws.join(".rola").join("storage"))]);
    checked.exits("binding the Workspace's own store is refused", &ran, 93);

    let ran = rola.run(
        root,
        &["create", &text(&root.join("both")), "--storage", "--vault"],
    );
    checked.exits("a store and a Vault at once is refused", &ran, 22);

    let ran = rola.run(&init, &["init", "--storage"]);
    checked.exits("a store is made in the current directory", &ran, 0);
    checked.wants(
        "the store is made without making a Workspace",
        init.join("rolast.toml").is_file() && !init.join(".rola").is_dir(),
        &said(&ran),
    );

    let ran = rola.run(root, &["create", &text(&ws), "--storage"]);
    checked.exits("a Workspace cannot be made a store", &ran, 93);

    let child = root.join("child");
    fs::create_dir_all(&child).expect("a directory to make a store from");
    let ran = rola.run(&child, &["storage", "create", "../relative-store"]);
    checked.exits("a store may be made beside the run", &ran, 0);
    checked.wants(
        "the store is made beside the run",
        root.join("relative-store/rolast.toml").is_file(),
        &said(&ran),
    );

    let write_child = ws.join("write-child");
    fs::create_dir_all(&write_child).expect("a directory to write from");
    let write_file = ws.join("nested-write.txt");
    fs::write(&write_file, "written from a child directory\n").expect("a file to write");
    let ran = rola.run(
        &write_child,
        &["storage", "write-file", "../nested-write.txt"],
    );
    checked.exits("a write may name a parent path", &ran, 0);
    checked.stdout_has("the stored content is named by a hash", &ran, "blake3:");
}

/// How many files a store directory holds, or none when it is absent.
fn files_under(root: &Path) -> usize {
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };

    entries
        .filter_map(Result::ok)
        .map(|entry| {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                files_under(&entry.path())
            } else {
                1
            }
        })
        .sum()
}

/// Collecting what the Layout does not reference, what `rola pack --garbage-collect` does.
///
/// Three shapes of run, one each: a Workspace whose Layout names nothing, so everything its store
/// holds is what a collecting takes away; a Vault, whose truth Layout is the roots the same way;
/// and a Workspace with real tracked work, whose whole chain is what a collecting must keep while
/// what nothing names goes beside it.
fn collecting(
    rola: &Rola,
    empty: &Path,
    ws: &Path,
    vault: &Path,
    chain: &Path,
    checked: &mut Checked,
) {
    let ran = rola.run(empty, &["create", &text(ws)]);
    checked.exits("a Workspace to collect in is made", &ran, 0);

    let source = ws.join("loose.txt");
    fs::write(&source, "nothing names this\n").expect("a file nothing references");
    let ran = rola.run(ws, &["storage", "write-file", &text(&source)]);
    checked.exits("a file nothing references is stored", &ran, 0);
    let key = ran.stdout.trim().to_owned();

    // The Layout names nothing and the store holds something: without `--force` the run refuses,
    // since agreeing to it would be agreeing to empty the store without having seen that it would.
    let ran = rola.run(ws, &["pack", "--garbage-collect"]);
    checked.exits(
        "a collecting that would take the whole store is refused",
        &ran,
        105,
    );

    // What the run names with `--grace` is what the collecting holds it by: a day keeps what was
    // written a moment ago, and says so.
    let ran = rola.run(
        ws,
        &["pack", "--garbage-collect", "--grace", "24h", "--force"],
    );
    checked.exits("a collecting with a named grace ends successfully", &ran, 0);
    checked.stdout_has(
        "what was written a moment ago is taken by nothing",
        &ran,
        "Removed 0 index entries",
    );
    checked.stderr_has(
        "the grace is said, and what it kept is counted",
        &ran,
        "written recently",
    );

    let ran = rola.run(ws, &["storage", "ls-storaged", "--json"]);
    checked.wants(
        "the kept entry is still listed",
        jsonl(&ran)
            .iter()
            .any(|value| value.as_str() == Some(key.as_str())),
        &said(&ran),
    );

    // A grace beside a laying-out is a word that would do nothing, so it is refused, and so is one
    // the run cannot read.
    let ran = rola.run(ws, &["pack", "--grace", "24h", "--force"]);
    checked.exits("a grace beside a laying-out is refused", &ran, 107);
    checked.stderr_has(
        "the refusal says the grace has nothing to hold",
        &ran,
        "not collecting",
    );

    let ran = rola.run(
        ws,
        &[
            "pack",
            "--garbage-collect",
            "--grace",
            "nonsense",
            "--force",
        ],
    );
    checked.exits("a grace the run cannot read is refused", &ran, 107);
    checked.stderr_has("the refusal names what was written", &ran, "nonsense");

    // `--grace 0` is the run asking for nothing to be held back: what was written a moment ago is
    // taken all the same.
    let ran = rola.run(
        ws,
        &["pack", "--garbage-collect", "--grace", "0", "--force"],
    );
    checked.exits("a collecting with no grace takes the fresh entry", &ran, 0);
    checked.stdout_has(
        "what was written a moment ago is taken",
        &ran,
        "1 store entries",
    );

    let ran = rola.run(ws, &["storage", "ls-storaged"]);
    checked.wants(
        "what the run refused to hold back is gone",
        ran.stdout.trim().is_empty(),
        &said(&ran),
    );

    // The configuration is the default the run fills with when it names nothing itself: a
    // Workspace whose file suppresses the grace collects without the flag saying so.
    let config = ws.join(".rola/workspace.toml");
    let held = fs::read_to_string(&config).unwrap_or_default();
    fs::write(&config, format!("{held}\n[gc]\ngrace = 0\n")).expect("the Workspace configuration");

    fs::write(&source, "written again, nothing names this\n").expect("another loose file");
    let ran = rola.run(ws, &["storage", "write-file", &text(&source)]);
    checked.exits("another file nothing references is stored", &ran, 0);

    let ran = rola.run(ws, &["pack", "--garbage-collect", "--force"]);
    checked.exits(
        "the configuration's grace is what the collecting keeps by",
        &ran,
        0,
    );
    checked.stdout_has(
        "what the configuration suppressed was taken",
        &ran,
        "1 store entries",
    );

    // A run in neither a Vault nor a Workspace has no roots at all, and is refused rather than
    // answered with a collecting that would take everything away.
    let ran = rola.run(empty, &["pack", "--garbage-collect", "--force"]);
    checked.exits("a collecting without a Layout is refused", &ran, 105);
    checked.stderr_has(
        "the refusal says there are no roots",
        &ran,
        "No Layout was found",
    );

    // A Workspace with merges waiting keeps what no chain names, so it is refused outright.
    let merging = ws.join(".rola/MERGING");
    fs::write(
        &merging,
        format!("00000000-0000-0000-0000-000000000000 {}\n", "0".repeat(64)),
    )
    .expect("a merge in progress");
    let ran = rola.run(ws, &["pack", "--garbage-collect", "--force"]);
    checked.exits(
        "a collecting beside a merge in progress is refused",
        &ran,
        106,
    );
    checked.stderr_has("the refusal says what is waiting", &ran, "merges waiting");
    fs::remove_file(&merging).expect("the merge in progress taken away");

    collecting_in_vault(rola, empty, vault, checked);
    collecting_beside_work(rola, chain, checked);
    collecting_a_store(rola, empty, checked);
}

/// Collecting a store a run stands in, which has no Layout and no index of its own.
fn collecting_a_store(rola: &Rola, empty: &Path, checked: &mut Checked) {
    let store = empty.join("bare-store");
    let ran = rola.run(empty, &["storage", "create", &text(&store)]);
    checked.exits("a store to collect in is made", &ran, 0);

    let source = store.join("nothing-names-this.txt");
    fs::write(&source, "nothing names this either\n").expect("a file nothing references");
    let ran = rola.run(&store, &["storage", "write-file", &text(&source)]);
    checked.exits("the store holds a file nothing references", &ran, 0);

    let ran = rola.run(
        &store,
        &["pack", "--garbage-collect", "--grace", "0", "--force"],
    );
    checked.exits(
        "a store that records no place is refused, even with --force",
        &ran,
        105,
    );
    checked.stderr_has(
        "the refusal says there is no usable root",
        &ran,
        "No usable root",
    );
    checked.wants(
        "the store keeps its content",
        files_under(&store.join("obj")) == 1,
        "the object is still there",
    );
}

/// Collecting inside a Vault, whose truth Layout is the roots the same way a Workspace's is.
fn collecting_in_vault(rola: &Rola, empty: &Path, vault: &Path, checked: &mut Checked) {
    let ran = rola.run(empty, &["--vault", "create", &text(vault)]);
    checked.exits("a Vault to collect in is made", &ran, 0);

    let source = vault.join("orphan.txt");
    fs::write(&source, "nothing names this either\n").expect("a file nothing references");
    let ran = rola.run(vault, &["storage", "write-file", &text(&source)]);
    checked.exits("the Vault's store is written", &ran, 0);

    // Written a moment ago, so the grace keeps it; the truth Layout names nothing, and what it
    // does not name is what the next collecting takes.
    let ran = rola.run(vault, &["pack", "--garbage-collect", "--force"]);
    checked.exits("a collecting in the Vault ends successfully", &ran, 0);
    checked.stdout_has(
        "the fresh entry is taken by nothing",
        &ran,
        "Removed 0 index entries",
    );

    stale_storage(&vault.join("storage"));

    let ran = rola.run(vault, &["pack", "--garbage-collect", "--force"]);
    checked.exits("the stale entry is collected from the Vault", &ran, 0);
    checked.stdout_has(
        "what the Vault's collecting took away is said",
        &ran,
        "1 store entries",
    );

    let ran = rola.run(vault, &["storage", "ls-storaged"]);
    checked.wants(
        "the Vault's store holds nothing after the collecting",
        ran.stdout.trim().is_empty(),
        &said(&ran),
    );
}

/// Collecting beside real tracked work: the chain survives, what nothing names goes.
fn collecting_beside_work(rola: &Rola, chain: &Path, checked: &mut Checked) {
    let ran = rola.run(chain, &["init"]);
    checked.exits("a Workspace to track in is made", &ran, 0);

    let ran = rola.run(chain, &["key", "generate", "--install", "collector"]);
    checked.exits("a key to act as is installed", &ran, 0);
    let ran = rola.run(chain, &["account", "collector"]);
    checked.exits("the work acts as the account", &ran, 0);

    let file = chain.join("work.txt");
    fs::write(&file, "first\n").expect("a file to record");
    let ran = rola.run(
        chain,
        &["track", "work.txt", "--message", "first", "--no-editor"],
    );
    checked.exits("the first version is recorded", &ran, 0);
    checked.stdout_has(
        "the run summarises what it recorded",
        &ran,
        "entries recorded",
    );

    fs::write(&file, "second\n").expect("the file is advanced");
    let ran = rola.run(
        chain,
        &["track", "work.txt", "--message", "second", "--no-editor"],
    );
    checked.exits("the second version is recorded", &ran, 0);

    // Both versions' content is on the chain the entry names, so a collecting takes none of it,
    // whatever packing lays it into and whatever the grace says about its age.
    let listed = |rola: &Rola, checked: &mut Checked, what: &str| {
        let ran = rola.run(chain, &["storage", "ls-storaged", "--json"]);
        checked.exits(what, &ran, 0);
        jsonl(&ran).len()
    };

    let dead = chain.join("dead.txt");
    fs::write(&dead, "nothing names this\n").expect("a file nothing references");
    let ran = rola.run(chain, &["storage", "write-file", &text(&dead)]);
    checked.exits(
        "an entry nothing references is stored beside the chain",
        &ran,
        0,
    );

    let before = listed(rola, checked, "the store is listed before the collecting");

    // The chain's content is stale here too, and is kept on the reference's own merit: the grace
    // only ever holds what nothing names.
    stale_storage(&chain.join(".rola/storage"));

    let ran = rola.run(chain, &["pack", "--garbage-collect", "--force"]);
    checked.exits("the collecting beside the chain is made", &ran, 0);
    checked.stdout_has(
        "what was taken away is the one entry nothing names",
        &ran,
        "1 store entries",
    );

    let after = listed(rola, checked, "the store is listed after the collecting");
    checked.wants(
        "the collecting took one entry and no more",
        after + 1 == before,
        &said(&ran),
    );

    // The entry still names the version it was at, and the chain behind it is still there to walk.
    let version = entry_field(rola, chain, "work.txt", "version");
    checked.wants(
        "the tracked entry still names its version",
        version.is_some(),
        "",
    );
}

/// Moves every file of the store rooted at `storage` back in time, so a collecting counts them
/// stale.
///
/// The grace is measured from the entry file's modification time, and a test that wants an entry
/// taken away sets the time back rather than waiting a day for it to be one.
fn stale_storage(storage: &Path) {
    for directory in ["obj", "manifest", "packed"] {
        stale_below(&storage.join(directory));
    }
}

/// Moves every file under `directory` back in time, through the directories it holds.
fn stale_below(directory: &Path) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();

        if path.is_dir() {
            stale_below(&path);
        } else if let Ok(file) = fs::File::options().write(true).open(&path) {
            let _ = file.set_modified(std::time::SystemTime::UNIX_EPOCH);
        }
    }
}

/// A move in a git-rola project, whose record is `rola.toml` and `rola.lock` rather than a Layout.
///
/// The project is a directory with a `.git` and a `rola.toml`; no git command is run, because what
/// the move reads is the two files rather than the repository they sit in.
fn git_rola_move(rola: &Rola, dir: &Path, checked: &mut Checked) {
    fs::create_dir_all(dir.join(".git")).expect("the git directory of a project");
    fs::create_dir_all(dir.join("Assets")).expect("a folder for the material");
    fs::create_dir_all(dir.join("Source")).expect("another folder");

    fs::write(
        dir.join("rola.toml"),
        "# where the work comes from\n[vaults]\norigin = \"rola://127.0.0.1/rainbow\"\n\n[[mapping]]\nfrom = \"00000000-0000-0000-0000-000000000001\"\nto = \"/Assets/hero.psd\"\npin = \"latest\"\n\n[[mapping]]\nfrom = \"00000000-0000-0000-0000-000000000002\"\nto = \"/Source/c.fbx\"\npin = \"latest\"\n",
    )
    .expect("the project file");
    fs::write(
        dir.join("rola.lock"),
        "? FORMAT 2\n? VAULT origin rola://127.0.0.1/rainbow\n/Assets/hero.psd blake3:0000000000000000000000000000000000000000000000000000000000000000 file\n/Source/c.fbx blake3:1111111111111111111111111111111111111111111111111111111111111111 file\n",
    )
    .expect("the lock");
    fs::write(dir.join("Assets/hero.psd"), "art\n").expect("the material");

    let ran = rola.run(
        dir,
        &["fs-ops", "mv", "Assets/hero.psd", "Assets/hero-moved.psd"],
    );
    checked.exits("a material is moved in a git-rola project", &ran, 0);
    checked.wants(
        "the material is at its new name and not the old one",
        dir.join("Assets/hero-moved.psd").is_file() && !dir.join("Assets/hero.psd").exists(),
        &said(&ran),
    );

    let toml = fs::read_to_string(dir.join("rola.toml")).expect("the project file");
    checked.wants(
        "the mapping names the new path",
        toml.contains("to = \"/Assets/hero-moved.psd\""),
        &toml,
    );
    checked.wants(
        "the mapping the move is not about is kept",
        toml.contains("to = \"/Source/c.fbx\""),
        &toml,
    );
    checked.wants(
        "the project file keeps its comment",
        toml.contains("# where the work comes from"),
        &toml,
    );

    let lock = fs::read_to_string(dir.join("rola.lock")).expect("the lock");
    checked.wants(
        "the lock names the new path",
        lock.contains("/Assets/hero-moved.psd"),
        &lock,
    );
    checked.wants(
        "the lock no longer names the old path",
        !lock.contains("/Assets/hero.psd "),
        &lock,
    );
    checked.wants(
        "the lock keeps the content and the kind",
        lock.contains("blake3:0000") && lock.contains(" file"),
        &lock,
    );

    // A file the record does not name moves without either file changing.
    fs::write(dir.join("notes.txt"), "notes\n").expect("a file the record does not name");
    let before = fs::read(dir.join("rola.toml")).expect("the project file");

    let ran = rola.run(dir, &["fs-ops", "mv", "notes.txt", "notes-moved.txt"]);
    checked.exits("a file the record does not name is moved", &ran, 0);
    checked.wants(
        "the project file is left as it was",
        fs::read(dir.join("rola.toml")).ok() == Some(before),
        &said(&ran),
    );

    // A destination the project already names is refused before anything moves.
    let ran = rola.run(
        dir,
        &["fs-ops", "mv", "Assets/hero-moved.psd", "Source/c.fbx"],
    );
    checked.exits("a destination the project names is refused", &ran, 111);
    checked.stderr_has(
        "the refusal says the project names it",
        &ran,
        "already names",
    );
    checked.wants(
        "the refused move moved nothing",
        dir.join("Assets/hero-moved.psd").is_file(),
        &said(&ran),
    );

    // A move out of the project cannot be named by its toml, so it is refused. The path is written
    // whole because a relative destination is read from the source's own directory, where a `..`
    // need not leave the project at all.
    let outside = dir
        .parent()
        .expect("a parent directory")
        .join("outside.psd");
    let ran = rola.run(
        dir,
        &["fs-ops", "mv", "Assets/hero-moved.psd", &text(&outside)],
    );
    checked.exits("a move out of the project is refused", &ran, 111);
    checked.stderr_has("the refusal says the path is outside", &ran, "outside");
}

/// Moves and removals around a tree: a file inside one is only the file, the tree is the material.
///
/// A tree is one entry of the lock rather than the paths in it, so a move or a removal of a file
/// inside it is the file's own and leaves `rola.toml` and `rola.lock` alone; the tree's own
/// directory is the material, so moving or removing it takes the mapping and the material with it.
fn git_rola_tree(rola: &Rola, dir: &Path, checked: &mut Checked) {
    fs::create_dir_all(dir.join(".git")).expect("the git directory of a project");
    fs::create_dir_all(dir.join("Tree")).expect("a tree's directory");
    fs::write(dir.join("Tree/a.txt"), "art\n").expect("a file inside the tree");

    fs::write(
        dir.join("rola.toml"),
        "# a tree, recorded as one entry\n[vaults]\norigin = \"rola://127.0.0.1/rainbow\"\n\n[[mapping]]\nfrom = \"00000000-0000-0000-0000-000000000003\"\nto = \"/Tree\"\npin = \"latest\"\n",
    )
    .expect("the project file");
    fs::write(
        dir.join("rola.lock"),
        "? FORMAT 2\n? VAULT origin rola://127.0.0.1/rainbow\n/Tree blake3:2222222222222222222222222222222222222222222222222222222222222222 tree\n",
    )
    .expect("the lock");

    let before_toml = fs::read(dir.join("rola.toml")).expect("the project file");
    let before_lock = fs::read(dir.join("rola.lock")).expect("the lock");

    // A file inside the tree is moved and nothing of the record says so.
    let ran = rola.run(
        dir,
        &[
            "fs-ops",
            "mv",
            &text(&dir.join("Tree/a.txt")),
            &text(&dir.join("Tree/b.txt")),
        ],
    );
    checked.exits("a file inside a tree is moved", &ran, 0);
    checked.wants(
        "the file inside the tree is at its new name",
        dir.join("Tree/b.txt").is_file() && !dir.join("Tree/a.txt").exists(),
        &said(&ran),
    );
    checked.wants(
        "moving a file inside a tree leaves the project file alone",
        fs::read(dir.join("rola.toml")).ok() == Some(before_toml.clone()),
        &said(&ran),
    );
    checked.wants(
        "moving a file inside a tree leaves the lock alone",
        fs::read(dir.join("rola.lock")).ok() == Some(before_lock.clone()),
        &said(&ran),
    );

    // The tree's directory is the material: moving it moves the whole directory and the record.
    let ran = rola.run(
        dir,
        &[
            "fs-ops",
            "mv",
            &text(&dir.join("Tree")),
            &text(&dir.join("Moved")),
        ],
    );
    checked.exits("a tree is moved with its directory", &ran, 0);
    checked.wants(
        "the whole directory is at its new name",
        dir.join("Moved/b.txt").is_file() && !dir.join("Tree").exists(),
        &said(&ran),
    );

    let toml = fs::read_to_string(dir.join("rola.toml")).expect("the project file");
    let lock = fs::read_to_string(dir.join("rola.lock")).expect("the lock");

    checked.wants(
        "the mapping names the tree's new path",
        toml.contains("to = \"/Moved\""),
        &toml,
    );
    checked.wants(
        "the lock keeps the content and the kind at the new path",
        lock.contains("/Moved blake3:2222") && lock.contains(" tree"),
        &lock,
    );
    checked.wants(
        "the lock no longer names the old path",
        !lock.contains("/Tree "),
        &lock,
    );

    // A file inside the tree is removed and nothing of the record says so.
    fs::write(dir.join("Moved/c.txt"), "art\n").expect("another file inside the tree");
    let before_toml = fs::read(dir.join("rola.toml")).expect("the project file");
    let before_lock = fs::read(dir.join("rola.lock")).expect("the lock");

    let ran = rola.run(dir, &["fs-ops", "rm", &text(&dir.join("Moved/c.txt"))]);
    checked.exits("a file inside a tree is removed", &ran, 0);
    checked.wants(
        "the file inside the tree is gone",
        !dir.join("Moved/c.txt").exists(),
        &said(&ran),
    );
    checked.wants(
        "removing a file inside a tree leaves the project file alone",
        fs::read(dir.join("rola.toml")).ok() == Some(before_toml.clone()),
        &said(&ran),
    );
    checked.wants(
        "removing a file inside a tree leaves the lock alone",
        fs::read(dir.join("rola.lock")).ok() == Some(before_lock.clone()),
        &said(&ran),
    );

    // The tree's own directory is removed with its mapping and its material.
    let ran = rola.run(dir, &["fs-ops", "rm", &text(&dir.join("Moved"))]);
    checked.exits("a tree is removed with its directory", &ran, 0);
    checked.wants(
        "the tree's directory is gone",
        !dir.join("Moved").exists(),
        &said(&ran),
    );

    let toml = fs::read_to_string(dir.join("rola.toml")).expect("the project file");
    let lock = fs::read_to_string(dir.join("rola.lock")).expect("the lock");

    checked.wants(
        "the mapping is taken out of the project file",
        !toml.contains("/Moved") && !toml.contains("[[mapping]]"),
        &toml,
    );
    checked.wants(
        "the material is taken out of the lock",
        !lock.contains("/Moved"),
        &lock,
    );
}

/// The accounts a run can act as, and the key pairs they are.
fn accounts(rola: &Rola, plain: &Path, ws: &Path, checked: &mut Checked) {
    let ran = rola.run(ws, &["account"]);
    checked.exits("the accounts are listed", &ran, 0);
    checked.stdout_has(
        "a place with no account says so",
        &ran,
        "There are no available accounts on this machine",
    );

    let ran = rola.run(ws, &["account", "--json"]);
    checked.wants(
        "the listing is an object of names and the current one",
        json(&ran)
            .is_some_and(|value| value.get("names").is_some() && value.get("current").is_some()),
        &said(&ran),
    );

    let ran = rola.run(ws, &["account", "nosuch"]);
    checked.exits("a name that is not an account is refused", &ran, 60);
    checked.stderr_has("the refusal names what was asked for", &ran, "nosuch");

    let ran = rola.run(plain, &["key", "generate", "alice"]);
    checked.exits("a key pair is made where the run is", &ran, 0);
    checked.wants(
        "both halves are written",
        plain.join("alice.pem").is_file() && plain.join("alice.pub").is_file(),
        &said(&ran),
    );

    let ran = rola.run(plain, &["key", "generate", "--install", "bob"]);
    checked.exits(
        "a key pair is installed in the user's key directory",
        &ran,
        0,
    );
    let user_keys = rorolala_utils_location::user_data_dir_in(&rola.data).join("keys");
    checked.wants(
        "the installed pair is under the user's data",
        user_keys.join("bob.pem").is_file() && user_keys.join("bob.pub").is_file(),
        &said(&ran),
    );

    let ran = rola.run(ws, &["key", "--pem"]);
    checked.exits("the accounts' keys are listed", &ran, 0);
    checked.stdout_has("the installed account key is listed", &ran, "bob.pem");

    let ran = rola.run(ws, &["account", "bob"]);
    checked.exits("the work is told which account to act as", &ran, 0);
    checked.stdout_has("the chosen account is named", &ran, "bob");

    let ran = rola.run(ws, &["account", "--json"]);
    checked.wants(
        "the listing says which account is current",
        json(&ran)
            .and_then(|value| {
                value
                    .get("current")
                    .and_then(|current| current.as_str())
                    .map(str::to_owned)
            })
            .as_deref()
            == Some("bob"),
        &said(&ran),
    );

    // A search asks the Vaults the Workspace has bound, and a Workspace that has bound none has
    // nowhere to ask.
    let ran = rola.run(ws, &["vcs-index", "print-rootver"]);
    let root = ran.stdout.trim().to_owned();

    let ran = rola.run(ws, &["vcs-index", "search-source", &root]);
    checked.exits("a search with no Vault bound is refused", &ran, 32);
    checked.stderr_has(
        "the refusal says there is no Vault to ask",
        &ran,
        "bound no Vault",
    );
}

/// Looking back from one thing in the tree, named the way a shell names it.
fn lookback(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let models = ws.join("models");
    fs::create_dir_all(&models).expect("a directory to work in");
    fs::write(models.join("hero.psd"), "hero\n").expect("a file to record");

    let ran = rola.run(
        ws,
        &[
            "track",
            "models/hero.psd",
            "--message",
            "hero",
            "--no-editor",
        ],
    );
    checked.exits("a file under a directory is recorded", &ran, 0);

    // A name is completed from where the run was made, so that is where it is read from: a run made
    // above the file and one made beside it name the same file, each the way its shell writes it.
    let ran = rola.run(ws, &["status", "models/hero.psd"]);
    checked.exits("a path from the run's own directory is found", &ran, 0);
    checked.stdout_has("the chain is drawn", &ran, "hero");

    let ran = rola.run(ws, &["status", "models/hero.psd", "--json"]);
    checked.exits("the chain is read as data", &ran, 0);
    let data: serde_json::Value = serde_json::from_str(&ran.stdout).expect("the lookback as JSON");
    let version_hash = data["version_hashes"]["0"]
        .as_str()
        .expect("the first version's hash");
    let variant_hash = data["first"]["hash"]
        .as_str()
        .expect("the first version's variant");
    let version_head = &version_hash[..7];
    let variant_head = &variant_hash[..7];

    let ran = rola.run(ws, &["status", "models/hero.psd"]);
    checked.exits("the version hash is read by default", &ran, 0);
    checked.stdout_has("the version hash is the one drawn", &ran, version_head);
    checked.wants(
        "the variant hash is not drawn by default",
        !ran.stdout.contains(variant_head),
        &ran.stdout,
    );

    let ran = rola.run(ws, &["status", "models/hero.psd", "--show-variant-hash"]);
    checked.exits("the variant hash is asked for", &ran, 0);
    checked.stdout_has("the variant hash is drawn", &ran, variant_head);
    checked.stdout_has("the version hash is drawn beside it", &ran, version_head);
    checked.wants(
        "the variant hash is left of the version hash",
        ran.stdout
            .find(variant_head)
            .zip(ran.stdout.find(version_head))
            .is_some_and(|(variant, version)| variant < version),
        &ran.stdout,
    );

    let ran = rola.run(
        ws,
        &["vcs-index", "lookback", version_hash, "--show-variant-hash"],
    );
    checked.exits("the lookback draws both hashes", &ran, 0);
    checked.stdout_has("the lookback draws the variant hash", &ran, variant_head);
    checked.stdout_has("the lookback draws the version hash", &ran, version_head);

    let ran = rola.run(&models, &["status", "hero.psd"]);
    checked.exits("a name read from where the run was made is found", &ran, 0);
    checked.stdout_has("the chain is drawn there too", &ran, "hero");

    // A path written from the Layout's root is what a run elsewhere in the tree would have meant,
    // so it still reads when a run beside the file names it that way.
    let ran = rola.run(&models, &["status", "models/hero.psd"]);
    checked.exits("a path written from the root still reads", &ran, 0);
}

/// What a status reading records for the next one, and what a single-path reading walks.
fn status_reading(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace to read statuses in is made", &ran, 0);
    let ran = rola.run(dir, &["key", "generate", "--install", "reader"]);
    checked.exits("a key pair is made to read statuses as", &ran, 0);
    let ran = rola.run(dir, &["account", "reader"]);
    checked.exits("the work acts as that account", &ran, 0);

    let ran = rola.run(dir, &["status", "-h"]);
    checked.wants(
        "the status help lists `--no-cache`",
        ran.stderr.contains("--no-cache"),
        &ran.stderr,
    );

    fs::write(dir.join("kept.txt"), "kept\n").expect("a file to record");
    let ran = rola.run(
        dir,
        &["track", "kept.txt", "--message", "kept", "--no-editor"],
    );
    checked.exits("a file is recorded for the cache checks", &ran, 0);

    // Recording wrote the cache, so it is taken away to see which status writes it back.
    let cache = dir.join(".rola/cache/layout-analyze/entries");
    fs::remove_file(&cache).expect("the cache the recording wrote");

    let ran = rola.run(dir, &["status", "--no-cache"]);
    checked.exits("a status told not to cache still answers", &ran, 0);
    checked.wants(
        "`status --no-cache` writes no cache",
        !cache.exists(),
        &said(&ran),
    );

    let ran = rola.run(dir, &["status"]);
    checked.exits("a status answers", &ran, 0);
    checked.wants(
        "`status` records the stamps and digests it verified",
        cache.exists(),
        &said(&ran),
    );

    // A single-path status reads the path it was asked about rather than the whole tree. A loss
    // makes a whole-tree reading read and hash every gain, so a large gain is what shows the
    // difference; hard links make one content many gains, so the cost is in hashing them.
    fs::write(dir.join("target.txt"), "before\n").expect("a file to look back from");
    let ran = rola.run(
        dir,
        &["track", "target.txt", "--message", "target", "--no-editor"],
    );
    checked.exits("the target is recorded", &ran, 0);
    fs::write(dir.join("lost.txt"), "lost\n").expect("a file to lose");
    let ran = rola.run(
        dir,
        &["track", "lost.txt", "--message", "lost", "--no-editor"],
    );
    checked.exits("the file to lose is recorded", &ran, 0);
    fs::remove_file(dir.join("lost.txt")).expect("the recorded file is lost");

    const BULK_BYTES: usize = 16 * 1024 * 1024;
    const BULK_NAMES: usize = 64;
    let first = dir.join("bulk-00.bin");
    fs::write(&first, vec![0xA5_u8; BULK_BYTES]).expect("a large file nothing tracks");
    for at in 1..BULK_NAMES {
        fs::hard_link(&first, dir.join(format!("bulk-{at:02}.bin")))
            .expect("a hard link to the large file");
    }

    // The target changes, so the single-path reading has to read it, and the cache entry the
    // recording wrote is what it starts from.
    fs::write(dir.join("target.txt"), "after and longer\n").expect("the target is edited");

    // Warm the program and the large file's pages, so what is compared is the work each reading
    // does rather than the first load of either.
    let _ = rola.run(dir, &["--version"]);
    let _ = fs::read(&first).expect("the large file read once");

    let start = Instant::now();
    let single = rola.run(dir, &["status", "target.txt"]);
    let mut single_elapsed = start.elapsed();
    checked.exits("a single-path status answers", &single, 0);
    checked.stdout_has("the single-path status draws the target", &single, "target");

    // The quicker of two single-path runs is the one compared, so one run that was preempted does
    // not make the reading look like it walked the tree.
    let start = Instant::now();
    let single_again = rola.run(dir, &["status", "target.txt"]);
    single_elapsed = single_elapsed.min(start.elapsed());
    checked.exits("a second single-path status answers", &single_again, 0);

    let start = Instant::now();
    let full = rola.run(dir, &["status", "--no-cache"]);
    let full_elapsed = start.elapsed();
    checked.exits("a whole-tree status answers", &full, 0);

    // The whole-tree reading reads and hashes every gain because a path is lost; the single-path
    // reading reads only its target, so it stays well under the whole-tree reading. The margin is
    // wide for a loaded machine, while a single-path reading that did whole-tree work lands at
    // about the whole-tree time and fails it.
    checked.wants(
        "a single-path status does not walk the rest of the tree",
        single_elapsed.as_micros() * 3 < full_elapsed.as_micros() * 2,
        &format!("single {single_elapsed:?}, whole tree {full_elapsed:?}"),
    );
}

/// Recording a place inside a tree: a plain file becomes a position the tree's staging area holds,
/// and the Layout records the tree rather than the place.
fn tree_entries(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to record tree places in", &ran, 0);

    let ran = rola.run(dir, &["key", "generate", "--install", "treekeeper"]);
    checked.exits("a key pair is made for the tree's work", &ran, 0);
    let ran = rola.run(dir, &["account", "treekeeper"]);
    checked.exits("the tree's work acts as that account", &ran, 0);

    // A tree recorded as one entry of the Layout.
    fs::create_dir_all(dir.join("tree")).expect("a tree to record");
    fs::write(dir.join("tree/a.psd"), b"one").expect("a file in the tree");
    let ran = rola.run(dir, &["tree", "init", "tree"]);
    checked.exits("the directory becomes a tree", &ran, 0);
    let ran = rola.run(dir, &["tree", "add", "tree"]);
    checked.exits("the tree's work is staged", &ran, 0);
    let ran = rola.run(
        dir,
        &["track", "tree", "--message", "the tree", "--no-editor"],
    );
    checked.exits("the tree is recorded", &ran, 0);

    // A plain file inside the tree is a place of it, not a path of the Layout.
    fs::write(dir.join("tree/plain.txt"), b"plain").expect("a file inside the tree");
    let ran = rola.run(
        dir,
        &[
            "track",
            "tree/plain.txt",
            "--message",
            "a place",
            "--no-editor",
        ],
    );
    checked.exits("a file inside a tree is recorded", &ran, 0);

    let updates = fs::read_to_string(dir.join("tree/.rola-tree/staging/entries"))
        .expect("the entry changes the tree staged");
    checked.wants(
        "the staged place names the uuid it came from",
        updates
            .lines()
            .any(|line| line.starts_with("U\tplain.txt\t-\t")),
        &updates,
    );

    let ran = rola.run(dir, &["tree", "status", "tree"]);
    checked.exits("the tree's reading is drawn", &ran, 0);
    checked.stdout_has("the staged place is a change", &ran, "plain.txt");

    // The default drawing names a position by the heads of its identifiers; the full values stay
    // in the structured answer, and the workspace drawing draws the position under its tree with
    // the same heads.
    let ran = rola.run(dir, &["tree", "status", "tree", "--json"]);
    checked.exits("the tree's reading is read as data", &ran, 0);
    let data: serde_json::Value =
        serde_json::from_str(&ran.stdout).expect("the tree reading as JSON");
    let position = &data["status"]["staged"][0];
    let uuid = position["uuid"].as_str().expect("the position's uuid");
    let version = position["version"]
        .as_str()
        .expect("the position's version")
        .strip_prefix("blake3:")
        .expect("the version's key prefix");
    let uuid_head = &uuid[..8];
    let version_head = &version[..7];

    let ran = rola.run(dir, &["tree", "status", "tree"]);
    checked.stdout_has(
        "the position is drawn with the head of its uuid",
        &ran,
        uuid_head,
    );
    checked.stdout_has(
        "the position is drawn with the head of its version",
        &ran,
        version_head,
    );
    checked.wants(
        "the drawing does not print the full uuid",
        !ran.stdout.contains(uuid),
        &ran.stdout,
    );
    checked.wants(
        "the drawing does not print the version's key prefix",
        !ran.stdout.contains("blake3:"),
        &ran.stdout,
    );

    let ran = rola.run(dir, &["status"]);
    checked.exits("the workspace reading is drawn", &ran, 0);
    checked.stdout_has(
        "the workspace drawing lists the position under its tree",
        &ran,
        "tree/plain.txt",
    );
    checked.stdout_has(
        "the workspace drawing says the position is an entry",
        &ran,
        "entry",
    );
    checked.stdout_has(
        "the workspace drawing names the position by the head of its uuid",
        &ran,
        uuid_head,
    );
    checked.stdout_has(
        "the workspace drawing names the position by the head of its version",
        &ran,
        version_head,
    );
    checked.wants(
        "the workspace drawing does not print the full uuid",
        !ran.stdout.contains(uuid),
        &ran.stdout,
    );

    let ran = rola.run(dir, &["tree", "diff-stat", "--staged", "tree"]);
    checked.exits("the staged comparison is drawn", &ran, 0);
    checked.stdout_has(
        "the comparison names the position by the head of its uuid",
        &ran,
        uuid_head,
    );
    checked.stdout_has(
        "the comparison names the position by the head of its version",
        &ran,
        version_head,
    );
    checked.wants(
        "the comparison does not print the full uuid",
        !ran.stdout.contains(uuid),
        &ran.stdout,
    );

    // A change to a position says what the position is: kind `entry`, with the `Uuid` it follows,
    // the version it pins, the target kind, and the move the staging area names.
    let ran = rola.run(dir, &["tree", "status", "tree", "--json"]);
    checked.exits("the tree's reading is drawn as data", &ran, 0);
    checked.wants(
        "the staged place is a change of an entry, with the record it pins",
        ran.stdout.contains("\"kind\":\"entry\"")
            && ran.stdout.contains("target_kind")
            && ran.stdout.contains("\"update\""),
        &said(&ran),
    );

    let ran = rola.run(dir, &["status", "--json"]);
    checked.exits("the Workspace is read as data", &ran, 0);
    checked.wants(
        "the Workspace lists the place as an entry change",
        ran.stdout.contains("\"kind\":\"entry\"") && ran.stdout.contains("tree/plain.txt"),
        &said(&ran),
    );

    // A name that is a position is answered: the chain it pins is drawn rather than a refusal.
    let ran = rola.run(dir, &["status", "tree/plain.txt"]);
    checked.exits("a position of a tree is answered", &ran, 0);

    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read after the place", &ran, 0);
    checked.wants(
        "the place adds no Layout entry",
        entry_of(&ran, "tree/plain.txt").is_none(),
        &said(&ran),
    );

    // The tree's own run records the place as the position it is.
    let ran = rola.run(
        dir,
        &["track", "tree", "--message", "the place", "--no-editor"],
    );
    checked.exits("the tree records the place", &ran, 0);
    let ran = rola.run(dir, &["tree", "ls-tree", "tree"]);
    checked.exits("the tree version is listed", &ran, 0);
    checked.stdout_has(
        "the place is a position the version records",
        &ran,
        "160000 entry",
    );
    checked.stdout_has("the place is named by the version", &ran, "plain.txt");

    // A second change to the same place moves the version it pins, not the `Uuid` it follows.
    fs::write(dir.join("tree/plain.txt"), b"changed").expect("the place's new content");
    let ran = rola.run(
        dir,
        &[
            "track",
            "tree/plain.txt",
            "--message",
            "a change",
            "--no-editor",
        ],
    );
    checked.exits("a changed place is recorded", &ran, 0);

    let updates = fs::read_to_string(dir.join("tree/.rola-tree/staging/entries"))
        .expect("the entry changes the tree staged again");
    checked.wants(
        "the place keeps its uuid and moves its version",
        updates
            .lines()
            .any(|line| line.starts_with("V\tplain.txt\t")),
        &updates,
    );

    // The tree's next run records the changed place, and the place can then move back on its own.
    let ran = rola.run(
        dir,
        &["track", "tree", "--message", "the change", "--no-editor"],
    );
    checked.exits("the tree records the changed place", &ran, 0);

    let ran = rola.run(dir, &["retrack", "tree/plain.txt", "~1"]);
    checked.exits("a place inside a tree moves back", &ran, 0);
    checked.wants(
        "the place's work is written back",
        fs::read_to_string(dir.join("tree/plain.txt")).is_ok_and(|text| text == "plain"),
        "the work does not hold the version the place moved to",
    );

    let updates = fs::read_to_string(dir.join("tree/.rola-tree/staging/entries"))
        .expect("the move stages a version change");
    checked.wants(
        "the move is staged as a version change",
        updates
            .lines()
            .any(|line| line.starts_with("V\tplain.txt\t")),
        &updates,
    );

    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read after the move", &ran, 0);
    checked.wants(
        "the move adds no Layout entry",
        entry_of(&ran, "tree/plain.txt").is_none(),
        &said(&ran),
    );

    // A fork gives the place a new uuid and leaves the work as it stands.
    let ran = rola.run(
        dir,
        &["retrack", "tree/plain.txt", "--fork", "--only-index"],
    );
    checked.exits("a place inside a tree is forked", &ran, 0);
    let updates = fs::read_to_string(dir.join("tree/.rola-tree/staging/entries"))
        .expect("the fork stages a uuid change");
    checked.wants(
        "the fork is staged as a uuid change",
        updates
            .lines()
            .any(|line| line.starts_with("U\tplain.txt\t")),
        &updates,
    );

    // A tree's own `.rolaignore` refuses a directly named position unless the run includes ignored
    // files, and a run that refuses leaves the staging area as it was.
    fs::create_dir_all(dir.join("ig")).expect("a tree with its own rules");
    fs::write(dir.join("ig/.rolaignore"), "*.tmp\n").expect("a rule of the tree");
    fs::write(dir.join("ig/b.tmp"), b"temp").expect("a file the rule hides");
    fs::write(dir.join("ig/a.txt"), b"keep").expect("a file the tree keeps");
    let ran = rola.run(dir, &["tree", "init", "ig"]);
    checked.exits("the tree with its own rules is made", &ran, 0);
    let ran = rola.run(dir, &["tree", "add", "ig"]);
    checked.exits("the tree with its own rules is staged", &ran, 0);
    let ran = rola.run(
        dir,
        &["track", "ig", "--message", "the rules", "--no-editor"],
    );
    checked.exits("the tree with its own rules is recorded", &ran, 0);

    let staging_before = staging_of(dir, "ig");
    let ran = rola.run(
        dir,
        &["track", "ig/b.tmp", "--message", "tmp", "--no-editor"],
    );
    checked.exits(
        "a tree position the tree's rules ignore is refused",
        &ran,
        201,
    );
    checked.stderr_has(
        "the refusal says the ignore rules govern the path",
        &ran,
        "governed by the ignore rules",
    );
    checked.wants(
        "the refused track leaves the tree staging alone",
        staging_of(dir, "ig") == staging_before,
        "the refused track changed the tree staging",
    );
    let ran = rola.run(
        dir,
        &[
            "track",
            "ig/b.tmp",
            "--message",
            "tmp",
            "--no-editor",
            "--include-ignored",
        ],
    );
    checked.exits(
        "a tree position the rules ignore is recorded when asked for",
        &ran,
        0,
    );
    let updates = staging_of(dir, "ig").1;
    checked.wants(
        "the included track stages the position",
        updates.lines().any(|line| line.starts_with("U\tb.tmp\t")),
        &updates,
    );

    // A partial reset leaves the other staged positions' entry updates written down.
    fs::create_dir_all(dir.join("partial")).expect("a tree to reset in part");
    fs::write(dir.join("partial/keep.txt"), b"keep").expect("a recorded file");
    let ran = rola.run(dir, &["tree", "init", "partial"]);
    checked.exits("the partial-reset tree is made", &ran, 0);
    let ran = rola.run(dir, &["tree", "add", "partial"]);
    checked.exits("the partial-reset tree is staged", &ran, 0);
    let ran = rola.run(
        dir,
        &["track", "partial", "--message", "base", "--no-editor"],
    );
    checked.exits("the partial-reset tree is recorded", &ran, 0);
    for name in ["f.txt", "g.txt"] {
        fs::write(dir.join("partial").join(name), name).expect("a file to stage");
        let ran = rola.run(
            dir,
            &[
                "track",
                &format!("partial/{name}"),
                "--message",
                name,
                "--no-editor",
            ],
        );
        checked.exits("the partial-reset position is staged", &ran, 0);
    }
    let ran = rola.run(dir, &["tree", "reset", "partial/f.txt"]);
    checked.exits("one staged position is reset", &ran, 0);
    let updates = fs::read_to_string(dir.join("partial/.rola-tree/staging/entries"))
        .expect("the other position's record stays written");
    checked.wants(
        "a partial reset keeps the other position's record",
        updates.contains("g.txt") && !updates.contains("f.txt"),
        &updates,
    );

    // A file name holding a backslash is refused instead of being split into a phantom path.
    if cfg!(unix) {
        fs::create_dir_all(dir.join("bs")).expect("a tree for a backslash name");
        fs::write(dir.join("bs").join("back\\slash.txt"), b"back")
            .expect("a file whose name holds a backslash");
        let ran = rola.run(dir, &["tree", "init", "bs"]);
        checked.exits("the backslash tree is made", &ran, 0);
        let ran = rola.run(dir, &["tree", "add", "bs"]);
        checked.wants(
            "a tree holding a backslash name is refused",
            !ran.success(),
            &said(&ran),
        );
        let staging = staging_of(dir, "bs");
        checked.wants(
            "the refused tree add stages no phantom path",
            !staging.1.contains("back/slash.txt")
                && !staging.0.windows(b"back/slash.txt".len())
                    .any(|window| window == b"back/slash.txt"),
            &format!("entries {:?}", staging.1),
        );

        let ran = rola.run(
            dir,
            &[
                "track",
                "bs/back\\slash.txt",
                "--message",
                "back",
                "--no-editor",
            ],
        );
        checked.wants(
            "tracking a backslash name inside a tree is refused",
            !ran.success(),
            &said(&ran),
        );
        checked.stderr_has(
            "the tree refusal names the backslash",
            &ran,
            "a file name may not contain a backslash",
        );
        checked.stderr_has(
            "the tree refusal explains the separator",
            &ran,
            "a backslash is a path separator in a tree path",
        );

        fs::write(dir.join("x\\y.txt"), b"flat").expect("a Layout file holding a backslash");
        let ran = rola.run(
            dir,
            &[
                "track",
                "x\\y.txt",
                "--message",
                "flat",
                "--no-editor",
            ],
        );
        checked.wants(
            "tracking a backslash name of the Layout is refused",
            !ran.success(),
            &said(&ran),
        );
        checked.stderr_has(
            "the Layout refusal names the backslash",
            &ran,
            "a file name may not contain a backslash",
        );
        checked.wants(
            "the refused Layout track records nothing",
            !ran.stdout.contains("entries recorded"),
            &ran.stdout,
        );
    }

    // A tree target path reads the pinned tree's structure and description, not the outer tree's.
    fs::create_dir_all(dir.join("sayinner")).expect("a tree to pin inside another");
    fs::write(dir.join("sayinner/leaf.txt"), b"leaf").expect("a file in the pinned tree");
    let ran = rola.run(dir, &["tree", "init", "sayinner"]);
    checked.exits("the described inner tree is made", &ran, 0);
    let ran = rola.run(
        dir,
        &[
            "track",
            "sayinner/leaf.txt",
            "--message",
            "leaf",
            "--no-editor",
        ],
    );
    checked.exits("the inner tree's position is staged", &ran, 0);
    let ran = rola.run(
        &dir.join("sayinner"),
        &["tree", "write-desc", "INNER DESC"],
    );
    checked.exits("the inner tree's description is written", &ran, 0);
    let ran = rola.run(
        dir,
        &["track", "sayinner", "--message", "inner", "--no-editor"],
    );
    checked.exits("the inner tree is recorded", &ran, 0);

    fs::create_dir_all(dir.join("sayouter")).expect("a tree to pin the inner tree in");
    let ran = rola.run(dir, &["tree", "init", "sayouter"]);
    checked.exits("the outer tree is made", &ran, 0);
    fs::rename(dir.join("sayinner"), dir.join("sayouter/inner"))
        .expect("the inner tree moves into the outer");
    let ran = rola.run(dir, &["align", "sayinner", "--move", "sayouter/inner"]);
    checked.exits("the inner tree lands as a tree target", &ran, 0);
    let ran = rola.run(
        &dir.join("sayouter"),
        &["tree", "write-desc", "OUTER DESC"],
    );
    checked.exits("the outer tree's description is written", &ran, 0);
    let ran = rola.run(
        dir,
        &["track", "sayouter", "--message", "outer", "--no-editor"],
    );
    checked.exits("the outer tree is recorded", &ran, 0);

    let ran = rola.run(dir, &["tree", "cat-desc", "sayouter"]);
    checked.exits("the outer tree's description is read", &ran, 0);
    checked.stdout_has("the outer tree's description is its own", &ran, "OUTER DESC");
    let ran = rola.run(dir, &["tree", "cat-desc", "sayouter/inner"]);
    checked.exits("a tree target path's description is read", &ran, 0);
    checked.wants(
        "the tree target path reads the pinned description",
        ran.stdout.trim() == "INNER DESC",
        &ran.stdout,
    );
    let ran = rola.run(dir, &["tree", "ls-tree", "sayouter/inner"]);
    checked.exits("a tree target path's structure is listed", &ran, 0);
    checked.stdout_has(
        "the tree target path reads the pinned structure",
        &ran,
        "leaf.txt",
    );
    let targeted = ran.stdout;

    let ran = rola.run(dir, &["tree", "ls-tree", "sayouter"]);
    checked.exits("the outer tree's version is listed", &ran, 0);
    let version = ran
        .stdout
        .lines()
        .find(|line| line.ends_with("\tinner"))
        .and_then(|line| line.split_once('@'))
        .and_then(|(_, rest)| rest.split_once('\t'))
        .map(|(version, _)| version.to_owned())
        .expect("the tree target's pinned version");
    let ran = rola.run(dir, &["tree", "ls-tree", &version]);
    checked.exits("the pinned version is listed by its hash", &ran, 0);
    checked.wants(
        "the tree target path and its pinned hash list the same structure",
        ran.stdout == targeted,
        &ran.stdout,
    );
    let ran = rola.run(dir, &["tree", "cat-desc", &version]);
    checked.exits("the pinned description is read by its hash", &ran, 0);
    checked.wants(
        "the tree target path and its pinned hash read the same description",
        ran.stdout.trim() == "INNER DESC",
        &ran.stdout,
    );

    // An entry no path names is left out of `rola entries` and listed with an empty path in
    // `rola layout entries`.
    fs::write(dir.join("loose.txt"), b"loose").expect("a file to unbind a path from");
    let ran = rola.run(
        dir,
        &["track", "loose.txt", "--message", "loose", "--no-editor"],
    );
    checked.exits("the file to unbind is recorded", &ran, 0);
    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    let (loose, _) = entry_of(&ran, "loose.txt").expect("the recorded file is named");
    let ran = rola.run(dir, &["layout", "path", "remove", "loose.txt"]);
    checked.exits("the path is unbound", &ran, 0);
    let ran = rola.run(dir, &["entries", "--json"]);
    checked.exits("the path listing is read after the unbind", &ran, 0);
    checked.wants(
        "rola entries leaves the unbound entry out",
        !jsonl(&ran)
            .iter()
            .any(|entry| entry.get("uuid").and_then(JsonValue::as_str) == Some(loose.as_str())),
        &ran.stdout,
    );
    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is listed after the unbind", &ran, 0);
    checked.wants(
        "layout entries keeps the unbound entry with an empty path",
        jsonl(&ran).iter().any(|entry| {
            entry.get("uuid").and_then(JsonValue::as_str) == Some(loose.as_str())
                && entry.get("path").and_then(JsonValue::as_str) == Some("")
        }),
        &ran.stdout,
    );

    // Later runs act as the account the machine had before this one.
    let ran = rola.run(dir, &["account", "bob"]);
    checked.exits("the work acts as the account it did before", &ran, 0);
}

/// Adjusting, cutting and folding the chain of a place inside a tree: the three history commands
/// move the place's record and leave the Layout naming the tree alone.
fn tree_history(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to adjust a place in", &ran, 0);

    let ran = rola.run(dir, &["account", "treekeeper"]);
    checked.exits("the place's history acts as that account", &ran, 0);

    fs::create_dir_all(dir.join("tree")).expect("a tree to record");
    fs::write(dir.join("tree/a.txt"), b"one").expect("a file in the tree");
    let ran = rola.run(dir, &["tree", "init", "tree"]);
    checked.exits("the directory becomes a tree", &ran, 0);
    let ran = rola.run(dir, &["tree", "add", "tree"]);
    checked.exits("the tree's work is staged", &ran, 0);
    let ran = rola.run(
        dir,
        &["track", "tree", "--message", "the tree", "--no-editor"],
    );
    checked.exits("the tree is recorded", &ran, 0);

    // Two versions of the place, each committed, so the chain has something to adjust.
    for (content, text) in [("one", "first"), ("two", "second")] {
        fs::write(dir.join("tree/a.txt"), content).expect("the place's content");
        let ran = rola.run(
            dir,
            &["track", "tree/a.txt", "--message", text, "--no-editor"],
        );
        checked.exits("a place is recorded", &ran, 0);
        let ran = rola.run(dir, &["track", "tree", "--message", text, "--no-editor"]);
        checked.exits("the tree records the place", &ran, 0);
    }

    // A tweak of the place's top version is staged on the place, not on the Layout.
    let ran = rola.run(dir, &["tweak", "tree/a.txt", "-d", "adjusted", "--now"]);
    checked.exits("a place's last version is adjusted", &ran, 0);
    let updates = fs::read_to_string(dir.join("tree/.rola-tree/staging/entries"))
        .expect("the tweak stages a version change");
    checked.wants(
        "the tweak is staged as a version change",
        updates.lines().any(|line| line.starts_with("V\ta.txt\t")),
        &updates,
    );
    checked.wants(
        "the tweak leaves the work as it stands",
        fs::read_to_string(dir.join("tree/a.txt")).is_ok_and(|text| text == "two"),
        &said(&ran),
    );

    // A cut keeps the versions it names and gives the place a fresh uuid by default.
    let ran = rola.run(dir, &["cut", "tree/a.txt", "~1"]);
    checked.exits("a place's history is cut", &ran, 0);
    let updates = fs::read_to_string(dir.join("tree/.rola-tree/staging/entries"))
        .expect("the cut stages a uuid change");
    checked.wants(
        "the cut is staged as a uuid change",
        updates.lines().any(|line| line.starts_with("U\ta.txt\t")),
        &updates,
    );

    // The tree records the cut, so the fold that follows moves the version it keeps.
    let ran = rola.run(
        dir,
        &["track", "tree", "--message", "the cut", "--no-editor"],
    );
    checked.exits("the tree records the cut", &ran, 0);

    // A fold keeps one version of what the run folds, still under the place's uuid.
    let ran = rola.run(dir, &["collapse", "tree/a.txt"]);
    checked.exits("a place's history is folded", &ran, 0);
    let updates = fs::read_to_string(dir.join("tree/.rola-tree/staging/entries"))
        .expect("the fold stages a version change");
    checked.wants(
        "the fold is staged as a version change",
        updates.lines().any(|line| line.starts_with("V\ta.txt\t")),
        &updates,
    );

    // The Layout names the tree and nothing under it, however the place's history moved.
    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read after the history moves", &ran, 0);
    checked.wants(
        "the history moves add no Layout entry",
        entry_of(&ran, "tree/a.txt").is_none(),
        &said(&ran),
    );

    // A tree entry's staging changes are journaled by the command that made them, so undo puts
    // the staging back and leaves the tree's Layout version alone when the run recorded none.
    fs::create_dir_all(dir.join("histtree")).expect("a tree to undo in");
    fs::write(dir.join("histtree/h.txt"), b"one").expect("a file in the tree");
    let ran = rola.run(dir, &["tree", "init", "histtree"]);
    checked.exits("the undo tree is made", &ran, 0);
    let ran = rola.run(
        dir,
        &[
            "track",
            "histtree/h.txt",
            "--message",
            "h one",
            "--no-editor",
        ],
    );
    checked.exits("the undo tree's entry is staged", &ran, 0);
    let ran = rola.run(
        dir,
        &[
            "track",
            "histtree",
            "--message",
            "tree one",
            "--no-editor",
        ],
    );
    checked.exits("the undo tree is recorded", &ran, 0);
    let version_one = entry_field(rola, dir, "histtree", "version")
        .expect("the tree's first version");

    fs::write(dir.join("histtree/h.txt"), b"two").expect("the entry's second save");
    let ran = rola.run(
        dir,
        &[
            "track",
            "histtree/h.txt",
            "--message",
            "h two",
            "--no-editor",
        ],
    );
    checked.exits("the entry's second version is staged", &ran, 0);
    let journal = newest_log(dir);
    checked.wants(
        "a tree entry track writes a staging journal",
        journal.contains("\"command\": \"track\"")
            && journal.contains("\"tree_staged\""),
        &journal,
    );
    let ran = rola.run(dir, &["undo"]);
    checked.exits("the staged entry version is undone", &ran, 0);
    let updates = fs::read_to_string(dir.join("histtree/.rola-tree/staging/entries"))
        .unwrap_or_default();
    checked.wants(
        "undo takes the staged entry version back",
        !updates.contains("h.txt"),
        &updates,
    );
    checked.wants(
        "undo of a staged entry leaves the tree's Layout version alone",
        entry_field(rola, dir, "histtree", "version").as_deref()
            == Some(version_one.as_str()),
        "the tree's Layout version moved",
    );

    // A tree commit clears the staging it records, so undo restores both the old tree version and
    // the staging the commit cleared.
    let ran = rola.run(
        dir,
        &[
            "track",
            "histtree/h.txt",
            "--message",
            "h two",
            "--no-editor",
        ],
    );
    checked.exits("the entry's second version is staged again", &ran, 0);
    let ran = rola.run(
        dir,
        &[
            "track",
            "histtree",
            "--message",
            "tree two",
            "--no-editor",
        ],
    );
    checked.exits("the second tree version is recorded", &ran, 0);
    let version_two = entry_field(rola, dir, "histtree", "version")
        .expect("the tree's second version");
    checked.wants(
        "the tree's Layout version moved to the commit",
        version_two != version_one,
        "the tree version did not move",
    );
    let ran = rola.run(dir, &["undo"]);
    checked.exits("the tree commit is undone", &ran, 0);
    checked.wants(
        "undo restores the tree's Layout version",
        entry_field(rola, dir, "histtree", "version").as_deref()
            == Some(version_one.as_str()),
        "the tree version stayed at the commit's",
    );
    let updates = fs::read_to_string(dir.join("histtree/.rola-tree/staging/entries"))
        .unwrap_or_default();
    checked.wants(
        "undo restores the staging the commit cleared",
        updates.contains("V\th.txt\t"),
        &updates,
    );

    // A cleanly committed tree has the staging its commands move.
    let ran = rola.run(
        dir,
        &[
            "track",
            "histtree",
            "--message",
            "tree two again",
            "--no-editor",
        ],
    );
    checked.exits("the tree is committed again", &ran, 0);
    let clean_version = entry_field(rola, dir, "histtree", "version")
        .expect("the clean tree version");

    let ran = rola.run(
        dir,
        &["tweak", "histtree/h.txt", "-d", "adjusted", "--now"],
    );
    checked.exits("a tree entry's version is adjusted", &ran, 0);
    let journal = newest_log(dir);
    checked.wants(
        "tweak journals the tree staging change",
        journal.contains("\"command\": \"tweak\"") && journal.contains("\"tree_staged\""),
        &journal,
    );
    let ran = rola.run(dir, &["undo"]);
    checked.exits("the tweak is undone", &ran, 0);
    let updates = fs::read_to_string(dir.join("histtree/.rola-tree/staging/entries"))
        .unwrap_or_default();
    checked.wants(
        "undo of a tweak takes the staged version back",
        !updates.contains("h.txt"),
        &updates,
    );
    checked.wants(
        "undo of a tweak leaves the tree version alone",
        entry_field(rola, dir, "histtree", "version").as_deref()
            == Some(clean_version.as_str()),
        "the tree's Layout version moved",
    );

    let ran = rola.run(dir, &["retrack", "histtree/h.txt", "~1"]);
    checked.exits("a tree entry's record moves back", &ran, 0);
    let journal = newest_log(dir);
    checked.wants(
        "retrack journals the tree staging change",
        journal.contains("\"command\": \"retrack\"")
            && journal.contains("\"tree_staged\""),
        &journal,
    );
    let ran = rola.run(dir, &["undo"]);
    checked.exits("the retrack is undone", &ran, 0);
    let updates = fs::read_to_string(dir.join("histtree/.rola-tree/staging/entries"))
        .unwrap_or_default();
    checked.wants(
        "undo of a retrack takes the staged version back",
        !updates.contains("h.txt"),
        &updates,
    );
    checked.wants(
        "undo of a retrack puts the work back",
        fs::read(dir.join("histtree/h.txt")).is_ok_and(|bytes| bytes == b"two"),
        "the work did not come back",
    );

    let ran = rola.run(dir, &["cut", "histtree/h.txt", "~1"]);
    checked.exits("a tree entry's chain is cut", &ran, 0);
    let journal = newest_log(dir);
    checked.wants(
        "cut journals the tree staging change",
        journal.contains("\"command\": \"cut\"") && journal.contains("\"tree_staged\""),
        &journal,
    );
    let ran = rola.run(dir, &["undo"]);
    checked.exits("the cut is undone", &ran, 0);
    let updates = fs::read_to_string(dir.join("histtree/.rola-tree/staging/entries"))
        .unwrap_or_default();
    checked.wants(
        "undo of a cut takes the staged entry back",
        !updates.contains("h.txt"),
        &updates,
    );

    let ran = rola.run(dir, &["collapse", "histtree/h.txt"]);
    checked.exits("a tree entry's history is folded", &ran, 0);
    let journal = newest_log(dir);
    checked.wants(
        "collapse journals the tree staging change",
        journal.contains("\"command\": \"collapse\"")
            && journal.contains("\"tree_staged\""),
        &journal,
    );
    let ran = rola.run(dir, &["undo"]);
    checked.exits("the fold is undone", &ran, 0);
    let updates = fs::read_to_string(dir.join("histtree/.rola-tree/staging/entries"))
        .unwrap_or_default();
    checked.wants(
        "undo of a fold takes the staged version back",
        !updates.contains("h.txt"),
        &updates,
    );

    let ran = rola.run(dir, &["account", "bob"]);
    checked.exits("the work acts as the account it did before", &ran, 0);
}

/// Moving and copying a path a tree holds: a place of the Layout joins a tree, a place of a tree
/// leaves it, and the `Uuid` the place follows goes with it.
///
/// A tree holds a place in its staging area rather than in the Layout, so the same move is written
/// twice over: the Layout stops naming the path, and the tree names it as a position. A copy is
/// another entry, which is a `Uuid` of its own unless the run asks to keep the one it copies.
fn tree_moves(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to move places in", &ran, 0);

    let ran = rola.run(dir, &["key", "generate", "--install", "mover"]);
    checked.exits("a key pair is made for the places", &ran, 0);
    let ran = rola.run(dir, &["account", "mover"]);
    checked.exits("the places act as that account", &ran, 0);

    // Two trees, each recorded, so what moves between them has a version to pin.
    for name in ["alpha", "beta"] {
        fs::create_dir_all(dir.join(name)).expect("a tree to move into");
        fs::write(dir.join(name).join("own.txt"), name).expect("a file in the tree");
        let ran = rola.run(dir, &["tree", "init", name]);
        checked.exits("the directory becomes a tree", &ran, 0);
        let ran = rola.run(dir, &["tree", "add", name]);
        checked.exits("the tree's work is staged", &ran, 0);
        let ran = rola.run(
            dir,
            &["track", name, "--message", "the tree", "--no-editor"],
        );
        checked.exits("the tree is recorded", &ran, 0);
    }

    fs::write(dir.join("plain.txt"), b"plain").expect("a file of the Layout");
    let ran = rola.run(
        dir,
        &["track", "plain.txt", "--message", "plain", "--no-editor"],
    );
    checked.exits("the file of the Layout is recorded", &ran, 0);

    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    let (plain, plain_version) = entry_of(&ran, "plain.txt").expect("the file is named");

    // The Layout's entry becomes a place of a tree: the Layout stops naming the path, and the tree
    // stages the `Uuid` it follows.
    let ran = rola.run(dir, &["fs-ops", "mv", "plain.txt", "alpha"]);
    checked.exits("a path of the Layout moves into a tree", &ran, 0);
    checked.wants(
        "the content is in the tree",
        dir.join("alpha/plain.txt").is_file(),
        &said(&ran),
    );

    let updates = fs::read_to_string(dir.join("alpha/.rola-tree/staging/entries"))
        .expect("the entry changes the tree staged");
    checked.wants(
        "the place the move made is staged with the uuid it came from",
        updates
            .lines()
            .any(|line| line.starts_with(&format!("U\tplain.txt\t-\t{plain}"))),
        &updates,
    );

    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read after the move into the tree", &ran, 0);
    checked.wants(
        "the move into a tree leaves no Layout entry",
        entry_of(&ran, "plain.txt").is_none(),
        &said(&ran),
    );

    // A place of one tree moves to another: the source stops holding it and the destination starts,
    // and the `Uuid` and version go with it.
    let ran = rola.run(dir, &["fs-ops", "mv", "alpha/plain.txt", "beta/"]);
    checked.exits("a place moves from one tree to another", &ran, 0);
    checked.wants(
        "the content is in the other tree",
        dir.join("beta/plain.txt").is_file(),
        &said(&ran),
    );

    let updates = fs::read_to_string(dir.join("beta/.rola-tree/staging/entries"))
        .expect("the entry changes the other tree staged");
    checked.wants(
        "the other tree stages the place under the uuid it had",
        updates
            .lines()
            .any(|line| line.starts_with(&format!("U\tplain.txt\t-\t{plain}"))),
        &updates,
    );

    // A tree with nothing left staged has no record of changes at all, which is what the place
    // leaving it leaves.
    let updates =
        fs::read_to_string(dir.join("alpha/.rola-tree/staging/entries")).unwrap_or_default();
    checked.wants(
        "the source tree no longer stages the place",
        !updates.contains("plain.txt"),
        &updates,
    );

    // A place moves inside the tree that holds it, which is the path it is staged at and no more.
    let ran = rola.run(dir, &["fs-ops", "mv", "beta/plain.txt", "beta/named.txt"]);
    checked.exits("a place moves inside its tree", &ran, 0);

    let updates = fs::read_to_string(dir.join("beta/.rola-tree/staging/entries"))
        .expect("the entry changes the tree staged again");
    checked.wants(
        "the move inside the tree keeps the uuid",
        updates
            .lines()
            .any(|line| line.starts_with(&format!("U\tnamed.txt\t-\t{plain}"))),
        &updates,
    );

    // The place becomes a path of the Layout again, with the `Uuid` and the version it pinned.
    let ran = rola.run(dir, &["fs-ops", "mv", "beta/named.txt", "back.txt"]);
    checked.exits("a place of a tree moves out to the Layout", &ran, 0);

    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read after the move out", &ran, 0);
    let back = entry_of(&ran, "back.txt");
    checked.wants(
        "the move out names the place in the Layout",
        back.as_ref().is_some_and(|(id, _)| id == &plain),
        &said(&ran),
    );
    checked.wants(
        "the move out keeps the version the place pinned",
        back.as_ref()
            .is_some_and(|(_, version)| version == &plain_version),
        &said(&ran),
    );

    // A copy into a tree is another entry: a `Uuid` of its own, and the source's version.
    let ran = rola.run(dir, &["fs-ops", "cp", "back.txt", "beta/"]);
    checked.exits("a path of the Layout is copied into a tree", &ran, 0);

    let updates = fs::read_to_string(dir.join("beta/.rola-tree/staging/entries"))
        .expect("the entry changes the copy staged");
    let copied = updates
        .lines()
        .find(|line| line.starts_with("U\tback.txt\t-\t"))
        .and_then(|line| line.trim_end().rsplit('\t').next())
        .map(str::to_owned);
    checked.wants(
        "the copy into a tree is a place of its own",
        copied.as_deref().is_some_and(|id| id != plain),
        &updates,
    );

    // The same copy asked to keep the `Uuid` keeps the one it copies.
    let ran = rola.run(
        dir,
        &["fs-ops", "cp", "back.txt", "beta/kept.txt", "--keep-uuid"],
    );
    checked.exits("a copy into a tree keeps the uuid it is asked to", &ran, 0);

    let updates = fs::read_to_string(dir.join("beta/.rola-tree/staging/entries"))
        .expect("the entry changes the kept copy staged");
    checked.wants(
        "the kept copy names the uuid it came from",
        updates
            .lines()
            .any(|line| line.starts_with(&format!("U\tkept.txt\t-\t{plain}"))),
        &updates,
    );

    // Keeping a `Uuid` the Layout already names would leave one entry at two paths.
    let ran = rola.run(
        dir,
        &["fs-ops", "cp", "beta/kept.txt", "second.txt", "--keep-uuid"],
    );
    checked.exits("a kept uuid the Layout names is refused", &ran, 111);
    checked.wants(
        "the refusal says the uuid is already named here",
        ran.stderr.contains("cannot keep the UUID"),
        &ran.stderr,
    );

    // A copy between two paths of the Layout forks a `Uuid` of its own, so there is none to keep.
    let ran = rola.run(
        dir,
        &["fs-ops", "cp", "back.txt", "copy.txt", "--keep-uuid"],
    );
    checked.exits("a kept uuid outside both trees is refused", &ran, 110);
    checked.wants(
        "the refusal says a tree has to be on one side",
        ran.stderr.contains("--keep-uuid"),
        &ran.stderr,
    );

    // A destination a move or copy involving a tree would overwrite is refused before any work
    // or record changes.
    fs::create_dir_all(dir.join("taken")).expect("a tree to refuse overwrites in");
    for (name, content) in [("e1.txt", "one"), ("e2.txt", "two"), ("p.txt", "plain")] {
        fs::write(dir.join("taken").join(name), content).expect("a file in the tree");
    }
    for args in [
        vec!["tree", "init", "taken"],
        vec!["tree", "add", "taken"],
        vec!["track", "taken", "--message", "base", "--no-editor"],
    ] {
        let ran = rola.run(dir, &args);
        checked.exits("the overwrite tree is prepared", &ran, 0);
    }
    for name in ["e1.txt", "e2.txt"] {
        let ran = rola.run(
            dir,
            &[
                "track",
                &format!("taken/{name}"),
                "--message",
                name,
                "--no-editor",
            ],
        );
        checked.exits("the tree file becomes an entry", &ran, 0);
    }
    let ran = rola.run(
        dir,
        &["track", "taken", "--message", "entries", "--no-editor"],
    );
    checked.exits("the tree's entries are recorded", &ran, 0);
    fs::write(dir.join("taken/u.txt"), b"untracked").expect("an untracked file in the tree");
    fs::create_dir_all(dir.join("taken/box")).expect("a directory in the tree");
    fs::write(dir.join("taken/box/l.txt"), b"boxed").expect("a file in the container");
    fs::write(dir.join("l.txt"), b"layout").expect("a Layout file");
    let ran = rola.run(
        dir,
        &["track", "l.txt", "--message", "layout", "--no-editor"],
    );
    checked.exits("the file of the Layout is recorded", &ran, 0);

    let layout_before = rola.run(dir, &["layout", "entries", "--json"]).stdout;
    let staging_before = staging_of(dir, "taken");
    let cases: Vec<(Vec<&str>, Vec<&str>)> = vec![
        (
            vec!["fs-ops", "mv", "taken/e1.txt", "taken/e2.txt"],
            vec!["taken/e1.txt", "taken/e2.txt"],
        ),
        (
            vec!["fs-ops", "cp", "taken/e1.txt", "taken/e2.txt"],
            vec!["taken/e1.txt", "taken/e2.txt"],
        ),
        (
            vec!["fs-ops", "mv", "taken/e1.txt", "taken/p.txt"],
            vec!["taken/e1.txt", "taken/p.txt"],
        ),
        (
            vec!["fs-ops", "cp", "taken/e1.txt", "taken/p.txt"],
            vec!["taken/e1.txt", "taken/p.txt"],
        ),
        (
            vec!["fs-ops", "mv", "taken/e1.txt", "taken/u.txt"],
            vec!["taken/e1.txt", "taken/u.txt"],
        ),
        (
            vec!["fs-ops", "cp", "taken/e1.txt", "taken/u.txt"],
            vec!["taken/e1.txt", "taken/u.txt"],
        ),
        (
            vec!["fs-ops", "mv", "l.txt", "taken/e2.txt"],
            vec!["l.txt", "taken/e2.txt"],
        ),
        (
            vec!["fs-ops", "cp", "l.txt", "taken/e2.txt"],
            vec!["l.txt", "taken/e2.txt"],
        ),
        (
            vec!["fs-ops", "mv", "taken/e1.txt", "l.txt"],
            vec!["taken/e1.txt", "l.txt"],
        ),
        (
            vec!["fs-ops", "cp", "taken/e1.txt", "l.txt"],
            vec!["taken/e1.txt", "l.txt"],
        ),
        (
            vec!["fs-ops", "mv", "l.txt", "taken/box"],
            vec!["l.txt", "taken/box/l.txt"],
        ),
    ];
    for (args, files) in cases {
        let before: Vec<Vec<u8>> = files
            .iter()
            .map(|path| fs::read(dir.join(path)).expect("a file before the refusal"))
            .collect();
        let ran = rola.run(dir, &args);
        refusal_keeps(
            rola,
            dir,
            checked,
            &format!("`{}` is refused", args.join(" ")),
            &ran,
            &files,
            &before,
            &layout_before,
            &staging_before,
        );
    }

    // The staging a tree move or copy changes is undone with the files it moved.
    let ran = rola.run(dir, &["fs-ops", "mv", "taken/e1.txt", "taken/moved.txt"]);
    checked.exits("a tree entry moves to a free path", &ran, 0);
    let ran = rola.run(dir, &["undo"]);
    checked.exits("the tree entry move is undone", &ran, 0);
    checked.wants(
        "undo puts the moved tree entry back",
        dir.join("taken/e1.txt").is_file() && !dir.join("taken/moved.txt").exists(),
        &said(&ran),
    );
    let updates = staging_of(dir, "taken").1;
    checked.wants(
        "undo restores the staging after a tree move",
        !updates.contains("e1.txt") && !updates.contains("moved.txt"),
        &updates,
    );

    let ran = rola.run(dir, &["fs-ops", "cp", "taken/e1.txt", "taken/copied.txt"]);
    checked.exits("a tree entry copies to a free path", &ran, 0);
    let ran = rola.run(dir, &["undo"]);
    checked.exits("the tree entry copy is undone", &ran, 0);
    checked.wants(
        "undo removes the copied tree entry's file",
        !dir.join("taken/copied.txt").exists() && dir.join("taken/e1.txt").is_file(),
        &said(&ran),
    );
    let updates = staging_of(dir, "taken").1;
    checked.wants(
        "undo restores the staging after a tree copy",
        !updates.contains("copied.txt"),
        &updates,
    );
}

/// Making a directory a tree folds what the Layout recorded under it into places of the tree.
fn tree_init_folds(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to fold paths in", &ran, 0);

    let ran = rola.run(dir, &["key", "generate", "--install", "folder"]);
    checked.exits("a key pair is made for the folded places", &ran, 0);
    let ran = rola.run(dir, &["account", "folder"]);
    checked.exits("the folded places act as that account", &ran, 0);

    // A tree inside the directory, recorded, so the collapse has a version to pin.
    fs::create_dir_all(dir.join("art/sub")).expect("a tree inside the directory");
    fs::write(dir.join("art/sub/own.psd"), b"own").expect("a file in the subtree");
    let ran = rola.run(dir, &["tree", "init", "art/sub"]);
    checked.exits("the tree inside the directory is made", &ran, 0);
    let ran = rola.run(dir, &["tree", "add", "art/sub"]);
    checked.exits("its work is staged", &ran, 0);
    let ran = rola.run(
        dir,
        &[
            "track",
            "art/sub",
            "--message",
            "the subtree",
            "--no-editor",
        ],
    );
    checked.exits("the tree inside the directory is recorded", &ran, 0);

    // A second one, recorded and then changed, so its staging area holds work of its own.
    fs::create_dir_all(dir.join("art/live")).expect("a tree with work staged");
    fs::write(dir.join("art/live/x.psd"), b"x").expect("a file in it");
    let ran = rola.run(dir, &["tree", "init", "art/live"]);
    checked.exits("the second tree is made", &ran, 0);
    let ran = rola.run(dir, &["tree", "add", "art/live"]);
    checked.exits("its work is staged", &ran, 0);
    let ran = rola.run(
        dir,
        &[
            "track",
            "art/live",
            "--message",
            "the live tree",
            "--no-editor",
        ],
    );
    checked.exits("the second tree is recorded", &ran, 0);
    fs::write(dir.join("art/live/y.psd"), b"y").expect("a file it has not recorded");
    let ran = rola.run(dir, &["tree", "add", "art/live"]);
    checked.exits("the work it has not recorded is staged", &ran, 0);

    // A file the directory holds as a path of the Layout, and one nothing recorded.
    fs::write(dir.join("art/a.psd"), b"one").expect("a file of the Layout");
    fs::write(dir.join("art/b.psd"), b"two").expect("a file nothing recorded");
    let ran = rola.run(
        dir,
        &["track", "art/a.psd", "--message", "a path", "--no-editor"],
    );
    checked.exits("the file under the directory is recorded", &ran, 0);

    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    let a = entry_of(&ran, "art/a.psd").expect("the file is named");
    let sub = entry_of(&ran, "art/sub").expect("the recorded tree is named");

    // The tree that still holds staged work stops the collapse: the mark is all that keeps it.
    let ran = rola.run(dir, &["tree", "init", "art", "--force"]);
    checked.exits(
        "a directory over a tree with staged work is refused",
        &ran,
        96,
    );
    checked.wants(
        "the refusal names the tree that holds it",
        ran.stderr.contains("still has work staged"),
        &ran.stderr,
    );
    checked.wants(
        "the refused run makes no tree",
        !dir.join("art/.rola-tree").is_dir(),
        "the directory became a tree over work its staging area holds",
    );

    let ran = rola.run(
        dir,
        &[
            "track",
            "art/live",
            "--message",
            "the staged work",
            "--no-editor",
        ],
    );
    checked.exits("the tree with staged work is committed", &ran, 0);

    // The collapse: what the Layout recorded under the directory becomes places of the tree.
    let ran = rola.run(dir, &["tree", "init", "art", "--force"]);
    checked.exits(
        "the directory becomes a tree, folding what it held",
        &ran,
        0,
    );
    checked.wants(
        "the trees it held stop being trees",
        !dir.join("art/sub/.rola-tree").exists() && !dir.join("art/live/.rola-tree").exists(),
        "a mark stayed behind",
    );

    let ran = rola.run(
        dir,
        &["track", "art", "--message", "the whole", "--no-editor"],
    );
    checked.exits(
        "the folded structure is recorded as the tree's version",
        &ran,
        0,
    );

    let ran = rola.run(dir, &["tree", "ls-tree", "art"]);
    checked.exits("the tree's version is listed", &ran, 0);
    checked.stdout_has(
        "the recorded file is a place the version holds",
        &ran,
        "160000 entry",
    );
    checked.stdout_has("the place keeps the path it had", &ran, "a.psd");
    checked.wants(
        "what nothing recorded stays out of the version",
        !ran.stdout.contains("b.psd"),
        &ran.stdout,
    );

    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read after the fold", &ran, 0);
    checked.wants(
        "the folded file is no path of the Layout",
        entry_of(&ran, "art/a.psd").is_none(),
        &said(&ran),
    );
    checked.wants(
        "the folded trees are no paths of the Layout",
        entry_of(&ran, "art/sub").is_none() && entry_of(&ran, "art/live").is_none(),
        &said(&ran),
    );
    let folded = entry_of(&ran, "art").expect("the tree is named by the Layout");
    checked.wants(
        "the tree is a path of the Layout of its own",
        folded.0 != a.0 && folded.0 != sub.0,
        &said(&ran),
    );
}

/// Refreshing the entries a tree records reads the Vault's Layout, which a Workspace that tracks no
/// Vault has none of.
fn tree_refresh_entries(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to refresh a tree in", &ran, 0);

    fs::create_dir_all(dir.join("art")).expect("a directory to make a tree of");
    let ran = rola.run(dir, &["tree", "init", "art"]);
    checked.exits("the directory becomes a tree", &ran, 0);

    // What a refresh reads the versions out of is the copy of the Vault's Layout, and a Workspace
    // that tracks no Vault has none to read.
    let ran = rola.run(dir, &["tree", "refresh-entries", "art"]);
    checked.exits(
        "a tree no Vault is tracked for cannot be refreshed",
        &ran,
        99,
    );
    checked.wants(
        "the refusal says there is nothing to refresh against",
        ran.stderr.contains("tracks no Vault"),
        &ran.stderr,
    );

    let ran = rola.run(dir, &["tree", "refresh-entries", "missing"]);
    checked.exits("a path no tree holds is refused", &ran, 95);

    // The command is listed where a person looks for it, and `sync` says what it does about the
    // same entries.
    let ran = rola.run(dir, &["tree", "-h"]);
    checked.wants(
        "the new command is listed",
        ran.stderr.contains("refresh-entries"),
        &ran.stderr,
    );

    let ran = rola.run(dir, &["sync", "-h"]);
    checked.wants(
        "a sync says it can leave the entries alone",
        ran.stderr.contains("--skip-tree-entries"),
        &ran.stderr,
    );
}

/// Aligning a tree's positions: plain files in a tree are refused, lost or moved positions are
/// settled one at a time, and the staging change is journaled so `undo` puts it back.
fn tree_align(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to align a tree in", &ran, 0);
    let ran = rola.run(dir, &["key", "generate", "--install", "aligner"]);
    checked.exits("a key pair is made for the alignment", &ran, 0);
    let ran = rola.run(dir, &["account", "aligner"]);
    checked.exits("the alignment acts as that account", &ran, 0);

    // A tree holding a plain file and a recorded position.
    fs::create_dir_all(dir.join("tree")).expect("a tree to align");
    fs::write(dir.join("tree/plain.txt"), b"plain").expect("a plain file in the tree");
    let ran = rola.run(dir, &["tree", "init", "tree"]);
    checked.exits("the directory becomes a tree", &ran, 0);
    let ran = rola.run(dir, &["tree", "add", "tree"]);
    checked.exits("the tree's work is staged", &ran, 0);
    let ran = rola.run(
        dir,
        &["track", "tree", "--message", "the tree", "--no-editor"],
    );
    checked.exits("the tree is recorded", &ran, 0);
    fs::write(dir.join("tree/pinned.txt"), b"pinned").expect("a file to make a position of");
    let ran = rola.run(
        dir,
        &[
            "track",
            "tree/pinned.txt",
            "--message",
            "a place",
            "--no-editor",
        ],
    );
    checked.exits("a position inside the tree is staged", &ran, 0);
    let ran = rola.run(
        dir,
        &["track", "tree", "--message", "the place", "--no-editor"],
    );
    checked.exits("the tree records the position", &ran, 0);

    // Help names what alignment settles and what it leaves to other commands.
    let ran = rola.run(dir, &["align", "-h"]);
    checked.wants(
        "the help sends plain files to tree add, track or fs-ops",
        ran.stderr.contains("plain file") && ran.stderr.contains("tree add"),
        &ran.stderr,
    );
    checked.wants(
        "the help names tree entries",
        ran.stderr.contains("tree entries"),
        &ran.stderr,
    );
    let ran = rola.run(dir, &["-h"]);
    checked.wants(
        "the command list names the scope alignment settles",
        ran.stderr.contains("Settle tree entries"),
        &ran.stderr,
    );

    // A plain file inside a tree is not a position, and alignment refuses it.
    fs::write(dir.join("tree/plain.txt"), b"changed").expect("a changed plain file");
    let ran = rola.run(dir, &["align", "tree/plain.txt", "--restore-modify"]);
    checked.exits("a plain file inside a tree is refused", &ran, 221);
    checked.stderr_has(
        "the refusal names the plain file inside a tree",
        &ran,
        "plain file inside a tree",
    );
    fs::write(dir.join("tree/plain.txt"), b"plain").expect("the plain file is put back");

    // Staging a tree whose positions are clean stages nothing and keeps the positions.
    let ran = rola.run(dir, &["tree", "add", "tree"]);
    checked.exits("a clean tree with positions stages nothing", &ran, 0);
    checked.wants(
        "staging a clean tree leaves no staged structure",
        !dir.join("tree/.rola-tree/staging/tree").exists(),
        "a staged structure was written for a clean tree",
    );
    let ran = rola.run(dir, &["tree", "status", "tree"]);
    checked.exits("the tree reads after a clean add", &ran, 0);
    checked.stdout_has("the tree with positions is clean", &ran, "is clean");

    // A lost position is put back alone: an untracked file beside it stays.
    fs::remove_file(dir.join("tree/pinned.txt")).expect("the position is lost");
    fs::write(dir.join("tree/extra.txt"), b"extra").expect("an untracked file beside it");
    let ran = rola.run(dir, &["align", "tree/pinned.txt", "--restore-delete"]);
    checked.exits("a lost position inside a tree is put back", &ran, 0);
    checked.stdout_has("the restore names the position", &ran, "tree/pinned.txt");
    checked.wants(
        "the position's content is back",
        fs::read(dir.join("tree/pinned.txt")).is_ok_and(|bytes| bytes == b"pinned"),
        &said(&ran),
    );
    checked.wants(
        "the rest of the tree is left as it was",
        fs::read(dir.join("tree/extra.txt")).is_ok_and(|bytes| bytes == b"extra"),
        &said(&ran),
    );

    // Confirming a position gone stages the removal; put back before commit it clears the staging
    // change, and undo puts the staging area back as well.
    fs::remove_file(dir.join("tree/pinned.txt")).expect("the position is lost again");
    let ran = rola.run(dir, &["align", "tree/pinned.txt", "--delete"]);
    checked.exits("a lost position is confirmed gone", &ran, 0);
    checked.stdout_has(
        "the confirmation names the position",
        &ran,
        "tree/pinned.txt",
    );
    checked.wants(
        "the staging change is journaled with its tree state",
        logged_with(dir, "align", "tree_staged"),
        "no tree_staged effect was recorded",
    );
    let ran = rola.run(dir, &["tree", "status", "tree", "--json"]);
    checked.exits("the tree reads after the confirmation", &ran, 0);
    checked.wants(
        "the position is staged as a deleted entry",
        ran.stdout.contains("pinned.txt")
            && ran.stdout.contains("deleted")
            && ran.stdout.contains("entry"),
        &said(&ran),
    );
    let ran = rola.run(dir, &["align", "tree/pinned.txt", "--restore-delete"]);
    checked.exits(
        "a staged removal is put back before it is recorded",
        &ran,
        0,
    );
    checked.wants(
        "the position's content is back before the removal is recorded",
        fs::read(dir.join("tree/pinned.txt")).is_ok_and(|bytes| bytes == b"pinned"),
        &said(&ran),
    );
    checked.wants(
        "putting a staged removal back clears the staged structure",
        !dir.join("tree/.rola-tree/staging/tree").exists(),
        "the staged removal is still there",
    );

    fs::remove_file(dir.join("tree/pinned.txt")).expect("the position is lost again");
    let ran = rola.run(dir, &["align", "tree/pinned.txt", "--delete"]);
    checked.exits("the removal is staged again for undo", &ran, 0);
    let ran = rola.run(dir, &["undo"]);
    checked.exits("the confirmation is undone", &ran, 0);
    checked.wants(
        "undo clears the staged structure the confirmation wrote",
        !dir.join("tree/.rola-tree/staging/tree").exists(),
        "the staged structure is still there",
    );
    let ran = rola.run(dir, &["align", "tree/pinned.txt", "--restore-delete"]);
    checked.exits("the position is put back after undo", &ran, 0);

    // A move the reading finds inside a tree is confirmed by --rename and taken back by --break.
    fs::rename(dir.join("tree/pinned.txt"), dir.join("tree/moved.txt")).expect("a moved position");
    let ran = rola.run(dir, &["align", "tree/pinned.txt", "--rename"]);
    checked.exits("a position moved inside a tree is confirmed", &ran, 0);
    checked.stdout_has(
        "the confirmation names both paths",
        &ran,
        "tree/pinned.txt -> tree/moved.txt",
    );
    checked.wants(
        "the confirmation stages the new path under the uuid it had",
        fs::read_to_string(dir.join("tree/.rola-tree/staging/entries"))
            .is_ok_and(|updates| updates.contains("U\tmoved.txt\t-")),
        "the staged entry changes do not name the move",
    );
    let ran = rola.run(dir, &["tree", "status", "tree", "--json"]);
    checked.exits("the tree reads after the move is confirmed", &ran, 0);
    checked.wants(
        "the staged change is a renamed entry",
        ran.stdout.contains("moved.txt") && ran.stdout.contains("renamed"),
        &said(&ran),
    );
    let ran = rola.run(dir, &["undo"]);
    checked.exits("the confirmed move is undone", &ran, 0);
    let ran = rola.run(dir, &["align", "tree/pinned.txt", "--break"]);
    checked.exits("a position moved inside a tree is taken back", &ran, 0);
    let ran = rola.run(dir, &["tree", "status", "tree", "--json"]);
    checked.exits("the tree reads after the move is taken back", &ran, 0);
    checked.wants(
        "the old position is staged deleted and the new one is not an entry",
        ran.stdout.contains("pinned.txt") && ran.stdout.contains("deleted"),
        &said(&ran),
    );
    let ran = rola.run(dir, &["undo"]);
    checked.exits("the broken move is undone", &ran, 0);
    fs::remove_file(dir.join("tree/moved.txt")).expect("the moved work is taken away");
    let ran = rola.run(dir, &["align", "tree/pinned.txt", "--restore-delete"]);
    checked.exits("the position is put back for the move out", &ran, 0);

    // A position moved out of a tree becomes a Layout entry, and undo puts both back.
    fs::rename(dir.join("tree/pinned.txt"), dir.join("outside.txt"))
        .expect("the position moves out");
    let ran = rola.run(dir, &["align", "tree/pinned.txt", "--move", "outside.txt"]);
    checked.exits("a position moves out of its tree", &ran, 0);
    checked.stdout_has(
        "the move out names both paths",
        &ran,
        "tree/pinned.txt -> outside.txt",
    );
    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read after the move out", &ran, 0);
    checked.wants(
        "the Layout names the position's new path",
        entry_of(&ran, "outside.txt").is_some(),
        &said(&ran),
    );
    let ran = rola.run(dir, &["undo"]);
    checked.exits("the move out is undone", &ran, 0);
    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read after the undo", &ran, 0);
    checked.wants(
        "undo takes the Layout entry away again",
        entry_of(&ran, "outside.txt").is_none(),
        &said(&ran),
    );
    fs::rename(dir.join("outside.txt"), dir.join("tree/pinned.txt")).expect("the position is back");

    // A tree target whose pinned tree holds positions stays clean, and staging stages nothing.
    fs::remove_file(dir.join("tree/extra.txt")).expect("the untracked file is taken away");
    fs::create_dir_all(dir.join("inner")).expect("a tree to pin inside another");
    fs::write(dir.join("inner/inner.txt"), b"inner").expect("a file in the pinned tree");
    let ran = rola.run(dir, &["tree", "init", "inner"]);
    checked.exits("the inner tree is made", &ran, 0);
    let ran = rola.run(dir, &["tree", "add", "inner"]);
    checked.exits("the inner tree's work is staged", &ran, 0);
    let ran = rola.run(
        dir,
        &[
            "track",
            "inner",
            "--message",
            "the inner tree",
            "--no-editor",
        ],
    );
    checked.exits("the inner tree is recorded", &ran, 0);
    fs::rename(dir.join("inner"), dir.join("tree/inner")).expect("the inner tree moves in");
    let ran = rola.run(dir, &["align", "inner", "--move", "tree/inner"]);
    checked.exits("the pinned tree lands as a tree target", &ran, 0);
    let ran = rola.run(
        dir,
        &[
            "track",
            "tree",
            "--message",
            "pin the inner tree",
            "--no-editor",
        ],
    );
    checked.exits("the tree target is recorded", &ran, 0);
    fs::write(dir.join("tree/inner/nested.txt"), b"nested").expect("a position in the pinned tree");
    let ran = rola.run(
        dir,
        &[
            "track",
            "tree/inner/nested.txt",
            "--message",
            "a nested position",
            "--no-editor",
        ],
    );
    checked.exits("a position inside the pinned tree is staged", &ran, 0);
    let ran = rola.run(
        dir,
        &[
            "track",
            "tree",
            "--message",
            "record the nested position",
            "--no-editor",
        ],
    );
    checked.exits("the nested position is recorded", &ran, 0);
    let ran = rola.run(dir, &["tree", "status", "tree"]);
    checked.exits(
        "the tree reads after the nested position is recorded",
        &ran,
        0,
    );
    checked.stdout_has("a tree target with positions reads clean", &ran, "is clean");
    let ran = rola.run(dir, &["tree", "add", "tree"]);
    checked.exits("staging a clean nested tree stages nothing", &ran, 0);
    checked.wants(
        "no staged structure is written for the clean nested tree",
        !dir.join("tree/.rola-tree/staging/tree").exists(),
        "a staged structure was written for a clean nested tree",
    );
    let ran = rola.run(dir, &["tree", "status", "tree"]);
    checked.exits("the nested tree reads after a clean add", &ran, 0);
    checked.stdout_has("the nested tree is clean after add", &ran, "is clean");

    // A position inside a pinned tree is put back on its own.
    fs::remove_file(dir.join("tree/inner/nested.txt")).expect("the nested position is lost");
    let ran = rola.run(dir, &["align", "tree/inner/nested.txt", "--restore-delete"]);
    checked.exits("a lost nested position is put back", &ran, 0);
    checked.wants(
        "the nested position's content is back",
        fs::read(dir.join("tree/inner/nested.txt")).is_ok_and(|bytes| bytes == b"nested"),
        &said(&ran),
    );
    let ran = rola.run(dir, &["tree", "status", "tree"]);
    checked.exits("the tree reads after the nested restore", &ran, 0);
    checked.stdout_has(
        "the tree is clean after the nested restore",
        &ran,
        "is clean",
    );

    // A position inside a pinned tree is refused by fs-ops mv and cp before any work moves.
    let ran = rola.run(
        dir,
        &[
            "fs-ops",
            "mv",
            "tree/inner/nested.txt",
            "tree/inner/moved.txt",
        ],
    );
    checked.exits("a nested position is not moved by fs-ops", &ran, 111);
    checked.wants(
        "the refused nested move leaves the work where it was",
        dir.join("tree/inner/nested.txt").exists() && !dir.join("tree/inner/moved.txt").exists(),
        "the nested work moved before the refusal",
    );
    let ran = rola.run(
        dir,
        &[
            "fs-ops",
            "cp",
            "tree/inner/nested.txt",
            "tree/inner/copy.txt",
        ],
    );
    checked.exits(
        "a nested position is not copied into a pinned tree",
        &ran,
        111,
    );
    checked.wants(
        "the refused nested copy leaves no work",
        !dir.join("tree/inner/copy.txt").exists(),
        "a copy was left behind",
    );
    let ran = rola.run(
        dir,
        &["fs-ops", "mv", "tree/inner/nested.txt", "tree/movedtop.txt"],
    );
    checked.exits("a nested position is not moved out by fs-ops", &ran, 111);
    checked.wants(
        "the refused move out leaves the nested position and adds nothing",
        dir.join("tree/inner/nested.txt").exists() && !dir.join("tree/movedtop.txt").exists(),
        "the nested position changed before the refusal",
    );
    let ran = rola.run(dir, &["tree", "status", "tree"]);
    checked.exits("the tree reads after the refused fs-ops moves", &ran, 0);
    checked.stdout_has("the refused moves leave the tree clean", &ran, "is clean");

    // Restoring a tree target's work is journaled, and a clean restore-modify is refused.
    fs::write(dir.join("tree/inner/nested.txt"), b"changed").expect("a changed nested file");
    let logs_before = fs::read_dir(dir.join(".rola/cache/log"))
        .map(|entries| entries.flatten().count())
        .unwrap_or(0);
    let ran = rola.run(dir, &["align", "tree/inner", "--restore-modify"]);
    checked.exits("a tree target's content is put back", &ran, 0);
    checked.wants(
        "the tree target's content is back",
        fs::read(dir.join("tree/inner/nested.txt")).is_ok_and(|bytes| bytes == b"nested"),
        &said(&ran),
    );
    let logs_after = fs::read_dir(dir.join(".rola/cache/log"))
        .map(|entries| entries.flatten().count())
        .unwrap_or(0);
    checked.wants(
        "restoring a tree target's work writes a journal",
        logs_after > logs_before,
        "no journal was written for the tree target restore",
    );
    let ran = rola.run(dir, &["align", "tree/inner", "--restore-modify"]);
    checked.exits("a clean tree target is not modified", &ran, 221);

    // A direct position's staged version is read from the Workspace store when track wrote it there.
    fs::write(dir.join("tree/staged.txt"), b"one").expect("a file for a staged version");
    let ran = rola.run(
        dir,
        &[
            "track",
            "tree/staged.txt",
            "--message",
            "one",
            "--no-editor",
        ],
    );
    checked.exits("the staged file is recorded first", &ran, 0);
    let ran = rola.run(dir, &["track", "tree", "--message", "one", "--no-editor"]);
    checked.exits("the first version is committed", &ran, 0);
    fs::write(dir.join("tree/staged.txt"), b"two").expect("the staged content");
    let ran = rola.run(
        dir,
        &[
            "track",
            "tree/staged.txt",
            "--message",
            "two",
            "--no-editor",
        ],
    );
    checked.exits("the second version is staged", &ran, 0);
    fs::write(dir.join("tree/staged.txt"), b"three").expect("the edited content");
    let ran = rola.run(dir, &["align", "tree/staged.txt", "--restore-staged"]);
    checked.exits(
        "a staged entry is restored from the Workspace store",
        &ran,
        0,
    );
    checked.wants(
        "the staged version's content is back",
        fs::read(dir.join("tree/staged.txt")).is_ok_and(|bytes| bytes == b"two"),
        &said(&ran),
    );
    let ran = rola.run(dir, &["track", "tree", "--message", "two", "--no-editor"]);
    checked.exits("the staged version is committed", &ran, 0);
    // A Layout entry moved into a tree becomes a position, and a position moves between trees.
    fs::write(dir.join("solo.txt"), b"solo").expect("a file of the Layout");
    let ran = rola.run(
        dir,
        &["track", "solo.txt", "--message", "solo", "--no-editor"],
    );
    checked.exits("the file of the Layout is recorded", &ran, 0);
    fs::rename(dir.join("solo.txt"), dir.join("tree/incoming.txt"))
        .expect("the file moves into the tree");
    let ran = rola.run(dir, &["align", "solo.txt", "--move", "tree/incoming.txt"]);
    checked.exits("a Layout entry moves into a tree", &ran, 0);
    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read after the move in", &ran, 0);
    checked.wants(
        "the Layout stops naming the moved path",
        entry_of(&ran, "solo.txt").is_none(),
        &said(&ran),
    );
    checked.wants(
        "the tree stages a position for the moved path",
        fs::read_to_string(dir.join("tree/.rola-tree/staging/entries"))
            .is_ok_and(|updates| updates.contains("U\tincoming.txt\t-")),
        "the tree stages no entry for the moved path",
    );

    fs::create_dir_all(dir.join("two")).expect("a second tree");
    fs::write(dir.join("two/a.txt"), b"two").expect("a file in the second tree");
    let ran = rola.run(dir, &["tree", "init", "two"]);
    checked.exits("the second directory becomes a tree", &ran, 0);
    let ran = rola.run(dir, &["tree", "add", "two"]);
    checked.exits("the second tree's work is staged", &ran, 0);
    let ran = rola.run(
        dir,
        &[
            "track",
            "two",
            "--message",
            "the second tree",
            "--no-editor",
        ],
    );
    checked.exits("the second tree is recorded", &ran, 0);
    fs::rename(dir.join("tree/incoming.txt"), dir.join("two/incoming.txt"))
        .expect("the position moves to the other tree");
    let ran = rola.run(
        dir,
        &["align", "tree/incoming.txt", "--move", "two/incoming.txt"],
    );
    checked.exits("a position moves between trees", &ran, 0);
    checked.wants(
        "the target tree stages the position",
        fs::read_to_string(dir.join("two/.rola-tree/staging/entries"))
            .is_ok_and(|updates| updates.contains("U\tincoming.txt\t-")),
        "the target tree stages no entry",
    );
    checked.wants(
        "the source tree no longer stages the position",
        fs::read_to_string(dir.join("tree/.rola-tree/staging/entries"))
            .map_or(true, |updates| !updates.contains("incoming.txt")),
        "the source tree still stages the moved path",
    );

    // Moving a position out where the Layout already names its uuid is refused, and nothing moves.
    let ran = rola.run(
        dir,
        &[
            "fs-ops",
            "cp",
            "two/incoming.txt",
            "kept.txt",
            "--keep-uuid",
        ],
    );
    checked.exits("a copy keeps the uuid it is asked to", &ran, 0);
    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read after the copy", &ran, 0);
    checked.wants(
        "the Layout names the copied uuid",
        entry_of(&ran, "kept.txt").is_some(),
        &said(&ran),
    );
    fs::rename(dir.join("two/incoming.txt"), dir.join("outside2.txt"))
        .expect("the position moves out");
    let ran = rola.run(
        dir,
        &["align", "two/incoming.txt", "--move", "outside2.txt"],
    );
    checked.exits(
        "a move onto a uuid the Layout already names is refused",
        &ran,
        221,
    );
    checked.stderr_has(
        "the refusal names the Layout path that holds the uuid",
        &ran,
        "kept.txt",
    );
    checked.wants(
        "the refused move leaves the tree staging as it was",
        fs::read_to_string(dir.join("two/.rola-tree/staging/entries"))
            .is_ok_and(|updates| updates.contains("incoming.txt")),
        "the source tree lost the position",
    );

    // An entry the ignore rules govern is refused unless the run asks for it.
    fs::write(dir.join("two/.rolaignore"), "ignored.txt\n").expect("a rule over a position");
    fs::write(dir.join("two/ignored.txt"), b"ignored").expect("a file the rule hides");
    let ran = rola.run(
        dir,
        &[
            "track",
            "two/ignored.txt",
            "--message",
            "an ignored position",
            "--no-editor",
            "--include-ignored",
        ],
    );
    checked.exits("an ignored position is recorded when asked for", &ran, 0);
    let ran = rola.run(
        dir,
        &["track", "two", "--message", "record it", "--no-editor"],
    );
    checked.exits("the tree with an ignored position is recorded", &ran, 0);
    fs::remove_file(dir.join("two/ignored.txt")).expect("the ignored position is lost");
    let ran = rola.run(dir, &["align", "two/ignored.txt", "--delete"]);
    checked.exits("an ignored position is refused without the flag", &ran, 221);
    checked.stderr_has(
        "the refusal says the ignore rules govern the path",
        &ran,
        "governed by the ignore rules",
    );
    let ran = rola.run(
        dir,
        &["align", "two/ignored.txt", "--delete", "--include-ignored"],
    );
    checked.exits("an ignored position is settled when asked for", &ran, 0);

    // Taking a tree target needs --recursive, and then takes the directory with it.
    let ran = rola.run(dir, &["tree", "rm", "tree/inner"]);
    checked.exits(
        "a tree target's directory is not taken without --recursive",
        &ran,
        94,
    );
    checked.wants(
        "the refused removal leaves the directory",
        dir.join("tree/inner").exists(),
        "the directory went without --recursive",
    );
    let ran = rola.run(dir, &["tree", "rm", "tree/inner", "--recursive"]);
    checked.exits("a tree target is removed with --recursive", &ran, 0);
    checked.wants(
        "the recursive removal takes the directory and its work",
        !dir.join("tree/inner").exists(),
        "the tree target's directory was left behind",
    );
}
/// A variant waiting to be joined into a file, and the merge that records it.
fn merging(rola: &Rola, ws: &Path, files: &Path, checked: &mut Checked) {
    let work = ws.join("merge");
    fs::create_dir_all(&work).expect("a directory to work in");
    fs::write(work.join("file.txt"), "base\n").expect("a file to merge into");

    let ran = rola.run(
        ws,
        &[
            "track",
            "merge/file.txt",
            "--message",
            "base",
            "--no-editor",
        ],
    );
    checked.exits("a file to merge into is recorded", &ran, 0);

    // A variant made by hand, as one handed over from elsewhere would be, so that nothing of the
    // Vault has to be reached to bring it in.
    let incoming = files.join("incoming.bin");
    fs::write(&incoming, "from elsewhere\n").expect("the incoming content");

    let ran = rola.run(ws, &["storage", "write-file", &text(&incoming)]);
    checked.exits("the incoming content is stored", &ran, 0);
    let storage = ran.stdout.trim().to_owned();

    let creator = rola.run(ws, &["vcs-index", "write-creator", "bob"]);
    let creator = creator.stdout.trim().to_owned();
    let message = rola.run(ws, &["vcs-index", "write-msg", "from bob"]);
    let message = message.stdout.trim().to_owned();
    let root = rola.run(ws, &["vcs-index", "print-rootver"]);
    let root = root.stdout.trim().to_owned();

    let ran = rola.run(
        ws,
        &[
            "vcs-index",
            "write-variant",
            &root,
            &storage,
            &creator,
            &message,
        ],
    );
    checked.exits("a variant is written", &ran, 0);
    let variant = ran.stdout.trim().to_owned();

    let ran = rola.run(ws, &["vcs-index", "write-version", &variant]);
    checked.exits("a version is written for the variant", &ran, 0);
    let version = ran.stdout.trim().to_owned();

    // A variant based on a version the file's chain does not hold is refused; `--force` is how a
    // run says it knows and means to join it anyway.
    let stranger = "11".repeat(32);
    let ran = rola.run(
        ws,
        &[
            "vcs-index",
            "write-variant",
            &stranger,
            &storage,
            &creator,
            &message,
        ],
    );
    checked.exits("a variant on another history is written", &ran, 0);
    let off_chain = ran.stdout.trim().to_owned();

    let ran = rola.run(ws, &["bring", &off_chain, "--join", "merge/file.txt"]);
    checked.exits("a variant off the file's chain is refused", &ran, 240);
    checked.stderr_has("the refusal names the way past it", &ran, "--force");

    let ran = rola.run(ws, &["bring", &version, "--join", "merge/file.txt"]);
    checked.exits("a version is brought in as its variant", &ran, 0);

    let variant_file = fs::read_dir(&work)
        .expect("the files beside the target")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .find(|name| name != "file.txt")
        .expect("a variant file beside the target");

    let ran = rola.run(ws, &["status"]);
    checked.exits("a merge in progress still answers", &ran, 0);
    checked.stdout_has("the merge is named", &ran, "merge/file.txt");

    let ran = rola.run(ws, &["status", "--json"]);
    checked.wants(
        "the merge is in the data",
        jsonl(&ran)
            .iter()
            .any(|item| item.get("kind").and_then(serde_json::Value::as_str) == Some("merging")),
        &said(&ran),
    );

    // The variant file is not a file of the work: a run that names one records nothing.
    let ran = rola.run(
        ws,
        &["track", &format!("merge/{variant_file}"), "--no-editor"],
    );
    checked.exits("a variant file records nothing", &ran, 0);

    // A variant file moved by hand is written down where it now lies, and the merge goes on.
    let moved = "moved.bin";
    let ran = rola.run(
        ws,
        &[
            "fs-ops",
            "mv",
            &format!("merge/{variant_file}"),
            &format!("merge/{moved}"),
        ],
    );
    checked.exits("a variant file is moved by hand", &ran, 0);
    checked.wants(
        "the move is recorded in the journal",
        logged(ws, "fs-ops mv"),
        &said(&ran),
    );

    let ran = rola.run(ws, &["status", "--json"]);
    checked.wants(
        "the merge follows the moved variant file",
        jsonl(&ran).iter().any(|item| {
            item.get("kind").and_then(serde_json::Value::as_str) == Some("merging")
                && item.get("path").and_then(serde_json::Value::as_str) == Some("merge/moved.bin")
        }),
        &said(&ran),
    );

    // A move no command of ours made (a shell `mv`, an editor saving elsewhere) is found again by
    // what the file holds, and `rola align --rename` writes down where it went.
    let renamed = "renamed.bin";
    fs::rename(work.join(moved), work.join(renamed)).expect("a move by hand");

    let ran = rola.run(ws, &["status", "--json"]);
    checked.wants(
        "a move no command made is found by content",
        jsonl(&ran).iter().any(|item| {
            item.get("kind").and_then(serde_json::Value::as_str) == Some("merging")
                && item.get("moved").and_then(serde_json::Value::as_str)
                    == Some("merge/renamed.bin")
        }),
        &said(&ran),
    );

    let ran = rola.run(ws, &["align", &format!("merge/{moved}"), "--rename"]);
    checked.exits("the move is confirmed", &ran, 0);

    let ran = rola.run(ws, &["status"]);
    checked.stdout_has(
        "the merge names where the file went",
        &ran,
        "merge/renamed.bin",
    );

    // Recording the file the variant waits for joins it and ends the wait.
    fs::write(work.join("file.txt"), "base and theirs\n").expect("the merged work");
    let ran = rola.run(
        ws,
        &[
            "track",
            "merge/file.txt",
            "--message",
            "merged",
            "--no-editor",
        ],
    );
    checked.exits("the merge is recorded", &ran, 0);
    checked.wants(
        "the variant file is gone",
        !work.join(renamed).exists(),
        &said(&ran),
    );
    checked.wants(
        "the merge is over",
        !ws.join(".rola/MERGING").exists(),
        &said(&ran),
    );
}

/// Joining a variant that shares a version with the file's chain, though its own base is not on it.
///
/// Two chains that forked from one version are one history; a variant built on the other fork is
/// joined without `--force`, since the version the two share is a base the merge belongs on.
fn shared_history(rola: &Rola, dir: &Path, files: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to join in", &ran, 0);

    let ran = rola.run(dir, &["account", "bob"]);
    checked.exits("the work acts as an account that is installed", &ran, 0);

    fs::create_dir_all(dir.join("branch")).expect("a directory to work in");
    fs::write(dir.join("branch/file.txt"), "base\n").expect("a file to merge into");

    let ran = rola.run(
        dir,
        &[
            "track",
            "branch/file.txt",
            "--message",
            "base",
            "--no-editor",
        ],
    );
    checked.exits("a file to merge into is recorded", &ran, 0);

    let shared = entry_field(rola, dir, "branch/file.txt", "version")
        .expect("the version the file records first");

    fs::write(dir.join("branch/file.txt"), "next\n").expect("the file is advanced");
    let ran = rola.run(
        dir,
        &[
            "track",
            "branch/file.txt",
            "--message",
            "next",
            "--no-editor",
        ],
    );
    checked.exits("the file is advanced past the shared version", &ran, 0);

    let incoming = files.join("joined.bin");
    fs::write(&incoming, "from the other fork\n").expect("the incoming content");

    let ran = rola.run(dir, &["storage", "write-file", &text(&incoming)]);
    checked.exits("the incoming content is stored", &ran, 0);
    let storage = ran.stdout.trim().to_owned();

    let creator = rola.run(dir, &["vcs-index", "write-creator", "bob"]);
    let creator = creator.stdout.trim().to_owned();
    let message = rola.run(dir, &["vcs-index", "write-msg", "from bob"]);
    let message = message.stdout.trim().to_owned();

    let ran = rola.run(
        dir,
        &[
            "vcs-index",
            "write-variant",
            &shared,
            &storage,
            &creator,
            &message,
        ],
    );
    checked.exits("the other fork's first variant is written", &ran, 0);
    let first = ran.stdout.trim().to_owned();

    let ran = rola.run(dir, &["vcs-index", "write-version", &first]);
    checked.exits("the other fork's first version is written", &ran, 0);
    let first_version = ran.stdout.trim().to_owned();

    let ran = rola.run(
        dir,
        &[
            "vcs-index",
            "write-variant",
            &first_version,
            &storage,
            &creator,
            &message,
        ],
    );
    checked.exits("the other fork's second variant is written", &ran, 0);
    let second = ran.stdout.trim().to_owned();

    // The variant's own base is the other fork's first version, which is not on the file's chain.
    // The two chains meet at the shared version, so the join is not forced.
    let ran = rola.run(dir, &["bring", &second, "--join", "branch/file.txt"]);
    checked.exits(
        "a variant sharing a version with the file's chain is joined without forcing",
        &ran,
        0,
    );

    let ran = rola.run(dir, &["status", "--json"]);
    checked.wants(
        "the shared-history merge is in the data",
        jsonl(&ran)
            .iter()
            .any(|item| item.get("kind").and_then(serde_json::Value::as_str) == Some("merging")),
        &said(&ran),
    );
}

/// The ignore rules a Workspace manages: what the readings leave out, and what a run may not select.
fn ignore_rules(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to ignore in", &ran, 0);

    // The rules are managed rather than scattered through the tree: one directory in the Workspace's
    // data, a file per rule set, and what is written inside one is gitignore's own syntax.
    let rules = dir.join(".rola/info/ignore");
    fs::create_dir_all(&rules).expect("the rules directory");
    fs::write(rules.join("maya"), "*.mb\n").expect("a rule file");

    fs::write(dir.join("scratch.mb"), "scratch\n").expect("a file the rules govern");
    fs::write(dir.join("loose.txt"), "loose\n").expect("a file no rule governs");

    // The rules a Workspace is made with cover the platforms' own files, so one of them is never
    // shown as work to confirm, even with a rule set of the run's own written beside it.
    let made_with = rules.join("default");
    checked.wants(
        "the Workspace was made with the default rules",
        fs::read_to_string(&made_with)
            .is_ok_and(|written| written.contains("nul") && written.contains(".DS_Store")),
        &said(&ran),
    );

    fs::write(dir.join(".DS_Store"), "finder\n").expect("a file the default rules govern");

    // What the rules govern is not a gain of the tree, so the two readings leave it out.
    let ran = rola.run(dir, &["status"]);
    checked.exits("a status is read with the rules", &ran, 0);
    checked.stdout_has(
        "a path no rule governs is shown as gained",
        &ran,
        "loose.txt",
    );
    checked.wants(
        "a path the rules govern is not shown",
        !ran.stdout.contains("scratch.mb"),
        &said(&ran),
    );
    checked.wants(
        "a file the default rules govern is not shown either",
        !ran.stdout.contains(".DS_Store"),
        &said(&ran),
    );

    let ran = rola.run(dir, &["status", "--include-ignored"]);
    checked.exits("a status that includes the ignored is read", &ran, 0);
    checked.stdout_has(
        "--include-ignored shows what the rules govern",
        &ran,
        "scratch.mb",
    );

    let ran = rola.run(dir, &["layout", "tree-diff"]);
    checked.exits("a tree-diff is read with the rules", &ran, 0);
    checked.stdout_has("a path no rule governs is untagged", &ran, "+ loose.txt");
    checked.wants(
        "a path the rules govern is not untagged",
        !ran.stdout.contains("scratch.mb"),
        &said(&ran),
    );

    let ran = rola.run(dir, &["layout", "tree-diff", "--include-ignored"]);
    checked.exits("a tree-diff that includes the ignored is read", &ran, 0);
    checked.stdout_has("--include-ignored shows it untagged", &ran, "+ scratch.mb");

    // An editor is opened only for a person at a terminal. The suite drives the program with no
    // input and pipes for output, as an agent does, so a recording that would have to ask for a
    // message is refused rather than left waiting for keys nobody will press.
    let ran = rola.run(dir, &["track", "loose.txt"]);
    checked.exits(
        "a recording that would open an editor away from a terminal is refused",
        &ran,
        210,
    );
    checked.stderr_has(
        "the refusal names the argument that says the message",
        &ran,
        "--message",
    );

    // A file the rules govern cannot be selected by a recording...
    let ran = rola.run(
        dir,
        &["track", "scratch.mb", "--message", "no", "--no-editor"],
    );
    checked.exits("recording a file the rules govern is refused", &ran, 201);
    checked.stderr_has(
        "the refusal names the way past it",
        &ran,
        "--include-ignored",
    );

    // ...unless the run says it means it.
    let ran = rola.run(
        dir,
        &[
            "track",
            "scratch.mb",
            "--include-ignored",
            "--message",
            "kept",
            "--no-editor",
        ],
    );
    checked.exits("--include-ignored records it", &ran, 0);

    // What the Layout names is no longer the rules' business: a matching rule does not hide it, and
    // an edit is an ordinary content change.
    fs::write(dir.join("scratch.mb"), "edited\n").expect("an edit to a recorded file");

    let ran = rola.run(dir, &["status"]);
    checked.exits("a status of a recorded file is read", &ran, 0);
    checked.stdout_has(
        "a recorded file is shown though a rule matches it",
        &ran,
        "scratch.mb",
    );

    // A rename found by the reading is a fact about the work rather than a rule's to hide: the
    // destination keeps its place in the drawing even when a rule matches it.
    fs::write(dir.join("hero.psd"), "hero\n").expect("a file to record");
    let ran = rola.run(
        dir,
        &[
            "layout",
            "entry",
            "create",
            "00000000-0000-0000-0000-000000000009",
            "1111111111111111111111111111111111111111111111111111111111111111",
        ],
    );
    checked.exits("an entry is written to move", &ran, 0);

    let ran = rola.run(
        dir,
        &[
            "layout",
            "path",
            "create",
            "hero.psd",
            "00000000-0000-0000-0000-000000000009",
        ],
    );
    checked.exits("the entry is named at a path", &ran, 0);

    // A write records what the file holds, so the move is told by the content next time. A read no
    // longer writes the cache: the strict reading only answers with what is already recorded.
    let ran = rola.run(
        dir,
        &["track", "hero.psd", "--message", "first", "--no-editor"],
    );
    checked.exits("the tree is recorded before the move", &ran, 0);

    fs::rename(dir.join("hero.psd"), dir.join("hero.mb")).expect("a move the rules match");

    let ran = rola.run(dir, &["layout", "tree-diff"]);
    checked.exits("a move is read with the rules", &ran, 0);
    checked.stdout_has(
        "a move whose destination matches a rule is still a move",
        &ran,
        "> hero.psd -> hero.mb",
    );
}

fn vaults(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let ran = rola.run(ws, &["vault"]);
    checked.exits("the bound Vaults are listed", &ran, 0);
    checked.stdout_has(
        "a Workspace that knows none says so",
        &ran,
        "The current Workspace has not bound any Vault yet",
    );

    let ran = rola.run(ws, &["vault", "bind", "origin", "rola://127.0.0.1:7999/"]);
    checked.exits("a Vault is bound by name", &ran, 0);
    checked.stdout_has("the binding names the Vault", &ran, "origin");

    let ran = rola.run(ws, &["vault"]);
    checked.stdout_has("the bound Vault is listed", &ran, "origin");
    checked.stdout_has("its address is listed", &ran, "127.0.0.1:7999");

    // A search asks the bound Vault and answers even when it cannot be reached: one Vault being
    // down says nothing about the rest.
    let ran = rola.run(ws, &["vcs-index", "print-rootver"]);
    let root = ran.stdout.trim().to_owned();

    let ran = rola.run(ws, &["vcs-index", "search-source", &root]);
    checked.exits("a search answers with an unreachable Vault", &ran, 0);
    checked.stdout_has("the answer names the target", &ran, &root);
    checked.stderr_has(
        "the Vault that could not be asked is reported",
        &ran,
        "Could not ask",
    );

    let ran = rola.run(ws, &["vault", "bind"]);
    checked.exits("binding without a name is refused", &ran, 70);

    let ran = rola.run(ws, &["vault", "set-default", "origin"]);
    checked.exits("a default Vault is chosen", &ran, 0);

    // `--offline` is one flag for every command, and what it means differs: a command whose work
    // is the exchange with the Vault is refused, and one that only works locally goes on.
    let ran = rola.run(ws, &["--offline", "vault", "handshake", "origin"]);
    checked.exits(
        "a command that reaches the Vault is refused offline",
        &ran,
        252,
    );
    checked.stderr_has("the refusal names the flag", &ran, "--offline");

    let ran = rola.run(ws, &["--offline", "layout", "fetch", "x@origin"]);
    checked.exits("fetching a Vault's Layout is refused offline", &ran, 252);

    let ran = rola.run(ws, &["--offline", "status"]);
    checked.exits("a local command goes on offline", &ran, 0);

    let ran = rola.run(ws, &["--offline", "storage", "ls-storaged"]);
    checked.exits("a store command goes on offline", &ran, 0);

    let ran = rola.run(ws, &["vault", "unbind", "nosuch"]);
    checked.exits("unbinding a name that is not bound is refused", &ran, 71);

    let ran = rola.run(ws, &["vault", "unbind", "origin"]);
    checked.exits("a bound Vault is unbound", &ran, 0);
}

/// Explaining a number the program left behind.
fn explain(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let ran = rola.run(ws, &["explain", "exit-code", "82"]);
    checked.exits("a stated exit code is explained", &ran, 0);
    checked.stdout_has("the explanation names the code", &ran, "82");

    let ran = rola.run(ws, &["explain", "exit-code", "999"]);
    checked.exits("a code the program does not state is refused", &ran, 160);

    let ran = rola.run(ws, &["explain"]);
    checked.exits("`explain` without a command shows its help", &ran, 2);
}

/// What a run says about the frame a window would be drawn in, without opening one.
///
/// The query is an environment probe, so what it answers is what the machine it is run on is drawn in,
/// which is one of three names, whichever machine this is. What is checked is that it answers one name and
/// nothing else: a caller reading it is written against that.
fn desktop(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["desktop", "--query-window-style"]);
    checked.exits("a window style is queried", &ran, 0);
    checked.wants(
        "the query answers one of the three names",
        matches!(ran.stdout.trim(), "windows" | "mac" | "tilingwm"),
        &said(&ran),
    );

    // A question and a choice are two runs, and a run that wrote both is refused rather than answered
    // with one of them.
    let ran = rola.run(
        dir,
        &["desktop", "--query-window-style", "--window-style", "mac"],
    );
    checked.exits("a query and a choice together are refused", &ran, 175);

    // A style that is none of the three is refused here rather than handed over: the window leaves a name
    // it does not know to the machine, so a run that wrote one wrong would draw something it was not asked
    // for.
    let ran = rola.run(dir, &["desktop", "--window-style", "gnome"]);
    checked.exits("a style that is none of the three is refused", &ran, 173);
}

/// How a result is drawn: as data, indented, or through a template.
fn output(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let ran = rola.run(ws, &["layout", "ls", "--json"]);
    checked.exits("`--json` ends successfully", &ran, 0);
    checked.wants(
        "`--json` answers with one object",
        json(&ran).is_some(),
        &said(&ran),
    );

    let ran = rola.run(ws, &["layout", "ls", "--json-pretty"]);
    checked.exits("`--json-pretty` ends successfully", &ran, 0);
    checked.wants(
        "`--json-pretty` indents the answer",
        ran.stdout.contains("\n  "),
        &said(&ran),
    );

    let ran = rola.run(ws, &["layout", "ls", "--format", "{{ layouts.name }}"]);
    checked.exits("a result is drawn through a template", &ran, 0);
    checked.wants(
        "the template reads the listing",
        ran.stdout.trim() == "main",
        &said(&ran),
    );

    let ran = rola.run(ws, &["layout", "ls", "--format", "{{ nope }}"]);
    checked.exits(
        "a template naming what the data has not is refused",
        &ran,
        180,
    );

    // A structural renderer comes first, so a run that asked for both is answered with the data
    // and told that the template was left out.
    let ran = rola.run(ws, &["layout", "ls", "--json", "--format", "{{ nope }}"]);
    checked.exits("`--json` wins over `--format`", &ran, 0);
    checked.wants(
        "the answer is still the data",
        json(&ran).is_some(),
        &said(&ran),
    );
    checked.stderr_has("the ignored template is warned about", &ran, "ignored");
}

/// The language a run speaks, which is asked for by argument.
fn language(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let ran = rola.run(ws, &["--lang", "en", "storage", "extract-file"]);
    checked.exits("a failure is the same failure in English", &ran, 84);
    checked.stderr_has(
        "English is spoken when named",
        &ran,
        "No content hash was named",
    );

    let ran = rola.run(ws, &["--lang", "zh-CN", "storage", "extract-file"]);
    checked.exits("a failure is the same failure in Chinese", &ran, 84);
    checked.wants(
        "Chinese is spoken when named",
        ran.stderr.contains("未指定内容哈希"),
        &said(&ran),
    );

    let ran = rola.run(ws, &["-l", "zh-CN", "layout", "ls"]);
    checked.exits("the short language flag is taken", &ran, 0);
}

/// Moving and removing a path another account holds.
///
/// Neither is refused, and that is the whole of what is asked here: a file operation is about this
/// tree, and what the Vault's Layout names is changed by recording the change and sending it up, not
/// by a file being put somewhere else or taken away. Ownership was once read here, the fetched copy's
/// `owner` compared with the account the run acts as, and a move was refused for it, which made a
/// browser's drag stop on a file somebody else held while changing nothing the refusal protected.
///
/// The fixture is the shape a `layout fetch` leaves behind: the Workspace's own Layout names the paths,
/// a `TRACK` file names the Vault, and the Vault's fetched copy under the cache holds the `owner`. What
/// is not needed is a Vault: the copy is the Layout's own files, so the same three lookups are made
/// without one being served.
fn held_by_another(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made for the held entries", &ran, 0);

    // Two entries, held by an account this run does not act as: one to move and one to remove.
    let moving = "00000000-0000-0000-0000-000000000001";
    let removing = "00000000-0000-0000-0000-000000000002";
    let version = "11".repeat(32);

    for (uuid, path) in [(moving, "hero.psd"), (removing, "solo.psd")] {
        let ran = rola.run(
            dir,
            &[
                "layout", "entry", "create", uuid, &version, "--owner", "alice",
            ],
        );
        checked.exits(
            &format!("an entry held by another account is written: `{path}`"),
            &ran,
            0,
        );

        let ran = rola.run(dir, &["layout", "path", "create", path, uuid]);
        checked.exits(&format!("the entry is named at a path: `{path}`"), &ran, 0);

        fs::write(dir.join(path), "art\n").expect("the file an entry is about");
    }

    // The Vault the Layout tracks, and the copy of its Layout that ownership is read from. The name is
    // written where `layout set-track` would write it rather than bound: a Vault named by a run is one
    // the run fetched from, and what is checked here is read from the copy alone.
    fs::write(dir.join(".rola/layout/TRACK"), "vault\n").expect("the tracked Vault");
    copy_into(
        &dir.join(".rola/layout"),
        &dir.join(".rola/cache/readonly-layouts/vault/truth"),
    );

    let ran = rola.run(dir, &["key", "generate", "--install", "carol"]);
    checked.exits("an account holding neither entry is installed", &ran, 0);

    let ran = rola.run(dir, &["account", "carol"]);
    checked.exits("the work acts as that account", &ran, 0);

    let ran = rola.run(dir, &["fs-ops", "mv", "hero.psd", "hero-moved.psd"]);
    checked.exits("a path another account holds is moved", &ran, 0);
    checked.wants(
        "the held path is at its new name and not the old one",
        dir.join("hero-moved.psd").is_file() && !dir.join("hero.psd").exists(),
        &said(&ran),
    );

    // The Layout is the Workspace's own record of the tree, and a move keeps it in step whichever
    // account holds the entry upstream.
    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read back", &ran, 0);
    checked.wants(
        "the Layout names the path the entry was moved to",
        jsonl(&ran)
            .iter()
            .any(|entry| entry.get("path").and_then(JsonValue::as_str) == Some("hero-moved.psd")),
        &said(&ran),
    );
    checked.wants(
        "the Layout no longer names the path it was moved from",
        !jsonl(&ran)
            .iter()
            .any(|entry| entry.get("path").and_then(JsonValue::as_str) == Some("hero.psd")),
        &said(&ran),
    );

    // Who holds an entry is part of the table a reader is given, so a path is read with its owner
    // beside it rather than one command away.
    let ran = rola.run(dir, &["entries"]);
    checked.exits("the entries are drawn as a table", &ran, 0);
    checked.stdout_has("the owner is drawn beside the path", &ran, "alice");

    let ran = rola.run(dir, &["fs-ops", "rm", "solo.psd"]);
    checked.exits("a path another account holds is removed", &ran, 0);
    checked.wants(
        "the removal is recorded in the journal",
        logged(dir, "fs-ops rm"),
        &said(&ran),
    );
    checked.wants(
        "the held path is gone",
        !dir.join("solo.psd").exists(),
        &said(&ran),
    );
}

/// The `(uuid, version)` a `layout entries --json` record names for `path`.
fn entry_of(ran: &Ran, path: &str) -> Option<(String, String)> {
    jsonl(ran).iter().find_map(|entry| {
        if entry.get("path").and_then(JsonValue::as_str) != Some(path) {
            return None;
        }

        Some((
            entry.get("uuid")?.as_str()?.to_owned(),
            entry.get("version")?.as_str()?.to_owned(),
        ))
    })
}

/// Copying a path inside a Workspace, and the Layout it keeps in step.
///
/// What a copy is to the Layout: a tracked entry is forked at the destination path with a new
/// `Uuid` and the source's version, a copied tree's mark is given an id of its own, and an untracked
/// path is only the filesystem's. The edit state travels too, so a copy of a file that had changed
/// is read as changed.
fn copying_a_path(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to copy in", &ran, 0);

    let ran = rola.run(dir, &["key", "generate", "--install", "alice"]);
    checked.exits("a key pair is made for the copy", &ran, 0);

    let ran = rola.run(dir, &["account", "alice"]);
    checked.exits("the copy acts as that account", &ran, 0);

    // A tracked file: the copy is a new entry with the source's version.
    let version = "11".repeat(32);
    let solo = "00000000-0000-0000-0000-000000000001";
    let ran = rola.run(
        dir,
        &[
            "layout", "entry", "create", solo, &version, "--owner", "alice",
        ],
    );
    checked.exits("a tracked file is written", &ran, 0);
    let ran = rola.run(dir, &["layout", "path", "create", "solo.psd", solo]);
    checked.exits("the tracked file is named", &ran, 0);
    fs::write(dir.join("solo.psd"), "art\n").expect("the tracked file");

    let ran = rola.run(dir, &["fs-ops", "cp", "solo.psd", "solo-copy.psd"]);
    checked.exits("a tracked file is copied", &ran, 0);
    checked.wants(
        "the copy is recorded in the journal",
        logged(dir, "fs-ops cp"),
        &said(&ran),
    );
    checked.wants(
        "the tracked file's copy is there",
        dir.join("solo-copy.psd").is_file(),
        &said(&ran),
    );

    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read after the copy", &ran, 0);
    let source = entry_of(&ran, "solo.psd");
    let copy = entry_of(&ran, "solo-copy.psd");

    match (&source, &copy) {
        (Some((source_id, source_version)), Some((copy_id, copy_version))) => {
            checked.wants(
                "the copy is an entry of its own",
                source_id != copy_id,
                &said(&ran),
            );
            checked.wants(
                "the copy shares the source's version",
                source_version == copy_version,
                &said(&ran),
            );
            checked.wants(
                "the source keeps the id it had",
                source_id.as_str() == solo,
                &said(&ran),
            );
        }
        _ => checked.wants("both paths are named by the Layout", false, &said(&ran)),
    }

    // The edit state travels: a recorded file that changed before the copy is modified at both
    // paths.
    fs::write(dir.join("edited.psd"), b"first").expect("a file to record");
    let ran = rola.run(
        dir,
        &["track", "edited.psd", "--message", "first", "--no-editor"],
    );
    checked.exits("a file is recorded before the copy", &ran, 0);
    fs::write(dir.join("edited.psd"), b"second").expect("the recorded file changed");

    let ran = rola.run(dir, &["fs-ops", "cp", "edited.psd", "edited-copy.psd"]);
    checked.exits("a changed file is copied", &ran, 0);

    let ran = rola.run(dir, &["layout", "tree-diff"]);
    checked.exits("the tree is compared with the Layout", &ran, 0);
    checked.stdout_has(
        "the copy of a changed file is modified",
        &ran,
        "* edited-copy.psd",
    );

    // A folder holding a tracked file forks the entry at the mirrored path.
    let inner = "00000000-0000-0000-0000-000000000002";
    let inner_version = "22".repeat(32);
    fs::create_dir_all(dir.join("folder")).expect("a folder to copy");
    fs::write(dir.join("folder").join("inner.psd"), "inner\n").expect("a file in it");
    let ran = rola.run(
        dir,
        &[
            "layout",
            "entry",
            "create",
            inner,
            &inner_version,
            "--owner",
            "alice",
        ],
    );
    checked.exits("a tracked file in a folder is written", &ran, 0);
    let ran = rola.run(
        dir,
        &["layout", "path", "create", "folder/inner.psd", inner],
    );
    checked.exits("the tracked file in the folder is named", &ran, 0);

    let ran = rola.run(dir, &["fs-ops", "cp", "folder", "folder-copy"]);
    checked.exits("a folder holding a tracked file is copied", &ran, 0);

    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read after the folder copy", &ran, 0);
    let source = entry_of(&ran, "folder/inner.psd");
    let copy = entry_of(&ran, "folder-copy/inner.psd");

    match (&source, &copy) {
        (Some((source_id, source_version)), Some((copy_id, copy_version))) => {
            checked.wants(
                "the mirrored path is an entry of its own",
                source_id != copy_id,
                &said(&ran),
            );
            checked.wants(
                "the mirrored path shares the version",
                source_version == copy_version,
                &said(&ran),
            );
        }
        _ => checked.wants(
            "the folder copy is named at its mirrored path",
            false,
            &said(&ran),
        ),
    }

    // A tracked tree is forked, and its mark is written with the fork's id.
    fs::create_dir_all(dir.join("tree")).expect("a tree to copy");
    fs::write(dir.join("tree").join("a.psd"), b"tree\n").expect("a file in the tree");
    let ran = rola.run(dir, &["tree", "init", "tree"]);
    checked.exits("a tree is made to copy", &ran, 0);
    let ran = rola.run(dir, &["tree", "add", "tree"]);
    checked.exits("the tree's work is staged", &ran, 0);
    let ran = rola.run(
        dir,
        &["track", "tree", "--message", "a tree", "--no-editor"],
    );
    checked.exits("the tree is recorded", &ran, 0);

    let ran = rola.run(dir, &["fs-ops", "cp", "tree", "tree-copy"]);
    checked.exits("a tracked tree is copied", &ran, 0);

    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read after the tree copy", &ran, 0);
    let source = entry_of(&ran, "tree");
    let copy = entry_of(&ran, "tree-copy");

    match (&source, &copy) {
        (Some((source_id, source_version)), Some((copy_id, copy_version))) => {
            checked.wants(
                "the copied tree is an entry of its own",
                source_id != copy_id,
                &said(&ran),
            );
            checked.wants(
                "the copied tree shares the version",
                source_version == copy_version,
                &said(&ran),
            );

            let mark = dir.join("tree-copy").join(".rola-tree").join("id");
            checked.wants(
                "the copied tree's mark names the fork",
                fs::read_to_string(&mark).is_ok_and(|text| text.trim() == copy_id.as_str()),
                "the mark does not name the fork's id",
            );
        }
        _ => checked.wants("the copied tree is named by the Layout", false, &said(&ran)),
    }

    let ran = rola.run(dir, &["tree", "status", "tree-copy"]);
    checked.exits("the copied tree is read", &ran, 0);
    checked.stdout_has("the copied tree holds what it records", &ran, "clean");

    // A marked tree the Layout does not name is still given an id of its own.
    fs::create_dir_all(dir.join("loose")).expect("a tree without an entry");
    fs::write(dir.join("loose").join("b.psd"), b"loose\n").expect("a file in it");
    let ran = rola.run(dir, &["tree", "init", "loose"]);
    checked.exits("an untracked tree is made", &ran, 0);
    let ran = rola.run(dir, &["tree", "add", "loose"]);
    checked.exits("the untracked tree's work is staged", &ran, 0);
    let ran = rola.run(
        dir,
        &["track", "loose", "--message", "loose", "--no-editor"],
    );
    checked.exits("the untracked tree is recorded once", &ran, 0);

    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read for the loose tree", &ran, 0);
    let loose = entry_of(&ran, "loose").map(|(id, _)| id);

    let Some(loose) = loose else {
        checked.wants(
            "the loose tree is recorded",
            false,
            "the loose tree has no entry",
        );

        return;
    };

    let ran = rola.run(dir, &["layout", "entry", "remove", &loose]);
    checked.exits("the loose tree's entry is dropped", &ran, 0);

    let before = fs::read_to_string(dir.join("loose").join(".rola-tree").join("id"))
        .expect("the loose tree's id");

    let ran = rola.run(dir, &["fs-ops", "cp", "loose", "loose-copy"]);
    checked.exits("the untracked tree is copied", &ran, 0);

    let after = fs::read_to_string(dir.join("loose-copy").join(".rola-tree").join("id"))
        .expect("the copy's id");
    checked.wants(
        "the copied untracked tree gets an id of its own",
        before.trim() != after.trim(),
        "the copy kept the original's id",
    );

    // An untracked file adds no entry.
    fs::write(dir.join("plain.txt"), "plain\n").expect("an untracked file");
    let ran = rola.run(dir, &["fs-ops", "cp", "plain.txt", "plain-copy.txt"]);
    checked.exits("an untracked file is copied", &ran, 0);

    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read after the plain copy", &ran, 0);
    checked.wants(
        "an untracked file adds no entry",
        entry_of(&ran, "plain-copy.txt").is_none(),
        &said(&ran),
    );

    // A destination that already names an entry is replaced.
    let old_taken = "00000000-0000-0000-0000-000000000003";
    let taken_version = "33".repeat(32);
    let origin = "00000000-0000-0000-0000-000000000004";
    let origin_version = "44".repeat(32);
    fs::write(dir.join("taken.psd"), "old\n").expect("the destination file");
    fs::write(dir.join("origin.psd"), "new\n").expect("the source file");

    for (uuid, version, path) in [
        (old_taken, taken_version.as_str(), "taken.psd"),
        (origin, origin_version.as_str(), "origin.psd"),
    ] {
        let ran = rola.run(
            dir,
            &[
                "layout", "entry", "create", uuid, version, "--owner", "alice",
            ],
        );
        checked.exits(&format!("an entry is written for `{path}`"), &ran, 0);
        let ran = rola.run(dir, &["layout", "path", "create", path, uuid]);
        checked.exits(&format!("the entry is named at `{path}`"), &ran, 0);
    }

    let ran = rola.run(dir, &["fs-ops", "cp", "origin.psd", "taken.psd"]);
    checked.exits("a named destination is copied onto", &ran, 0);

    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read after the replacement", &ran, 0);
    let replaced = entry_of(&ran, "taken.psd");
    let origin_entry = entry_of(&ran, "origin.psd");

    checked.wants(
        "the old destination entry is gone",
        !ran.stdout.contains(old_taken),
        &said(&ran),
    );

    match (&replaced, &origin_entry) {
        (Some((taken_id, replacement_version)), Some((_, source_version))) => {
            checked.wants(
                "the replacement is a new entry",
                taken_id.as_str() != old_taken,
                &said(&ran),
            );
            checked.wants(
                "the replacement shares the source's version",
                replacement_version == source_version,
                &said(&ran),
            );
        }
        _ => checked.wants(
            "the replacement and the source are named",
            false,
            &said(&ran),
        ),
    }

    // A path the Layout names and the tree no longer holds is confirmed gone by `align --delete`,
    // which changes the Layout and is what the journal keeps.
    fs::remove_file(dir.join("solo-copy.psd")).expect("the copy is gone");
    let ran = rola.run(dir, &["align", "solo-copy.psd", "--delete"]);
    checked.exits("a lost path is confirmed gone", &ran, 0);
    checked.wants(
        "the alignment is recorded in the journal",
        logged(dir, "align"),
        &said(&ran),
    );
}

/// Taking ownership and letting it go, which the Desktop's ownership menu runs the same way.
///
/// What the Layout says about a Vault is what `hold` and `giveup` need, and a Workspace that tracks none is
/// refused for that. What is checked is that the paths are read at all: the run has to be refused for the
/// Vault it does not track rather than for the arguments it was given. It was refused for those, because the
/// flag was picked before the paths were, the picker reads a command's arguments by position, so a path
/// landed where the flag was looked for and the real argument was never named.
fn ownership(rola: &Rola, dir: &Path, checked: &mut Checked) {
    fs::create_dir_all(dir.join("art")).expect("a place to claim in");

    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to claim in", &ran, 0);

    fs::write(dir.join("art/hero.psd"), "art\n").expect("a file to claim");
    fs::write(dir.join("art/second.psd"), "art\n").expect("and another to claim beside it");

    for verb in ["hold", "giveup"] {
        let ran = rola.run(&dir.join("art"), &[verb, "hero.psd"]);
        checked.exits(&format!("`{verb}` reads a file it was named"), &ran, 193);
        checked.stderr_has(
            &format!("`{verb}` is refused for the Vault it tracks, and not for its arguments"),
            &ran,
            "tracks no Vault",
        );
    }

    let ran = rola.run(&dir.join("art"), &["hold", "--force", "hero.psd"]);
    checked.exits("and the forced form reads the same file", &ran, 193);

    // A menu over several chosen entries is one run of the same command: every path it was given, and the
    // flag that lets the ones that do pass be claimed while the ones that do not are said.
    let ran = rola.run(
        &dir.join("art"),
        &["hold", "hero.psd", "second.psd", "--allow-partial"],
    );
    checked.exits("several files are claimed in one run", &ran, 193);
    checked.stderr_has(
        "and that run is refused for the Vault as well",
        &ran,
        "tracks no Vault",
    );

    let ran = rola.run(dir, &["hold"]);
    checked.exits(
        "while `hold` with nothing named is still refused",
        &ran,
        191,
    );
}

/// Removing a path by archiving it: `layout path remove --soft`.
///
/// What an archive changes is where an entry is, not whether it is: the path moves under
/// `@/removed/<date>/`, dated in UTC, and the entry stays. It asks for no holder, which is what makes
/// it the one removal a browser offers for an entry somebody else holds, and it writes over nothing:
/// a path the day's archive already names is refused.
fn soft_delete(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to archive in", &ran, 0);

    let uuid = "00000000-0000-0000-0000-00000000000a";
    let version = "22".repeat(32);

    let ran = rola.run(dir, &["layout", "entry", "create", uuid, &version]);
    checked.exits("an entry is made to archive", &ran, 0);

    let ran = rola.run(dir, &["layout", "path", "create", "art/a.psd", uuid]);
    checked.exits("the entry is named at a path", &ran, 0);

    let ran = rola.run(dir, &["layout", "path", "remove", "art/a.psd", "--soft"]);
    checked.exits("the path is archived rather than removed", &ran, 0);

    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read back", &ran, 0);
    let entries = jsonl(&ran);
    checked.wants(
        "the entry is named under the day's archive",
        entries.iter().any(|entry| {
            entry
                .get("path")
                .and_then(JsonValue::as_str)
                .is_some_and(|path| path.starts_with("@/removed/") && path.ends_with("/art/a.psd"))
        }),
        &said(&ran),
    );
    checked.wants(
        "the path it was at names nothing any more",
        !entries
            .iter()
            .any(|entry| entry.get("path").and_then(JsonValue::as_str) == Some("art/a.psd")),
        &said(&ran),
    );

    // A second entry at the path collides with the day's archive, which already holds `art/a.psd`: the
    // archive is written over nothing, so the run is refused.
    let other = "00000000-0000-0000-0000-00000000000b";
    let ran = rola.run(dir, &["layout", "entry", "create", other, &version]);
    checked.exits("a second entry is made", &ran, 0);

    let ran = rola.run(dir, &["layout", "path", "create", "art/a.psd", other]);
    checked.exits(
        "the second entry is named at the path the first was archived from",
        &ran,
        0,
    );

    let ran = rola.run(dir, &["layout", "path", "remove", "art/a.psd", "--soft"]);
    checked.exits(
        "the day's archive already names the path, so nothing is overwritten",
        &ran,
        10,
    );

    let ran = rola.run(
        dir,
        &[
            "layout",
            "path",
            "remove",
            "@/removed/2020-01-01/art.psd",
            "--soft",
        ],
    );
    checked.exits(
        "a path already under the archive is not archived again",
        &ran,
        191,
    );
}

/// A field of the entry a Layout records at `path`, from `rola layout entries --json`.
fn entry_field(rola: &Rola, dir: &Path, path: &str, field: &str) -> Option<String> {
    let ran = rola.run(dir, &["layout", "entries", "--json"]);
    let entries = jsonl(&ran);
    let entry = entries
        .iter()
        .find(|entry| entry.get("path").and_then(JsonValue::as_str) == Some(path))?;

    entry
        .get(field)
        .and_then(JsonValue::as_str)
        .map(str::to_owned)
}

/// Whether a recorded operation of `command` is in the Workspace's journal.
fn logged(dir: &Path, command: &str) -> bool {
    let Ok(entries) = fs::read_dir(dir.join(".rola/cache/log")) else {
        return false;
    };
    let needle = format!("\"command\": \"{command}\"");

    entries
        .flatten()
        .any(|entry| fs::read_to_string(entry.path()).is_ok_and(|text| text.contains(&needle)))
}

/// Whether a recorded operation of `command` is in the Workspace's journal with `needle` in it.
fn logged_with(dir: &Path, command: &str, needle: &str) -> bool {
    let Ok(entries) = fs::read_dir(dir.join(".rola/cache/log")) else {
        return false;
    };
    let command = format!("\"command\": \"{command}\"");

    entries.flatten().any(|entry| {
        fs::read_to_string(entry.path())
            .is_ok_and(|text| text.contains(&command) && text.contains(needle))
    })
}

/// The newest journal the Workspace wrote, or the empty string when there is none.
fn newest_log(dir: &Path) -> String {
    let mut files: Vec<PathBuf> = fs::read_dir(dir.join(".rola/cache/log"))
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    files.sort();

    files
        .last()
        .and_then(|path| fs::read_to_string(path).ok())
        .unwrap_or_default()
}

/// The staged structure bytes and entry update text of the tree at `tree`.
fn staging_of(dir: &Path, tree: &str) -> (Vec<u8>, String) {
    let root = dir.join(tree).join(".rola-tree/staging");

    (
        fs::read(root.join("tree")).unwrap_or_default(),
        fs::read_to_string(root.join("entries")).unwrap_or_default(),
    )
}

/// Checks that a refused operation kept every file, the Layout and the tree staging as they were.
fn refusal_keeps(
    rola: &Rola,
    dir: &Path,
    checked: &mut Checked,
    question: &str,
    ran: &Ran,
    files: &[&str],
    before: &[Vec<u8>],
    layout_before: &str,
    staging_before: &(Vec<u8>, String),
) {
    checked.exits(question, ran, 111);
    for (path, content) in files.iter().zip(before) {
        checked.wants(
            &format!("{question}: `{path}` is unchanged"),
            fs::read(dir.join(path)).ok().as_ref() == Some(content),
            &said(ran),
        );
    }
    let layout_after = rola.run(dir, &["layout", "entries", "--json"]).stdout;
    checked.wants(
        &format!("{question}: the Layout is unchanged"),
        layout_after == layout_before,
        &layout_after,
    );
    let staging_after = staging_of(dir, "taken");
    checked.wants(
        &format!("{question}: the staging is unchanged"),
        staging_after == *staging_before,
        &format!("before {staging_before:?}, after {staging_after:?}"),
    );
}
/// Whether an entry of the Layout is recorded under `uuid`, at any path.
fn entry_named(rola: &Rola, dir: &Path, uuid: &str) -> bool {
    let ran = rola.run(dir, &["layout", "entries", "--json"]);

    jsonl(&ran)
        .iter()
        .any(|entry| entry.get("uuid").and_then(JsonValue::as_str) == Some(uuid))
}

/// Adjusting a chain's history: what the query names, what waits, and what applying rebuilds.
///
/// The fixture is the shape the command needs: a Workspace with an account, and a file recorded
/// twice so its entry has a chain to adjust.
fn tweaking(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to adjust a chain in", &ran, 0);

    let ran = rola.run(dir, &["account", "bob"]);
    checked.exits("the work acts as an account that is installed", &ran, 0);

    fs::write(dir.join("a.psd"), "one").expect("a file to record");
    let ran = rola.run(
        dir,
        &["track", "a.psd", "--message", "first", "--no-editor"],
    );
    checked.exits("a file is recorded", &ran, 0);
    checked.wants(
        "the recording is recorded in the journal",
        logged(dir, "track"),
        &said(&ran),
    );

    fs::write(dir.join("a.psd"), "two").expect("the second reading of the file");
    let ran = rola.run(
        dir,
        &["track", "a.psd", "--message", "second", "--no-editor"],
    );
    checked.exits("the file is recorded again", &ran, 0);

    // A run that says nothing adjusts nothing: it says which version the target names, and what
    // the entry records, and stops there.
    let ran = rola.run(dir, &["tweak", "a.psd"]);
    checked.exits("a query ends successfully", &ran, 0);
    checked.stdout_has("the query names the file", &ran, "a.psd");
    checked.stdout_has("the query draws the recorded version", &ran, "(V1)");
    checked.stdout_has(
        "the query names how to learn more",
        &ran,
        "rola tweak --help",
    );

    // Text names a version only when it names one, so a word both versions carry is listed.
    let ran = rola.run(dir, &["tweak", "a.psd", "s"]);
    checked.exits(
        "an ambiguous target is answered rather than refused",
        &ran,
        0,
    );
    checked.stdout_has(
        "an ambiguous target says the range needs narrowing",
        &ran,
        "more than one",
    );
    checked.stdout_has("an ambiguous target lists the first version", &ran, "(V0)");
    checked.stdout_has("an ambiguous target lists the second version", &ran, "(V1)");

    // A step count is a target, and one past the first version names nothing.
    let ran = rola.run(dir, &["tweak", "a.psd", "~9"]);
    checked.exits("a step past the first version is refused", &ran, 249);

    // An adjustment waits in the plan until it is applied.
    let ran = rola.run(dir, &["tweak", "a.psd", "-d", "edited"]);
    checked.exits("an adjustment is written into the plan", &ran, 0);
    checked.stdout_has("the plan is listed", &ran, "Adjustments not yet applied");
    checked.stdout_has("the listing names the version", &ran, "V1");
    checked.stdout_has("the listing names the new description", &ran, "edited");

    let ran = rola.run(dir, &["tweak", "a.psd"]);
    checked.exits("a query with a plan still ends successfully", &ran, 0);
    checked.stdout_has(
        "the query is drawn beside the plan",
        &ran,
        "About to adjust",
    );
    checked.stdout_has(
        "the plan is drawn beside the query",
        &ran,
        "Adjustments not yet applied",
    );

    // The plan waits under the file's `Uuid` and the version it records.
    let plan = dir.join(".rola/info/tweaking");
    checked.wants(
        "the plan is kept under the Workspace's own directory",
        plan.is_dir(),
        &said(&ran),
    );

    let ran = rola.run(dir, &["tweak", "a.psd", "--now"]);
    checked.exits("a plan is applied", &ran, 0);
    checked.wants(
        "the tweak is recorded in the journal",
        logged(dir, "tweak"),
        &said(&ran),
    );
    checked.stdout_has("the run says what the chain came to", &ran, "Adjusted");
    checked.stdout_has(
        "the run says one version was rebuilt",
        &ran,
        "1 versions rebuilt",
    );
    checked.wants(
        "the plan is taken away once it is applied",
        no_plan(&plan),
        &said(&ran),
    );
    checked.wants(
        "the file on disk is left as the work had it",
        fs::read_to_string(dir.join("a.psd")).is_ok_and(|it| it == "two"),
        &said(&ran),
    );

    let ran = rola.run(dir, &["tweak", "a.psd", "edited"]);
    checked.exits(
        "the version the plan adjusted is named by its new words",
        &ran,
        0,
    );
    checked.stdout_has("the new description is what the version says", &ran, "(V1)");

    // Cancelling needs something to cancel.
    let ran = rola.run(dir, &["tweak", "a.psd", "--cancel", "1"]);
    checked.exits("cancelling with nothing pending is refused", &ran, 249);

    // A removal names its own version, and a plan that leaves nothing to do is taken away.
    let ran = rola.run(dir, &["tweak", "a.psd", "--drop", "~1"]);
    checked.exits("a version is planned for removal", &ran, 0);
    checked.stdout_has("the listing names the removal", &ran, "remove");

    let ran = rola.run(dir, &["tweak", "a.psd", "--cancel", "1"]);
    checked.exits("the planned removal is cancelled", &ran, 0);
    checked.stdout_has("the cancelled adjustment is named", &ran, "Removed");
    checked.wants(
        "a plan with nothing left is taken away",
        no_plan(&plan),
        &said(&ran),
    );

    // What the flags say together is refused before anything is read.
    let ran = rola.run(dir, &["tweak", "a.psd", "--insert"]);
    checked.exits("an insert with no target is refused", &ran, 14);

    let ran = rola.run(dir, &["tweak", "a.psd", "--insert", "--drop", "~1"]);
    checked.exits("two adjustments at once are refused", &ran, 14);

    let ran = rola.run(dir, &["tweak", "a.psd", "-i", "--now"]);
    checked.exits("editing and applying at once are refused", &ran, 14);

    // A path the Layout does not record, and one outside the Workspace, name nothing to adjust.
    fs::write(dir.join("b.psd"), "bee").expect("a file that is never recorded");
    let ran = rola.run(dir, &["tweak", "b.psd"]);
    checked.exits("a file the Layout does not record is refused", &ran, 249);
    checked.stderr_has(
        "the refusal says the file is not recorded",
        &ran,
        "not recorded",
    );

    let ran = rola.run(dir, &["tweak", "../elsewhere.psd"]);
    checked.exits("a path outside the Workspace is refused", &ran, 14);

    // The Workspace root is not a tree here, so it names no entry this command takes.
    let ran = rola.run(dir, &["tweak", "."]);
    checked.exits("a Workspace root that is not a tree is refused", &ran, 14);
}

/// `tweak -i` starts at the version the tracked Vault records, and at the first version when no
/// fetched copy says which version that is.
fn tweaking_from_origin(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to adjust from an origin in", &ran, 0);

    let ran = rola.run(dir, &["account", "bob"]);
    checked.exits("the work acts as an account that is installed", &ran, 0);

    fs::write(dir.join("a.psd"), "one").expect("a file to record");
    let ran = rola.run(
        dir,
        &["track", "a.psd", "--message", "first", "--no-editor"],
    );
    checked.exits("a file is recorded", &ran, 0);

    fs::write(dir.join("a.psd"), "two").expect("the second reading of the file");
    let ran = rola.run(
        dir,
        &["track", "a.psd", "--message", "second", "--no-editor"],
    );
    checked.exits("the file is recorded again", &ran, 0);

    // The copy of a Vault's Layout a fetch leaves, recording the second version, written where the
    // command reads the origin from. The `TRACK` file is written directly rather than by
    // `layout set-track`, since no Vault is served here.
    fs::write(dir.join(".rola/layout/TRACK"), "vault\n").expect("the tracked Vault");
    copy_into(
        &dir.join(".rola/layout"),
        &dir.join(".rola/cache/readonly-layouts/vault/truth"),
    );

    fs::write(dir.join("a.psd"), "three").expect("the third reading of the file");
    let ran = rola.run(
        dir,
        &["track", "a.psd", "--message", "third", "--no-editor"],
    );
    checked.exits("the file is recorded once more", &ran, 0);

    let editor = editor_that_copies(dir);
    let mut command = rola.command(dir, &["tweak", "a.psd", "-i"]);
    command.env("ROLA_EDITOR", &editor);
    let ran = run(&mut command);
    checked.exits("the editor run ends successfully", &ran, 0);

    let sheet = fs::read_to_string(dir.join(".rola/TWEAKING.md.copy"))
        .expect("the sheet the editor was given");
    checked.wants(
        "the editor starts at the version the Vault records",
        rows_of(&sheet) == 2,
        &sheet,
    );

    // Without the fetched copy there is no origin, so the range starts at the first version.
    fs::remove_dir_all(dir.join(".rola/cache/readonly-layouts/vault"))
        .expect("the fetched copy is taken away");
    let mut command = rola.command(dir, &["tweak", "a.psd", "-i"]);
    command.env("ROLA_EDITOR", &editor);
    let ran = run(&mut command);
    checked.exits("the editor run without a copy ends successfully", &ran, 0);

    let sheet = fs::read_to_string(dir.join(".rola/TWEAKING.md.copy"))
        .expect("the sheet the editor was given again");
    checked.wants(
        "the editor starts at the first version when there is no origin",
        rows_of(&sheet) == 3,
        &sheet,
    );
}

/// Folding the local versions above the origin into one, and keeping a merge as a checkpoint.
fn collapsing(rola: &Rola, dir: &Path, files: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to fold a chain in", &ran, 0);

    let ran = rola.run(dir, &["account", "bob"]);
    checked.exits("the work acts as an account that is installed", &ran, 0);

    fs::write(dir.join("a.psd"), "one").expect("a file to record");
    let ran = rola.run(
        dir,
        &["track", "a.psd", "--message", "first", "--no-editor"],
    );
    checked.exits("a file is recorded", &ran, 0);

    fs::write(dir.join("a.psd"), "two").expect("the second reading of the file");
    let ran = rola.run(
        dir,
        &["track", "a.psd", "--message", "second", "--no-editor"],
    );
    checked.exits("the file is recorded again", &ran, 0);

    // The fetched copy records the second version, which is the origin of the fold.
    fs::write(dir.join(".rola/layout/TRACK"), "vault\n").expect("the tracked Vault");
    copy_into(
        &dir.join(".rola/layout"),
        &dir.join(".rola/cache/readonly-layouts/vault/truth"),
    );

    fs::write(dir.join("a.psd"), "three").expect("the third reading of the file");
    let ran = rola.run(
        dir,
        &["track", "a.psd", "--message", "third", "--no-editor"],
    );
    checked.exits("the file is recorded once more", &ran, 0);

    fs::write(dir.join("a.psd"), "four").expect("the fourth reading of the file");
    let ran = rola.run(
        dir,
        &["track", "a.psd", "--message", "fourth", "--no-editor"],
    );
    checked.exits("the file is recorded a fourth time", &ran, 0);
    let before = entry_field(rola, dir, "a.psd", "version").expect("the version the entry records");

    let ran = rola.run(dir, &["collapse", "a.psd"]);
    checked.exits("the fold ends successfully", &ran, 0);
    checked.wants(
        "the collapse is recorded in the journal",
        logged(dir, "collapse"),
        &said(&ran),
    );
    checked.stdout_has("the run says what the chain came to", &ran, "Collapsed");
    checked.wants(
        "the file keeps the top content",
        fs::read_to_string(dir.join("a.psd")).is_ok_and(|it| it == "four"),
        &said(&ran),
    );
    let after = entry_field(rola, dir, "a.psd", "version").expect("the version after the fold");
    checked.wants(
        "the entry records a new version",
        after != before,
        &said(&ran),
    );

    // A merge in the range is kept as a checkpoint instead of being folded away.
    merge_into(rola, dir, "merge", files, checked);
    fs::write(dir.join("merge/a.txt"), "after\n").expect("a version after the merge");
    let ran = rola.run(
        dir,
        &["track", "merge/a.txt", "--message", "after", "--no-editor"],
    );
    checked.exits("the merged file is recorded again", &ran, 0);

    fs::write(dir.join("merge/a.txt"), "after more\n").expect("the top of the merge chain");
    let ran = rola.run(
        dir,
        &[
            "track",
            "merge/a.txt",
            "--message",
            "after more",
            "--no-editor",
        ],
    );
    checked.exits("the merged file is recorded once more", &ran, 0);

    let ran = rola.run(dir, &["collapse", "merge/a.txt", "--keep-join"]);
    checked.exits("a fold with merges kept ends successfully", &ran, 0);
    checked.stdout_has(
        "the merged run says what the chain came to",
        &ran,
        "Collapsed",
    );
}

/// Records a merge into `<work>/a.txt`, leaving the merge version as the top of the chain.
fn merge_into(rola: &Rola, ws: &Path, work: &str, files: &Path, checked: &mut Checked) {
    fs::create_dir_all(ws.join(work)).expect("a directory to work in");
    fs::write(ws.join(work).join("a.txt"), "base\n").expect("a file to merge into");
    let ran = rola.run(
        ws,
        &[
            "track",
            &format!("{work}/a.txt"),
            "--message",
            "base",
            "--no-editor",
        ],
    );
    checked.exits("a file to merge into is recorded", &ran, 0);

    let incoming = files.join("incoming.bin");
    fs::write(&incoming, "from elsewhere\n").expect("the incoming content");
    let ran = rola.run(ws, &["storage", "write-file", &text(&incoming)]);
    checked.exits("the incoming content is stored", &ran, 0);
    let storage = ran.stdout.trim().to_owned();
    let creator = rola
        .run(ws, &["vcs-index", "write-creator", "bob"])
        .stdout
        .trim()
        .to_owned();
    let message = rola
        .run(ws, &["vcs-index", "write-msg", "from bob"])
        .stdout
        .trim()
        .to_owned();
    let root = rola
        .run(ws, &["vcs-index", "print-rootver"])
        .stdout
        .trim()
        .to_owned();
    let ran = rola.run(
        ws,
        &[
            "vcs-index",
            "write-variant",
            &root,
            &storage,
            &creator,
            &message,
        ],
    );
    checked.exits("a variant is written", &ran, 0);
    let variant = ran.stdout.trim().to_owned();

    let ran = rola.run(ws, &["bring", &variant, "--join", &format!("{work}/a.txt")]);
    checked.exits("a variant is brought in for a file", &ran, 0);
    fs::write(ws.join(work).join("a.txt"), "base and theirs\n").expect("the merged work");
    let ran = rola.run(
        ws,
        &[
            "track",
            &format!("{work}/a.txt"),
            "--message",
            "merged",
            "--no-editor",
        ],
    );
    checked.exits("the merge is recorded", &ran, 0);
}

/// Cutting the old history off a file, keeping the uuid when asked, and dropping merges.
fn cutting(rola: &Rola, dir: &Path, files: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to cut a chain in", &ran, 0);

    let ran = rola.run(dir, &["account", "bob"]);
    checked.exits("the work acts as an account that is installed", &ran, 0);

    fs::write(dir.join("a.psd"), "one").expect("a file to record");
    let ran = rola.run(
        dir,
        &["track", "a.psd", "--message", "first", "--no-editor"],
    );
    checked.exits("a file is recorded", &ran, 0);

    fs::write(dir.join("a.psd"), "two").expect("the second reading of the file");
    let ran = rola.run(
        dir,
        &["track", "a.psd", "--message", "second", "--no-editor"],
    );
    checked.exits("the file is recorded again", &ran, 0);

    // The copy of the Vault's Layout records the second version, which is the origin of the cut.
    fs::write(dir.join(".rola/layout/TRACK"), "vault\n").expect("the tracked Vault");
    copy_into(
        &dir.join(".rola/layout"),
        &dir.join(".rola/cache/readonly-layouts/vault/truth"),
    );

    for (content, message) in [("three", "third"), ("four", "fourth")] {
        fs::write(dir.join("a.psd"), content).expect("a reading of the file");
        let ran = rola.run(
            dir,
            &["track", "a.psd", "--message", message, "--no-editor"],
        );
        checked.exits("the file is recorded once more", &ran, 0);
    }

    let old_uuid = entry_field(rola, dir, "a.psd", "uuid").expect("the entry the file records");
    let old_version = entry_field(rola, dir, "a.psd", "version").expect("the version it records");

    let ran = rola.run(dir, &["cut", "a.psd"]);
    checked.exits("the cut ends successfully", &ran, 0);
    checked.wants(
        "the cut is recorded in the journal",
        logged(dir, "cut"),
        &said(&ran),
    );
    checked.stdout_has("the run says what the chain came to", &ran, "Cut");

    let new_uuid = entry_field(rola, dir, "a.psd", "uuid").expect("the entry after the cut");
    let new_version =
        entry_field(rola, dir, "a.psd", "version").expect("the version after the cut");
    checked.stdout_has("the default run names the new Uuid", &ran, &new_uuid);
    checked.wants(
        "the path records a new Uuid",
        new_uuid != old_uuid,
        &said(&ran),
    );
    checked.wants(
        "the path records a new version",
        new_version != old_version,
        &said(&ran),
    );
    checked.wants(
        "the file keeps the top content",
        fs::read_to_string(dir.join("a.psd")).is_ok_and(|it| it == "four"),
        &said(&ran),
    );

    let ran = rola.run(dir, &["cut", "a.psd", "--keep-uuid"]);
    checked.exits("a cut that keeps the uuid ends successfully", &ran, 0);
    checked.stdout_has("the kept run says what the chain came to", &ran, "Cut");
    let kept_uuid = entry_field(rola, dir, "a.psd", "uuid").expect("the entry the uuid is kept");
    checked.wants(
        "the path records the same Uuid",
        kept_uuid == new_uuid,
        &said(&ran),
    );

    // A merge is dropped when the run asks for it.
    merge_into(rola, dir, "merge", files, checked);
    fs::write(dir.join("merge/a.txt"), "after\n").expect("a version after the merge");
    let ran = rola.run(
        dir,
        &["track", "merge/a.txt", "--message", "after", "--no-editor"],
    );
    checked.exits("the merged file is recorded again", &ran, 0);

    let ran = rola.run(dir, &["cut", "merge/a.txt", "--strip-join"]);
    checked.exits("a cut that drops merges ends successfully", &ran, 0);
    checked.stdout_has("the merged run says what the chain came to", &ran, "Cut");
}

/// The operations a Workspace recorded, as `rola opslog` lists them.
///
/// The list is the stack `rola undo` reads: one line per recorded run, numbered from the newest, with
/// the command that made it, when it ended, and how many changes it holds.
fn logging(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to list records in", &ran, 0);

    let ran = rola.run(dir, &["opslog"]);
    checked.exits("a Workspace with nothing recorded still answers", &ran, 0);
    checked.stdout_has(
        "an empty list says there is nothing",
        &ran,
        "No operation is recorded",
    );

    let ran = rola.run(dir, &["key", "generate", "--install", "ops"]);
    checked.exits("a key pair is made for the records", &ran, 0);

    let ran = rola.run(dir, &["account", "ops"]);
    checked.exits("the records act as that account", &ran, 0);

    fs::write(dir.join("a.psd"), "art\n").expect("a file to record");
    let ran = rola.run(
        dir,
        &["track", "a.psd", "--message", "first", "--no-editor"],
    );
    checked.exits("a file is recorded", &ran, 0);

    let ran = rola.run(dir, &["fs-ops", "cp", "a.psd", "b.psd"]);
    checked.exits("a file is copied", &ran, 0);

    let ran = rola.run(dir, &["opslog"]);
    checked.exits("the records are listed", &ran, 0);
    checked.stdout_has("the list is headed", &ran, "NUMBER");
    checked.wants(
        "the newest run is numbered first",
        ran.stdout
            .lines()
            .any(|line| line.starts_with("1") && line.contains("fs-ops cp")),
        &said(&ran),
    );
    checked.wants(
        "the run before it is numbered second",
        ran.stdout
            .lines()
            .any(|line| line.starts_with("2") && line.contains("track")),
        &said(&ran),
    );
}

/// Undoing what a run recorded, newest first.
///
/// What an undo puts back is the Layout and the files together: a tracked version goes back to the
/// one before it and the file to its content, a file that changed is refused until `--force`, and
/// `--soft` moves only the record.
fn undoing(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to undo in", &ran, 0);

    let ran = rola.run(dir, &["key", "generate", "--install", "undoer"]);
    checked.exits("a key pair is made to undo with", &ran, 0);

    let ran = rola.run(dir, &["account", "undoer"]);
    checked.exits("the undo acts as that account", &ran, 0);

    fs::write(dir.join("a.psd"), "one").expect("a file to record");
    let ran = rola.run(
        dir,
        &["track", "a.psd", "--message", "first", "--no-editor"],
    );
    checked.exits("a file is recorded", &ran, 0);
    let first = entry_field(rola, dir, "a.psd", "version").expect("the first version");

    for (content, message) in [("two", "second"), ("three", "third")] {
        fs::write(dir.join("a.psd"), content).expect("a reading of the file");
        let ran = rola.run(
            dir,
            &["track", "a.psd", "--message", message, "--no-editor"],
        );
        checked.exits("the file is recorded again", &ran, 0);
    }

    // Two operations at once, the newest first.
    let ran = rola.run(dir, &["undo", "2"]);
    checked.exits("two operations are undone", &ran, 0);
    checked.stdout_has(
        "the run says how many were undone",
        &ran,
        "Undid 2 operation(s)",
    );
    checked.wants(
        "the entry is back at the version it held",
        entry_field(rola, dir, "a.psd", "version").as_deref() == Some(first.as_str()),
        &said(&ran),
    );
    checked.wants(
        "the file holds the content of that version",
        fs::read_to_string(dir.join("a.psd")).is_ok_and(|it| it == "one"),
        &said(&ran),
    );

    // The recording itself, which takes the entry away and leaves the work where it is.
    let ran = rola.run(dir, &["undo"]);
    checked.exits("the first recording is undone", &ran, 0);
    checked.stdout_has("the undo names the command", &ran, "Undid `track`");
    checked.wants(
        "the entry is gone",
        entry_field(rola, dir, "a.psd", "uuid").is_none(),
        &said(&ran),
    );
    checked.wants(
        "the file is left where it was",
        fs::read_to_string(dir.join("a.psd")).is_ok_and(|it| it == "one"),
        &said(&ran),
    );

    let ran = rola.run(dir, &["undo"]);
    checked.exits("an empty stack is refused", &ran, 249);
    checked.stderr_has("the refusal says there is nothing", &ran, "no operation");

    // A file that changed after the recording is refused, and `--force` writes over it.
    fs::write(dir.join("b.psd"), "bee").expect("a file to record");
    let ran = rola.run(dir, &["track", "b.psd", "--message", "bee", "--no-editor"]);
    checked.exits("a second file is recorded", &ran, 0);
    fs::write(dir.join("b.psd"), "second").expect("a second reading to record");
    let ran = rola.run(
        dir,
        &["track", "b.psd", "--message", "second", "--no-editor"],
    );
    checked.exits("the second file is recorded again", &ran, 0);
    fs::write(dir.join("b.psd"), "changed").expect("the file changed after the recording");

    let ran = rola.run(dir, &["undo"]);
    checked.exits("a changed file is refused", &ran, 249);
    checked.stderr_has("the refusal names the file", &ran, "b.psd");

    let ran = rola.run(dir, &["undo", "--force"]);
    checked.exits("a forced undo writes over the file", &ran, 0);
    checked.wants(
        "the file is what the version before it holds",
        fs::read_to_string(dir.join("b.psd")).is_ok_and(|it| it == "bee"),
        &said(&ran),
    );

    // `--soft` moves only the record: the work on disk is as it was left.
    let before_soft =
        entry_field(rola, dir, "b.psd", "version").expect("the version before the soft undo");
    fs::write(dir.join("b.psd"), "second").expect("a reading to record");
    let ran = rola.run(
        dir,
        &["track", "b.psd", "--message", "second", "--no-editor"],
    );
    checked.exits("the file is recorded again", &ran, 0);
    fs::write(dir.join("b.psd"), "third").expect("an unrecorded change");

    let ran = rola.run(dir, &["undo", "--soft"]);
    checked.exits("a soft undo moves only the record", &ran, 0);
    checked.wants(
        "the work on disk is left as it is",
        fs::read_to_string(dir.join("b.psd")).is_ok_and(|it| it == "third"),
        &said(&ran),
    );
    checked.wants(
        "the record is moved back all the same",
        entry_field(rola, dir, "b.psd", "version").as_deref() == Some(before_soft.as_str()),
        &said(&ran),
    );

    // The work written by an undo is what the next reading compares against, so a change made
    // after one is recorded rather than reported as nothing to record.
    fs::write(dir.join("b.psd"), "fourth").expect("a change after an undo");
    let ran = rola.run(
        dir,
        &["track", "b.psd", "--message", "fourth", "--no-editor"],
    );
    checked.exits("a change after an undo is recorded", &ran, 0);
    checked.stdout_has("the recording is summarised", &ran, "entries recorded");
    checked.wants(
        "the entry records a new version",
        entry_field(rola, dir, "b.psd", "version").as_deref() != Some(before_soft.as_str()),
        &said(&ran),
    );

    // A cut is undone: the path goes back to the Uuid and the version it had.
    fs::write(dir.join("c.psd"), "one").expect("a file to cut");
    let ran = rola.run(
        dir,
        &["track", "c.psd", "--message", "first", "--no-editor"],
    );
    checked.exits("a file is recorded to cut", &ran, 0);
    fs::write(dir.join("c.psd"), "two").expect("a second reading");
    let ran = rola.run(
        dir,
        &["track", "c.psd", "--message", "second", "--no-editor"],
    );
    checked.exits("the file is recorded twice", &ran, 0);

    fs::write(dir.join(".rola/layout/TRACK"), "vault\n").expect("the tracked Vault");
    copy_into(
        &dir.join(".rola/layout"),
        &dir.join(".rola/cache/readonly-layouts/vault/truth"),
    );

    fs::write(dir.join("c.psd"), "three").expect("a third reading");
    let ran = rola.run(
        dir,
        &["track", "c.psd", "--message", "third", "--no-editor"],
    );
    checked.exits("the file is recorded past the origin", &ran, 0);

    let uuid = entry_field(rola, dir, "c.psd", "uuid").expect("the entry before the cut");
    let version = entry_field(rola, dir, "c.psd", "version").expect("the version before the cut");

    let ran = rola.run(dir, &["cut", "c.psd"]);
    checked.exits("the history is cut", &ran, 0);
    checked.wants(
        "the cut records a new Uuid",
        entry_field(rola, dir, "c.psd", "uuid").as_deref() != Some(uuid.as_str()),
        &said(&ran),
    );

    let ran = rola.run(dir, &["undo"]);
    checked.exits("the cut is undone", &ran, 0);
    checked.wants(
        "the path records the Uuid it had",
        entry_field(rola, dir, "c.psd", "uuid").as_deref() == Some(uuid.as_str()),
        &said(&ran),
    );
    checked.wants(
        "the path records the version it had",
        entry_field(rola, dir, "c.psd", "version").as_deref() == Some(version.as_str()),
        &said(&ran),
    );
}

/// An editor command that copies the file it is given beside it, for a run that must not edit.
fn editor_that_copies(dir: &Path) -> String {
    if cfg!(windows) {
        let path = dir.join("editor.bat");
        fs::write(&path, "@echo off\r\ncopy \"%1\" \"%1.copy\" >nul\r\n").expect("an editor");

        format!("cmd /c {}", path.display())
    } else {
        let path = dir.join("editor.sh");
        fs::write(&path, "#!/bin/sh\ncp \"$1\" \"$1.copy\"\n").expect("an editor");

        format!("sh {}", path.display())
    }
}

/// The number of version rows a sheet draws, between `>>> LOCAL` and the anchor marker.
fn rows_of(sheet: &str) -> usize {
    sheet
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with(">>>"))
        .count()
}

/// Whether nothing waits under the directory plans are kept in.
fn no_plan(dir: &Path) -> bool {
    !dir.exists() || fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_none())
}

/// Changing the `Uuid` a path records, and giving it a new one.
///
/// The fixture is the shape these commands need: a Workspace with an account, a file recorded twice
/// so its entry has a chain, another file on a chain of its own, and the copy of a Vault's Layout a
/// fetch would leave, which is what a `--change-upstream` word naming an entry upstream is read
/// from, without a Vault being served.
fn uuid_switch(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made to change Uuids in", &ran, 0);

    let ran = rola.run(dir, &["account", "bob"]);
    checked.exits("the work acts as an account that is installed", &ran, 0);

    fs::write(dir.join("a.txt"), "one").expect("a file to record");
    let ran = rola.run(
        dir,
        &["track", "a.txt", "--message", "first", "--no-editor"],
    );
    checked.exits("a file is recorded", &ran, 0);

    fs::write(dir.join("a.txt"), "two").expect("the second reading of the file");
    let ran = rola.run(
        dir,
        &["track", "a.txt", "--message", "second", "--no-editor"],
    );
    checked.exits("the file is recorded again", &ran, 0);

    fs::write(dir.join("b.txt"), "bee").expect("a file on a chain of its own");
    let ran = rola.run(
        dir,
        &["track", "b.txt", "--message", "other", "--no-editor"],
    );
    checked.exits("a second file is recorded", &ran, 0);

    let a = entry_field(rola, dir, "a.txt", "uuid").expect("the entry the file records");
    let top = entry_field(rola, dir, "a.txt", "version").expect("the version the entry records");
    let b = entry_field(rola, dir, "b.txt", "uuid").expect("the entry the other file records");

    // The version under the top one, which is what a first `retrack` reaches and what an entry made
    // by hand is put at.
    let ran = rola.run(dir, &["retrack", "a.txt"]);
    checked.exits("the file is taken back one version", &ran, 0);
    checked.stdout_has(
        "the back message says it moved back",
        &ran,
        "1 version back",
    );
    checked.wants(
        "the retrack is recorded in the journal",
        logged(dir, "retrack"),
        &said(&ran),
    );
    let bottom = entry_field(rola, dir, "a.txt", "version").expect("the version it went back to");

    let ran = rola.run(dir, &["--lang", "zh-CN", "retrack", "a.txt", &top]);
    checked.exits("the file is put back at the version it was at", &ran, 0);
    checked.wants(
        "the forward message says 重追踪到",
        ran.stdout.contains("重追踪到"),
        &said(&ran),
    );
    checked.wants(
        "the forward message names the version and the distance",
        ran.stdout.contains("所在版本 #1") && ran.stdout.contains("前进 1 个版本"),
        &said(&ran),
    );
    checked.wants(
        "the forward message no longer says 已回退至",
        !ran.stdout.contains("已回退至"),
        &said(&ran),
    );

    // A fork records a fresh `Uuid` for what the path records now, and leaves the file alone.
    let ran = rola.run(dir, &["--json", "retrack", "a.txt", "--fork"]);
    checked.exits("a file's entry is forked", &ran, 0);
    checked.wants(
        "a fork answers with the two Uuids and the version",
        json(&ran).is_some_and(|value| {
            value.get("from").and_then(JsonValue::as_str) == Some(a.as_str())
                && value
                    .get("to")
                    .and_then(JsonValue::as_str)
                    .is_some_and(|to| to != a)
                && value.get("version").and_then(JsonValue::as_str) == Some(top.as_str())
                && value.get("forked") == Some(&JsonValue::Bool(true))
                && value.get("switched") == Some(&JsonValue::Bool(false))
                && value.get("changed") == Some(&JsonValue::Bool(true))
                && value.get("previous_number") == Some(&JsonValue::Null)
                && value.get("on_chain") == Some(&JsonValue::Bool(false))
        }),
        &said(&ran),
    );
    let forked = entry_field(rola, dir, "a.txt", "uuid").expect("the entry the fork records");
    checked.wants(
        "the path records the new Uuid at the version it was at",
        forked != a && entry_field(rola, dir, "a.txt", "version").as_deref() == Some(top.as_str()),
        &said(&ran),
    );
    checked.wants(
        "the file on disk is what it held",
        fs::read_to_string(dir.join("a.txt")).is_ok_and(|it| it == "two"),
        &said(&ran),
    );
    checked.wants(
        "the Uuid that was recorded is gone from the Layout",
        !entry_named(rola, dir, &a),
        &said(&ran),
    );

    // What the command writes is the Layout and nothing else: the file still holds what it held.
    let ran = rola.run(dir, &["layout", "path", "new-uuid", "a.txt"]);
    checked.exits("a path's entry is given a new Uuid", &ran, 0);
    let renewed = entry_field(rola, dir, "a.txt", "uuid").expect("the entry it records now");
    checked.wants(
        "the renewed Uuid is another one, at the version it recorded",
        renewed != forked
            && entry_field(rola, dir, "a.txt", "version").as_deref() == Some(top.as_str()),
        &said(&ran),
    );
    checked.wants(
        "the file was not touched",
        fs::read_to_string(dir.join("a.txt")).is_ok_and(|it| it == "two"),
        &said(&ran),
    );

    // A path is given to an entry that holds no path yet, and holds what that entry holds.
    let made = "00000000-0000-0000-0000-0000000000c3";
    let ran = rola.run(dir, &["layout", "entry", "create", made, &bottom]);
    checked.exits("an entry is made by hand to give the path", &ran, 0);
    let ran = rola.run(dir, &["layout", "path", "change-uuid", "a.txt", made]);
    checked.exits("the path is made to name that entry", &ran, 0);
    checked.wants(
        "the path names the entry, at the version it holds",
        entry_field(rola, dir, "a.txt", "uuid").as_deref() == Some(made)
            && entry_field(rola, dir, "a.txt", "version").as_deref() == Some(bottom.as_str()),
        &said(&ran),
    );

    let ran = rola.run(dir, &["layout", "path", "change-uuid", "a.txt", made]);
    checked.exits("a path already naming the entry is refused", &ran, 191);

    let ran = rola.run(dir, &["retrack", "a.txt", made]);
    checked.exits(
        "recording the entry the path records already is refused",
        &ran,
        251,
    );
    checked.stderr_has(
        "the refusal says the entry is the one it records",
        &ran,
        "already records",
    );

    let ran = rola.run(dir, &["layout", "path", "change-uuid", "a.txt", &b]);
    checked.exits("an entry another path names is refused", &ran, 10);

    let ran = rola.run(dir, &["layout", "path", "change-uuid", "none.txt", made]);
    checked.exits("a path the Layout does not name is refused", &ran, 11);

    let ran = rola.run(
        dir,
        &[
            "layout",
            "path",
            "new-uuid",
            "a.txt",
            "--layout",
            "truth@origin",
        ],
    );
    checked.exits(
        "a name no Layout goes by is not a Layout to change",
        &ran,
        11,
    );

    // What a target refuses before anything is read: an entry another path records, an entry nothing
    // holds, and a fork given a target as well.
    let ran = rola.run(dir, &["retrack", "a.txt", &b]);
    checked.exits("an entry another path records is refused", &ran, 251);
    checked.stderr_has("the refusal names the path that records it", &ran, "b.txt");

    let ran = rola.run(
        dir,
        &["retrack", "a.txt", "00000000-0000-0000-0000-00000000dead"],
    );
    checked.exits("an entry nothing holds is refused", &ran, 251);

    let ran = rola.run(dir, &["retrack", "a.txt", "--fork", &top]);
    checked.exits("a fork and a target are refused together", &ran, 251);
    checked.stderr_has("the refusal names the fork", &ran, "--fork");

    // A step count is a word of the command line, and one written with a dash is read as a flag: the
    // run that wrote it is told the spelling that reads.
    let ran = rola.run(dir, &["retrack", "a.txt", "-1"]);
    checked.exits("a step count written with a dash is refused", &ran, 251);
    checked.stderr_has("the refusal names the spelling that reads", &ran, "~1");

    let ran = rola.run(dir, &["retrack", "a.txt", "art/none.psd"]);
    checked.exits(
        "a path of a Vault's Layout needs a Vault tracked",
        &ran,
        251,
    );
    checked.stderr_has(
        "the refusal says no Vault is tracked",
        &ran,
        "tracks no Vault",
    );

    // The copy of a Vault's Layout a `layout fetch` leaves, written where a reader looks for it. The
    // `TRACK` file is written directly rather than by `layout set-track`, since what is checked here
    // is read from the copy alone and no Vault is served.
    fs::write(dir.join(".rola/layout/TRACK"), "vault\n").expect("the tracked Vault");
    copy_into(
        &dir.join(".rola/layout"),
        &dir.join(".rola/cache/readonly-layouts/vault/truth"),
    );

    // A Vault's name is no longer a target: what names an entry is a `Uuid` or a path of the Vault's
    // Layout, and a word that is neither is looked for as a path of that Layout.
    let ran = rola.run(dir, &["retrack", "a.txt", "origin"]);
    checked.exits("a Vault's name is not a target", &ran, 251);
    checked.stderr_has(
        "the refusal reads it as a path of the Vault's Layout",
        &ran,
        "names no path",
    );

    // The Uuid the copy names is one this Layout holds at no path, and it records what the copy
    // records: the Uuid form is read from the copy without the Vault being reached for.
    let ran = rola.run(dir, &["retrack", "a.txt", "--fork"]);
    checked.exits("the path's entry is forked away from the copy's", &ran, 0);
    let ran = rola.run(dir, &["retrack", "a.txt", made]);
    checked.exits("an entry the copy holds is recorded", &ran, 0);
    checked.wants(
        "the path records the copy's entry at the version the copy records",
        entry_field(rola, dir, "a.txt", "uuid").as_deref() == Some(made)
            && entry_field(rola, dir, "a.txt", "version").as_deref() == Some(bottom.as_str()),
        &said(&ran),
    );

    // Another chain is a jump, which a retrack makes by default: the content is switched and the
    // path records the entry the target names.
    let ran = rola.run(dir, &["retrack", "b.txt", "--fork"]);
    checked.exits(
        "the other file's entry is forked away from the copy's",
        &ran,
        0,
    );
    let ran = rola.run(dir, &["retrack", "a.txt", "b.txt"]);
    checked.exits(
        "a version on another chain is jumped to by default",
        &ran,
        0,
    );
    checked.wants(
        "the content is the version the copy records, and the file names its entry",
        fs::read_to_string(dir.join("a.txt")).is_ok_and(|it| it == "bee")
            && entry_field(rola, dir, "a.txt", "uuid").as_deref() == Some(b.as_str()),
        &said(&ran),
    );

    // A run that does not want the jump says so, and is told what refusing it came to.
    let ran = rola.run(dir, &["retrack", "a.txt", made, "--deny-jump"]);
    checked.exits(
        "a version on another chain is refused when the jump is denied",
        &ran,
        251,
    );
    checked.stderr_has("the refusal names the way past it", &ran, "--deny-jump");

    // A copy that is not here is not read, and a run that may not fetch is refused rather than
    // answered with an entry it never saw.
    fs::remove_dir_all(dir.join(".rola/cache")).expect("the copy taken away");
    let ran = rola.run(dir, &["retrack", "a.txt", "b.txt", "--offline"]);
    checked.exits(
        "a copy that is not here and may not be fetched is refused",
        &ran,
        252,
    );

    // An entry whose version is ahead of the one a file records has that version's content written
    // over the file without being forced: what decides whether the file may be written is the file's
    // own state, not the flag. A file holding changes that were never recorded is still what
    // `--force` is for, and `--only-index` still keeps the content where it is.
    fs::write(dir.join("c.txt"), "c-one").expect("a file on a chain of its own");
    let ran = rola.run(
        dir,
        &["track", "c.txt", "--message", "c first", "--no-editor"],
    );
    checked.exits("a third file is recorded", &ran, 0);
    let cv1 = entry_field(rola, dir, "c.txt", "version").expect("its first version");
    fs::write(dir.join("c.txt"), "c-two").expect("its second reading");
    let ran = rola.run(
        dir,
        &["track", "c.txt", "--message", "c second", "--no-editor"],
    );
    checked.exits("the third file is recorded again", &ran, 0);
    let cv2 = entry_field(rola, dir, "c.txt", "version").expect("its second version");

    let ahead = "00000000-0000-0000-0000-0000000000c4";
    let ran = rola.run(dir, &["layout", "entry", "create", ahead, &cv2]);
    checked.exits("an entry at the newer version is made", &ran, 0);
    let ran = rola.run(dir, &["retrack", "c.txt"]);
    checked.exits("the third file is taken back one version", &ran, 0);
    checked.wants(
        "the third file records its first version again",
        entry_field(rola, dir, "c.txt", "version").as_deref() == Some(cv1.as_str()),
        &said(&ran),
    );

    let ran = rola.run(dir, &["retrack", "c.txt", ahead]);
    checked.exits(
        "a version ahead of the file's record is written without --force",
        &ran,
        0,
    );
    checked.wants(
        "the content of the version recorded is what the file holds",
        fs::read_to_string(dir.join("c.txt")).is_ok_and(|it| it == "c-two")
            && entry_field(rola, dir, "c.txt", "uuid").as_deref() == Some(ahead)
            && entry_field(rola, dir, "c.txt", "version").as_deref() == Some(cv2.as_str()),
        &said(&ran),
    );

    let ran = rola.run(dir, &["retrack", "c.txt"]);
    checked.exits("the third file is taken back again", &ran, 0);
    fs::write(dir.join("c.txt"), "c-dirty").expect("a change nobody recorded");
    let forced = "00000000-0000-0000-0000-0000000000c5";
    let ran = rola.run(dir, &["layout", "entry", "create", forced, &cv2]);
    checked.exits("another entry at the newer version is made", &ran, 0);
    let ran = rola.run(dir, &["retrack", "c.txt", forced]);
    checked.exits(
        "a file with unrecorded changes still needs --force",
        &ran,
        253,
    );
    checked.stderr_has("the refusal names the way past it", &ran, "--force");

    let ran = rola.run(dir, &["retrack", "c.txt", forced, "--force"]);
    checked.exits("--force writes over them", &ran, 0);
    checked.wants(
        "the content of the version recorded is what the file holds",
        fs::read_to_string(dir.join("c.txt")).is_ok_and(|it| it == "c-two"),
        &said(&ran),
    );

    // The record alone, with the file left where it is.
    let ran = rola.run(dir, &["retrack", "c.txt"]);
    checked.exits(
        "the third file is taken back for the record-only switch",
        &ran,
        0,
    );
    let held = "00000000-0000-0000-0000-0000000000c6";
    let ran = rola.run(dir, &["layout", "entry", "create", held, &cv2]);
    checked.exits("a third entry at the newer version is made", &ran, 0);
    let before = fs::read_to_string(dir.join("c.txt")).unwrap_or_default();
    let ran = rola.run(dir, &["retrack", "c.txt", held, "--only-index"]);
    checked.exits(
        "--only-index records the entry and leaves the file",
        &ran,
        0,
    );
    checked.wants(
        "the record names the entry and the file still holds what it held",
        entry_field(rola, dir, "c.txt", "uuid").as_deref() == Some(held)
            && fs::read_to_string(dir.join("c.txt")).is_ok_and(|it| it == before),
        &said(&ran),
    );
}

/// Copies a directory and everything under it, which is the shape a fetched Layout is laid down in.
fn copy_into(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("the copy's own directory");

    for entry in fs::read_dir(from).expect("the directory to copy") {
        let entry = entry.expect("an entry of it");
        let under = to.join(entry.file_name());

        if entry.file_type().expect("what it is").is_dir() {
            copy_into(&entry.path(), &under);
        } else {
            fs::copy(entry.path(), under).expect("a copied file");
        }
    }
}

/// A directory in the cache is not a fetched copy.
///
/// A fetch that failed part of the way through used to leave an empty directory where the copy had
/// been, and every reader opened it as a Layout holding nothing: `layout entries --remote` printed
/// an empty list and exited 0, which reads as "the Vault's Layout is empty" rather than "nothing was
/// fetched". What is checked is that a directory with none of the Layout's own files in it is
/// refused as nothing fetched, and that reading it made nothing in it.
fn empty_cache(rola: &Rola, dir: &Path, checked: &mut Checked) {
    let ran = rola.run(dir, &["init"]);
    checked.exits("a Workspace is made where the cache is read", &ran, 0);

    // `--remote` reads the Vault the Layout being worked in tracks, so that is the Vault whose copy
    // the cache has to hold. Binding names it without reaching it, which is all a read needs.
    let ran = rola.run(dir, &["vault", "bind", "vault", "rola://127.0.0.1:1/vault"]);
    checked.exits("the Vault is bound", &ran, 0);
    let ran = rola.run(dir, &["layout", "set-track", "vault"]);
    checked.exits("the Layout tracks the Vault", &ran, 0);

    // The shape a fetch that was cut short leaves: the copy's own directory, and nothing in it.
    let cache = dir.join(".rola/cache/readonly-layouts/vault/truth");
    fs::create_dir_all(&cache).expect("an empty cache directory");

    let ran = rola.run(dir, &["layout", "entries", "--remote"]);
    checked.exits("a directory with no Layout in it is not a copy", &ran, 192);
    checked.stderr_has(
        "the run says the copy was not fetched",
        &ran,
        "has not been fetched",
    );
    checked.stderr_has(
        "the way out names the Vault to fetch",
        &ran,
        "rola fetch vault",
    );
    checked.wants(
        "reading it made nothing in it",
        fs::read_dir(&cache)
            .expect("the cache directory")
            .next()
            .is_none(),
        &said(&ran),
    );

    // A copy a fetch got part of the way through is no more a copy than an empty one: what is there of the
    // Layout is not all of it, and a Layout opened from it would hold some of what the Vault holds and none of
    // the rest, which is worse than saying nothing was fetched.
    fs::write(cache.join("log-0"), "half\n").expect("part of a copy");
    let ran = rola.run(dir, &["layout", "entries", "--remote"]);
    checked.exits("a half-written copy is not a copy either", &ran, 192);
}

/// A command that runs `rola`, working in `dir` and keeping the user's files in the sandbox.
struct Rola {
    /// Where the user's own files are looked for.
    home: PathBuf,
    /// Where the program keeps what it keeps for the user.
    data: PathBuf,
    /// Where the keys named by `ROLA_HOME` are looked for.
    rola_home: PathBuf,
}

impl Rola {
    /// A command that runs the built `rola` in `dir`, with nothing of the machine's in reach.
    fn command(&self, dir: &Path, args: &[&str]) -> Command {
        let mut command = command("rola");

        command
            .current_dir(dir)
            .env("HOME", &self.home)
            .env("XDG_DATA_HOME", &self.data)
            .env("ROLA_DATA_HOME", &self.data)
            .env("ROLA_HOME", &self.rola_home)
            // The language is pinned, so that what a check reads back does not depend on the
            // machine it runs on. A check about the language names its own.
            .env("ROLA_LANG", EN)
            .env("APP_LANG", EN)
            .env("LANG", EN)
            .env("LC_ALL", EN)
            .args(args);

        command
    }

    /// Runs the program in `dir` and collects what it did.
    fn run(&self, dir: &Path, args: &[&str]) -> Ran {
        run(&mut self.command(dir, args))
    }
}

/// The path as the argument a command is given.
fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Whether what a run said names `path`, however that platform spells a separator.
///
/// A place is written the way the program's path types write one, `/`, and an argument is
/// written the way the machine writes one, so the two are the same place spelled twice. A check
/// that compared the spellings rather than the place would fail on Windows for that alone.
fn names(said: &str, path: &Path) -> bool {
    said.replace('\\', "/")
        .contains(&text(path).replace('\\', "/"))
}

/// What a run printed, read as JSON, when it printed JSON at all.
fn json(ran: &Ran) -> Option<serde_json::Value> {
    serde_json::from_str(ran.stdout.trim()).ok()
}

/// What a run printed, one record a line, when it printed JSON at all.
fn jsonl(ran: &Ran) -> Vec<serde_json::Value> {
    ran.stdout
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| serde_json::from_str(line.trim()).ok())
        .collect()
}

/// The listing's item for the Layout named `name`.
fn layout_of<'a>(value: &'a serde_json::Value, name: &str) -> Option<&'a serde_json::Value> {
    value
        .get("layouts")?
        .as_array()?
        .iter()
        .find(|item| item.get("name").and_then(serde_json::Value::as_str) == Some(name))
}

/// What a run did, said the way a check that failed wants to be read.
fn said(ran: &Ran) -> String {
    format!(
        "ended with {:?}; stdout {:?}; stderr {:?}",
        ran.code,
        ran.stdout.trim(),
        ran.stderr.trim()
    )
}

/// What was asked of the program, and which of the questions were not answered as they should be.
#[derive(Default)]
struct Checked {
    /// How many questions were asked.
    asked: usize,
    /// Which of them were answered with something other than what was wanted.
    wrong: Vec<String>,
}

impl Checked {
    /// Counts a question, and records it as wrong when it was not answered as it should be.
    fn wants(&mut self, question: &str, ok: bool, why: &str) {
        self.asked += 1;

        if !ok {
            self.wrong.push(format!("{question}, {why}"));
        }
    }

    /// Asks for a run to have ended with `code`.
    fn exits(&mut self, question: &str, ran: &Ran, code: i32) {
        self.wants(question, ran.code == Some(code), &said(ran));
    }

    /// Asks for what a run printed on standard output to have said `needle`.
    fn stdout_has(&mut self, question: &str, ran: &Ran, needle: &str) {
        self.wants(question, ran.stdout.contains(needle), &said(ran));
    }

    /// Asks for what a run printed on standard error to have said `needle`.
    fn stderr_has(&mut self, question: &str, ran: &Ran, needle: &str) {
        self.wants(question, ran.stderr.contains(needle), &said(ran));
    }

    /// Asks for a run to have printed nothing on standard output.
    fn stdout_empty(&mut self, question: &str, ran: &Ran) {
        self.wants(question, ran.stdout.trim().is_empty(), &said(ran));
    }

    /// Says what was asked and what was wrong with the answers, and ends the program on them.
    fn report(self) {
        for said in &self.wrong {
            eprintln!("FAIL: {said}");
        }

        if self.wrong.is_empty() {
            println!(
                "{} questions, every one answered as it should be",
                self.asked
            );
            return;
        }

        eprintln!(
            "{} of {} answered as they should not",
            self.wrong.len(),
            self.asked
        );
        std::process::exit(1);
    }
}
