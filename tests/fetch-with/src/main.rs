//! `fetch-with`: bringing the content of the entries a Layout names.
//!
//! What a fetch brings is a Vault's Layout, and a Layout only names versions. This is the check on
//! the fetch that brings what those versions stored: a first Workspace makes two versions of a
//! file, a directory of two files and a tree, uploads them, and a second Workspace, holding none of
//! it, asks for one entry at a time and is checked on what arrived.
//!
//! What is checked: that a variant's hash brings the content it points at and a version's the chain
//! behind it, that a tree comes with what its structure names, that a word naming nothing is passed
//! over, that a hash naming nothing is refused, and that `--recursive` beside `--shallow` is.
//!
//! A program rather than a `#[test]` for the same reason the other suites are: it runs the built
//! programs the way a caller meets them, over a real socket, with real daemons serving real Vaults.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use librorolala::layout::{Layout, LayoutPath};
use librorolala::storage::Key;
use librorolala::tree::TreeReader;
use librorolala::vault::{INDEX_DIR, KEYS_DIR, LAYOUT_DIR, Vault};
use librorolala::vcs::{Creator, VCSIndex, VCSIndexObject};
use librorolala::workspace::{Workspace, locate_workspace};
use librorolala::write::fetch_with::FetchWithRequest;
use librorolala::write::request::{Common, Target};
use librorolala::write::{Cancellation, Labels};
use rorolala_utils_sandbox::{Guard, Serving, command, run, serve};
use uuid::Uuid;

/// The port the Vault holding the work serves on.
const PORT: u16 = 7945;

/// The namespace the Vault is registered under.
const ORIGIN: &str = "origin";

/// The account both Workspaces act as, which is a member of the Vault.
const NAME: &str = "rootuser";

/// How long a Vault is waited for before it is given up on.
const STARTUP: Duration = Duration::from_secs(10);

/// The exit code a refusal of the flags ends with.
const ARGUMENT: i32 = 191;

/// The exit code a hashed word that names nothing ends with.
const HASH_MISS: i32 = 245;

/// The exit code an index that lacks a needed version ends with.
const NO_INDEX: i32 = 242;

#[tokio::main]
async fn main() {
    let sandbox = Guard::new("fetch-with");
    let data = sandbox.join("data");
    let root = sandbox.join("origin");
    let first = sandbox.join("ws1");
    let second = sandbox.join("ws2");
    let third = sandbox.join("ws3");
    let fourth = sandbox.join("ws4");
    let fifth = sandbox.join("ws5");
    let sixth = sandbox.join("ws6");
    let seventh = sandbox.join("ws7");

    let mut checked = Checked::default();

    // A Vault holding everything the work is made of, and the two Workspaces that reach it.
    Vault::create(&root).unwrap_or_else(|error| panic!("making {}: {error:?}", root.display()));
    Workspace::create(&first)
        .unwrap_or_else(|error| panic!("making {}: {error:?}", first.display()));
    Workspace::create(&second)
        .unwrap_or_else(|error| panic!("making {}: {error:?}", second.display()));
    for workspace in [&third, &fourth, &fifth, &sixth, &seventh] {
        Workspace::create(workspace)
            .unwrap_or_else(|error| panic!("making {}: {error:?}", workspace.display()));
    }

    let auth = first.join(".rola").join("auth");
    pair(&auth, NAME);
    publish(&auth, &root, NAME);

    run(&mut client(&first, &data, &["account", NAME])).expect_success();
    run(&mut client(&first, &data, &["bind", &link(ORIGIN, PORT)])).expect_success();

    // A file with two versions, a directory of two files, and a tree of two files: the three shapes
    // a fetch of content has to read.
    fs::write(first.join("hero.psd"), b"hero one").expect("the first save");
    run(&mut client(
        &first,
        &data,
        &["track", "hero.psd", "--message", "1"],
    ))
    .expect_success();
    fs::write(first.join("hero.psd"), b"hero two").expect("the second save");
    run(&mut client(
        &first,
        &data,
        &["track", "hero.psd", "--message", "2"],
    ))
    .expect_success();

    fs::create_dir_all(first.join("plain")).expect("a directory to record");
    fs::write(first.join("plain").join("one.psd"), b"one").expect("one file");
    fs::write(first.join("plain").join("two.psd"), b"two").expect("another file");
    run(&mut client(
        &first,
        &data,
        &["track", "plain", "--message", "plain"],
    ))
    .expect_success();

    fs::create_dir_all(first.join("main")).expect("a directory to make a tree of");
    fs::write(first.join("main").join("a.psd"), b"tree a").expect("the first tree file");
    fs::write(first.join("main").join("b.psd"), b"tree b").expect("the second tree file");
    run(&mut client(&first, &data, &["tree", "init", "main"])).expect_success();
    run(&mut client(&first, &data, &["tree", "add", "main"])).expect_success();
    run(&mut client(
        &first,
        &data,
        &["track", "main", "--message", "tree"],
    ))
    .expect_success();

    // A file and a tree that only the hash words reach, so what a version below the top and a
    // structure's files come to is not answered by a path fetch made earlier.
    fs::write(first.join("hashed.psd"), b"hashed one").expect("the first hashed save");
    run(&mut client(
        &first,
        &data,
        &["track", "hashed.psd", "--message", "1"],
    ))
    .expect_success();
    fs::write(first.join("hashed.psd"), b"hashed two").expect("the second hashed save");
    run(&mut client(
        &first,
        &data,
        &["track", "hashed.psd", "--message", "2"],
    ))
    .expect_success();

    fs::create_dir_all(first.join("hashed-tree")).expect("a directory to make a tree of");
    fs::write(first.join("hashed-tree").join("x.psd"), b"hash tree x").expect("a tree file");
    fs::write(first.join("hashed-tree").join("y.psd"), b"hash tree y").expect("another tree file");
    run(&mut client(&first, &data, &["tree", "init", "hashed-tree"])).expect_success();
    run(&mut client(&first, &data, &["tree", "add", "hashed-tree"])).expect_success();
    run(&mut client(
        &first,
        &data,
        &["track", "hashed-tree", "--message", "tree"],
    ))
    .expect_success();

    register(&data, ORIGIN, &root);
    let origin = serve_vault(&data, PORT);

    run(&mut client(&first, &data, &["sync"])).expect_success();

    // What the Vault's own Layout, index and store say each entry is made of, which is what the
    // fetch is checked against: the answer comes from the Vault rather than from the run.
    let vault_layout = Layout::open(root.join(LAYOUT_DIR)).expect("the Vault's Layout");
    let vault_index = VCSIndex::create(root.join(INDEX_DIR));
    let vault_store = Vault::at(root.as_path())
        .get_current_rola_storage()
        .expect("the Vault's store");

    // The hashed file's chain, its variants, and the tree only the hash words reach.
    let (_, hashed_version) = entry(&vault_layout, "hashed.psd");
    let hashed_versions = versions(&vault_index, hashed_version).await;
    assert_eq!(
        hashed_versions.len(),
        2,
        "the hashed file is recorded twice, which is a chain of two"
    );
    let hashed_head = storage_of(&vault_index, hashed_versions[0]).await;
    let hashed_older = storage_of(&vault_index, hashed_versions[1]).await;
    let hashed_head_variant = variant_of(&vault_index, hashed_versions[0]).await;
    let hashed_older_variant = variant_of(&vault_index, hashed_versions[1]).await;
    let hashed_older_short = hashed_older_variant.hex()[..7].to_owned();

    let (_, hashed_tree_version) = entry(&vault_layout, "hashed-tree");
    let hashed_tree_variant = variant_of(&vault_index, hashed_tree_version).await;
    let hashed_tree_key = storage_of(&vault_index, hashed_tree_version).await;
    let hashed_structure = TreeReader::new(&vault_store, hashed_tree_key)
        .structure()
        .await
        .expect("the hashed tree's structure");
    let hashed_tree_contents = hashed_structure.content_keys();

    // The second Workspace acts as the same member, so the Vault admits it, and reaches the Vault by
    // name.
    copy_identity(&auth, &second.join(".rola").join("auth"));
    run(&mut client(&second, &data, &["account", NAME])).expect_success();
    run(&mut client(&second, &data, &["bind", &link(ORIGIN, PORT)])).expect_success();
    for workspace in [&third, &fourth, &fifth, &sixth, &seventh] {
        copy_identity(&auth, &workspace.join(".rola").join("auth"));
        run(&mut client(workspace, &data, &["account", NAME])).expect_success();
        run(&mut client(
            workspace,
            &data,
            &["bind", &link(ORIGIN, PORT)],
        ))
        .expect_success();
    }

    // A fetch brings the Vault's whole index down unless `--no-index` says not to, and it is a pull:
    // what only this Workspace's index holds stays here.
    let origin_only = vault_index
        .write(Creator::try_from("only the origin").expect("a creator"))
        .await
        .expect("the origin's object");
    let second_index = VCSIndex::create(second.join(".rola/index"));
    let second_only = second_index
        .write(Creator::try_from("only the second workspace").expect("a creator"))
        .await
        .expect("the second Workspace's object");

    let said = run(&mut client(&second, &data, &["fetch", "--no-index"]));
    let copy = locate_workspace(&second)
        .expect("the second Workspace")
        .readonly_layout_copy(ORIGIN, "truth");
    checked.wants(
        "a fetch without the index still brings the Layout",
        said.success() && copy.is_some(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    checked.wants(
        "a fetch told --no-index leaves the origin's index object out",
        !second_index
            .object_keys()
            .await
            .expect("the second index answers")
            .contains(&origin_only),
        "the origin's object arrived without the index sync",
    );

    let said = run(&mut client(&second, &data, &["fetch"]));
    checked.wants(
        "a fetch brings the origin's whole index down",
        said.success()
            && second_index
                .object_keys()
                .await
                .expect("the second index answers")
                .contains(&origin_only),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    checked.wants(
        "a fetch does not carry this Workspace's index up",
        !vault_index
            .object_keys()
            .await
            .expect("the origin index answers")
            .contains(&second_only),
        "the second Workspace's object reached the origin",
    );

    // A hash names an object of the index: a variant names the content it points at, and a version
    // the variant it fixes. The local check says whether that content is here, before and after.
    let said = run(&mut client(
        &second,
        &data,
        &[
            "vcs-index",
            "can-retrack-offline",
            &hashed_older_variant.hex(),
        ],
    ));
    checked.wants(
        "a variant's content is not here before it is fetched",
        said.success() && said.stdout.trim().ends_with("no"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    let older_version = Key::new(hashed_versions[1]).hex();
    let said = run(&mut client(
        &second,
        &data,
        &["vcs-index", "can-retrack-offline", &older_version],
    ));
    checked.wants(
        "a version's content is not here before it is fetched",
        said.success() && said.stdout.trim().ends_with("no"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    let said = run(&mut client(
        &second,
        &data,
        &["fetch", "--with", &hashed_older_variant.hex(), "--shallow"],
    ));
    checked.wants(
        "a fetch of a variant's hash succeeds",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let presence = held(&second, &[hashed_older, hashed_head]).await;
    checked.wants(
        "the content the variant points at is here",
        presence[0],
        "the variant's content is not in the second Workspace's store",
    );
    checked.wants(
        "a shallow fetch of a variant brings nothing above it",
        !presence[1],
        "a shallow fetch of a variant brought the version above it",
    );

    let said = run(&mut client(
        &second,
        &data,
        &["vcs-index", "can-retrack-offline", &older_version],
    ));
    checked.wants(
        "a version is usable offline once its content is here",
        said.success() && said.stdout.trim().ends_with("yes"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    // The whole chain is what a recursive fetch from the head variant carries: the variant's own
    // content, then the version it points at and every version that one stands on.
    let said = run(&mut client(
        &second,
        &data,
        &["fetch", "--with", &hashed_head_variant.hex(), "--recursive"],
    ));
    checked.wants(
        "a recursive fetch of a variant succeeds",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let presence = held(&second, &[hashed_head, hashed_older]).await;
    checked.wants(
        "a recursive fetch brings the chain behind the version it points at",
        presence.iter().all(|held| *held),
        "a version of the chain is missing from the second Workspace's store",
    );

    // A version's hash names the variant it fixes, so the same content is reachable by either name.
    let head_version = Key::new(hashed_versions[0]).hex();
    let said = run(&mut client(
        &second,
        &data,
        &["fetch", "--with", &head_version, "--shallow"],
    ));
    checked.wants(
        "a fetch of a version's hash succeeds",
        said.success() && said.stdout.contains("Fetched the content of 1 entries"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    // A tree's variant is a structure, and the files it names are the second ask.
    let said = run(&mut client(
        &second,
        &data,
        &[
            "vcs-index",
            "can-retrack-offline",
            &hashed_tree_variant.hex(),
        ],
    ));
    checked.wants(
        "a tree's content is not here before it is fetched",
        said.success() && said.stdout.trim().ends_with("no"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    let said = run(&mut client(
        &second,
        &data,
        &["fetch", "--with", &hashed_tree_variant.hex(), "--shallow"],
    ));
    checked.wants(
        "a fetch of a tree's variant succeeds",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let mut hashed_tree_keys = vec![hashed_tree_key];
    hashed_tree_keys.extend(hashed_tree_contents.iter().copied());
    let presence = held(&second, &hashed_tree_keys).await;
    checked.wants(
        "the tree's structure and the files it names are here",
        presence.iter().all(|held| *held),
        "the tree's structure or one of its files is missing from the second Workspace's store",
    );

    let said = run(&mut client(
        &second,
        &data,
        &[
            "vcs-index",
            "can-retrack-offline",
            &hashed_tree_variant.hex(),
        ],
    ));
    checked.wants(
        "a tree is usable offline once its files are here",
        said.success() && said.stdout.trim().ends_with("yes"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    // The head of a hash names the same object as the whole one.
    let said = run(&mut client(
        &second,
        &data,
        &["fetch", "--with", &hashed_older_short],
    ));
    checked.wants(
        "the head of a hash names its object",
        said.success() && said.stdout.contains("Fetched the content of 1 entries"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    // A hash that names nothing is refused rather than passed over, which is the difference between
    // a hash and a path.
    let unknown = "ab".repeat(32);
    let said = run(&mut client(&second, &data, &["fetch", "--with", &unknown]));
    checked.wants(
        "a hash naming nothing is refused",
        said.code == Some(HASH_MISS),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // A word that names nothing is passed over, which is what a file never recorded is: the run is
    // the fetch of the Layout and nothing more.
    let said = run(&mut client(
        &second,
        &data,
        &["fetch", "--with", "not-there.psd"],
    ));
    checked.wants(
        "a word that names nothing leaves the fetch a fetch",
        said.success() && !said.stdout.contains("Fetched the content"),
        &format!(
            "it ended with {:?} and said {:?}",
            said.code,
            said.stdout.trim()
        ),
    );

    // The two flags say opposite things, and one run may not say both.
    let said = run(&mut client(
        &second,
        &data,
        &["fetch", "--with", "hero.psd", "--recursive", "--shallow"],
    ));
    checked.wants(
        "a run that names both depths is refused",
        said.code == Some(ARGUMENT),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // A tree holding a position with a chain, and a tree holding that tree as a position.
    fs::create_dir_all(first.join("inner")).expect("an inner tree directory");
    fs::write(first.join("inner").join("in.psd"), b"inner file").expect("an inner file");
    fs::write(first.join("inner").join("deep.psd"), b"deep one").expect("a position's first save");
    for args in [
        vec!["tree", "init", "inner"],
        vec!["tree", "add", "inner"],
        vec!["track", "inner/deep.psd", "--message", "deep one"],
        vec!["track", "inner", "--message", "inner one"],
    ] {
        run(&mut client(&first, &data, &args)).expect_success();
    }
    fs::write(first.join("inner").join("deep.psd"), b"deep two").expect("a position's second save");
    for args in [
        vec!["track", "inner/deep.psd", "--message", "deep two"],
        vec!["track", "inner", "--message", "inner two"],
    ] {
        run(&mut client(&first, &data, &args)).expect_success();
    }

    fs::create_dir_all(first.join("outer")).expect("an outer tree directory");
    fs::write(first.join("outer").join("own.psd"), b"outer own").expect("an outer file");
    fs::write(first.join("outer").join("held.psd"), b"outer held").expect("an outer position");
    for args in [
        vec!["tree", "init", "outer"],
        vec!["tree", "add", "outer"],
        vec!["fs-ops", "mv", "inner", "outer/inner"],
        vec!["track", "outer/held.psd", "--message", "held"],
        vec!["track", "outer", "--message", "outer"],
    ] {
        run(&mut client(&first, &data, &args)).expect_success();
    }
    run(&mut client(&first, &data, &["sync"])).expect_success();

    // What the Vault now says about the nested tree, its inner tree position and the position's
    // chain: the keys a fetch of the outer tree has to bring, and the ones only a recursive run
    // should reach.
    let nested_layout = Layout::open(root.join(LAYOUT_DIR)).expect("the Vault's nested Layout");
    let (_, outer_version) = entry(&nested_layout, "outer");
    let outer_root = storage_of(&vault_index, outer_version).await;
    let outer_structure = TreeReader::new(&vault_store, outer_root)
        .structure()
        .await
        .expect("the outer structure");
    let inner_record = outer_structure
        .entry("inner")
        .and_then(librorolala::tree::TreeEntry::record)
        .expect("the inner tree position")
        .clone();
    let inner_id = inner_record.id();
    let inner_version = inner_record.version();
    let inner_projection = *inner_record.projection();
    let inner_structure = TreeReader::new(&vault_store, inner_projection)
        .structure()
        .await
        .expect("the inner structure");
    let deep_record = inner_structure
        .entry("deep.psd")
        .and_then(librorolala::tree::TreeEntry::record)
        .expect("the position inside the inner tree")
        .clone();
    let deep_versions = versions(&vault_index, deep_record.version()).await;
    assert!(
        deep_versions.len() >= 2,
        "the deep position should have two versions"
    );
    let deep_now = storage_of(&vault_index, deep_versions[0]).await;
    let deep_old = storage_of(&vault_index, deep_versions[1]).await;
    let inner_versions = versions(&vault_index, inner_version).await;
    assert!(
        inner_versions.len() >= 2,
        "the inner tree should have two versions"
    );
    let inner_old_root = storage_of(&vault_index, inner_versions[1]).await;
    let mut current_keys = vec![outer_root, inner_projection, deep_now];
    current_keys.extend(outer_structure.content_keys());
    current_keys.extend(inner_structure.content_keys());

    // A path word in a fresh Workspace is read from the fetched copy: the whole outer tree comes
    // with the nodes and content the inner tree position reaches.
    let said = run(&mut client(
        &third,
        &data,
        &["fetch", "--with", "outer", "--shallow"],
    ));
    checked.wants(
        "a tree path word is read from the fetched copy",
        said.success() && said.stdout.contains("Fetched the content of 1 entries"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    let presence = held(&third, &current_keys).await;
    checked.wants(
        "the tree and its nested position's nodes and content are here",
        presence.iter().all(|held| *held),
        "a key of the outer tree or its inner position is missing from the Workspace's store",
    );
    let presence = held(&third, &[deep_old, inner_old_root]).await;
    checked.wants(
        "a shallow tree fetch leaves the position's older chain behind",
        presence.iter().all(|held| !held),
        "a shallow tree fetch brought an older version of a position",
    );
    for version in [outer_version, inner_version] {
        let said = run(&mut client(
            &third,
            &data,
            &["vcs-index", "can-retrack-offline", &Key::new(version).hex()],
        ));
        checked.wants(
            "the tree and its nested position are usable offline after a shallow fetch",
            said.success() && said.stdout.trim().ends_with("yes"),
            &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
        );
    }

    // Recursive reaches the older versions of both trees and of the position's chain.
    let said = run(&mut client(
        &third,
        &data,
        &["fetch", "--with", "outer", "--recursive"],
    ));
    checked.wants(
        "a recursive tree path fetch succeeds",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    let presence = held(&third, &[deep_old, inner_old_root]).await;
    checked.wants(
        "a recursive tree fetch carries the position's older chain",
        presence.iter().all(|held| *held),
        "an older version of the nested tree or its position is missing",
    );

    // A path inside a nested tree position resolves, and a directory word names that position.
    let said = run(&mut client(
        &fourth,
        &data,
        &["fetch", "--with", "outer/inner/deep.psd", "--shallow"],
    ));
    checked.wants(
        "a path inside a nested tree position resolves",
        said.success() && said.stdout.contains("Fetched the content of 1 entries"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    let presence = held(&fourth, &[deep_now]).await;
    checked.wants(
        "the position the nested path names has its content here",
        presence[0],
        "the deep position's content is missing",
    );
    let said = run(&mut client(
        &fourth,
        &data,
        &["fetch", "--with", "outer/inner", "--shallow"],
    ));
    checked.wants(
        "a directory word inside an outer tree names the inner tree position",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    let mut inner_keys = vec![inner_projection, deep_now];
    inner_keys.extend(inner_structure.content_keys());
    let presence = held(&fourth, &inner_keys).await;
    checked.wants(
        "the inner tree position comes with its nodes and content",
        presence.iter().all(|held| *held),
        "a key of the inner tree position is missing",
    );

    // A `Uuid` inside a tree position resolves too, even though the Layout does not name it.
    let said = run(&mut client(
        &fifth,
        &data,
        &["fetch", "--with", &inner_id.to_string(), "--shallow"],
    ));
    checked.wants(
        "a Uuid inside a tree position resolves",
        said.success() && said.stdout.contains("Fetched the content of 1 entries"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    let presence = held(&fifth, &inner_keys).await;
    checked.wants(
        "the entry a nested Uuid names comes with its content",
        presence.iter().all(|held| *held),
        "the entry a nested Uuid names is missing content",
    );

    // `--no-index` refuses a version the index lacks instead of syncing it.
    let said = run(&mut client(
        &sixth,
        &data,
        &["fetch", "--with", "outer", "--shallow", "--no-index"],
    ));
    checked.wants(
        "--no-index refuses a version the index lacks",
        said.code == Some(NO_INDEX),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    checked.wants(
        "the refusal names --no-index",
        said.stderr.contains("--no-index"),
        &said.stderr,
    );
    let sixth_index = VCSIndex::create(sixth.join(".rola/index"));
    let keys = sixth_index
        .object_keys()
        .await
        .expect("the sixth Workspace's index");
    checked.wants(
        "--no-index leaves the index without the target version",
        !keys.contains(&Key::new(outer_version)),
        "the target's version arrived despite --no-index",
    );
    let said = run(&mut client(
        &sixth,
        &data,
        &["fetch", "--with", "outer", "--shallow"],
    ));
    checked.wants(
        "the same fetch without --no-index succeeds",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // With the outer version already in the index and an inner position's version missing,
    // `--no-index` refuses rather than bringing the nested version in.
    let seventh_index = VCSIndex::create(seventh.join(".rola/index"));
    let outer_variant_key = variant_of(&vault_index, outer_version).await;
    let VCSIndexObject::Variant(outer_variant) = vault_index
        .read(outer_variant_key)
        .await
        .expect("the outer variant")
    else {
        panic!("the outer variant object is a variant");
    };
    seventh_index
        .write(outer_variant)
        .await
        .expect("the outer variant into the partial index");
    let VCSIndexObject::Version(outer_version_object) = vault_index
        .read(Key::new(outer_version))
        .await
        .expect("the outer version")
    else {
        panic!("the outer version object is a version");
    };
    seventh_index
        .write(outer_version_object)
        .await
        .expect("the outer version into the partial index");
    let said = run(&mut client(
        &seventh,
        &data,
        &["fetch", "--with", "outer", "--shallow", "--no-index"],
    ));
    checked.wants(
        "--no-index refuses a nested position version the index lacks",
        said.code == Some(NO_INDEX) && said.stderr.contains("--no-index"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    let keys = seventh_index
        .object_keys()
        .await
        .expect("the seventh Workspace's index");
    checked.wants(
        "the refused nested fetch leaves the partial index as it was",
        !keys.contains(&Key::new(inner_version)),
        "the inner position's version arrived despite --no-index",
    );
    // The same partial index with the fetch allowed to sync: the workflow itself must bring the
    // nested position's version in, even though the outer target version was already here.
    let request = FetchWithRequest {
        common: Common {
            workspace: seventh.clone(),
            account: NAME.to_owned(),
            target: Target::Named {
                name: ORIGIN.to_owned(),
            },
            offline: false,
            force: false,
            concurrency: 4,
            labels: Labels::default(),
        },
        words: vec![Key::new(outer_version).hex()],
        recursive: false,
        no_index: false,
    };
    let progress = rorolala_utils_progress::Progress::silent();
    let cancellation = Cancellation::new();
    let outcome = std::thread::spawn(move || request.fetch_with(&progress, &cancellation))
        .join()
        .expect("the fetch thread finished");
    checked.wants(
        "a direct fetch with a partial index syncs a nested position's version",
        outcome.is_ok(),
        &format!("it ended with {outcome:?}"),
    );
    let keys = seventh_index
        .object_keys()
        .await
        .expect("the seventh Workspace's synced index");
    checked.wants(
        "the nested position's version arrives in the index",
        keys.contains(&Key::new(inner_version)),
        "the inner position's version is still missing from the index",
    );
    let presence = held(&seventh, &current_keys).await;
    checked.wants(
        "the direct fetch brings the outer tree and its nested position whole",
        presence.iter().all(|held| *held),
        "a key of the outer tree or its nested position is missing",
    );
    origin.stop();
    checked.report();
}

/// The version `path` names in `layout`, and the `Uuid` at it.
fn entry(layout: &Layout, path: &str) -> (Uuid, [u8; 32]) {
    let path = LayoutPath::new(path).expect("a path");
    let id = layout.id_of(&path).expect("an entry at the path");

    (id, layout.entry(id).expect("the entry's data").version())
}

/// The store key the version `version` names, as the index says.
async fn storage_of(index: &VCSIndex, version: [u8; 32]) -> Key {
    let object = index.read(Key::new(version)).await.expect("the version");
    let VCSIndexObject::Version(version) = object else {
        panic!("the index holds no version under the key the Layout names");
    };

    let object = index
        .read(Key::new(*version.variant()))
        .await
        .expect("the variant");
    let VCSIndexObject::Variant(variant) = object else {
        panic!("the index holds no variant under the version's name");
    };

    Key::new(*variant.storage_hash())
}

/// The versions the chain from `head` back to its root names, head first.
async fn versions(index: &VCSIndex, head: [u8; 32]) -> Vec<[u8; 32]> {
    let mut chain = Vec::new();
    let mut at = head;

    loop {
        let object = index.read(Key::new(at)).await.expect("the version");
        let VCSIndexObject::Version(version) = object else {
            break;
        };
        // The root is the version every chain ends at rather than one of its own.
        if version.is_root() {
            break;
        }

        chain.push(at);

        let object = index
            .read(Key::new(*version.variant()))
            .await
            .expect("the variant");
        let VCSIndexObject::Variant(variant) = object else {
            break;
        };

        at = *variant.base_version();
    }

    chain
}

/// The variant a version fixes, as its key.
async fn variant_of(index: &VCSIndex, version: [u8; 32]) -> Key {
    let object = index.read(Key::new(version)).await.expect("the version");
    let VCSIndexObject::Version(version) = object else {
        panic!("the index holds no version under the key the Layout names");
    };

    Key::new(*version.variant())
}

/// Which of `keys` the store of `workspace` holds.
async fn held(workspace: &Path, keys: &[Key]) -> Vec<bool> {
    let store = locate_workspace(workspace)
        .expect("the Workspace the run was made in")
        .storage_set()
        .expect("the Workspace's store");
    let presence = store
        .contains_keys(keys)
        .await
        .expect("which keys are held");

    (0..keys.len()).map(|at| presence.held(at)).collect()
}

/// A command against `workspace`, acting as the machine's account and said in English.
fn client(workspace: &Path, data: &Path, args: &[&str]) -> Command {
    let mut command = command("rola");

    command
        .current_dir(workspace)
        .env("XDG_DATA_HOME", data)
        .env("ROLA_DATA_HOME", data)
        // What the run says is checked, so it is said in one language rather than whichever one
        // the machine happens to be set to.
        .env("ROLA_LANG", "en")
        .args(args);

    command
}

/// The link the Vault registered under `namespace` is reached by, on `port`.
fn link(namespace: &str, port: u16) -> String {
    format!("rola://127.0.0.1:{port}/{namespace}")
}

/// Writes the key pair `name` names under `dir`.
fn pair(dir: &Path, name: &str) {
    fs::create_dir_all(dir).expect("the keys directory");
    let private = dir.join(format!("{name}.pem"));
    let public = dir.join(format!("{name}.pub"));

    run(Command::new("openssl")
        .args(["genpkey", "-algorithm", "ed25519", "-out"])
        .arg(&private))
    .expect_success();
    run(Command::new("openssl")
        .args(["pkey", "-in"])
        .arg(&private)
        .args(["-pubout", "-out"])
        .arg(&public))
    .expect_success();
}

/// Copies the pair an account is, so a second Workspace acts as the same member.
fn copy_identity(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("the keys directory");
    for name in [format!("{NAME}.pem"), format!("{NAME}.pub")] {
        fs::copy(from.join(&name), to.join(&name))
            .unwrap_or_else(|error| panic!("copying {}: {error}", from.join(&name).display()));
    }
}

/// Puts the public half of the pair `name` names, kept under `keys`, where `vault` admits it.
fn publish(keys: &Path, vault: &Path, name: &str) {
    let public = keys.join(format!("{name}.pub"));
    let admitted = vault.join(KEYS_DIR);

    fs::create_dir_all(&admitted).expect("the Vault's keys directory");
    fs::copy(&public, admitted.join(format!("{name}.pub")))
        .unwrap_or_else(|error| panic!("publishing {}: {error}", public.display()));
}

/// Serves the Vault the namespace names, and waits until it is listening.
///
/// The daemon belongs to the machine, so it is told where it sits through the user's own data
/// directory: the sandbox's holds the table, which may name more than one Vault, and the account it
/// proves itself with.
fn serve_vault(data: &Path, port: u16) -> Serving {
    serve(
        command("rola-daemon")
            .arg("--port")
            .arg(port.to_string())
            .env("XDG_DATA_HOME", data)
            .env("ROLA_DATA_HOME", data),
        ("127.0.0.1", port),
        STARTUP,
    )
}

/// Adds `namespace` naming `dir` to the table the daemons read, and gives them an account of their
/// own.
fn register(data: &Path, namespace: &str, dir: &Path) {
    let registry = librorolala::location::user_data_dir_in(&data)
        .join("daemon")
        .join("registry.toml");

    fs::create_dir_all(registry.parent().expect("the daemon's directory"))
        .expect("the daemon's directory");

    let mut table = fs::read_to_string(&registry).unwrap_or_default();
    table.push_str(&format!("{namespace} = {dir:?}\n"));
    fs::write(&registry, table).expect("the namespace table");

    let keys = librorolala::location::user_data_dir_in(&data).join("keys");
    if !keys.join("daemon.pem").is_file() {
        pair(&keys, "daemon");
    }
}

/// What was asked of the commands, and how many of the questions were answered as they should be.
#[derive(Default)]
struct Checked {
    /// How many questions were asked.
    asked: usize,
    /// Which of them were answered with something other than what was wanted.
    wrong: Vec<String>,
}

impl Checked {
    /// Counts a question, and records it as wrong when it was not answered as it should be.
    fn wants(&mut self, question: &str, answered: bool, said: &str) {
        self.asked += 1;

        if !answered {
            self.wrong.push(format!("{question}, {said}"));
        }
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
