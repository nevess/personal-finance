//! A category picker you can type into: the list narrows to what matches,
//! arrow keys move through it, Enter picks. Nothing is chosen until then.

use std::sync::atomic::{AtomicUsize, Ordering};

use leptos::html::{Input, Ul};
use leptos::prelude::*;
use uuid::Uuid;
use wasm_bindgen::JsCast;

use crate::AppCtx;

/// Room the open list wants below the field before it opens upwards instead.
const LIST_HEIGHT: f64 = 280.0;

static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

/// Lower case and without accents, so "restauracao" finds "Restauração".
fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// Which of `items` (name, full path) match what was typed, best first: every
/// word must be somewhere in the path, and names starting with the first word
/// come before the rest. Nothing typed keeps them all, in order.
pub fn matches(query: &str, items: &[(&str, &str)]) -> Vec<usize> {
    let words: Vec<String> = fold(query).split_whitespace().map(str::to_owned).collect();
    let Some(first) = words.first() else {
        return (0..items.len()).collect();
    };
    let mut hits: Vec<(bool, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, (name, path))| {
            let path = fold(path);
            words.iter().all(|w| path.contains(w.as_str())).then(|| (!fold(name).starts_with(first.as_str()), i))
        })
        .collect();
    hits.sort();
    hits.into_iter().map(|(_, i)| i).collect()
}

/// One line of the open list: `None` is "no category".
#[derive(Clone, PartialEq)]
struct Choice {
    id: Option<Uuid>,
    label: String,
    depth: usize,
}

#[component]
pub fn CategoryPicker(
    #[prop(into)] value: Signal<Option<Uuid>>,
    /// Called when a different category (or none) is picked.
    on_change: Callback<Option<Uuid>>,
    /// Accessible name.
    #[prop(into)]
    label: String,
    /// What "no category" is called here, e.g. "All categories".
    #[prop(optional, into)]
    placeholder: Option<String>,
    /// The only categories offered, where not all of them make sense.
    #[prop(optional, into)]
    allowed: Option<Signal<Vec<Uuid>>>,
    #[prop(optional)] node_ref: Option<NodeRef<Input>>,
) -> impl IntoView {
    let ctx = expect_context::<AppCtx>();
    let t = ctx.t();
    let none_label = StoredValue::new(placeholder.unwrap_or_else(|| t.none_option.to_owned()));
    let input = node_ref.unwrap_or_default();
    let list = NodeRef::<Ul>::new();
    let list_id = StoredValue::new(format!("category-list-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed)));
    let open = RwSignal::new(false);
    // What has been typed since the list opened.
    let query = RwSignal::new(String::new());
    // The highlighted line.
    let active = RwSignal::new(0usize);
    let upwards = RwSignal::new(false);

    let current = move || value.get().and_then(|id| ctx.categories().into_iter().find(|c| c.id == id));
    let choices = Memo::new(move |_| {
        let chosen = value.get();
        // What is chosen is always listed, even if archived or no longer offered.
        let offered = |id: &Uuid| allowed.is_none_or(|ids| ids.with(|ids| ids.contains(id)));
        let all: Vec<_> =
            ctx.categories().into_iter().filter(|c| Some(c.id) == chosen || (!c.archived && offered(&c.id))).collect();
        let typed = query.get();
        let searching = !typed.trim().is_empty();
        let items: Vec<(&str, &str)> = all.iter().map(|c| (c.name.as_str(), c.path.as_str())).collect();
        // The tree while browsing; full paths, flat, while searching. A
        // sub-category whose parent isn't listed also shows its full path.
        let in_tree = |i: usize| !searching && all[i].parent_id.is_none_or(|p| all.iter().any(|c| c.id == p));
        let mut choices: Vec<Choice> = matches(&typed, &items)
            .into_iter()
            .map(|i| Choice {
                id: Some(all[i].id),
                label: if in_tree(i) { all[i].name.clone() } else { all[i].path.clone() },
                depth: if in_tree(i) { all[i].depth } else { 0 },
            })
            .collect();
        if !searching {
            choices.insert(0, Choice { id: None, label: none_label.get_value(), depth: 0 });
        }
        choices
    });

    let close = move || {
        open.set(false);
        query.set(String::new());
    };
    let open_list = move || {
        query.set(String::new());
        let chosen = value.get_untracked();
        active.set(choices.get_untracked().iter().position(|c| c.id == chosen).unwrap_or(0));
        if let Some(input) = input.get_untracked() {
            let below = window().inner_height().ok().and_then(|h| h.as_f64()).unwrap_or(0.0)
                - input.get_bounding_client_rect().bottom();
            upwards.set(below < LIST_HEIGHT && input.get_bounding_client_rect().top() > below);
        }
        open.set(true);
    };
    let pick = move |id: Option<Uuid>| {
        close();
        if id != value.get_untracked() {
            on_change.run(id);
        }
    };

    // Keeps the highlighted line in view as the arrow keys move it.
    Effect::new(move || {
        let index = active.get();
        if !open.get() {
            return;
        }
        let Some(list) = list.get() else { return };
        let Some(line) = list.children().item(index as u32).and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
        else {
            return;
        };
        let (top, bottom) = (line.offset_top(), line.offset_top() + line.offset_height());
        if top < list.scroll_top() {
            list.set_scroll_top(top);
        } else if bottom > list.scroll_top() + list.client_height() {
            list.set_scroll_top(bottom - list.client_height());
        }
    });

    let keydown = move |ev: leptos::ev::KeyboardEvent| {
        let last = choices.get_untracked().len().saturating_sub(1);
        match ev.key().as_str() {
            "ArrowDown" => {
                ev.prevent_default();
                if open.get_untracked() {
                    active.update(|a| *a = (*a + 1).min(last));
                } else {
                    open_list();
                }
            }
            "ArrowUp" => {
                ev.prevent_default();
                if open.get_untracked() {
                    active.update(|a| *a = a.saturating_sub(1));
                }
            }
            "Enter" if open.get_untracked() => {
                ev.prevent_default();
                match choices.get_untracked().get(active.get_untracked()) {
                    Some(choice) => pick(choice.id),
                    None => close(),
                }
            }
            "Escape" if open.get_untracked() => {
                ev.stop_propagation();
                close();
            }
            _ => {}
        }
    };

    view! {
        <div class="picker" class:upwards=move || upwards.get()>
            <input
                type="text"
                class="picker-input"
                role="combobox"
                autocomplete="off"
                spellcheck="false"
                aria-label=label
                aria-autocomplete="list"
                aria-expanded=move || open.get().to_string()
                aria-controls=list_id.get_value()
                aria-activedescendant=move || {
                    open.get().then(|| format!("{}-{}", list_id.get_value(), active.get()))
                }
                title=move || current().map(|c| c.path)
                // While searching, the faded text still says what is chosen.
                placeholder=move || current().map(|c| c.name).unwrap_or_else(|| none_label.get_value())
                node_ref=input
                prop:value=move || if open.get() { query.get() } else { current().map(|c| c.name).unwrap_or_default() }
                on:focus=move |_| {
                    if let Some(input) = input.get_untracked() {
                        input.select();
                    }
                }
                on:mousedown=move |_| {
                    if !open.get_untracked() {
                        open_list();
                    }
                }
                on:input=move |ev| {
                    if !open.get_untracked() {
                        open_list();
                    }
                    query.set(event_target_value(&ev));
                    active.set(0);
                }
                on:keydown=keydown
                on:blur=move |_| close()
            />
            <Show when=move || open.get()>
                <ul class="picker-list" role="listbox" id=list_id.get_value() node_ref=list>
                    {move || {
                        let chosen = value.get();
                        choices
                            .get()
                            .into_iter()
                            .enumerate()
                            .map(|(i, choice)| {
                                let id = choice.id;
                                view! {
                                    <li
                                        role="option"
                                        id=format!("{}-{i}", list_id.get_value())
                                        class:active=move || active.get() == i
                                        aria-selected=(id == chosen).to_string()
                                        style=format!("padding-left:{}px", 10 + choice.depth * 16)
                                        // Not a click: the field would lose the focus first.
                                        on:mousedown=move |ev| {
                                            ev.prevent_default();
                                            pick(id);
                                        }
                                        on:mousemove=move |_| active.set(i)
                                    >
                                        {choice.label}
                                    </li>
                                }
                            })
                            .collect_view()
                    }}
                    {move || {
                        choices.get().is_empty().then(|| view! { <li class="picker-empty">{t.no_category_match}</li> })
                    }}
                </ul>
            </Show>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_narrows_the_list() {
        let items = [
            ("Casa", "Casa"),
            ("Água", "Casa > Água"),
            ("Alimentação", "Alimentação"),
            ("Restauração", "Alimentação > Restauração"),
            ("Saúde", "Saúde"),
        ];
        assert_eq!(matches("  ", &items), vec![0, 1, 2, 3, 4]);
        // Accents and case don't matter; a name that starts with it comes first.
        assert_eq!(matches("agua", &items), vec![1]);
        assert_eq!(matches("A", &items), vec![1, 2, 0, 3, 4]);
        assert_eq!(matches("SAU", &items), vec![4]);
        // Every word, anywhere in the path.
        assert_eq!(matches("alim rest", &items), vec![3]);
        assert_eq!(matches("casa", &items), vec![0, 1]);
        assert!(matches("xyz", &items).is_empty());
    }
}
