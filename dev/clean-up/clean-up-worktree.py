#!/usr/bin/env python3
"""Remove the temporary entries and empty directories from the worktree.

The root `.gitignore` is split at its `# gitignore-boundary` line. Everything after that line is
temporary output a working session may throw away: drafts, logs, editor state, coverage and the
like. This script deletes exactly what that half ignores, then removes every directory left with
no entries, deepest first. The half above the line is never read as a deletion rule.

The directories named in `SKIP_DIRS` are never entered and never removed, at any depth: they are
caches, history, the third-party clone, build output and the user's plans, and some are far too
large to scan for a cleanup. They are added to the temporary ignore file so git prunes them too.

Usage:
    python dev/clean-up/clean-up-worktree.py

Every removed path is printed on stdout, failures on stderr. The exit code is 1 when the boundary
is missing or anything could not be removed.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
import tempfile
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
GITIGNORE = ROOT / ".gitignore"
BOUNDARY = "# gitignore-boundary"

# A directory with one of these names is passed over by name alone, at any depth: the build and the
# tools own its contents, and some of them are far larger than a sweep should read.
SKIP_DIRS = frozenset({".cache", ".git", "THIRD_PARTY", "build", "todo"})

# Windows resolves these names to devices, so a plain unlink reaches the device and not the file a
# redirected command left behind.
WINDOWS_DEVICE_NAMES = frozenset({"nul"})


@dataclass
class Report:
    """What a sweep removed, and what it could not."""

    files: list[str] = field(default_factory=list)
    directories: list[str] = field(default_factory=list)
    errors: list[str] = field(default_factory=list)


def relative(path: Path) -> str:
    """Return the path as the repository sees it, with forward slashes on every platform."""
    return path.relative_to(ROOT).as_posix()


def is_tree_directory(entry: os.DirEntry[str]) -> bool:
    """Return whether `entry` is a directory of the tree, not a link to one elsewhere."""
    if entry.is_symlink():
        return False
    is_junction = getattr(os.path, "isjunction", None)
    if is_junction is not None and is_junction(entry.path):
        return False
    return entry.is_dir(follow_symlinks=False)


def temporary_patterns() -> list[str]:
    """Return the `.gitignore` lines below the boundary, then the directories a sweep must skip."""
    try:
        lines = GITIGNORE.read_text(encoding="utf-8").splitlines()
    except OSError as error:
        raise RuntimeError(
            f"cannot read {relative(GITIGNORE)}: {error.strerror or error}"
        ) from error

    markers = [index for index, line in enumerate(lines) if line.startswith(BOUNDARY)]
    if len(markers) != 1:
        raise RuntimeError(
            f"{relative(GITIGNORE)} states {len(markers)} '{BOUNDARY}' lines, one is wanted"
        )

    patterns = lines[markers[0] + 1 :]
    # Appended last so a skip wins over any negation the temporary half may gain later.
    patterns.extend(f"{name}/" for name in sorted(SKIP_DIRS))
    return patterns


def ignored_entries(patterns: list[str]) -> list[tuple[Path, bool]]:
    """Return the paths git says the temporary half ignores, with whether each is a directory."""
    exclude: Path | None = None
    try:
        with tempfile.NamedTemporaryFile(
            "w",
            encoding="utf-8",
            newline="\n",
            dir=ROOT,
            prefix="__clean-up-",
            suffix=".gitignore",
            delete=False,
        ) as handle:
            exclude = Path(handle.name)
            handle.write("\n".join(patterns))
            handle.write("\n")

        command = [
            "git",
            "ls-files",
            "--others",
            "--ignored",
            "--directory",
            "-z",
            f"--exclude-from={exclude}",
        ]
        try:
            result = subprocess.run(
                command,
                cwd=ROOT,
                capture_output=True,
                check=False,
            )
        except OSError as error:
            raise RuntimeError(f"cannot run git: {error.strerror or error}") from error

        if result.returncode != 0:
            detail = result.stderr.decode(errors="replace").strip()
            raise RuntimeError(f"git ls-files failed: {detail or result.returncode}")

        entries: list[tuple[Path, bool]] = []
        for raw in result.stdout.split(b"\0"):
            if not raw:
                continue
            path = Path(os.fsdecode(raw))
            if path.is_absolute() or ".." in path.parts or not path.parts:
                raise RuntimeError(f"git returned a path outside the tree: {path}")
            if path == Path(exclude.name):
                continue
            if any(part in SKIP_DIRS for part in path.parts):
                continue
            entries.append((path, raw.endswith(b"/")))
        return entries
    finally:
        if exclude is not None:
            exclude.unlink(missing_ok=True)


def unlink(path: Path) -> None:
    """Remove one file, reaching a Windows device name through the extended-length prefix."""
    if os.name == "nt" and path.name.lower() in WINDOWS_DEVICE_NAMES:
        directory = os.path.abspath(path.parent).replace("/", "\\").rstrip("\\/")
        os.unlink(f"\\\\?\\{directory}\\{path.name}")
    else:
        path.unlink()


def remove_file(path: Path, report: Report) -> None:
    """Remove one temporary file, recording a failure instead of raising it."""
    try:
        unlink(path)
    except OSError as error:
        report.errors.append(f"{relative(path)}: {error.strerror or error}")
    else:
        report.files.append(relative(path))


def remove_tree(path: Path, report: Report) -> None:
    """Remove one temporary directory and everything under it, recording a failure."""
    try:
        shutil.rmtree(path)
    except OSError as error:
        report.errors.append(f"{relative(path)}: {error.strerror or error}")
    else:
        report.directories.append(relative(path))


def remove_if_empty(directory: Path, report: Report) -> None:
    """Remove `directory` when it holds no entries at all."""
    try:
        with os.scandir(directory) as entries:
            if next(entries, None) is not None:
                return
        directory.rmdir()
    except OSError as error:
        report.errors.append(f"{relative(directory)}: {error.strerror or error}")
    else:
        report.directories.append(relative(directory))


def sweep(directory: Path, report: Report) -> None:
    """Remove the subdirectories under `directory` that are or end up empty."""
    try:
        with os.scandir(directory) as entries:
            children = sorted(entries, key=lambda entry: entry.name)
    except OSError as error:
        report.errors.append(f"{relative(directory)}: {error.strerror or error}")
        return

    for entry in children:
        if not is_tree_directory(entry):
            continue
        if entry.name in SKIP_DIRS:
            continue
        # The child is swept first, so a directory that held only a temporary file is empty by the
        # time its parent asks whether it can go.
        path = Path(entry.path)
        sweep(path, report)
        remove_if_empty(path, report)


def main() -> int:
    """Sweep the repository root and print what changed."""
    report = Report()
    try:
        patterns = temporary_patterns()
        entries = ignored_entries(patterns)
    except RuntimeError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1

    entries.sort(key=lambda item: (item[1], -len(item[0].parts), item[0].as_posix()))
    for path, is_directory in entries:
        if is_directory:
            remove_tree(ROOT / path, report)
        else:
            remove_file(ROOT / path, report)

    sweep(ROOT, report)

    for path in report.files:
        print(path)
    for path in report.directories:
        print(f"{path}/")

    for message in report.errors:
        print(f"error: {message}", file=sys.stderr)

    if report.files or report.directories:
        print(
            f"removed {len(report.files)} files and "
            f"{len(report.directories)} directories"
        )
    elif not report.errors:
        print("nothing to remove")
    return 1 if report.errors else 0


if __name__ == "__main__":
    raise SystemExit(main())
