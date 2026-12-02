---
title: "The Web View"
description: "How `rola-daemon --web` serves a read-only view of the registered Vaults over loopback, which pages it has, and how its title and styles are chosen."
keywords: daemon, web, rola-daemon, layout, members, index, entry, versions, tree, css, loopback, read-only
---

# The Web View

`rola-daemon --web` starts an HTTP listener beside the daemon and serves a read-only view of the Vaults registered on this machine. The listener binds `127.0.0.1` only. Pages show hashes and counts; they send no content bytes and accept no form that writes.

## Starting it

```sh
rola-daemon [--web|--no-web] [--css <FILE>]
rola-daemon --web
rola-daemon --no-web
rola-daemon --web --css my-style.css
```

| Flag           | What it does                                                                      |
| -------------- | --------------------------------------------------------------------------------- |
| `--web`        | Starts the listener for this run, even when `web.web` is `false`.                 |
| `--no-web`     | Keeps the listener off for this run, even when `web.web` is `true`.               |
| `--css <FILE>` | Serves `FILE` after the embedded stylesheet. The flag needs `--web` or `web.web`. |

The run's flags come before the machine's `[web]` preferences:

```toml
[web]
web = false
web-http-port = 7718
web-style = "default"
web-style-override = ""
```

| Key                      | Default     | Meaning                                                       |
| ------------------------ | ----------- | ------------------------------------------------------------- |
| `web.web`                | `false`     | Whether the daemon starts the listener.                       |
| `web.web-http-port`      | `7718`      | The loopback port, separate from the protocol port `--port`.  |
| `web.web-style`          | `"default"` | One of `default`, `drafting` and `retro`.                     |
| `web.web-style-override` | empty       | A CSS file loaded after the embedded style. Empty means none. |

`--css` names the override for one run; `web-style-override` names it for every run. The embedded style always loads first, so an override changes variables and rules rather than replacing the sheet.

The page text is written in the language the daemon started in. `ROLA_LANG`, `APP_LANG` or `LANG` chooses it, and `en` and `zh-CN` are the languages this build carries.

## Pages

The first page lists the namespaces. Each namespace has three tabs:

| Tab     | What it shows                                                                                                                   |
| ------- | ------------------------------------------------------------------------------------------------------------------------------- |
| Layout  | Every path in one tree, with kind, holder, version, UUID and description. The holder and kind chips filter the tree.            |
| Members | The same entries grouped by the account that holds them. Entries no account holds sit under `?/`.                               |
| Index   | The version index by object kind: versions, variants, creator strings, message strings, storage keys, manifests and tree roots. |

Select a row to open its entry page. An entry page has up to three tabs:

| Tab      | What it shows                                                                                                                                         |
| -------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| Entry    | Path, UUID, kind, holder, version, description, preference and the content key.                                                                       |
| Versions | The chain from the current version to the first, with creator, message, base and join, and the variants based on the chain that no version points at. |
| Tree     | The root node and its direct entries. It appears for tree entries only.                                                                               |

## Routes

| Route                                   | Page                                |
| --------------------------------------- | ----------------------------------- |
| `/`                                     | The namespaces this machine serves. |
| `/<NAMESPACE>/`                         | Layout.                             |
| `/<NAMESPACE>/members/`                 | Members.                            |
| `/<NAMESPACE>/index/`                   | Index.                              |
| `/<NAMESPACE>/entries/<UUID>/`          | Entry.                              |
| `/<NAMESPACE>/entries/<UUID>/versions/` | Versions.                           |
| `/<NAMESPACE>/entries/<UUID>/tree/`     | Tree, for a tree entry.             |

The Layout tab also reads `?owner=all`, `?owner=free`, `?owner=<ACCOUNT>` and `?kind=file` or `?kind=tree`. Every page reads `?theme=light` and `?theme=dark`.

## Title and Vault name

The browser title and the H1 are the namespace. `rola-daemon register <NAMESPACE> <PATH>` chooses it, so one Vault served under two names shows two titles.

The line under the H1 is the Vault's description, and the name in the facts list is the Vault's name. Both come from the Vault's `vault.toml`:

```toml
[vault_config]
vault_name = "Local Vault"
vault_description = "New Rola Vault"
```

A new Vault is named after the directory it is made in, and its description starts as `New Rola Vault`. The sample above writes both fields explicitly. The same two values are what `rola vault handshake` reports, so the page and a caller see one Vault.

## Styles

| Style      | Look                                                         |
| ---------- | ------------------------------------------------------------ |
| `default`  | Neutral monospace with light and dark palettes.              |
| `drafting` | Serif engineering drawing on grid paper.                     |
| `retro`    | Typewriter print, and an amber terminal in the dark palette. |

Every style follows the system's light or dark preference. `?theme=light` and `?theme=dark` pin one for a page.

## What it does not do

- It binds to loopback only. There is no authentication and no option that exposes it to another machine.
- It writes nothing. `hold`, `giveup`, `sync` and path moves stay in the CLI.
- It sends no content bytes. Pages show hashes, keys and counts.
- It does not search free text. The only filters are holder and kind.
- It does not merge nested Vaults into one view. Each registered namespace is one page.
- It has no `draft style` button. That button belongs to the static draft; a served page gets its style from `web-style` and `web-style-override`.
