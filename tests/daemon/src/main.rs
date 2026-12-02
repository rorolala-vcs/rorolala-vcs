//! `daemon`: what `rola-daemon`'s registry commands do to the machine's table.
//!
//! A program rather than a set of tests cargo runs, because what it does is what a person does
//! with a terminal: name a Vault, list what is served, check it, take it away, and complain
//! when what was said is not what was expected. The machine's own table is never touched: every
//! run is given a sandbox's `ROLA_DATA_HOME`, which is where the daemon looks for it, and
//! which is what makes that true on Windows, where `XDG_DATA_HOME` names nothing.

use std::fs;
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use librorolala::layout::{Layout, LayoutPath, MutableData};
use librorolala::vcs::{Creator, Message, VCSIndex, Version};
use rorolala_utils_sandbox::{Guard, command, run, serve};
use uuid::Uuid;

/// The namespace the served Vault is registered under.
const NAMESPACE: &str = "alpha";

fn main() {
    let sandbox = Guard::new("daemon");
    let data = sandbox.join("data");
    let vault = sandbox.join("vaults/alpha");
    let plain = sandbox.join("vaults/plain");

    // One directory that is a Vault and one that is not, so registering can be checked both
    // ways before anything is served.
    make_vault(&vault);
    fs::create_dir_all(&plain).expect("the plain directory");

    // A table nothing has been registered in still names the machine's own Vault, so a machine
    // has somewhere to put work before anybody has registered one by hand.
    let said = run(&mut daemon(&data, &["list"]));
    said.expect_success();
    assert_eq!(said.stdout.trim(), "localhost", "the default namespace is listed");

    // The default Vault is not made until the daemon starts, so a check of it fails here rather
    // than pretending a directory holds a Vault it does not.
    let said = run(&mut daemon(&data, &["check"]));
    assert_eq!(said.code, Some(36), "a missing default Vault fails the check");
    assert!(
        said.stdout.contains("[FAIL] localhost ("),
        "the default row was expected to fail, got {:?}",
        said.stdout
    );

    // The row is always there while the preference says so, so removing it is refused rather than
    // reporting a removal that the next reading would undo.
    let said = run(&mut daemon(&data, &["remove", "localhost"]));
    assert_eq!(
        said.code,
        Some(32),
        "the default row should not be removable while it is always named"
    );

    // The row can be turned off, and what is left is the table a person wrote.
    let said = run(&mut daemon(
        &data,
        &["cfg", "registry.register-default-vault", "false"],
    ));
    said.expect_success();

    let said = run(&mut daemon(&data, &["list"]));
    said.expect_success();
    assert_eq!(said.stdout.trim(), "", "an empty table lists nothing");

    // A directory that holds no Vault is refused.
    let said = run(&mut daemon(&data, &["register", "plain", &text(&plain)]));
    assert!(
        !said.success(),
        "registering a directory that is not a Vault should fail, got {:?}",
        said.code
    );

    // A Vault is registered under the namespace it is given.
    let said = run(&mut daemon(&data, &["register", NAMESPACE, &text(&vault)]));
    said.expect_success();
    assert!(
        said.stdout.contains(NAMESPACE),
        "the registered namespace was expected, got {:?}",
        said.stdout
    );

    // The same name may not be registered twice.
    let said = run(&mut daemon(&data, &["register", NAMESPACE, &text(&vault)]));
    assert_eq!(
        said.code,
        Some(10),
        "a name that is taken should be refused, got {:?}\n{}",
        said.code,
        said.stderr
    );

    // A name that is not one segment of an address is refused.
    let said = run(&mut daemon(&data, &["register", "a/b", &text(&vault)]));
    assert!(
        !said.success(),
        "a namespace with a separator should be refused, got {:?}",
        said.code
    );

    // What is listed is what was registered, one a line by default.
    let said = run(&mut daemon(&data, &["list"]));
    said.expect_success();
    assert_eq!(said.stdout.trim(), NAMESPACE);

    // `--json` writes the same row as data.
    let said = run(&mut daemon(&data, &["list", "--json"]));
    said.expect_success();
    assert!(
        said.stdout.contains("\"alpha\""),
        "the namespace was expected in the JSON, got {:?}",
        said.stdout
    );
    assert!(
        said.stdout.contains("\"path\""),
        "the path was expected in the JSON, got {:?}",
        said.stdout
    );

    // A table whose rows all point at Vaults checks clean, in the shape the help describes.
    let said = run(&mut daemon(&data, &["check"]));
    said.expect_success();
    assert!(
        said.stdout.contains("[OK] alpha ("),
        "an OK row was expected, got {:?}",
        said.stdout
    );

    // `--format` draws the same rows through a template.
    let said = run(&mut daemon(
        &data,
        &["check", "--format", "{{ checks.namespace }}"],
    ));
    said.expect_success();
    assert_eq!(said.stdout.trim(), NAMESPACE);

    // A row whose Vault is gone fails, and takes the run's status with it.
    fs::remove_file(vault.join("vault.toml")).expect("removing the Vault's configuration");
    let said = run(&mut daemon(&data, &["check"]));
    assert_eq!(said.code, Some(36), "a failed check should end non-zero");
    assert!(
        said.stdout.contains("[FAIL] alpha ("),
        "a FAIL row was expected, got {:?}",
        said.stdout
    );

    // Removing takes the row, and a row that is not there is refused.
    let said = run(&mut daemon(&data, &["remove", NAMESPACE]));
    said.expect_success();
    let said = run(&mut daemon(&data, &["remove", NAMESPACE]));
    assert_eq!(
        said.code,
        Some(12),
        "removing a name that is not registered should fail, got {:?}",
        said.code
    );

    let said = run(&mut daemon(&data, &["list"]));
    said.expect_success();
    assert_eq!(said.stdout.trim(), "", "the removed row is not listed");

    // A path may be left out when the run is inside the Vault it means: the nearest Vault above
    // the working directory is the one registered.
    let auto = sandbox.join("vaults/auto");
    make_vault(&auto);
    fs::create_dir_all(auto.join("nested")).expect("a directory inside the Vault");

    let said = run(&mut daemon_in(
        &data,
        &auto.join("nested"),
        &["register", "auto"],
    ));
    said.expect_success();

    let said = run(&mut daemon(&data, &["list", "--json"]));
    said.expect_success();
    assert!(
        said.stdout.contains("\"auto\""),
        "the namespace was expected in the JSON, got {:?}",
        said.stdout
    );
    // The result is JSON, where a Windows separator is written twice: both sides are read with one
    // spelling of the separator, so that the assertion says the same thing on either platform.
    assert!(
        said.stdout
            .replace("\\\\", "/")
            .contains(&text(&auto).replace('\\', "/")),
        "the Vault the run was inside was expected, got {:?}",
        said.stdout
    );

    // A run that is inside no Vault has nothing to look up, and says so rather than guessing.
    let said = run(&mut daemon_in(&data, &plain, &["register", "elsewhere"]));
    assert!(
        !said.success(),
        "registering with no path outside a Vault should fail, got {:?}",
        said.code
    );

    // Every key of the schema is listed with the value in force, one a line.
    let said = run(&mut daemon(&data, &["cfg"]));
    said.expect_success();
    assert!(
        said.stdout.contains("auto-create.directories = true"),
        "the creation switches were expected, got {:?}",
        said.stdout
    );
    assert!(
        said.stdout
            .contains("registry.register-default-vault = false"),
        "the value that was written was expected, got {:?}",
        said.stdout
    );

    // A key shows its value, and `--value` shows the value alone.
    let said = run(&mut daemon(&data, &["cfg", "security.ssh-connection"]));
    said.expect_success();
    assert_eq!(said.stdout.trim(), "security.ssh-connection = true");

    let said = run(&mut daemon(
        &data,
        &["cfg", "security.ssh-connection", "--value"],
    ));
    said.expect_success();
    assert_eq!(said.stdout.trim(), "true");

    // A value is written and read back.
    let said = run(&mut daemon(&data, &["cfg", "auto-create.vaults", "false"]));
    said.expect_success();
    assert_eq!(said.stdout.trim(), "auto-create.vaults = false");

    let said = run(&mut daemon(&data, &["cfg", "auto-create.vaults", "--value"]));
    said.expect_success();
    assert_eq!(said.stdout.trim(), "false");

    // A key or a value the schema does not hold is refused, and the file is not touched.
    let said = run(&mut daemon(&data, &["cfg", "nonsense.value", "true"]));
    assert_eq!(said.code, Some(32), "an unknown key should be refused");

    let said = run(&mut daemon(&data, &["cfg", "auto-create.vaults", "maybe"]));
    assert_eq!(said.code, Some(32), "a value of the wrong kind should be refused");

    // The file is the one the daemon reads, so its path is the user data's daemon directory.
    let preference = preference_file(&data);
    assert!(preference.is_file(), "the preferences were written by the sets above");

    let said = run(&mut daemon(&data, &["cfg", "--check"]));
    said.expect_success();
    assert!(
        said.stdout.contains("schema"),
        "a check that passed says so, got {:?}",
        said.stdout
    );

    // A key the schema does not name is refused by a check, and a set refuses the file it would
    // reduce rather than dropping the key.
    let mut text = fs::read_to_string(&preference).expect("the preference file");
    text.push_str("unknown = 1\n");
    fs::write(&preference, text).expect("the unknown key");

    let said = run(&mut daemon(&data, &["cfg", "--check"]));
    assert_eq!(said.code, Some(38), "a key the schema refuses fails the check");
    assert!(
        said.stderr.contains("unknown"),
        "the key was expected in the report, got {:?}",
        said.stderr
    );

    let said = run(&mut daemon(&data, &["cfg", "auto-create.vaults", "true"]));
    assert_eq!(
        said.code,
        Some(38),
        "a set should refuse a file it would reduce"
    );

    web(&sandbox.join("web-data"), &sandbox);
}

/// The read-only web view: a Vault with a chain and a filter, served over loopback.
fn web(data: &Path, sandbox: &rorolala_utils_sandbox::Sandbox) {
    let vault = sandbox.join("web/vaults/example");
    make_vault(&vault);

    let index = VCSIndex::create(vault.join("index"));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime");
    let version = runtime.block_on(async {
        let root = Version::root();
        let _root_key = index.write(root.clone()).await.expect("the root version");
        let creator = Creator::try_from("alice").expect("a creator");
        let creator_key = index.write(creator).await.expect("the creator");
        let message = Message::try_from("initial import").expect("a message");
        let message_key = index.write(message).await.expect("the message");
        let variant = root.new_variant([7; 32], *creator_key.digest(), *message_key.digest());
        let _variant_key = index.write(variant.clone()).await.expect("the variant");
        let version = variant.new_version();
        let version_key = index.write(version).await.expect("the version");

        *version_key.digest()
    });

    let layout = Layout::open(vault.join("layout")).expect("the Layout");
    let held = Uuid::from_u128(1);
    let free = Uuid::from_u128(2);
    let orphan = Uuid::from_u128(3);

    layout
        .create_entry(
            held,
            MutableData::new(Some("alice".to_owned()), version, "Hero art".to_owned()),
        )
        .expect("the held entry");
    layout
        .create_path(
            &LayoutPath::new("Props/hero.psd").expect("a path"),
            held,
        )
        .expect("the held path");

    layout
        .create_entry(
            free,
            MutableData::new(None, version, "Shared notes".to_owned()),
        )
        .expect("the free entry");
    layout
        .create_path(&LayoutPath::new("Notes.txt").expect("a path"), free)
        .expect("the free path");

    // An entry no path names is what the orphan line reports.
    layout
        .create_entry(
            orphan,
            MutableData::new(None, version, "Half made".to_owned()),
        )
        .expect("the orphan entry");

    let said = run(&mut rola(data, &["key", "generate", "web-test", "--install"]));
    said.expect_success();
    let said = run(&mut daemon(data, &["register", "web", &text(&vault)]));
    said.expect_success();

    let (web_port, protocol) = free_ports();
    let said = run(&mut daemon(
        data,
        &["cfg", "web.web-http-port", &web_port.to_string()],
    ));
    said.expect_success();

    let css = sandbox.join("web/override.css");
    fs::write(&css, "body { outline: 0; }\n").expect("the CSS file");

    let mut command = daemon(
        data,
        &[
            "--web",
            "--port",
            &protocol.to_string(),
            "--css",
            &text(&css),
        ],
    );
    let serving = serve(
        &mut command,
        (Ipv4Addr::LOCALHOST, web_port),
        Duration::from_secs(20),
    );

    let (status, page) = get(web_port, "/web/");
    assert_eq!(status, 200, "the Layout tab answers");
    assert!(
        page.contains("Props/"),
        "the directory is in the tree: {page}"
    );
    assert!(
        page.contains("hero.psd"),
        "the path is in the tree: {page}"
    );
    assert!(
        page.contains("Notes.txt"),
        "the free path is in the tree: {page}"
    );
    assert!(
        page.contains("Orphans:"),
        "the orphan line is drawn: {page}"
    );
    assert!(
        page.contains("1 entry without a path"),
        "the orphan entry is counted: {page}"
    );
    assert!(
        page.contains("0 paths without an entry"),
        "the orphan paths are counted: {page}"
    );

    let (status, page) = get(web_port, "/web/?owner=free");
    assert_eq!(status, 200, "the free filter answers");
    assert!(page.contains("Notes.txt"), "the free path is kept");
    assert!(!page.contains("hero.psd"), "the held path is left out");

    let (status, page) = get(web_port, "/web/?theme=dark");
    assert_eq!(status, 200, "the theme link answers");
    assert!(page.contains("data-theme=\"dark\""), "the theme is written down");

    let (status, page) = get(web_port, "/web/members/");
    assert_eq!(status, 200, "the Members tab answers");
    assert!(page.contains("alice/"), "the holder is a member");
    assert!(page.contains("?/"), "the unheld entries are a member");

    let (status, page) = get(web_port, "/web/index/");
    assert_eq!(status, 200, "the Index tab answers");
    assert!(page.contains("V0"), "the first version is numbered");
    assert!(page.contains("initial import"), "the message is drawn");
    assert!(
        !page.contains("V18446744073709551615"),
        "the root version is named rather than numbered"
    );

    let (status, page) = get(web_port, &format!("/web/entries/{held}/"));
    assert_eq!(status, 200, "the Entry tab answers");
    assert!(page.contains("Hero art"), "the description is drawn");
    assert!(page.contains("alice"), "the owner is drawn");

    let (status, page) = get(web_port, &format!("/web/entries/{held}/versions/"));
    assert_eq!(status, 200, "the Versions tab answers");
    assert!(page.contains("V0"), "the chain is numbered");
    assert!(page.contains("initial import"), "the message is in the chain");

    let (status, _) = get(web_port, &format!("/web/entries/{held}/tree/"));
    assert_eq!(status, 404, "a file entry has no Tree tab");

    let (status, page) = get(web_port, "/assets/style.css");
    assert_eq!(status, 200, "the neutral stylesheet answers");
    assert!(page.contains("--bg"), "the stylesheet is the embedded one");

    let (status, page) = get(web_port, "/assets/override.css");
    assert_eq!(status, 200, "the override stylesheet answers");
    assert!(page.contains("outline"), "the override is the file the run named");

    let (status, _) = get(web_port, "/web/raw");
    assert_eq!(status, 404, "no route serves content bytes");
    let (status, _) = get(web_port, "/nope/");
    assert_eq!(status, 404, "an unknown namespace is not served");

    drop(serving);

    // A run that did not ask for the view does not listen on its port.
    let protocol = free_port();
    let mut command = daemon(data, &["--no-web", "--port", &protocol.to_string()]);
    let serving = serve(
        &mut command,
        (Ipv4Addr::LOCALHOST, protocol),
        Duration::from_secs(20),
    );
    assert!(
        TcpStream::connect((Ipv4Addr::LOCALHOST, web_port)).is_err(),
        "the web port is not listening without --web"
    );
    drop(serving);
}

/// A port nothing holds, asked for and given back.
fn free_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");

    listener.local_addr().expect("the port's address").port()
}

/// Two ports nothing holds, asked for together so that they cannot be the same one.
fn free_ports() -> (u16, u16) {
    let first = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let second = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a second port");

    let first = first.local_addr().expect("the first port").port();
    let second = second.local_addr().expect("the second port").port();

    (first, second)
}

/// One HTTP/1.1 GET, answered with its status and its body.
fn get(port: u16, path: &str) -> (u16, String) {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("the listener");
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
    )
    .expect("the request");

    let mut response = String::new();
    stream.read_to_string(&mut response).expect("the response");

    let split = response.find("\r\n\r\n").expect("the head's end");
    let head = &response[..split];
    let body = &response[split + 4..];
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .expect("the status line");

    (status, body.to_owned())
}

/// The preference file this machine's daemon reads.
fn preference_file(data: &Path) -> PathBuf {
    librorolala::location::user_data_dir_in(data)
        .join("daemon")
        .join("preference.toml")
}

/// A directory that is a Vault, as far as the registry is concerned.
fn make_vault(dir: &Path) {
    fs::create_dir_all(dir).expect("the Vault's directory");
    fs::write(
        dir.join("vault.toml"),
        "[vault_config]\nvault_name = \"Alpha\"\n",
    )
    .expect("the Vault's configuration");
}

/// A command running the daemon against the sandbox's own data directory.
fn daemon(data: &Path, args: &[&str]) -> Command {
    let mut command = command("rola-daemon");
    command
        .env("XDG_DATA_HOME", data)
        .env("ROLA_DATA_HOME", data)
        .env("ROLA_LANG", "en")
        .args(args);
    command
}

/// A command running `rola` against the sandbox's own data directory.
fn rola(data: &Path, args: &[&str]) -> Command {
    let mut command = command("rola");
    command
        .env("XDG_DATA_HOME", data)
        .env("ROLA_DATA_HOME", data)
        .env("ROLA_LANG", "en")
        .args(args);
    command
}

/// As [`daemon`], working in `dir`, which is what a run with no path looks from.
fn daemon_in(data: &Path, dir: &Path, args: &[&str]) -> Command {
    let mut command = daemon(data, args);
    command.current_dir(dir);
    command
}

/// The path as the argument a command is given.
fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
