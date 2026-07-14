//! 市场状态判定（移植自 service.ts 1497-1660、2173-2190、2527- 行）。

use crate::indicators::{average, percentile_rank, round_to, round2, safe_divide, stddev};
use crate::types::*;

/// 常量与 TS 版一致（service.ts:2925-2926）。
pub const EXTREME_LOW_EXPERT_CONSENSUS: f64 = 0.42;
pub const BULL_TREND_WEAK_BREADTH_THRESHOLD: f64 = 0.45;

pub fn detect_trend(return20d: f64, sentiment_score: f64, sentiment_source_count: u32) -> MarketTrend {
    if return20d > 5.0 && sentiment_source_count >= 2 && sentiment_score < -0.2 {
        return MarketTrend::RangeBound;
    }
    if return20d > 5.0 {
        return MarketTrend::BullTrend;
    }
    if return20d < -5.0 && sentiment_source_count >= 2 && sentiment_score > 0.2 {
        return MarketTrend::RangeBound;
    }
    if return20d < -5.0 {
        return MarketTrend::BearTrend;
    }
    MarketTrend::RangeBound
}

pub fn detect_volatility(vol: f64, percentile: Option<f64>) -> MarketVolatility {
    if let Some(p) = percentile {
        if p > 0.75 {
            return MarketVolatility::HighVolatility;
        }
        if p < 0.25 {
            return MarketVolatility::LowVolatility;
        }
        return MarketVolatility::NormalVolatility;
    }
    if vol > 30.0 {
        MarketVolatility::HighVolatility
    } else if vol < 18.0 {
        MarketVolatility::LowVolatility
    } else {
        MarketVolatility::NormalVolatility
    }
}

pub fn detect_liquidity(avg_turnover20d: f64, percentile: Option<f64>) -> MarketLiquidity {
    if let Some(p) = percentile {
        if p > 0.75 {
            return MarketLiquidity::HighLiquidity;
        }
        if p < 0.25 {
            return MarketLiquidity::LowLiquidity;
        }
        return MarketLiquidity::NormalLiquidity;
    }
    if avg_turnover20d > 180_000_000_000.0 {
        MarketLiquidity::HighLiquidity
    } else if avg_turnover20d < 90_000_000_000.0 {
        MarketLiquidity::LowLiquidity
    } else {
        MarketLiquidity::NormalLiquidity
    }
}

pub fn detect_sentiment(rising_ratio: f64, social_score: f64, social_source_count: u32) -> MarketSentiment {
    if social_source_count >= 2 {
        let combined = rising_ratio - 0.5 + social_score * 0.5;
        if combined > 0.1 {
            return MarketSentiment::Optimistic;
        }
        if combined < -0.1 {
            return MarketSentiment::Pessimistic;
        }
        return MarketSentiment::Neutral;
    }
    if rising_ratio > 0.6 {
        MarketSentiment::Optimistic
    } else if rising_ratio < 0.4 {
        MarketSentiment::Pessimistic
    } else {
        MarketSentiment::Neutral
    }
}

pub fn detect_style(avg_return20d: f64) -> MarketStyle {
    if avg_return20d > 2.0 {
        MarketStyle::SmallCap
    } else if avg_return20d < -2.0 {
        MarketStyle::LargeCap
    } else {
        MarketStyle::Balanced
    }
}

/// 舆情聚合输入（来自 FactPool，M4 阶段可传 (0,0)）。
#[derive(Debug, Clone, Copy, Default)]
pub struct SocialSentimentInput {
    pub score: f64,
    pub source_count: u32,
}

/// 构建市场状态（buildMarketState 的纯函数版；as_of_date 由调用方传入）。
pub fn build_market_state(
    as_of_date: &str,
    stock_returns: &[f64],
    index_history: &[IndexHistoryItem],
    social: SocialSentimentInput,
) -> MarketState {
    let rising_ratio = safe_divide(
        stock_returns.iter().filter(|v| **v > 0.0).count() as f64,
        stock_returns.len() as f64,
    );
    let avg_return20d = average(stock_returns);

    if index_history.is_empty() {
        return MarketState {
            as_of_date: as_of_date.to_string(),
            trend: MarketTrend::RangeBound,
            volatility: MarketVolatility::NormalVolatility,
            liquidity: MarketLiquidity::NormalLiquidity,
            sentiment: detect_sentiment(rising_ratio, social.score, social.source_count),
            style: detect_style(avg_return20d),
            csi500_return20d: 0.0,
            annualized_volatility20d: 0.0,
            average_turnover20d: 0.0,
            rising_ratio: round_to(rising_ratio, 4),
            volatility_percentile: None,
            volume_percentile: None,
            social_sentiment_score: Some(round_to(social.score, 4)),
            social_sentiment_source_count: Some(social.source_count),
        };
    }

    let closes: Vec<f64> = index_history.iter().map(|i| i.close).filter(|v| v.is_finite()).collect();
    let turnovers: Vec<f64> = index_history.iter().map(|i| i.turnover).filter(|v| v.is_finite()).collect();
    let returns: Vec<f64> = closes.windows(2).map(|w| safe_divide(w[1] - w[0], w[0])).collect();
    let csi500_return20d = if closes.len() >= 21 {
        let last = closes[closes.len() - 1];
        let base = closes[closes.len() - 21];
        safe_divide(last - base, base) * 100.0
    } else {
        0.0
    };
    let annualized_volatility20d =
        stddev(&returns[returns.len().saturating_sub(20)..]) * (252f64).sqrt() * 100.0;
    let average_turnover20d = average(&turnovers[turnovers.len().saturating_sub(20)..]);

    // 波动率百分位：滚动 20 日窗口年化波动率的历史分布
    let historical_volatilities: Vec<f64> = if returns.len() >= 40 {
        (0..(returns.len() - 19).min(252))
            .filter_map(|i| {
                let start = returns.len().checked_sub(20 + i)?;
                Some(stddev(&returns[start..start + 20]) * (252f64).sqrt() * 100.0)
            })
            .collect()
    } else {
        vec![]
    };
    let volatility_percentile = if historical_volatilities.len() >= 20 {
        percentile_rank(&historical_volatilities, annualized_volatility20d)
    } else {
        0.5
    };

    let volume_percentile = if turnovers.len() >= 20 {
        percentile_rank(
            &turnovers[turnovers.len().saturating_sub(252)..],
            turnovers.last().copied().unwrap_or(0.0),
        )
    } else {
        0.5
    };

    MarketState {
        as_of_date: as_of_date.to_string(),
        trend: detect_trend(csi500_return20d, social.score, social.source_count),
        volatility: detect_volatility(annualized_volatility20d, Some(volatility_percentile)),
        liquidity: detect_liquidity(average_turnover20d, Some(volume_percentile)),
        sentiment: detect_sentiment(rising_ratio, social.score, social.source_count),
        style: detect_style(avg_return20d),
        csi500_return20d: round2(csi500_return20d),
        annualized_volatility20d: round2(annualized_volatility20d),
        average_turnover20d: round2(average_turnover20d),
        rising_ratio: round_to(rising_ratio, 4),
        volatility_percentile: Some(round_to(volatility_percentile, 4)),
        volume_percentile: Some(round_to(volume_percentile, 4)),
        social_sentiment_score: Some(round_to(social.score, 4)),
        social_sentiment_source_count: Some(social.source_count),
    }
}

/// 市场体制判定（getMarketRegime）。
pub fn market_regime(m: &MarketState) -> MarketRegime {
    if m.trend == MarketTrend::BullTrend
        && (m.rising_ratio < BULL_TREND_WEAK_BREADTH_THRESHOLD
            || m.sentiment == MarketSentiment::Pessimistic)
    {
        return MarketRegime::NormalRange;
    }
    match (m.trend, m.volatility) {
        (MarketTrend::BullTrend, _) => MarketRegime::BullTrend,
        (MarketTrend::BearTrend, _) => MarketRegime::BearTrend,
        (_, MarketVolatility::HighVolatility) => MarketRegime::HighVolatility,
        (_, MarketVolatility::LowVolatility) => MarketRegime::LowVolatilityRange,
        _ => MarketRegime::NormalRange,
    }
}

/// 流动性危机：缩量 + 普跌 + 悲观共振。
pub fn is_liquidity_crisis(m: &MarketState, config: &StrategyConfig) -> bool {
    let volume_pct = m.volume_percentile.unwrap_or(0.5);
    let broad_weakness = m.rising_ratio < config.low_liquidity_guardrail.crisis_rising_ratio_threshold;
    volume_pct < config.low_liquidity_guardrail.volume_percentile_threshold
        && broad_weakness
        && m.sentiment == MarketSentiment::Pessimistic
}

/// 低流动性护栏（未达危机级别）。
pub fn is_low_liquidity_guardrail(m: &MarketState, config: &StrategyConfig) -> bool {
    let volume_pct = m.volume_percentile.unwrap_or(0.5);
    volume_pct < config.low_liquidity_guardrail.volume_percentile_threshold
        && !is_liquidity_crisis(m, config)
}

/// 市场级风控评估（evaluateMarketLevelRisk；checked_at 由调用方传入）。
pub fn evaluate_market_level_risk(
    m: &MarketState,
    config: &StrategyConfig,
    checked_at: &str,
) -> MarketLevelRiskState {
    let extreme_bear = m.trend == MarketTrend::BearTrend && m.csi500_return20d < -10.0;
    let extreme_volatility = m.volatility_percentile.unwrap_or(0.5) > 0.95;
    let liquidity_crisis = is_liquidity_crisis(m, config);
    let low_liquidity = is_low_liquidity_guardrail(m, config);
    MarketLevelRiskState {
        extreme_bear_active: extreme_bear,
        extreme_volatility_active: extreme_volatility,
        liquidity_crisis_active: liquidity_crisis,
        low_liquidity_active: low_liquidity,
        // 与 TS 一致：跟随用户配置，不再被护栏压低
        effective_max_position_ratio: config.max_total_position,
        new_positions_allowed: !extreme_bear && !liquidity_crisis,
        buy_allowed: !liquidity_crisis,
        checked_at: checked_at.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trend_detection_with_sentiment_override() {
        assert_eq!(detect_trend(6.0, 0.0, 0), MarketTrend::BullTrend);
        // 涨 6% 但两个以上舆情源显著看空 → 降级震荡
        assert_eq!(detect_trend(6.0, -0.3, 2), MarketTrend::RangeBound);
        assert_eq!(detect_trend(-6.0, 0.0, 0), MarketTrend::BearTrend);
        assert_eq!(detect_trend(-6.0, 0.3, 2), MarketTrend::RangeBound);
        assert_eq!(detect_trend(3.0, 0.0, 0), MarketTrend::RangeBound);
    }

    #[test]
    fn volatility_percentile_priority() {
        // 有百分位时忽略绝对阈值
        assert_eq!(detect_volatility(40.0, Some(0.5)), MarketVolatility::NormalVolatility);
        assert_eq!(detect_volatility(10.0, Some(0.8)), MarketVolatility::HighVolatility);
        assert_eq!(detect_volatility(10.0, Some(0.1)), MarketVolatility::LowVolatility);
        // 无百分位回退固定阈值
        assert_eq!(detect_volatility(31.0, None), MarketVolatility::HighVolatility);
        assert_eq!(detect_volatility(17.0, None), MarketVolatility::LowVolatility);
        assert_eq!(detect_volatility(25.0, None), MarketVolatility::NormalVolatility);
    }

    #[test]
    fn sentiment_combined_scoring() {
        // 两个以上舆情源：组合分
        assert_eq!(detect_sentiment(0.5, 0.3, 2), MarketSentiment::Optimistic); // 0 + 0.15 > 0.1
        assert_eq!(detect_sentiment(0.5, -0.3, 2), MarketSentiment::Pessimistic);
        assert_eq!(detect_sentiment(0.5, 0.1, 2), MarketSentiment::Neutral);
        // 无舆情源：纯广度
        assert_eq!(detect_sentiment(0.65, 0.0, 0), MarketSentiment::Optimistic);
        assert_eq!(detect_sentiment(0.35, 0.0, 0), MarketSentiment::Pessimistic);
    }

    #[test]
    fn regime_bull_with_weak_breadth_downgrades() {
        let mut m = MarketState {
            as_of_date: "2026-07-14".into(),
            trend: MarketTrend::BullTrend,
            volatility: MarketVolatility::NormalVolatility,
            liquidity: MarketLiquidity::NormalLiquidity,
            sentiment: MarketSentiment::Neutral,
            style: MarketStyle::Balanced,
            csi500_return20d: 8.0,
            annualized_volatility20d: 20.0,
            average_turnover20d: 0.0,
            rising_ratio: 0.6,
            volatility_percentile: None,
            volume_percentile: None,
            social_sentiment_score: None,
            social_sentiment_source_count: None,
        };
        assert_eq!(market_regime(&m), MarketRegime::BullTrend);
        // 广度 < 0.45 → 降级 normal_range
        m.rising_ratio = 0.4;
        assert_eq!(market_regime(&m), MarketRegime::NormalRange);
        // 悲观情绪同样降级
        m.rising_ratio = 0.6;
        m.sentiment = MarketSentiment::Pessimistic;
        assert_eq!(market_regime(&m), MarketRegime::NormalRange);
    }

    #[test]
    fn empty_index_history_falls_back() {
        let m = build_market_state("2026-07-14", &[1.0, -1.0, 2.0], &[], SocialSentimentInput::default());
        assert_eq!(m.trend, MarketTrend::RangeBound);
        assert_eq!(m.csi500_return20d, 0.0);
        assert!((m.rising_ratio - 0.6667).abs() < 1e-4);
        assert!(m.volatility_percentile.is_none());
    }

    #[test]
    fn market_state_from_index_history() {
        // 40 天缓涨指数（每日 +0.5%），成交额恒定
        let history: Vec<IndexHistoryItem> = (0..40)
            .map(|i| IndexHistoryItem {
                date: format!("2026-01-{:02}", i + 1),
                close: 8000.0 * 1.005f64.powi(i),
                turnover: 100_000_000_000.0,
            })
            .collect();
        let m = build_market_state("2026-07-14", &[1.0, 2.0, 3.0], &history, SocialSentimentInput::default());
        // 20 日累计约 +10.5% → 牛市趋势
        assert_eq!(m.trend, MarketTrend::BullTrend);
        assert!(m.csi500_return20d > 10.0 && m.csi500_return20d < 11.0);
        // 全部上涨 → rising_ratio = 1
        assert_eq!(m.rising_ratio, 1.0);
        assert!(m.volume_percentile.is_some());
    }
}
