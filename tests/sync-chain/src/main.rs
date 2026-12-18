//! `sync-chain`: a version chain crosses whole, for a file and for a tree.
//!
//! What a run tells the Vault it holds is a whole chain of versions, and a version is only a meaning
//! once what it stored is in the store that names it. So a push has to carry the content of *every*
//! version in the chain it moves, not just the version at the top, otherwise the chain crosses, the
//! content below it does not, and a later run that moves a pointer back finds a name nothing can
//! produce.
//!
//! The shape is the one a person meets, for a file and again for a tree: one workspace makes two
//! versions and syncs them; a second workspace, which holds none of it, brings it in and moves its
//! pointer back one version. That last step needs the content and the structure of the version below
//! the top, and it can only work if the push and the bring carried them.
//!
//! A program rather than a `#[test]` for the same reason the other suites are: it runs the built
//! programs the way a caller meets them, over a real socket, with a real daemon serving a real Vault.

use std::fs;
use std::net::TcpStream;
use std::path::Path;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use std::time::{Duration, Instant};

use librorolala::vault::{KEYS_DIR, Vault};
use librorolala::workspace::Workspace;
use rorolala_utils_sandbox::{Guard, Ran, command, run};

/// The port the Vault serves on.
const PORT: u16 = 7943;

/// The namespace the Vault is registered under.
const NAMESPACE: &str = "chain";

/// The account the client acts as, which is a member of the Vault.
const NAME: &str = "rootuser";

/// The name the Workspaces know the Vault by.
const VAULT_NAME: &str = "origin";

/// How long the Vault is waited for before it is given up on.
const STARTUP: Duration = Duration::from_secs(10);

/// Where the file sits in a Layout: what a bring names it by.
const REMOTE_PATH: &str = "hero.psd";

/// Where a bring puts it on disk, below the Workspace it is brought into.
const LOCAL_PATH: &str = "hero.psd";

fn main() {
    let sandbox = Guard::new("sync-chain");
    let data = sandbox.join("data");
    let root = sandbox.join("root");
    let first = sandbox.join("ws1");
    let second = sandbox.join("ws2");
    let third = sandbox.join("ws3");
    let stranger = sandbox.join("ws4");
    let bare = sandbox.join("ws5");

    let mut checked = Checked::default();

    // A Vault that can be served, and one identity admitted to it.
    Vault::create(&root).unwrap_or_else(|error| panic!("making {}: {error:?}", root.display()));
    Workspace::create(&first)
        .unwrap_or_else(|error| panic!("making {}: {error:?}", first.display()));
    let auth = first.join(".rola").join("auth");
    pair(&auth, NAME);
    publish(&auth, &root, NAME);

    run(&mut client(&first, &data, &["account", NAME])).expect_success();
    run(&mut client(&first, &data, &["bind", &link()])).expect_success();

    // Two versions of one file, both cut into chunks: a content kept as chunks is the case a chain
    // below the top is lost for, since what the top names is one manifest and what the version below
    // names is another.
    let file = first.join("hero.psd");
    let older = psd(1);
    let newer = psd(2);

    fs::write(&file, &older).expect("the first save");
    let said = run(&mut client(
        &first,
        &data,
        &["track", ".", "--message", "1"],
    ));
    checked.wants(
        "the first version is recorded",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    fs::write(&file, &newer).expect("the second save");
    let said = run(&mut client(
        &first,
        &data,
        &["track", ".", "--message", "2"],
    ));
    checked.wants(
        "the second version is recorded",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    // One version of the file is one content, so a chain of two is two manifests in the Vault, and
    // a run that carried only the top of the chain leaves one.
    let serving = serve_vault(&data, &root);

    let said = run(&mut client(&first, &data, &["sync"]));
    checked.wants(
        "the first workspace syncs",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(
        &first,
        &data,
        &["storage", "ls-remote-manifests", VAULT_NAME],
    ));
    let manifests = said
        .stdout
        .lines()
        .filter(|line| !line.trim().is_empty())
        .count();
    checked.wants(
        "the Vault holds a manifest for every version of the chain",
        said.success() && manifests == 2,
        &format!(
            "it listed {manifests} manifest(s) ({:?}): {}",
            said.code,
            said.stderr.trim()
        ),
    );

    // A second workspace, holding none of what the first made. It acts as the same account: an
    // account is the machine's, and two workspaces that made a pair each would be two members with
    // one name, which the Vault is right to refuse.
    Workspace::create(&second)
        .unwrap_or_else(|error| panic!("making {}: {error:?}", second.display()));
    copy_identity(
        &first.join(".rola").join("auth"),
        &second.join(".rola").join("auth"),
    );

    run(&mut client(&second, &data, &["account", NAME])).expect_success();
    run(&mut client(&second, &data, &["bind", &link()])).expect_success();
    let said = run(&mut client(&second, &data, &["fetch"]));
    checked.wants(
        "the second workspace fetches the Vault's Layout",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let before = serving.mark();
    let said = run(&mut client(&second, &data, &["bring", REMOTE_PATH, "."]));
    let window = serving.since(before);
    checked.wants(
        "the file is brought in as the Vault holds it",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    checked.wants(
        "a bring whose index already holds the target asks for no index sync",
        started(&window, "sync-index-all") == 0,
        &format!("the Vault logged:\n{window}"),
    );
    checked.wants(
        "a bring asks presence for its target keys rather than listing the store",
        started(&window, "remote-presence") >= 1 && started(&window, "ls-remote") == 0,
        &format!("the Vault logged:\n{window}"),
    );

    let brought_in = second.join(LOCAL_PATH);
    checked.wants(
        "the content the bring needed was brought whole",
        fs::read(&brought_in).is_ok_and(|bytes| bytes == newer),
        "the file at the Vault's path is not what the Vault holds",
    );

    // Moving the pointer back one version needs the version below the top, the content a run that
    // carried only the top of the chain never sent.
    let said = run(&mut client(&second, &data, &["retrack", LOCAL_PATH]));
    checked.wants(
        "the pointer moves back to the version below the top",
        said.success(),
        &format!(
            "it ended with {:?}: {} / {}",
            said.code,
            said.stdout.trim(),
            said.stderr.trim()
        ),
    );
    checked.wants(
        "the version moved back to is the content that version stored",
        fs::read(&brought_in).is_ok_and(|bytes| bytes == older),
        "the file the pointer was moved to is not what the version below the top stored",
    );

    // The version the second Workspace moved back to is one the Vault is ahead on, so publishing it
    // is a rewind: the default direction pulls it down instead, and only a run that says so moves
    // the Vault's entry back.
    rewind(&second, &third, &data, &older, &mut checked);

    // A bring into a Workspace whose index lacks the target version syncs the index down once,
    // and only down: what only the local index holds stays local.
    index_on_demand(&first, &bare, &data, &older, &serving, &mut checked);

    // A tree is one entry whose version names a structure, and the structure names its files. The
    // same chain question applies to it: every version of the tree uploaded, every version's inside
    // has to cross, or a new Workspace can see an older version and not put its content back.
    tree_chain(&first, &second, &data, &mut checked);
    position_grounding(&first, &second, &data, &mut checked);

    // A run that cannot be carried out must say so, which is what the confirmation at the end of a
    // direction is for. It cannot be made to fail from outside: the Vault makes its own directories
    // as it opens, so taking one away is not taking away its ability to write. What the detector
    // itself does with content that is gone is covered by the store's own tests, where a chunk can
    // be taken away directly.

    // An entry another account holds is one this run may not move back. The account is chosen for
    // the machine rather than for one Workspace, so this runs last: every run after it would act as
    // the other member.
    if let Some(said) = held_by_another(&stranger, &root, &data) {
        checked.wants(
            "a path this account does not hold is refused rather than moved back",
            said.code == Some(230),
            &format!(
                "it ended with {:?}: {} / {}",
                said.code,
                said.stdout.trim(),
                said.stderr.trim()
            ),
        );
    }

    serving.stop();
    checked.report();
}

/// A version the Vault is ahead on is published over it, and what it stored is still there after.
///
/// The second Workspace holds the version below the top, which is the direction a sync pulls down by
/// default. `--rewind-path` is the run that says to publish it instead: the plan is shown first, a
/// run nothing answers writes nothing, and the forced run moves the Vault's entry back. A third
/// Workspace, holding nothing, is what proves the Vault really is at the older version: what it
/// brings is what that version stored.
fn rewind(second: &Path, third: &Path, data: &Path, older: &[u8], checked: &mut Checked) {
    // What would move back is drawn before it is asked about, and a dry run writes nothing.
    let said = run(&mut client(
        second,
        data,
        &["sync", "--rewind-path", LOCAL_PATH, "--dry-run", "--json"],
    ));
    checked.wants(
        "the dry run names the entry as a rewind",
        said.success() && said.stdout.contains("rewind"),
        &format!(
            "it ended with {:?}: {} / {}",
            said.code,
            said.stdout.trim(),
            said.stderr.trim()
        ),
    );

    // A rewind asks before it moves shared history back, and a run nothing can answer is declined
    // rather than guessed at. A suite hands its runs no input, so this is a run with no one there.
    let said = run(&mut client(
        second,
        data,
        &["sync", "--rewind-path", LOCAL_PATH],
    ));
    checked.wants(
        "a rewind nothing answered is declined and writes nothing",
        said.code == Some(3),
        &format!(
            "it ended with {:?}: {} / {}",
            said.code,
            said.stdout.trim(),
            said.stderr.trim()
        ),
    );

    // `--force` is what answers the question the way it answers every other.
    let said = run(&mut client(
        second,
        data,
        &["sync", "--rewind-path", LOCAL_PATH, "--force"],
    ));
    checked.wants(
        "the run moves the Vault's entry back to this Workspace's version",
        said.success(),
        &format!(
            "it ended with {:?}: {} / {}",
            said.code,
            said.stdout.trim(),
            said.stderr.trim()
        ),
    );

    // Nothing is behind the Vault any more, so a run that names every entry finds none. It is a sync
    // with no rewind in it rather than a failure, and it says so.
    let said = run(&mut client(second, data, &["sync", "--rewind-all"]));
    checked.wants(
        "a run that names every entry finds nothing behind and says so",
        said.success() && !said.stderr.trim().is_empty(),
        &format!(
            "it ended with {:?}: {} / {}",
            said.code,
            said.stdout.trim(),
            said.stderr.trim()
        ),
    );

    // The Vault now holds the version the second Workspace published, which is only true if the
    // content of that version is what a Workspace with none of it gets.
    Workspace::create(third)
        .unwrap_or_else(|error| panic!("making {}: {error:?}", third.display()));
    copy_identity(
        &second.join(".rola").join("auth"),
        &third.join(".rola").join("auth"),
    );

    run(&mut client(third, data, &["account", NAME])).expect_success();
    run(&mut client(third, data, &["bind", &link()])).expect_success();
    run(&mut client(third, data, &["fetch"])).expect_success();

    let said = run(&mut client(third, data, &["bring", REMOTE_PATH, "."]));
    checked.wants(
        "a Workspace holding none of it brings the version the Vault was moved back to",
        said.success() && fs::read(third.join(LOCAL_PATH)).is_ok_and(|bytes| bytes == older),
        &format!(
            "it ended with {:?}: {} / {}",
            said.code,
            said.stdout.trim(),
            said.stderr.trim()
        ),
    );
}

/// A second member of the same Vault, standing at the version below the top in a Workspace of its
/// own, and told to publish over an entry the first member holds.
///
/// It answers what that run said, or nothing when the Workspace could not be made ready: a member
/// the Vault does not admit fails for a reason this is not about.
fn held_by_another(workspace: &Path, root: &Path, data: &Path) -> Option<Ran> {
    const OTHER: &str = "other";

    Workspace::create(workspace).ok()?;
    let auth = workspace.join(".rola").join("auth");
    pair(&auth, OTHER);
    publish(&auth, root, OTHER);

    run(&mut client(workspace, data, &["account", OTHER])).expect_success();
    run(&mut client(workspace, data, &["bind", &link()])).expect_success();
    run(&mut client(workspace, data, &["fetch"])).expect_success();
    run(&mut client(workspace, data, &["bring", REMOTE_PATH, "."])).expect_success();

    // One version back, so this entry is one a rewind could speak about, and the run that names it
    // is asking for somebody else's.
    run(&mut client(workspace, data, &["retrack", LOCAL_PATH, "~1"])).expect_success();

    Some(run(&mut client(
        workspace,
        data,
        &["sync", "--rewind-path", LOCAL_PATH, "--force"],
    )))
}

/// Two versions of a tree are recorded, uploaded, brought into a new Workspace, and one is put back.
fn tree_chain(first: &Path, second: &Path, data: &Path, checked: &mut Checked) {
    let tree = first.join("main");

    fs::create_dir_all(&tree).expect("a directory to make a tree of");
    fs::write(tree.join("a.psd"), b"tree one").expect("the first tree file");

    run(&mut client(first, data, &["tree", "init", "main"])).expect_success();
    run(&mut client(first, data, &["tree", "add", "main"])).expect_success();

    let said = run(&mut client(
        first,
        data,
        &["track", "main", "--message", "tree one"],
    ));
    checked.wants(
        "the first tree version is recorded",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    fs::write(tree.join("a.psd"), b"tree two").expect("the second tree file");

    run(&mut client(first, data, &["tree", "add", "main"])).expect_success();

    let said = run(&mut client(
        first,
        data,
        &["track", "main", "--message", "tree two"],
    ));
    checked.wants(
        "the second tree version is recorded",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(first, data, &["sync"]));
    checked.wants(
        "the tree's chain is uploaded",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    run(&mut client(second, data, &["fetch"])).expect_success();

    // No destination: the tree lands at the path the Vault names it by, as a tracked entry this
    // Workspace can move and retrack rather than one that takes the root over.
    let said = run(&mut client(second, data, &["bring", "main"]));
    checked.wants(
        "the tree is brought into the second Workspace",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let file = second.join("main").join("a.psd");
    checked.wants(
        "the tree's head content was brought whole",
        fs::read(&file).is_ok_and(|bytes| bytes == b"tree two"),
        "the tree at the Vault's path is not what the Vault holds",
    );

    let said = run(&mut client(second, data, &["retrack", "main", "~1"]));
    checked.wants(
        "the tree's pointer moves back to the version below the top",
        said.success(),
        &format!(
            "it ended with {:?}: {} / {}",
            said.code,
            said.stdout.trim(),
            said.stderr.trim()
        ),
    );
    checked.wants(
        "the tree version moved back to is the content that version stored",
        fs::read(&file).is_ok_and(|bytes| bytes == b"tree one"),
        "the tree file the pointer was moved to is not what the version below the top stored",
    );
}

/// A tree position's pin and content cross with the tree, and a Vault that cannot ground a position
/// refuses the tree version without moving the Layout.
fn position_grounding(first: &Path, second: &Path, data: &Path, checked: &mut Checked) {
    let tree = first.join("pos-tree");
    fs::create_dir_all(&tree).expect("a directory to make a tree of");
    fs::write(tree.join("a.psd"), b"pos one").expect("a tree file");

    run(&mut client(first, data, &["tree", "init", "pos-tree"])).expect_success();
    run(&mut client(first, data, &["tree", "add", "pos-tree"])).expect_success();
    let said = run(&mut client(
        first,
        data,
        &["track", "pos-tree", "--message", "tree"],
    ));
    checked.wants(
        "the tree for a position is recorded",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    let said = run(&mut client(
        first,
        data,
        &["track", "pos-tree/a.psd", "--message", "position"],
    ));
    checked.wants(
        "a file inside the tree is recorded as a position",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    let said = run(&mut client(
        first,
        data,
        &["track", "pos-tree", "--message", "positioned"],
    ));
    checked.wants(
        "the tree is recorded with its position",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(first, data, &["sync"]));
    checked.wants(
        "the tree with its position syncs",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    fs::write(tree.join("a.psd"), b"pos two").expect("the position's second save");
    let said = run(&mut client(
        first,
        data,
        &["track", "pos-tree/a.psd", "--message", "v2"],
    ));
    checked.wants(
        "the position's second version is recorded",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    let said = run(&mut client(
        first,
        data,
        &["track", "pos-tree", "--message", "v2"],
    ));
    checked.wants(
        "the tree is recorded at its second position version",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let said = run(&mut client(first, data, &["sync", "--dry-run"]));
    checked.wants(
        "the dry run names the position move as an advance",
        said.success()
            && said.stdout.contains("pos-tree/a.psd")
            && said.stdout.contains("advance"),
        &format!(
            "it ended with {:?}: {} / {}",
            said.code,
            said.stdout.trim(),
            said.stderr.trim()
        ),
    );

    let said = run(&mut client(first, data, &["sync"]));
    checked.wants(
        "the advanced position syncs",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    fs::write(tree.join("a.psd"), b"pos three").expect("the position's third save");
    let said = run(&mut client(
        first,
        data,
        &["track", "pos-tree/a.psd", "--message", "v3"],
    ));
    checked.wants(
        "the position's third version is recorded",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
    let said = run(&mut client(
        first,
        data,
        &["track", "pos-tree", "--message", "v3"],
    ));
    checked.wants(
        "the tree is recorded at its third position version",
        said.success(),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );

    let mut refused = client(first, data, &["sync", "--no-storage", "--up-only"]);
    refused.env("ROLA_LANG", "en");
    let said = run(&mut refused);
    checked.wants(
        "a Vault that cannot ground the position refuses the tree version",
        said.code == Some(230)
            && said.stderr.contains("pos-tree/a.psd")
            && said.stderr.contains("missing from the Vault's index or store"),
        &format!(
            "it ended with {:?}: {} / {}",
            said.code,
            said.stdout.trim(),
            said.stderr.trim()
        ),
    );

    run(&mut client(second, data, &["fetch"])).expect_success();
    let said = run(&mut client(second, data, &["bring", "pos-tree"]));
    checked.wants(
        "the Vault still holds the tree version before the refused one",
        said.success()
            && fs::read(second.join("pos-tree").join("a.psd"))
                .is_ok_and(|bytes| bytes == b"pos two"),
        &format!("it ended with {:?}: {}", said.code, said.stderr.trim()),
    );
}

/// A bring into a Workspace whose index lacks the target version syncs the index down once, and
/// only down: an object only the local index holds stays local.
fn index_on_demand(
    first: &Path,
    workspace: &Path,
    data: &Path,
    older: &[u8],
    serving: &LoggedServing,
    checked: &mut Checked,
) {
    Workspace::create(workspace)
        .unwrap_or_else(|error| panic!("making {}: {error:?}", workspace.display()));
    copy_identity(
        &first.join(".rola").join("auth"),
        &workspace.join(".rola").join("auth"),
    );
    run(&mut client(workspace, data, &["account", NAME])).expect_success();
    run(&mut client(workspace, data, &["bind", &link()])).expect_success();

    // A file tracked here and a creator written here live only in this Workspace's index.
    fs::write(workspace.join("local.psd"), b"a local file").expect("a local file");
    run(&mut client(
        workspace,
        data,
        &["track", "local.psd", "--message", "local"],
    ))
    .expect_success();
    let said = run(&mut client(
        workspace,
        data,
        &[
            "--no-color",
            "vcs-index",
            "write-creator",
            "only this workspace",
        ],
    ));
    said.expect_success();
    let local_only = said.stdout.trim().to_owned();
    assert!(
        !local_only.is_empty(),
        "write-creator names the object it wrote"
    );

    // The Layout is fetched with the index left as it is here, so the target version is missing
    // when the bring starts.
    run(&mut client(workspace, data, &["fetch", "--no-index"])).expect_success();

    let before = serving.mark();
    let said = run(&mut client(workspace, data, &["bring", REMOTE_PATH, "."]));
    let window = serving.since(before);
    checked.wants(
        "a bring into an index that lacks the target version succeeds",
        said.success() && fs::read(workspace.join(LOCAL_PATH)).is_ok_and(|bytes| bytes == older),
        &format!(
            "it ended with {:?}: {} / {}",
            said.code,
            said.stdout.trim(),
            said.stderr.trim()
        ),
    );
    checked.wants(
        "a bring whose index lacks the target version syncs the index down once",
        started(&window, "sync-index-all") == 1,
        &format!("the Vault logged:\n{window}"),
    );
    checked.wants(
        "a bring that syncs the index asks presence for its target keys rather than listing",
        started(&window, "remote-presence") >= 1 && started(&window, "ls-remote") == 0,
        &format!("the Vault logged:\n{window}"),
    );

    let said = run(&mut client(
        workspace,
        data,
        &["--no-color", "vcs-index", "ls-remote-str"],
    ));
    checked.wants(
        "a bring moves the index down only, leaving a local-only object out of the Vault",
        said.success() && !said.stdout.lines().any(|line| line.trim() == local_only),
        &format!(
            "it listed {:?} ({:?}): {}",
            said.stdout.trim(),
            said.code,
            said.stderr.trim()
        ),
    );
}

/// A Photoshop document, cut into chunks by the store's own policy for the format.
///
/// It is a real document as far as the policy reads one, a header, a colour mode section, an image
/// resources section, layer records and their channels, and a composite image, so what the store
/// keeps is a manifest naming chunks, which is the case a version below the top is lost for.
fn psd(seed: u8) -> Vec<u8> {
    let layers: Vec<(String, Vec<Vec<u8>>)> = (0..20)
        .map(|at| {
            let mut data = vec![seed.wrapping_add(u8::try_from(at).unwrap_or(0)); 4000];
            data[0] = u8::try_from(at).unwrap_or(0);
            (format!("layer {at}"), vec![channel(&data), channel(&data)])
        })
        .collect();
    let layers: Vec<(&str, Vec<Vec<u8>>)> = layers
        .iter()
        .map(|(name, data)| (name.as_str(), data.clone()))
        .collect();

    let mut image = vec![seed; 9000];
    image[0] = 7;

    document(&layers, &image)
}

/// A channel's stored bytes: the compression word and what follows it.
fn channel(bytes: &[u8]) -> Vec<u8> {
    let mut data = vec![0, 0];
    data.extend_from_slice(bytes);

    data
}

/// A layer's extra data: no mask, no blending ranges, and a name padded to four bytes.
fn extra(name: &str) -> Vec<u8> {
    let mut extra = Vec::new();
    extra.extend_from_slice(&0_u32.to_be_bytes());
    extra.extend_from_slice(&0_u32.to_be_bytes());

    let name = name.as_bytes();
    extra.push(u8::try_from(name.len()).unwrap_or(0));
    extra.extend_from_slice(name);
    while (extra.len() - 8) % 4 != 0 {
        extra.push(0);
    }

    extra
}

/// One layer record: its rectangle is zero and every channel is numbered as a PSD numbers one.
fn record(name: &str, channels: &[Vec<u8>]) -> Vec<u8> {
    let mut record = vec![0_u8; 16];
    record.extend_from_slice(&u16::try_from(channels.len()).unwrap_or(0).to_be_bytes());

    for (index, data) in channels.iter().enumerate() {
        let id = if index == 0 {
            -1
        } else {
            i16::try_from(index - 1).unwrap_or(0)
        };
        record.extend_from_slice(&id.to_be_bytes());
        record.extend_from_slice(&u32::try_from(data.len()).unwrap_or(0).to_be_bytes());
    }

    record.extend_from_slice(b"8BIMnorm");
    record.extend_from_slice(&[255, 0, 0, 0]);

    let extra = extra(name);
    record.extend_from_slice(&u32::try_from(extra.len()).unwrap_or(0).to_be_bytes());
    record.extend_from_slice(&extra);

    record
}

/// Every layer record, and then every layer's channel data, as a PSD lays them down.
fn layer_block(layers: &[(&str, Vec<Vec<u8>>)]) -> Vec<u8> {
    let mut records = Vec::new();
    let mut channels = Vec::new();

    for (name, data) in layers {
        records.extend_from_slice(&record(name, data));
        for channel in data {
            channels.extend_from_slice(channel);
        }
    }

    let mut info = Vec::new();
    info.extend_from_slice(&i16::try_from(layers.len()).unwrap_or(0).to_be_bytes());
    info.extend_from_slice(&records);
    info.extend_from_slice(&channels);

    info
}

/// A PSD holding `layers` and a composite of `image`.
fn document(layers: &[(&str, Vec<Vec<u8>>)], image: &[u8]) -> Vec<u8> {
    let mut content = Vec::new();
    content.extend_from_slice(b"8BPS");
    content.extend_from_slice(&1_u16.to_be_bytes());
    content.extend_from_slice(&[0; 6]);
    content.extend_from_slice(&3_u16.to_be_bytes());
    content.extend_from_slice(&1_u32.to_be_bytes());
    content.extend_from_slice(&1_u32.to_be_bytes());
    content.extend_from_slice(&8_u16.to_be_bytes());
    content.extend_from_slice(&3_u16.to_be_bytes());

    content.extend_from_slice(&0_u32.to_be_bytes());

    let resources = b"resources";
    content.extend_from_slice(&u32::try_from(resources.len()).unwrap_or(0).to_be_bytes());
    content.extend_from_slice(resources);

    let info = layer_block(layers);
    let length = 4 + info.len() + 4;
    content.extend_from_slice(&u32::try_from(length).unwrap_or(0).to_be_bytes());
    content.extend_from_slice(&u32::try_from(info.len()).unwrap_or(0).to_be_bytes());
    content.extend_from_slice(&info);
    content.extend_from_slice(&0_u32.to_be_bytes());

    content.extend_from_slice(&0_u16.to_be_bytes());
    content.extend_from_slice(image);

    content
}

/// A command that runs the client, working in `workspace` and keeping its own files under `data`.
fn client(workspace: &Path, data: &Path, args: &[&str]) -> Command {
    let mut command = command("rola");

    command
        .current_dir(workspace)
        .env("XDG_DATA_HOME", data)
        .env("ROLA_DATA_HOME", data)
        .args(args);

    command
}

/// The link the Vault serving on [`PORT`] is bound by.
///
/// Binding is also what gives a Workspace a Layout: the name it takes is the name the Layout is
/// under, and a run that has no Layout has nothing to bring in or sync.
fn link() -> String {
    format!("rola://127.0.0.1:{PORT}/{NAMESPACE}")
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

/// Serves the Vault rooted at `dir`, waits until it is listening, and keeps its log.
fn serve_vault(data: &Path, dir: &Path) -> LoggedServing {
    register(data, dir);

    let log = data.join("rola-daemon.log");
    let file = fs::File::create(&log).expect("the daemon's log file");
    let mut child = command("rola-daemon")
        .arg("--port")
        .arg(PORT.to_string())
        .env("XDG_DATA_HOME", data)
        .env("ROLA_DATA_HOME", data)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(file))
        .spawn()
        .expect("rola-daemon starts");

    let deadline = Instant::now() + STARTUP;
    loop {
        if TcpStream::connect(("127.0.0.1", PORT)).is_ok() {
            return LoggedServing { child, log };
        }

        if let Ok(Some(exit)) = child.try_wait() {
            let logged = fs::read_to_string(&log).unwrap_or_default();
            panic!("rola-daemon stopped before it listened: {exit}\n{logged}");
        }

        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let logged = fs::read_to_string(&log).unwrap_or_default();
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

/// Writes the table naming `dir` as [`NAMESPACE`], and gives the daemon an account of its own.
fn register(data: &Path, dir: &Path) {
    let registry = librorolala::location::user_data_dir_in(&data)
        .join("daemon")
        .join("registry.toml");

    fs::create_dir_all(registry.parent().expect("the daemon's directory"))
        .expect("the daemon's directory");
    fs::write(&registry, format!("{NAMESPACE} = {dir:?}\n")).expect("the namespace table");

    let keys = librorolala::location::user_data_dir_in(&data).join("keys");
    if !keys.join("daemon.pem").is_file() {
        pair(&keys, "daemon");
    }
}

/// What was asked of the run, and which of the answers were not what was wanted.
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

        panic!(
            "{} of {} questions were not answered as they should be",
            self.wrong.len(),
            self.asked
        );
    }
}
