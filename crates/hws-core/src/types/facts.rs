//! 数据采集与 FactPool（对应 types.ts 966-1197 行）。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataAgentId {
    MacroEconomy,
    PolicyRegulation,
    CompanyInfo,
    PriceVolume,
    IndustryNews,
    SocialSentiment,
    GlobalMarkets,
    DataQuality,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataAgentResult {
    pub agent_id: DataAgentId,
    pub collected_at: String,
    pub data_point_count: u32,
    pub success_rate: f64,
    pub elapsed_ms: f64,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MacroEconomicData {
    pub date: String,
    pub gdp_growth: Option<f64>,
    pub cpi: Option<f64>,
    pub pmi: Option<f64>,
    pub interest_rate: Option<f64>,
    pub exchange_rate_usd_cny: Option<f64>,
    #[serde(rename = "treasuryYield10y")]
    pub treasury_yield_10y: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyCategory {
    MonetaryPolicy,
    Regulatory,
    Industry,
    Fiscal,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyEvent {
    pub id: String,
    pub source: String,
    pub title: String,
    pub published_at: String,
    pub category: PolicyCategory,
    pub raw_text: String,
    pub affected_sectors: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnouncementCategory {
    Earnings,
    InsiderTrading,
    EquityChange,
    Litigation,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnouncementImportance {
    Major,
    Normal,
    Routine,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanyAnnouncement {
    pub code: String,
    pub name: String,
    pub title: String,
    pub published_at: String,
    pub category: AnnouncementCategory,
    pub importance: AnnouncementImportance,
    pub raw_text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndustryNewsItem {
    pub id: String,
    pub title: String,
    pub source: String,
    pub published_at: String,
    pub sectors: Vec<String>,
    pub raw_summary: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SentimentPlatform {
    Xueqiu,
    Guba,
    Weibo,
    EastmoneyHot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SentimentSourceKind {
    PrimarySentiment,
    SupplementaryHeat,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BullBearRatio {
    pub bull: f64,
    pub bear: f64,
    pub neutral: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MentionedStock {
    pub code: String,
    pub mention_count: u32,
    pub sentiment: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SocialSentimentSnapshot {
    pub collected_at: String,
    pub platform: SentimentPlatform,
    pub source_kind: SentimentSourceKind,
    #[serde(default)]
    pub contributes_to_market_sentiment: Option<bool>,
    pub summary: String,
    pub hot_topics: Vec<String>,
    pub overall_bull_bear_ratio: BullBearRatio,
    pub top_mentioned_stocks: Vec<MentionedStock>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalMarketSnapshot {
    pub collected_at: String,
    pub sp500_change: Option<f64>,
    pub nasdaq_change: Option<f64>,
    pub hsi_change: Option<f64>,
    pub a50_futures_change: Option<f64>,
    pub usd_cny_rate: Option<f64>,
    pub crude_oil_change: Option<f64>,
    pub gold_change: Option<f64>,
    #[serde(rename = "us10yYieldChange")]
    pub us_10y_yield_change: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataQualityAgentResult {
    pub agent_id: DataAgentId,
    pub is_complete: bool,
    pub missing_fields: Vec<String>,
    pub anomalies: Vec<String>,
    pub reliability_score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataQualityReport {
    pub checked_at: String,
    pub agent_results: Vec<DataQualityAgentResult>,
    pub overall_score: f64,
}

// ---------- [H5] 资金流向 ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoneyFlowItem {
    pub code: String,
    pub name: String,
    pub main_net_inflow: f64,
    pub change_percent: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SectorFlowItem {
    pub sector_name: String,
    pub net_inflow: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DragonTigerSummary {
    pub stock_count: u32,
    pub trade_date: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockTradeSummary {
    pub trade_count: u32,
    pub trade_date: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarginTradingSummary {
    pub record_count: u32,
    pub trade_date: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PriceVolumeExtras {
    pub money_flow: Vec<MoneyFlowItem>,
    pub sector_flow: Vec<SectorFlowItem>,
    pub dragon_tiger: Option<DragonTigerSummary>,
    pub block_trade: Option<BlockTradeSummary>,
    pub margin_trading: Option<MarginTradingSummary>,
}

/// 事实池 — 所有数据代理的聚合输出。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FactPool {
    pub updated_at: String,
    pub trade_date: String,
    pub macro_data: Option<MacroEconomicData>,
    pub policy_events: Vec<PolicyEvent>,
    pub company_announcements: Vec<CompanyAnnouncement>,
    pub industry_news: Vec<IndustryNewsItem>,
    pub social_sentiment: Vec<SocialSentimentSnapshot>,
    pub global_markets: Option<GlobalMarketSnapshot>,
    #[serde(default)]
    pub price_volume_extras: Option<PriceVolumeExtras>,
    pub data_quality: Option<DataQualityReport>,
    pub agent_logs: Vec<DataAgentResult>,
}

// ---------- LLM 提取 ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnouncementEvent {
    pub company: String,
    pub event_type: String,
    pub magnitude: String,
    pub sentiment: f64,
    pub key_metrics: BTreeMap<String, f64>,
    pub risk_flags: Vec<String>,
    pub confidence: f64,
}

/// 中文枚举值直接按字面量映射（老数据是中文字符串）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImpactDirection {
    #[serde(rename = "利好")]
    Positive,
    #[serde(rename = "利空")]
    Negative,
    #[serde(rename = "中性")]
    Neutral,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImpactLevel {
    #[serde(rename = "重大")]
    Major,
    #[serde(rename = "中等")]
    Medium,
    #[serde(rename = "轻微")]
    Minor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeHorizon {
    #[serde(rename = "短期")]
    ShortTerm,
    #[serde(rename = "中期")]
    MidTerm,
    #[serde(rename = "长期")]
    LongTerm,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewsImpactEvent {
    pub topic: String,
    pub impact_direction: ImpactDirection,
    pub impact_level: ImpactLevel,
    pub affected_sectors: Vec<String>,
    pub affected_stocks: Vec<String>,
    pub time_horizon: TimeHorizon,
    pub confidence: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HerdingSignal {
    None,
    Moderate,
    Extreme,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SentimentIndex {
    pub overall_sentiment: f64,
    pub bull_ratio: f64,
    pub bear_ratio: f64,
    pub neutral_ratio: f64,
    pub hot_topics: Vec<String>,
    #[serde(rename = "sentimentChange24h")]
    pub sentiment_change_24h: f64,
    pub herding_signal: HerdingSignal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LLMCallLog {
    pub agent: String,
    pub model: String,
    pub latency_ms: f64,
    pub success: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LLMExtractionResult {
    pub extracted_at: String,
    pub trade_date: String,
    pub announcements: Vec<AnnouncementEvent>,
    pub news_impacts: Vec<NewsImpactEvent>,
    pub sentiment_index: Option<SentimentIndex>,
    pub llm_calls: Vec<LLMCallLog>,
}

/// FactPool 摘要（注入 user message）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FactPoolSummary {
    pub macro_summary: Option<String>,
    pub policy_summary: Option<String>,
    pub announcement_highlights: Vec<String>,
    pub industry_highlights: Vec<String>,
    pub sentiment_summary: Option<String>,
    pub global_market_summary: Option<String>,
    pub money_flow_summary: Option<String>,
}

/// Phase 11: 数据采集 Agent 配置。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataAgentConfigItem {
    pub agent_id: DataAgentId,
    pub enabled: bool,
    pub timeout_ms: u64,
    pub priority: i32,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataAgentConfigStore {
    pub version: u32,
    pub updated_at: String,
    pub agents: Vec<DataAgentConfigItem>,
}
