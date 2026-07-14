//! 信号与评分类型（对应 types.ts 139-260、939-945 行）。

use serde::{Deserialize, Serialize};

use super::market::{MarketRegime, MarketState, SignalRealtime, StockSnapshot};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionSource {
    System,
    UserConfirmed,
    UserRejected,
    UserIgnored,
    UserOverride,
    SystemAutoBuy,
    SystemAutoIgnore,
}

/// 多空判定（专家投票 / 记忆条目共用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Bullish,
    Bearish,
    Neutral,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thresholds {
    pub min_composite_score: f64,
    pub min_expert_consensus: f64,
    pub min_technical_score: f64,
    pub min_quant_score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FusionWeights {
    pub expert: f64,
    pub technical: f64,
    pub quant: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpertVote {
    pub expert_id: String,
    pub expert_name: String,
    pub layer: super::expert::ExpertLayer,
    pub stance: super::expert::ExpertStance,
    pub verdict: Verdict,
    pub confidence: f64,
    pub reason: String,
    pub model_id: String,
    #[serde(default)]
    pub provider_id: Option<String>,
    #[serde(default)]
    pub provider_name: Option<String>,
    #[serde(default)]
    pub assigned_model_id: Option<String>,
    pub used_fallback: bool,
    pub latency_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpertScore {
    pub bullish_count: u32,
    pub bearish_count: u32,
    pub neutral_count: u32,
    pub consensus: f64,
    pub score: f64,
    pub highlights: Vec<String>,
    pub risks: Vec<String>,
    pub votes: Vec<ExpertVote>,
    pub llm_success_count: u32,
    #[serde(default)]
    pub llm_fallback_count: Option<u32>,
    #[serde(default)]
    pub rule_fallback_count: Option<u32>,
    /// deprecated：= llm_fallback_count + rule_fallback_count，读老数据保留
    pub fallback_count: u32,
    pub is_simulated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TechnicalScore {
    pub total: f64,
    pub trend: f64,
    pub momentum_confirmation: f64,
    pub structure: f64,
    pub participation: f64,
    pub risk: f64,
    pub absolute: f64,
    pub relative: f64,
    pub sector: f64,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuantScore {
    pub total: f64,
    pub medium_term_momentum: f64,
    pub cross_sectional_strength: f64,
    pub liquidity_quality: f64,
    pub stability: f64,
    pub mean_reversion: f64,
    pub momentum: f64,
    pub volume_breakout: f64,
    pub volatility: f64,
    pub liquidity: f64,
    pub value: f64,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceRange {
    pub min: f64,
    pub max: f64,
}

/// M7: 支撑/压力位。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SupportResistanceLevels {
    pub support1: f64,
    pub support2: f64,
    pub resistance1: f64,
    pub resistance2: f64,
    pub method: String, // 目前恒为 "ma_pivot_volume"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Signal {
    pub id: String,
    pub trade_date: String,
    pub code: String,
    pub name: String,
    pub latest_price: f64,
    pub sector: String,
    pub snapshot: StockSnapshot,
    pub expert: ExpertScore,
    pub technical: TechnicalScore,
    pub quant: QuantScore,
    pub market_state: MarketState,
    pub market_regime: MarketRegime,
    pub fusion_weights: FusionWeights,
    pub thresholds: Thresholds,
    pub composite_score: f64,
    pub score_bonus: f64,
    pub final_score: f64,
    pub action: SignalAction,
    pub suggested_position: f64,
    pub suggested_price_range: PriceRange,
    pub support_resistance: Option<SupportResistanceLevels>,
    pub stop_loss_price: f64,
    pub take_profit_price1: f64,
    pub take_profit_price2: f64,
    pub passing_checks: Vec<String>,
    pub veto_reasons: Vec<String>,
    pub watch_reasons: Vec<String>,
    pub reasoning: Vec<String>,
    pub confidence: f64,
    pub created_at: String,
    pub decision_source: DecisionSource,
    pub user_decision_note: Option<String>,
    #[serde(default)]
    pub realtime: Option<SignalRealtime>,
}
