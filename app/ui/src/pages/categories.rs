use std::collections::HashSet;

use leptos::prelude::*;
use leptos::task::spawn_local;
use pf_api::{ArchiveCategory, Category, CategoryUpdate, DeleteCategory, NewCategory};
use uuid::Uuid;

use crate::i18n::{Strings, fill};
use crate::picker::CategoryPicker;
use crate::{AppCtx, tauri};

const KINDS: [&str; 4] = ["expense", "income", "transfer", "ignore"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    Empty,
    New,
    Edit(Uuid),
}

/// `id` and every category below it.
fn subtree(id: Uuid, all: &[Category]) -> HashSet<Uuid> {
    let mut found = HashSet::from([id]);
    let mut frontier = vec![id];
    while let Some(parent) = frontier.pop() {
        for c in all.iter().filter(|c| c.parent_id == Some(parent)) {
            if found.insert(c.id) {
                frontier.push(c.id);
            }
        }
    }
    found
}

/// The tree split by what its top-level categories are for, expenses first.
/// Each top-level category keeps its sub-categories right after it.
fn by_kind(categories: Vec<Category>) -> Vec<(String, Vec<Category>)> {
    let mut groups: Vec<(String, Vec<Category>)> = KINDS.iter().map(|k| (k.to_string(), Vec::new())).collect();
    let mut current = 0;
    for category in categories {
        if category.depth == 0 {
            current = KINDS.iter().position(|k| *k == category.kind).unwrap_or(0);
        }
        groups[current].1.push(category);
    }
    groups.retain(|(_, categories)| !categories.is_empty());
    groups
}

fn snapshot(ctx: &AppCtx) -> Vec<Category> {
    ctx.categories.get_untracked().and_then(Result::ok).unwrap_or_default()
}

/// A picker over `options` only, whose first line is `none_label`.
fn category_options(
    options: Vec<Category>,
    label: &'static str,
    none_label: &'static str,
    value: RwSignal<Option<Uuid>>,
) -> impl IntoView {
    let allowed: Vec<Uuid> = options.into_iter().map(|c| c.id).collect();
    view! {
        <CategoryPicker
            label=label
            value=value
            on_change=Callback::new(move |v| value.set(v))
            placeholder=none_label
            allowed=Signal::stored(allowed)
        />
    }
}

fn kind_select(t: &'static Strings, kind: RwSignal<String>, disabled: Signal<bool>) -> impl IntoView {
    view! {
        <select prop:disabled=move || disabled.get() on:change=move |ev| kind.set(event_target_value(&ev))>
            {KINDS
                .iter()
                .map(|k| view! { <option value=*k selected=move || kind.get() == *k>{t.kind_label(k)}</option> })
                .collect_view()}
        </select>
    }
}

#[component]
pub fn CategoriesPage() -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let panel = RwSignal::new(Panel::Empty);
    let show_archived = RwSignal::new(false);

    let tree = move || {
        let shown: Vec<Category> =
            ctx.categories().into_iter().filter(|c| show_archived.get() || !c.archived).collect();
        let mut lines = Vec::new();
        for (kind, categories) in by_kind(shown) {
            lines.push(view! { <li class="cat-group">{t.kind_label(&kind)}</li> }.into_any());
            lines.extend(categories.into_iter().map(|c| {
                let id = c.id;
                view! {
                    <li
                        class="cat-row"
                        class:selected=move || panel.get() == Panel::Edit(id)
                        class:archived=c.archived
                        style=format!("padding-left:{}px", 10 + c.depth * 20)
                        tabindex="0"
                        role="button"
                        aria-pressed=move || (panel.get() == Panel::Edit(id)).to_string()
                        on:click=move |_| panel.set(Panel::Edit(id))
                        on:keydown=move |ev| {
                            if matches!(ev.key().as_str(), "Enter" | " ") {
                                ev.prevent_default();
                                panel.set(Panel::Edit(id));
                            }
                        }
                    >
                        <span class="cat-name">{c.name.clone()}</span>
                        {c.archived.then(|| view! { <span class="tag">{t.tag_archived}</span> })}
                        <span class="cat-count" title=t.nav_transactions>
                            {(c.transactions > 0).then(|| c.transactions.to_string())}
                        </span>
                    </li>
                }
                .into_any()
            }));
        }
        lines
    };

    view! {
        <header class="page-head">
            <div>
                <h1>{t.categories_title}</h1>
                <p class="sub">{t.categories_sub}</p>
            </div>
        </header>
        <div class="split">
            <section class="card tree-card">
                <div class="card-head">
                    <button class="primary small" on:click=move |_| panel.set(Panel::New)>
                        {t.new_category}
                    </button>
                    <label class="check">
                        <input
                            type="checkbox"
                            prop:checked=move || show_archived.get()
                            on:change=move |ev| show_archived.set(event_target_checked(&ev))
                        />
                        {t.show_archived}
                    </label>
                </div>
                <ul class="cat-tree">{tree}</ul>
            </section>
            <section class="card editor-card">
                {move || match panel.get() {
                    Panel::Empty => view! { <p class="muted">{t.select_category_hint}</p> }.into_any(),
                    Panel::New => {
                        view! {
                            <NewCategoryForm
                                on_created=Callback::new(move |id| panel.set(Panel::Edit(id)))
                                on_cancel=Callback::new(move |_| panel.set(Panel::Empty))
                            />
                        }
                            .into_any()
                    }
                    Panel::Edit(id) => match ctx.categories().into_iter().find(|c| c.id == id) {
                        Some(category) => {
                            view! {
                                <CategoryEditor
                                    category=category
                                    on_deleted=Callback::new(move |_| panel.set(Panel::Empty))
                                />
                            }
                                .into_any()
                        }
                        None => view! { <p class="muted">{t.select_category_hint}</p> }.into_any(),
                    },
                }}
            </section>
        </div>
    }
}

#[component]
fn NewCategoryForm(on_created: Callback<Uuid>, on_cancel: Callback<()>) -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let name = RwSignal::new(String::new());
    let parent = RwSignal::new(None::<Uuid>);
    let kind = RwSignal::new("expense".to_string());
    let busy = RwSignal::new(false);
    let parents: Vec<Category> = snapshot(&ctx).into_iter().filter(|c| !c.archived).collect();

    let create = move |_| {
        let new = NewCategory {
            name: name.get_untracked(),
            parent_id: parent.get_untracked(),
            kind: parent.get_untracked().is_none().then(|| kind.get_untracked()),
        };
        busy.set(true);
        spawn_local(async move {
            match tauri::create_category(new).await {
                Ok(c) => {
                    ctx.notify(fill(t.category_created, &[("name", &c.name)]));
                    ctx.changed();
                    on_created.run(c.id);
                }
                Err(e) => ctx.error(e),
            }
            busy.set(false);
        });
    };

    view! {
        <h2>{t.new_category}</h2>
        <div class="form-stack">
            <label>
                {t.field_name}
                <input type="text" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) />
            </label>
            <label>
                {t.field_parent}
                {category_options(parents, t.field_parent, t.top_level, parent)}
            </label>
            <label>
                {t.field_kind}
                {kind_select(t, kind, Signal::derive(move || parent.get().is_some()))}
                <span class="hint">{t.kind_inherited}</span>
            </label>
        </div>
        <div class="buttons">
            <button class="primary" prop:disabled=move || busy.get() || name.get().trim().is_empty() on:click=create>
                {t.create}
            </button>
            <button class="ghost" on:click=move |_| on_cancel.run(())>
                {t.cancel}
            </button>
        </div>
    }
}

#[component]
fn CategoryEditor(category: Category, on_deleted: Callback<()>) -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let id = category.id;
    let all = snapshot(&ctx);
    let own_subtree = subtree(id, &all);
    let original = category.clone();

    let name = RwSignal::new(category.name.clone());
    let parent = RwSignal::new(category.parent_id);
    let kind = RwSignal::new(category.kind.clone());
    let move_to = RwSignal::new(None::<Uuid>);
    let confirm_delete = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let usage = LocalResource::new(move || tauri::category_usage(id));

    // A category can't move inside itself; archived parents only if already there.
    let parents: Vec<Category> = all
        .iter()
        .filter(|c| !own_subtree.contains(&c.id) && (!c.archived || Some(c.id) == category.parent_id))
        .cloned()
        .collect();
    let targets: Vec<Category> = all.iter().filter(|c| c.id != id && !c.archived).cloned().collect();

    let is_top = move || parent.get().is_none();
    let dirty = {
        let original = original.clone();
        move || {
            name.get().trim() != original.name
                || parent.get() != original.parent_id
                || (is_top() && kind.get() != original.kind)
        }
    };

    let save = move |_| {
        let update = CategoryUpdate {
            id,
            version: category.version,
            name: name.get_untracked(),
            parent_id: parent.get_untracked(),
            kind: kind.get_untracked(),
        };
        busy.set(true);
        spawn_local(async move {
            match tauri::update_category(update).await {
                Ok(r) => {
                    let mut message = t.category_saved.to_owned();
                    if let Some(s) = r.summary {
                        message.push(' ');
                        message.push_str(&t.summary_text(&s));
                    }
                    ctx.notify(message);
                    ctx.changed();
                }
                Err(e) => ctx.error(e),
            }
            busy.set(false);
        });
    };

    let archived = category.archived;
    let toggle_archive = move |_| {
        busy.set(true);
        spawn_local(async move {
            match tauri::set_category_archived(ArchiveCategory { id, archived: !archived }).await {
                Ok(s) => {
                    let template = if archived { t.restored_toast } else { t.archived_toast };
                    ctx.notify(fill(template, &[("summary", &t.summary_text(&s))]));
                    ctx.changed();
                }
                Err(e) => ctx.error(e),
            }
            busy.set(false);
        });
    };

    let delete = move |_| {
        if !confirm_delete.get_untracked() {
            confirm_delete.set(true);
            return;
        }
        busy.set(true);
        let request = DeleteCategory { id, reassign_to: move_to.get_untracked() };
        spawn_local(async move {
            match tauri::delete_category(request).await {
                Ok(s) => {
                    ctx.notify(fill(t.deleted_toast, &[("summary", &t.summary_text(&s))]));
                    on_deleted.run(());
                    ctx.changed();
                }
                Err(e) => ctx.error(e),
            }
            busy.set(false);
        });
    };

    let usage_line = move || {
        usage.get().and_then(Result::ok).map(|u| {
            fill(
                t.usage,
                &[
                    ("transactions", &u.transactions),
                    ("manual", &u.manual),
                    ("rules", &u.rules),
                    ("merchants", &u.merchants),
                ],
            )
        })
    };
    let has_children = move || usage.get().and_then(Result::ok).is_some_and(|u| u.children > 0);

    view! {
        <div class="editor-head">
            <h2>{t.edit_category}</h2>
            <span class="muted">{category.path.clone()}</span>
        </div>
        <p class="count">{usage_line}</p>
        <div class="form-stack">
            <label>
                {t.field_name}
                <input type="text" prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) />
            </label>
            <label>
                {t.field_parent}
                {category_options(parents, t.field_parent, t.top_level, parent)}
            </label>
            <label>
                {t.field_kind}
                {kind_select(t, kind, Signal::derive(move || !is_top()))}
                <span class="hint">{t.kind_inherited}</span>
            </label>
        </div>
        <div class="buttons">
            <button
                class="primary"
                prop:disabled=move || busy.get() || !dirty() || name.get().trim().is_empty()
                on:click=save
            >
                {t.save_changes}
            </button>
        </div>

        <div class="editor-section">
            <h3>{if archived { t.restore } else { t.archive_title }}</h3>
            <p class="muted">{if archived { t.restore_text } else { t.archive_text }}</p>
            <button prop:disabled=move || busy.get() on:click=toggle_archive>
                {if archived { t.restore } else { t.archive }}
            </button>
        </div>

        <div class="editor-section">
            <h3>{t.delete_title}</h3>
            {if category.builtin {
                view! { <p class="muted">{t.builtin_no_delete}</p> }.into_any()
            } else {
                view! {
                    {move || has_children().then(|| view! { <p class="muted">{t.has_children}</p> })}
                    <p class="muted">{t.delete_text}</p>
                    <div class="delete-row">
                        <label class="inline">
                            {t.move_to}
                            {category_options(targets.clone(), t.move_to, t.leave_uncategorised, move_to)}
                        </label>
                        <button
                            class="danger"
                            class:armed=move || confirm_delete.get()
                            prop:disabled=move || busy.get() || has_children()
                            on:click=delete
                        >
                            {move || if confirm_delete.get() { t.confirm_delete } else { t.delete }}
                        </button>
                    </div>
                }
                    .into_any()
            }}
        </div>
    }
}
