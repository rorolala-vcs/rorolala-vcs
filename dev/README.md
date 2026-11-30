# Contributing

`dev/` holds the tools this project is built and checked with: `cargo ci`, `cargo dev`,
`cargo changelog`, `cargo worktree-check`, the generators, the harnesses and the packaging assets.
Each tool is a workspace of its own rather than a member of the root one.

## What can be contributed

- A check under `dev/ci`, which runs as `cargo ci <name>`. Every step is a command of its own, and
  `check` is what composes them in the order they are read in.
- A build step under `dev/build`, which runs as `cargo dev <name>` and produces what the tree ships.
- A generator: `dev/bindgen` writes the C header, `dev/rsharp-bindgen` the C# binding,
  `dev/book-index` the built-in book's search file, `dev/daemon-schema` the preference table both
  windows over the daemon draw, and `dev/i18n-check` the translation scan.
- A harness: `dev/chunker-harness`, reached as `cargo dev chunker`, and `dev/sync-harness`.
- A report: `dev/project-orientation` lists what each area is, `dev/ask-contributing` lists what
  each area offers a contributor, and `dev/worktree-check` reports the state of the repository
  before an edit.
- A working note: `dev/todo` creates and lists the plans and audits under `todo/`.
- A cleanup: `dev/clean-up/clean-up-worktree.py` removes what the temporary half of `.gitignore`
  ignores and the directories left empty, and never enters `.cache`, `.git`, `THIRD_PARTY`, `build`
  or `todo`.
- The packaging assets under `dev/packaging`, and the changelog recorded in `dev/CHANGELOG-DETAILS.md`
  through `cargo changelog`.

## What it needs

- Rust 1.98 or newer and `git`.
- Python 3 for `dev/project-orientation/list.py`, `dev/ask-contributing/list.py`,
  `dev/todo/todo.py`, `dev/clean-up/clean-up-worktree.py` and `dev/git-logo/fetch.py`, which also
  uses `curl`.
- Node.js 20 or newer for `cargo dev cli-help-editor`.
- Inno Setup 6.7.3 for the Windows installer, and nFPM 2.48.0 with appimagetool 1.9.1 for the Linux
  packages. A build downloads none of them: each is looked for under `.cache/toolchains` and then on
  `PATH`.
- A C compiler, `pkg-config` and GTK 4.10 or newer on Linux, because the daemon window is built into
  the export. The musl package additionally needs `musl-tools`.

## Checks

`cargo ci check` is the gate. A change to a tool is checked by `cargo ci test` and `cargo ci clippy`
on the tool's own workspace, and by the step it adds or changes. `cargo ci fmt-check` holds the
formatting.

`cargo ci coverage` is a run of its own: it collects LLVM coverage from the workspace's tests and the
integration suites. It is not a step of `cargo ci check`, because it needs `cargo-llvm-cov` and the
`llvm-tools-preview` component.
