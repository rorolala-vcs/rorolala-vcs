---
name: rola-vcs
description: When you see a .rola directory, you are in a RorolalaVCS workspace. Load this SKILL to learn how to use it.
---

# Check whether RorolalaVCS is installed

If RorolalaVCS is installed on this machine, there should be a binary named `rola`. If it doesn't exist, nothing else matters.

# Check whether you are currently under the control of `git-rola` or `rola`

RorolalaVCS is split into `git-rola` and `rola`:

- `git-rola`: Manages assets using `rola.toml` + `rola.lock`, operated with the `git-rola` binary. The current `.git` repository should have hooks registered by `git-rola`. If it doesn't, run `git rola init`.
- `rola`: An ordinary RorolalaVCS workspace, operated with the `rola` command line. All files are versioned individually. A directory containing `.rola-tree` is treated as a single unit and is operated on with the `rola tree` command.

## Git + Rorolala

Characteristics of this directory: both `.git/` and `rola.toml` exist, and `rola.lock` and `.rola/` may also exist.

## Rorolala

Characteristics of this directory: only `.rola/` exists.

# Learn more

You can run `rola docs --search <keywords>` (in English) to search related articles and learn RorolalaVCS concepts; details are not repeated here.

# Other

To operate on Rorolala files, you can use `rola fs-ops [mv|cp|rm] <A> <B>`, which automatically handles the semantics of file moves and deletions.

Note: When using `rola fs-ops cp` to copy a tracked file, you will get a file with the same content and the same version chain but a different identity. Be aware of this.
