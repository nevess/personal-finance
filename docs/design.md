# Personal Finance — High-Level Design

Status: draft · 2026-12-20

## 1. Goals

- Bring transactions from **Novo Banco**, **Banco Best** and **Banco CTT** into one place.
- **First focus: spending categorisation.** Every transaction gets a category, and I can see where the money goes each month.
- Desktop app on Windows, written in **Rust**.
- Local database by default. Optionally an **external, shared database** that several app instances (e.g. two PCs) use at the same time.

Out of scope for the MVP: automatic bank sync (since added, §12), budgets (since added, §11), net worth, investments. The design leaves room for them.

## 2. Key decisions

| Topic | Decision | Why |
|---|---|---|
| Desktop shell | **Tauri 2** (Rust core, web UI in a webview) | Native Rust backend, small binary, and a mature UI ecosystem for tables and charts. The pure-Rust alternatives (egui, Iced, Slint) are weaker for data-heavy screens. |
| UI layer | **Leptos 0.8** (Rust → WASM, client-side rendered), chosen 2026-12-21 | All Rust; charts are hand-written SVG |
| Database | **SQLite** (default, a local file) or **PostgreSQL** (shared) | SQLite needs zero setup. Postgres handles several concurrent writers on different machines properly. |
| DB access | **SeaORM** + `sea-orm-migration` | One code path and one set of migrations for both SQLite and Postgres. sqlx's compile-time checking doesn't work across two backends without duplicating queries. |
| IDs | **UUID v7** | Instances can create rows without coordinating, and v7 still sorts by time. |
| Money | `i64` minor units (cents) + ISO currency code | Never floats. |
| Time | Store UTC timestamps. `booking_date` is a plain `Date`. | Bank dates have no time zone. |
| Data in (MVP) | **File import** (CSV/XLSX exports from home banking) | Works for all three banks today, with no aggregator account needed. |
| Data in (sync) | **Enable Banking** (PSD2 aggregator), producing the same `RawTransaction`s as the importers (§12) | Automatic sync; free for one's own accounts |

## 3. Architecture

```
┌────────────────────────── Tauri desktop app ──────────────────────────┐
│  UI (webview)                                                         │
│   Overview · Review · Transactions · Spending · Budgets · setup pages │
│        │  tauri commands / events                                     │
│  ┌─────▼──────────────────────────────────────────────────────────┐   │
│  │ app-service (use cases)                                        │   │
│  │  import_file · categorise · recategorise · create_rule · report│   │
│  └───┬───────────────┬──────────────────┬─────────────────────────┘   │
│      │               │                  │                             │
│ ┌────▼─────┐  ┌──────▼───────┐  ┌───────▼────────┐                    │
│ │importers │  │ categoriser  │  │ storage (repo) │                    │
│ │ novobanco│  │ normalise →  │  │ SeaORM         │                    │
│ │ best     │  │ rules →      │  │ migrations     │                    │
│ │ ctt      │  │ merchant mem │  └───────┬────────┘                    │
│ │ (sync)   │  │ → (ML/LLM)   │          │                             │
│ └──────────┘  └──────────────┘          │                             │
└─────────────────────────────────────────┼─────────────────────────────┘
                                          ▼
                         SQLite file  ──or──  PostgreSQL (shared)
```

### Cargo workspace

```
crates/
  domain/       # types: Account, Transaction, Category, Rule, Money… (no IO)
  categoriser/  # description normalisation + rule engine + merchant memory (pure, heavily unit-tested)
  importers/    # one parser per bank/format → Vec<RawTransaction>
  storage/      # SeaORM entities, migrations, repositories, DB config
  service/      # use cases that tie the crates together; used by the app and the CLI
  cli/          # dev/power tool: import, recategorise, dump report (useful before the UI exists)
app/            # Tauri 2 app (src-tauri + UI)
```

The `domain` and `categoriser` crates don't depend on the DB or Tauri, so all categorisation logic can be tested with plain `cargo test`.

## 4. Data model (MVP)

```
institution(id, name, bic)
account(id, institution_id, name, iban_masked, type[current|savings|card], currency, archived)
import_batch(id, account_id, source[file|api], file_name, file_hash, imported_at, instance_id, start_date)
txn(                        -- table is named txn: TRANSACTION is an SQL keyword
  id, account_id, import_batch_id,
  booking_date, value_date, amount_minor, currency,
  description_raw,          -- exactly as the bank gave it
  operation_type NULL,      -- the bank's own code: TPA, SDD, LEV, CRÉDITOS…
  description_norm,         -- cleaned (see §5.1)
  merchant,                 -- extracted merchant key, nullable
  counterparty_iban,        -- when available
  fingerprint UNIQUE,       -- dedup key (§6)
  category_id NULL,
  category_source[none|rule|merchant|transfer|ml|manual],
  rule_id NULL,             -- which rule matched (explainability)
  transfer_group_id NULL,   -- links the two legs of an own-account transfer
  note, version, created_at, updated_at
)
category(id, parent_id, name, kind[expense|income|transfer|ignore], irs_category NULL, sort, archived)
rule(id, priority, name, enabled, builtin,
     match_field[description|merchant|type], match_op[contains|word|equals|starts_with|regex],
     pattern, amount_min, amount_max, direction[debit|credit|any], account_id NULL,
     category_id, created_from_txn_id NULL, version, updated_at)
merchant_memory(merchant PK, category_id, hits, updated_at)
budget(id, category_id, amount_minor, valid_from, version, ...)   -- UNIQUE(category_id, valid_from)
bank_connection(id, bank_name, bank_country, auth_state, session_id, valid_until, ...)   -- one consent
bank_account(id, connection_id, identification_hash, uid, name, iban_masked, is_card, currency,
             account_id NULL UNIQUE, last_synced_at, next_sync_at, last_error, start_date)
```

## 5. Categorisation design

### 5.1 Normalising descriptions

Portuguese bank descriptions are noisy, for example `COMPRA 1234 CONTINENTE LISBOA 18/12 CONTACTLESS` or `TRF MB WAY P/ 9xxxxxxxx`. Normalisation:

*As built (M2):*

1. `description_norm` = uppercase, accents stripped, whitespace collapsed. Rules match against this, so they are case- and accent-insensitive.
2. A **merchant** is extracted only from description shapes we recognise (regexes in `categoriser/src/normalise.rs`, built from real Novo Banco and Banco Best exports). Examples: card purchases `COMPRA [MB|MBWAY] CARTAO **** 111* <merchant>   <postal code> <city>`, direct debits `COBRANCA SDD <merchant> ADC <ref>`, MB WAY and SEPA transfers `… P/|PARA|DE <counterparty>`, Visa Direct top-ups. The merchant is cut at the first run of 3+ spaces (terminals pad the name to a fixed width), and postal codes, `CONTACTLESS` and legal suffixes (SA, LDA…) are removed. Unknown shapes get no merchant rather than a guess. The bank's API writes card purchases differently from its exports: `COMPRA MB CARTAO      529  <merchant><location>`, with three card digits and the merchant in a column 20 wide that the location can follow without a space, so there the merchant is those 20 characters. Some banks (Revolut) describe a card payment with the merchant's name and nothing else; when the operation code says it is a card payment or refund and the text is none of the known shapes, the text is the merchant, without a leading "Refund from" or a trailing number (a room, an order).
3. Not done: an alias table (`PINGODOCE` → `PINGO DOCE`). Rules with the `word` op cover most of that need.

### 5.2 Pipeline (first match wins)

1. **Manual:** if `category_source = manual`, never touch it again.
2. **Transfer detection:** a debit and a credit in two different accounts of mine, with the same amount and currency, within ±3 days, where at least one description looks like a transfer (TRF, SEPA, MB WAY…), are paired closest date first. Both get the top-level `Transferências` category (kind=`transfer`), `category_source = transfer`, and a deterministic `transfer_group_id`. They're excluded from spending. A card topping up an account elsewhere counts as looking like a transfer from both sides (`TRANSACAO VISA ORDEM CLIENTE`, `Top-Up`); a top-up with no visible other leg is still a transfer, by a built-in rule on its operation code. *Not done:* matching by counterparty IBAN (no export has it yet).
3. **Rules:** ordered by `priority` (lower first; mine default to 100, built-ins use 900/1000 so mine always win). They match on description, merchant or the bank's operation code, with `contains`, `word` (whole words, so `MEO` doesn't match `ROMEO`), `equals`, `starts_with` or `regex`, and can be limited by direction, an amount range and an account. Built-in expense rules only match debits and income rules only credits, so a salary from a company whose name contains "EDP" is not electricity.
4. **Merchant memory:** the last category I chose for this merchant key.
5. **Suggestions:** for what is still uncategorised, the category of the categorised transaction whose description it most resembles. These are only **suggestions** that I confirm in the review queue, never applied silently.

   *As built:* `categoriser/src/suggest.rs`, pure and local. A description is reduced to its telling words (no numbers, so no card masks, postal codes or references; nothing under 3 letters; none of the bank's boilerplate such as `COMPRA`, `CARTAO`, `SEPA`). Words are weighted by rarity across the examples (TF-IDF), and two descriptions score twice their shared weight over their total weight (Dice), so two branches of one chain match although each names its own town. The examples are all transactions with a category that isn't archived, except transfer pairs. A suggestion needs a score of at least 0.5, the same direction (spending never suggests an income category), and no second category within 85% of the best, where it would be a toss-up. It is worked out when a page of transactions is listed, only if something on it has no category, and comes with the merchant it resembles, as the explanation. Accepting one is an ordinary manual choice: it is remembered for the merchant like any other. Not done: an LLM, learning from rejections, using the amount or the weekday.
6. Otherwise **uncategorised**, and the transaction goes to the review queue.

### 5.3 Learning from corrections

When I categorise a transaction by hand:
- it gets `category_source = manual`
- `merchant_memory[merchant]` is updated
- the UI offers **"Create rule from this"**, pre-filled with the merchant/pattern, and shows a preview of how many other transactions it would match
- the change can be applied to the other *uncategorised* transactions that match

Creating or editing a rule offers to **re-run** categorisation. That re-run only changes transactions whose source is `rule`, `merchant`, `transfer` or `none`. Manual choices are never overwritten.

*As built (M2):* re-categorisation always recomputes everything that isn't manual, and is deterministic: a second run changes nothing. It runs after every import, rule change and manual change. The UPDATE also has `category_source <> 'manual'` in its WHERE, so a manual edit made on another instance at the same moment is not overwritten. CLI: `pf tx set-category <id> <category> [--rule]` (remembers the merchant, and optionally creates a `merchant equals` rule), and `pf rule add … [--dry-run]`, which shows what the rule would match before saving it.

### 5.4 Category tree

There's a default seed that I can edit. It includes PT-specific examples, and an optional `irs_category` mapping to the e-Fatura deduction groups (Despesas gerais familiares, Saúde, Educação, Habitação, …) for later.

*As built (M2):* the tree and about 250 starter rules (Portuguese supermarkets, utilities, telecoms, fuel, pharmacies, clothing chains, subscriptions, ATM, bank fees, salary/refund/interest credits…) are in `domain/src/defaults.rs`. They use deterministic UUID v5 ids. On every startup, missing defaults are inserted and existing rows are never changed. So a new database gets everything, an existing one picks up new built-ins, and concurrent instances can't create duplicates. Deleting a built-in rule disables it instead, so the sync doesn't bring it back. On the real Novo Banco and Banco Best exports, the defaults categorise about a third of the transactions with no wrong matches. Most of the rest is personal (salary, transfers to my own accounts, MB WAY to people, local shops) and is covered by my own rules and merchant memory.

- **Casa:** Renda/Prestação, Condomínio, Eletricidade/Gás (EDP, Galp…), Água, Internet/TV/Telemóvel (MEO, NOS, Vodafone, DIGI)
- **Alimentação:** Supermercado, Restauração, Take-away
- **Transportes:** Combustível, Portagens (Via Verde), Transportes públicos, Manutenção, Seguro automóvel
- **Saúde:** Farmácia, Consultas, Seguro de saúde
- **Educação**, **Lazer**, **Subscrições**, **Compras**, **Viagens**, **Impostos & Taxas**, **Comissões bancárias**
- **Rendimentos:** Salário, Reembolsos, Juros
- **Transferências** (kind=transfer), **Levantamentos** (ATM)

### 5.5 Reports (MVP)

- Spending by category per month (bar chart and table), with drill-down into transactions
- Month vs. average of the previous 3/6/12 months
- Count and total of uncategorised transactions (the "review queue" badge)

## 6. Import and deduplication

- Each importer has the signature `fn parse(bytes, account) -> Result<Vec<RawTransaction>>`.
- `file_hash` on `import_batch` warns when the exact same file is imported twice. An import that starts on an earlier day than the previous ones isn't the same: it goes ahead.
- **Start date:** every import asks from which day on (empty = everything); rows booked earlier are left out and counted. It works on whole days, which the fingerprints rely on.
- `fingerprint = sha256(account_id, booking_date, amount_minor, description_key, occurrence_index)`. `description_key` is the raw description with whitespace collapsed and uppercased. It is deliberately **not** the categorisation `description_norm`: that normalisation will keep changing, and if the fingerprint depended on it, dedup would break. `occurrence_index` tells apart genuinely identical transactions on the same day, such as two coffees with the same price.
- Insert with `ON CONFLICT (fingerprint) DO NOTHING`. This makes import **idempotent**: re-importing an overlapping date range is safe, and later the same rule applies to API sync.
- The raw row is kept, so it can be re-parsed or re-normalised later.

Next step: get one sample export (CSV/XLSX) from each bank, anonymised, and write a parser with tests for each.

## 7. Multiple instances on one database

| Concern | Approach |
|---|---|
| Choosing the DB | On first run: "Local (SQLite)" or "Connect to PostgreSQL" with a connection string. Stored in the app config dir; the password goes in the OS credential store (`keyring` crate). |
| Schema versions | Migrations run at startup, inside a Postgres advisory lock. An app older than the DB schema refuses to write and asks to be updated. |
| Concurrent edits | A `version` column on mutable rows gives optimistic locking. On conflict: reload and show "changed elsewhere". |
| Concurrent imports | The fingerprint unique constraint makes them safe. No locking needed. |
| Bulk recategorise | Takes a Postgres advisory lock, so only one instance runs it at a time. |
| Seeing others' changes | Postgres `LISTEN/NOTIFY` → Tauri event → UI refresh. SQLite mode: refresh on window focus. |
| SQLite on a network share | **Not supported.** File locking over SMB isn't reliable. Shared use means Postgres. |
| Audit | `import_batch.instance_id` and `updated_at` show which instance did what. |

## 8. Security

- Financial data stays on my machine or my own Postgres. Nothing goes to the cloud unless I enable an LLM later.
- Postgres connections use TLS when not on localhost.
- Bank sync: the Enable Banking private key stays in the user's own file; only its path is in the config. The DB holds session and account ids, which are useless without that key, so they aren't encrypted (this replaces the earlier passphrase idea). Each installation needs the key file to sync. Only the last 4 characters of my own IBANs are stored. Errors shown or stored never contain tokens or transaction data.
- Logs (`service/src/logging.rs`): only our own crates write to the log file, messages never include descriptions or amounts, import errors that would quote the file are reduced to the row number, panics log only their place, and every line is filtered for IBANs, card numbers and runs of 8+ digits.

## 9. Open questions

1. Is this single-user or a household? (Affects whether we need `user_id` / ownership on accounts.)
2. Which export formats does each bank actually offer (CSV, XLSX, PDF only)?
3. Should credit cards be separate accounts, with the card payment from the current account treated as a transfer?

## 10. Roadmap

1. **M0 — Skeleton:** ✅ workspace, storage with migrations (SQLite + Postgres), a configurable CSV importer, CLI `account` / `import` / `tx list`. The Postgres path is compiled but not yet tested against a live server. Deferred to M4: the advisory lock around migrations, and keeping the Postgres password in the OS keyring (it's in the config file or `PF_DATABASE_URL` for now).
2. **M1 — Import:** parsers for the 3 banks, dedup, import batches. *Progress:* both Novo Banco and Banco Best export an Excel 2003 XML Spreadsheet named `.xls`. A table reader handles that format and CSV; the header row is detected automatically, because Best's preamble grows with the number of account holders. Bundled presets `novobanco` and `bancobest` are verified against real exports: the balance chain is consistent on every row. The bank's operation code (`Tipo`: TPA, SDD, LEV, CRÉDITOS…) is now stored as `txn.operation_type` (migration 2), to be used as a categorisation signal. Still to do: Banco CTT (export format unknown), and possibly using Best's per-row reference (`date|ref|PTG`) for dedup.
3. **M2 — Categorisation:** ✅ normalisation + merchant extraction, rules (built-in + mine), merchant memory, transfer pairing, seeded categories, spending report. CLI: `category`, `rule`, `categorise`, `tx list --uncategorised`, `tx set-category`, `report`. Code: the `categoriser` crate (pure) plus `service/src/categorise.rs`. Next candidates: a counterparty-IBAN signal, an interactive review queue, and suggestions (§5.2 step 5).
4. **M3 — Desktop UI:** import screen, review queue, rules editor, spending-by-category report. *Progress:* Tauri 2 + Leptos 0.8 (client-side rendered, compiled to WASM with trunk). `crates/api` holds the command request/response types and builds for both native and wasm32, so the backend and UI share them; `app/src-tauri/src/api.rs` implements the commands over `pf-service` (tested without Tauri); the UI calls them through `window.__TAURI__.core.invoke`. Pages, grouped in the sidebar as everyday / insights / setup: Overview (the landing page), Review (uncategorised queue), Transactions (search/account/category/date filters, sorting, edit in place), Spending (tiles, stacked monthly bars per top-level category, the table), Budgets, Import (file picker or a dropped file, preview, import, "import anyway", past imports), Bank sync, Accounts (add, rename, delete), Categories (tree grouped by kind; create, rename, move, change kind, archive/restore, delete with "move transactions to…"), Rules (form with preview, add/change/delete, built-ins switched off and on), Settings (language, database info, log folder, clearing imported data). How they behave is in §13. Light and dark follow the OS. **Languages:** English and Portuguese (`app/ui/src/i18n/`). Every UI text is a field of one `Strings` struct and each language is one value of it, so a language missing a text doesn't compile; a test checks that all languages use the same `{placeholders}`. Each language also sets number/money format (`€1,234.56` vs `1.234,56 €`), date format and month names. The initial language comes from the system, the choice is saved in local storage, and switching rebuilds the current page. Backend error messages are English (the CLI shows them too); the UI puts the ones it can meet into Portuguese by pattern (`i18n/errors.rs`), and shows any other as it came. Not translated: data (category names are Portuguese, bank descriptions) and the CLI. A `?mock` backend (`app/ui/mock-tauri.js`) lets the UI run in a plain browser for development. Not done: an installer (bundling is off), category editing in the CLI (only `category add` there).

   *Category editing rules:* a sub-category always has its parent's kind (changing a top-level kind cascades; a moved category adopts its new parent's); no cycles; sibling names unique (case/accent-insensitive). Archiving cascades to sub-categories and means "no longer assigned automatically": rules and merchant memories pointing to an archived category are skipped by re-categorisation, while manual choices and history stay. Restoring also restores the ancestors. Built-in categories can be renamed, moved and archived but not deleted (the startup sync would re-create them, since it inserts missing default ids). Deleting a category of mine moves its transactions, rules and merchant memories to a chosen category (merge), or leaves the transactions uncategorised and drops the rules. Edits carry the row `version`, so a change made meanwhile on another instance is reported as a conflict instead of being overwritten.
5. **M4 — Shared DB polish:** LISTEN/NOTIFY refresh, conflict handling, connection settings UI.
6. **Budgets:** ✅ a monthly limit per expense category (see §11). CLI `pf budget list/set/remove`; a Budgets page in the app.
7. **Bank sync:** ✅ Enable Banking (see §12). CLI `pf bank …`; a Bank sync page in the app. Reads novobanco (about 90 days of history); other banks not tried yet.
8. Later: suggestions (ML/LLM), net worth, e-Fatura view.

## 11. Budgets

- **Model:** a `budget` row sets a category's monthly amount from `valid_from` (first of a month) until the category's next row. Changing a budget adds/updates the row for the chosen month, so earlier months keep the amount they had; amount 0 means "no budget from this month". Only expense categories (enforced in storage). Deleting a category deletes its budgets (FK cascade).
- **Spent:** money out minus refunds in the category *and its sub-categories*, for categories of kind expense. Transfers, income and ignored categories never count. Uncategorised spending is shown apart.
- **Nesting:** a parent and a child can both have budgets; the parent's spending includes the child's, and totals count only the top-most budget of each branch.
- **Status:** over (spent > budget); warning when at ≥ 90%, or — in the current month — spending more than 10% above an even pace (`budget × share of the month gone`); otherwise ok. The UI shows the pace marker and always pairs the status colour (reserved status palette) with an icon and a label.
- **Usual:** the average of the previous 3 months, shown per budget and for top-level categories without a budget, where it also pre-fills a suggested amount (rounded up to 10 €).
- **Not done:** rollover of unspent amounts, yearly/irregular budgets, budget history chart, budgets for income.

## 12. Bank sync

- **Connecting:** the app asks Enable Banking for a consent (up to 180 days, less if the bank's maximum is lower) and opens the bank's page. The bank sends the browser to the redirect address with a code; I paste that address into the app. Nothing listens there, so any registered address works and no local web server or certificate is needed. A random `state` stored on the connection ties the answer to the attempt.
- **Renewing:** a new consent gives new session and account ids. Bank accounts are recognised by `identification_hash`, which is stable, so links survive.
- **Schedule:** the UI asks the backend at startup and every 15 minutes; the backend syncs only accounts that are due: 6 hours after the last attempt, or 1 hour after a failure (6 if the bank's daily limit was hit). Taking an account is one conditional UPDATE of `next_sync_at`, so instances sharing a database don't sync the same account twice. "Sync now" ignores the schedule.
- **Range:** the first sync takes all the history the bank gives; later ones start 10 days before the last success, for transactions booked late. Linking an account asks for a start date (empty = everything) before anything is fetched; no sync goes back past it. Changing it to an earlier day fetches again from there; to a later one deletes nothing. Only booked transactions are stored; pending ones still change.
- **Bank failures:** novobanco sometimes answers "Service unavailable" and works seconds later, so a failed page is retried up to 3 times (after 2, 8 and 20 s) before the account counts as failed.
- **Dedup:** fingerprints (§6) work within a source. Between files and the API the texts differ, so new rows are also matched by date and amount, by count, against stored rows that came from the other source. This applies to file imports too. *Limit:* if the bank reports a different booking date in its export and in its API, the transaction appears twice.
- **Not done:** balances; syncing while the app is closed (use `pf bank sync --due` in a scheduled task); banks outside Portugal in the UI (the CLI has `--country`).

## 13. Desktop UI behaviour

Decisions that aren't obvious from the screens.

- **Saving a category:** choosing one saves at once; there is no Save button and nothing waits unsaved, so a reload (after any change, or a background sync) loses nothing. The notice offers Undo. Undoing a choice that replaced an automatic one hands the transaction back to the rules rather than pinning the old category by hand. A rule made along the way is not undone (delete it in Rules). After a save the next row's field takes the focus.
- **Several at once:** rows have tick boxes (Shift takes the rows in between; the heading ticks all on the page). While any are ticked, a bar offers one category for all of them, saved in one step with one Undo that puts each back where it was. The backend checks every transaction and category first and changes nothing if one is wrong, then re-categorises once. The selection belongs to the page and drops rows that leave the list.
- **Suggestions:** an uncategorised row may show a suggested category (§5.2); one click takes it. Review can accept all on the page at once, with Undo.
- **Category picker:** one component everywhere a category is chosen. It is a text field: typing narrows the list (every word somewhere in the path, case and accents ignored, names that start with it first); nothing is chosen until Enter or a click, so arrow keys never save. A caller can restrict it to some categories (budgets: expense categories without one; the category editor: not the category itself or its sub-categories); a sub-category whose parent isn't offered shows its full path.
- **Lists are rebuilt after every change** (one `data_version` counter the queries track). What must outlive that lives above the list: the sort order belongs to the page, the transaction to focus next and the pending Undo to the app.
- **Sorting and paging:** the backend sorts, over everything that matches and before the limit, so "biggest expense" is the biggest, not the biggest of the first page. Like text search, it is done after the query, in memory. The page asks for 200 rows and "show more" asks again with 200 more.
- **Links into Transactions:** figures on Overview, Spending and Budgets open Transactions with a preset (category or "uncategorised", and a date range), which the page takes once and shows in its ordinary filters. "Total spending" and "income" rows aren't linked: the filters can't express them.
- **Overview:** built from the commands the other pages use (spending report for six months, budget report for the month, two transaction lists); it has no command of its own. "Usual" there is the average of the five months before this one; "left over" is income minus spending as categorised.
- **Accounts:** the name, institution and type can change; the currency can't, since its transactions are in it. An account nothing refers to is deleted after a second click. One with transactions is deleted together with them, its import history and the rules that apply only to it, all or nothing, after its name is typed; a bank account that fed it stays connected and unlinked, and everything is re-categorised (a transfer may have lost its other half).
- **Rules:** changing a rule keeps its id. Built-in rules can't be changed, only switched off and on; they have their own section on the Rules page, closed until wanted. A transaction's "by rule" is a link to the rule that chose its category, which opens the Rules page at that rule. In the other direction, each rule shows how many transactions get their category from it right now (the stored `rule_id`, so a rule that matches but always loses to an earlier one counts zero); the number opens those transactions, and a rule of the user's that decides none is flagged. The built-in section lists only the rules in use unless asked for all. "Make a rule" is offered on a row unless one of the user's own rules already decides it: there the thing to do is change that rule, while over a built-in rule (or none) a rule of the user's is how the choice sticks.
- **Import history:** the latest 50 imports. Bank syncs that found nothing new are left out, since there is one every few hours.
- **Dates and months:** typed and shown in the app's format (`dd/mm/yyyy`), not the system's; the browser's calendar is behind a button. Months are chosen from the app's own month names.
- **Loading:** grey placeholder lines that appear only after a quarter of a second, so quick loads don't flash.
- **Sync status:** one line in the sidebar, by priority: syncing; one bank whose access ended, by name; a count when more is wrong; else the latest sync of a linked account. It links to Bank sync.
- **Keyboard and screen readers:** every action has a keyboard path, including the category tree and the chart (one stop per month; arrows walk its segments, Enter opens one). Status is never colour alone.
- **Not done:** saved filters; selecting across pages of results (ticks apply to the rows shown). Dropping a file and "open the page again" rely on Tauri and have only been exercised against the mock backend.
