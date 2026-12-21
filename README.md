# personal-finance

A desktop app (Rust) that brings together my accounts at Novo Banco, Banco Best and Banco CTT
and categorises my spending. The design is in [docs/design.md](docs/design.md).

**Status: M3 in progress (desktop app).** A Tauri + Leptos desktop app (review queue,
transactions, import, rules, spending chart) and a CLI, both on SQLite or PostgreSQL:
- accounts, and import with deduplication, using bundled formats for the Excel exports of
  **Novo Banco** and **Banco Best** (Banco CTT still to do)
- automatic categorisation: a default Portuguese category tree and starter rules, your own
  rules, merchant memory, and detection of transfers between your accounts
- a review flow and a monthly spending report

## Layout

| Crate | What it holds |
|---|---|
| `crates/domain` | Types, money parsing and formatting, dedup fingerprints. No IO. |
| `crates/importers` | Bank export parsers. Reads CSV and Excel 2003 XML (what banks call `.xls`) into a table, then maps the columns using a TOML format. Bundled bank formats are in `presets/`. |
| `crates/categoriser` | Description normalisation, merchant extraction, the rule engine and transfer pairing. Pure, no IO. |
| `crates/storage` | SeaORM entities, migrations, and the `Store` (SQLite + Postgres) |
| `crates/service` | Use cases and config, shared by the CLI and the future Tauri app |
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
Portuguese**: it follows the Windows language at first, and the choice in the sidebar is
remembered. Texts live in `app/ui/src/i18n/` (one file per language); a missing translation
doesn't compile. The CLI is English only. To work on the UI in a browser
without the backend, run `trunk serve` in `app\ui` and open `http://localhost:1420/?mock`:
a mock backend serves made-up data.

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

Re-importing the same file, or an export with overlapping dates, never creates duplicates.

## Database

- Default: a local SQLite file in `%LOCALAPPDATA%\personal-finance\`. Config is in
  `%APPDATA%\personal-finance\config\config.toml`.
- Shared: `pf config set-database postgres://user:pass@host:5432/pf` (migrations run
  automatically). Several instances can use the same database at once.
- Per command: `--database-url ...` or the `PF_DATABASE_URL` environment variable.
- `PF_HOME=<dir>` puts the config and the default database in `<dir>` (useful for testing).

## Tests

```powershell
cargo test
```

To run the storage tests against PostgreSQL too, set `PF_TEST_POSTGRES_URL` to an empty,
disposable database.
