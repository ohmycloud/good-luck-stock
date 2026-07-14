//! hws-app：Makepad GUI 入口。
//!
//! 约束（M8 拆分关口 3）：UI 只消费引擎推送的状态快照 + 发送指令，
//! 不直接调用 hws-store / 数据源。
//!
//! M0：空窗口 + 版本标题 + 引擎 Ping/Pong 链路验证。
//! M3 将加入 Tab 导航与 Dashboard/信号/持仓/自选页面。

use makepad_widgets::*;

app_main!(App);

script_mod! {
    use mod.prelude.widgets.*

    startup() do #(App::script_component(vm)){
        ui: Root{
            main_window := Window{
                window.inner_size: vec2(960, 640)
                body +: {
                    View{
                        width: Fill
                        height: Fill
                        flow: Down
                        spacing: 14
                        align: Center

                        Label{
                            text: "高胜率 · AI 炒股工作台"
                            draw_text.text_style.font_size: 26
                        }

                        status_label := Label{
                            text: "M0 脚手架"
                        }
                    }
                }
            }
        }
    }
}

#[derive(Script, ScriptHook)]
pub struct App {
    #[live]
    ui: WidgetRef,
}

impl MatchEvent for App {
    fn handle_startup(&mut self, cx: &mut Cx) {
        // M0 验证 UI ↔ 引擎消息链路（进程内直调；M6 换成常驻 tokio 任务 + channel）。
        let event = hws_engine::handle_command(hws_engine::EngineCommand::Ping);
        let status = format!(
            "v{} · 引擎链路: {}",
            hws_core::APP_VERSION,
            match event {
                hws_engine::EngineEvent::Pong => "OK",
            }
        );
        self.ui.label(cx, ids!(status_label)).set_text(cx, &status);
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
