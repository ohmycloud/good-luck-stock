//! 个股快照与三流评分（移植自 service.ts 1831-2170 行）。

use std::collections::HashMap;

use crate::indicators::*;
use crate::types::*;

/// 行业当日强度统计（buildIndustryStrengthMap 的输出项）。
#[derive(Debug, Clone, Copy)]
pub struct IndustryStrengthStats {
    pub average_change_percent: f64,
    pub breadth: f64,
    pub rank_percentile: f64,
}

/// 行业中期趋势统计（buildIndustryTrendMap 的输出项）。
#[derive(Debug, Clone, Copy)]
pub struct IndustryTrendStats {
    pub average_return20d: f64,
    pub average_return60d: f64,
    pub rank_percentile: f64,
}

/// 行业当日强度：按行业聚合涨跌幅均值/上涨广度，并按均值排名求百分位。
pub fn build_industry_strength_map(
    stock_pool: &[WatchlistCandidate],
    quotes: &HashMap<String, SpotQuote>,
) -> HashMap<String, IndustryStrengthStats> {
    struct Agg {
        total_change: f64,
        positive: u32,
        count: u32,
    }
    let mut agg: HashMap<String, Agg> = HashMap::new();
    for candidate in stock_pool {
        let Some(quote) = quotes.get(&candidate.code) else { continue };
        let Some(industry) = quote
            .industry_name
            .clone()
            .or_else(|| candidate.industry_name.clone())
        else {
            continue;
        };
        let entry = agg.entry(industry).or_insert(Agg { total_change: 0.0, positive: 0, count: 0 });
        entry.total_change += quote.change_percent;
        entry.positive += (quote.change_percent > 0.0) as u32;
        entry.count += 1;
    }

    let mut ranked: Vec<(String, f64, f64)> = agg
        .into_iter()
        .map(|(name, a)| {
            (
                name,
                if a.count > 0 { a.total_change / a.count as f64 } else { 0.0 },
                if a.count > 0 { a.positive as f64 / a.count as f64 } else { 0.0 },
            )
        })
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));

    let len = ranked.len();
    ranked
        .into_iter()
        .enumerate()
        .map(|(index, (name, avg, breadth))| {
            let denominator = (len - 1).max(1) as f64;
            let rank = if len == 1 { 1.0 } else { 1.0 - index as f64 / denominator };
            (
                name,
                IndustryStrengthStats {
                    average_change_percent: round_to(avg, 4),
                    breadth: round_to(breadth, 4),
                    rank_percentile: round_to(rank, 4),
                },
            )
        })
        .collect()
}

/// 行业中期趋势：20/60 日收益均值，按 0.4/0.6 加权排名。
pub fn build_industry_trend_map(
    stock_pool: &[WatchlistCandidate],
    quotes: &HashMap<String, SpotQuote>,
    history_map: &HashMap<String, Vec<KlinePoint>>,
) -> HashMap<String, IndustryTrendStats> {
    struct Agg {
        total20: f64,
        count20: u32,
        total60: f64,
        count60: u32,
    }
    let mut agg: HashMap<String, Agg> = HashMap::new();
    for candidate in stock_pool {
        let industry = quotes
            .get(&candidate.code)
            .and_then(|q| q.industry_name.clone())
            .or_else(|| candidate.industry_name.clone());
        let (Some(industry), Some(history)) = (industry, history_map.get(&candidate.code)) else {
            continue;
        };
        if history.len() < 61 {
            continue;
        }
        let entry = agg.entry(industry).or_insert(Agg { total20: 0.0, count20: 0, total60: 0.0, count60: 0 });
        if let Some(r20) = trailing_return(history, 20) {
            entry.total20 += r20;
            entry.count20 += 1;
        }
        if let Some(r60) = trailing_return(history, 60) {
            entry.total60 += r60;
            entry.count60 += 1;
        }
    }

    let mut ranked: Vec<(String, f64, f64, f64)> = agg
        .into_iter()
        .filter_map(|(name, a)| {
            if a.count20 == 0 || a.count60 == 0 {
                return None;
            }
            let avg20 = a.total20 / a.count20 as f64;
            let avg60 = a.total60 / a.count60 as f64;
            Some((name, avg20, avg60, avg20 * 0.4 + avg60 * 0.6))
        })
        .collect();
    ranked.sort_by(|a, b| b.3.total_cmp(&a.3));

    let len = ranked.len();
    ranked
        .into_iter()
        .enumerate()
        .map(|(index, (name, avg20, avg60, _))| {
            let denominator = (len - 1).max(1) as f64;
            let rank = if len == 1 { 1.0 } else { 1.0 - index as f64 / denominator };
            (
                name,
                IndustryTrendStats {
                    average_return20d: round_to(avg20, 4),
                    average_return60d: round_to(avg60, 4),
                    rank_percentile: round_to(rank, 4),
                },
            )
        })
        .collect()
}

/// 横截面动量排名：20/60 日收益在候选池内的百分位（applyCrossSectionalMomentumRanks）。
pub fn apply_cross_sectional_momentum_ranks(snapshots: &mut [StockSnapshot]) {
    let r20: Vec<f64> = snapshots.iter().map(|s| s.return20d).collect();
    let r60: Vec<f64> = snapshots.iter().map(|s| s.return60d).collect();
    for s in snapshots.iter_mut() {
        s.momentum_rank20d = Some(round_to(percentile_rank(&r20, s.return20d), 4));
        s.momentum_rank60d = Some(round_to(percentile_rank(&r60, s.return60d), 4));
    }
}

/// 代码前缀 → 板块名（buildSector）。
pub fn sector_from_code(code: &str) -> &'static str {
    if code.starts_with("300") || code.starts_with("688") {
        "成长科技"
    } else if code.starts_with("60") {
        "沪市主板"
    } else if code.starts_with("002") {
        "中小盘制造"
    } else if code.starts_with("00") {
        "深市主板"
    } else {
        "中证500"
    }
}

/// 构建个股快照（buildSnapshot）。
pub fn build_snapshot(
    candidate: &WatchlistCandidate,
    quote: &SpotQuote,
    history: &[KlinePoint],
    config: &StrategyConfig,
    industry_strength_map: Option<&HashMap<String, IndustryStrengthStats>>,
    industry_trend_map: Option<&HashMap<String, IndustryTrendStats>>,
) -> StockSnapshot {
    let close_values: Vec<f64> = history.iter().map(|p| p.close).collect();
    let turnover_values: Vec<f64> = history.iter().map(|p| p.turnover).collect();
    let volatility_samples: Vec<f64> = history
        .windows(2)
        .map(|w| safe_divide(w[1].close - w[0].close, w[0].close) * 100.0)
        .collect();
    let latest = history.last();
    let first_close = history.first().map(|p| p.close).unwrap_or(quote.previous_close);
    let close_at = |n: usize| -> f64 {
        if history.len() >= n {
            history[history.len() - n].close
        } else {
            first_close
        }
    };
    let close5 = close_at(6);
    let close20 = close_at(21);
    let close60 = close_at(61);
    let close120 = close_at(121);

    let tail = |v: &[f64], n: usize| -> Vec<f64> { v[v.len().saturating_sub(n)..].to_vec() };
    let avg_turnover20 = average(&tail(&turnover_values, 20));
    let hist_tail20 = &history[history.len().saturating_sub(20)..];
    let avg_volume20 = average(&hist_tail20.iter().map(|p| p.volume).collect::<Vec<_>>());
    let amplitude20d = average(&hist_tail20.iter().map(|p| p.amplitude).collect::<Vec<_>>());
    let decline_days20d = consecutive_declines(hist_tail20);
    let volatility20d = stddev(&tail(&volatility_samples, 20)) * (252f64).sqrt();
    let volatility_rank = percentile_rank(
        &volatility_samples.iter().map(|v| v.abs()).collect::<Vec<_>>(),
        volatility_samples.last().copied().unwrap_or(0.0).abs(),
    );
    let latest_close = latest.map(|p| p.close).unwrap_or(quote.latest_price);
    let closes20 = tail(&close_values, 20);
    let max20 = closes20.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let min20 = closes20.iter().copied().fold(f64::INFINITY, f64::min);
    let position20d = if max20 == min20 { 0.5 } else { (latest_close - min20) / (max20 - min20) };

    let ma5 = round2(moving_average(history, 5));
    let ma20 = round2(moving_average(history, 20));
    let ma60 = round2(moving_average(history, 60));
    let ma120 = round2(moving_average(history, 120));
    let ma20_slope = round_to(moving_average_slope(history, 20, 5), 4);
    let ma60_slope = round_to(moving_average_slope(history, 60, 5), 4);
    let rsi14 = rsi(history, 14);
    let macd_result = macd(history);
    let atr14 = atr(history, 14);
    let sr = if history.len() >= 20 { Some(support_resistance(history, latest_close)) } else { None };

    let industry_name = quote
        .industry_name
        .clone()
        .or_else(|| candidate.industry_name.clone())
        .unwrap_or_else(|| sector_from_code(&candidate.code).to_string());
    let industry_strength = industry_strength_map.and_then(|m| m.get(&industry_name));
    let industry_trend = industry_trend_map.and_then(|m| m.get(&industry_name));

    let distance_to_resistance1 = sr
        .as_ref()
        .map(|sr| round_to(safe_divide(sr.resistance1 - latest_close, latest_close) * 100.0, 4));
    let distance_to_support1 = sr
        .as_ref()
        .map(|sr| round_to(safe_divide(latest_close - sr.support1, latest_close) * 100.0, 4));

    let mut score_reason = vec![];
    if avg_turnover20 >= config.min_turnover_amount20d {
        score_reason.push("成交额达标".to_string());
    }
    if amplitude20d >= config.min_amplitude20d {
        score_reason.push("20日振幅充足".to_string());
    }
    if decline_days20d < config.max_continuous_decline_days {
        score_reason.push("未陷入长期单边下跌".to_string());
    }
    if quote.turnover_rate > 3.0 {
        score_reason.push("换手率活跃".to_string());
    }
    if macd_result.histogram.unwrap_or(0.0) > 0.0 {
        score_reason.push("MACD 动能为正".to_string());
    }
    let rsi_val = rsi14.unwrap_or(50.0);
    if (45.0..=75.0).contains(&rsi_val) {
        score_reason.push("RSI 位于健康区间".to_string());
    }

    StockSnapshot {
        code: candidate.code.clone(),
        name: candidate.name.clone(),
        market: candidate.market,
        exchange: candidate.exchange.clone(),
        sector: industry_name,
        latest_price: quote.latest_price,
        change_percent: quote.change_percent,
        open: quote.open,
        high: quote.high,
        low: quote.low,
        previous_close: quote.previous_close,
        turnover_rate: quote.turnover_rate,
        total_market_cap: quote.total_market_cap,
        circulating_market_cap: quote.circulating_market_cap,
        average_turnover_amount20d: round2(avg_turnover20),
        amplitude20d: round2(amplitude20d),
        decline_days20d: decline_days20d as f64,
        return5d: round2(safe_divide(latest_close - close5, close5) * 100.0),
        return20d: round2(safe_divide(latest_close - close20, close20) * 100.0),
        return60d: round2(safe_divide(latest_close - close60, close60) * 100.0),
        return120d: round2(safe_divide(latest_close - close120, close120) * 100.0),
        momentum_rank20d: None,
        momentum_rank60d: None,
        volume_breakout: round_to(safe_divide(latest.map(|p| p.volume).unwrap_or(0.0), avg_volume20), 3),
        volatility20d: round2(volatility20d),
        volatility_rank: round_to(volatility_rank, 4),
        price_position20d: round_to(position20d, 4),
        moving_average5: ma5,
        moving_average20: ma20,
        moving_average60: ma60,
        moving_average120: ma120,
        moving_average20_slope: ma20_slope,
        moving_average60_slope: ma60_slope,
        rsi14: rsi14.map(|v| round_to(v, 2)),
        macd_line: macd_result.line.map(|v| round_to(v, 4)),
        macd_signal: macd_result.signal.map(|v| round_to(v, 4)),
        macd_histogram: macd_result.histogram.map(|v| round_to(v, 4)),
        atr14: atr14.map(|v| round_to(v, 4)),
        atr_percent: atr14.map(|v| round_to(safe_divide(v, latest_close) * 100.0, 4)),
        distance_to_resistance1,
        distance_to_support1,
        industry_strength: industry_strength.map(|s| round_to(s.rank_percentile, 4)),
        industry_breadth: industry_strength.map(|s| round_to(s.breadth, 4)),
        industry_return20d: industry_trend.map(|t| round_to(t.average_return20d, 4)),
        industry_return60d: industry_trend.map(|t| round_to(t.average_return60d, 4)),
        industry_trend_strength: industry_trend.map(|t| round_to(t.rank_percentile, 4)),
        score_reason,
    }
}

/// 技术分（buildTechnicalScore）。
pub fn build_technical_score(s: &StockSnapshot) -> TechnicalScore {
    let latest_price = s.latest_price;
    let ma120 = if s.moving_average120 != 0.0 { s.moving_average120 } else { s.moving_average60 };
    let ma20_slope = if s.moving_average20_slope.is_finite() { s.moving_average20_slope } else { 0.0 };
    let ma60_slope = if s.moving_average60_slope.is_finite() { s.moving_average60_slope } else { 0.0 };
    let rsi14 = s.rsi14.unwrap_or(50.0);
    let macd_line = s.macd_line.unwrap_or(0.0);
    let macd_signal = s.macd_signal.unwrap_or(0.0);
    let macd_histogram = s.macd_histogram.unwrap_or(0.0);
    let atr_percent = s.atr_percent.unwrap_or(4.0);

    let trend = normalize_score(
        (latest_price > s.moving_average20) as u8 as f64
            + (latest_price > s.moving_average60) as u8 as f64
            + (latest_price > ma120) as u8 as f64
            + normalize_score(ma20_slope, -5.0, 5.0) / 100.0
            + normalize_score(ma60_slope, -5.0, 5.0) / 100.0,
        0.0,
        5.0,
    );
    let momentum_confirmation = average(&[
        normalize_score(macd_histogram * 100.0, -15.0, 15.0),
        normalize_score(macd_line - macd_signal, -0.8, 0.8),
        normalize_score(rsi14, 35.0, 75.0),
    ]);
    let resistance_buffer = match s.distance_to_resistance1 {
        None => 50.0,
        Some(d) => normalize_score(d, 0.5, 12.0),
    };
    let support_buffer = match s.distance_to_support1 {
        None => 50.0,
        Some(d) => normalize_score(12.0 - d, 0.0, 12.0),
    };
    let structure = average(&[
        normalize_score(s.price_position20d, 0.35, 0.95),
        normalize_score(s.return20d, -12.0, 20.0),
        resistance_buffer,
        support_buffer,
    ]);
    let participation = average(&[
        normalize_score(s.volume_breakout, 0.7, 2.5),
        normalize_score(s.turnover_rate, 1.0, 10.0),
        normalize_score(s.average_turnover_amount20d, 50_000_000.0, 3_000_000_000.0),
    ]);
    let risk_penalty = average(&[
        normalize_score(8.0 - atr_percent, 0.0, 8.0),
        normalize_score(1.0 - s.volatility_rank, 0.0, 1.0),
        normalize_score(12.0 - s.return5d, 0.0, 12.0),
    ]);
    let total = 0.30 * trend
        + 0.20 * momentum_confirmation
        + 0.25 * structure
        + 0.15 * participation
        + 0.10 * risk_penalty;

    TechnicalScore {
        total: round2(total),
        trend: round2(trend),
        momentum_confirmation: round2(momentum_confirmation),
        structure: round2(structure),
        participation: round2(participation),
        risk: round2(risk_penalty),
        absolute: round2(average(&[trend, structure])),
        relative: round2(average(&[momentum_confirmation, risk_penalty])),
        sector: round2(participation),
        notes: vec![
            if s.latest_price > s.moving_average20 { "站上 MA20" } else { "仍在 MA20 下方" }.to_string(),
            if macd_histogram >= 0.0 { "MACD 动能为正" } else { "MACD 动能转弱" }.to_string(),
            if rsi14 > 75.0 {
                "RSI 偏热，警惕追高"
            } else if rsi14 < 35.0 {
                "RSI 偏弱，需等待修复"
            } else {
                "RSI 位于健康区间"
            }
            .to_string(),
            if s.distance_to_resistance1.is_some_and(|d| d < 2.0) {
                "接近上方阻力位"
            } else {
                "上方阻力压力可控"
            }
            .to_string(),
            if s.volume_breakout > 1.0 { "量能放大" } else { "量能一般" }.to_string(),
        ],
    }
}

/// 量化分（buildQuantScore）——权重随市场体制动态调整后归一。
pub fn build_quant_score(s: &StockSnapshot, m: &MarketState) -> QuantScore {
    let return120d = if s.return120d.is_finite() { s.return120d } else { s.return60d };
    let atr_percent = s.atr_percent.unwrap_or(4.0);
    let ma20 = if s.moving_average20 != 0.0 { s.moving_average20 } else { s.latest_price };
    let ma60 = if s.moving_average60 != 0.0 { s.moving_average60 } else { s.latest_price };

    let mut momentum_weight = 0.25;
    let mut mean_reversion_weight = 0.10;
    let mut stability_weight = 0.15;
    if m.trend == MarketTrend::BullTrend {
        momentum_weight *= 1.2;
        mean_reversion_weight *= 0.8;
    }
    if m.trend == MarketTrend::BearTrend {
        momentum_weight *= 0.8;
        mean_reversion_weight *= 1.2;
    }
    if m.volatility == MarketVolatility::HighVolatility {
        stability_weight *= 1.3;
    }

    let cross_sectional_weight = 0.20;
    let liquidity_weight = 0.15;
    let industry_weight = 0.15;
    let fixed: f64 = cross_sectional_weight + liquidity_weight + industry_weight;
    let dynamic_sum: f64 = momentum_weight + mean_reversion_weight + stability_weight;
    let target: f64 = 1.0 - fixed;
    if dynamic_sum > 0.0 && (dynamic_sum - target).abs() > 0.001 {
        let scale = target / dynamic_sum;
        momentum_weight *= scale;
        mean_reversion_weight *= scale;
        stability_weight *= scale;
    }

    let medium_term_momentum = average(&[
        normalize_score(s.return20d, -20.0, 25.0),
        normalize_score(s.return60d, -25.0, 35.0),
        normalize_score(return120d, -30.0, 45.0),
    ]);
    let cross_sectional_strength = average(&[
        normalize_percentile(s.momentum_rank20d),
        normalize_percentile(s.momentum_rank60d),
        normalize_percentile(Some(1.0 - s.volatility_rank)),
        normalize_score(s.volume_breakout, 0.7, 2.4),
        normalize_score(s.price_position20d, 0.2, 0.95),
    ]);
    let liquidity_quality = average(&[
        normalize_score(s.average_turnover_amount20d, 50_000_000.0, 3_000_000_000.0),
        normalize_score(s.turnover_rate, 1.0, 10.0),
        normalize_score(s.volume_breakout, 0.8, 2.2),
    ]);
    let stability = average(&[
        normalize_score(1.0 - s.volatility_rank, 0.0, 1.0),
        normalize_score(8.0 - atr_percent, 0.0, 8.0),
        normalize_score(20.0 - s.return5d.abs(), 0.0, 20.0),
    ]);
    let mean_reversion = average(&[
        normalize_score(1.0 - safe_divide(s.latest_price - ma20, ma20), -0.15, 0.15),
        normalize_score(1.0 - safe_divide(s.latest_price - ma60, ma60), -0.3, 0.3),
    ]);
    let industry_strength = average(&[
        normalize_percentile(s.industry_strength),
        normalize_percentile(s.industry_breadth),
        normalize_percentile(s.industry_trend_strength),
        normalize_score(s.industry_return20d.unwrap_or(0.0), -15.0, 20.0),
        normalize_score(s.industry_return60d.unwrap_or(0.0), -20.0, 30.0),
    ]);

    let total = momentum_weight * medium_term_momentum
        + cross_sectional_weight * cross_sectional_strength
        + liquidity_weight * liquidity_quality
        + stability_weight * stability
        + mean_reversion_weight * mean_reversion
        + industry_weight * industry_strength;

    QuantScore {
        total: round2(total),
        medium_term_momentum: round2(medium_term_momentum),
        cross_sectional_strength: round2(cross_sectional_strength),
        liquidity_quality: round2(liquidity_quality),
        stability: round2(stability),
        mean_reversion: round2(mean_reversion),
        momentum: round2(medium_term_momentum),
        volume_breakout: round2(cross_sectional_strength),
        volatility: round2(stability),
        liquidity: round2(liquidity_quality),
        value: round2(mean_reversion),
        notes: vec![
            if s.return60d > 0.0 { "中期动量保持为正" } else { "中期动量偏弱" }.to_string(),
            if s.volume_breakout > 1.0 { "量能活跃，具备横截面优势" } else { "量能未明显放大" }.to_string(),
            if s.average_turnover_amount20d > 200_000_000.0 { "流动性充足" } else { "流动性一般" }.to_string(),
            if s.industry_trend_strength.unwrap_or(0.0) >= 0.7 {
                "所属行业处于中期强势趋势"
            } else if s.industry_strength.unwrap_or(0.0) >= 0.7 {
                "所属行业当日强势，但趋势仍需确认"
            } else {
                "所属行业强度一般"
            }
            .to_string(),
            if s.return5d.abs() > 10.0 { "短期波动偏大，警惕动量崩塌" } else { "短期波动仍可接受" }.to_string(),
        ],
    }
}

/// 候选池预筛分（buildCandidatePoolScore）。
pub fn build_candidate_pool_score(s: &StockSnapshot) -> f64 {
    let return120d = if s.return120d.is_finite() { s.return120d } else { s.return60d };
    let ma20_slope = if s.moving_average20_slope.is_finite() { s.moving_average20_slope } else { 0.0 };
    let ma60_slope = if s.moving_average60_slope.is_finite() { s.moving_average60_slope } else { 0.0 };
    let atr_percent = s.atr_percent.unwrap_or(4.0);
    let medium_term_momentum = average(&[
        normalize_score(s.return20d, -20.0, 25.0),
        normalize_score(s.return60d, -25.0, 35.0),
        normalize_score(return120d, -30.0, 45.0),
    ]);
    let technical_structure = average(&[
        normalize_score(s.price_position20d, 0.25, 0.95),
        normalize_score(ma20_slope, -5.0, 5.0),
        normalize_score(ma60_slope, -5.0, 5.0),
    ]);
    let liquidity_quality = average(&[
        normalize_score(s.average_turnover_amount20d, 50_000_000.0, 3_000_000_000.0),
        normalize_score(s.turnover_rate, 1.0, 10.0),
        normalize_score(s.volume_breakout, 0.8, 2.2),
    ]);
    let stability = average(&[
        normalize_score(1.0 - s.volatility_rank, 0.0, 1.0),
        normalize_score(8.0 - atr_percent, 0.0, 8.0),
        normalize_score(15.0 - s.return5d.abs(), 0.0, 15.0),
    ]);
    let industry_strength = average(&[
        normalize_percentile(s.industry_strength),
        normalize_percentile(s.industry_breadth),
        normalize_percentile(s.industry_trend_strength),
        normalize_score(s.industry_return20d.unwrap_or(0.0), -15.0, 20.0),
        normalize_score(s.industry_return60d.unwrap_or(0.0), -20.0, 30.0),
    ]);
    round_to(
        0.30 * medium_term_momentum
            + 0.20 * technical_structure
            + 0.20 * liquidity_quality
            + 0.15 * stability
            + 0.15 * industry_strength,
        4,
    )
}

/// 旧版公式模拟专家评分（buildExpertScoreFallback，LLM 不可用时的降级）。
pub fn build_expert_score_fallback(s: &StockSnapshot, m: &MarketState) -> ExpertScore {
    // [P2-19] 钳位确保 bullish + bearish <= 45
    let raw_bullish = (15.0 + s.return20d / 2.0 + s.price_position20d * 10.0).round().max(5.0) as i64;
    let raw_bearish = (10.0 - s.return20d / 4.0 + s.decline_days20d / 3.0).round().max(2.0) as i64;
    let bullish_count = raw_bullish.min(40) as u32;
    let bearish_count = (raw_bearish.min(45 - bullish_count as i64)).max(0) as u32;
    let neutral_count = 45 - bullish_count - bearish_count;
    let consensus = safe_divide(bullish_count as f64, (bullish_count + bearish_count) as f64);
    let mut score = consensus * 100.0;
    if m.trend == MarketTrend::BullTrend {
        score += 4.0;
    }
    if m.trend == MarketTrend::BearTrend {
        score -= 6.0;
    }
    if s.volume_breakout > 1.2 {
        score += 3.0;
    }
    if s.decline_days20d > 10.0 {
        score -= 5.0;
    }

    ExpertScore {
        bullish_count,
        bearish_count,
        neutral_count,
        consensus: round_to(consensus, 4),
        score: round2(score.clamp(0.0, 100.0)),
        highlights: s.score_reason.iter().take(3).cloned().collect(),
        risks: vec![
            if s.decline_days20d >= 10.0 {
                "近20日连续下跌时间偏长"
            } else {
                "暂无显著结构风险"
            }
            .to_string(),
            if s.volatility20d > 35.0 {
                "波动率偏高，需控制仓位"
            } else {
                "波动率在可接受区间"
            }
            .to_string(),
        ],
        votes: vec![],
        llm_success_count: 0,
        llm_fallback_count: None,
        rule_fallback_count: None,
        fallback_count: 0,
        is_simulated: true,
    }
}

/// 测试夹具（fusion.rs 的测试也复用；仅在测试构建下编译）。
#[cfg(test)]
pub mod tests_support {
    use crate::types::*;

    pub fn snapshot_fixture() -> StockSnapshot {
        StockSnapshot {
            code: "600000".into(),
            name: "测试".into(),
            market: Market::Sh,
            exchange: "上海证券交易所".into(),
            sector: "银行".into(),
            latest_price: 11.0,
            change_percent: 1.5,
            open: 10.8,
            high: 11.2,
            low: 10.7,
            previous_close: 10.84,
            turnover_rate: 4.0,
            total_market_cap: 2000.0,
            circulating_market_cap: 1800.0,
            average_turnover_amount20d: 500_000_000.0,
            amplitude20d: 3.0,
            decline_days20d: 1.0,
            return5d: 3.0,
            return20d: 8.0,
            return60d: 15.0,
            return120d: 20.0,
            momentum_rank20d: Some(0.8),
            momentum_rank60d: Some(0.75),
            volume_breakout: 1.4,
            volatility20d: 25.0,
            volatility_rank: 0.4,
            price_position20d: 0.85,
            moving_average5: 10.9,
            moving_average20: 10.5,
            moving_average60: 10.0,
            moving_average120: 9.5,
            moving_average20_slope: 1.2,
            moving_average60_slope: 0.8,
            rsi14: Some(62.0),
            macd_line: Some(0.15),
            macd_signal: Some(0.10),
            macd_histogram: Some(0.05),
            atr14: Some(0.35),
            atr_percent: Some(3.2),
            distance_to_resistance1: Some(4.0),
            distance_to_support1: Some(3.0),
            industry_strength: Some(0.7),
            industry_breadth: Some(0.6),
            industry_return20d: Some(5.0),
            industry_return60d: Some(10.0),
            industry_trend_strength: Some(0.75),
            score_reason: vec!["成交额达标".into()],
        }
    }

    pub fn market_fixture(trend: MarketTrend) -> MarketState {
        MarketState {
            as_of_date: "2026-07-14".into(),
            trend,
            volatility: MarketVolatility::NormalVolatility,
            liquidity: MarketLiquidity::NormalLiquidity,
            sentiment: MarketSentiment::Neutral,
            style: MarketStyle::Balanced,
            csi500_return20d: 3.0,
            annualized_volatility20d: 20.0,
            average_turnover20d: 100_000_000_000.0,
            rising_ratio: 0.55,
            volatility_percentile: Some(0.5),
            volume_percentile: Some(0.5),
            social_sentiment_score: None,
            social_sentiment_source_count: None,
        }
    }

    /// 策略配置夹具：阈值取原项目默认（strategy.json）量级。
    pub fn strategy_fixture() -> StrategyConfig {
        use std::collections::BTreeMap;
        let regimes = [
            MarketRegime::BullTrend,
            MarketRegime::BearTrend,
            MarketRegime::HighVolatility,
            MarketRegime::LowVolatilityRange,
            MarketRegime::NormalRange,
        ];
        let mut market_thresholds = BTreeMap::new();
        let mut fusion_weights_by_regime = BTreeMap::new();
        for r in regimes {
            market_thresholds.insert(
                r,
                Thresholds {
                    min_composite_score: 72.0,
                    min_expert_consensus: 0.55,
                    min_technical_score: 60.0,
                    min_quant_score: 55.0,
                },
            );
            fusion_weights_by_regime.insert(
                r,
                FusionWeights { expert: 0.4, technical: 0.35, quant: 0.25 },
            );
        }
        StrategyConfig {
            max_positions: 5,
            max_single_position: 0.3,
            max_total_position: 1.0,
            stop_loss_percent: 5.0,
            intraday_auto_close_loss_percent: Some(3.0),
            intraday_auto_close_profit_percent: Some(5.0),
            take_profit_percent1: 8.0,
            take_profit_percent2: 15.0,
            max_hold_days: 10,
            min_turnover_amount20d: 100_000_000.0,
            min_amplitude20d: 1.5,
            max_continuous_decline_days: 12,
            market_thresholds,
            fusion_weights_by_regime,
            low_liquidity_guardrail: LowLiquidityGuardrail {
                volume_percentile_threshold: 0.2,
                crisis_rising_ratio_threshold: 0.35,
                score_penalty: 5.0,
                max_position_ratio: 0.65,
                crisis_max_position_ratio: 0.35,
            },
            trailing_stop: TrailingStopConfig { activation_percent: 6.0, pullback_percent: 3.0 },
            portfolio_risk_limits: PortfolioRiskLimits {
                max_daily_loss_percent: 3.0,
                max_weekly_loss_percent: 6.0,
                max_monthly_loss_percent: 10.0,
                max_drawdown_percent: 15.0,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::tests_support::{market_fixture, snapshot_fixture};

    #[test]
    fn technical_score_strong_stock_scores_high() {
        let t = build_technical_score(&snapshot_fixture());
        // 全维度健康的股票技术分应在 60-90 区间
        assert!(t.total > 60.0 && t.total < 90.0, "total = {}", t.total);
        // 价格在三条均线上方 + 斜率为正 → trend 高分
        assert!(t.trend > 60.0);
        // 分量与权重合成一致
        let recomputed = 0.30 * t.trend
            + 0.20 * t.momentum_confirmation
            + 0.25 * t.structure
            + 0.15 * t.participation
            + 0.10 * t.risk;
        assert!((t.total - round2(recomputed)).abs() < 0.02);
    }

    #[test]
    fn quant_weights_shift_with_regime() {
        let s = snapshot_fixture();
        let bull = build_quant_score(&s, &market_fixture(MarketTrend::BullTrend));
        let bear = build_quant_score(&s, &market_fixture(MarketTrend::BearTrend));
        // 体制不同 → 动态权重不同 → 总分不同
        // （注意：与 TS 版一致，mean_reversion 对站上均线的股票几乎恒为满分，
        //   熊市加权均值回归后总分反而更高——这是原系统的既有行为，非 bug）
        assert_ne!(bull.total, bear.total);
        // 分量本身与体制无关
        assert_eq!(bull.medium_term_momentum, bear.medium_term_momentum);
        assert_eq!(bull.stability, bear.stability);
    }

    #[test]
    fn expert_fallback_counts_clamped() {
        let mut s = snapshot_fixture();
        s.return20d = 100.0; // 极端值触发钳位
        s.price_position20d = 1.0;
        let e = build_expert_score_fallback(&s, &market_fixture(MarketTrend::BullTrend));
        assert!(e.bullish_count <= 40);
        assert_eq!(e.bullish_count + e.bearish_count + e.neutral_count, 45);
        assert!(e.is_simulated);
        assert!(e.score <= 100.0);
    }

    #[test]
    fn cross_sectional_ranks_are_percentiles() {
        let mut snapshots = vec![snapshot_fixture(), snapshot_fixture(), snapshot_fixture()];
        snapshots[0].return20d = -5.0;
        snapshots[1].return20d = 5.0;
        snapshots[2].return20d = 15.0;
        apply_cross_sectional_momentum_ranks(&mut snapshots);
        assert!(snapshots[0].momentum_rank20d.unwrap() < snapshots[2].momentum_rank20d.unwrap());
        assert_eq!(snapshots[2].momentum_rank20d, Some(1.0));
    }

    #[test]
    fn sector_mapping() {
        assert_eq!(sector_from_code("300750"), "成长科技");
        assert_eq!(sector_from_code("688111"), "成长科技");
        assert_eq!(sector_from_code("600519"), "沪市主板");
        assert_eq!(sector_from_code("002415"), "中小盘制造");
        assert_eq!(sector_from_code("000001"), "深市主板");
    }
}
