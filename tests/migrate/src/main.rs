//! `migrate`: what `rola migrate tree-bumper` does to a Workspace an earlier version wrote.
//!
//! A program rather than a set of tests cargo runs, because what it does is what a person does with
//! a terminal: take a Workspace recorded by the version before nodes, say what would move, move it,
//! and read the work back.
//!
//! The Workspace under `fixtures/old-tree-workspace` was written by the program of that version, not
//! by this one: it was made with `rola init`, `rola tree init models`, `rola tree add models` and
//! `rola track models --message first --no-editor` at commit `ef8bd4d`, the one before the tree
//! became nodes. The flat structure it holds is the shape this build refuses and this tool reads,
//! which is the whole of what the migration is measured against.
//!
//! The hashes below are the fixture's own, and they are written down rather than worked out: a
//! conversion that moved a content key would be one that lost work, and a check that computed the
//! key from the same tree it is checking would not notice.

use std::fs;
use std::path::Path;
use std::process::Command;

use rorolala_utils_sandbox::{Guard, Ran, command, run};

/// The Version the fixture's tree entry names, written by the flat structure.
const OLD_TIP: &str = "d1eb948480284c9bd53aad79d3c6fac4bb9bf3f217cbb677359d918a2ae4ba6d";

/// The Version the entry names once the chain is rebuilt: the same history, in nodes.
const NEW_TIP: &str = "0850bb96e0eed5228654773c45d3ca46bcdeaa3574058f2db00d866a709352ff";

/// The flat structure the fixture's Version names, which the migration reads and keeps.
const OLD_TREE: &str = "4823a18a9a65428f46feae3245719d49331aa7af378c0c84ff942da40ff35f2a";

/// The root node the rebuilt Version names.
const NEW_ROOT: &str = "2a1864fc77d9b6d31699ca0ff56081ba5dfeea6b1bbc5ab37f1ed5ad74c64c7e";

/// The content each path of the fixture's tree holds.
const CONTENT: [(&str, &str); 3] = [
    (
        "hero.psd",
        "d1efdc97b0b64f45f813f0698b0f3e83e471381ac5d0f4c019ee0ca60ac83a67",
    ),
    (
        "rig/arm.ma",
        "d69635e91a251712bbb2046f9e39bed4b10cf534c367a8cb4efbbaf6e3d5a047",
    ),
    (
        "villain.psd",
        "4bc71c1effc74183126389998593cac020a4bfd3011955e7df7f211f2f3a1a14",
    ),
];

fn main() {
    let sandbox = Guard::new("migrate");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/old-tree-workspace");
    let workspace = sandbox.join("ws");
    let plain = sandbox.join("plain");

    copy(&fixture, &workspace);
    fs::create_dir_all(&plain).expect("a directory that is not a place");

    let mut checked = Checked::default();

    // The tree is the old shape, so a reading of the Layout stops at the baseline it cannot read.
    let ran = rola(&sandbox, &workspace, &["status"]);
    checked.exits("a Workspace written before nodes does not read", &ran, 190);

    // A dry run says what would move and writes nothing: the baseline still names the old Version,
    // and the old object is still the one the entry points at.
    let ran = rola(
        &sandbox,
        &workspace,
        &["migrate", "tree-bumper", "--dry-run"],
    );
    checked.exits("a dry run succeeds", &ran, 0);
    checked.stdout_has("the entry to move is named", &ran, "models");
    checked.stdout_has("the old Version is named", &ran, OLD_TIP);
    checked.stdout_has("the new Version is named", &ran, NEW_TIP);
    checked.stdout_has(
        "what would move is counted",
        &ran,
        "Tree entries to migrate: 1.",
    );
    checked.wants(
        "a dry run writes no baseline",
        held(&workspace.join("models/.rola-tree/base/version")).as_deref() == Some(OLD_TIP),
        &said(&ran),
    );

    // The migration itself: the entry moves, the baseline moves with it, and the flat structure is
    // kept rather than taken away.
    let ran = rola(&sandbox, &workspace, &["migrate", "tree-bumper"]);
    checked.exits("the migration succeeds", &ran, 0);
    checked.stdout_has("the entry is named with both Versions", &ran, OLD_TIP);
    checked.stdout_has(
        "what moved is counted",
        &ran,
        "Tree entries migrated: 1. Baselines moved: 1. Staged trees converted: 0. Versions rebuilt: 1.",
    );
    let baseline = record(&workspace.join("models/.rola-tree/base/record"));
    checked.wants(
        "the baseline names the rebuilt Version",
        baseline.as_ref().is_some_and(|(version, _)| version == NEW_TIP),
        &said(&ran),
    );
    checked.wants(
        "the baseline names the root node",
        baseline.as_ref().is_some_and(|(_, root)| root == NEW_ROOT),
        &said(&ran),
    );
    checked.wants(
        "the flat structure is kept",
        workspace
            .join(".rola/storage/obj")
            .join(&OLD_TREE[..2])
            .join(&OLD_TREE[2..4])
            .join(OLD_TREE)
            .is_file(),
        &said(&ran),
    );
    checked.wants(
        "the nodes are written where trees are kept",
        workspace
            .join(".rola/storage/tree-index")
            .join(&NEW_ROOT[..2])
            .join(&NEW_ROOT[2..4])
            .join(NEW_ROOT)
            .is_file(),
        &said(&ran),
    );

    // What the migration was for: the Workspace reads again, and the tree holds the work it held.
    let ran = rola(&sandbox, &workspace, &["status"]);
    checked.exits("the migrated Workspace reads", &ran, 0);
    checked.stdout_has(
        "the work it holds is recorded",
        &ran,
        "Your workspace has nothing unrecorded",
    );

    let ran = rola(
        &sandbox,
        &workspace,
        &[
            "tree",
            "ls-tree",
            "models",
            "--format",
            "{{ entries.storage }} {{ entries.path }}",
        ],
    );
    checked.exits("the tree is listed", &ran, 0);
    for (path, key) in CONTENT {
        checked.stdout_has(
            &format!("`{path}` keeps the content it held"),
            &ran,
            &format!("{key} {path}"),
        );
    }

    // A second run finds nothing to do, which is what makes a migration that was interrupted
    // finishable by making it again.
    let ran = rola(&sandbox, &workspace, &["migrate", "tree-bumper"]);
    checked.exits("a second migration succeeds", &ran, 0);
    checked.stdout_has(
        "a second migration finds nothing",
        &ran,
        "Nothing to migrate",
    );

    // A Vault keeps the same Layout, index and store, and no work at all: the same fixture laid out
    // as one proves the other half of the tool, the half with no baseline to move.
    let vault = sandbox.join("vault");
    make_vault(&fixture, &vault);

    let ran = rola(
        &sandbox,
        &plain,
        &["migrate", "tree-bumper", "--at", &text(&vault)],
    );
    checked.exits("a Vault is migrated by naming it", &ran, 0);
    checked.stdout_has(
        "a Vault's entry is moved and no baseline is",
        &ran,
        "Tree entries migrated: 1. Baselines moved: 0. Staged trees converted: 0. Versions rebuilt: 1.",
    );

    let ran = rola(
        &sandbox,
        &plain,
        &["migrate", "tree-bumper", "--at", &text(&vault)],
    );
    checked.exits("a second Vault migration succeeds", &ran, 0);
    checked.stdout_has(
        "a second Vault migration finds nothing",
        &ran,
        "Nothing to migrate",
    );

    // A tree with work staged and never recorded is read through the staged structure as well, so a
    // flat one is converted with the recorded tree. The staged bytes here are the fixture's own
    // recorded structure, which is what staging holds when nothing is staged past it.
    let staged = sandbox.join("staged");
    copy(&fixture, &staged);
    fs::create_dir_all(staged.join("models/.rola-tree/staging")).expect("the tree's staging area");
    fs::copy(
        staged.join("models/.rola-tree/base/tree"),
        staged.join("models/.rola-tree/staging/tree"),
    )
    .expect("a flat tree to stage");

    let ran = rola(&sandbox, &staged, &["migrate", "tree-bumper"]);
    checked.exits("a tree with staged work is migrated", &ran, 0);
    checked.stdout_has(
        "the staged tree is converted with it",
        &ran,
        "Staged trees converted: 1.",
    );

    let ran = rola(&sandbox, &staged, &["status"]);
    checked.exits("a migrated tree with staged work reads", &ran, 0);
    checked.stdout_has(
        "its staged work is still what was recorded",
        &ran,
        "Your workspace has nothing unrecorded",
    );

    // A directory that is no place is refused rather than guessed at.
    let ran = rola(
        &sandbox,
        &plain,
        &["migrate", "tree-bumper", "--at", &text(&plain)],
    );
    checked.exits("a directory that is no place is refused", &ran, 1);
    checked.stderr_has(
        "the refusal says what is missing",
        &ran,
        "neither a Workspace nor a Vault",
    );

    checked.report();
}

/// Runs `rola` in `dir`, with the language pinned and nothing of the machine's in reach.
fn rola(sandbox: &Guard, dir: &Path, args: &[&str]) -> Ran {
    let mut command: Command = command("rola");

    command
        .current_dir(dir)
        .env("HOME", sandbox.join("home"))
        .env("XDG_DATA_HOME", sandbox.join("data"))
        .env("ROLA_DATA_HOME", sandbox.join("data"))
        .env("ROLA_HOME", sandbox.join("home"))
        // The language is pinned, so what a check reads back does not depend on the machine.
        .env("ROLA_LANG", "en")
        .env("APP_LANG", "en")
        .env("LANG", "en")
        .env("LC_ALL", "en")
        .args(args);

    run(&mut command)
}

/// What a file holds, trimmed, when it is there.
fn held(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|text| text.trim().to_owned())
}

/// The Version and the root node key a tree's `base/record` holds, as the hex this file compares.
///
/// A record is the baseline this build keeps: the magic, the format version, the Layout version,
/// the root key, the structure's length and the header's checksum. Only the two keys are read here;
/// what the structure holds is checked through the tree itself.
fn record(at: &Path) -> Option<(String, String)> {
    let bytes = fs::read(at).ok()?;

    if !bytes.starts_with(b"RLBR") || bytes.get(4) != Some(&1) {
        return None;
    }

    Some((hex(bytes.get(5..37)?), hex(bytes.get(37..69)?)))
}

/// `bytes` as the lowercase hex the hashes in this file are written in.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Lays the Layout, index and store of a Workspace out as the Vault they also are.
///
/// A Vault keeps no work, so nothing beside the three directories is needed: `vault.toml` is what
/// makes the directory one, and everything it would say is defaulted.
fn make_vault(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("the Vault");
    fs::write(to.join("vault.toml"), "").expect("the Vault's configuration");

    for (source, name) in [
        (".rola/layout", "layout"),
        (".rola/index", "index"),
        (".rola/storage", "storage"),
    ] {
        copy(&from.join(source), &to.join(name));
    }
}

/// The path as the argument a command is given.
fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Copies `from` into `to`, the directory and everything under it.
fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("the destination");

    for entry in fs::read_dir(from).expect("the fixture") {
        let entry = entry.expect("a fixture entry");
        let source = entry.path();
        let target = to.join(entry.file_name());

        if entry
            .file_type()
            .expect("the kind of a fixture entry")
            .is_dir()
        {
            copy(&source, &target);
        } else {
            fs::copy(&source, &target).expect("a fixture file");
        }
    }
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

/// What was asked of the programs, and which of the questions were not answered as they should be.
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
