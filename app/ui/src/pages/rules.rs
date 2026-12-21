use leptos::prelude::*;
use leptos::task::spawn_local;
use pf_api::{RuleDraft, RulePreview, parse_amount_input};
use uuid::Uuid;

use crate::components::{AccountSelect, CategorySelect, amount_view};
use crate::i18n::{Strings, fill};
use crate::{AppCtx, tauri};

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
    let show_builtin = RwSignal::new(false);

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

    let save = move |_| {
        let d = match draft() {
            Ok(d) => d,
            Err(e) => return ctx.error(e),
        };
        busy.set(true);
        spawn_local(async move {
            match tauri::add_rule(d).await {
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

    let delete = move |id: Uuid, builtin: bool| {
        spawn_local(async move {
            match tauri::delete_rule(id).await {
                Ok(s) => {
                    let what = if builtin { t.builtin_disabled } else { t.rule_deleted };
                    ctx.notify(format!("{what} {}", t.summary_text(&s)));
                    ctx.changed();
                }
                Err(e) => ctx.error(e),
            }
        });
    };

    view! {
        <header class="page-head">
            <div>
                <h1>{t.rules_title}</h1>
                <p class="sub">{t.rules_sub}</p>
            </div>
        </header>

        <section class="card">
            <h2>{t.new_rule}</h2>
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
                    <CategorySelect value=category on_change=Callback::new(move |v| category.set(v)) placeholder=t.choose_option />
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
                    {t.save_rule}
                </button>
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
            <div class="card-head">
                <h2>{t.rules_list}</h2>
                <label class="check">
                    <input
                        type="checkbox"
                        prop:checked=move || show_builtin.get()
                        on:change=move |ev| show_builtin.set(event_target_checked(&ev))
                    />
                    {t.show_builtin}
                </label>
            </div>
            {move || match rules.get() {
                None => view! { <p class="muted">{t.loading}</p> }.into_any(),
                Some(Err(e)) => view! { <p class="error-text">{e}</p> }.into_any(),
                Some(Ok(list)) => {
                    let list: Vec<_> = list.into_iter().filter(|r| show_builtin.get() || !r.builtin).collect();
                    if list.is_empty() {
                        return view! { <p class="muted">{t.no_rules}</p> }.into_any();
                    }
                    view! {
                        <table class="data">
                            <thead>
                                <tr>
                                    <th class="num">{t.col_priority}</th>
                                    <th>{t.col_when}</th>
                                    <th>{t.col_text}</th>
                                    <th>{t.col_direction}</th>
                                    <th>{t.col_amount}</th>
                                    <th>{t.col_category}</th>
                                    <th></th>
                                </tr>
                            </thead>
                            <tbody>
                                {list
                                    .into_iter()
                                    .map(|r| {
                                        let (id, builtin) = (r.id, r.builtin);
                                        let amount = match (r.amount_min, r.amount_max) {
                                            (None, None) => String::new(),
                                            (a, b) => format!(
                                                "{} – {}",
                                                a.map(|v| t.number(v)).unwrap_or_default(),
                                                b.map(|v| t.number(v)).unwrap_or_default(),
                                            ),
                                        };
                                        view! {
                                            <tr class:disabled=!r.enabled>
                                                <td class="num">{r.priority}</td>
                                                <td>{format!("{} {}", t.field_label(&r.field), t.op_label(&r.op))}</td>
                                                <td><code>{r.pattern}</code></td>
                                                <td>{t.direction_label(&r.direction)}</td>
                                                <td>{amount}</td>
                                                <td>{r.category}</td>
                                                <td class="actions">
                                                    {builtin.then(|| view! { <span class="tag">{t.tag_builtin}</span> })}
                                                    {(!r.enabled).then(|| view! { <span class="tag">{t.tag_disabled}</span> })}
                                                    {r.enabled
                                                        .then(|| {
                                                            view! {
                                                                <button class="ghost small" on:click=move |_| delete(id, builtin)>
                                                                    {if builtin { t.disable } else { t.delete }}
                                                                </button>
                                                            }
                                                        })}
                                                </td>
                                            </tr>
                                        }
                                    })
                                    .collect_view()}
                            </tbody>
                        </table>
                    }
                        .into_any()
                }
            }}
        </section>
    }
}
