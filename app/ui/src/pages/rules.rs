use std::sync::Arc;

use leptos::html::Input;
use leptos::prelude::*;
use leptos::task::spawn_local;
use pf_api::{EnableRule, Rule, RuleDraft, RulePreview, RuleUpdate, parse_amount_input};
use uuid::Uuid;

use crate::components::Loading;
use crate::components::{AccountSelect, amount_view};
use crate::i18n::{Strings, fill};
use crate::picker::CategoryPicker;
use crate::{AppCtx, TxPreset, tauri};

const FIELDS: [&str; 3] = ["description", "merchant", "type"];
const OPS: [&str; 5] = ["contains", "word", "equals", "starts_with", "regex"];
const DIRECTIONS: [&str; 3] = ["any", "debit", "credit"];

fn options(
    codes: &'static [&'static str],
    label: fn(&Strings, &str) -> &'static str,
    t: &'static Strings,
    current: RwSignal<String>,
) -> impl IntoView {
    codes
        .iter()
        .map(
            move |code| view! { <option value=*code selected=move || current.get() == *code>{label(t, code)}</option> },
        )
        .collect_view()
}

#[component]
pub fn RulesPage() -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let rules = LocalResource::new(move || {
        ctx.data_version.track();
        tauri::list_rules()
    });
    // A transaction's "by rule" link names the rule to show: it is
    // highlighted and scrolled to, with the built-in list opened if it is there.
    let focused = RwSignal::new(ctx.rule_focus.get_untracked());
    ctx.rule_focus.set(None);
    let open_builtin = RwSignal::new(false);
    // Most built-in rules match nothing in any one person's data.
    let only_used = RwSignal::new(true);
    Effect::new(move || {
        let (Some(id), Some(Ok(list))) = (focused.get(), rules.get()) else { return };
        if list.iter().any(|r| r.id == id && r.builtin) {
            open_builtin.set(true);
        }
        request_animation_frame(move || {
            if let Some(row) = document().get_element_by_id(&format!("rule-{id}")) {
                row.scroll_into_view();
            }
        });
    });

    // New-rule form.
    let pattern = RwSignal::new(String::new());
    let field = RwSignal::new("description".to_string());
    let op = RwSignal::new("contains".to_string());
    let direction = RwSignal::new("debit".to_string());
    let min = RwSignal::new(String::new());
    let max = RwSignal::new(String::new());
    let account = RwSignal::new(None::<Uuid>);
    let category = RwSignal::new(None::<Uuid>);
    let priority = RwSignal::new(100i32);
    let preview = RwSignal::new(None::<RulePreview>);
    let busy = RwSignal::new(false);

    // Any edit invalidates the preview.
    Effect::new(move || {
        pattern.track();
        field.track();
        op.track();
        direction.track();
        min.track();
        max.track();
        account.track();
        preview.set(None);
    });

    let draft = move || -> Result<RuleDraft, String> {
        let category_id = category.get_untracked().ok_or(t.choose_category)?;
        let amount = |s: String| -> Result<Option<i64>, String> {
            if s.trim().is_empty() {
                Ok(None)
            } else {
                parse_amount_input(&s).map(Some).ok_or_else(|| fill(t.not_amount, &[("value", &s)]))
            }
        };
        Ok(RuleDraft {
            field: field.get_untracked(),
            op: op.get_untracked(),
            pattern: pattern.get_untracked(),
            direction: direction.get_untracked(),
            amount_min: amount(min.get_untracked())?,
            amount_max: amount(max.get_untracked())?,
            account_id: account.get_untracked(),
            category_id,
            priority: priority.get_untracked(),
        })
    };

    let run_preview = move |_| {
        let d = match draft() {
            Ok(d) => d,
            Err(e) => return ctx.error(e),
        };
        busy.set(true);
        spawn_local(async move {
            match tauri::preview_rule(d).await {
                Ok(p) => preview.set(Some(p)),
                Err(e) => ctx.error(e),
            }
            busy.set(false);
        });
    };

    // The rule the form is changing; `None` while it makes a new one.
    let editing = RwSignal::new(None::<Uuid>);
    let pattern_input = NodeRef::<Input>::new();
    let reset = move || {
        editing.set(None);
        pattern.set(String::new());
        field.set("description".to_string());
        op.set("contains".to_string());
        direction.set("debit".to_string());
        min.set(String::new());
        max.set(String::new());
        account.set(None);
        category.set(None);
        priority.set(100);
        preview.set(None);
    };
    // Puts a rule of the user's into the form, which is at the top of the page.
    let edit = move |id: Uuid, d: RuleDraft| {
        editing.set(Some(id));
        pattern.set(d.pattern);
        field.set(d.field);
        op.set(d.op);
        direction.set(d.direction);
        min.set(d.amount_min.map(|v| t.number(v)).unwrap_or_default());
        max.set(d.amount_max.map(|v| t.number(v)).unwrap_or_default());
        account.set(d.account_id);
        category.set(Some(d.category_id));
        priority.set(d.priority);
        if let Some(input) = pattern_input.get_untracked() {
            let _ = input.focus();
        }
    };

    let save = move |_| {
        let d = match draft() {
            Ok(d) => d,
            Err(e) => return ctx.error(e),
        };
        busy.set(true);
        spawn_local(async move {
            let changing = editing.get_untracked();
            let saved = match changing {
                Some(id) => tauri::update_rule(RuleUpdate { id, draft: d }).await,
                None => tauri::add_rule(d).await,
            };
            match saved {
                Ok(s) if changing.is_some() => {
                    ctx.notify(fill(t.rule_saved, &[("summary", &t.summary_text(&s))]));
                    reset();
                    ctx.changed();
                }
                Ok(s) => {
                    ctx.notify(fill(t.rule_saved, &[("summary", &t.summary_text(&s))]));
                    pattern.set(String::new());
                    min.set(String::new());
                    max.set(String::new());
                    preview.set(None);
                    ctx.changed();
                }
                Err(e) => ctx.error(e),
            }
            busy.set(false);
        });
    };

    let enable = move |id: Uuid| {
        spawn_local(async move {
            match tauri::set_rule_enabled(EnableRule { id, enabled: true }).await {
                Ok(_) => {
                    ctx.notify(t.rule_enabled);
                    ctx.changed();
                }
                Err(e) => ctx.error(e),
            }
        });
    };

    // A rule of your own can be put back from `draft`.
    let delete = move |id: Uuid, builtin: bool, draft: RuleDraft| {
        spawn_local(async move {
            match tauri::delete_rule(id).await {
                Ok(_) if builtin => {
                    ctx.notify_undo(
                        t.builtin_disabled,
                        Arc::new(move || {
                            spawn_local(async move {
                                match tauri::set_rule_enabled(EnableRule { id, enabled: true }).await {
                                    Ok(_) => {
                                        ctx.notify(ctx.t().undone);
                                        ctx.changed();
                                    }
                                    Err(e) => ctx.error(e),
                                }
                            });
                        }),
                    );
                    ctx.changed();
                }
                Ok(_) => {
                    if editing.get_untracked() == Some(id) {
                        reset();
                    }
                    ctx.notify_undo(
                        t.rule_deleted,
                        Arc::new(move || {
                            let draft = draft.clone();
                            spawn_local(async move {
                                match tauri::add_rule(draft).await {
                                    Ok(_) => {
                                        ctx.notify(ctx.t().undone);
                                        ctx.changed();
                                    }
                                    Err(e) => ctx.error(e),
                                }
                            });
                        }),
                    );
                    ctx.changed();
                }
                Err(e) => ctx.error(e),
            }
        });
    };

    // One line of either table.
    let row = move |r: Rule| {
        let (id, builtin) = (r.id, r.builtin);
        let pattern = r.pattern.clone();
        let draft = RuleDraft {
            field: r.field.clone(),
            op: r.op.clone(),
            pattern: r.pattern.clone(),
            direction: r.direction.clone(),
            amount_min: r.amount_min,
            amount_max: r.amount_max,
            account_id: r.account_id,
            category_id: r.category_id,
            priority: r.priority,
        };
        let amount = match (r.amount_min, r.amount_max) {
            (None, None) => String::new(),
            (a, b) => format!(
                "{} – {}",
                a.map(|v| t.number(v)).unwrap_or_default(),
                b.map(|v| t.number(v)).unwrap_or_default(),
            ),
        };
        view! {
            <tr
            id=format!("rule-{id}")
            class:disabled=!r.enabled
            class:editing=move || editing.get() == Some(id)
            class:focus=move || focused.get() == Some(id)
        >
                <td class="num">{r.priority}</td>
                <td>{format!("{} {}", t.field_label(&r.field), t.op_label(&r.op))}</td>
                <td><code>{r.pattern}</code></td>
                <td>{t.direction_label(&r.direction)}</td>
                <td>{amount}</td>
                <td>{r.category}</td>
                <td class="num">
                    {match r.transactions {
                        // Nothing gets its category from it: worth a look, if it is the user's.
                        0 if !builtin && r.enabled => {
                            view! { <span class="tag unused" title=t.rule_unused_title>{t.rule_unused}</span> }.into_any()
                        }
                        0 => view! { <span class="muted">"0"</span> }.into_any(),
                        n => {
                            let label = pattern.clone();
                            view! {
                                <button
                                    class="link"
                                    title=t.see_transactions
                                    on:click=move |_| {
                                        ctx.show_transactions(TxPreset {
                                            rule: Some((id, label.clone())),
                                            ..Default::default()
                                        })
                                    }
                                >
                                    {n}
                                </button>
                            }
                                .into_any()
                        }
                    }}
                </td>
                <td class="actions">
                        {(!r.enabled).then(|| view! { <span class="tag">{t.tag_disabled}</span> })}
                    {(!builtin)
                        .then(|| {
                            let draft = draft.clone();
                            view! {
                                <button class="ghost small" on:click=move |_| edit(id, draft.clone())>
                                    {t.edit}
                                </button>
                            }
                        })}
                    {if r.enabled {
                        view! {
                            <button class="ghost small" on:click=move |_| delete(id, builtin, draft.clone())>
                                {if builtin { t.disable } else { t.delete }}
                            </button>
                        }
                            .into_any()
                    } else {
                        view! {
                            <button class="ghost small" on:click=move |_| enable(id)>
                                {t.enable}
                            </button>
                        }
                            .into_any()
                    }}
                </td>
            </tr>
        }
        .into_any()
    };
    let table = move |list: Vec<Rule>| {
        view! {
            <table class="data">
                <thead>
                    <tr>
                        <th scope="col" class="num">{t.col_priority}</th>
                        <th scope="col">{t.col_when}</th>
                        <th scope="col">{t.col_text}</th>
                        <th scope="col">{t.col_direction}</th>
                        <th scope="col">{t.col_amount}</th>
                        <th scope="col">{t.col_category}</th>
                        <th scope="col" class="num">{t.nav_transactions}</th>
                        <th scope="col"></th>
                    </tr>
                </thead>
                <tbody>{list.into_iter().map(row).collect_view()}</tbody>
            </table>
        }
    };
    // The user's own, and the ones that come with the app.
    let split =
        move || rules.get().and_then(Result::ok).map(|list| list.into_iter().partition::<Vec<Rule>, _>(|r| !r.builtin));

    view! {
        <header class="page-head">
            <div>
                <h1>{t.rules_title}</h1>
                <p class="sub">{t.rules_sub}</p>
            </div>
        </header>

        <section class="card">
            <h2>{move || if editing.get().is_some() { t.edit_rule } else { t.new_rule }}</h2>
            <div class="form-grid">
                <label>
                    {t.field_when}
                    <select on:change=move |ev| field.set(event_target_value(&ev))>
                        {options(&FIELDS, Strings::field_label, t, field)}
                    </select>
                </label>
                <label>
                    {t.field_comparison}
                    <select on:change=move |ev| op.set(event_target_value(&ev))>
                        {options(&OPS, Strings::op_label, t, op)}
                    </select>
                </label>
                <label class="wide">
                    {t.field_text}
                    <input
                        type="text"
                        placeholder=t.text_placeholder
                        node_ref=pattern_input
                        prop:value=move || pattern.get()
                        on:input=move |ev| pattern.set(event_target_value(&ev))
                    />
                </label>
                <label>
                    {t.field_direction}
                    <select on:change=move |ev| direction.set(event_target_value(&ev))>
                        {options(&DIRECTIONS, Strings::direction_label, t, direction)}
                    </select>
                </label>
                <label>
                    {t.field_account}
                    <AccountSelect value=account on_change=Callback::new(move |v| account.set(v)) placeholder=t.any_account />
                </label>
                <label>
                    {t.field_amount_from}
                    <input
                        type="text"
                        inputmode="decimal"
                        placeholder=t.number(0)
                        prop:value=move || min.get()
                        on:input=move |ev| min.set(event_target_value(&ev))
                    />
                </label>
                <label>
                    {t.field_amount_to}
                    <input
                        type="text"
                        inputmode="decimal"
                        placeholder=t.no_limit
                        prop:value=move || max.get()
                        on:input=move |ev| max.set(event_target_value(&ev))
                    />
                </label>
                <label>
                    {t.field_category}
                    <CategoryPicker
                        label=t.field_category
                        value=category
                        on_change=Callback::new(move |v| category.set(v))
                        placeholder=t.choose_option
                    />
                </label>
                <label>
                    {t.field_priority}
                    <input
                        type="number"
                        prop:value=move || priority.get().to_string()
                        on:change=move |ev| priority.set(event_target_value(&ev).parse().unwrap_or(100))
                    />
                </label>
            </div>
            <div class="buttons">
                <button prop:disabled=move || busy.get() || pattern.get().trim().is_empty() on:click=run_preview>
                    {t.preview_matches}
                </button>
                <button
                    class="primary"
                    prop:disabled=move || busy.get() || pattern.get().trim().is_empty() || category.get().is_none()
                    on:click=save
                >
                    {move || if editing.get().is_some() { t.save_changes } else { t.save_rule }}
                </button>
                {move || {
                    editing.get().is_some().then(|| view! { <button class="ghost" on:click=move |_| reset()>{t.cancel}</button> })
                }}
            </div>
            {move || {
                preview
                    .get()
                    .map(|p| {
                        view! {
                            <div class="preview">
                                <p class="count">
                                    {fill(t.matches, &[("n", &p.count)])}
                                    {(p.manual > 0).then(|| fill(t.manual_stay, &[("n", &p.manual)]))}
                                </p>
                                <table class="data compact">
                                    <tbody>
                                        {p.examples
                                            .into_iter()
                                            .map(|r| {
                                                view! {
                                                    <tr>
                                                        <td class="date">{r.booking_date.format(t.format.date).to_string()}</td>
                                                        <td class="num">{amount_view(t, r.amount_minor, None)}</td>
                                                        <td class="desc">
                                                            <div class="desc-main">{r.description}</div>
                                                        </td>
                                                    </tr>
                                                }
                                            })
                                            .collect_view()}
                                    </tbody>
                                </table>
                            </div>
                        }
                    })
            }}
        </section>

        <section class="card">
            <h2>{t.your_rules}</h2>
            {move || match rules.get() {
                None => view! { <Loading /> }.into_any(),
                Some(Err(e)) => view! { <p class="error-text">{e}</p> }.into_any(),
                Some(Ok(_)) => match split() {
                    Some((mine, _)) if !mine.is_empty() => table(mine).into_any(),
                    _ => view! { <p class="muted">{t.no_rules}</p> }.into_any(),
                },
            }}
        </section>
        <details class="card setup" open=move || open_builtin.get()>
            <summary>
                <h2>
                    {move || fill(t.builtin_rules, &[("n", &split().map_or(0, |(_, builtin)| builtin.len()))])}
                </h2>
            </summary>
            <p class="muted">{t.builtin_rules_hint}</p>
            <label class="check">
                <input
                    type="checkbox"
                    prop:checked=move || only_used.get()
                    on:change=move |ev| only_used.set(event_target_checked(&ev))
                />
                {move || {
                    let (used, all) = split()
                        .map_or((0, 0), |(_, builtin)| (builtin.iter().filter(|r| r.transactions > 0).count(), builtin.len()));
                    fill(t.only_rules_in_use, &[("n", &used), ("total", &all)])
                }}
            </label>
            {move || {
                split()
                    .map(|(_, builtin)| {
                        // The one a link came for is shown whatever it matches.
                        let keep = |r: &Rule| !only_used.get() || r.transactions > 0 || focused.get() == Some(r.id);
                        table(builtin.into_iter().filter(keep).collect())
                    })
            }}
        </details>
    }
}
