//! 市场与行情基础类型（对应 types.ts 1-137 行）。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketTrend {
    BullTrend,
    BearTrend,
    RangeBound,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketVolatility {
    HighVolatility,
    NormalVolatility,
    LowVolatility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketRegime {
    BullTrend,
    BearTrend,
    HighVolatility,
    LowVolatilityRange,
    NormalRange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketLiquidity {
    HighLiquidity,
    NormalLiquidity,
    LowLiquidity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketSentiment {
    Optimistic,
    Neutral,
    Pessimistic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketStyle {
    LargeCap,
    SmallCap,
    Balanced,
}

/// 交易所市场（TS: `'sh' | 'sz' | 'bj'`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Market {
    Sh,
    Sz,
    Bj,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchlistCandidate {
    pub code: String,
    pub name: String,
    pub market: Market,
    pub exchange: String,
    #[serde(default)]
    pub industry_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KlinePoint {
    pub date: String,
    pub open: f64,
    pub close: f64,
    pub high: f64,
    pub low: f64,
    pub volume: f64,
    pub turnover: f64,
    pub amplitude: f64,
    pub change_percent: f64,
    pub change_amount: f64,
    pub turnover_rate: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotQuote {
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub industry_name: Option<String>,
    pub latest_price: f64,
    pub change_percent: f64,
    pub turnover_rate: f64,
    pub high: f64,
    pub low: f64,
    pub open: f64,
    pub previous_close: f64,
    pub total_market_cap: f64,
    pub circulating_market_cap: f64,
}

/// 信号实时行情快照（v1.30.2，与生成时刻的 snapshot 分离）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalRealtime {
    pub latest_price: f64,
    pub change_percent: f64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub previous_close: f64,
    pub fetched_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketState {
    pub as_of_date: String,
    pub trend: MarketTrend,
    pub volatility: MarketVolatility,
    pub liquidity: MarketLiquidity,
    pub sentiment: MarketSentiment,
    pub style: MarketStyle,
    pub csi500_return20d: f64,
    pub annualized_volatility20d: f64,
    pub average_turnover20d: f64,
    pub rising_ratio: f64,
    #[serde(default)]
    pub volatility_percentile: Option<f64>,
    #[serde(default)]
    pub volume_percentile: Option<f64>,
    #[serde(default)]
    pub social_sentiment_score: Option<f64>,
    #[serde(default)]
    pub social_sentiment_source_count: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockSnapshot {
    pub code: String,
    pub name: String,
    pub market: Market,
    pub exchange: String,
    pub sector: String,
    pub latest_price: f64,
    pub change_percent: f64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub previous_close: f64,
    pub turnover_rate: f64,
    pub total_market_cap: f64,
    pub circulating_market_cap: f64,
    pub average_turnover_amount20d: f64,
    pub amplitude20d: f64,
    pub decline_days20d: f64,
    pub return5d: f64,
    pub return20d: f64,
    pub return60d: f64,
    pub return120d: f64,
    pub momentum_rank20d: Option<f64>,
    pub momentum_rank60d: Option<f64>,
    pub volume_breakout: f64,
    pub volatility20d: f64,
    pub volatility_rank: f64,
    pub price_position20d: f64,
    pub moving_average5: f64,
    pub moving_average20: f64,
    pub moving_average60: f64,
    pub moving_average120: f64,
    pub moving_average20_slope: f64,
    pub moving_average60_slope: f64,
    pub rsi14: Option<f64>,
    pub macd_line: Option<f64>,
    pub macd_signal: Option<f64>,
    pub macd_histogram: Option<f64>,
    pub atr14: Option<f64>,
    pub atr_percent: Option<f64>,
    pub distance_to_resistance1: Option<f64>,
    pub distance_to_support1: Option<f64>,
    pub industry_strength: Option<f64>,
    pub industry_breadth: Option<f64>,
    pub industry_return20d: Option<f64>,
    pub industry_return60d: Option<f64>,
    pub industry_trend_strength: Option<f64>,
    pub score_reason: Vec<String>,
}

/// 股票基本面快照（v1.33.0 阶段 E）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockFundamentals {
    pub code: String,
    pub pe_ratio: Option<f64>,
    pub pb_ratio: Option<f64>,
    pub total_market_cap_yi: Option<f64>,
    pub roe_percent: Option<f64>,
    pub fetched_date: String,
    pub fetched_at: String,
    pub source: FundamentalsSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FundamentalsSource {
    Tencent,
    Fallback,
}
