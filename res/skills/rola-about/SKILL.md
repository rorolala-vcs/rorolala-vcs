---
name: rola-about
description: Load this SKILL when the user mentions `rola`, `rorolala`, or RorolalaVCS, or when the workspace holds `.rola`, `rola.toml`, `rola.lock`, or `.rola-tree`. It explains the three workspace shapes and how to inspect, record, align, own, sync, and move assets.
---

# Check the program first

Run `rola --version`. If the command is missing, tell the user to install RorolalaVCS. No other step applies without the program.

RorolalaVCS is a centralized version control system for art assets such as PSD and PPT files. A **Vault** is the shared remote that holds entries. A **Layout** is the record that maps paths to entries. `rola` is the command line.

# Identify the workspace shape

Read the workspace root before choosing a command. The root is in one of three shapes.

| What the root holds                                  | Shape               |
| ---------------------------------------------------- | ------------------- |
| `.git/` and `rola.toml`                              | Git-managed project |
| `.rola/` and `.rola-tree/`                           | Root-tree workspace |
| `.rola/` without `rola.toml` or a root `.rola-tree/` | Per-file workspace  |

A Git-managed project may also hold `rola.lock` and `.rola/`. When `.rola/` is missing or the Git hooks do not carry the `git-rola` marker, run `git rola init`; it writes the project file if needed and installs the hooks.

Any directory inside a workspace that holds `.rola-tree` is a tree, including one below a root that is not a tree. Operate it with `rola tree ...`.

# Git-managed project

`rola.toml` declares the assets, like `Cargo.toml`. `rola.lock` is the generated manifest that reproduces them, like `Cargo.lock`. `git-rola` keeps the declaration, the lock, and the working tree in step through `git rola ...` and the hooks it installs.

A typical project:

```text
.git/
.rola/
rola.toml
rola.lock
```

Use Git normally for the project's own files. The hooks keep the working tree in step after Git changes it. `git rola --help` lists the project commands, including `git rola bring` to sign a Vault entry into the project.

The per-file and root-tree commands below describe the other two shapes.

# Per-file workspace

This is the classic shape. Each file has its own version chain and its own upstream entry. The workspace itself is not one versioned object.

## Inspect the tree

- `rola status` shows the working tree against the Layout and upstream, like `git status`.
- `rola status <PATH>` looks back from that file's entry, like `git log` for one file.

The output names the next command for each change: a content change needs `rola track`, and a structural change needs `rola align <PATH>`.

## Record versions

- `rola track <PATH>... --message "MESSAGE"` records the files into the current Layout, like `git commit -m`. This shape has no staging step; `track` records the files directly.
- `rola align <PATH> --delete` confirms that a lost entry is gone.
- `rola align <PATH> --rename` confirms a move the reading found.
- `rola align <PATH> --move <TO>` asserts a move the reading missed.
- `rola align <PATH> --restore` puts the path back as the Layout names it, choosing the operation it needs.

A directory, including `.`, acts on every path under it for `--restore`.

`rola track` refuses to run while the Layout names a path the working tree does not hold. Run `rola align <PATH>` first to settle the tree.

## Ownership

- `rola hold <PATH>...` claims entries for this account.
- `rola giveup <PATH>...` releases entries this account holds.

Both commands fetch the Vault's Layout and exchange ownership with the Vault, so they need the network. `rola track` refuses a file another account holds unless you pass `--force`. Do not use `--force` to record over another account's hold. `rola status` shows the current holder.

## Sync

- `rola sync` fetches the Vault's Layout, then brings down versions the Vault is ahead on and sends up versions this account holds.
- `rola sync --up-only` and `rola sync --down-only` restrict the direction.
- `rola sync --dry-run` prints the plan and changes nothing.

A file changed locally while the Vault is ahead on it is refused before anything is written. Merging is not automatic; settle the local copy before syncing.

## Move, copy, and remove

For local changes to tracked files, use `rola fs-ops`. It updates the files and the Layout together, so `rola align` is not needed afterwards.

```sh
rola fs-ops mv <FROM> <TO>
rola fs-ops cp <FROM> <TO>
rola fs-ops rm <PATH>
```

A copy of a tracked file is a new entry with a new UUID. It starts at the source's version, so the content and history match; later versions are its own. It is a separate entry, not another branch of the source.

For changes to the Vault's own Layout, use `rola layout path`. These commands edit the Vault's Layout and normally reach the Vault; `--offline` restricts them to the local copy.

```sh
rola layout path move <FROM> <TO> --layout truth@origin
rola layout path remove <PATH> --layout truth@origin
```

`origin` is the default Vault name. Use the name the project bound.

For a remote removal, prefer `--soft`. It moves the path under `@/removed/<date>/` in UTC, so the entry stays and reads as deprecated rather than gone.

```sh
rola layout path remove <PATH> --soft --layout truth@origin
```

# Root-tree workspace

When `.rola/` and `.rola-tree/` sit at the workspace root, the whole root is one tree. The workspace has one tree entry, named `.`.

| ROLA                                             | Git                                               |
| ------------------------------------------------ | ------------------------------------------------- |
| `rola tree add <PATH>`                           | `git add <PATH>`                                  |
| `rola tree rm <PATH>`                            | `git rm <PATH>`                                   |
| `rola tree reset`                                | `git reset`                                       |
| `rola status`                                    | `git status`                                      |
| `rola status .`                                  | `git log`                                         |
| `rola track . --message "MESSAGE"`               | `git commit -m "MESSAGE"`                         |
| `rola tree write-desc <TEXT>`                    | the body of a commit message after its first line |
| `rola retrack . <VERSION>`                       | `git reset --hard <REF>`                          |
| `rola retrack . <VERSION> --only-index`          | `git reset --soft <REF>`                          |
| `rola retrack . <UUID>`                          | `git checkout <BRANCH>`                           |
| `rola retrack . --fork --set-name <NAME>`        | `git checkout -b <BRANCH>`                        |
| `rola hold .` or `rola giveup .`                 | ROLA only                                         |
| `rola sync --up-only` or `rola sync --down-only` | `git push` or `git pull`                          |

`rola tree desc` writes the description in an editor; `rola tree write-desc` writes it without one. The description is the body of the version message, after the summary line.

# Rules that apply in every shape

1. Use `rola fs-ops` for local moves, copies, and removals of tracked files in a per-file workspace. It updates the files and the Layout together.
2. In a per-file workspace, a file's identity is its UUID. A path move on the Vault does not change which entry the local file tracks.
3. Every Vault entry has its own version history. Variants can branch and merge, so the history forms a DAG. In a per-file workspace, the Vault holds one history per file, like one branch per file in Git.
4. `rola track` accepts at most 256 bytes of message. A Chinese message uses several bytes per character, so keep it short.
5. In a workspace, when the filesystem and the Layout disagree, `rola status` reports structural changes. Run `rola align <PATH>` before `rola track`.
6. When the machine has no network, pass `--offline`. Commands that can work from the local copy do so; commands that need the Vault exit with an error.
7. Run `rola fetch` to refresh the local copy of the Vault's Layout before reading upstream state.
8. Ownership stays with this account unless you change it from another machine or an administrator intervenes. Trust the ownership that `rola status` reports locally.
9. Scripts read `--json` or `--format`. The default output is for people and may change.

# Learn more

`rola docs --search <TEXT>` searches the built-in book. The book is in English. When only one article matches, the command prints it. Add `--no-pager` when you capture the output:

```sh
rola docs --search --no-pager <TEXT>
```

`rola docs <ARTICLE>` prints a named article. Use it for concepts this skill does not cover.
