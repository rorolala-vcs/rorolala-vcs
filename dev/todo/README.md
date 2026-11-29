# todo

## Introduction

Creates and lists the plans and audits under `todo/`, the working notes the `plan`, `audit` and
`work` skills read and write. `todo.py new-plan` and `todo.py new-audit` write the skeleton and its
frontmatter by the naming rule, and `todo.py list` reports what is there.

## Boundary

It owns the directory layout, the kebab-case rule and the frontmatter the commands fill. It does not
decide the content of a plan or an audit, run a build or the gate, or add the files to git.
