//! hws-engine：调度、数据采集、LLM 调用。
//!
//! 约束（M8 拆分关口 2）：引擎与 UI 只通过消息通信（[`EngineEvent`] /
//! [`EngineCommand`]），不共享内存状态。M8 上服务器时本 crate + hws-store
//! 编译为无头守护进程，通信层从进程内 channel 换为网络协议即可。
//!
//! M2 将实现 `DataSource` trait 与 AKShare python3 子进程数据源。

/// UI → 引擎 的指令（M0 占位，随 milestone 扩展）。
#[derive(Debug, Clone)]
pub enum EngineCommand {
    /// 请求一次健康检查回执（M0 用于验证消息链路）。
    Ping,
}

/// 引擎 → UI 的事件（M0 占位，随 milestone 扩展）。
#[derive(Debug, Clone)]
pub enum EngineEvent {
    /// 健康检查回执。
    Pong,
}

/// 处理一条指令（M0 最小实现，后续变为常驻 tokio 任务）。
pub fn handle_command(cmd: EngineCommand) -> EngineEvent {
    match cmd {
        EngineCommand::Ping => EngineEvent::Pong,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_pong() {
        assert!(matches!(
            handle_command(EngineCommand::Ping),
            EngineEvent::Pong
        ));
    }
}
