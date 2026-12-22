// Development aid for working on the UI in a plain browser (`trunk serve`,
// then open http://localhost:1420/?mock). Inside the desktop app Tauri
// provides window.__TAURI__ and this file does nothing. All data is made up.
(function () {
  if (window.__TAURI__ || !new URLSearchParams(location.search).has("mock")) return;

  const uuid = (n) => "00000000-0000-7000-8000-" + String(n).padStart(12, "0");
  const cats = [
    ["Casa", 0, "expense"], ["Casa > Eletricidade e gás", 1], ["Casa > Água", 1], ["Casa > Telecomunicações", 1],
    ["Alimentação", 0, "expense"], ["Alimentação > Supermercado", 1], ["Alimentação > Restauração", 1],
    ["Transportes", 0, "expense"], ["Transportes > Combustível", 1],
    ["Saúde", 0, "expense"], ["Saúde > Farmácia", 1],
    ["Lazer", 0, "expense"], ["Compras", 0, "expense"], ["Compras > Vestuário e calçado", 1],
    ["Subscrições", 0, "expense"], ["Levantamentos", 0, "expense"],
    ["Rendimentos", 0, "income"], ["Rendimentos > Salário", 1], ["Transferências", 0, "transfer"],
  ].map(([path, depth, kind], i) => ({
    id: uuid(100 + i), parent_id: null, name: path.split(" > ").pop(), path, depth, kind: kind || "expense",
    archived: false, builtin: true, version: 1, transactions: (i * 7) % 5,
  }));
  // Parent ids from the paths, then keep paths/depths/kinds right after edits.
  for (const c of cats) {
    const parentPath = c.path.split(" > ").slice(0, -1).join(" > ");
    c.parent_id = parentPath ? cats.find((p) => p.path === parentPath).id : null;
  }
  let nextId = 200;
  const relayout = () => {
    const byId = Object.fromEntries(cats.map((c) => [c.id, c]));
    const ordered = [];
    const visit = (parent, depth, prefix, kind) => cats.filter((c) => c.parent_id === parent).forEach((c) => {
      c.depth = depth;
      c.path = prefix ? `${prefix} > ${c.name}` : c.name;
      if (kind) c.kind = kind;
      ordered.push(c);
      visit(c.id, depth + 1, c.path, c.kind);
    });
    visit(null, 0, "", null);
    cats.splice(0, cats.length, ...ordered);
    return byId;
  };
  const cat = (path) => cats.find((c) => c.path === path);
  const accounts = [
    { id: uuid(1), name: "Novo Banco - Ordem", institution: "Novo Banco", account_type: "current", currency: "EUR" },
    { id: uuid(2), name: "Banco Best - Ordem", institution: "Banco Best", account_type: "current", currency: "EUR" },
  ];
  let txs = [
    ["2026-12-20", -6245, "COMPRA MB CARTAO **** 111* PINGO DOCE        1000-001 LISB", "PINGO DOCE", "Alimentação > Supermercado", "rule"],
    ["2026-12-19", -2250, "COMPRA MB CARTAO **** 111* LOJA & FILHOS     1000-001 LISB", "LOJA & FILHOS", null, "none"],
    ["2026-12-18", -3570, "COBRANCA SDD EDP COMERCIAL-COMER ADC 00000000000001", "EDP COMERCIAL-COMER", "Casa > Eletricidade e gás", "rule"],
    ["2026-12-17", -1599, "COMPRA MB CARTAO **** 222* QUINTA DO ZE      3000-001 COIM", "QUINTA DO ZE", null, "none"],
    ["2026-12-15", 148917, "TRF CRED SEPA+ DE EMPRESA EXEMPLO SA", "EMPRESA EXEMPLO", "Rendimentos > Salário", "manual"],
    ["2026-12-12", -500, "TRF IMEDIATA C/CARTAO (MBWAY)-APP TERCEIROS P/ JOANA EXEMPLO", "JOANA EXEMPLO", null, "none"],
    ["2026-12-10", -10000, "LEVANTAMENTO MB CARTAO **** 111*", null, "Levantamentos", "rule"],
    ["2026-12-08", -25000, "TRF IMEDIATA SEPA+ PARA TITULAR EXEMPLO", "TITULAR EXEMPLO", "Transferências", "transfer"],
  ].map(([date, amount, desc, merchant, path, source], i) => ({
    id: uuid(1000 + i), account_id: accounts[i % 2].id, account_name: accounts[i % 2].name,
    booking_date: date, amount_minor: amount, currency: "EUR", description: desc, operation_type: null,
    merchant, category_id: path ? cat(path).id : null, category: path, source,
  }));
  const mockBudgets = [
    { path: "Casa", amount: 35000, spent: 31934, avg: 22800 },
    { path: "Alimentação", amount: 50000, spent: 51210, avg: 41040 },
    { path: "Alimentação > Supermercado", amount: 30000, spent: 25000, avg: 24100 },
    { path: "Transportes", amount: 15000, spent: 6000, avg: 12300 },
    { path: "Subscrições", amount: 3000, spent: 2797, avg: 2797 },
  ].map((b) => ({ category_id: cat(b.path).id, amount: b.amount, spent: b.spent, avg: b.avg }));
  const summary = { total: 8, manual: 1, transfers: 1, by_rule: 3, by_merchant: 0, uncategorised: 3, changed: 1 };
  const rules = [
    { id: uuid(5000), short_id: "00005000", priority: 100, field: "merchant", op: "equals", pattern: "QUINTA DO ZE",
      direction: "debit", amount_min: null, amount_max: null, account_id: null,
      category_id: cat("Alimentação > Restauração").id, category: "Alimentação > Restauração", builtin: false, enabled: true },
    { id: uuid(5001), short_id: "00005001", priority: 1000, field: "description", op: "word", pattern: "PINGO DOCE",
      direction: "debit", amount_min: null, amount_max: null, account_id: null,
      category_id: cat("Alimentação > Supermercado").id, category: "Alimentação > Supermercado", builtin: true, enabled: true },
  ];
  const months = ["2026-07", "2026-08", "2026-09", "2026-10", "2026-11", "2026-12"];
  const row = (category, vals) => ({ category, per_month: vals, total: vals.reduce((a, b) => a + b, 0) });
  const reportRows = [
    row("Alimentação", [41230, 38810, 45120, 39990, 43300, 51210]),
    row("Casa", [21900, 23450, 20110, 24780, 22900, 31934]),
    row("Compras", [8900, 22300, 6100, 15400, 9800, 46123]),
    row("Transportes", [12000, 9500, 13200, 11800, 12500, 10900]),
    row("Saúde", [3400, 11005, 2500, 4300, 7800, 11005]),
    row("Lazer", [5600, 15234, 4100, 3900, 6200, 15234]),
    row("Levantamentos", [10000, 20000, 0, 10000, 10000, 10000]),
    row("Subscrições", [2797, 2797, 2797, 2797, 2797, 2797]),
  ].sort((a, b) => b.total - a.total);
  const uncategorised = [9500, 6200, 12000, 8000, 15000, 18207];
  const total = months.map((_, m) => reportRows.reduce((a, r) => a + r.per_month[m], 0) + uncategorised[m]);

  // Bank sync: one connection whose access ended, to see that state too.
  const bank = {
    configured: true,
    settings: { application_id: uuid(7000), private_key_file: "C:\\Users\\exemplo\\enablebanking.pem",
      redirect_url: "https://localhost/personal-finance" },
    connections: [
      { id: uuid(7001), bank: "Novo Banco", active: true, valid_until: "2027-06-15", accounts: [
        { id: uuid(7002), name: "Conta Ordem", iban_masked: "…1234", is_card: false, currency: "EUR", account_id: accounts[0].id, shared: true,
          last_synced_at: "2026-12-21T08:15:00", last_error: null },
        { id: uuid(7003), name: "Conta Poupança", iban_masked: "…5678", is_card: false, currency: "EUR", account_id: null, shared: true,
          last_synced_at: null, last_error: null },
        { id: uuid(7006), name: "TITULAR EXEMPLO", iban_masked: "…7060", is_card: true, currency: "EUR", account_id: null, shared: true,
          last_synced_at: null, last_error: null },
        { id: uuid(7007), name: "TITULAR EXEMPLO", iban_masked: null, is_card: true, currency: "EUR", account_id: null, shared: true,
          last_synced_at: null, last_error: null } ] },
      { id: uuid(7004), bank: "Banco Best", active: false, valid_until: "2026-12-19", accounts: [
        { id: uuid(7005), name: "Conta Ordem", iban_masked: "…9012", is_card: false, currency: "EUR", account_id: accounts[1].id, shared: true,
          last_synced_at: "2026-12-19T07:40:00", last_error: "Session is expired (EXPIRED_SESSION)" } ] },
    ],
  };
  let renewing = null;

  const handlers = {
    imported_data: () => ({ transactions: txs.length, manual: txs.filter((t) => t.source === "manual").length,
      imports: txs.length ? 2 : 0, linked_accounts: bank.connections.flatMap((c) => c.accounts).filter((a) => a.account_id).length }),
    clear_imported_data: () => { const n = txs.length; txs = []; return n; },
    open_log_folder: () => null,
    ui_crashed: () => null,
    bank_status: () => bank,
    save_bank_settings: ({ settings }) => { bank.settings = settings; bank.configured = true; return null; },
    pick_key_file: () => "C:\\Users\\exemplo\\enablebanking.pem",
    list_banks: () => ["Banco Best", "Banco CTT", "Novo Banco"],
    connect_bank: ({ request }) => { renewing = request; return "https://bank.example/consent?mock"; },
    finish_bank_connection: ({ address }) => {
      if (!address.includes("code=")) throw "that isn't the address the bank sent you to: copy the whole address, including everything after the '?'";
      const old = bank.connections.find((c) => c.id === renewing.id);
      if (old) { old.active = true; old.valid_until = "2027-06-19"; old.accounts.forEach((a) => { a.last_error = null; }); }
      else bank.connections.push({ id: uuid(nextId++), bank: renewing.bank, active: true, valid_until: "2027-06-19", accounts: [
        { id: uuid(nextId++), name: "Conta Ordem", iban_masked: "…3456", is_card: false, currency: "EUR", account_id: null, shared: true,
          last_synced_at: null, last_error: null } ] });
      return null;
    },
    link_bank_account: ({ request }) => {
      const all = bank.connections.flatMap((c) => c.accounts);
      if (request.account_id && all.some((a) => a.id !== request.bank_account_id && a.account_id === request.account_id)) throw "that account is already linked to another bank account";
      Object.assign(all.find((a) => a.id === request.bank_account_id),
        { account_id: request.account_id, start_date: request.account_id && request.start_date });
      return null;
    },
    disconnect_bank: ({ id }) => { bank.connections = bank.connections.filter((c) => c.id !== id); return true; },
    sync_banks: ({ force }) => ({ accounts: force ? 1 : 0, failed: 0, inserted: 0, skipped: 0 }),
    open_link: () => null,
    list_imports: () => [
      { imported_at: "2026-12-21T08:15:00", account: "Novo Banco - Ordem", source: "api", file_name: null, rows: 3, inserted: 3 },
      { imported_at: "2026-12-19T21:40:00", account: "Banco Best - Ordem", source: "file", file_name: "Movimentos_Conta_2026-12.xls", rows: 42, inserted: 4 },
      { imported_at: "2026-12-01T19:02:00", account: "Novo Banco - Ordem", source: "file", file_name: "novobanco.xls", rows: 58, inserted: 58 },
    ],
    app_info: () => ({ version: "0.1.0", database: "mock", backend: "Mock", instance_id: uuid(9), error: null }),
    list_accounts: () => accounts.map((a) => ({ ...a, transactions: txs.filter((t) => t.account_id === a.id).length })),
    update_account: ({ request }) => {
      const a = accounts.find((x) => x.id === request.id);
      if (accounts.some((x) => x !== a && x.name.toLowerCase() === request.name.trim().toLowerCase())) throw `an account named '${request.name.trim()}' already exists`;
      Object.assign(a, { name: request.name.trim(), institution: request.institution.trim(), account_type: request.account_type });
      return { ...a, transactions: 0 };
    },
    delete_account: ({ request }) => {
      const a = accounts.find((x) => x.id === request.id);
      const n = txs.filter((t) => t.account_id === a.id).length;
      if (n && !request.with_transactions) throw `'${a.name}' is still in use (${n} transactions); only an unused account can be deleted`;
      txs = txs.filter((t) => t.account_id !== a.id);
      accounts.splice(accounts.indexOf(a), 1);
      return null;
    },
    create_account: ({ account }) => {
      const a = { id: uuid(10 + accounts.length), ...account };
      accounts.push(a);
      return { ...a, transactions: 0 };
    },
    list_formats: () => [
      { id: "novobanco", description: "Novo Banco - Saldos e Movimentos (Excel)" },
      { id: "bancobest", description: "Banco Best - Movimentos de conta (Excel)" },
    ],
    pick_import_file: () => "C:\\Users\\exemplo\\Downloads\\novobanco.xls",
    import_file: ({ request }) => request.dry_run
      ? { kind: "dry_run", warnings: [], before_start: txs.filter((t) => t.booking_date < (request.start_date || "")).length,
        rows: txs.filter((t) => t.booking_date >= (request.start_date || "")).map((t) => ({ booking_date: t.booking_date, value_date: null,
          operation_type: "TPA", amount_minor: t.amount_minor, balance_after_minor: 100000, description: t.description })) }
      : { kind: "imported", inserted: 8, duplicates: 0, before_start: 0, warnings: [], summary },
    // ?mock=empty has no transactions; ?mock=many has 480, to try "show more".
    list_transactions: ({ query }) => ({ empty: [], many: Array.from({ length: 60 }).flatMap((_, k) => txs.map((t, i) => ({ ...t, id: uuid(100000 + k * 100 + i) }))) }[new URLSearchParams(location.search).get("mock")] || txs)
      .filter((t) => !query.uncategorised || !t.category_id)
      .filter((t) => !query.search || [t.description, t.merchant || ""].some((x) => x.toLowerCase().includes(query.search.toLowerCase())))
      .filter((t) => !query.account_id || t.account_id === query.account_id)
      .filter((t) => !query.rule_id || (t.source === "rule" && (query.rule_id === uuid(5000)) === (t.merchant === "EDP COMERCIAL-COMER")))
      .filter((t) => !query.category_id || (t.category || "").startsWith(cats.find((c) => c.id === query.category_id).path))
      .filter((t) => (!query.from || t.booking_date >= query.from) && (!query.to || t.booking_date <= query.to))
      .sort((a, b) => {
        if (!query.sort) return 0;
        const of = { date: (t) => t.booking_date, account: (t) => t.account_name.toLowerCase(), amount: (t) => t.amount_minor,
          description: (t) => (t.merchant || t.description).toLowerCase(), category: (t) => (t.category ? "0" + t.category.toLowerCase() : "1") }[query.sort.key];
        const order = of(a) < of(b) ? -1 : of(a) > of(b) ? 1 : 0;
        return query.sort.descending ? -order : order;
      })
      .slice(0, query.limit || 2000)
      // Which rule chose it: a built-in one, except the electricity bill (one of the user's).
      .map((t) => (t.source === "rule" ? { ...t, rule: t.merchant === "EDP COMERCIAL-COMER" ? { id: uuid(5000), builtin: false } : { id: uuid(5001), builtin: true } } : t))
      // One made-up suggestion, to see how they look.
      .map((t) => (!t.category_id && t.merchant === "QUINTA DO ZE"
        ? { ...t, suggestion: { category_id: cat("Alimentação > Restauração").id, category: "Alimentação > Restauração", like: "TASCA DO ZE" } } : t)),
    list_categories: () => cats,
    create_category: ({ category }) => {
      const parent = cats.find((c) => c.id === category.parent_id);
      const c = { id: uuid(nextId++), parent_id: category.parent_id, name: category.name, path: "", depth: 0,
        kind: parent ? parent.kind : (category.kind || "expense"), archived: false, builtin: false, version: 1, transactions: 0 };
      cats.push(c);
      relayout();
      return c;
    },
    update_category: ({ update }) => {
      const c = cats.find((x) => x.id === update.id);
      if (c.version !== update.version) throw "this category was changed elsewhere in the meantime; reload and try again";
      Object.assign(c, { name: update.name, parent_id: update.parent_id, kind: update.kind, version: c.version + 1 });
      relayout();
      return { category: c, summary: null };
    },
    category_usage: ({ id }) => {
      const c = cats.find((x) => x.id === id);
      return { transactions: c.transactions, manual: Math.min(1, c.transactions), rules: c.builtin ? 2 : 0,
        merchants: 0, children: cats.filter((x) => x.parent_id === id).length };
    },
    set_category_archived: ({ request }) => {
      const ids = new Set([request.id]);
      let grew = true;
      while (grew) { grew = false; for (const c of cats) if (ids.has(c.parent_id) && !ids.has(c.id)) { ids.add(c.id); grew = true; } }
      if (!request.archived) { let p = cats.find((c) => c.id === request.id).parent_id; while (p) { ids.add(p); p = cats.find((c) => c.id === p).parent_id; } }
      cats.forEach((c) => { if (ids.has(c.id)) { c.archived = request.archived; c.version++; } });
      return summary;
    },
    delete_category: ({ request }) => {
      const c = cats.find((x) => x.id === request.id);
      if (c.builtin) throw "built-in categories can't be deleted; archive it instead";
      if (cats.some((x) => x.parent_id === c.id)) throw "move or delete its sub-categories first";
      cats.splice(cats.indexOf(c), 1);
      return summary;
    },
    set_category: ({ request }) => {
      const t = txs.find((x) => x.id === request.txn_id);
      const c = cats.find((x) => x.id === request.category_id);
      Object.assign(t, { category_id: c ? c.id : null, category: c ? c.path : null, source: c ? "manual" : "none" });
      return { merchant: t.merchant, rule: request.create_rule ? `merchant equals '${t.merchant}'` : null, summary: { ...summary, changed: 0 } };
    },
    set_categories: ({ request }) => {
      request.changes.forEach(({ txn_id, category_id }) => {
        const t = txs.find((x) => x.id === txn_id);
        const c = cats.find((x) => x.id === category_id);
        if (t) Object.assign(t, { category_id: c ? c.id : null, category: c ? c.path : null, source: c ? "manual" : "none" });
      });
      return { ...summary, changed: 0 };
    },
    categorise_all: () => summary,
    // How many of the made-up transactions each rule decides (the same split as their `rule` below).
    list_rules: () => rules.map((r) => ({ ...r, transactions: r.id === uuid(5000) || r.builtin
      ? txs.filter((t) => t.source === "rule" && (t.merchant === "EDP COMERCIAL-COMER") === !r.builtin).length : 0 })),
    preview_rule: ({ draft }) => {
      const hits = txs.filter((t) => t.description.toLowerCase().includes(draft.pattern.toLowerCase()));
      return { count: hits.length, manual: 0, examples: hits.map((t) => ({
        booking_date: t.booking_date, amount_minor: t.amount_minor, description: t.description })) };
    },
    add_rule: ({ draft }) => {
      const id = uuid(6000 + rules.length);
      rules.unshift({ ...draft, id, short_id: id.slice(-8), builtin: false, enabled: true,
        category: cats.find((c) => c.id === draft.category_id).path });
      return summary;
    },
    update_rule: ({ request }) => {
      const r = rules.find((x) => x.id === request.id);
      if (r.builtin) throw "built-in rules can't be changed; disable it and add your own";
      Object.assign(r, request.draft, { category: cats.find((c) => c.id === request.draft.category_id).path });
      return summary;
    },
    set_rule_enabled: ({ request }) => { rules.find((x) => x.id === request.id).enabled = request.enabled; return summary; },
    delete_rule: ({ id }) => {
      const r = rules.find((x) => x.id === id);
      if (r.builtin) r.enabled = false; else rules.splice(rules.indexOf(r), 1);
      return summary;
    },
    budget_report: ({ query }) => {
      const elapsed = query.month === "2026-12" ? 21 / 31 : null;
      const status = (b, s, e) => (s > b ? "over" : s * 10 >= b * 9 || (e != null && s > 0 && s * 10 > e * 11) ? "warning" : "ok");
      const lines = mockBudgets.map((b) => {
        const c = cats.find((x) => x.id === b.category_id);
        const expected = elapsed == null ? null : Math.round(b.amount * elapsed);
        const spent = query.month === "2026-12" ? b.spent : Math.round(b.spent * 0.8);
        return { category_id: c.id, path: c.path, depth: c.depth, budget_minor: b.amount, spent_minor: spent,
          expected_minor: expected, average_minor: b.avg, since: "2026-10", status: status(b.amount, spent, expected) };
      });
      const top = lines.filter((l) => l.depth === 0);
      return { month: query.month, elapsed, lines, average_months: 3,
        total_budget_minor: top.reduce((a, l) => a + l.budget_minor, 0),
        total_spent_minor: top.reduce((a, l) => a + l.spent_minor, 0),
        unbudgeted: [
          { category_id: cat("Compras").id, path: "Compras", spent_minor: 46123, average_minor: 15040 },
          { category_id: cat("Lazer").id, path: "Lazer", spent_minor: 15234, average_minor: 7945 },
        ].filter((u) => !mockBudgets.some((b) => b.category_id === u.category_id)),
        uncategorised_spent_minor: 18207 };
    },
    set_budget: ({ request }) => {
      const i = mockBudgets.findIndex((b) => b.category_id === request.category_id);
      if (request.amount_minor === 0) { if (i >= 0) mockBudgets.splice(i, 1); return null; }
      if (i >= 0) mockBudgets[i].amount = request.amount_minor;
      else mockBudgets.push({ category_id: request.category_id, amount: request.amount_minor, spent: 0, avg: 0 });
      const order = cats.map((c) => c.id);
      mockBudgets.sort((a, b) => order.indexOf(a.category_id) - order.indexOf(b.category_id));
      return null;
    },
    spending_report: () => ({ months, rows: reportRows, uncategorised, uncategorised_count: 23,
      total_spending: total, income: [301200, 298700, 310400, 299900, 305500, 448917] }),
  };

  window.__TAURI__ = {
    // `__mockEvents["tauri://drag-drop"]({ payload: { paths: ["C:\\x.xls"] } })` in the console drops a file.
    event: { listen: async (name, handler) => { (window.__mockEvents ||= {})[name] = handler; return () => { delete window.__mockEvents[name]; }; } },
    core: {
      invoke: async (cmd, args) => {
        await new Promise((r) => setTimeout(r, 120));
        if (!handlers[cmd]) throw `mock: unknown command ${cmd}`;
        return JSON.parse(JSON.stringify(handlers[cmd](args || {})));
      },
    },
  };
  console.info("Personal Finance: using the mock backend (made-up data).");
})();
