# rola-migrate

## Introduction

The migrations a release carries, one tool to a file. `rola migrate tree-bumper` converts what an
earlier version wrote into what this one reads, in place, and says what it changed.

## Boundary

It owns the tool table, the word a run is dispatched by, and the sentences the program says. It does
not own any one migration: each tool is a file under `src/tools`, it reads the old format in that
file, and it writes through `librorolala`. It is not a `rola` command and does not use mingling: a run
that writes `migrate` asks for this program, which `rola` finds beside itself and hands the words
after `migrate` as they were written.

# Contributing

A migration is written for the versions it stands between and kept as it is written: what it reads is
the shape an earlier version wrote, so correcting it to a newer shape would be reading something
else.

## What can be contributed

- A tool. One file under `src/tools/`, named for the tool in snake case: `src/tools/tree_bumper.rs`
  is `rola migrate tree-bumper`. The file declares one function,
  `pub fn migrate_tool_entry(args: &[String]) -> ExitCode`, and its first doc line is what the
  listing shows. Nothing else is edited: `src/tools/mod.rs` and `src/registry.rs` are generated from
  the directory by `build.rs`, and a file without that function stops the build.
- Flags. A tool takes its own words with `arg-picker`, the parser this program and `rola` are both
  built on. The program itself parses one flag, `--help`, and hands every other word to the tool.
- The sentences the program says, under `i18n/`, in English and Chinese.

## What it needs

- Rust, at the toolchain the workspace pins.
- For a migration to be checked, a fixture written by the version it migrates: an object, a Layout or
  a store captured from the build that wrote the old shape, carried under `tests/migrate/fixtures`
  with a note saying which commit made it and how. A fixture this build makes would be checking this
  build's reading of the old shape rather than the shape an earlier one wrote.

## Checks

`cargo ci fmt-check`, `cargo ci clippy` and `cargo ci test` cover the program, and
`cargo ci generated` compares the two generated files with what the directory produces. Running
`rola migrate` needs the program beside `rola`, which `cargo dev export-cli` lays out.
