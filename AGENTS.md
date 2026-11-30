# Role

Act as a professional Rorolala VCS developer.

- `rorolala`: VCS for artists; material is binary files (PSD, PPT).
- `rola`: CLI for developers, debuggers, scripts and AI agents.
- `RorolalaDesktop`: desktop program (`app/desktop`, Avalonia); the final form.

For the project layout, load the `project-orientation` SKILL.

## Language

Answer in the user's language, never the other.

## Comments and docs

- Comments state WHY, never WHAT: why something is or is not done, and what constrains it.
- Code comments and docs: English, imperative or present tense, present only, never history.
- Public items need docs (`missing_docs`). A C header keeps only its first line and `# FFI`, so C-reader words go under `# FFI`; see `dev/bindgen`.

### README

- A crate README has only `## Introduction` (what it is for) and `## Boundary` (what it does not handle, and which crate does). `dev/project-orientation/list.py` reads the former.

### Escapes

Mark every escape with the table's marker; state why it holds, what it bypasses, and when it can go:

| Marker           | Where                       | States                           |
| ---------------- | --------------------------- | -------------------------------- |
| `// SAFETY:`     | `unsafe`                    | why the constraints hold         |
| `// UNWRAP:`     | panicking `unwrap`/`expect` | why it will not panic            |
| `// PANIC:`      | panic paths                 | why panic here                   |
| `// WORKAROUND:` | detours                     | what it bypasses, when it can go |

## Search

- **Required:** use `git grep` by default. It reads only tracked paths from the index and never walks untracked or ignored trees, so the heavy dirs (`.cache`, `.git`, `THIRD_PARTY`, `build`, `todo`) cannot be scanned. That is structural proof, not a glob that can be miswritten.
- **Untracked only:** name a narrow root (the heavy dirs are then outside it) and exclude the same five; never start from the repo root.
- Set the tool timeout to 20s or less. A search that needs more is too broad: narrow it.

```sh
git grep -n -e 'fn main' -- ':(glob)modules/**/*.rs'
git grep -n -e 'Vault' -- ':(glob)dev/**/*.md'
```

```sh
rg -g '*.rs' -g '!{.cache,.git,THIRD_PARTY,build,todo}' 'fn main' modules/
grep -rn --include='*.md' --exclude-dir={.cache,.git,THIRD_PARTY,build,todo} -e 'Vault' dev/
```

## Text and punctuation

Runtime text (`app/cli/*/i18n/`, `app/desktop/**/i18n/`, anything the program prints or draws) uses only the sentence punctuation below. Code, comments and developer docs are outside the closed list, but the banned symbols apply to every newly written sentence anywhere.

- **Load the `write-documents` skill before writing runtime copy.**
- Runtime sentence punctuation:
  - Chinese: `：` `，` `。` `、` `“` `”` `；` `！` `？`
  - English: `:` `,` `.` `"` `;` `!` `?`
- Banned in every new sentence: the dash family (`—`, `——`, `–`, `‒`, `―`, `−`, `⸺`, `⸻`) and decorative marks (`…`, `·`, `•`, `〜`, `～`, and the like). Existing text stays unless asked.
- Backticks wrap code, identifiers, paths and commands in pairs. Markdown markers, brackets, parentheses and in-word hyphens or apostrophes are not sentence punctuation.
- Run `.agents/skills/write-documents/scripts/check_symbols.py` on every file you wrote or changed before delivering.

## Dependencies

- mingling is the CLI framework: https://github.com/mingling-rs/mingling, crates.io 0.6.0; version and features in the root `Cargo.toml`.
- Fix framework problems (hooks, picking, completion, rendering, arg parsing) in mingling, with a `CHANGELOG.md` entry. A `rola` detour only returns at the next upgrade.
- Deps go in `[workspace.dependencies]`; new crates in `members`. `tests/` is a separate workspace with its own lock file.

## Layering

- `app/`: user side (programs, C ABI, Desktop); may use `modules/` and `utils/`.
- `dev/`: tools; `dev/build` is `cargo dev` (artifacts), `dev/ci` is `cargo ci` (checks), plus generators and harnesses; may use `modules/` and `utils/`.
- `modules/`: functional Rust and C# modules. Only `app/` and `dev/` may depend on them; inter-module deps are fine, cycles are not.
- `utils/`: shared Rust and C# infrastructure; anything may depend on it. No inter-`utils` deps except one family's impl and proc-macro split (`lazyffi`, `lazyffi-core`, `lazyffi-macros`, `configure-macros`) and crates exporting its macros (`configure`, `constants`); both one-way, no cycles.
- Root `src/` (`librororala`) wires modules for the CLI and C ABI.
- `tests/<name>/`: integration suites, each its own workspace, run as real programs.
- Generated files are never edited. The root `build.rs` scans `src`, `modules` and `utils` for headers, not `app` or `dev`, so the FFI surface lives in those three.

## Before writing code

- Run `cargo worktree-check --fetch` before the first edit: last fetch age, `HEAD` branch, ref and commit, detached state, staged/unstaged/untracked paths, remotes (official: `github.com/rorolala-vcs/rorolala-vcs`). The record is `dev/worktree-check/__last_fetch`, git-ignored.
- Branch off `main`: `wip/<name>` or `fix/<name>`. Find an existing issue first (`gh`, or `https://api.github.com/search/issues?q=repo:rorolala-vcs/rorolala-vcs+<terms>`).
- Merge, squash or rebase fast-forward only: `main` stays linear. The `worktree-check` skill has the commands.

## FFI tests

- `tests/ffi-c/` checks the C ABI as C11 programs, compiled against the generated header and linked to the built library. Rust tests would only meet the same types again.
- A module is `tests/ffi-c/ffi-<area>/test.c`; the suite finds and runs every dir. Shared checks and endings live in `tests/ffi-c/harness.h`.
- A module checks behaviour: creation and locating, one lock and its return, a fallible export's tag and payload and their release. It does not copy constant values; the header states them.
- The suite builds `rorolala-ffi` itself: the release program does not depend on it, so nothing else in the gate produces the C library.
- Programs are C11 (`cc -std=c11 -Wall -Wextra -Werror`) and explicitly Unix: `cc` compiles, `-Wl,-rpath,` links.

## Subcommands

One file, one node, one shape. Before done:

- **Layering.** One file under the domain module, declared `#[command(node = "...", entry = Entry...)]`. `#[command]` parses and pre-validates what can be rejected immediately (exclusive modes, missing/unpaired positions), returning `Next`. The rest goes into `StateXxx` and a `#[chain]` handler: entry turns args into state, handler works. `#[chain(routeify)]` lets the handler use `?` for framework failures.
- **Global flags are consumed, not declared.** `--vault`, `--force`, `--offline` are picked from the whole argv and removed before any command. Request `&ResUsingVault`/`&ResForce`/`&ResOffline`; a command-level declaration is dead code.
- **Network.** A Vault exchange rejects `ErrorOffline` (252) under `--offline`; a command that only fetches Layout or content on the way to local work carries on. Fetch on demand via `crate::fetch::Sources`, never a whole-repo sync; only explicit `storage ...` commands move the repo. Check what is missing right before it is needed.
- **Exit codes.** Every branchable failure gets a constant in `src/exit_codes.rs`, an `exit_codes.<key>` doc above it, and the key in both languages in `i18n/exit_codes.yml`. Exit status is one byte: no constant above 255. Blocks are ten apart, one per topic; space is nearly gone. `src/exit_codes/explain.rs` is generated: never edit, commit when constants change.
- **Help.** `#[help(buffer)]` renders `t!("<area>.help")`; the usage line lists every accepted flag, including honoured globals.
- **Description.** `#[metadata(Entry...)]` and `desc_xxx() -> Description` with translated text: how a command is listed and found.
- **Completion.** Register `#[completion(Entry...)]` and `complete_xxx(ctx: ShellContext, ...) -> Suggest` for runtime-known values (Vault names, accounts, address history, paths); `suggest!()` when it knows nothing.
- **i18n.** Every key a call site names exists in `en` and `zh-CN` under `i18n/`, checked by `cargo ci i18n`. stdout is the contract: results via `t!`; progress and errors to stderr.
- **Errors.** A failure is a `Grouped` type implementing `Failure` (`name`, `reason`), registered with `failure!(Type)` and rendered by `#[renderer(buffer)]`, which sets the exit code. The command's `# Errors` doc lists every renderable failure.
- **Lint.** Handler params are injected resources, so their count depends on the command; above seven, a module-level `clippy::too_many_arguments` exception with a reason, because `#[chain]` copies the function's attrs onto its struct.
- **Tests.** Pure helpers get `#[cfg(test)]` in their own file; commands are checked by the `tests/` suites against the built programs.

## User

- Disagree with reasons: facts, code, cost, breakage. Never "I do not like it"; never quietly do the wrong thing.
- The user designs the interface: never invent commands, flags or options; ask first.
- The user reviews, runs CI and commits. Report what you verified and how.

## Work

- Iterate aggressively: the project is young, so breaking changes and incompatible replacements are expected. Choose the right shape, not the compatible one.
- Go as far as you can: read, run, compile. Never "maybe" or "probably". State what you did not do, why, and what is needed next.
- Keep asking back on unclear requests, with options and costs, until the plan is clear.
- Before starting, **restate** the plan: types, names, locations, breakage, callers. **Restate!**
- **Lay the build out for hand-off every round**, unless told not to. `cargo dev export` builds all of `build/`; for one part:
  - `export-lib`: C ABI into `build/lib` (C++ includes, CMake, C# bindings, two NuGet packages)
  - `export-cli`: programs into `build/bin`
  - `export-desktop`: Desktop, host, launcher into `build/bin/desktop`; existing C ABI, no plugins, daemon window or icon redraw
  - `export-book`: book search into `build/docs`
  - `export-daemon-gui`: daemon window into `build/bin`
  - `export-desktop-plugin`: plugins into `build/bin/desktop/plugins`
  - Anything else: read `dev/build/help.txt`.
- Each `export-*` builds only its part and does not promise the rest is consistent; that is the full `export`'s job.
- Each part has a build and an export command: `lib`, `cli`, `book`, `desktop`, `daemon-gui`, `desktop-plugin` build; `export-*` builds and lays out. The book and daemon window are written by both.
- A build command is partial and ignores heavy deps: `desktop` builds only the three Desktop programs against existing Rust output; `desktop-plugin` only the plugins. Neither rebuilds the C ABI or programs. It is fast and may fail on stale or absent output; take the full `export` then.
- When done, run `python dev/clean-up/clean-up-worktree.py`: it sweeps the temporary half of `.gitignore` and empty dirs, skipping the heavy dirs.

## Mechanics

- The gate is `cargo ci check`; its exit code is the only signal. Read it: `cargo ci check > /tmp/log 2>&1; echo $?`. Steps are `dev/ci` and `dev/build` commands.
- Full gate: `fmt`, `fmt-check`, `i18n`, `test`, `clippy`, `doc`, `generated`, `integration-test`, `dotnet-lint`, `dotnet-check`, in order, 20 to 30 minutes. Do not run it every round: run only the steps the change touches; full gate on request or before commit.
- Every crate denies `warnings`, `missing_docs`, `rust_2018_idioms`, `clippy::pedantic`, `clippy::nursery`. C# matches: `cargo ci dotnet-lint` runs `AnalysisMode=All` with every diagnostic an error; `.editorconfig` excuses each exempted rule with its reason. An excused rule is excused with reason, not a lowered bar.
- stdout is the contract; errors and progress to stderr.
- Integration suites are programs, not `#[test]`, run against the real binary via `ROLA_BIN_DIR`. The CLI is tested lightly on purpose.
- Temp files start with `__`, stay in the project root, and are deleted once used. git commands are read-only. Do not `cargo clean`.
- Do not assume the layout: runner and cache have moved; look before deciding a path.
- Compile what you claim. FFI changes are checked with real C/C++ compilers against the generated header (`cc -std=c17 -Wall -Wextra -Werror -fsyntax-only`); this caught that `struct X;` is only a C tag. `tests/ffi-c/` is the fuller C11 check.
