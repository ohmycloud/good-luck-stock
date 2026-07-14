//! 持仓、交易、风控与观望日志（对应 types.ts 262-357、591-654 行）。

use serde::{Deserialize, Serialize};

use super::market::MarketRegime;
use super::signal::DecisionSource;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionAction {
    Hold,
    Reduce,
    TakeProfit,
    StopLoss,
    Swap,
    Review,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TradeAction {
    Buy,
    Sell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchOutcome {
    Correct,
    Wrong,
    Pending,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Position {
    pub id: String,
    pub code: String,
    pub name: String,
    pub opened_at: String,
    pub open_date: String,
    pub source_signal_id: Option<String>,
    pub quantity: f64,
    pub weight: f64,
    pub cost_price: f64,
    pub current_price: f64,
    pub return_percent: f64,
    pub holding_days: f64,
    pub stop_loss_price: f64,
    pub take_profit_price1: f64,
    pub take_profit_price2: f64,
    pub trailing_stop_enabled: bool,
    pub highest_price_since_open: f64,
    pub action: PositionAction,
    pub action_reason: String,
    #[serde(default)]
    pub dismissed_action: Option<PositionAction>,
    /// v1.35.0 [A4-P0-2] 最近一次交易操作时间（减仓/平仓幂等窗口）
    #[serde(default)]
    pub last_trade_at: Option<String>,
}

/// v1.35.0 [A8-P0-3] 账户净值日快照。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyEquitySnapshot {
    pub date: String,
    pub total_equity: f64,
    pub exposure: f64,
    pub floating_return_pct: f64,
    pub realized_return_pct: f64,
    pub drawdown_pct: f64,
    pub position_count: u32,
    pub generated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeRecord {
    pub id: String,
    pub action: TradeAction,
    pub code: String,
    pub name: String,
    pub trade_date: String,
    pub price: f64,
    pub quantity: f64,
    pub weight: f64,
    pub source_signal_id: Option<String>,
    pub source_decision: DecisionSource,
    #[serde(default)]
    pub note: Option<String>,
    pub related_position_id: Option<String>,
    pub pnl_percent: Option<f64>,
    #[serde(default)]
    pub buy_date: Option<String>,
    #[serde(default)]
    pub sell_date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchLogEntry {
    pub id: String,
    pub trade_date: String,
    pub highest_signal_score: f64,
    pub reason: String,
    pub top_candidate_code: Option<String>,
    pub top_candidate_name: Option<String>,
    #[serde(rename = "tPlus1Return")]
    pub t_plus1_return: Option<f64>,
    #[serde(rename = "tPlus5Return")]
    pub t_plus5_return: Option<f64>,
    pub outcome: WatchOutcome,
    pub evaluated_at: Option<String>,
    pub created_at: String,
}

// ---------- 风控 ----------

/// 交易请求（原 StockAnalysisTradeRequest，UI/引擎间指令载荷）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeRequest {
    /// deprecated：仓位以 weight 表示，保留兼容
    #[serde(default)]
    pub quantity: Option<f64>,
    /// 减仓：要卖出的仓位比例（0-1）
    #[serde(default)]
    pub weight_delta: Option<f64>,
    /// 平仓：true 表示卖出整个持仓
    #[serde(default)]
    pub close_all: Option<bool>,
    #[serde(default)]
    pub weight: Option<f64>,
    #[serde(default)]
    pub price: Option<f64>,
    #[serde(default)]
    pub note: Option<String>,
    /// v1.35.0 [A4-P0-2] 幂等令牌，60 秒窗口
    #[serde(default)]
    pub client_nonce: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RiskControlState {
    pub paused: bool,
    pub pause_reason: Option<String>,
    pub paused_at: Option<String>,
    pub daily_loss_percent: f64,
    pub weekly_loss_percent: f64,
    pub monthly_loss_percent: f64,
    pub max_drawdown_percent: f64,
    pub daily_loss_breached: bool,
    pub weekly_loss_breached: bool,
    pub monthly_loss_breached: bool,
    pub max_drawdown_breached: bool,
    pub last_checked_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrailingStopConfig {
    pub activation_percent: f64,
    pub pullback_percent: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortfolioRiskLimits {
    pub max_daily_loss_percent: f64,
    pub max_weekly_loss_percent: f64,
    pub max_monthly_loss_percent: f64,
    pub max_drawdown_percent: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskEventType {
    DailyLossBreached,
    WeeklyLossBreached,
    MonthlyLossBreached,
    MaxDrawdownBreached,
    PauseTriggered,
    PauseLifted,
    TrailingStopTriggered,
    VetoMaxPositions,
    VetoBlacklist,
    VetoPaused,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RiskEventMetrics {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_loss_percent: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekly_loss_percent: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monthly_loss_percent: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_drawdown_percent: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RiskEvent {
    pub id: String,
    pub timestamp: String,
    pub event_type: RiskEventType,
    pub reason: String,
    pub metrics: RiskEventMetrics,
    #[serde(default)]
    pub related_code: Option<String>,
    #[serde(default)]
    pub related_position_id: Option<String>,
}

/// 市场级风控状态。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketLevelRiskState {
    pub extreme_bear_active: bool,
    pub extreme_volatility_active: bool,
    pub liquidity_crisis_active: bool,
    pub low_liquidity_active: bool,
    pub effective_max_position_ratio: f64,
    pub new_positions_allowed: bool,
    pub buy_allowed: bool,
    pub checked_at: String,
}

// ---------- 持仓评估 / 换仓 / 复盘 ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionSellReason {
    ScoreDrop,
    ExpertBearish,
    SwapCandidate,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionEvaluation {
    pub position_id: String,
    pub code: String,
    pub name: String,
    pub current_expert_score: f64,
    pub current_technical_score: f64,
    pub current_quant_score: f64,
    pub current_composite_score: f64,
    pub current_final_score: f64,
    pub buy_composite_score: f64,
    pub buy_final_score: f64,
    pub score_delta: f64,
    pub expert_consensus: f64,
    pub technical_breakdown: bool,
    pub sell_recommended: bool,
    pub sell_reason: Option<PositionSellReason>,
    pub sell_reason_text: String,
    pub reasoning: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwapSuggestion {
    pub sell_position_id: String,
    pub sell_code: String,
    pub sell_name: String,
    pub sell_current_score: f64,
    pub buy_signal_id: String,
    pub buy_code: String,
    pub buy_name: String,
    pub buy_final_score: f64,
    pub score_difference: f64,
    pub reasoning: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewRecord {
    pub id: String,
    pub trade_date: String,
    pub code: String,
    pub name: String,
    /// TS 中恒为 'sell'
    pub action: TradeAction,
    pub buy_signal_id: Option<String>,
    pub buy_date: String,
    pub buy_price: f64,
    pub sell_price: f64,
    pub holding_days: f64,
    pub pnl_percent: f64,
    pub buy_expert_score: f64,
    pub buy_technical_score: f64,
    pub buy_quant_score: f64,
    pub buy_composite_score: f64,
    pub buy_market_regime: Option<MarketRegime>,
    pub sell_reason: String,
    pub lessons_learned: Vec<String>,
    pub created_at: String,
    #[serde(default)]
    pub dimension_analysis: Option<super::memory::DimensionAnalysis>,
}
