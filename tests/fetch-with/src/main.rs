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
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use librorolala::layout::{Layout, LayoutPath};
use librorolala::storage::{Codec, Key};
use librorolala::tree::TreeReader;
use librorolala::vault::{INDEX_DIR, KEYS_DIR, LAYOUT_DIR, Vault};
use librorolala::vcs::{Creator, VCSIndex, VCSIndexObject};
use librorolala::workspace::{Workspace, locate_workspace};
use librorolala::write::fetch_with::FetchWithRequest;
use librorolala::write::refresh::RefreshRequest;
use librorolala::write::request::{Common, Target};
use librorolala::write::{Cancellation, Labels};
use rorolala_utils_sandbox::{Guard, command, run};
use uuid::Uuid;

/// The port the Vault holding the work serves on.
const PORT: u16 = 7945;

/// The port the second Vault that serves a copied Layout and index serves on.
const PRIMARY_PORT: u16 = 7946;

/// The port the second Vault that holds some of the work serves on.
const MIRROR_PORT: u16 = 7947;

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
    let eighth = sandbox.join("ws8");
    let ninth = sandbox.join("ws9");
    let tenth = sandbox.join("ws10");
    let eleventh = sandbox.join("ws11");
    let twelfth = sandbox.join("ws12");

    let mut checked = Checked::default();

    // A Vault holding everything the work is made of, and the two Workspaces that reach it.
    Vault::create(&root).unwrap_or_else(|error| panic!("making {}: {error:?}", root.display()));
    Workspace::create(&first)
        .unwrap_or_else(|error| panic!("making {}: {error:?}", first.display()));
    Workspace::create(&second)
        .unwrap_or_else(|error| panic!("making {}: {error:?}", second.display()));
    for workspace in [
        &third, &fourth, &fifth, &sixth, &seventh, &eighth, &ninth, &tenth, &eleventh, &twelfth,
    ] {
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

    // A tree with several directories side by side and a file in each: the nodes one level holds
    // are what a fetch of it has to ask for together.
    fs::create_dir_all(first.join("wide")).expect("a directory to make a tree of");
    for index in 0..8 {
        let directory = first.join("wide").join(format!("d{index}"));
        fs::create_dir_all(&directory).expect("a directory in the tree");
        fs::write(directory.join("f.psd"), format!("wide file {index}")).expect("a tree file");
    }
    for args in [
        vec!["tree", "init", "wide"],
        vec!["tree", "add", "wide"],
        vec!["track", "wide", "--message", "wide"],
    ] {
        run(&mut client(&first, &data, &args)).expect_success();
    }
    fs::write(first.join("wide/d0/f.psd"), b"wide changed").expect("the changed tree file");
    for args in [
        vec!["tree", "add", "wide"],
        vec!["track", "wide", "--message", "wide two"],
    ] {
        run(&mut client(&first, &data, &args)).expect_success();
    }

    register(&data, ORIGIN, &root);
    let origin = serve_vault(&data, PORT, &sandbox.join("rola-daemon.log"));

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
    let (_, hero_version) = entry(&vault_layout, "hero.psd");
    let hero_key = storage_of(&vault_index, hero_version).await;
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
    for workspace in [&third, &fourth, &fifth, &sixth, &seventh, &eighth] {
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

    // A single-key fetch asks the Vault about the keys it needs, not for a listing of the store,
    // and a `--with` run whose index is already here does not sync the index before it.
    run(&mut client(&eighth, &data, &["fetch"])).expect_success();
    let before = origin.mark();
    let said = run(&mut client(
        &eighth,
        &data,
        &["fetch", "--with", "hero.psd", "--shallow"],
    ));
    let window = origin.since(before);
    checked.wants(
        "a single-key fetch succeeds",
        said.success() && said.stdout.contains("Fetched the content of 1 entries"),
        &format!(
            "it ended with {:?}: {} / {}",
            said.code,
            said.stdout.trim(),
            said.stderr.trim()
        ),
    );
    checked.wants(
        "a single-key fetch asks presence for the target key rather than listing the store",
        started(&window, "remote-presence") >= 1 && started(&window, "ls-remote") == 0,
        &format!("the Vault logged:\n{window}"),
    );
    checked.wants(
        "a fetch with --with whose index is here does not sync the index before fetching content",
        started(&window, "sync-index-all") == 0,
        &format!("the Vault logged:\n{window}"),
    );

    // A tree with several directories at one level asks for that level's nodes together, so the
    // number of presence and carrying requests does not grow with the number of directories.
    let before = origin.mark();
    let said = run(&mut client(
        &eighth,
        &data,
        &["fetch", "--with", "wide", "--shallow"],
    ));
    let window = origin.since(before);
    checked.wants(
        "a multi-directory tree fetch succeeds",
        said.success() && said.stdout.contains("Fetched the content of 1 entries"),
        &format!(
            "it ended with {:?}: {} / {}",
            said.code,
            said.stdout.trim(),
            said.stderr.trim()
        ),
    );
    checked.wants(
        "a multi-directory tree fetch asks for one level of nodes per request",
        started(&window, "remote-presence") == 3 && started(&window, "sync-hashes") == 3,
        &format!("the Vault logged:\n{window}"),
    );
    checked.wants(
        "a multi-directory tree fetch lists nothing and leaves the synced index alone",
        started(&window, "ls-remote") == 0 && started(&window, "sync-index-all") == 0,
        &format!("the Vault logged:\n{window}"),
    );

    // A tree target whose head version and variant are local while its older chain is not: the
    // bring moves the index down once and brings the older tree content the chain stands on.
    copy_identity(&auth, &tenth.join(".rola").join("auth"));
    run(&mut client(&tenth, &data, &["account", NAME])).expect_success();
    run(&mut client(&tenth, &data, &["bind", &link(ORIGIN, PORT)])).expect_success();
    run(&mut client(&tenth, &data, &["fetch", "--no-index"])).expect_success();
    let tenth_index = VCSIndex::create(tenth.join(".rola/index"));
    let (_, wide_head_version) = entry(&vault_layout, "wide");
    let wide_head_variant = variant_of(&vault_index, wide_head_version).await;
    let VCSIndexObject::Version(wide_head_object) = vault_index
        .read(Key::new(wide_head_version))
        .await
        .expect("the head wide version")
    else {
        panic!("the head wide object is a version");
    };
    let VCSIndexObject::Variant(wide_head_variant_object) = vault_index
        .read(wide_head_variant)
        .await
        .expect("the head wide variant")
    else {
        panic!("the head wide variant object is a variant");
    };
    let wide_older_version = *wide_head_variant_object.base_version();
    let wide_older_variant = variant_of(&vault_index, wide_older_version).await;
    let wide_older_root = storage_of(&vault_index, wide_older_version).await;
    tenth_index
        .write(wide_head_object)
        .await
        .expect("the head version into the tenth index");
    tenth_index
        .write(wide_head_variant_object)
        .await
        .expect("the head variant into the tenth index");

    let before = origin.mark();
    let said = run(&mut client(&tenth, &data, &["bring", "wide"]));
    let window = origin.since(before);
    checked.wants(
        "a bring of a tree whose index holds only its head version succeeds",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    checked.wants(
        "a tree bring whose older chain is missing syncs the index down once",
        started(&window, "sync-index-all") == 1,
        &format!("the Vault logged:\n{window}"),
    );
    let keys = tenth_index
        .object_keys()
        .await
        .expect("the tenth Workspace's synced index");
    checked.wants(
        "the older tree version and variant arrive with the synced index",
        keys.contains(&Key::new(wide_older_version)) && keys.contains(&wide_older_variant),
        "the older tree version or variant is still missing from the tenth index",
    );
    let older_held = held(&tenth, &[wide_older_root]).await;
    checked.wants(
        "the older tree structure the chain names is here after the bring",
        older_held[0],
        "the older tree structure is missing from the tenth Workspace's store",
    );
    let said = run(&mut client(&tenth, &data, &["retrack", "wide", "~1"]));
    checked.wants(
        "the pointer moves back with the older tree content",
        said.success()
            && fs::read(tenth.join("wide/d0/f.psd")).is_ok_and(|bytes| bytes == b"wide file 0"),
        &format!(
            "it ended with {:?}: {} / {}",
            said.code,
            said.stdout.trim(),
            said.stderr.trim()
        ),
    );

    // Two more Vaults: one holds the Layout and index with no content, the other the content alone.
    // The fetch asks the primary whether it holds the key, and takes the content only from the
    // Vault that does.
    let primary_root = sandbox.join("primary");
    let mirror_root = sandbox.join("mirror");
    for vault in [&primary_root, &mirror_root] {
        Vault::create(vault)
            .unwrap_or_else(|error| panic!("making {}: {error:?}", vault.display()));
    }
    copy_dir(&root.join(LAYOUT_DIR), &primary_root.join(LAYOUT_DIR));
    copy_dir(&root.join(INDEX_DIR), &primary_root.join(INDEX_DIR));
    publish(&auth, &primary_root, NAME);
    publish(&auth, &mirror_root, NAME);
    register(&data, "primary", &primary_root);
    register(&data, "mirror", &mirror_root);
    let primary = serve_vault(
        &data,
        PRIMARY_PORT,
        &sandbox.join("rola-daemon-primary.log"),
    );
    let mirror = serve_vault(&data, MIRROR_PORT, &sandbox.join("rola-daemon-mirror.log"));
    let mirror_store = Vault::at(mirror_root.as_path())
        .get_current_rola_storage()
        .expect("the mirror's store");
    let bytes = vault_store
        .read_object(&hero_key)
        .await
        .expect("the origin's hero content");
    let placed = mirror_store
        .write_object(&bytes, Codec::Raw)
        .await
        .expect("the mirror takes the hero content");
    assert_eq!(
        placed, hero_key,
        "the mirror keeps the content under its own key"
    );

    copy_identity(&auth, &ninth.join(".rola").join("auth"));
    run(&mut client(&ninth, &data, &["account", NAME])).expect_success();
    run(&mut client(
        &ninth,
        &data,
        &["bind", &link("primary", PRIMARY_PORT), "primary"],
    ))
    .expect_success();
    run(&mut client(
        &ninth,
        &data,
        &[
            "bind",
            &link("mirror", MIRROR_PORT),
            "mirror",
            "--no-set-default-vault",
        ],
    ))
    .expect_success();
    run(&mut client(&ninth, &data, &["fetch"])).expect_success();
    let before_primary = primary.mark();
    let before_mirror = mirror.mark();
    let said = run(&mut client(
        &ninth,
        &data,
        &["fetch", "--with", "hero.psd", "--shallow"],
    ));
    let primary_window = primary.since(before_primary);
    let mirror_window = mirror.since(before_mirror);
    checked.wants(
        "a fetch whose primary Vault lacks the content succeeds from the Vault that holds it",
        said.success() && said.stdout.contains("Fetched the content of 1 entries"),
        &format!(
            "it ended with {:?}: {} / {}",
            said.code,
            said.stdout.trim(),
            said.stderr.trim()
        ),
    );
    let content_held = held(&ninth, &[hero_key]).await;
    checked.wants(
        "the content of the target is here after it came from the second Vault",
        content_held[0],
        "the hero content is missing from the ninth Workspace's store",
    );
    checked.wants(
        "only the Vault holding the content is asked to carry it",
        started(&mirror_window, "remote-presence") >= 1
            && started(&mirror_window, "sync-hashes") >= 1
            && started(&primary_window, "remote-presence") >= 1
            && started(&primary_window, "sync-hashes") == 0,
        &format!("the primary logged:\n{primary_window}\nthe mirror logged:\n{mirror_window}"),
    );
    checked.wants(
        "the fetch names the Vault that handed the content over",
        said.stderr.contains("mirror"),
        &format!("it said: {}", said.stderr.trim()),
    );
    checked.wants(
        "neither Vault was listed for the target keys",
        started(&primary_window, "ls-remote") == 0 && started(&mirror_window, "ls-remote") == 0,
        &format!("the primary logged:\n{primary_window}\nthe mirror logged:\n{mirror_window}"),
    );

    primary.stop();
    mirror.stop();

    // A Workspace that refreshes a tree after only an ordinary fetch still gets the content the
    // Vault moved a position to, and records the version change in the tree's staging area.
    copy_identity(&auth, &eleventh.join(".rola").join("auth"));
    run(&mut client(&eleventh, &data, &["account", NAME])).expect_success();
    run(&mut client(&eleventh, &data, &["bind", &link(ORIGIN, PORT)])).expect_success();
    copy_identity(&auth, &twelfth.join(".rola").join("auth"));
    run(&mut client(&twelfth, &data, &["account", NAME])).expect_success();
    run(&mut client(&twelfth, &data, &["bind", &link(ORIGIN, PORT)])).expect_success();

    fs::create_dir_all(first.join("fresh")).expect("a directory to make a tree of");
    fs::write(first.join("s.txt"), b"s-one").expect("a position's first save");
    run(&mut client(
        &first,
        &data,
        &[
            "track",
            "s.txt",
            "--message",
            "s one",
            "--no-editor",
        ],
    ))
    .expect_success();
    run(&mut client(&first, &data, &["sync"])).expect_success();
    fs::rename(first.join("s.txt"), first.join("fresh/s.txt"))
        .expect("the Layout file moves into the tree directory");
    run(&mut client(
        &first,
        &data,
        &["layout", "path", "move", "s.txt", "fresh/s.txt"],
    ))
    .expect_success();
    run(&mut client(
        &first,
        &data,
        &["tree", "init", "fresh", "--force"],
    ))
    .expect_success();
    run(&mut client(
        &first,
        &data,
        &[
            "track",
            "fresh",
            "--message",
            "tree one",
            "--no-editor",
        ],
    ))
    .expect_success();
    run(&mut client(&first, &data, &["sync"])).expect_success();

    run(&mut client(&eleventh, &data, &["fetch"])).expect_success();
    let said = run(&mut client(&eleventh, &data, &["bring", "fresh"]));
    checked.wants(
        "a tree is brought into the refreshing Workspace",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    checked.wants(
        "the brought tree holds the position's old content",
        fs::read(eleventh.join("fresh/s.txt")).is_ok_and(|bytes| bytes == b"s-one"),
        "the brought tree does not hold the old content",
    );

    run(&mut client(&twelfth, &data, &["fetch"])).expect_success();
    let said = run(&mut client(&twelfth, &data, &["bring", "s.txt"]));
    checked.wants(
        "the Layout entry is brought into the advancing Workspace",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    fs::write(twelfth.join("s.txt"), b"s-two").expect("a position's second save");
    run(&mut client(
        &twelfth,
        &data,
        &[
            "track",
            "s.txt",
            "--message",
            "s two",
            "--no-editor",
        ],
    ))
    .expect_success();
    run(&mut client(&twelfth, &data, &["sync"])).expect_success();

    run(&mut client(&eleventh, &data, &["fetch"])).expect_success();
    checked.wants(
        "an ordinary fetch leaves the old content in the work",
        fs::read(eleventh.join("fresh/s.txt")).is_ok_and(|bytes| bytes == b"s-one"),
        "an ordinary fetch rewrote the work",
    );

    let request = RefreshRequest::new(
        Common {
            workspace: eleventh.clone(),
            account: NAME.to_owned(),
            target: Target::Tracked,
            offline: false,
            force: false,
            concurrency: 1,
            labels: Labels::default(),
        },
        eleventh.join("fresh").display().to_string(),
    );
    let refreshed = std::thread::spawn(move || {
        let progress = rorolala_utils_progress::Progress::silent();
        let cancellation = Cancellation::default();

        request.run(&progress, &cancellation)
    })
    .join()
    .expect("the refresh thread finished");
    checked.wants(
        "a refresh after an ordinary fetch succeeds and moves the position",
        refreshed.as_ref().is_ok_and(|done| {
            done.updated == vec!["s.txt".to_owned()]
                && done.blocked.is_empty()
                && done.unknown.is_empty()
        }),
        &format!("it ended with {refreshed:?}"),
    );
    checked.wants(
        "the refreshed position holds the Vault's new content",
        fs::read(eleventh.join("fresh/s.txt")).is_ok_and(|bytes| bytes == b"s-two"),
        "the new content was not written into the work",
    );
    let updates = fs::read_to_string(eleventh.join("fresh/.rola-tree/staging/entries"))
        .unwrap_or_default();
    checked.wants(
        "the refresh stages the position's version change",
        updates.lines().any(|line| line.starts_with("V\ts.txt\t")),
        &updates,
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

/// Copies the directory tree `from` to `to`, making `to` where it is not there.
fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("the copied directory");

    for entry in fs::read_dir(from).expect("the copied directory's entries") {
        let entry = entry.expect("an entry of the copied directory");
        let target = to.join(entry.file_name());

        if entry.file_type().expect("a file type").is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("a copied file");
        }
    }
}

/// A running daemon and the log it writes, so a run's exchange can be read back by action.
struct LoggedServing {
    /// The daemon process, stopped when this goes away.
    child: Child,
    /// Where the daemon writes its log.
    log: PathBuf,
}

impl LoggedServing {
    /// How many bytes the log holds now, so a later read names only what followed.
    fn mark(&self) -> u64 {
        fs::metadata(&self.log).map_or(0, |metadata| metadata.len())
    }

    /// What the daemon logged after `from`.
    fn since(&self, from: u64) -> String {
        let bytes = fs::read(&self.log).unwrap_or_default();
        let from = usize::try_from(from).unwrap_or(usize::MAX);

        String::from_utf8_lossy(bytes.get(from..).unwrap_or_default()).into_owned()
    }

    /// Stops the daemon now rather than when this goes out of scope.
    fn stop(mut self) {
        self.shut();
    }

    /// Kills the daemon and waits for it to be gone.
    fn shut(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for LoggedServing {
    fn drop(&mut self) {
        self.shut();
    }
}

/// Serves the Vault the namespace names, waits until it is listening, and keeps its log.
///
/// The daemon belongs to the machine, so it is told where it sits through the user's own data
/// directory: the sandbox's holds the table, which may name more than one Vault, and the account it
/// proves itself with. Its log is kept in a file so a run's actions can be read back by id.
fn serve_vault(data: &Path, port: u16, log: &Path) -> LoggedServing {
    let file = fs::File::create(log).expect("the daemon's log file");
    let mut child = command("rola-daemon")
        .arg("--port")
        .arg(port.to_string())
        .env("XDG_DATA_HOME", data)
        .env("ROLA_DATA_HOME", data)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(file))
        .spawn()
        .expect("rola-daemon starts");

    let deadline = Instant::now() + STARTUP;
    loop {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return LoggedServing {
                child,
                log: log.to_path_buf(),
            };
        }

        if let Ok(Some(exit)) = child.try_wait() {
            let logged = fs::read_to_string(log).unwrap_or_default();
            panic!("rola-daemon stopped before it listened: {exit}\n{logged}");
        }

        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let logged = fs::read_to_string(log).unwrap_or_default();
            panic!("rola-daemon was not listening within {STARTUP:?}\n{logged}");
        }

        std::thread::sleep(Duration::from_millis(20));
    }
}

/// How many times `api` started in `window`, as the daemon logged it.
fn started(window: &str, api: &str) -> usize {
    let id = librorolala::APIS
        .iter()
        .find(|(name, _, _)| *name == api)
        .map_or_else(
            || panic!("the build serves the `{api}` API"),
            |(_, _, id)| *id,
        );

    window.matches(&format!("action {id} started")).count()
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
