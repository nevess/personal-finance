# personal-finance

A desktop app (Rust) that brings together my accounts at Novo Banco, Banco Best and Banco CTT
and categorises my spending. The design is in [docs/design.md](docs/design.md).

**Status: M3 in progress (desktop app).** A Tauri + Leptos desktop app (see
[what's in it](#whats-in-the-app)) and a CLI, both on SQLite or PostgreSQL:
- accounts, and import with deduplication, using bundled formats for the Excel exports of
  **Novo Banco** and **Banco Best** (Banco CTT still to do)
- automatic categorisation: a default Portuguese category tree and starter rules, your own
  rules, merchant memory, detection of transfers between your accounts, and suggestions for
  the rest from similar transactions (never applied without you)
- a review flow and a monthly spending report
- automatic bank sync through Enable Banking (see [Bank sync](#bank-sync))

## Layout

| Crate | What it holds |
|---|---|
| `crates/domain` | Types, money parsing and formatting, dedup fingerprints. No IO. |
| `crates/importers` | Bank export parsers. Reads CSV and Excel 2003 XML (what banks call `.xls`) into a table, then maps the columns using a TOML format. Bundled bank formats are in `presets/`. |
| `crates/openbanking` | Client for the Enable Banking (PSD2) API, and the mapping of its transactions. |
| `crates/categoriser` | Description normalisation, merchant extraction, the rule engine, transfer pairing and category suggestions. Pure, no IO. |
| `crates/storage` | SeaORM entities, migrations, and the `Store` (SQLite + Postgres) |
| `crates/service` | Use cases and config, shared by the CLI and the desktop app |
| `crates/cli` | The `pf` binary |
| `crates/api` | Types shared by the desktop backend and the UI (builds for native and wasm32) |
| `app/src-tauri` | The desktop app's backend (Tauri 2): one command per use case, over `pf-service` |
| `app/ui` | The desktop app's UI (Leptos, compiled to WebAssembly with trunk). Its own Cargo workspace. |

## Desktop app

One-time setup:

```powershell
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
cargo install tauri-cli --version "^2" --locked
```

Run it in development (rebuilds the UI on change), or build a release binary:

```powershell
cd app\src-tauri; cargo tauri dev
cd app\src-tauri; cargo tauri build --no-bundle   # → target\release\personal-finance.exe
```

It uses the same configuration and database as the CLI. The UI is in **English and
Portuguese**: it follows the Windows language at first, and the choice made in Settings is
remembered. Texts live in `app/ui/src/i18n/` (one file per language); a missing translation
doesn't compile. The backend's error messages are English; the ones the app can show are put
into Portuguese in `app/ui/src/i18n/errors.rs`. The CLI is English only.

To work on the UI in a browser without the backend, run `trunk serve` in `app\ui` and open
`http://localhost:1420/?mock`: a mock backend serves made-up data. `?mock=empty` has no
transactions (the first-run screens) and `?mock=many` has 480 (paging).

### What's in the app

| Page | What it is for |
|---|---|
| Overview | The month at a glance: spent, income, what is left, budget status, top categories, latest transactions. Opens first. |
| Review | Transactions without a category. Choosing one saves it at once (with Undo) and moves to the next. Similar past transactions give suggestions to accept, one by one or all together. |
| Transactions | Everything, with search, filters, sorting and "show more". Categories are changed in place, or for several ticked rows at once. |
| Spending | Money out per top-level category and month: chart and table. A figure opens its transactions. |
| Budgets | A monthly limit per category, with pace and status. |
| Import | A bank export from a file (chosen, typed or dropped on the window), with preview, and the history of past imports. |
| Bank sync | Connections to banks, which account each bank account feeds, and the one-time setup. |
| Accounts | Add, rename and delete accounts. |
| Categories | The category tree: create, rename, move, archive, delete. |
| Rules | Your rules (add, change, delete) and the built-in ones (switch off and on). |
| Settings | Language, where the data is, the log folder, and clearing the imported data. |

Categories are chosen with a field you can type into: it narrows to what matches, ignoring
case and accents. Deleting an account that has transactions deletes them with it, after its
name is typed; clearing all imported data is on the Settings page.

## CLI

```powershell
cargo build
.\target\debug\pf.exe formats
.\target\debug\pf.exe account add "Novo Banco - Ordem" --institution "Novo Banco"
.\target\debug\pf.exe import $HOME\Downloads\novobanco.xls -a "Novo Banco - Ordem" -f novobanco --dry-run
.\target\debug\pf.exe import $HOME\Downloads\novobanco.xls -a "Novo Banco - Ordem" -f novobanco
.\target\debug\pf.exe tx list
```

Then categorise what the defaults didn't:

```powershell
.\target\debug\pf.exe tx list --uncategorised
.\target\debug\pf.exe tx set-category <id> "Supermercado" --rule   # <id>: last characters shown by tx list
.\target\debug\pf.exe rule add "EMPRESA XPTO" -c "Salário" --credit --dry-run
.\target\debug\pf.exe report --months 6
```

`set-category` remembers the merchant for next time, and `--rule` also creates a rule.

Monthly budgets per category (they include sub-categories; a change applies from the given month on):

```powershell
.\target\debug\pf.exe budget set Supermercado 300
.\target\debug\pf.exe budget list
.\target\debug\pf.exe budget remove Supermercado --from 2027-01
```
`pf category list` and `pf rule list --all` show the tree and the rules.

`-f` takes a bundled format (`novobanco`, `bancobest`) or a path to your own format file
(e.g. `samples\formats\generic-pt-debit-credit.toml` with `samples\sample-statement.csv`).

Importing (and `pf bank link`) asks from which day on to bring transactions; earlier ones are left
out. Give it with `--from 2026-01-01`, or `--all` for everything, to not be asked. A script that
gives neither gets everything.

Re-importing the same file, or an export with overlapping dates, never creates duplicates.

## Bank sync

Transactions can come straight from the banks through [Enable Banking](https://enablebanking.com),
a licensed PSD2 service. Set it up once, in the app (Bank sync page) or with the CLI:

1. At <https://enablebanking.com/cp/applications>, register a **production** application with the
   redirect address `https://localhost/personal-finance`, then activate it by linking your own
   accounts (restricted mode, for personal use). Keep the private key file (`.pem`).
2. Enter the application id and the key file, connect a bank, and choose which account each bank
   account goes into:

```powershell
.\target\debug\pf.exe bank setup --application-id <id> --private-key C:\path\to\key.pem
.\target\debug\pf.exe bank available
.\target\debug\pf.exe bank connect "<bank>"      # asks you to paste back the address you end up at
.\target\debug\pf.exe bank list
.\target\debug\pf.exe bank link <bank account id> "Novo Banco - Ordem"
.\target\debug\pf.exe bank sync
```

After authorising, the browser goes to the redirect address, where nothing answers: the page fails
to load, and that's expected. Its address is what you paste.

While the desktop app is open, each account syncs every 6 hours (many banks allow 4 unattended
requests a day). `pf bank sync --due` does the same from a scheduled task. Banks end the consent
after a while (at most 180 days): the app then shows a badge, and "Renew access" keeps everything linked.

Syncing and importing files can be mixed: a transaction that came from one isn't added by the other.

## Database

- Default: a local SQLite file in `%LOCALAPPDATA%\personal-finance\data\`. Config is in
  `%APPDATA%\personal-finance\config\config.toml`.
- Shared: `pf config set-database postgres://user:pass@host:5432/pf` (migrations run
  automatically). Several instances can use the same database at once.
- Per command: `--database-url ...` or the `PF_DATABASE_URL` environment variable.
- `PF_HOME=<dir>` puts the config and the default database in `<dir>` (useful for testing).

### Starting over

"Clear imported data" on the Settings page (or `pf db clear`) deletes every transaction and the
import history, after a warning and a typed confirmation. Accounts, categories, rules, remembered
merchants, budgets and bank connections are kept. It can't be undone, so copy the database first.

## Log

The app and the CLI write what they do (start, database upgrades, syncs, bank errors and retries,
imports, errors, crashes) to `%LOCALAPPDATA%\personal-finance\logs`, one file per day, kept for 14
days. "Open log folder" on the Settings page opens it. It has account and file names, but never
descriptions, amounts, IBANs, card numbers or keys.

## Tests

```powershell
cargo test
```

To run the storage tests against PostgreSQL too, set `PF_TEST_POSTGRES_URL` to an empty,
disposable database.
