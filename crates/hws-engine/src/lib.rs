//! hws-engine：调度、数据采集、LLM 调用、交易执行。
//!
//! 约束（M8 拆分关口 2）：引擎与 UI 只通过消息通信（[`EngineEvent`] /
//! [`EngineCommand`]），不共享内存状态。M8 上服务器时本 crate + hws-store
//! 编译为无头守护进程，通信层从进程内 channel 换为网络协议即可。

pub mod data;
pub mod llm;
pub mod pipeline;
pub mod postmarket;
pub mod python;
pub mod trading;

use std::sync::Arc;

use hws_core::types::*;

/// UI → 引擎 的指令。
#[derive(Debug, Clone)]
pub enum EngineCommand {
    /// 健康检查
    Ping,
    /// 确认信号（开仓或标记已阅）
    ConfirmSignal { signal_id: String, request: TradeRequest },
    /// 拒绝/忽略信号
    RejectSignal { signal_id: String, note: String, ignore: bool },
    /// 平仓
    ClosePosition { position_id: String, request: TradeRequest },
    /// 减仓
    ReducePosition { position_id: String, request: TradeRequest },
    /// 忽略持仓风控动作
    DismissPositionAction { position_id: String },
    /// 手动触发盘前分析
    RunDailyAnalysis { llm_top: usize },
    /// 手动触发盘中轮询
    PollIntraday,
}

/// 引擎 → UI 的事件（送 Cx::post_action，UI 收到后重载快照）。
#[derive(Debug, Clone)]
pub enum EngineEvent {
    Pong,
    /// 指令成功；message 供状态栏展示
    CommandOk { message: String },
    /// 指令失败；error 供弹窗/状态栏展示
    CommandFailed { error: String },
    /// 盘前分析完成
    DailyAnalysisDone { signal_count: usize, buy_count: usize },
    /// 新盘中告警
    IntradayAlerts { count: usize },
}

/// 引擎常驻任务：消费指令 channel，事件经 `emit` 回调送出
/// （UI 侧传 `Cx::post_action`；无头模式可换任意 sink）。
pub fn spawn_engine_loop(
    ctx: Arc<trading::TradingContext>,
    mut commands: tokio::sync::mpsc::UnboundedReceiver<EngineCommand>,
    emit: impl Fn(EngineEvent) + Send + 'static,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(command) = commands.recv().await {
            let event = handle_engine_command(&ctx, command).await;
            emit(event);
        }
    })
}

async fn handle_engine_command(
    ctx: &trading::TradingContext,
    command: EngineCommand,
) -> EngineEvent {
    match command {
        EngineCommand::Ping => EngineEvent::Pong,
        EngineCommand::ConfirmSignal { signal_id, request } => {
            match ctx.confirm_signal(&signal_id, &request, false, false).await {
                Ok(Some(position)) => EngineEvent::CommandOk {
                    message: format!("已开仓 {}（{:.0}%）", position.name, position.weight * 100.0),
                },
                Ok(None) => EngineEvent::CommandOk { message: "信号已标记".into() },
                Err(e) => EngineEvent::CommandFailed { error: format!("{e:#}") },
            }
        }
        EngineCommand::RejectSignal { signal_id, note, ignore } => {
            let decision =
                if ignore { DecisionSource::UserIgnored } else { DecisionSource::UserRejected };
            match ctx.reject_signal(&signal_id, &note, decision).await {
                Ok(Some(signal)) => {
                    EngineEvent::CommandOk { message: format!("已{}信号 {}", if ignore { "忽略" } else { "拒绝" }, signal.code) }
                }
                Ok(None) => EngineEvent::CommandFailed { error: "信号不存在".into() },
                Err(e) => EngineEvent::CommandFailed { error: format!("{e:#}") },
            }
        }
        EngineCommand::ClosePosition { position_id, request } => {
            match ctx.close_position(&position_id, &request).await {
                Ok(Some(trade)) => EngineEvent::CommandOk {
                    message: format!(
                        "已平仓 {}（{}{:.2}%）",
                        trade.name,
                        if trade.pnl_percent.unwrap_or(0.0) >= 0.0 { "+" } else { "" },
                        trade.pnl_percent.unwrap_or(0.0)
                    ),
                },
                Ok(None) => EngineEvent::CommandFailed { error: "持仓不存在".into() },
                Err(e) => EngineEvent::CommandFailed { error: format!("{e:#}") },
            }
        }
        EngineCommand::ReducePosition { position_id, request } => {
            match ctx.reduce_position(&position_id, &request).await {
                Ok(Some(trade)) => EngineEvent::CommandOk {
                    message: format!("已减仓 {}（卖出 {:.0}%）", trade.name, trade.weight * 100.0),
                },
                Ok(None) => EngineEvent::CommandFailed { error: "持仓不存在".into() },
                Err(e) => EngineEvent::CommandFailed { error: format!("{e:#}") },
            }
        }
        EngineCommand::DismissPositionAction { position_id } => {
            match ctx.dismiss_position_action(&position_id).await {
                Ok(Some(p)) => EngineEvent::CommandOk { message: format!("已忽略 {} 的提醒", p.name) },
                Ok(None) => EngineEvent::CommandFailed { error: "持仓不存在".into() },
                Err(e) => EngineEvent::CommandFailed { error: format!("{e:#}") },
            }
        }
        EngineCommand::RunDailyAnalysis { llm_top } => {
            let options = pipeline::DailyRunOptions { llm_top, ..Default::default() };
            match pipeline::run_daily_analysis(ctx, &options).await {
                Ok(summary) => EngineEvent::DailyAnalysisDone {
                    signal_count: summary.signal_count,
                    buy_count: summary.buy_count,
                },
                Err(e) => EngineEvent::CommandFailed { error: format!("盘前分析失败: {e:#}") },
            }
        }
        EngineCommand::PollIntraday => match ctx.poll_intraday_once().await {
            Ok(alerts) => EngineEvent::IntradayAlerts { count: alerts.len() },
            Err(e) => EngineEvent::CommandFailed { error: format!("{e:#}") },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_event_shapes() {
        // 消息集编译期形状检查（真实链路在 tests/trading_flow.rs）
        let _ = EngineCommand::Ping;
        let _ = EngineEvent::Pong;
    }
}
