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
                            tab_review := TabButton{ text: "复盘" }

                            View{ width: Fill height: Fit }
                            status_label := Label{
                                text: "加载中…"
                                draw_text.color: #666688
                                draw_text.text_style.font_size: 10
                            }
                            View{ width: 12 height: Fit }
                            settings_button := ButtonFlat{
                                width: 36
                                height: 36
                                text: "⚙"
                                draw_text.color: #9999bb
                                draw_text.text_style.font_size: 16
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

                                notice_label := Label{
                                    text: ""
                                    draw_text.color: #d0a54a
                                    draw_text.text_style.font_size: 10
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
                                            s_confirm := ButtonFlat{ width: Fit text: "确认" draw_text.color: #7d9de0 draw_text.text_style.font_size: 10 }
                                            s_reject := ButtonFlat{ width: Fit text: "拒绝" draw_text.color: #b05050 draw_text.text_style.font_size: 10 }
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
                                            p_reduce := ButtonFlat{ width: Fit text: "减半" draw_text.color: #d0a54a draw_text.text_style.font_size: 10 }
                                            p_close := ButtonFlat{ width: Fit text: "平仓" draw_text.color: #b05050 draw_text.text_style.font_size: 10 }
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
                                    kline_chart := #(crate::kline::KlineChart::register_widget(vm)){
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

                            // ---------- 复盘页 ----------
                            page_review := View{
                                width: Fill
                                height: Fill
                                flow: Right
                                padding: 16
                                spacing: 12
                                visible: false

                                // 左：复盘记录 + 周月报
                                View{
                                    width: Fill
                                    height: Fill
                                    flow: Down
                                    spacing: 8

                                    review_equity := Label{
                                        text: ""
                                        draw_text.color: #aaaacc
                                        draw_text.text_style.font_size: 11
                                    }
                                    Label{
                                        text: "记忆复盘（卖出复盘记录）"
                                        draw_text.color: #ccccee
                                        draw_text.text_style: theme.font_bold{font_size: 13}
                                    }
                                    reviews_list := #(ReviewsList::register_widget(vm)){
                                        width: Fill
                                        height: Fill

                                        list := PortalList{
                                            width: Fill
                                            height: Fill
                                            flow: Down

                                            Row := RoundedView{
                                                width: Fill
                                                height: Fit
                                                flow: Down
                                                padding: Inset{left: 14 top: 8 right: 14 bottom: 8}
                                                margin: Inset{bottom: 4}
                                                spacing: 3
                                                show_bg: true
                                                draw_bg.color: #1b1b29
                                                draw_bg.border_radius: 6.0

                                                View{
                                                    width: Fill
                                                    height: Fit
                                                    flow: Right
                                                    align: Align{y: 0.5}
                                                    r_name := Label{ width: 170 text: "" draw_text.color: #e0e0f0 draw_text.text_style: theme.font_bold{font_size: 12} }
                                                    r_pnl := Label{ width: 90 text: "" draw_text.text_style: theme.font_bold{font_size: 12} }
                                                    r_dates := Label{ width: Fill text: "" draw_text.color: #777799 draw_text.text_style.font_size: 9 }
                                                }
                                                r_reason := Label{ width: Fill text: "" draw_text.color: #9999bb draw_text.text_style.font_size: 10 }
                                                r_dims := Label{ width: Fill text: "" draw_text.color: #8888aa draw_text.text_style.font_size: 9 }
                                                r_lessons := Label{ width: Fill text: "" draw_text.color: #d0a54a draw_text.text_style.font_size: 9 }
                                            }

                                            Empty := View{
                                                width: Fill
                                                height: 60
                                                align: Center
                                                Label{
                                                    text: "暂无复盘记录。平仓后自动生成卖出复盘。"
                                                    draw_text.color: #666688
                                                    draw_text.text_style.font_size: 11
                                                }
                                            }
                                        }
                                    }
                                }

                                // 右：专家表现 + 周月报
                                View{
                                    width: 460
                                    height: Fill
                                    flow: Down
                                    spacing: 8

                                    Label{
                                        text: "专家表现（按胜率降序）"
                                        draw_text.color: #ccccee
                                        draw_text.text_style: theme.font_bold{font_size: 13}
                                    }
                                    experts_list := #(ExpertsList::register_widget(vm)){
                                        width: Fill
                                        height: Fill

                                        list := PortalList{
                                            width: Fill
                                            height: Fill
                                            flow: Down

                                            Row := RoundedView{
                                                width: Fill
                                                height: 40
                                                flow: Right
                                                align: Align{y: 0.5}
                                                padding: Inset{left: 12 right: 12}
                                                margin: Inset{bottom: 4}
                                                show_bg: true
                                                draw_bg.color: #1b1b29
                                                draw_bg.border_radius: 6.0

                                                e_name := Label{ width: 150 text: "" draw_text.color: #d5d5ea draw_text.text_style.font_size: 11 }
                                                e_winrate := Label{ width: 80 text: "" draw_text.text_style: theme.font_bold{font_size: 11} }
                                                e_count := Label{ width: 70 text: "" draw_text.color: #9999bb draw_text.text_style.font_size: 10 }
                                                e_streak := Label{ width: Fill text: "" draw_text.color: #777799 draw_text.text_style.font_size: 9 }
                                            }

                                            Empty := View{
                                                width: Fill
                                                height: 60
                                                align: Center
                                                Label{
                                                    text: "暂无专家表现数据。LLM 投票 + 盘后结算后生成。"
                                                    draw_text.color: #666688
                                                    draw_text.text_style.font_size: 11
                                                }
                                            }
                                        }
                                    }

                                    Label{
                                        text: "周 / 月表现"
                                        draw_text.color: #ccccee
                                        draw_text.text_style: theme.font_bold{font_size: 13}
                                    }
                                    periods_list := #(PeriodsList::register_widget(vm)){
                                        width: Fill
                                        height: 220

                                        list := PortalList{
                                            width: Fill
                                            height: Fill
                                            flow: Down

                                            Row := RoundedView{
                                                width: Fill
                                                height: 36
                                                flow: Right
                                                align: Align{y: 0.5}
                                                padding: Inset{left: 12 right: 12}
                                                margin: Inset{bottom: 4}
                                                show_bg: true
                                                draw_bg.color: #1b1b29
                                                draw_bg.border_radius: 6.0

                                                pd_label := Label{ width: 110 text: "" draw_text.color: #d5d5ea draw_text.text_style: theme.font_bold{font_size: 11} }
                                                pd_return := Label{ width: 90 text: "" draw_text.text_style: theme.font_bold{font_size: 11} }
                                                pd_detail := Label{ width: Fill text: "" draw_text.color: #9999bb draw_text.text_style.font_size: 9 }
                                            }
                                        }
                                    }
                                }
                            }

                            // ---------- 设置页 ----------
                            page_settings := View{
                                width: Fill
                                height: Fill
                                flow: Right
                                visible: false

                                // 左栏：提供商列表
                                View{
                                    width: 260
                                    height: Fill
                                    flow: Down
                                    padding: 16
                                    spacing: 8
                                    show_bg: true
                                    draw_bg.color: #17172a

                                    Label{
                                        text: "模型提供商"
                                        draw_text.color: #ccccee
                                        draw_text.text_style: theme.font_bold{font_size: 13}
                                    }
                                    provider_list := #(ProviderList::register_widget(vm)){
                                        width: Fill
                                        height: Fill

                                        list := PortalList{
                                            width: Fill
                                            height: Fill
                                            flow: Down

                                            Row := RoundedView{
                                                width: Fill
                                                height: 40
                                                flow: Right
                                                align: Align{y: 0.5}
                                                padding: Inset{left: 12 right: 12}
                                                margin: Inset{bottom: 4}
                                                cursor: MouseCursor.Hand
                                                show_bg: true
                                                draw_bg.color: #1b1b29
                                                draw_bg.border_radius: 6.0

                                                pv_name := Label{ width: Fill text: "" draw_text.color: #d5d5ea draw_text.text_style: theme.font_bold{font_size: 12} }
                                                pv_dot := Label{ width: Fit text: "●" draw_text.text_style.font_size: 10 }
                                            }
                                        }
                                    }
                                }

                                // 右栏：选中提供商详情
                                ScrollYView{
                                    width: Fill
                                    height: Fill
                                    flow: Down
                                    padding: 24
                                    spacing: 14

                                    View{
                                        width: Fill
                                        height: Fit
                                        flow: Right
                                        align: Align{y: 0.5}
                                        sp_title := Label{
                                            text: "选择左侧提供商"
                                            draw_text.color: #e0e0f0
                                            draw_text.text_style: theme.font_bold{font_size: 17}
                                        }
                                        View{ width: Fill height: Fit }
                                        sp_enabled := Toggle{
                                            text: "启用"
                                            // 开启态高亮：背景胶囊转绿、滑块纯白（默认主题灰不显眼）
                                            draw_bg +: {
                                                color_active: #30a46c
                                                mark_color_active: #ffffff
                                                mark_color_active_hover: #ffffff
                                            }
                                        }
                                    }

                                    Label{
                                        text: "API Key"
                                        draw_text.color: #ccccee
                                        draw_text.text_style: theme.font_bold{font_size: 12}
                                    }
                                    sp_api_key := TextInput{
                                        width: Fill
                                        height: Fit
                                        is_password: true
                                        empty_text: "输入 API Key…"
                                    }

                                    Label{
                                        text: "Base URL"
                                        draw_text.color: #ccccee
                                        draw_text.text_style: theme.font_bold{font_size: 12}
                                    }
                                    sp_base_url := TextInput{
                                        width: Fill
                                        height: Fit
                                        empty_text: "https://…"
                                    }

                                    View{
                                        width: Fill
                                        height: Fit
                                        flow: Right
                                        align: Align{y: 0.5}
                                        Label{
                                            text: "模型"
                                            draw_text.color: #ccccee
                                            draw_text.text_style: theme.font_bold{font_size: 12}
                                        }
                                        View{ width: Fill height: Fit }
                                        sp_model_input := TextInput{
                                            width: 260
                                            height: Fit
                                            empty_text: "模型名（如 deepseek-chat）"
                                        }
                                        View{ width: 8 height: Fit }
                                        sp_add_model := ButtonFlat{ text: "＋ 添加" draw_text.color: #aabbee }
                                    }

                                    model_list := #(ModelList::register_widget(vm)){
                                        width: Fill
                                        height: 220

                                        list := PortalList{
                                            width: Fill
                                            height: Fill
                                            flow: Down

                                            Row := RoundedView{
                                                width: Fill
                                                height: 38
                                                flow: Right
                                                align: Align{y: 0.5}
                                                padding: Inset{left: 12 right: 6}
                                                margin: Inset{bottom: 4}
                                                show_bg: true
                                                draw_bg.color: #1b1b29
                                                draw_bg.border_radius: 6.0

                                                mv_name := Label{ width: Fill text: "" draw_text.color: #d5d5ea draw_text.text_style.font_size: 11 }
                                                mv_test := ButtonFlat{ width: Fit text: "测试" draw_text.color: #7d9de0 draw_text.text_style.font_size: 10 }
                                                mv_delete := ButtonFlat{ width: Fit text: "删除" draw_text.color: #b05050 draw_text.text_style.font_size: 10 }
                                            }

                                            Empty := View{
                                                width: Fill
                                                height: 60
                                                align: Center
                                                Label{
                                                    text: "未配置模型。输入模型名后点击\"添加\"。"
                                                    draw_text.color: #666688
                                                    draw_text.text_style.font_size: 11
                                                }
                                            }
                                        }
                                    }

                                    View{
                                        width: Fill
                                        height: Fit
                                        flow: Right
                                        spacing: 10
                                        sp_save := Button{ text: "保存配置" }
                                        sp_status := Label{
                                            text: ""
                                            draw_text.color: #8888aa
                                            draw_text.text_style.font_size: 10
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

/// 提供商列表（设置页左栏）。
#[derive(Script, ScriptHook, Widget)]
pub struct ProviderList {
    #[deref]
    view: View,
}

impl Widget for ProviderList {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let settings = crate::state::SETTINGS.read().unwrap();
        let providers = settings.config.as_ref().map(|c| c.providers.as_slice()).unwrap_or(&[]);
        while let Some(item) = self.view.draw_walk(cx, scope, walk).step() {
            if let Some(mut list) = item.as_portal_list().borrow_mut() {
                list.set_item_range(cx, 0, providers.len());
                while let Some(item_id) = list.next_visible_item(cx) {
                    let Some(p) = providers.get(item_id) else { continue };
                    let row = list.item(cx, item_id, id!(Row));
                    let selected = settings.selected_provider.as_deref() == Some(p.id.as_str());
                    let name = row.label(cx, ids!(pv_name));
                    name.set_text(cx, &p.name);
                    set_label_color(
                        cx,
                        &name,
                        if selected { hex_to_vec4("#ffffff") } else { hex_to_vec4("#d5d5ea") },
                    );
                    // 状态点：绿=已启用且有 key，红=未配置
                    let dot = row.label(cx, ids!(pv_dot));
                    let ready = p.enabled && !p.api_key.is_empty();
                    set_label_color(
                        cx,
                        &dot,
                        if ready { hex_to_vec4("#30a46c") } else { hex_to_vec4("#e5484d") },
                    );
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

/// 模型列表（设置页右栏；行内测试/删除按钮）。
#[derive(Script, ScriptHook, Widget)]
pub struct ModelList {
    #[deref]
    view: View,
}

impl Widget for ModelList {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let settings = crate::state::SETTINGS.read().unwrap();
        let models: Vec<String> = settings
            .config
            .as_ref()
            .zip(settings.selected_provider.as_ref())
            .and_then(|(c, id)| c.providers.iter().find(|p| &p.id == id))
            .map(|p| p.models.clone())
            .unwrap_or_default();
        while let Some(item) = self.view.draw_walk(cx, scope, walk).step() {
            if let Some(mut list) = item.as_portal_list().borrow_mut() {
                if models.is_empty() {
                    list.set_item_range(cx, 0, 1);
                    while let Some(item_id) = list.next_visible_item(cx) {
                        // PortalList 会继续给出填充视口的行号，空态只画第一行
                        if item_id > 0 {
                            continue;
                        }
                        let row = list.item(cx, item_id, id!(Empty));
                        row.draw_all_unscoped(cx);
                    }
                } else {
                    list.set_item_range(cx, 0, models.len());
                    while let Some(item_id) = list.next_visible_item(cx) {
                        let Some(model) = models.get(item_id) else { continue };
                        let row = list.item(cx, item_id, id!(Row));
                        row.label(cx, ids!(mv_name)).set_text(cx, model);
                        row.draw_all_unscoped(cx);
                    }
                }
            }
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
    }
}

/// 复盘记录列表。
#[derive(Script, ScriptHook, Widget)]
pub struct ReviewsList {
    #[deref]
    view: View,
}

impl Widget for ReviewsList {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let snap = SNAPSHOT.read().unwrap();
        while let Some(item) = self.view.draw_walk(cx, scope, walk).step() {
            if let Some(mut list) = item.as_portal_list().borrow_mut() {
                if snap.reviews.is_empty() {
                    list.set_item_range(cx, 0, 1);
                    while let Some(item_id) = list.next_visible_item(cx) {
                        if item_id > 0 {
                            continue;
                        }
                        list.item(cx, item_id, id!(Empty)).draw_all_unscoped(cx);
                    }
                } else {
                    list.set_item_range(cx, 0, snap.reviews.len());
                    while let Some(item_id) = list.next_visible_item(cx) {
                        let Some(r) = snap.reviews.get(item_id) else { continue };
                        let row = list.item(cx, item_id, id!(Row));
                        row.label(cx, ids!(r_name))
                            .set_text(cx, &format!("{} {}", r.name, r.code));
                        let pnl = row.label(cx, ids!(r_pnl));
                        pnl.set_text(cx, &format!("{:+.2}%", r.pnl_percent));
                        set_label_color(cx, &pnl, pct_color(r.pnl_percent));
                        row.label(cx, ids!(r_dates)).set_text(
                            cx,
                            &format!(
                                "买 {} {:.2} → 卖 {:.2} · 持有 {} 天",
                                &r.buy_date[..10.min(r.buy_date.len())],
                                r.buy_price,
                                r.sell_price,
                                r.holding_days as i64
                            ),
                        );
                        row.label(cx, ids!(r_reason)).set_text(cx, &r.sell_reason);
                        if let Some(dims) = &r.dimension_analysis {
                            row.label(cx, ids!(r_dims)).set_text(
                                cx,
                                &format!(
                                    "四维: 专家{} · {} · {} · {}",
                                    if dims.expert.correct { "✓" } else { "✗" },
                                    dims.technical.note,
                                    dims.quant.note,
                                    dims.execution.note
                                ),
                            );
                        } else {
                            row.label(cx, ids!(r_dims)).set_text(cx, "");
                        }
                        row.label(cx, ids!(r_lessons))
                            .set_text(cx, &r.lessons_learned.join("；"));
                        row.draw_all_unscoped(cx);
                    }
                }
            }
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
    }
}

/// 专家表现列表。
#[derive(Script, ScriptHook, Widget)]
pub struct ExpertsList {
    #[deref]
    view: View,
}

impl Widget for ExpertsList {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let snap = SNAPSHOT.read().unwrap();
        while let Some(item) = self.view.draw_walk(cx, scope, walk).step() {
            if let Some(mut list) = item.as_portal_list().borrow_mut() {
                if snap.expert_performance.is_empty() {
                    list.set_item_range(cx, 0, 1);
                    while let Some(item_id) = list.next_visible_item(cx) {
                        if item_id > 0 {
                            continue;
                        }
                        list.item(cx, item_id, id!(Empty)).draw_all_unscoped(cx);
                    }
                } else {
                    list.set_item_range(cx, 0, snap.expert_performance.len());
                    while let Some(item_id) = list.next_visible_item(cx) {
                        let Some(e) = snap.expert_performance.get(item_id) else { continue };
                        let row = list.item(cx, item_id, id!(Row));
                        row.label(cx, ids!(e_name)).set_text(cx, &e.expert_name);
                        let winrate = row.label(cx, ids!(e_winrate));
                        winrate.set_text(cx, &format!("{:.0}%", e.win_rate * 100.0));
                        set_label_color(
                            cx,
                            &winrate,
                            pct_color(e.win_rate - 0.5), // >50% 红（好），<50% 绿
                        );
                        row.label(cx, ids!(e_count))
                            .set_text(cx, &format!("{} 次", e.prediction_count));
                        let profile = hws_core::memory::build_expert_profile(e);
                        row.label(cx, ids!(e_streak)).set_text(cx, &profile.recent_streak);
                        row.draw_all_unscoped(cx);
                    }
                }
            }
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
    }
}

/// 周/月表现列表（周在前，月在后）。
#[derive(Script, ScriptHook, Widget)]
pub struct PeriodsList {
    #[deref]
    view: View,
}

impl Widget for PeriodsList {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let snap = SNAPSHOT.read().unwrap();
        let total = snap.weekly.len() + snap.monthly.len();
        while let Some(item) = self.view.draw_walk(cx, scope, walk).step() {
            if let Some(mut list) = item.as_portal_list().borrow_mut() {
                list.set_item_range(cx, 0, total);
                while let Some(item_id) = list.next_visible_item(cx) {
                    let row = list.item(cx, item_id, id!(Row));
                    let (label, ret, detail) = if item_id < snap.weekly.len() {
                        let w = &snap.weekly[item_id];
                        (
                            w.week_label.clone(),
                            w.weekly_return,
                            format!(
                                "{} 笔 · 胜率 {:.0}% · 累计 {:+.2}% · 回撤 {:.2}%",
                                w.trade_count,
                                w.win_rate * 100.0,
                                w.cumulative_return,
                                w.max_drawdown
                            ),
                        )
                    } else {
                        let Some(m) = snap.monthly.get(item_id - snap.weekly.len()) else {
                            continue;
                        };
                        (
                            m.month_label.clone(),
                            m.monthly_return,
                            format!(
                                "{} 笔 · 胜率 {:.0}% · 累计 {:+.2}% · 回撤 {:.2}%",
                                m.trade_count,
                                m.win_rate * 100.0,
                                m.cumulative_return,
                                m.max_drawdown
                            ),
                        )
                    };
                    row.label(cx, ids!(pd_label)).set_text(cx, &label);
                    let ret_label = row.label(cx, ids!(pd_return));
                    ret_label.set_text(cx, &format!("{ret:+.2}%"));
                    set_label_color(cx, &ret_label, pct_color(ret));
                    row.label(cx, ids!(pd_detail)).set_text(cx, &detail);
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
    Review,
    Settings,
}

#[derive(Script, ScriptHook)]
pub struct App {
    #[live]
    ui: WidgetRef,
    #[rust]
    tokio_rt: Option<tokio::runtime::Runtime>,
    #[rust]
    repo: Option<std::sync::Arc<hws_store::repo::Repo>>,
    #[rust]
    engine_tx: Option<tokio::sync::mpsc::UnboundedSender<hws_engine::EngineCommand>>,
    #[rust(Tab::Dashboard)]
    active_tab: Tab,
}

impl App {
    fn send_engine(&self, command: hws_engine::EngineCommand) {
        if let Some(tx) = &self.engine_tx {
            let _ = tx.send(command);
        }
    }

    /// 后台重载快照（交易指令成功后刷新 UI 数据）。
    fn reload_snapshot(&self) {
        let (Some(rt), Some(repo)) = (&self.tokio_rt, &self.repo) else { return };
        let repo = repo.clone();
        rt.spawn(async move {
            if let Ok(snap) = state::load_snapshot(&repo).await {
                *SNAPSHOT.write().unwrap() = snap;
                Cx::post_action(DataAction::SnapshotReady);
            }
        });
    }
}

impl App {
    fn switch_tab(&mut self, cx: &mut Cx, tab: Tab) {
        self.active_tab = tab;
        for (t, id) in [
            (Tab::Dashboard, ids!(page_dashboard)),
            (Tab::Signals, ids!(page_signals)),
            (Tab::Positions, ids!(page_positions)),
            (Tab::Watchlist, ids!(page_watchlist)),
            (Tab::Review, ids!(page_review)),
            (Tab::Settings, ids!(page_settings)),
        ] {
            self.ui.view(cx, id).set_visible(cx, t == tab);
        }
        // 选中态高亮：当前 Tab 文字加 ● 前缀（Button.draw_text 私有，无法改色）
        for (t, id, name) in [
            (Tab::Dashboard, ids!(tab_dashboard), "总览"),
            (Tab::Signals, ids!(tab_signals), "信号"),
            (Tab::Positions, ids!(tab_positions), "持仓"),
            (Tab::Watchlist, ids!(tab_watchlist), "自选"),
            (Tab::Review, ids!(tab_review), "复盘"),
        ] {
            let button = self.ui.button(cx, id);
            button.set_text(cx, &if t == tab { format!("● {name}") } else { name.to_string() });
        }
        self.ui.redraw(cx);
    }

    /// 把选中 provider 的字段刷到右栏表单。
    fn apply_provider_form(&mut self, cx: &mut Cx) {
        let settings = crate::state::SETTINGS.read().unwrap();
        let provider = settings
            .config
            .as_ref()
            .zip(settings.selected_provider.as_ref())
            .and_then(|(c, id)| c.providers.iter().find(|p| &p.id == id))
            .cloned();
        drop(settings);
        let Some(p) = provider else { return };
        self.ui.label(cx, ids!(sp_title)).set_text(cx, &p.name);
        self.ui.check_box(cx, ids!(sp_enabled)).set_active(cx, p.enabled, Animate::No);
        self.ui.text_input(cx, ids!(sp_api_key)).set_text(cx, &p.api_key);
        self.ui.text_input(cx, ids!(sp_base_url)).set_text(cx, &p.base_url);
        self.ui.label(cx, ids!(sp_status)).set_text(cx, "");
        self.ui.redraw(cx);
    }

    /// 把右栏表单当前值写回选中 provider（内存副本，保存按钮才落库）。
    fn collect_provider_form(&mut self, cx: &mut Cx) {
        let enabled = self.ui.check_box(cx, ids!(sp_enabled)).active(cx);
        let api_key = self.ui.text_input(cx, ids!(sp_api_key)).text();
        let base_url = self.ui.text_input(cx, ids!(sp_base_url)).text();
        let mut settings = crate::state::SETTINGS.write().unwrap();
        let selected = settings.selected_provider.clone();
        if let Some((config, id)) = settings.config.as_mut().zip(selected) {
            if let Some(p) = config.providers.iter_mut().find(|p| p.id == id) {
                p.enabled = enabled;
                p.api_key = api_key.trim().to_string();
                p.base_url = base_url.trim().to_string();
            }
        }
    }

    fn save_settings(&mut self, cx: &mut Cx) {
        self.collect_provider_form(cx);
        let (Some(rt), Some(repo)) = (&self.tokio_rt, &self.repo) else { return };
        let config = crate::state::SETTINGS.read().unwrap().config.clone();
        let Some(config) = config else { return };
        let repo = repo.clone();
        rt.spawn(async move {
            let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            let result = crate::state::save_ai_config(&repo, &config, &now).await;
            let mut settings = crate::state::SETTINGS.write().unwrap();
            settings.status = match result {
                Ok(()) => format!("已保存（{}）", &now[11..19]),
                Err(e) => format!("保存失败: {e}"),
            };
            drop(settings);
            Cx::post_action(DataAction::AiConfigReady);
        });
        self.ui.label(cx, ids!(sp_status)).set_text(cx, "保存中…");
    }

    /// 测试指定模型连通性（一次最小 chat 调用）。
    fn test_model(&mut self, model_id: String) {
        let (Some(rt), Some(_)) = (&self.tokio_rt, &self.repo) else { return };
        let settings = crate::state::SETTINGS.read().unwrap();
        let provider = settings
            .config
            .as_ref()
            .zip(settings.selected_provider.as_ref())
            .and_then(|(c, id)| c.providers.iter().find(|p| &p.id == id))
            .cloned();
        drop(settings);
        let Some(provider) = provider else { return };
        let provider_id = provider.id.clone();
        rt.spawn(async move {
            let start = std::time::Instant::now();
            let result = hws_engine::llm::provider::call_provider_text(
                &provider,
                &model_id,
                &[hws_engine::llm::provider::ProviderMessage {
                    role: "user".into(),
                    content: "回复 ok".into(),
                }],
                16,
                0.0,
                "hws/SettingsTest",
                std::time::Duration::from_secs(30),
            )
            .await;
            let (message, ok) = match result {
                Ok(_) => (format!("{model_id} 连通 ✓ {}ms", start.elapsed().as_millis()), true),
                Err(e) => (format!("{model_id} 失败: {e}"), false),
            };
            Cx::post_action(DataAction::ModelTestDone(provider_id, model_id, message, ok));
        });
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
        self.ui
            .label(cx, ids!(notice_label))
            .set_text(cx, snap.latest_notice.as_deref().unwrap_or(""));
        if let Some(eq) = &snap.latest_equity {
            self.ui.label(cx, ids!(review_equity)).set_text(
                cx,
                &format!(
                    "账户净值 {:.4}（{}）· 暴露 {:.0}% · 浮动 {:+.2}% · 回撤 {:.2}% · {} 持仓",
                    eq.total_equity,
                    eq.date,
                    eq.exposure * 100.0,
                    eq.floating_return_pct,
                    eq.drawdown_pct,
                    eq.position_count
                ),
            );
        }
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
        // 数据库：HWS_DB_URL 优先（远程 PG），否则本地 data/hws.db
        let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
        let repo = rt.block_on(async {
            let pool = if let Ok(url) = std::env::var("HWS_DB_URL") {
                hws_store::open_db_url(&url).await?
            } else {
                hws_store::open_db(std::path::Path::new("data/hws.db")).await?
            };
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
                // 设置页：加载 AI 配置（不存在时给预置骨架）
                let settings_repo = repo.clone();
                rt.spawn(async move {
                    if let Ok(config) = state::load_ai_config(&settings_repo).await {
                        let mut settings = crate::state::SETTINGS.write().unwrap();
                        settings.selected_provider =
                            config.providers.first().map(|p| p.id.clone());
                        settings.config = Some(config);
                        drop(settings);
                        Cx::post_action(DataAction::AiConfigReady);
                    }
                });
                // 引擎常驻任务：交易指令 channel + 调度器
                let source = std::sync::Arc::new(
                    hws_engine::data::akshare::AkshareSubprocess,
                );
                let trading_ctx = std::sync::Arc::new(
                    hws_engine::trading::TradingContext::new(repo.clone(), source),
                );
                let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
                {
                    // tokio::spawn 需要 runtime 上下文
                    let _guard = rt.enter();
                    hws_engine::spawn_engine_loop(trading_ctx.clone(), rx, |event| {
                    let (message, ok, reload) = match event {
                        hws_engine::EngineEvent::Pong => ("pong".into(), true, false),
                        hws_engine::EngineEvent::CommandOk { message } => (message, true, true),
                        hws_engine::EngineEvent::CommandFailed { error } => (error, false, false),
                        hws_engine::EngineEvent::DailyAnalysisDone { signal_count, buy_count } => (
                            format!("盘前分析完成：{signal_count} 信号（买入 {buy_count}）"),
                            true,
                            true,
                        ),
                        hws_engine::EngineEvent::IntradayAlerts { count } => {
                            (format!("盘中新增 {count} 条告警"), true, count > 0)
                        }
                    };
                    Cx::post_action(DataAction::EngineNotice { message, ok, reload });
                    });
                    hws_engine::pipeline::spawn_scheduler(trading_ctx);
                }
                self.engine_tx = Some(tx);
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
                            if let Some(mut chart) = self
                                .ui
                                .widget(cx, ids!(kline_chart))
                                .borrow_mut::<crate::kline::KlineChart>()
                            {
                                chart.set_points(points);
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
                    DataAction::AiConfigReady => {
                        let status = crate::state::SETTINGS.read().unwrap().status.clone();
                        if !status.is_empty() {
                            self.ui.label(cx, ids!(sp_status)).set_text(cx, &status);
                        }
                        self.apply_provider_form(cx);
                        cx.redraw_all();
                    }
                    DataAction::ModelTestDone(_, _, message, ok) => {
                        let label = self.ui.label(cx, ids!(sp_status));
                        label.set_text(cx, message);
                        set_label_color(
                            cx,
                            &label,
                            if *ok { hex_to_vec4("#30a46c") } else { hex_to_vec4("#e5484d") },
                        );
                        cx.redraw_all();
                    }
                    DataAction::EngineNotice { message, ok, reload } => {
                        let label = self.ui.label(cx, ids!(status_label));
                        label.set_text(cx, message);
                        set_label_color(
                            cx,
                            &label,
                            if *ok { hex_to_vec4("#30a46c") } else { hex_to_vec4("#e5484d") },
                        );
                        if *reload {
                            self.reload_snapshot();
                        }
                        cx.redraw_all();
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
        if self.ui.button(cx, ids!(tab_review)).clicked(actions) {
            self.switch_tab(cx, Tab::Review);
        }
        if self.ui.button(cx, ids!(settings_button)).clicked(actions) {
            // 进设置前先把当前表单收回内存（避免切 provider 丢编辑）
            if self.active_tab == Tab::Settings {
                self.collect_provider_form(cx);
            }
            self.switch_tab(cx, Tab::Settings);
            self.apply_provider_form(cx);
        }

        // ---- 设置页交互 ----
        if self.active_tab == Tab::Settings {
            // 左栏点击 provider 行
            let provider_list = self.ui.widget(cx, ids!(provider_list));
            let list = provider_list.portal_list(cx, ids!(list));
            for (item_id, item) in list.items_with_actions(actions) {
                if item.as_view().finger_up(actions).is_some() {
                    // 先保存当前表单编辑，再切换选中
                    self.collect_provider_form(cx);
                    let mut settings = crate::state::SETTINGS.write().unwrap();
                    let id = settings
                        .config
                        .as_ref()
                        .and_then(|c| c.providers.get(item_id))
                        .map(|p| p.id.clone());
                    if let Some(id) = id {
                        settings.selected_provider = Some(id);
                    }
                    drop(settings);
                    self.apply_provider_form(cx);
                }
            }

            // 添加模型
            let add_clicked = self.ui.button(cx, ids!(sp_add_model)).clicked(actions);
            let input_returned = self
                .ui
                .text_input(cx, ids!(sp_model_input))
                .returned(actions)
                .is_some();
            if add_clicked || input_returned {
                let input = self.ui.text_input(cx, ids!(sp_model_input));
                let model = input.text().trim().to_string();
                if !model.is_empty() {
                    let mut settings = crate::state::SETTINGS.write().unwrap();
                    let selected = settings.selected_provider.clone();
                    if let Some((config, id)) = settings.config.as_mut().zip(selected) {
                        if let Some(p) = config.providers.iter_mut().find(|p| p.id == id) {
                            if !p.models.contains(&model) {
                                p.models.push(model);
                            }
                        }
                    }
                    drop(settings);
                    input.set_text(cx, "");
                    self.ui.redraw(cx);
                }
            }

            // 模型行内按钮：测试 / 删除
            let model_list = self.ui.widget(cx, ids!(model_list));
            let mlist = model_list.portal_list(cx, ids!(list));
            for (item_id, item) in mlist.items_with_actions(actions) {
                let model_at = |idx: usize| -> Option<String> {
                    let settings = crate::state::SETTINGS.read().unwrap();
                    settings
                        .config
                        .as_ref()
                        .zip(settings.selected_provider.as_ref())
                        .and_then(|(c, id)| c.providers.iter().find(|p| &p.id == id))
                        .and_then(|p| p.models.get(idx).cloned())
                };
                if item.button(cx, ids!(mv_test)).clicked(actions) {
                    // 测试前把表单里未保存的 key/url 收进内存副本
                    self.collect_provider_form(cx);
                    if let Some(model) = model_at(item_id) {
                        self.ui
                            .label(cx, ids!(sp_status))
                            .set_text(cx, &format!("测试 {model} 中…"));
                        self.test_model(model);
                    }
                }
                if item.button(cx, ids!(mv_delete)).clicked(actions) {
                    let mut settings = crate::state::SETTINGS.write().unwrap();
                    let selected = settings.selected_provider.clone();
                    if let Some((config, id)) = settings.config.as_mut().zip(selected) {
                        if let Some(p) = config.providers.iter_mut().find(|p| p.id == id) {
                            if item_id < p.models.len() {
                                p.models.remove(item_id);
                            }
                        }
                    }
                    drop(settings);
                    self.ui.redraw(cx);
                }
            }

            // 启用开关：即时写回内存副本（保存按钮才落库）
            if self.ui.check_box(cx, ids!(sp_enabled)).changed(actions).is_some() {
                self.collect_provider_form(cx);
                self.ui.redraw(cx); // 左栏状态点即时刷新
            }

            // 保存
            if self.ui.button(cx, ids!(sp_save)).clicked(actions) {
                self.save_settings(cx);
            }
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

        // 信号页行内按钮：确认 / 拒绝
        let signals_list = self.ui.widget(cx, ids!(signals_list));
        let slist = signals_list.portal_list(cx, ids!(list));
        for (item_id, item) in slist.items_with_actions(actions) {
            let signal_info = {
                let snap = SNAPSHOT.read().unwrap();
                snap.signals
                    .get(item_id)
                    .map(|s| (s.id.clone(), s.suggested_position, s.action))
            };
            let Some((signal_id, suggested, action)) = signal_info else { continue };
            if item.button(cx, ids!(s_confirm)).clicked(actions) {
                let is_buy =
                    matches!(action, hws_core::types::SignalAction::StrongBuy | hws_core::types::SignalAction::Buy);
                let request = hws_core::types::TradeRequest {
                    // buy 信号带数量与建议仓位；watch/none 仅标记已阅
                    quantity: is_buy.then_some(1.0),
                    weight: is_buy.then(|| suggested.max(0.05)),
                    note: Some("UI 确认".into()),
                    client_nonce: Some(format!("ui-confirm-{signal_id}")),
                    ..Default::default()
                };
                self.send_engine(hws_engine::EngineCommand::ConfirmSignal { signal_id, request });
            } else if item.button(cx, ids!(s_reject)).clicked(actions) {
                self.send_engine(hws_engine::EngineCommand::RejectSignal {
                    signal_id,
                    note: "UI 拒绝".into(),
                    ignore: false,
                });
            }
        }

        // 持仓页行内按钮：减半 / 平仓
        let positions_list = self.ui.widget(cx, ids!(positions_list));
        let plist = positions_list.portal_list(cx, ids!(list));
        for (item_id, item) in plist.items_with_actions(actions) {
            let position_info = {
                let snap = SNAPSHOT.read().unwrap();
                snap.positions.get(item_id).map(|p| (p.id.clone(), p.weight))
            };
            let Some((position_id, weight)) = position_info else { continue };
            if item.button(cx, ids!(p_close)).clicked(actions) {
                let request = hws_core::types::TradeRequest {
                    close_all: Some(true),
                    note: Some("UI 平仓".into()),
                    client_nonce: Some(format!("ui-close-{position_id}")),
                    ..Default::default()
                };
                self.send_engine(hws_engine::EngineCommand::ClosePosition { position_id, request });
            } else if item.button(cx, ids!(p_reduce)).clicked(actions) {
                let request = hws_core::types::TradeRequest {
                    weight_delta: Some((weight / 2.0 * 10000.0).round() / 10000.0),
                    note: Some("UI 减半仓".into()),
                    client_nonce: Some(format!("ui-reduce-{position_id}")),
                    ..Default::default()
                };
                self.send_engine(hws_engine::EngineCommand::ReducePosition { position_id, request });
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
