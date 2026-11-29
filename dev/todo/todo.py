#!/usr/bin/env python3
"""Create and list the plans and audits under `todo/`.

The `plan`, `audit` and `work` skills keep their working notes under `todo/`, one directory per
subject. This script writes the skeleton by the naming rule, so the directory name, the file name
and the frontmatter are the same on every run, and lists what is already there.

Usage:
    python dev/todo/todo.py new-plan chunking-registry --work-on wip/chunking-registry
    python dev/todo/todo.py new-audit chunking
    python dev/todo/todo.py list
    python dev/todo/todo.py list plan
    python dev/todo/todo.py list audit --json
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TODO = ROOT / "todo"
KEBAB = re.compile(r"^[a-z0-9]+(?:-[a-z0-9]+)*$")

PLAN_TEMPLATE = """\
---
base-commit: {base}
date: {date}
work-on: {work_on}
---

# <Title in the user's words>

## Goal

One paragraph. What is true after the work that is not true now.

## Decisions

| Decision | Value | Why |
| --- | --- | --- |

## Steps

### S1. <verb phrase>

- **Files**: `<path>:<line>`
- **Change**: what the code says now, and what it says after.
- **Verify**: `<command>`
- **Status**: pending

## Verification

The `cargo ci check` steps this change reaches, in order, and why the others do not.

## Out of scope

## Revisions

| Date | Base | What changed |
| --- | --- | --- |

## Open questions
"""

AUDIT_TEMPLATE = """\
---
base-commit: {base}
date: {date}
---

# Audit: {date}, {base}

## Scope

## Method

## Summary

| State | Count |
| --- | --- |
| High | 0 |
| Medium | 0 |
| Low | 0 |

## Findings

### High

### Medium

### Low

## Changes since the previous entry

## Not checked
"""


def kebab(value: str) -> str:
    """Accept a subject name only when it is kebab-case."""
    if not KEBAB.fullmatch(value):
        raise argparse.ArgumentTypeError(
            "must be kebab-case: lowercase letters and digits joined by single hyphens"
        )
    return value


def head_commit() -> str:
    """Return the seven-character hash of HEAD, or raise when the tree has none."""
    try:
        result = subprocess.run(
            ["git", "rev-parse", "--short=7", "HEAD"],
            cwd=ROOT,
            capture_output=True,
            text=True,
            check=False,
        )
    except OSError as error:
        raise RuntimeError(f"cannot run git: {error}") from error
    commit = result.stdout.strip()
    if result.returncode != 0 or not commit:
        raise RuntimeError(
            "git rev-parse failed; run the script from a rorolala-vcs checkout"
        )
    return commit


def write_new(path: Path, text: str) -> None:
    """Write UTF-8 with LF, creating the directory; the caller has checked that the file is new."""
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8", newline="\n")


def relative(path: Path) -> str:
    """Return the path as the repository sees it, with forward slashes on every platform."""
    return path.relative_to(ROOT).as_posix()


def new_plan(name: str, work_on: str | None) -> int:
    """Write `todo/plan-<name>/README.md` and refuse an existing directory."""
    readme = TODO / f"plan-{name}" / "README.md"
    if readme.parent.exists():
        print(f"error: plan already exists: {relative(readme)}", file=sys.stderr)
        return 1
    try:
        base = head_commit()
    except RuntimeError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    write_new(
        readme,
        PLAN_TEMPLATE.format(
            base=base,
            date=datetime.now().strftime("%Y-%m-%d"),
            work_on=work_on or f"wip/{name}",
        ),
    )
    print(relative(readme))
    return 0


def new_audit(subject: str) -> int:
    """Write `todo/audit-<subject>/AUDIT-<date>-<time>.md` and never overwrite a record."""
    directory = TODO / f"audit-{subject}"
    if directory.exists() and not directory.is_dir():
        print(f"error: a file is in the way: {relative(directory)}", file=sys.stderr)
        return 1
    try:
        base = head_commit()
    except RuntimeError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    now = datetime.now()
    date = now.strftime("%Y-%m-%d")
    record = directory / f"AUDIT-{date}-{now.strftime('%H%M%S')}.md"
    if record.exists():
        print(
            f"error: an audit already exists for this second: {relative(record)}",
            file=sys.stderr,
        )
        return 1
    write_new(record, AUDIT_TEMPLATE.format(base=base, date=date))
    print(relative(record))
    return 0


def frontmatter(path: Path) -> dict[str, str]:
    """Return the `key: value` lines between the first two `---` lines, or an empty map."""
    lines = path.read_text(encoding="utf-8").splitlines()
    if not lines or lines[0].strip() != "---":
        return {}
    values: dict[str, str] = {}
    for line in lines[1:]:
        if line.strip() == "---":
            return values
        key, separator, value = line.partition(":")
        if separator:
            values[key.strip()] = value.strip()
    return {}


def open_questions(path: Path) -> int:
    """Return the non-empty lines under `## Open questions`, which is zero in a ready plan."""
    lines = path.read_text(encoding="utf-8").splitlines()
    try:
        start = next(
            i for i, line in enumerate(lines) if line.strip() == "## Open questions"
        )
    except StopIteration:
        return 0
    count = 0
    for line in lines[start + 1 :]:
        if line.startswith("## "):
            break
        if line.strip():
            count += 1
    return count


def plans() -> list[dict[str, object]]:
    """Return every plan, sorted by path, with the frontmatter a reader needs."""
    found: list[dict[str, object]] = []
    if not TODO.is_dir():
        return found
    for readme in sorted(TODO.glob("plan-*/README.md")):
        meta = frontmatter(readme)
        found.append(
            {
                "kind": "plan",
                "name": readme.parent.name.removeprefix("plan-"),
                "path": relative(readme),
                "base": meta.get("base-commit", "?"),
                "date": meta.get("date", "?"),
                "work_on": meta.get("work-on", "?"),
                "open_questions": open_questions(readme),
            }
        )
    return found


def audits() -> list[dict[str, object]]:
    """Return every audit record, sorted by path, one entry per file."""
    found: list[dict[str, object]] = []
    if not TODO.is_dir():
        return found
    for record in sorted(TODO.glob("audit-*/AUDIT-*.md")):
        meta = frontmatter(record)
        found.append(
            {
                "kind": "audit",
                "subject": record.parent.name.removeprefix("audit-"),
                "path": relative(record),
                "base": meta.get("base-commit", "?"),
                "date": meta.get("date", "?"),
            }
        )
    return found


def render(entries: list[dict[str, object]]) -> None:
    """Print one line per entry, or `none` when the list is empty."""
    if not entries:
        print("none")
        return
    for entry in entries:
        line = f"{entry['path']}    base {entry['base']} ({entry['date']})"
        if entry["kind"] == "plan":
            questions = entry["open_questions"]
            state = "none" if questions == 0 else str(questions)
            line += f"    work-on {entry['work_on']}    open questions: {state}"
        print(line)


def list_todos(what: str | None, as_json: bool) -> int:
    """Print the frontmatter of the plans and audits, as text or JSON."""
    found: list[dict[str, object]] = []
    if what in (None, "plan"):
        found.extend(plans())
    if what in (None, "audit"):
        found.extend(audits())

    if as_json:
        json.dump(found, sys.stdout, ensure_ascii=False, indent=2)
        print()
        return 0

    if what is None:
        print("plans")
        render([entry for entry in found if entry["kind"] == "plan"])
        print()
        print("audits")
        render([entry for entry in found if entry["kind"] == "audit"])
        return 0

    render(found)
    return 0


def main() -> int:
    """Parse the command and run it."""
    parser = argparse.ArgumentParser(
        description="Create and list the plans and audits under todo/.",
    )
    subcommands = parser.add_subparsers(dest="command", required=True)

    plan = subcommands.add_parser(
        "new-plan",
        help="write todo/plan-<name>/README.md",
    )
    plan.add_argument(
        "name",
        type=kebab,
        help="kebab-case subject, such as chunking-registry",
    )
    plan.add_argument(
        "--work-on",
        metavar="BRANCH",
        help="the branch the plan is implemented on. The default is wip/<name>.",
    )

    audit = subcommands.add_parser(
        "new-audit",
        help="write todo/audit-<subject>/AUDIT-<date>-<time>.md",
    )
    audit.add_argument(
        "subject",
        type=kebab,
        help="kebab-case subject, such as chunking",
    )

    listing = subcommands.add_parser(
        "list",
        help="list the plans and audits with their frontmatter",
    )
    listing.add_argument(
        "kind",
        nargs="?",
        choices=("plan", "audit"),
        help="the kind to list. The default is both.",
    )
    listing.add_argument(
        "--json",
        action="store_true",
        help="print the result as JSON instead of text.",
    )

    args = parser.parse_args()
    if args.command == "new-plan":
        return new_plan(args.name, args.work_on)
    if args.command == "new-audit":
        return new_audit(args.subject)
    return list_todos(args.kind, args.json)


if __name__ == "__main__":
    raise SystemExit(main())
