//! 策略配置、运行状态、报表与自选（对应 types.ts 349-570、1199-1441 行）。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::market::{KlinePoint, Market, MarketRegime, MarketState};
use super::position::{
    PortfolioRiskLimits, PositionEvaluation, RiskControlState, SwapSuggestion,
    TrailingStopConfig,
};
use super::signal::{FusionWeights, Signal, Thresholds};

// ---------- 策略配置 ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LowLiquidityGuardrail {
    pub volume_percentile_threshold: f64,
    pub crisis_rising_ratio_threshold: f64,
    pub score_penalty: f64,
    pub max_position_ratio: f64,
    pub crisis_max_position_ratio: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StrategyConfig {
    pub max_positions: u32,
    pub max_single_position: f64,
    pub max_total_position: f64,
    pub stop_loss_percent: f64,
    #[serde(default)]
    pub intraday_auto_close_loss_percent: Option<f64>,
    #[serde(default)]
    pub intraday_auto_close_profit_percent: Option<f64>,
    pub take_profit_percent1: f64,
    pub take_profit_percent2: f64,
    pub max_hold_days: u32,
    pub min_turnover_amount20d: f64,
    pub min_amplitude20d: f64,
    pub max_continuous_decline_days: u32,
    /// key = MarketRegime 的 snake_case 字符串
    pub market_thresholds: BTreeMap<MarketRegime, Thresholds>,
    pub fusion_weights_by_regime: BTreeMap<MarketRegime, FusionWeights>,
    pub low_liquidity_guardrail: LowLiquidityGuardrail,
    pub trailing_stop: TrailingStopConfig,
    pub portfolio_risk_limits: PortfolioRiskLimits,
}

// ---------- 运行状态 ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Idle,
    Running,
    Success,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataState {
    Empty,
    Ready,
    Stale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunPhase {
    Bootstrap,
    StockPool,
    Quotes,
    MarketState,
    History,
    Signals,
    Persist,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentRun {
    pub started_at: String,
    pub phase: RunPhase,
    pub processed_count: u32,
    pub total_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub last_run_at: Option<String>,
    pub last_success_at: Option<String>,
    pub last_error: Option<String>,
    pub stock_pool_refreshed_at: Option<String>,
    pub latest_signal_date: Option<String>,
    pub run_state: RunState,
    pub current_run: Option<CurrentRun>,
    pub quote_cache_at: Option<String>,
    pub index_history_cache_at: Option<String>,
    #[serde(default)]
    pub latest_successful_signal_date: Option<String>,
    pub is_using_fallback: bool,
    pub stale_reasons: Vec<String>,
    pub risk_control: RiskControlState,
    pub post_market_at: Option<String>,
}

// ---------- 每日运行结果 / 盘后 ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyRunResult {
    pub trade_date: String,
    pub generated_at: String,
    pub market_state: MarketState,
    pub stock_pool_size: u32,
    pub candidate_pool_size: u32,
    pub signal_count: u32,
    pub watch_count: u32,
    pub top_signals: Vec<Signal>,
    #[serde(default)]
    pub position_evaluations: Vec<PositionEvaluation>,
    #[serde(default)]
    pub swap_suggestions: Vec<SwapSuggestion>,
    pub used_fallback_data: bool,
    pub stale_reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostMarketResult {
    pub trade_date: String,
    pub generated_at: String,
    /// 恒为 "post_market"
    pub run_type: String,
    pub market_state: MarketState,
    pub position_evaluations: Vec<PositionEvaluation>,
    pub risk_control_state: RiskControlState,
    pub reviews_generated: u32,
    pub fact_pool_updated: bool,
}

// ---------- 盘中监控 ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntradayMonitorState {
    Idle,
    Running,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntradayAlertType {
    StopLoss,
    #[serde(rename = "take_profit_1")]
    TakeProfit1,
    #[serde(rename = "take_profit_2")]
    TakeProfit2,
    TrailingStop,
    DailyLossLimit,
    MaxHoldDays,
    VolatilitySpike,
    SectorAnomaly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntradayAlert {
    pub id: String,
    pub timestamp: String,
    pub position_id: String,
    pub code: String,
    pub name: String,
    pub alert_type: IntradayAlertType,
    pub current_price: f64,
    pub trigger_price: f64,
    pub message: String,
    pub acknowledged: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntradayMonitorStatus {
    pub state: IntradayMonitorState,
    pub last_poll_at: Option<String>,
    pub poll_count: u64,
    pub alerts: Vec<IntradayAlert>,
    pub started_at: Option<String>,
}

// ---------- 报表与通知 ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeeklySummary {
    pub week_label: String,
    pub trade_count: u32,
    pub watch_days: u32,
    pub win_rate: f64,
    pub average_profit_loss_ratio: f64,
    pub weekly_return: f64,
    pub cumulative_return: f64,
    pub max_drawdown: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonthlySummary {
    pub month_label: String,
    pub trade_count: u32,
    pub watch_days: u32,
    pub win_rate: f64,
    pub monthly_return: f64,
    pub cumulative_return: f64,
    pub max_drawdown: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportNotificationType {
    WeeklyReport,
    MonthlyReport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoReportNotification {
    pub id: String,
    #[serde(rename = "type")]
    pub notification_type: ReportNotificationType,
    pub generated_at: String,
    pub period_label: String,
    pub title: String,
    pub summary: String,
    pub acknowledged: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionConfidence {
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TuningSuggestion {
    pub parameter: String,
    pub current_value: f64,
    pub suggested_value: f64,
    pub reason: String,
    pub confidence: SuggestionConfidence,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonthlyReport {
    pub id: String,
    pub month_label: String,
    pub generated_at: String,
    pub metrics: MonthlySummary,
    pub tuning_suggestions: Vec<TuningSuggestion>,
    pub narrative_summary: String,
}

// ---------- 缓存 ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuoteCache {
    pub fetched_at: String,
    pub quotes: Vec<super::market::SpotQuote>,
}

/// 指数历史缓存条目——原始 AKShare 中文列名，保持原样。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexHistoryItem {
    #[serde(rename = "日期")]
    pub date: String,
    #[serde(rename = "收盘")]
    pub close: f64,
    #[serde(rename = "成交额")]
    pub turnover: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexHistoryCache {
    pub fetched_at: String,
    pub items: Vec<IndexHistoryItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryCache {
    pub fetched_at: String,
    pub latest_date: Option<String>,
    pub items: Vec<KlinePoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockPoolCacheMeta {
    pub refreshed_at: Option<String>,
}

// ---------- 自选 ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserWatchlistItem {
    pub code: String,
    pub name: String,
    pub market: Market,
    pub exchange: String,
    pub industry_name: Option<String>,
    pub note: String,
    pub added_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchlistQuoteSnapshot {
    pub code: String,
    pub name: String,
    pub latest_price: f64,
    pub change_percent: f64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub previous_close: f64,
    pub turnover_rate: f64,
    pub total_market_cap: f64,
    pub circulating_market_cap: f64,
    pub volume: f64,
    pub kline_history: Vec<KlinePoint>,
}
