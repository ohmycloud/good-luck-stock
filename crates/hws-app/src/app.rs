//! hws-app：Makepad GUI 入口。
//!
//! 架构（Elm 式）：
//! - 状态：`state::SNAPSHOT`（RwLock，后台写 / UI 读）
//! - 更新：tokio 后台加载 → `Cx::post_action(DataAction)` → handle_actions 里 redraw
//! - 视图：PortalList 驱动的四个只读页（Dashboard/信号/持仓/自选）
//!
//! M3 为只读展示；交互（确认信号/平仓等）在 M6。

use makepad_widgets::*;

use crate::state::{self, DataAction, SNAPSHOT};

app_main!(App);

// A 股配色：涨红跌绿
const UP_COLOR: &str = "#e5484d";
const DOWN_COLOR: &str = "#30a46c";

fn pct_color(v: f64) -> Vec4f {
    if v > 0.0 {
        vec4f(0.898, 0.283, 0.302, 1.0) // UP_COLOR
    } else if v < 0.0 {
        vec4f(0.188, 0.643, 0.424, 1.0) // DOWN_COLOR
    } else {
        vec4f(0.65, 0.65, 0.65, 1.0)
    }
}

script_mod! {
    use mod.prelude.widgets.*

    // ---- 通用小部件 ----

    let StatCard = RoundedView{
        width: Fill
        height: 88
        flow: Down
        padding: Inset{left: 16 top: 12 right: 16 bottom: 12}
        spacing: 6
        show_bg: true
        draw_bg.color: #1e1e2e
        draw_bg.border_radius: 8.0

        card_title := Label{
            text: "-"
            draw_text.color: #8888aa
            draw_text.text_style.font_size: 10
        }
        card_value := Label{
            text: "-"
            draw_text.color: #e0e0f0
            draw_text.text_style: theme.font_bold{font_size: 22}
        }
    }

    let TabButton = ButtonFlat{
        width: Fit
        height: 36
        padding: Inset{left: 18 right: 18 top: 8 bottom: 8}
        text: ""
        draw_text.color: #9999bb
        draw_text.text_style.font_size: 12
    }

    // ---- 页面 ----

    startup() do #(App::script_component(vm)){
        ui: Root{
            main_window := Window{
                window.inner_size: vec2(1280, 800)
                window.title: "高胜率 · AI 炒股工作台"
                body +: {
                    View{
                        width: Fill
                        height: Fill
                        flow: Down
                        show_bg: true
                        draw_bg.color: #141420

                        // 顶栏：标题 + Tab
                        View{
                            width: Fill
                            height: 52
                            flow: Right
                            align: Align{y: 0.5}
                            padding: Inset{left: 16 right: 16}
                            spacing: 4
                            show_bg: true
                            draw_bg.color: #1a1a2a

                            Label{
                                text: "高胜率"
                                draw_text.color: #e5484d
                                draw_text.text_style: theme.font_bold{font_size: 16}
                            }
                            View{ width: 24 height: Fit }

                            tab_dashboard := TabButton{ text: "总览" }
                            tab_signals := TabButton{ text: "信号" }
                            tab_positions := TabButton{ text: "持仓" }
                            tab_watchlist := TabButton{ text: "自选" }

                            View{ width: Fill height: Fit }
                            status_label := Label{
                                text: "加载中…"
                                draw_text.color: #666688
                                draw_text.text_style.font_size: 10
                            }
                        }

                        // 页面容器（Overlay 切换 visible）
                        pages := View{
                            width: Fill
                            height: Fill
                            flow: Overlay

                            // ---------- 总览页 ----------
                            page_dashboard := View{
                                width: Fill
                                height: Fill
                                flow: Down
                                padding: 16
                                spacing: 12

                                View{
                                    width: Fill
                                    height: Fit
                                    flow: Right
                                    spacing: 12
                                    stat_date := StatCard{}
                                    stat_signals := StatCard{}
                                    stat_positions := StatCard{}
                                    stat_winrate := StatCard{}
                                }

                                market_label := Label{
                                    text: ""
                                    draw_text.color: #aaaacc
                                    draw_text.text_style.font_size: 11
                                }

                                Label{
                                    text: "最近交易"
                                    draw_text.color: #ccccee
                                    draw_text.text_style: theme.font_bold{font_size: 13}
                                }
                                trades_list := #(TradesList::register_widget(vm)){
                                    width: Fill
                                    height: Fill

                                    list := PortalList{
                                        width: Fill
                                        height: Fill
                                        flow: Down

                                        Row := RoundedView{
                                            width: Fill
                                            height: 44
                                            flow: Right
                                            align: Align{y: 0.5}
                                            padding: Inset{left: 14 right: 14}
                                            margin: Inset{bottom: 4}
                                            show_bg: true
                                            draw_bg.color: #1b1b29
                                            draw_bg.border_radius: 6.0

                                            c_action := Label{ width: 52 text: "" draw_text.text_style: theme.font_bold{font_size: 11} }
                                            c_name := Label{ width: 170 text: "" draw_text.color: #d5d5ea draw_text.text_style.font_size: 11 }
                                            c_date := Label{ width: 110 text: "" draw_text.color: #777799 draw_text.text_style.font_size: 10 }
                                            c_price := Label{ width: 90 text: "" draw_text.color: #bbbbdd draw_text.text_style.font_size: 11 }
                                            c_weight := Label{ width: 80 text: "" draw_text.color: #9999bb draw_text.text_style.font_size: 10 }
                                            c_pnl := Label{ width: 90 text: "" draw_text.text_style: theme.font_bold{font_size: 11} }
                                            c_note := Label{ width: Fill text: "" draw_text.color: #666688 draw_text.text_style.font_size: 9 }
                                        }
                                    }
                                }
                            }

                            // ---------- 信号页 ----------
                            page_signals := View{
                                width: Fill
                                height: Fill
                                flow: Down
                                padding: 16
                                spacing: 8
                                visible: false

                                signals_header := Label{
                                    text: "信号"
                                    draw_text.color: #ccccee
                                    draw_text.text_style: theme.font_bold{font_size: 13}
                                }
                                signals_list := #(SignalsList::register_widget(vm)){
                                    width: Fill
                                    height: Fill

                                    list := PortalList{
                                        width: Fill
                                        height: Fill
                                        flow: Down

                                        Row := RoundedView{
                                            width: Fill
                                            height: 58
                                            flow: Right
                                            align: Align{y: 0.5}
                                            padding: Inset{left: 14 right: 14}
                                            margin: Inset{bottom: 4}
                                            show_bg: true
                                            draw_bg.color: #1b1b29
                                            draw_bg.border_radius: 6.0

                                            s_action := RoundedView{
                                                width: 64
                                                height: 26
                                                align: Center
                                                show_bg: true
                                                draw_bg.color: #333344
                                                draw_bg.border_radius: 5.0
                                                s_action_label := Label{ text: "" draw_text.color: #fff draw_text.text_style: theme.font_bold{font_size: 10} }
                                            }
                                            View{ width: 12 height: Fit }
                                            View{
                                                width: 180
                                                height: Fit
                                                flow: Down
                                                spacing: 2
                                                s_name := Label{ text: "" draw_text.color: #e0e0f0 draw_text.text_style: theme.font_bold{font_size: 12} }
                                                s_sector := Label{ text: "" draw_text.color: #777799 draw_text.text_style.font_size: 9 }
                                            }
                                            s_price := Label{ width: 90 text: "" draw_text.color: #bbbbdd draw_text.text_style.font_size: 11 }
                                            s_score := Label{ width: 110 text: "" draw_text.color: #d0a54a draw_text.text_style: theme.font_bold{font_size: 12} }
                                            s_experts := Label{ width: 130 text: "" draw_text.color: #9999bb draw_text.text_style.font_size: 10 }
                                            s_range := Label{ width: 170 text: "" draw_text.color: #8888aa draw_text.text_style.font_size: 10 }
                                            s_reason := Label{ width: Fill text: "" draw_text.color: #666688 draw_text.text_style.font_size: 9 }
                                        }
                                    }
                                }
                            }

                            // ---------- 持仓页 ----------
                            page_positions := View{
                                width: Fill
                                height: Fill
                                flow: Down
                                padding: 16
                                spacing: 8
                                visible: false

                                Label{
                                    text: "当前持仓"
                                    draw_text.color: #ccccee
                                    draw_text.text_style: theme.font_bold{font_size: 13}
                                }
                                positions_list := #(PositionsList::register_widget(vm)){
                                    width: Fill
                                    height: Fill

                                    list := PortalList{
                                        width: Fill
                                        height: Fill
                                        flow: Down

                                        Row := RoundedView{
                                            width: Fill
                                            height: 58
                                            flow: Right
                                            align: Align{y: 0.5}
                                            padding: Inset{left: 14 right: 14}
                                            margin: Inset{bottom: 4}
                                            show_bg: true
                                            draw_bg.color: #1b1b29
                                            draw_bg.border_radius: 6.0

                                            View{
                                                width: 180
                                                height: Fit
                                                flow: Down
                                                spacing: 2
                                                p_name := Label{ text: "" draw_text.color: #e0e0f0 draw_text.text_style: theme.font_bold{font_size: 12} }
                                                p_open := Label{ text: "" draw_text.color: #777799 draw_text.text_style.font_size: 9 }
                                            }
                                            p_cost := Label{ width: 100 text: "" draw_text.color: #9999bb draw_text.text_style.font_size: 11 }
                                            p_current := Label{ width: 100 text: "" draw_text.color: #bbbbdd draw_text.text_style.font_size: 11 }
                                            p_return := Label{ width: 100 text: "" draw_text.text_style: theme.font_bold{font_size: 12} }
                                            p_weight := Label{ width: 90 text: "" draw_text.color: #9999bb draw_text.text_style.font_size: 10 }
                                            p_days := Label{ width: 80 text: "" draw_text.color: #8888aa draw_text.text_style.font_size: 10 }
                                            p_stop := Label{ width: 140 text: "" draw_text.color: #777799 draw_text.text_style.font_size: 9 }
                                            p_action := Label{ width: Fill text: "" draw_text.color: #d0a54a draw_text.text_style.font_size: 10 }
                                        }
                                    }
                                }
                            }

                            // ---------- 自选页 ----------
                            page_watchlist := View{
                                width: Fill
                                height: Fill
                                flow: Right
                                padding: 16
                                spacing: 12
                                visible: false

                                View{
                                    width: 560
                                    height: Fill
                                    flow: Down
                                    spacing: 8

                                    watchlist_header := Label{
                                        text: "行情"
                                        draw_text.color: #ccccee
                                        draw_text.text_style: theme.font_bold{font_size: 13}
                                    }
                                    watch_list := #(WatchList::register_widget(vm)){
                                        width: Fill
                                        height: Fill

                                        list := PortalList{
                                            width: Fill
                                            height: Fill
                                            flow: Down

                                            Row := RoundedView{
                                                width: Fill
                                                height: 44
                                                flow: Right
                                                align: Align{y: 0.5}
                                                padding: Inset{left: 14 right: 14}
                                                margin: Inset{bottom: 4}
                                                cursor: MouseCursor.Hand
                                                show_bg: true
                                                draw_bg.color: #1b1b29
                                                draw_bg.border_radius: 6.0

                                                w_name := Label{ width: 150 text: "" draw_text.color: #e0e0f0 draw_text.text_style: theme.font_bold{font_size: 11} }
                                                w_code := Label{ width: 80 text: "" draw_text.color: #777799 draw_text.text_style.font_size: 10 }
                                                w_price := Label{ width: 90 text: "" draw_text.color: #bbbbdd draw_text.text_style.font_size: 11 }
                                                w_pct := Label{ width: 90 text: "" draw_text.text_style: theme.font_bold{font_size: 11} }
                                                w_industry := Label{ width: Fill text: "" draw_text.color: #666688 draw_text.text_style.font_size: 9 }
                                            }
                                        }
                                    }
                                }

                                // 右侧 K 线
                                View{
                                    width: Fill
                                    height: Fill
                                    flow: Down
                                    spacing: 8

                                    kline_title := Label{
                                        text: "点击左侧股票查看 K 线"
                                        draw_text.color: #ccccee
                                        draw_text.text_style: theme.font_bold{font_size: 13}
                                    }
                                    kline_chart := CandlestickChart{
                                        width: Fill
                                        height: Fill
                                        // A 股配色：涨红跌绿（覆盖默认的美股方向配色）
                                        candle_up_color: #e5484d
                                        candle_down_color: #30a46c
                                        bg_color: #141420
                                        grid_color: #22223a
                                        border_color: #2a2a44
                                        // ChartView 内置 draw_text 未配字体族（只设了颜色），
                                        // 不补会触发 "encountered empty font family" 警告且轴标签不渲染
                                        draw_text +: {
                                            text_style: theme.font_regular{font_size: 9}
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

// ============ 自定义列表 Widget（PortalList 驱动） ============

/// 最近交易列表。
#[derive(Script, ScriptHook, Widget)]
pub struct TradesList {
    #[deref]
    view: View,
}

impl Widget for TradesList {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let snap = SNAPSHOT.read().unwrap();
        while let Some(item) = self.view.draw_walk(cx, scope, walk).step() {
            if let Some(mut list) = item.as_portal_list().borrow_mut() {
                list.set_item_range(cx, 0, snap.trades.len());
                while let Some(item_id) = list.next_visible_item(cx) {
                    let Some(t) = snap.trades.get(item_id) else { continue };
                    let row = list.item(cx, item_id, id!(Row));
                    let (label, color) = match t.action {
                        hws_core::types::TradeAction::Buy => ("买入", pct_color(1.0)),
                        hws_core::types::TradeAction::Sell => ("卖出", pct_color(-1.0)),
                    };
                    let action = row.label(cx, ids!(c_action));
                    action.set_text(cx, label);
                    set_label_color(cx, &action, color);
                    row.label(cx, ids!(c_name)).set_text(cx, &format!("{} {}", t.name, t.code));
                    row.label(cx, ids!(c_date)).set_text(cx, &t.trade_date);
                    row.label(cx, ids!(c_price)).set_text(cx, &format!("{:.2}", t.price));
                    row.label(cx, ids!(c_weight)).set_text(cx, &format!("仓位 {:.0}%", t.weight * 100.0));
                    let pnl = row.label(cx, ids!(c_pnl));
                    match t.pnl_percent {
                        Some(p) => {
                            pnl.set_text(cx, &format!("{p:+.2}%"));
                            set_label_color(cx, &pnl, pct_color(p));
                        }
                        None => pnl.set_text(cx, "-"),
                    }
                    row.label(cx, ids!(c_note))
                        .set_text(cx, t.note.as_deref().unwrap_or(""));
                    row.draw_all_unscoped(cx);
                }
            }
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
    }
}

/// 信号列表。
#[derive(Script, ScriptHook, Widget)]
pub struct SignalsList {
    #[deref]
    view: View,
}

fn action_style(action: hws_core::types::SignalAction) -> (&'static str, &'static str) {
    use hws_core::types::SignalAction::*;
    match action {
        StrongBuy => ("强买", "#c1373d"),
        Buy => ("买入", "#e5484d"),
        Watch => ("观望", "#d0a54a"),
        Sell => ("卖出", "#30a46c"),
        Hold => ("持有", "#5a7de0"),
        None => ("无", "#555566"),
    }
}

impl Widget for SignalsList {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let snap = SNAPSHOT.read().unwrap();
        while let Some(item) = self.view.draw_walk(cx, scope, walk).step() {
            if let Some(mut list) = item.as_portal_list().borrow_mut() {
                list.set_item_range(cx, 0, snap.signals.len());
                while let Some(item_id) = list.next_visible_item(cx) {
                    let Some(s) = snap.signals.get(item_id) else { continue };
                    let row = list.item(cx, item_id, id!(Row));
                    let (label, color) = action_style(s.action);
                    let badge = row.label(cx, ids!(s_action_label));
                    badge.set_text(cx, label);
                    set_label_color(cx, &badge, hex_to_vec4(color));
                    row.label(cx, ids!(s_name)).set_text(cx, &format!("{} {}", s.name, s.code));
                    row.label(cx, ids!(s_sector)).set_text(cx, &s.sector);
                    row.label(cx, ids!(s_price)).set_text(cx, &format!("{:.2}", s.latest_price));
                    row.label(cx, ids!(s_score))
                        .set_text(cx, &format!("综合 {:.1}", s.final_score));
                    row.label(cx, ids!(s_experts)).set_text(
                        cx,
                        &format!(
                            "专家 {}↑ {}↓ {}−",
                            s.expert.bullish_count, s.expert.bearish_count, s.expert.neutral_count
                        ),
                    );
                    row.label(cx, ids!(s_range)).set_text(
                        cx,
                        &format!(
                            "建议 {:.2}-{:.2} 止损 {:.2}",
                            s.suggested_price_range.min, s.suggested_price_range.max, s.stop_loss_price
                        ),
                    );
                    row.label(cx, ids!(s_reason))
                        .set_text(cx, s.reasoning.first().map(String::as_str).unwrap_or(""));
                    row.draw_all_unscoped(cx);
                }
            }
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
    }
}

/// 持仓列表。
#[derive(Script, ScriptHook, Widget)]
pub struct PositionsList {
    #[deref]
    view: View,
}

impl Widget for PositionsList {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let snap = SNAPSHOT.read().unwrap();
        while let Some(item) = self.view.draw_walk(cx, scope, walk).step() {
            if let Some(mut list) = item.as_portal_list().borrow_mut() {
                list.set_item_range(cx, 0, snap.positions.len());
                while let Some(item_id) = list.next_visible_item(cx) {
                    let Some(p) = snap.positions.get(item_id) else { continue };
                    let row = list.item(cx, item_id, id!(Row));
                    row.label(cx, ids!(p_name)).set_text(cx, &format!("{} {}", p.name, p.code));
                    row.label(cx, ids!(p_open)).set_text(cx, &format!("开仓 {}", p.open_date));
                    row.label(cx, ids!(p_cost)).set_text(cx, &format!("成本 {:.2}", p.cost_price));
                    row.label(cx, ids!(p_current)).set_text(cx, &format!("现价 {:.2}", p.current_price));
                    let ret = row.label(cx, ids!(p_return));
                    ret.set_text(cx, &format!("{:+.2}%", p.return_percent));
                    set_label_color(cx, &ret, pct_color(p.return_percent));
                    row.label(cx, ids!(p_weight)).set_text(cx, &format!("仓位 {:.0}%", p.weight * 100.0));
                    row.label(cx, ids!(p_days)).set_text(cx, &format!("{} 天", p.holding_days as i64));
                    row.label(cx, ids!(p_stop)).set_text(
                        cx,
                        &format!("止损 {:.2} 止盈 {:.2}", p.stop_loss_price, p.take_profit_price1),
                    );
                    row.label(cx, ids!(p_action)).set_text(cx, &p.action_reason);
                    row.draw_all_unscoped(cx);
                }
            }
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
    }
}

/// 自选/行情列表（可点击行 → 加载 K 线）。
#[derive(Script, ScriptHook, Widget)]
pub struct WatchList {
    #[deref]
    view: View,
}

impl Widget for WatchList {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let snap = SNAPSHOT.read().unwrap();
        while let Some(item) = self.view.draw_walk(cx, scope, walk).step() {
            if let Some(mut list) = item.as_portal_list().borrow_mut() {
                list.set_item_range(cx, 0, snap.watch_rows.len());
                while let Some(item_id) = list.next_visible_item(cx) {
                    let Some(w) = snap.watch_rows.get(item_id) else { continue };
                    let row = list.item(cx, item_id, id!(Row));
                    row.label(cx, ids!(w_name)).set_text(cx, &w.name);
                    row.label(cx, ids!(w_code)).set_text(cx, &w.code);
                    row.label(cx, ids!(w_price)).set_text(cx, &format!("{:.2}", w.latest_price));
                    let pct = row.label(cx, ids!(w_pct));
                    pct.set_text(cx, &format!("{:+.2}%", w.change_percent));
                    set_label_color(cx, &pct, pct_color(w.change_percent));
                    row.label(cx, ids!(w_industry)).set_text(cx, &w.industry);
                    row.draw_all_unscoped(cx);
                }
            }
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
    }
}

/// 直接改 Label 的文字颜色（Makepad 2.0 字段为 pub，无 apply_over）。
fn set_label_color(cx: &mut Cx, label: &LabelRef, color: Vec4f) {
    if let Some(mut inner) = label.borrow_mut() {
        inner.draw_text.color = color;
        inner.draw_text.redraw(cx);
    }
}


fn hex_to_vec4(hex: &str) -> Vec4f {
    let h = hex.trim_start_matches('#');
    let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(0) as f32 / 255.0;
    let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(0) as f32 / 255.0;
    let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(0) as f32 / 255.0;
    vec4f(r, g, b, 1.0)
}

// ============ App ============

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Dashboard,
    Signals,
    Positions,
    Watchlist,
}

#[derive(Script, ScriptHook)]
pub struct App {
    #[live]
    ui: WidgetRef,
    #[rust]
    tokio_rt: Option<tokio::runtime::Runtime>,
    #[rust]
    repo: Option<std::sync::Arc<hws_store::repo::Repo>>,
    #[rust(Tab::Dashboard)]
    active_tab: Tab,
}

impl App {
    fn switch_tab(&mut self, cx: &mut Cx, tab: Tab) {
        self.active_tab = tab;
        for (t, id) in [
            (Tab::Dashboard, ids!(page_dashboard)),
            (Tab::Signals, ids!(page_signals)),
            (Tab::Positions, ids!(page_positions)),
            (Tab::Watchlist, ids!(page_watchlist)),
        ] {
            self.ui.view(cx, id).set_visible(cx, t == tab);
        }
        self.ui.redraw(cx);
    }

    /// 快照就绪后填充静态文案（统计卡、标题、状态栏）。
    fn apply_snapshot_labels(&mut self, cx: &mut Cx) {
        let snap = SNAPSHOT.read().unwrap();
        let set_card = |ui: &WidgetRef, cx: &mut Cx, card: &[LiveId], title: &str, value: &str| {
            let v = ui.view(cx, card);
            v.label(cx, ids!(card_title)).set_text(cx, title);
            v.label(cx, ids!(card_value)).set_text(cx, value);
        };
        set_card(&self.ui, cx, ids!(stat_date), "最新信号日", &snap.stats.trade_date);
        set_card(
            &self.ui, cx, ids!(stat_signals),
            "信号 / 买入",
            &format!("{} / {}", snap.stats.signal_count, snap.stats.buy_signal_count),
        );
        set_card(
            &self.ui, cx, ids!(stat_positions),
            "持仓 / 总仓位",
            &format!("{} / {:.0}%", snap.stats.open_positions, snap.stats.total_weight * 100.0),
        );
        set_card(
            &self.ui, cx, ids!(stat_winrate),
            "胜率 / 累计盈亏",
            &format!("{:.0}% / {:+.1}%", snap.stats.win_rate * 100.0, snap.stats.cumulative_pnl),
        );

        if let Some(m) = &snap.market_state {
            self.ui.label(cx, ids!(market_label)).set_text(
                cx,
                &format!(
                    "市场状态（{}）：趋势 {:?} · 波动 {:?} · 流动性 {:?} · 情绪 {:?} · 中证500 20日 {:+.2}% · 上涨占比 {:.0}%",
                    m.as_of_date, m.trend, m.volatility, m.liquidity, m.sentiment,
                    m.csi500_return20d, m.rising_ratio * 100.0
                ),
            );
        }
        self.ui.label(cx, ids!(signals_header)).set_text(
            cx,
            &format!("{} 信号（{} 条，按综合分降序）", snap.stats.trade_date, snap.signals.len()),
        );
        self.ui.label(cx, ids!(watchlist_header)).set_text(
            cx,
            &format!("行情（{} 条 · {}）", snap.watch_rows.len(), snap.quote_fetched_at),
        );
        self.ui.label(cx, ids!(status_label)).set_text(
            cx,
            &format!("v{} · 数据已加载", hws_core::APP_VERSION),
        );
    }

    fn load_kline_for(&mut self, code: String, name: String) {
        let (Some(rt), Some(repo)) = (&self.tokio_rt, &self.repo) else { return };
        let repo = repo.clone();
        rt.spawn(async move {
            match state::load_kline(&repo, &code).await {
                Ok(points) if !points.is_empty() => {
                    SNAPSHOT.write().unwrap().kline = Some((format!("{name} {code}"), points));
                    Cx::post_action(DataAction::KlineReady);
                }
                _ => {}
            }
        });
    }
}

impl MatchEvent for App {
    fn handle_startup(&mut self, cx: &mut Cx) {
        // 数据库路径：工作目录 data/hws.db（M1 导入的库）
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let repo = rt.block_on(async {
            let pool = hws_store::open_db(std::path::Path::new("data/hws.db")).await?;
            anyhow::Ok(std::sync::Arc::new(hws_store::repo::Repo::new(pool)))
        });
        match repo {
            Ok(repo) => {
                let bg_repo = repo.clone();
                rt.spawn(async move {
                    match state::load_snapshot(&bg_repo).await {
                        Ok(snap) => {
                            *SNAPSHOT.write().unwrap() = snap;
                            Cx::post_action(DataAction::SnapshotReady);
                        }
                        Err(e) => {
                            let mut s = SNAPSHOT.write().unwrap();
                            s.load_error = Some(format!("{e:#}"));
                            Cx::post_action(DataAction::LoadFailed);
                        }
                    }
                });
                self.repo = Some(repo);
            }
            Err(e) => {
                self.ui
                    .label(cx, ids!(status_label))
                    .set_text(cx, &format!("打开数据库失败: {e}"));
            }
        }
        self.tokio_rt = Some(rt);
    }

    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        // 后台数据通知
        for action in actions {
            if let Some(data_action) = action.downcast_ref::<DataAction>() {
                match data_action {
                    DataAction::SnapshotReady => {
                        self.apply_snapshot_labels(cx);
                        cx.redraw_all();
                    }
                    DataAction::KlineReady => {
                        let snap = SNAPSHOT.read().unwrap();
                        if let Some((title, points)) = &snap.kline {
                            self.ui
                                .label(cx, ids!(kline_title))
                                .set_text(cx, &format!("{title} · 日K {} 根", points.len()));
                            let candles: Vec<Candle> = points
                                .iter()
                                .enumerate()
                                .map(|(i, k)| Candle {
                                    time: i as f64,
                                    open: k.open,
                                    high: k.high,
                                    low: k.low,
                                    close: k.close,
                                    volume: k.volume,
                                })
                                .collect();
                            if let Some(mut chart) = self
                                .ui
                                .widget(cx, ids!(kline_chart))
                                .borrow_mut::<CandlestickChart>()
                            {
                                chart.set_data(candles);
                            }
                        }
                        cx.redraw_all();
                    }
                    DataAction::LoadFailed => {
                        let msg = SNAPSHOT
                            .read()
                            .unwrap()
                            .load_error
                            .clone()
                            .unwrap_or_default();
                        self.ui
                            .label(cx, ids!(status_label))
                            .set_text(cx, &format!("加载失败: {msg}"));
                    }
                }
            }
        }

        // Tab 切换
        if self.ui.button(cx, ids!(tab_dashboard)).clicked(actions) {
            self.switch_tab(cx, Tab::Dashboard);
        }
        if self.ui.button(cx, ids!(tab_signals)).clicked(actions) {
            self.switch_tab(cx, Tab::Signals);
        }
        if self.ui.button(cx, ids!(tab_positions)).clicked(actions) {
            self.switch_tab(cx, Tab::Positions);
        }
        if self.ui.button(cx, ids!(tab_watchlist)).clicked(actions) {
            self.switch_tab(cx, Tab::Watchlist);
        }

        // 自选页点击行 → 加载 K 线
        let watch_list = self.ui.widget(cx, ids!(watch_list));
        let list = watch_list.portal_list(cx, ids!(list));
        for (item_id, item) in list.items_with_actions(actions) {
            if item.as_view().finger_up(actions).is_some() {
                let target = {
                    let snap = SNAPSHOT.read().unwrap();
                    snap.watch_rows.get(item_id).map(|w| (w.code.clone(), w.name.clone()))
                };
                if let Some((code, name)) = target {
                    self.load_kline_for(code, name);
                }
            }
        }
    }
}

impl AppMain for App {
    fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
        crate::makepad_widgets::script_mod(vm);
        self::script_mod(vm)
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        self.match_event(cx, event);
        self.ui.handle_event(cx, event, &mut Scope::empty());
    }
}
