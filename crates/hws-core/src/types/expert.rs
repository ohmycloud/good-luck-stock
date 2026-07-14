//! 专家、AI 配置与模型表现（对应 types.ts 359-420、740-934 行）。

use serde::{Deserialize, Serialize};

use super::signal::Verdict;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpertLayer {
    IndustryChain,
    CompanyFundamentals,
    SellSideResearch,
    WorldPower,
    GlobalMacro,
    RiskGovernance,
    Sentiment,
    MarketTrading,
    BuySide,
    RuleFunctions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpertStance {
    Bullish,
    Bearish,
    Neutral,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AIProvider {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub api_key: String,
    pub models: Vec<String>,
    pub concurrency: u32,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    pub enabled: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AIModelRef {
    pub provider_id: String,
    pub provider_name: String,
    pub model_id: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpertDefinition {
    pub id: String,
    pub name: String,
    pub layer: ExpertLayer,
    pub stance: ExpertStance,
    pub assigned_model: Option<AIModelRef>,
    pub info_subset: Vec<String>,
    /// deprecated：被 system_prompt 取代，读老数据保留
    #[serde(default)]
    pub framework_prompt: String,
    #[serde(default)]
    pub system_prompt: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerAssignment {
    pub layer: ExpertLayer,
    pub layer_name: String,
    pub default_model: Option<AIModelRef>,
    pub expert_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtractionAgentId {
    AnnouncementParser,
    NewsImpactAnalyzer,
    SentimentAnalyzer,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractionAgentConfig {
    pub agent_id: ExtractionAgentId,
    pub label: String,
    pub assigned_model: Option<AIModelRef>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AIConfig {
    pub version: u32,
    pub updated_at: String,
    pub providers: Vec<AIProvider>,
    pub experts: Vec<ExpertDefinition>,
    pub layer_assignments: Vec<LayerAssignment>,
    #[serde(default)]
    pub extraction_agents: Vec<ExtractionAgentConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelTestResult {
    pub provider_id: String,
    pub model_id: String,
    pub success: bool,
    pub latency_ms: f64,
    pub error: Option<String>,
    pub tested_at: String,
}

// ---------- 表现追踪 ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelGroupPerformance {
    /// "providerId/modelId" 或 "rules"
    pub group: String,
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
    pub provider_id: Option<String>,
    #[serde(default)]
    pub provider_name: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    pub prediction_count: u32,
    pub win_rate: f64,
    pub average_confidence: f64,
    pub calibration: f64,
    pub weight: f64,
    pub is_simulated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeSource {
    DailyClose,
    Position,
    Nextday,
    Fiveday,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpertOutcome {
    pub trade_date: String,
    pub code: String,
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
    pub verdict: Verdict,
    pub confidence: f64,
    pub actual_return_percent: f64,
    pub correct: bool,
    #[serde(default)]
    pub source: Option<OutcomeSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpertPerformanceEntry {
    pub expert_id: String,
    pub expert_name: String,
    pub layer: ExpertLayer,
    pub prediction_count: u32,
    pub correct_count: u32,
    pub win_rate: f64,
    pub average_confidence: f64,
    pub calibration: f64,
    pub weight: f64,
    pub last_prediction_date: String,
    pub recent_outcomes: Vec<ExpertOutcome>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpertPerformanceData {
    pub updated_at: String,
    pub entries: Vec<ExpertPerformanceEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverrideStats {
    pub total_count: u32,
    pub win_count: u32,
    pub win_rate: f64,
    pub average_return: f64,
    pub system_win_rate: f64,
    pub system_average_return: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerformanceDashboard {
    pub conviction_pass_rate: f64,
    pub watch_accuracy: f64,
    pub sharpe_like: f64,
    pub best_model_group: Option<String>,
    pub worst_model_group: Option<String>,
    pub override_stats: OverrideStats,
    pub alerts: Vec<String>,
    pub tuning_suggestions: Vec<String>,
}
