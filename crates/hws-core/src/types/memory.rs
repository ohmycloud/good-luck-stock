//! 记忆复盘与学习权重（对应 types.ts 680-806、1280-1382 行）。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::expert::ExpertLayer;
use super::market::MarketRegime;
use super::signal::Verdict;

/// 四维复盘分析。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DimensionAnalysis {
    pub expert: ExpertDimension,
    pub technical: TechnicalDimension,
    pub quant: QuantDimension,
    pub execution: ExecutionDimension,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpertDimension {
    pub predicted: Verdict,
    /// 'up' | 'down' | 'flat'
    pub actual: PriceDirection,
    pub correct: bool,
    pub note: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceDirection {
    Up,
    Down,
    Flat,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TechnicalDimension {
    pub buy_score: f64,
    pub sell_score: f64,
    pub price_hit_target: bool,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuantDimension {
    pub buy_score: f64,
    pub momentum_correct: bool,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionDimension {
    pub slippage: f64,
    pub holding_efficiency: f64,
    pub followed_plan: bool,
    pub note: String,
}

/// 三维准确率/调整系数（expert/technical/quant 同构，复用）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DimensionTriple {
    pub expert: f64,
    pub technical: f64,
    pub quant: f64,
}

/// Phase 4.1: 学习权重记录。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnedWeights {
    pub updated_at: String,
    pub sample_count: u32,
    pub dimension_accuracy: DimensionTriple,
    pub adjustment_factors: DimensionTriple,
    pub history: Vec<WeightUpdateEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeightUpdateEntry {
    pub timestamp: String,
    pub sample_count: u32,
    pub win_rate: f64,
    pub dimension_accuracy: DimensionTriple,
    pub adjustment_factors: DimensionTriple,
}

/// Phase 4.2: 阈值调整记录。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThresholdAdjustment {
    pub timestamp: String,
    pub recent_win_rate: f64,
    pub sample_count: u32,
    pub previous_min_composite_score: f64,
    pub new_min_composite_score: f64,
    pub adjustment: f64,
    pub regime: MarketRegime,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThresholdHistory {
    pub updated_at: String,
    pub adjustments: Vec<ThresholdAdjustment>,
}

// ---------- Phase 10: 专家记忆系统 ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpertDailyMemoryEntry {
    pub trade_date: String,
    pub expert_id: String,
    #[serde(default)]
    pub expert_name: Option<String>,
    #[serde(default)]
    pub layer: Option<ExpertLayer>,
    pub code: String,
    pub name: String,
    pub verdict: Verdict,
    pub confidence: f64,
    pub reason: String,
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
    pub provider_id: Option<String>,
    #[serde(default)]
    pub provider_name: Option<String>,
    #[serde(default)]
    pub assigned_model_id: Option<String>,
    #[serde(default)]
    pub used_fallback: Option<bool>,
    /// 历史字段名沿用：现语义为预测日当天收盘结算收益率（盘后回填）
    pub actual_return_next_day: Option<f64>,
    pub was_correct: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpertShortTermMemory {
    pub entries: Vec<ExpertDailyMemoryEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryPeriod {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpertMidTermMemory {
    pub summary: String,
    pub period: MemoryPeriod,
    pub win_rate: f64,
    pub avg_confidence: f64,
    pub dominant_verdict: Verdict,
    pub key_patterns: Vec<String>,
    pub compressed_at: String,
    #[serde(default)]
    pub sample_count: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpertLongTermMemory {
    pub lessons: Vec<String>,
    pub strengths: Vec<String>,
    pub weaknesses: Vec<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpertMemory {
    pub expert_id: String,
    pub short_term: ExpertShortTermMemory,
    pub mid_term: Option<ExpertMidTermMemory>,
    pub long_term: Option<ExpertLongTermMemory>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpertMemoryStore {
    pub version: u32,
    pub updated_at: String,
    /// key = expertId（BTreeMap 保证序列化顺序稳定，便于 diff）
    pub memories: BTreeMap<String, ExpertMemory>,
}

/// 专家画像（注入 system prompt）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpertProfile {
    pub expert_id: String,
    pub expert_name: String,
    pub prediction_count: u32,
    pub win_rate: f64,
    pub avg_confidence: f64,
    pub calibration: f64,
    pub best_market_regime: Option<String>,
    pub worst_market_regime: Option<String>,
    pub recent_streak: String,
}
