//! `tree`: what the `rola tree` commands do when someone runs them.
//!
//! A program rather than a set of tests cargo runs, because what it checks is a program a caller
//! meets: the built `rola`, started the way a terminal starts it, told things and read back. It
//! takes a Workspace through a tree's whole local life: making one, staging its work, recording
//! versions of it, reading them back, and staging a removal.
//!
//! Everything happens inside one sandbox, and the places the program keeps for the user are pointed
//! into it as well. The language is pinned to English, since what is read back is text.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use rorolala_utils_sandbox::{Guard, Ran, command, run};

/// The language every run is made in, so what is read back is a known text.
const EN: &str = "en";

fn main() {
    let sandbox = Guard::new("tree");

    let home = sandbox.join("home");
    let data = sandbox.join("data");
    let rola_home = sandbox.join("rola-home");
    let ws = sandbox.join("ws");

    for dir in [&home, &data, &rola_home, &ws] {
        fs::create_dir_all(dir).expect("a sandbox directory");
    }

    let rola = Rola {
        home,
        data,
        rola_home,
    };
    let mut checked = Checked::default();

    creation(&rola, &ws, &mut checked);
    lifecycle(&rola, &ws, &mut checked);
    reading(&rola, &ws, &mut checked);
    removal(&rola, &ws, &mut checked);
    retrack(&rola, &ws, &mut checked);
    conflicts(&rola, &ws, &mut checked);
    restore(&rola, &ws, &mut checked);
    file_restore(&rola, &ws, &mut checked);
    missing_tree(&rola, &ws, &mut checked);
    workspace_rows(&rola, &ws, &mut checked);
    mixed_track(&rola, &ws, &mut checked);
    desc_editor(&rola, &ws, &mut checked);
    reset_staging(&rola, &ws, &mut checked);
    refusals(&rola, &ws, &mut checked);
    ignore_rules(&rola, &ws, &mut checked);
    root_tree(&rola, &ws, &mut checked);
    tree_move(&rola, &ws, &mut checked);
    tree_removal(&rola, &ws, &mut checked);
    missing_tree_delete(&rola, &ws, &mut checked);
    tweaking(&rola, &ws, &mut checked);
    position_safety(&rola, &ws, &mut checked);

    checked.report();
}

/// A Workspace is made, and a tree is made of a directory under it.
fn creation(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let ran = rola.run(ws, &["init"]);
    checked.exits("a Workspace is made", &ran, 0);

    let ran = rola.run(ws, &["key", "generate", "--install", "alice"]);
    checked.exits("a key pair is made and installed", &ran, 0);

    let ran = rola.run(ws, &["account", "alice"]);
    checked.exits("the account is the one a run acts as", &ran, 0);

    fs::create_dir_all(ws.join("main").join("sub")).expect("a directory to make a tree of");
    fs::write(ws.join("main").join("a.psd"), b"hello").expect("a file in the tree");
    fs::write(ws.join("main").join("sub").join("b.psd"), b"world").expect("a file under it");

    let ran = rola.run(ws, &["tree", "status", "main"]);
    checked.exits("a directory that is not a tree is refused", &ran, 95);
    checked.stderr_has(
        "the refusal says the path is not inside a tree",
        &ran,
        "not inside a tree",
    );

    let ran = rola.run(ws, &["tree", "init", "main"]);
    checked.exits("a directory is made a tree", &ran, 0);
    checked.wants(
        "the tree has its own mark",
        ws.join("main").join(".rola-tree").is_dir(),
        "the mark is not there",
    );

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;

        let mark = ws.join("main").join(".rola-tree");
        let hidden = fs::metadata(&mark)
            .expect("the tree's mark")
            .file_attributes()
            & 0x2;

        checked.wants(
            "the tree's mark is hidden on Windows",
            hidden != 0,
            "the mark is not hidden",
        );
    }

    let ran = rola.run(ws, &["tree", "add", "main"]);
    checked.exits("the work of the tree is staged", &ran, 0);
    checked.stdout_has("what was staged is said", &ran, "added");
    checked.stdout_has("a file is named", &ran, "a.psd");

    let ran = rola.run(ws, &["tree", "status", "main"]);
    checked.exits("the tree's work is read", &ran, 0);
    checked.stdout_has(
        "what is staged is a part of the reading",
        &ran,
        "Staged, to be recorded (",
    );
    checked.stdout_has("the directory is staged as an entry", &ran, "sub");
}

/// The staged work is recorded, and the tree's whole life goes on in versions.
fn lifecycle(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let ran = rola.run(ws, &["track", "main", "--message", "first tree"]);
    checked.exits("the tree is recorded", &ran, 0);
    checked.stdout_has("the recording is summarised", &ran, "entries recorded");
    let first = layout_version(rola, ws);

    let ran = rola.run(ws, &["tree", "status", "main"]);
    checked.exits("the tree is read after recording", &ran, 0);
    checked.stdout_has(
        "a recorded tree with nothing staged is clean",
        &ran,
        "clean",
    );

    let ran = rola.run(ws, &["status", "main"]);
    checked.exits("a named tree is looked back from its version", &ran, 0);
    checked.stdout_has(
        "the chain draws what the version recorded",
        &ran,
        "first tree",
    );
    checked.wants(
        "a clean tree has no draft above the chain",
        !ran.stdout.contains("??"),
        "a draft is drawn for a clean tree",
    );

    let ran = rola.run(ws, &["tree", "ls-tree", "main"]);
    checked.exits("the recorded version is listed", &ran, 0);
    checked.stdout_has("a file of the version is listed", &ran, "a.psd");
    checked.stdout_has("a file under a directory is listed", &ran, "sub/b.psd");

    fs::write(ws.join("main").join("a.psd"), b"changed").expect("work changed after recording");

    let ran = rola.run(ws, &["tree", "status", "main"]);
    checked.exits("the change is read", &ran, 0);
    checked.stdout_has(
        "what is not staged is a part of the reading",
        &ran,
        "Not staged (",
    );
    checked.stdout_has("the change is a modification", &ran, "* a.psd");

    let ran = rola.run(ws.join("main").as_path(), &["tree", "diff-stat"]);
    checked.exits("the recorded version is compared with the work", &ran, 0);
    checked.stdout_has("the comparison names the changed path", &ran, "M a.psd");

    let ran = rola.run(
        ws.join("main").as_path(),
        &[
            "tree",
            "diff-stat",
            "--format",
            "{{ changes.status }}:{{ changes.path }}",
        ],
    );
    checked.exits("the comparison is drawn through a template", &ran, 0);
    checked.stdout_has("the template sees the change", &ran, "M:a.psd");

    let ran = rola.run(ws, &["status", "main"]);
    checked.exits("a named tree is looked back from its version", &ran, 0);
    checked.stdout_has(
        "the chain draws what the version recorded",
        &ran,
        "first tree",
    );
    checked.stdout_has(
        "an unrecorded change is a draft above the chain",
        &ran,
        "??",
    );
    checked.wants(
        "a named tree is not read as the tree's own status",
        !ran.stdout.contains("Not staged ("),
        "the named tree drew the tree's own reading",
    );

    let ran = rola.run(ws, &["status", "main/a.psd"]);
    checked.exits(
        "a file inside a tree is refused as a status target",
        &ran,
        94,
    );
    checked.stderr_has(
        "the refusal says the path is inside a tree",
        &ran,
        "inside a tree",
    );

    let ran = rola.run(
        ws.join("main").as_path(),
        &["tree", "diff-stat", "--staged"],
    );
    checked.exits("the staged structure is compared with the work", &ran, 0);
    checked.stdout_has("the staged comparison names the path", &ran, "M a.psd");

    let ran = rola.run(ws.join("main").as_path(), &["tree", "add", "."]);
    checked.exits("the change is staged from inside the tree", &ran, 0);

    let ran = rola.run(
        ws.join("main").as_path(),
        &["tree", "write-desc", "a longer body"],
    );
    checked.exits("a description is written without an editor", &ran, 0);

    let ran = rola.run(
        ws.join("main").as_path(),
        &["track", ".", "--message", "second tree"],
    );
    checked.exits("a tree is recorded from inside it", &ran, 0);

    if let (Some(first), Some(second)) = (first, layout_version(rola, ws)) {
        let ran = rola.run(ws, &["tree", "diff-stat", &first, &second]);
        checked.exits("two versions are compared", &ran, 0);
        checked.stdout_has("the comparison names the changed path", &ran, "M a.psd");
    } else {
        checked.wants(
            "two versions are compared",
            false,
            "the tree's versions could not be read",
        );
    }

    let ran = rola.run(ws.join("main").as_path(), &["tree", "cat-desc", "."]);
    checked.exits("the description is read", &ran, 0);
    checked.stdout_has("the description is what was written", &ran, "a longer body");

    let ran = rola.run(ws.join("main").as_path(), &["status"]);
    checked.exits("a run inside a tree reads the tree", &ran, 0);
    checked.stdout_has("the reading is the tree's", &ran, "Tree `main`");

    let ran = rola.run(ws, &["layout", "entries"]);
    checked.exits("the Layout is read", &ran, 0);
    checked.stdout_has("the tree is one entry rather than its files", &ran, "main");
}

/// What a version holds is read back, as lines and as data.
fn reading(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let ran = rola.run(ws, &["tree", "ls-tree", "main"]);
    checked.exits("the version is listed", &ran, 0);
    checked.stdout_has("a file is a blob", &ran, "100644 blob ");
    checked.stdout_has("a directory is a tree", &ran, "040000 tree -");

    let ran = rola.run(
        ws,
        &[
            "tree",
            "ls-tree",
            "main",
            "--format",
            "{{ entries.mode }}:{{ entries.path }}",
        ],
    );
    checked.exits("the listing is drawn through a template", &ran, 0);
    checked.stdout_has("the template sees the entry", &ran, "100644:a.psd");

    let ran = rola.run(ws, &["tree", "cat-desc", "main"]);
    checked.exits("the version's description is read from its root", &ran, 0);
    checked.stdout_has("the description is the one recorded", &ran, "a longer body");

    let ran = rola.run(
        ws,
        &[
            "vcs-index",
            "ls-variants",
            "--format",
            "{{ variants.hash }}",
        ],
    );
    let hashes: Vec<String> = ran
        .stdout
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|token| token.len() == 64)
        .map(str::to_owned)
        .collect();
    let mut read_from_variant = None;
    for hash in &hashes {
        let ran = rola.run(ws, &["tree", "cat-desc", hash]);
        if ran.stdout.contains("a longer body") {
            read_from_variant = Some(hash);

            break;
        }
    }
    checked.wants(
        "a variant hash reads the description of its structure",
        read_from_variant.is_some(),
        "no variant hash read the recorded description",
    );

    // The head of a hash names the same object as the whole one, which is what a person writes.
    if let Some(hash) = read_from_variant {
        let head = &hash[..hash.len().min(7)];

        let ran = rola.run(ws, &["tree", "cat-desc", head]);
        checked.exits("a head of a variant hash reads the description", &ran, 0);
        checked.stdout_has("the description is the one recorded", &ran, "a longer body");

        let ran = rola.run(ws, &["tree", "ls-tree", head]);
        checked.exits("a head of a variant hash lists its structure", &ran, 0);
        checked.stdout_has("a file is a blob", &ran, "100644 blob ");
    }

    let ran = rola.run(ws, &["tree", "status", "main", "--json"]);
    checked.exits("the reading is asked for as data", &ran, 0);
    checked.wants(
        "the data is the tree's reading",
        json(&ran).is_some_and(|value| value.get("status").is_some()),
        "the data does not hold a status",
    );
}

/// Work is staged as removed, and the version after it no longer holds it.
fn removal(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let ran = rola.run(ws, &["tree", "rm", "main/sub/b.psd"]);
    checked.exits("a file's removal is staged", &ran, 0);

    let ran = rola.run(ws, &["tree", "ls-staging-tree", "main"]);
    checked.exits("the staged structure is listed after the removal", &ran, 0);
    checked.wants(
        "the empty directory is not in the staged structure",
        !ran.stdout.contains("sub"),
        "the emptied directory is still listed",
    );
    checked.wants(
        "the file is taken out of the work",
        !ws.join("main").join("sub").join("b.psd").exists(),
        "the file is still there",
    );

    let ran = rola.run(ws, &["track", "main", "--message", "without b"]);
    checked.exits("the removal is recorded", &ran, 0);

    let ran = rola.run(ws, &["tree", "ls-tree", "main"]);
    checked.exits("the new version is listed", &ran, 0);
    checked.wants(
        "the removed file is not in the new version",
        !ran.stdout.contains("b.psd"),
        "the removed file is still listed",
    );

    let ran = rola.run(ws, &["tree", "status", "main"]);
    checked.exits("the tree is read after the removal is recorded", &ran, 0);
    checked.stdout_has("the tree is clean again", &ran, "clean");
}

/// A tree's record moves back to a version, and the work is put back from it.
fn retrack(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let ran = rola.run(ws, &["retrack", "main", "~1"]);
    checked.exits("the tree's record moves to the version before", &ran, 0);

    let ran = rola.run(ws, &["tree", "ls-tree", "main"]);
    checked.exits("the version moved to is listed", &ran, 0);
    checked.stdout_has(
        "the file the later version removed is back",
        &ran,
        "sub/b.psd",
    );

    let ran = rola.run(ws, &["tree", "status", "main"]);
    checked.exits("the tree is read after the move", &ran, 0);
    checked.stdout_has("the work matches what the tree records", &ran, "clean");

    fs::write(ws.join("main").join("sub").join("b.psd"), b"dirty").expect("work changed");

    let ran = rola.run(ws, &["retrack", "main", "~1"]);
    checked.exits("work that was never recorded is refused", &ran, 253);
    checked.stderr_has("the refusal says the tree is dirty", &ran, "never recorded");

    let ran = rola.run(ws, &["retrack", "--force", "main", "~1"]);
    checked.exits("`--force` writes over the work", &ran, 0);

    let ran = rola.run(ws, &["tree", "status", "main"]);
    checked.exits("the tree is read after the forced move", &ran, 0);
    checked.stdout_has(
        "the work matches what the tree records again",
        &ran,
        "clean",
    );

    let id = ws.join("main").join(".rola-tree").join("id");
    let before = fs::read_to_string(&id).expect("the tree's local id");

    let ran = rola.run(ws, &["retrack", "main", "--fork"]);
    checked.exits("the tree's entry is forked", &ran, 0);

    let after = fs::read_to_string(&id).expect("the tree's local id");
    checked.wants(
        "the fork writes the tree's new local id",
        after.trim() != before.trim(),
        "the local id still names the old entry",
    );

    let ran = rola.run(ws, &["tree", "status", "main"]);
    checked.exits("the tree is read after the fork", &ran, 0);
    checked.stdout_has("the fork leaves the work as it records it", &ran, "clean");

    let before = fs::read_to_string(&id).expect("the tree's local id");
    let ran = rola.run(ws, &["retrack", "main/a.psd", "--fork"]);
    checked.exits("a file inside a tree retracks the tree", &ran, 0);

    let after = fs::read_to_string(&id).expect("the tree's local id");
    checked.wants(
        "a path inside a tree names the tree's entry",
        after.trim() != before.trim(),
        "the tree's local id was not written",
    );
}

/// A conflict a merge left is read, and staging the path settles it.
fn conflicts(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let conflicts = ws.join("main").join(".rola-tree").join("conflicts");
    fs::write(&conflicts, "a.psd\n").expect("a conflict list");
    fs::write(ws.join("main").join("a~theirs.psd"), b"theirs").expect("a conflict copy");

    let ran = rola.run(ws, &["tree", "status", "main"]);
    checked.exits("the tree is read with a conflict", &ran, 0);
    checked.stdout_has("the conflict is a part of the reading", &ran, "Conflicts (");
    checked.stdout_has("the conflict names its copy", &ran, "a~theirs.psd");

    let ran = rola.run(ws, &["tree", "add", "main/a.psd"]);
    checked.exits("staging the path settles the conflict", &ran, 0);
    checked.wants(
        "the conflict copy is gone",
        !ws.join("main").join("a~theirs.psd").exists(),
        "the conflict copy is still there",
    );

    let ran = rola.run(ws, &["tree", "status", "main"]);
    checked.exits("the tree is read after settling", &ran, 0);
    checked.wants(
        "the conflict is no longer read",
        !ran.stdout.contains("Conflicts ("),
        "the conflict is still listed",
    );
}

/// The work of a tree is put back to what it records.
fn restore(rola: &Rola, ws: &Path, checked: &mut Checked) {
    fs::write(ws.join("main").join("a.psd"), b"dirty").expect("work changed");
    fs::write(ws.join("main").join("untracked.psd"), b"new").expect("work that was never recorded");

    let ran = rola.run(ws, &["align", "main", "--restore"]);
    checked.exits("the tree's work is put back", &ran, 0);
    checked.wants(
        "a recorded file holds what the version holds",
        fs::read(ws.join("main").join("a.psd")).ok().as_deref() == Some(b"hello".as_slice()),
        "the file still holds the change",
    );
    checked.wants(
        "work that was never recorded is left where it is",
        ws.join("main").join("untracked.psd").exists(),
        "the untracked file is gone",
    );

    let ran = rola.run(ws, &["align", "main", "--restore", "--completely"]);
    checked.exits("the work is put back completely", &ran, 0);
    checked.wants(
        "`--completely` takes out what was never recorded",
        !ws.join("main").join("untracked.psd").exists(),
        "the untracked file is still there",
    );

    let ran = rola.run(ws, &["tree", "status", "main"]);
    checked.exits("the tree is read after the restore", &ran, 0);
    checked.stdout_has(
        "the rest of the work matches what the tree records",
        &ran,
        "clean",
    );
}

/// A plain file inside a tree is not a position, so a content restore refuses it and leaves it.
fn file_restore(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let file = ws.join("main").join("a.psd");

    fs::write(&file, b"staged").expect("the work is changed");
    let ran = rola.run(ws, &["tree", "add", "main"]);
    checked.exits("the changed file is staged", &ran, 0);

    fs::write(&file, b"unstaged").expect("the work is changed again");
    let ran = rola.run(ws, &["align", "main/a.psd", "--restore-staged"]);
    checked.exits(
        "a plain file inside a tree is refused when asked to restore what staged",
        &ran,
        221,
    );
    checked.stderr_has(
        "the refusal names the plain file inside a tree",
        &ran,
        "plain file inside a tree",
    );
    checked.wants(
        "the refusal leaves the plain file as it was",
        fs::read(&file).ok().as_deref() == Some(b"unstaged".as_slice()),
        "the work was rewritten",
    );

    let ran = rola.run(ws, &["align", "main/a.psd", "--restore-modify"]);
    checked.exits(
        "a plain file inside a tree is refused when asked to restore what it records",
        &ran,
        221,
    );
    checked.wants(
        "the second refusal leaves the plain file as it was",
        fs::read(&file).ok().as_deref() == Some(b"unstaged".as_slice()),
        "the work was rewritten",
    );

    // Put the tree back where the following steps read it from; work equal to what is recorded
    // stages nothing.
    fs::write(&file, b"hello").expect("the recorded work is put back");
    let ran = rola.run(ws, &["tree", "add", "main"]);
    checked.exits("the tree is returned to where it was", &ran, 0);
}

/// A tree whose directory was deleted is put back whole by `align --restore`.
fn missing_tree(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let dir = ws.join("main");
    fs::remove_dir_all(&dir).expect("the tree's directory is gone");

    let ran = rola.run(ws, &["status"]);
    checked.exits("the Workspace reads the lost tree", &ran, 0);
    checked.stdout_has("the lost tree needs confirming", &ran, "structural");

    let ran = rola.run(ws, &["align", "main", "--restore"]);
    checked.exits("the whole tree is restored from the Layout", &ran, 0);
    checked.wants(
        "the tree's mark is back",
        dir.join(".rola-tree").is_dir(),
        "the mark is not there",
    );
    checked.wants(
        "the tree's files are back",
        dir.join("a.psd").exists(),
        "a file is not there",
    );
    checked.wants(
        "the tree's path is a directory again",
        dir.is_dir(),
        "the path is not a directory",
    );

    let ran = rola.run(ws, &["tree", "status", "main"]);
    checked.exits("the restored tree is read", &ran, 0);
    checked.stdout_has("the restored tree is clean", &ran, "clean");

    // A path inside a tree names the tree here too: the restore puts the whole of it back.
    fs::remove_dir_all(&dir).expect("the tree's directory is gone again");
    let ran = rola.run(ws, &["align", "main/a.psd", "--restore"]);
    checked.exits("a path inside a lost tree restores the tree", &ran, 0);
    checked.wants(
        "the tree is whole again from a path inside it",
        dir.join("a.psd").exists() && dir.join(".rola-tree").is_dir(),
        "the tree was not put back",
    );

    let ran = rola.run(ws, &["status"]);
    checked.exits("the Workspace is read after the restore", &ran, 0);
    checked.wants(
        "the Workspace has nothing left to confirm",
        !ran.stdout.contains("structural"),
        "a structural change is still read",
    );
}

/// A tree whose directory was deleted is confirmed gone by `align --delete`.
fn missing_tree_delete(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let dir = ws.join("main");

    // The tree's entry is what is confirmed here, whether or not its staging area had work in it.
    fs::remove_dir_all(&dir).expect("the tree's directory is gone");

    let ran = rola.run(ws, &["status"]);
    checked.exits("the Workspace reads the second lost tree", &ran, 0);

    let ran = rola.run(ws, &["align", "main", "--delete"]);
    checked.exits("the lost tree is confirmed gone", &ran, 0);
    checked.wants(
        "confirming the loss leaves nothing on disk",
        !dir.exists(),
        "the tree is back",
    );

    let ran = rola.run(ws, &["layout", "entries", "--json"]);
    checked.exits(
        "the Layout is read after the tree is confirmed gone",
        &ran,
        0,
    );
    checked.wants(
        "the Layout no longer names the lost tree",
        !ran.stdout.contains("\"main\""),
        "the Layout still names the tree",
    );

    let ran = rola.run(ws, &["status"]);
    checked.exits(
        "the Workspace is read after the tree is confirmed gone",
        &ran,
        0,
    );
    checked.wants(
        "the lost tree is gone from the reading",
        !ran.stdout.contains("main"),
        &said(&ran),
    );
}

/// A tree's work is drawn among the Workspace's own rows, one line, before the files.
fn workspace_rows(rola: &Rola, ws: &Path, checked: &mut Checked) {
    fs::write(ws.join("main").join("a.psd"), b"unrecorded").expect("work in the tree");
    fs::create_dir_all(ws.join("extra")).expect("a directory for another tree");
    fs::write(ws.join("extra").join("x.psd"), b"x").expect("a file in it");
    fs::write(ws.join("z.txt"), b"z").expect("a file beside the trees");

    let ran = rola.run(ws, &["tree", "init", "extra"]);
    checked.exits("a second tree is made", &ran, 0);

    let ran = rola.run(ws, &["status"]);
    checked.exits("the Workspace is read", &ran, 0);
    checked.stdout_has(
        "the added tree is a structural change",
        &ran,
        "+ extra (tree object)",
    );
    checked.stdout_has(
        "the tree's work is one content line",
        &ran,
        "main (1 not staged)",
    );
    checked.wants(
        "trees are drawn before files",
        ran.stdout
            .find("extra")
            .zip(ran.stdout.find("z.txt"))
            .is_some_and(|(tree, file)| tree < file),
        "the tree is not drawn before the file",
    );
    checked.wants(
        "no separate tree block is drawn",
        !ran.stdout.contains("Trees:"),
        "the separate tree block is still there",
    );

    // The row is about the tree's work as a whole: a clean tree is no line at all.
    let ran = rola.run(ws, &["align", "main", "--restore"]);
    checked.exits("the tree's work is put back", &ran, 0);

    let ran = rola.run(ws, &["status"]);
    checked.exits("the Workspace is read after the restore", &ran, 0);
    checked.wants(
        "the clean tree is no line",
        !ran.stdout.contains("main ("),
        "the clean tree is still drawn",
    );
}

/// A tree is tracked in the same list as a file, with the same messages and the same order.
fn mixed_track(rola: &Rola, ws: &Path, checked: &mut Checked) {
    fs::write(ws.join("main").join("a.psd"), b"tree work").expect("work in the tree");
    fs::write(ws.join("beside.psd"), b"file work").expect("a file beside the tree");

    let ran = rola.run(ws, &["tree", "add", "main"]);
    checked.exits("the tree's work is staged", &ran, 0);

    let ran = rola.run(
        ws,
        &[
            "track",
            "main",
            "beside.psd",
            "--message",
            "group",
            "--file-message",
            "tree words",
            "--file-message",
            "file words",
        ],
    );
    checked.exits("a tree and a file are tracked together", &ran, 0);
    checked.stdout_has(
        "the run summarises both recordings",
        &ran,
        "2 entries recorded",
    );

    let ran = rola.run(ws, &["status", "main"]);
    checked.exits("the tree's chain is read", &ran, 0);
    checked.stdout_has(
        "the tree carries its own message",
        &ran,
        "group: tree words",
    );

    let ran = rola.run(ws, &["status", "beside.psd"]);
    checked.exits("the file's chain is read", &ran, 0);
    checked.stdout_has(
        "the file carries its own message",
        &ran,
        "group: file words",
    );
}

/// An editor that writes `text` into the file it is given and ends with `code`.
///
/// The editor is the one `rola track` and `rola tree desc` open: a program and its arguments, with
/// the file last, so a script beside the sandbox is enough to act one out.
fn fake_editor(place: &Path, text: &str, code: i32) -> String {
    #[cfg(windows)]
    {
        let script = place.join("__fake_editor.bat");
        let written = text.replace('%', "%%");
        fs::write(
            &script,
            format!("@echo off\r\n> \"%~1\" echo {written}\r\nexit /b {code}\r\n"),
        )
        .expect("a fake editor");

        format!("cmd /c {}", script.display())
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        let script = place.join("__fake_editor.sh");
        fs::write(
            &script,
            format!("#!/bin/sh\nprintf '%s' '{text}' > \"$1\"\nexit {code}\n"),
        )
        .expect("a fake editor");
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755))
            .expect("an executable editor");

        format!("sh {}", script.display())
    }
}

/// `tree desc` opens the same editing file as `track`, and stages what it wrote only after success.
fn desc_editor(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let place = ws.parent().expect("the sandbox");
    let tree = ws.join("main");
    let staged = tree.join(".rola-tree").join("description");
    let sheet = tree.join(".rola").join("EDITING.md");
    let read = || fs::read_to_string(&staged).ok();

    let ran = rola.run(&tree, &["tree", "write-desc", "old staged"]);
    checked.exits("a description is staged without an editor", &ran, 0);
    checked.wants(
        "the staged description is what was written",
        read().as_deref() == Some("old staged"),
        "the staged description is not what was written",
    );

    let editor = fake_editor(place, "cancelled", 3);
    let ran = rola.run(&tree, &["tree", "desc", ".", "--editor", &editor]);
    checked.exits("an editor that fails fails the run", &ran, 210);
    checked.wants(
        "a failed editor leaves the staged description",
        read().as_deref() == Some("old staged"),
        "a failed editor changed the staged description",
    );
    checked.wants(
        "a failed editor leaves no scratch sheet",
        !sheet.exists(),
        "the scratch sheet was left behind",
    );

    let editor = fake_editor(place, "edited description", 0);
    let ran = rola.run(&tree, &["tree", "desc", ".", "--editor", &editor]);
    checked.exits("an editor that ends well writes the description", &ran, 0);
    checked.wants(
        "what the editor wrote is what is staged",
        read().as_deref() == Some("edited description"),
        "the staged description is not what the editor wrote",
    );
    checked.wants(
        "a finished editor leaves no scratch sheet",
        !sheet.exists(),
        "the scratch sheet was left behind",
    );

    let ran = rola.run(
        &tree,
        &["track", ".", "--message", "the description editor"],
    );
    checked.exits("the tree records the description", &ran, 0);

    let ran = rola.run(ws, &["tree", "cat-desc", "main"]);
    checked.exits("the description is read back", &ran, 0);
    checked.stdout_has(
        "the recorded description is the edited one",
        &ran,
        "edited description",
    );
}

/// `tree reset` puts staged work back to the recorded version, for the tree or the paths named.
fn reset_staging(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let tree = ws.join("main");
    let staged = tree.join(".rola-tree").join("description");

    fs::write(tree.join("a.psd"), b"staged work").expect("work in the tree");
    fs::write(tree.join("added.psd"), b"new").expect("a file that is not recorded");

    let ran = rola.run(&tree, &["tree", "add", "."]);
    checked.exits("the work is staged", &ran, 0);

    let ran = rola.run(&tree, &["tree", "reset"]);
    checked.exits("the whole staging area is reset", &ran, 0);
    checked.stdout_has(
        "the run says the staging area is back",
        &ran,
        "back to the recorded version",
    );

    let ran = rola.run(ws, &["tree", "status", "main"]);
    checked.exits("the tree is read after the whole reset", &ran, 0);
    checked.stdout_has("the reset work is not staged", &ran, "Not staged (");
    checked.stdout_has("the unrecorded file is untracked", &ran, "Untracked (");

    let ran = rola.run(&tree, &["tree", "add", "."]);
    checked.exits("the work is staged again", &ran, 0);

    let ran = rola.run(ws, &["tree", "reset", "main/a.psd"]);
    checked.exits("one path is reset", &ran, 0);
    checked.stdout_has("the run names the path", &ran, "reset a.psd");

    let ran = rola.run(ws, &["tree", "diff-stat", "--staged", "main"]);
    checked.exits("the staged structure is compared", &ran, 0);
    checked.stdout_has("the other staged path is left staged", &ran, "added.psd");
    checked.wants(
        "the reset path is no longer staged",
        !ran.stdout.contains("a.psd"),
        "the reset path is still staged",
    );

    let ran = rola.run(&tree, &["tree", "write-desc", "soon gone"]);
    checked.exits("a description is staged", &ran, 0);
    checked.wants(
        "the staged description is there",
        staged.is_file(),
        "no staged description",
    );

    let ran = rola.run(&tree, &["tree", "reset"]);
    checked.exits("the whole reset clears the description", &ran, 0);
    checked.wants(
        "the staged description is gone",
        !staged.is_file(),
        "the staged description is still there",
    );

    let ran = rola.run(ws, &["tree", "reset", "main/not-there.psd"]);
    checked.exits("a path the tree does not know is refused", &ran, 94);
    checked.stderr_has(
        "the refusal says the path cannot be reset",
        &ran,
        "cannot be reset",
    );

    // Put the work back so the refusals after this run the tree they expect.
    fs::write(tree.join("a.psd"), b"tree work").expect("the recorded work");
    fs::remove_file(tree.join("added.psd")).expect("the unrecorded file");
}

/// The ways a tree command refuses what it cannot do.
fn refusals(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let ran = rola.run(ws, &["tree", "init", "."]);
    checked.exits("making the Workspace root a tree asks first", &ran, 94);

    let ran = rola.run(ws.join("main").as_path(), &["tree", "init", "."]);
    checked.exits("a directory that is already a tree is refused", &ran, 94);
    checked.wants(
        "the tree already made is still the same tree",
        ws.join("main").join(".rola-tree").is_dir(),
        "the mark is gone",
    );

    let ran = rola.run(ws, &["tree", "add", "."]);
    checked.exits("a run outside a tree cannot stage its work", &ran, 95);

    let ran = rola.run(ws, &["tree", "rm", "main/a.psd"]);
    checked.exits("a recorded file's removal is staged", &ran, 0);

    let ran = rola.run(ws, &["tree", "rm", "main/sub"]);
    checked.exits("a directory is not taken without `--recursive`", &ran, 94);
    checked.stderr_has("the refusal says what a directory needs", &ran, "recursive");
}

/// A rules file under a directory of a tree decides what is under that directory.
fn ignore_rules(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let tree = ws.join("main");
    let nested = tree.join("sub2");
    fs::create_dir_all(nested.join("deep")).expect("a directory with rules");
    fs::write(nested.join(".rolaignore"), "*.psd\n!keep.psd\n").expect("nested rules");
    fs::write(nested.join("hidden.psd"), b"hidden").expect("a file the rules hide");
    fs::write(nested.join("deep").join("hidden.psd"), b"hidden").expect("one deeper");
    fs::write(nested.join("keep.psd"), b"kept").expect("a file the rules take back");

    let ran = rola.run(ws, &["tree", "status", "main"]);
    checked.exits("the tree is read with nested rules", &ran, 0);
    checked.stdout_has("the nested rules file is work", &ran, "sub2/.rolaignore");
    checked.stdout_has(
        "the rule that takes a file back is read",
        &ran,
        "sub2/keep.psd",
    );
    checked.wants(
        "a nested rule hides the files it names",
        !ran.stdout.contains("hidden.psd"),
        "a nested rule was not applied",
    );

    let ran = rola.run(ws, &["tree", "status", "main", "--include-ignored"]);
    checked.exits("the tree is read including what the rules hide", &ran, 0);
    checked.stdout_has(
        "the hidden file is found when the rules are left out",
        &ran,
        "sub2/hidden.psd",
    );

    let ran = rola.run(&tree, &["tree", "add", "."]);
    checked.exits("the tree stages what the rules keep", &ran, 0);
    checked.stdout_has(
        "the nested rules file is staged as work",
        &ran,
        "sub2/.rolaignore",
    );

    // The tree's own root file is the shallow layer, and a nested file decides after it.
    fs::write(tree.join(".rolaignore"), "*.psd\n").expect("rules at the tree root");
    fs::write(tree.join("ignored-root.psd"), b"hidden").expect("a file the root rules hide");

    let ran = rola.run(ws, &["tree", "status", "main"]);
    checked.exits("the tree is read with rules at both layers", &ran, 0);
    checked.wants(
        "a rule at the tree root hides a file",
        !ran.stdout.contains("ignored-root.psd"),
        "the rule at the tree root was not applied",
    );

    let _ = rola.run(&tree, &["tree", "reset"]);
    let _ = fs::remove_file(tree.join(".rolaignore"));
    let _ = fs::remove_file(tree.join("ignored-root.psd"));
    let _ = fs::remove_dir_all(nested);
}

/// A Workspace whose root is a tree records it at the reserved root path and can look it back.
fn root_tree(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let sandbox = ws.parent().expect("the sandbox");
    let root = sandbox.join("rootws");
    fs::create_dir_all(&root).expect("a Workspace for a root tree");

    let ran = rola.run(&root, &["init"]);
    checked.exits("the root tree's Workspace is made", &ran, 0);

    let ran = rola.run(&root, &["account", "alice"]);
    checked.exits("the root tree's run has an account", &ran, 0);

    fs::write(root.join("a.psd"), b"one").expect("a file under the root tree");

    let ran = rola.run(
        &root,
        &["tree", "init", ".", "--force", "--set-name", "root"],
    );
    checked.exits("the Workspace root is made a tree", &ran, 0);
    checked.wants(
        "the work under the root is deleted",
        !root.join("a.psd").exists(),
        &said(&ran),
    );
    checked.wants(
        "the root tree is named for its first sync",
        fs::read_to_string(root.join(".rola/info/tree/current"))
            .is_ok_and(|name| name.trim() == "root"),
        &said(&ran),
    );
    checked.wants(
        "the root tree has a staging area",
        root.join(".rola-tree").is_dir(),
        &said(&ran),
    );

    let ran = rola.run(&root, &["layout", "entries", "--json"]);
    checked.exits("the cleared root is read", &ran, 0);
    checked.wants(
        "the cleared root records nothing",
        ran.stdout.trim().is_empty(),
        &said(&ran),
    );

    fs::write(root.join("b.psd"), b"one").expect("work for the root tree");

    let ran = rola.run(&root, &["tree", "add", "."]);
    checked.exits("the root tree's work is staged", &ran, 0);

    let ran = rola.run(&root, &["track", ".", "--message", "the root tree"]);
    checked.exits("the root tree is recorded", &ran, 0);
    checked.wants(
        "tracking a root tree writes no local ref",
        !root.join(".rola/info/tree/refs/root").exists(),
        &said(&ran),
    );

    let ran = rola.run(&root, &["status", "."]);
    checked.exits("the root tree's chain is drawn", &ran, 0);
    checked.stdout_has(
        "the pending name is drawn as a current capsule",
        &ran,
        "(current:root)",
    );

    let ran = rola.run(&root, &["layout", "entries", "--json"]);
    checked.exits("the Layout is read as data", &ran, 0);
    checked.wants(
        "the root tree is recorded at the reserved root path",
        jsonl(&ran)
            .first()
            .and_then(|entry| entry.get("path"))
            .and_then(serde_json::Value::as_str)
            == Some("."),
        "the root tree is not shown at the root path",
    );

    let entry = jsonl(&ran).into_iter().next().expect("the root entry");
    let old_uuid = entry
        .get("uuid")
        .and_then(serde_json::Value::as_str)
        .expect("the root entry's uuid")
        .to_owned();
    let old_version = entry
        .get("version")
        .and_then(serde_json::Value::as_str)
        .expect("the root entry's version")
        .to_owned();

    // A fork makes a fresh root tree other than the one the first sync would have created. It is
    // named, and the name waits for that sync: no ref exists until the upstream entry exists.
    let ran = rola.run(&root, &["retrack", ".", "--fork", "--set-name", "dev"]);
    checked.exits("the root tree is forked under a name", &ran, 0);
    checked.wants(
        "the fork writes only the pending name",
        fs::read_to_string(root.join(".rola/info/tree/current"))
            .is_ok_and(|name| name.trim() == "dev"),
        &said(&ran),
    );
    checked.wants(
        "the fork writes no ref",
        !root.join(".rola/info/tree/refs/dev").exists(),
        &said(&ran),
    );

    let ran = rola.run(&root, &["status", "."]);
    checked.stdout_has(
        "the forked root's pending name is drawn",
        &ran,
        "(current:dev)",
    );

    let ran = rola.run(&root, &["layout", "entries", "--json"]);
    checked.exits("the forked root is read", &ran, 0);
    let fork_entry = jsonl(&ran)
        .into_iter()
        .next()
        .expect("the forked root entry");
    let dev_uuid = fork_entry
        .get("uuid")
        .and_then(serde_json::Value::as_str)
        .expect("the forked root's uuid")
        .to_owned();

    // The fork records a version of its own before the ref is written, so the tree the ref names
    // is behind the one the path records. A ref is the user asking for the tree it points at, and
    // the version has to move back to it rather than the path keeping the later one.
    fs::write(root.join("b.psd"), b"two").expect("work the fork records");
    let ran = rola.run(&root, &["tree", "add", "."]);
    checked.exits("the fork's work is staged", &ran, 0);
    let ran = rola.run(
        &root,
        &[
            "track",
            ".",
            "--message",
            "the fork moves on",
            "--no-editor",
        ],
    );
    checked.exits("the fork records a later version", &ran, 0);

    let ran = rola.run(&root, &["layout", "entries", "--json"]);
    checked.exits("the advanced fork is read", &ran, 0);
    let fork_entry = jsonl(&ran)
        .into_iter()
        .next()
        .expect("the advanced fork entry");
    let dev_version = fork_entry
        .get("version")
        .and_then(serde_json::Value::as_str)
        .expect("the advanced fork's version")
        .to_owned();

    // A ref written by hand names the root tree that was recorded first, so a retrack through it
    // switches the root back to that tree, its version and its work, and leaves the pending name
    // where it is.
    let refs = root.join(".rola/info/tree/refs");
    fs::create_dir_all(&refs).expect("a refs directory");
    fs::write(
        refs.join("root"),
        format!("{old_uuid} blake3:{old_version}\n"),
    )
    .expect("a ref to the root tree that was recorded");

    let ran = rola.run(&root, &["retrack", ".", "root"]);
    checked.exits("the root switches back through its ref", &ran, 0);
    checked.wants(
        "the switch leaves the pending name alone",
        fs::read_to_string(root.join(".rola/info/tree/current"))
            .is_ok_and(|name| name.trim() == "dev"),
        &said(&ran),
    );

    let ran = rola.run(&root, &["layout", "entries", "--json"]);
    checked.exits("the switched root is read", &ran, 0);
    let switched = jsonl(&ran)
        .into_iter()
        .next()
        .expect("the switched root entry");
    checked.wants(
        "the root records the tree its ref names",
        switched.get("uuid").and_then(serde_json::Value::as_str) == Some(old_uuid.as_str()),
        &said(&ran),
    );
    checked.wants(
        "the root records the version its ref caches",
        switched.get("version").and_then(serde_json::Value::as_str) == Some(old_version.as_str()),
        &format!(
            "the root records {:?}",
            switched.get("version").and_then(serde_json::Value::as_str)
        ),
    );
    checked.wants(
        "the switch restores the ref's work",
        fs::read(root.join("b.psd")).is_ok_and(|content| content == b"one"),
        "the work the ref names was not put back",
    );

    let ran = rola.run(&root, &["status", "."]);
    checked.stdout_has("the root's ref is drawn", &ran, "(REF:root)");
    checked.wants(
        "the stale pending name is not drawn",
        !ran.stdout.contains("(current:dev)"),
        &said(&ran),
    );

    let ran = rola.run(&root, &["tree", "refs"]);
    checked.stdout_has("the root's ref is listed", &ran, "root  ");
    checked.wants(
        "the stale pending name is not listed",
        !ran.stdout.lines().any(|line| line.starts_with("dev  ")),
        &said(&ran),
    );

    let ran = rola.run(&root, &["tree", "set-refs", "work", &old_uuid]);
    checked.exits("a ref is created from a Uuid", &ran, 0);
    let ran = rola.run(
        &root,
        &[
            "tree",
            "refs",
            "--format",
            "{{ refs.name }} {{ refs.uuid }}",
        ],
    );
    checked.exits("the refs are listed", &ran, 0);
    checked.stdout_has("the created ref is listed", &ran, "work");
    checked.stdout_has("the created ref names its tree", &ran, &old_uuid);

    let ran = rola.run(&root, &["tree", "rm-refs", "work"]);
    checked.exits("a ref is removed", &ran, 0);
    let ran = rola.run(&root, &["tree", "refs"]);
    checked.wants(
        "the removed ref is gone",
        !ran.stdout.lines().any(|line| line.starts_with("work  ")),
        &said(&ran),
    );

    let ran = rola.run(&root, &["tree", "refs", "extra"]);
    checked.exits("refs takes no arguments", &ran, 94);

    // A ref points at a tree: a file of the Layout is refused as its target.
    let refws = sandbox.join("refws");
    fs::create_dir_all(&refws).expect("a Workspace to name a file in");
    let ran = rola.run(&refws, &["init"]);
    checked.exits("the ref workspace is made", &ran, 0);
    let ran = rola.run(&refws, &["account", "alice"]);
    checked.exits("the ref workspace has an account", &ran, 0);
    fs::write(refws.join("file.psd"), b"one").expect("a file to refuse as a tree");
    let ran = rola.run(
        &refws,
        &["track", "file.psd", "--message", "a file", "--no-editor"],
    );
    checked.exits("the file is recorded", &ran, 0);

    let ran = rola.run(&refws, &["layout", "entries", "--json"]);
    checked.exits("the file's entry is read", &ran, 0);
    let file_uuid = jsonl(&ran)
        .first()
        .and_then(|entry| entry.get("uuid"))
        .and_then(serde_json::Value::as_str)
        .expect("the file entry's uuid")
        .to_owned();

    let ran = rola.run(&refws, &["tree", "set-refs", "bad", &file_uuid]);
    checked.exits("a file cannot be a ref target", &ran, 94);

    // A tree only its local name points at is kept by a collecting run. The forked root was taken
    // out of the Layout by the switch above, so the name is the only thing that reaches it.
    let refs = root.join(".rola/info/tree/refs");
    fs::write(
        refs.join("kept"),
        format!("{dev_uuid} blake3:{dev_version}\n"),
    )
    .expect("a ref to the forked root");

    let ran = rola.run(
        &root,
        &["pack", "--garbage-collect", "--force", "--grace", "0"],
    );
    checked.exits("the named tree is collected around", &ran, 0);

    let ran = rola.run(&root, &["retrack", ".", "kept"]);
    checked.exits("the named tree survived the collecting", &ran, 0);

    let ran = rola.run(&root, &["retrack", ".", "root"]);
    checked.exits("the root switches back off the named tree", &ran, 0);
    let ran = rola.run(&root, &["tree", "rm-refs", "kept"]);
    checked.exits("the name is removed", &ran, 0);

    let ran = rola.run(
        &root,
        &["pack", "--garbage-collect", "--force", "--grace", "0"],
    );
    checked.exits("the un-named tree is collected", &ran, 0);

    let ran = rola.run(&root, &["retrack", ".", &dev_uuid]);
    checked.wants(
        "the collected tree cannot be switched to",
        ran.code.is_some_and(|code| code != 0),
        &said(&ran),
    );

    let ran = rola.run(&root, &["status", "."]);
    checked.exits("the root tree is looked back at from `.`", &ran, 0);
    checked.stdout_has(
        "the chain draws what the root tree recorded",
        &ran,
        "the root tree",
    );

    fs::write(root.join("a.psd"), b"two").expect("work the root tree has not recorded");

    let ran = rola.run(&root, &["status", "."]);
    checked.exits("the root tree is looked back at after a change", &ran, 0);
    checked.stdout_has("the change is a draft above the chain", &ran, "??");

    let ran = rola.run(&root, &["tree", "status", "."]);
    checked.exits("the root tree's own reading is drawn", &ran, 0);
    checked.stdout_has("the root tree is named by the root", &ran, "Tree `.`");

    // A root tree has no path of its own, so its first name is required.
    let unnamed = sandbox.join("rootws-unnamed");
    fs::create_dir_all(&unnamed).expect("a Workspace without a root name");
    let ran = rola.run(&unnamed, &["init"]);
    checked.exits("the unnamed root's Workspace is made", &ran, 0);
    fs::write(unnamed.join("keep.psd"), b"keep").expect("work that must survive");

    let ran = rola.run(&unnamed, &["tree", "init", ".", "--force"]);
    checked.exits("a root tree without a name is refused", &ran, 94);
    checked.stderr_has("the refusal asks for a name", &ran, "--set-name");
    checked.wants(
        "the refused run deletes nothing",
        unnamed.join("keep.psd").exists(),
        &said(&ran),
    );

    // The confirmation is asked even when the root holds only work that was never recorded.
    let refused = sandbox.join("rootws-refused");
    fs::create_dir_all(&refused).expect("a Workspace to refuse");
    let ran = rola.run(&refused, &["init"]);
    checked.exits("the refused root's Workspace is made", &ran, 0);
    fs::write(refused.join("keep.psd"), b"keep").expect("work that must survive");

    let ran = rola.run(&refused, &["tree", "init", ".", "--set-name", "root"]);
    checked.exits("a root takeover without confirmation is refused", &ran, 94);
    checked.wants(
        "the unconfirmed run deletes nothing",
        refused.join("keep.psd").exists(),
        &said(&ran),
    );
}

/// Removing a tree takes its one Layout entry with it, not just the path it was at.
fn tree_removal(rola: &Rola, ws: &Path, checked: &mut Checked) {
    for name in ["gone", "unbound"] {
        let dir = ws.join(name);
        fs::create_dir_all(&dir).expect("a directory to make a tree of");
        fs::write(dir.join("a.psd"), b"one").expect("a file in the tree");

        let ran = rola.run(ws, &["tree", "init", name]);
        checked.exits("a tree is made for removal", &ran, 0);
        let ran = rola.run(ws, &["tree", "add", name]);
        checked.exits("the tree's work is staged", &ran, 0);
        let ran = rola.run(ws, &["track", name, "--message", "remove", "--no-editor"]);
        checked.exits("the tree is recorded", &ran, 0);

        let ran = if name == "gone" {
            rola.run(ws, &["fs-ops", "rm", name])
        } else {
            rola.run(ws, &["layout", "path", "remove", name])
        };
        checked.exits("the tree is removed", &ran, 0);

        let ran = rola.run(ws, &["layout", "entries"]);
        checked.exits("the Layout is read after the removal", &ran, 0);
        checked.wants(
            "the removed tree leaves no entry at `.`",
            !ran.stdout
                .lines()
                .any(|line| line.split_whitespace().next() == Some(".")),
            "the Layout holds a pathless entry",
        );
    }
}

/// A tree moved outside Rorolala is found again by the id it keeps in its mark.
fn tree_move(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let source = ws.join("movable");
    fs::create_dir_all(source.join("inner")).expect("a tree to move");
    fs::write(source.join("a.psd"), b"moved").expect("a file in the tree");
    fs::write(source.join("inner").join("b.psd"), b"inner").expect("a file under it");

    let ran = rola.run(ws, &["tree", "init", "movable"]);
    checked.exits("a tree to move is made", &ran, 0);

    let ran = rola.run(ws, &["tree", "add", "movable"]);
    checked.exits("the tree's work is staged", &ran, 0);

    let ran = rola.run(ws, &["track", "movable", "--message", "movable"]);
    checked.exits("the tree is recorded", &ran, 0);
    checked.wants(
        "the recorded tree keeps the id of its entry",
        fs::read_to_string(source.join(".rola-tree").join("id"))
            .is_ok_and(|text| !text.trim().is_empty()),
        "the tree has no id in its mark",
    );

    fs::create_dir_all(ws.join("archive")).expect("a place to move the tree to");
    fs::rename(&source, ws.join("archive").join("movable"))
        .expect("the tree is moved outside Rorolala");

    let ran = rola.run(ws, &["status"]);
    checked.exits("the Workspace is read after the move", &ran, 0);
    checked.stdout_has(
        "the moved tree is one move",
        &ran,
        "> movable -> archive/movable",
    );
    checked.wants(
        "the moved tree is not also a loss and a gain",
        !ran.stdout.contains("movable (tree object)"),
        "the tree is still drawn as a structural change",
    );

    let ran = rola.run(ws, &["layout", "tree-diff"]);
    checked.exits("the reading is asked for as lines", &ran, 0);
    checked.stdout_has(
        "the tree-diff names the move",
        &ran,
        "> movable -> archive/movable",
    );

    let ran = rola.run(ws, &["align", "movable", "--rename"]);
    checked.exits("the move is confirmed", &ran, 0);

    let ran = rola.run(ws, &["status"]);
    checked.exits("the Workspace is read after the move is confirmed", &ran, 0);
    checked.wants(
        "the confirmed move is no longer a structural change",
        !ran.stdout.contains("movable"),
        "the moved tree is still read as a change",
    );

    let ran = rola.run(ws, &["tree", "status", "archive/movable"]);
    checked.exits("the moved tree is read where it now sits", &ran, 0);
    checked.stdout_has("the moved tree holds what it records", &ran, "clean");

    // A tree recorded before the mark held its id has no id to be recognised by. It is shown as a
    // loss and a gain, which a reader settles by connecting the two.
    let legacy = ws.join("legacy");
    fs::create_dir_all(&legacy).expect("a tree without an id");
    fs::write(legacy.join("a.psd"), b"legacy").expect("a file in it");

    let ran = rola.run(ws, &["tree", "init", "legacy"]);
    checked.exits("the tree without an id is made", &ran, 0);

    let ran = rola.run(ws, &["tree", "add", "legacy"]);
    checked.exits("its work is staged", &ran, 0);

    let ran = rola.run(ws, &["track", "legacy", "--message", "legacy"]);
    checked.exits("it is recorded", &ran, 0);

    fs::remove_file(legacy.join(".rola-tree").join("id")).expect("the id is taken away");
    fs::rename(&legacy, ws.join("archive").join("legacy"))
        .expect("the tree is moved outside Rorolala");

    let ran = rola.run(ws, &["status"]);
    checked.exits(
        "the Workspace is read after the move without an id",
        &ran,
        0,
    );
    checked.stdout_has(
        "the tree that moved is lost",
        &ran,
        "- legacy (tree object)",
    );
    checked.stdout_has(
        "where it moved to is a gain",
        &ran,
        "+ archive/legacy (tree object)",
    );

    let ran = rola.run(ws, &["layout", "tree-diff"]);
    checked.exits("the tree-diff is read without an id", &ran, 0);
    checked.stdout_has("the tree-diff names the loss", &ran, "- legacy");
    checked.stdout_has(
        "the tree-diff names the gain the same way a file is named",
        &ran,
        "+ archive/legacy",
    );

    let ran = rola.run(ws, &["align", "legacy", "--move", "archive/legacy"]);
    checked.exits("a reader can connect the two", &ran, 0);

    let ran = rola.run(ws, &["status"]);
    checked.exits("the Workspace is read after the connection", &ran, 0);
    checked.stdout_has(
        "the connected tree is one move to confirm",
        &ran,
        "> legacy -> archive/legacy",
    );

    let ran = rola.run(ws, &["align", "legacy", "--rename"]);
    checked.exits("the connected move is confirmed", &ran, 0);
}

/// A tree's chain is adjusted like a file's, and what a tweak does to the work on disk depends on
/// whether the tree holds changes of its own.
fn tweaking(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let dir = ws.join("adjust");
    fs::create_dir_all(&dir).expect("a directory to make a tree of");
    fs::write(dir.join("a.psd"), b"one").expect("a file in the tree");

    let ran = rola.run(ws, &["tree", "init", "adjust"]);
    checked.exits("a tree is made to adjust", &ran, 0);
    let ran = rola.run(ws, &["tree", "add", "adjust"]);
    checked.exits("its work is staged", &ran, 0);
    let ran = rola.run(
        ws,
        &["track", "adjust", "--message", "first", "--no-editor"],
    );
    checked.exits("the tree is recorded", &ran, 0);

    // Every way of writing the tree names the same entry.
    for written in ["adjust", "adjust/", "adjust/.rola-tree", "adjust/a.psd"] {
        let ran = rola.run(ws, &["tweak", written]);
        checked.exits("a tree or a path inside it names the tree", &ran, 0);
        checked.stdout_has("the query answers about the tree", &ran, "adjust");
    }

    // Nothing changed in the tree, so the work is brought up to the version recorded. What the
    // version holds is the same structure, so the file is not written again.
    let ran = rola.run(ws, &["tweak", "adjust", "-d", "edited", "--now"]);
    checked.exits("a clean tree's chain is adjusted", &ran, 0);
    checked.wants(
        "the tree's file is what it was",
        fs::read(dir.join("a.psd")).is_ok_and(|it| it == b"one"),
        &said(&ran),
    );

    let ran = rola.run(ws, &["layout", "entries"]);
    checked.exits("the Layout is read after the tweak", &ran, 0);
    checked.stdout_has("the tree is still one entry", &ran, "adjust");

    let ran = rola.run(ws, &["tree", "status", "adjust"]);
    checked.exits("the adjusted tree is read", &ran, 0);
    checked.stdout_has("the tree stands as recorded", &ran, "clean");

    // A tree holding a change keeps its work: the tweak moves the record, and the file stays as its
    // owner wrote it.
    fs::write(dir.join("a.psd"), b"mine").expect("the owner's change");
    let ran = rola.run(ws, &["tweak", "adjust", "-d", "edited again", "--now"]);
    checked.exits("a changed tree's chain is adjusted", &ran, 0);
    checked.wants(
        "the owner's change is kept",
        fs::read(dir.join("a.psd")).is_ok_and(|it| it == b"mine"),
        &said(&ran),
    );

    let ran = rola.run(ws, &["tree", "status", "adjust"]);
    checked.exits("the changed tree is read after the tweak", &ran, 0);
    checked.stdout_has("the change is still the owner's", &ran, "* a.psd");
}

/// An entry position guards the work at it from staging, and the readings say so.
fn position_safety(rola: &Rola, ws: &Path, checked: &mut Checked) {
    let dir = ws.join("guard");
    fs::create_dir_all(&dir).expect("a directory to make a tree of");
    fs::write(dir.join("a.psd"), b"one").expect("a file in the tree");

    let ran = rola.run(ws, &["tree", "init", "guard"]);
    checked.exits("a tree is made for the position guard", &ran, 0);
    let ran = rola.run(ws, &["tree", "add", "guard"]);
    checked.exits("its work is staged", &ran, 0);
    let ran = rola.run(ws, &["track", "guard", "--message", "first"]);
    checked.exits("the tree is recorded before the position", &ran, 0);
    let ran = rola.run(ws, &["track", "guard/a.psd", "--message", "position"]);
    checked.exits(
        "a file inside the tree is recorded as a position",
        &ran,
        0,
    );
    let ran = rola.run(ws, &["track", "guard", "--message", "with position"]);
    checked.exits("the tree is recorded with its position", &ran, 0);

    fs::write(dir.join("a.psd"), b"two").expect("the position's work changed");
    let ran = rola.run(ws, &["tree", "add", "guard/a.psd"]);
    checked.exits("a changed position is skipped without failing", &ran, 0);
    checked.stderr_has("the skip is a warning", &ran, "Skipped");
    checked.stderr_has("the warning names `rola track`", &ran, "rola track");

    let ran = rola.run(ws, &["tree", "ls-staging-tree", "guard"]);
    checked.exits("the staging tree is listed after the skip", &ran, 0);
    checked.stdout_has("the position is still an entry", &ran, "160000 entry");
    checked.stdout_has("the position is still at its path", &ran, "a.psd");

    let ran = rola.run(ws, &["status"]);
    checked.exits(
        "the Workspace status is read beside a changed position",
        &ran,
        0,
    );
    checked.stdout_has("the status names the position", &ran, "guard/a.psd");
    checked.stdout_has("the status says it is an entry", &ran, "entry");
    checked.stdout_has("the status says it changed", &ran, "modified");
    checked.stdout_has("the status hints at `rola track`", &ran, "rola track");

    let ran = rola.run(ws, &["tree", "status", "guard"]);
    checked.exits(
        "the tree status is read beside a changed position",
        &ran,
        0,
    );
    checked.stdout_has("the tree status names the position", &ran, "a.psd");
    checked.stdout_has("the tree status says it is an entry", &ran, "entry");
    checked.stdout_has("the tree status hints at `rola track`", &ran, "rola track");
    checked.wants(
        "the tree status does not hint at `tree add` for a position",
        !ran.stdout.contains("rola tree add"),
        &said(&ran),
    );

    let ran = rola.run(ws, &["tree", "add", "guard/a.psd", "--force"]);
    checked.exits("a changed position is staged when forced", &ran, 0);
    checked.stdout_has("the forced staging is reported as updated", &ran, "updated");

    let ran = rola.run(ws, &["tree", "ls-staging-tree", "guard"]);
    checked.exits(
        "the staging tree is listed after the forced staging",
        &ran,
        0,
    );
    checked.stdout_has("the position became a plain blob", &ran, "100644 blob");

    let ran = rola.run(ws, &["tree", "reset", "guard"]);
    checked.exits("the forced staging is reset", &ran, 0);
    let ran = rola.run(ws, &["tree", "ls-staging-tree", "guard"]);
    checked.exits("the staging tree is listed after the reset", &ran, 0);
    checked.stdout_has("the position is the entry again", &ran, "160000 entry");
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

/// The version the Layout names for `main`, from `layout entries --json`.
fn layout_version(rola: &Rola, ws: &Path) -> Option<String> {
    let ran = rola.run(ws, &["layout", "entries", "--json"]);

    jsonl(&ran).iter().find_map(|entry| {
        if entry.get("path").and_then(serde_json::Value::as_str) != Some("main") {
            return None;
        }

        entry
            .get("version")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    })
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
            self.wrong.push(format!("{question}: {why}"));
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
            println!("{0} checks passed", self.asked);
        } else {
            eprintln!("{0} of {1} checks failed", self.wrong.len(), self.asked);
            std::process::exit(1);
        }
    }
}
