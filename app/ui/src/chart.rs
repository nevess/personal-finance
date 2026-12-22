//! Stacked monthly bars in SVG: one segment per category, totals on top, a
//! tooltip per segment. Colours are the validated categorical slots defined
//! as CSS variables in style.css (light and dark), assigned in fixed order.

use leptos::prelude::*;

use crate::AppCtx;
use crate::i18n::fill;

const W: f64 = 760.0;
const H: f64 = 300.0;
const MARGIN_LEFT: f64 = 64.0;
const MARGIN_RIGHT: f64 = 12.0;
const MARGIN_TOP: f64 = 24.0;
const MARGIN_BOTTOM: f64 = 28.0;
const GAP: f64 = 2.0;
const RADIUS: f64 = 4.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub name: String,
    /// Money out per month, minor units. Negative values (net refunds) are
    /// drawn as zero; the table shows the real figure.
    pub values: Vec<i64>,
    /// CSS colour, e.g. `var(--series-1)`.
    pub color: String,
}

/// A round axis maximum and step: 1, 2, 2.5 or 5 × 10^k.
fn nice_scale(max: f64, ticks: usize) -> (f64, f64) {
    if max <= 0.0 {
        return (10_000.0, 2_500.0);
    }
    let raw = max / ticks as f64;
    let magnitude = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * magnitude).find(|s| *s >= raw).unwrap_or(10.0 * magnitude);
    ((max / step).ceil() * step, step)
}

/// Rectangle with only the top corners rounded.
fn top_rounded(x: f64, y: f64, w: f64, h: f64, r: f64) -> String {
    let r = r.min(w / 2.0).min(h);
    format!(
        "M{x},{b} V{yr} Q{x},{y} {xr},{y} H{xw_r} Q{xw},{y} {xw},{yr} V{b} Z",
        b = y + h,
        yr = y + r,
        xr = x + r,
        xw_r = x + w - r,
        xw = x + w,
    )
}

#[component]
pub fn StackedBars(
    months: Vec<String>,
    series: Vec<Series>,
    /// Called with (month, series) when a segment is clicked.
    #[prop(optional)]
    on_pick: Option<Callback<(usize, usize)>>,
) -> impl IntoView {
    let t = expect_context::<AppCtx>().t();
    let n = months.len().max(1);
    let totals: Vec<i64> =
        (0..n).map(|m| series.iter().map(|s| s.values.get(m).copied().unwrap_or(0).max(0)).sum()).collect();
    let (y_max, step) = nice_scale(totals.iter().copied().max().unwrap_or(0) as f64, 4);
    let plot_h = H - MARGIN_TOP - MARGIN_BOTTOM;
    let band = (W - MARGIN_LEFT - MARGIN_RIGHT) / n as f64;
    let bar_w = (band * 0.6).min(64.0);
    let y_of = move |v: f64| MARGIN_TOP + plot_h - v / y_max * plot_h;

    // (month, series) under the pointer.
    let hovered = RwSignal::new(None::<(usize, usize)>);

    let grid = (0..)
        .map(|i| i as f64 * step)
        .take_while(|v| *v <= y_max + 0.5)
        .map(|v| {
            let y = y_of(v);
            view! {
                <line class="grid" class:baseline=v == 0.0 x1=MARGIN_LEFT x2=W - MARGIN_RIGHT y1=y y2=y />
                <text class="tick" x=MARGIN_LEFT - 8.0 y=y + 4.0 text-anchor="end">{t.money_whole(v as i64)}</text>
            }
        })
        .collect_view();

    let mut segments = Vec::new();
    let mut focus = Vec::new();
    let mut labels = Vec::new();
    let mut tooltips = Vec::new();
    for m in 0..n {
        let x = MARGIN_LEFT + band * m as f64 + (band - bar_w) / 2.0;
        let mut base = 0.0;
        let visible: Vec<usize> =
            (0..series.len()).filter(|&s| series[s].values.get(m).copied().unwrap_or(0) > 0).collect();
        if !visible.is_empty() {
            // One keyboard stop per month: the arrows walk up and down its
            // segments (showing each one's tooltip), Enter opens the one shown.
            let stops = visible.clone();
            let parts: Vec<String> =
                visible.iter().map(|&s| format!("{} {}", series[s].name, t.money(series[s].values[m]))).collect();
            let summary = format!("{}: {}. {}", t.month_label(&months[m]), t.money(totals[m]), parts.join(", "));
            let top = y_of(totals[m] as f64);
            focus.push(view! {
                <rect
                    class="month-focus"
                    tabindex="0"
                    role="button"
                    aria-label=summary
                    x=x - 4.0
                    y=top - 4.0
                    width=bar_w + 8.0
                    height=y_of(0.0) - top + 8.0
                    rx="6"
                    on:focus={
                        let first = stops[0];
                        move |_| hovered.set(Some((m, first)))
                    }
                    on:blur=move |_| hovered.set(None)
                    on:keydown=move |ev| {
                        let shown = hovered.get_untracked().filter(|(month, _)| *month == m).map(|(_, s)| s);
                        let at = shown.and_then(|s| stops.iter().position(|v| *v == s)).unwrap_or(0);
                        match ev.key().as_str() {
                            "ArrowUp" => {
                                ev.prevent_default();
                                hovered.set(Some((m, stops[(at + 1).min(stops.len() - 1)])));
                            }
                            "ArrowDown" => {
                                ev.prevent_default();
                                hovered.set(Some((m, stops[at.saturating_sub(1)])));
                            }
                            "Enter" | " " => {
                                ev.prevent_default();
                                if let Some(pick) = on_pick {
                                    pick.run((m, stops[at]));
                                }
                            }
                            _ => {}
                        }
                    }
                />
            });
        }
        for (k, &s) in visible.iter().enumerate() {
            let v = series[s].values[m] as f64;
            let (top, bottom) = (y_of(base + v), y_of(base));
            base += v;
            // A 2px gap above the segment below; the top segment gets rounded corners.
            let h = (bottom - top) - if k > 0 { GAP } else { 0.0 };
            if h < 0.5 {
                continue;
            }
            let color = series[s].color.clone();
            let is_top = k + 1 == visible.len();
            let d = if is_top {
                top_rounded(x, top, bar_w, h, RADIUS)
            } else {
                format!("M{x},{top} h{bar_w} v{h} h{} Z", -bar_w)
            };
            segments.push(view! {
                <path
                    d=d
                    style=format!("fill:{color}")
                    class="segment"
                    class:dim=move || hovered.get().is_some_and(|(hm, hs)| hm != m || hs != s)
                    class:clickable=on_pick.is_some()
                    on:mouseenter=move |_| hovered.set(Some((m, s)))
                    on:click=move |_| {
                        if let Some(pick) = on_pick {
                            pick.run((m, s));
                        }
                    }
                />
            });
            let pct = if totals[m] > 0 { series[s].values[m] as f64 / totals[m] as f64 * 100.0 } else { 0.0 };
            let (name, value, month) = (series[s].name.clone(), series[s].values[m], t.month_label(&months[m]));
            let (left, top_pct) = ((x + bar_w / 2.0) / W * 100.0, top / H * 100.0);
            let color = series[s].color.clone();
            tooltips.push(move || {
                (hovered.get() == Some((m, s))).then(|| {
                    view! {
                        <div class="tooltip" style=format!("left:{left}%;top:{top_pct}%")>
                            <div class="tooltip-title">
                                <span class="swatch" style=format!("background:{color}")></span>
                                {name.clone()}
                            </div>
                            <div>{format!("{month}: {}", t.money(value))}</div>
                            <div class="muted">{fill(t.pct_of_month, &[("pct", &format!("{pct:.0}"))])}</div>
                        </div>
                    }
                })
            });
        }
        if totals[m] > 0 {
            labels.push(view! {
                <text class="total" x=x + bar_w / 2.0 y=y_of(totals[m] as f64) - 6.0 text-anchor="middle">
                    {t.money_whole(totals[m])}
                </text>
            });
        }
        labels.push(view! {
            <text class="tick" x=x + bar_w / 2.0 y=H - 8.0 text-anchor="middle">{t.month_label(&months[m])}</text>
        });
    }

    let legend = series
        .iter()
        .map(|s| {
            view! {
                <span class="legend-item">
                    <span class="swatch" style=format!("background:{}", s.color)></span>
                    {s.name.clone()}
                </span>
            }
        })
        .collect_view();

    view! {
        <div class="chart">
            <div class="legend">{legend}</div>
            <div class="chart-plot" on:mouseleave=move |_| hovered.set(None)>
                <svg viewBox=format!("0 0 {W} {H}") role="group" aria-label=t.chart_label>
                    {grid}
                    {focus}
                    {segments}
                    {labels}
                </svg>
                {tooltips}
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nice_scales() {
        assert_eq!(nice_scale(323_975.0, 4), (400_000.0, 100_000.0));
        assert_eq!(nice_scale(0.0, 4).0, 10_000.0);
    }
}
