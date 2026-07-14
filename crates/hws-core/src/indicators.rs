//! 技术指标纯函数（移植自 service.ts 1283-1495 行）。
//!
//! 输入统一为 K 线序列（时间升序），所有函数与 TS 版逐行为对齐，
//! 包括「数据不足时的回退行为」——这是与原系统输出一致的关键。

use crate::types::{KlinePoint, SupportResistanceLevels};

pub fn average(values: &[f64]) -> f64 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    }
}

pub fn stddev(values: &[f64]) -> f64 {
    if values.len() <= 1 {
        return 0.0;
    }
    let avg = average(values);
    let variance = average(&values.iter().map(|v| (v - avg).powi(2)).collect::<Vec<_>>());
    variance.sqrt()
}

pub fn safe_divide(numerator: f64, denominator: f64) -> f64 {
    if denominator == 0.0 {
        0.0
    } else {
        numerator / denominator
    }
}

/// TS 的 round(value, digits=2)。
pub fn round_to(value: f64, digits: i32) -> f64 {
    let factor = 10f64.powi(digits);
    (value * factor).round() / factor
}

pub fn round2(value: f64) -> f64 {
    round_to(value, 2)
}

/// 均线：不足 period 根时取全部收盘均值（与 TS 一致）。
pub fn moving_average(points: &[KlinePoint], period: usize) -> f64 {
    let closes: Vec<f64> = if points.len() < period {
        points.iter().map(|p| p.close).collect()
    } else {
        points[points.len() - period..].iter().map(|p| p.close).collect()
    };
    average(&closes)
}

/// 均线斜率（%）：当前均线 vs lookback 根之前的均线。
pub fn moving_average_slope(points: &[KlinePoint], period: usize, lookback: usize) -> f64 {
    if points.len() < period + lookback {
        return 0.0;
    }
    let current = moving_average(points, period);
    let previous = moving_average(&points[..points.len() - lookback], period);
    safe_divide(current - previous, previous) * 100.0
}

/// Wilder 平滑 RSI。
pub fn rsi(points: &[KlinePoint], period: usize) -> Option<f64> {
    if points.len() < period + 1 {
        return None;
    }
    let changes: Vec<f64> = points.windows(2).map(|w| w[1].close - w[0].close).collect();
    let gains: Vec<f64> = changes.iter().map(|c| c.max(0.0)).collect();
    let losses: Vec<f64> = changes.iter().map(|c| (-c).max(0.0)).collect();

    let mut avg_gain = average(&gains[..period]);
    let mut avg_loss = average(&losses[..period]);
    for index in period..changes.len() {
        avg_gain = (avg_gain * (period - 1) as f64 + gains[index]) / period as f64;
        avg_loss = (avg_loss * (period - 1) as f64 + losses[index]) / period as f64;
    }

    if avg_loss == 0.0 {
        return Some(if avg_gain == 0.0 { 50.0 } else { 100.0 });
    }
    let rs = avg_gain / avg_loss;
    Some(100.0 - 100.0 / (1.0 + rs))
}

/// EMA 序列：种子为前 min(period, len) 个值的简单均值（与 TS 一致）。
pub fn ema_series(values: &[f64], period: usize) -> Vec<f64> {
    if values.is_empty() {
        return vec![];
    }
    let multiplier = 2.0 / (period as f64 + 1.0);
    let seed = average(&values[..period.min(values.len())]);
    let mut series = vec![seed];
    for index in 1..values.len() {
        let prev = series[index - 1];
        series.push((values[index] - prev) * multiplier + prev);
    }
    series
}

pub struct Macd {
    pub line: Option<f64>,
    pub signal: Option<f64>,
    pub histogram: Option<f64>,
}

/// MACD(12,26,9)：不足 35 根返回全 None。
pub fn macd(points: &[KlinePoint]) -> Macd {
    if points.len() < 35 {
        return Macd { line: None, signal: None, histogram: None };
    }
    let closes: Vec<f64> = points.iter().map(|p| p.close).collect();
    let ema12 = ema_series(&closes, 12);
    let ema26 = ema_series(&closes, 26);
    let macd_series: Vec<f64> = ema12.iter().zip(&ema26).map(|(a, b)| a - b).collect();
    let signal_series = ema_series(&macd_series, 9);
    let line = macd_series.last().copied();
    let signal = signal_series.last().copied();
    let histogram = match (line, signal) {
        (Some(l), Some(s)) => Some(l - s),
        _ => None,
    };
    Macd { line, signal, histogram }
}

/// ATR：最近 period 个 TrueRange 的简单均值（与 TS 一致，非 Wilder 平滑）。
pub fn atr(points: &[KlinePoint], period: usize) -> Option<f64> {
    if points.len() < period + 1 {
        return None;
    }
    let true_ranges: Vec<f64> = points
        .windows(2)
        .map(|w| {
            let prev_close = w[0].close;
            (w[1].high - w[1].low)
                .max((w[1].high - prev_close).abs())
                .max((w[1].low - prev_close).abs())
        })
        .collect();
    Some(average(&true_ranges[true_ranges.len() - period..]))
}

/// 末尾连续下跌天数。
pub fn consecutive_declines(points: &[KlinePoint]) -> u32 {
    let mut declines = 0;
    for index in (1..points.len()).rev() {
        if points[index].close < points[index - 1].close {
            declines += 1;
        } else {
            break;
        }
    }
    declines
}

/// 近 lookback 日收益率（%）；数据不足返回 None。
pub fn trailing_return(points: &[KlinePoint], lookback: usize) -> Option<f64> {
    if points.len() < lookback + 1 {
        return None;
    }
    let latest = points.last()?.close;
    let base = points[points.len() - (lookback + 1)].close;
    if base <= 0.0 {
        return None;
    }
    Some(safe_divide(latest - base, base) * 100.0)
}

/// 百分位排名：<= target 的占比；空集返回 0.5。
pub fn percentile_rank(values: &[f64], target: f64) -> f64 {
    if values.is_empty() {
        return 0.5;
    }
    let below = values.iter().filter(|v| **v <= target).count();
    below as f64 / values.len() as f64
}

/// 线性归一化到 0-100；min>=max 时返回 50。
pub fn normalize_score(value: f64, min: f64, max: f64) -> f64 {
    if max <= min {
        return 50.0;
    }
    (((value - min) / (max - min)) * 100.0).clamp(0.0, 100.0)
}

/// 百分位（0-1 或 None）→ 0-100；None/非有限返回 50。
pub fn normalize_percentile(value: Option<f64>) -> f64 {
    match value {
        Some(v) if v.is_finite() => (v * 100.0).clamp(0.0, 100.0),
        _ => 50.0,
    }
}

/// M7: 均线 + pivot 高低点 + 成交量密集区的支撑/压力位。
pub fn support_resistance(klines: &[KlinePoint], latest_price: f64) -> SupportResistanceLevels {
    const METHOD: &str = "ma_pivot_volume";
    if klines.len() < 20 {
        return SupportResistanceLevels {
            support1: round2(latest_price * 0.97),
            support2: round2(latest_price * 0.94),
            resistance1: round2(latest_price * 1.03),
            resistance2: round2(latest_price * 1.06),
            method: METHOD.into(),
        };
    }

    // 方法1: 均线
    let ma5 = moving_average(klines, 5);
    let ma20 = moving_average(klines, 20);
    let ma60 = moving_average(klines, 60);
    let ma_levels: Vec<f64> = [ma5, ma20, ma60].into_iter().filter(|v| *v > 0.0).collect();
    let mut ma_supports: Vec<f64> = ma_levels.iter().copied().filter(|v| *v < latest_price).collect();
    ma_supports.sort_by(|a, b| b.total_cmp(a));
    let mut ma_resistances: Vec<f64> = ma_levels.iter().copied().filter(|v| *v > latest_price).collect();
    ma_resistances.sort_by(|a, b| a.total_cmp(b));

    // 方法2: pivot 高低点（60日窗口）
    let recent20 = &klines[klines.len() - 20..];
    let recent60 = &klines[klines.len().saturating_sub(60)..];
    let mut pivot_highs = vec![];
    let mut pivot_lows = vec![];
    for i in 2..recent60.len().saturating_sub(2) {
        let p = &recent60[i];
        if p.high > recent60[i - 1].high
            && p.high > recent60[i - 2].high
            && p.high > recent60[i + 1].high
            && p.high > recent60[i + 2].high
        {
            pivot_highs.push(p.high);
        }
        if p.low < recent60[i - 1].low
            && p.low < recent60[i - 2].low
            && p.low < recent60[i + 1].low
            && p.low < recent60[i + 2].low
        {
            pivot_lows.push(p.low);
        }
    }
    let mut pivot_supports: Vec<f64> = pivot_lows.into_iter().filter(|v| *v < latest_price).collect();
    pivot_supports.sort_by(|a, b| b.total_cmp(a));
    let mut pivot_resistances: Vec<f64> = pivot_highs.into_iter().filter(|v| *v > latest_price).collect();
    pivot_resistances.sort_by(|a, b| a.total_cmp(b));

    // 方法3: 成交量密集区（0.5% 粒度桶）
    // TS 用 Map<number, number>，键是浮点桶价；这里用 i64 桶索引避免浮点键
    let bucket_size = latest_price * 0.005;
    let mut buckets: std::collections::HashMap<i64, f64> = std::collections::HashMap::new();
    for k in recent60 {
        let mid = (k.high + k.low) / 2.0;
        let bucket = (mid / bucket_size).round() as i64;
        *buckets.entry(bucket).or_insert(0.0) += k.volume;
    }
    let mut sorted_buckets: Vec<(f64, f64)> = buckets
        .into_iter()
        .map(|(b, v)| (b as f64 * bucket_size, v))
        .collect();
    sorted_buckets.sort_by(|a, b| b.1.total_cmp(&a.1));
    let volume_supports: Vec<f64> = sorted_buckets
        .iter()
        .filter(|(price, _)| *price < latest_price)
        .map(|(price, _)| *price)
        .take(3)
        .collect();
    let volume_resistances: Vec<f64> = sorted_buckets
        .iter()
        .filter(|(price, _)| *price > latest_price)
        .map(|(price, _)| *price)
        .take(3)
        .collect();

    // 综合（权重字段保留 TS 结构，实际只按价格距离排序）
    let low20 = recent20.iter().map(|k| k.low).fold(f64::INFINITY, f64::min);
    let high20 = recent20.iter().map(|k| k.high).fold(f64::NEG_INFINITY, f64::max);

    let mut all_supports: Vec<f64> = ma_supports
        .iter()
        .chain(pivot_supports.iter())
        .chain(volume_supports.iter())
        .copied()
        .chain(std::iter::once(low20))
        .filter(|s| *s > 0.0 && *s < latest_price)
        .collect();
    all_supports.sort_by(|a, b| b.total_cmp(a));

    let mut all_resistances: Vec<f64> = ma_resistances
        .iter()
        .chain(pivot_resistances.iter())
        .chain(volume_resistances.iter())
        .copied()
        .chain(std::iter::once(high20))
        .filter(|r| *r > 0.0 && *r > latest_price)
        .collect();
    all_resistances.sort_by(|a, b| a.total_cmp(b));

    SupportResistanceLevels {
        support1: round2(all_supports.first().copied().unwrap_or(latest_price * 0.97)),
        support2: round2(all_supports.get(1).copied().unwrap_or(latest_price * 0.94)),
        resistance1: round2(all_resistances.first().copied().unwrap_or(latest_price * 1.03)),
        resistance2: round2(all_resistances.get(1).copied().unwrap_or(latest_price * 1.06)),
        method: METHOD.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(close: f64) -> KlinePoint {
        KlinePoint {
            date: String::new(),
            open: close,
            close,
            high: close * 1.01,
            low: close * 0.99,
            volume: 1000.0,
            turnover: 0.0,
            amplitude: 0.0,
            change_percent: 0.0,
            change_amount: 0.0,
            turnover_rate: 0.0,
        }
    }

    #[test]
    fn ma_falls_back_when_insufficient() {
        let points: Vec<KlinePoint> = [10.0, 20.0, 30.0].map(k).into();
        // 不足 5 根：取全部均值
        assert_eq!(moving_average(&points, 5), 20.0);
        assert_eq!(moving_average(&points, 2), 25.0);
    }

    #[test]
    fn rsi_wilder_smoothing() {
        // 连涨：RSI=100
        let up: Vec<KlinePoint> = (1..=20).map(|i| k(i as f64)).collect();
        assert_eq!(rsi(&up, 14), Some(100.0));
        // 连跌：RSI=0
        let down: Vec<KlinePoint> = (1..=20).rev().map(|i| k(i as f64)).collect();
        assert_eq!(rsi(&down, 14), Some(0.0));
        // 数据不足
        assert_eq!(rsi(&up[..10], 14), None);
    }

    #[test]
    fn macd_requires_35_points() {
        let points: Vec<KlinePoint> = (1..=34).map(|i| k(i as f64)).collect();
        assert!(macd(&points).line.is_none());
        let points: Vec<KlinePoint> = (1..=35).map(|i| k(i as f64)).collect();
        let m = macd(&points);
        assert!(m.line.is_some() && m.signal.is_some() && m.histogram.is_some());
        // 单边上涨时 MACD 线为正
        assert!(m.line.unwrap() > 0.0);
    }

    #[test]
    fn consecutive_declines_counts_tail() {
        let closes = [10.0, 11.0, 10.5, 10.2, 10.0];
        let points: Vec<KlinePoint> = closes.map(k).into();
        assert_eq!(consecutive_declines(&points), 3);
        let rising: Vec<KlinePoint> = [1.0, 2.0, 3.0].map(k).into();
        assert_eq!(consecutive_declines(&rising), 0);
    }

    #[test]
    fn percentile_and_normalize() {
        assert_eq!(percentile_rank(&[], 5.0), 0.5);
        assert_eq!(percentile_rank(&[1.0, 2.0, 3.0, 4.0], 2.0), 0.5);
        assert_eq!(normalize_score(5.0, 0.0, 10.0), 50.0);
        assert_eq!(normalize_score(-1.0, 0.0, 10.0), 0.0);
        assert_eq!(normalize_score(11.0, 0.0, 10.0), 100.0);
        assert_eq!(normalize_score(1.0, 5.0, 5.0), 50.0);
        assert_eq!(normalize_percentile(None), 50.0);
        assert_eq!(normalize_percentile(Some(0.8)), 80.0);
    }

    #[test]
    fn support_resistance_fallback_under_20_bars() {
        let points: Vec<KlinePoint> = (1..=10).map(|i| k(i as f64)).collect();
        let sr = support_resistance(&points, 100.0);
        assert_eq!(sr.support1, 97.0);
        assert_eq!(sr.support2, 94.0);
        assert_eq!(sr.resistance1, 103.0);
        assert_eq!(sr.resistance2, 106.0);
    }

    #[test]
    fn trailing_return_math() {
        let points: Vec<KlinePoint> = [100.0, 110.0, 121.0].map(k).into();
        assert_eq!(trailing_return(&points, 2), Some(21.0));
        assert_eq!(trailing_return(&points, 5), None);
    }
}
