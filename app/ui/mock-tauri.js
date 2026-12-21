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
  }));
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

  const handlers = {
    app_info: () => ({ version: "0.1.0", database: "mock", backend: "Mock", instance_id: uuid(9), error: null }),
    list_accounts: () => accounts,
    create_account: ({ account }) => {
      const a = { id: uuid(10 + accounts.length), ...account };
      accounts.push(a);
      return a;
    },
    list_formats: () => [
      { id: "novobanco", description: "Novo Banco - Saldos e Movimentos (Excel)" },
      { id: "bancobest", description: "Banco Best - Movimentos de conta (Excel)" },
    ],
    pick_import_file: () => "C:\\Users\\exemplo\\Downloads\\novobanco.xls",
    import_file: ({ request }) => request.dry_run
      ? { kind: "dry_run", warnings: [], rows: txs.map((t) => ({ booking_date: t.booking_date, value_date: null,
          operation_type: "TPA", amount_minor: t.amount_minor, balance_after_minor: 100000, description: t.description })) }
      : { kind: "imported", inserted: 8, duplicates: 0, warnings: [], summary },
    list_transactions: ({ query }) => txs
      .filter((t) => !query.uncategorised || !t.category_id)
      .filter((t) => !query.search || t.description.toLowerCase().includes(query.search.toLowerCase()))
      .filter((t) => !query.account_id || t.account_id === query.account_id),
    list_categories: () => cats,
    set_category: ({ request }) => {
      const t = txs.find((x) => x.id === request.txn_id);
      const c = cats.find((x) => x.id === request.category_id);
      Object.assign(t, { category_id: c ? c.id : null, category: c ? c.path : null, source: c ? "manual" : "none" });
      return { merchant: t.merchant, rule: request.create_rule ? `merchant equals '${t.merchant}'` : null, summary };
    },
    categorise_all: () => summary,
    list_rules: () => rules,
    preview_rule: ({ draft }) => {
      const hits = txs.filter((t) => t.description.toLowerCase().includes(draft.pattern.toLowerCase()));
      return { count: hits.length, manual: 0, examples: hits.map((t) => ({
        booking_date: t.booking_date, amount_minor: t.amount_minor, description: t.description })) };
    },
    add_rule: () => summary,
    delete_rule: () => summary,
    spending_report: () => ({ months, rows: reportRows, uncategorised, uncategorised_count: 23,
      total_spending: total, income: [301200, 298700, 310400, 299900, 305500, 448917] }),
  };

  window.__TAURI__ = {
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
