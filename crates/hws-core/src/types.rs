//! 领域模型（M1 移植自原项目 `backend/src/services/stock-analysis/types.ts`）。
//!
//! M0 只放一个最小示例类型验证 serde 链路。

use serde::{Deserialize, Serialize};

/// 信号动作 —— 对应 TS 版 `SignalAction`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalAction {
    StrongBuy,
    Buy,
    Watch,
    Sell,
    Hold,
    None,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_action_serde_matches_ts_wire_format() {
        // 与原 TS 项目 JSON 数据格式保持一致（'strong_buy' 等 snake_case 字符串），
        // 这是 M1 老数据导入的前提。
        assert_eq!(
            serde_json::to_string(&SignalAction::StrongBuy).unwrap(),
            "\"strong_buy\""
        );
        let parsed: SignalAction = serde_json::from_str("\"watch\"").unwrap();
        assert_eq!(parsed, SignalAction::Watch);
    }
}
