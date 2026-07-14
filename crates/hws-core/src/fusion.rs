//! 信号融合与 Conviction Filter（移植自 service.ts 2192-2450、3004-3037 行）。
//!
//! LLM 专家投票在 hws-engine（M5）；本模块接收已就绪的 ExpertScore，
//! 完成融合评分 → veto/watch 检查 → 动作判定 → 建仓参数。

use crate::indicators::{average, round_to, round2, safe_divide};
use crate::market::{
    is_liquidity_crisis, is_low_liquidity_guardrail, market_regime,
    BULL_TREND_WEAK_BREADTH_THRESHOLD, EXTREME_LOW_EXPERT_CONSENSUS,
};
use crate::scoring::build_expert_score_fallback;
use crate::types::*;

pub const MIN_REVIEWS_FOR_LEARNING: u32 = 5;
pub const MIN_EXPERT_FUSION_WEIGHT: f64 = 0.32;
pub const MAX_EXPERT_FUSION_WEIGHT: f64 = 0.45;

pub fn get_thresholds(config: &StrategyConfig, m: &MarketState) -> Thresholds {
    config.market_thresholds[&market_regime(m)].clone()
}

pub fn get_fusion_weights(config: &StrategyConfig, m: &MarketState) -> FusionWeights {
    config.fusion_weights_by_regime[&market_regime(m)].clone()
}

/// 学习权重调整后的融合权重（getAdjustedFusionWeights）。
pub fn adjusted_fusion_weights(
    base: &FusionWeights,
    learned: Option<&LearnedWeights>,
) -> FusionWeights {
    let Some(learned) = learned else { return base.clone() };
    if learned.sample_count < MIN_REVIEWS_FOR_LEARNING {
        return base.clone();
    }
    let adj = &learned.adjustment_factors;
    let raw_expert = base.expert + adj.expert;
    let raw_technical = base.technical + adj.technical;
    let raw_quant = base.quant + adj.quant;
    let total = raw_expert + raw_technical + raw_quant;
    if total <= 0.0 {
        return base.clone();
    }
    let norm_expert = raw_expert / total;
    let norm_technical = raw_technical / total;
    let norm_quant = raw_quant / total;
    let clamped_expert = norm_expert.clamp(MIN_EXPERT_FUSION_WEIGHT, MAX_EXPERT_FUSION_WEIGHT);
    let remaining = 1.0 - clamped_expert;
    let non_expert_total = norm_technical + norm_quant;
    if non_expert_total <= 0.0 {
        return FusionWeights {
            expert: round_to(clamped_expert, 4),
            technical: round_to(remaining * 0.5, 4),
            quant: round_to(remaining * 0.5, 4),
        };
    }
    FusionWeights {
        expert: round_to(clamped_expert, 4),
        technical: round_to(norm_technical / non_expert_total * remaining, 4),
        quant: round_to(norm_quant / non_expert_total * remaining, 4),
    }
}

/// 追高风险（calculateChaseRiskPenalty）。
pub struct ChaseRisk {
    pub penalty: f64,
    pub reasons: Vec<String>,
    pub force_watch: bool,
}

pub fn chase_risk_penalty(s: &StockSnapshot) -> ChaseRisk {
    let mut reasons = vec![];
    let mut penalty = 0.0;
    if s.rsi14.unwrap_or(0.0) > 70.0 {
        penalty += 4.0;
        reasons.push(format!("RSI {} > 70", round2(s.rsi14.unwrap_or(0.0))));
    }
    if s.price_position20d > 0.95 {
        penalty += 4.0;
        reasons.push(format!("20日位置 {} > 0.95", round2(s.price_position20d)));
    }
    if s.return20d > 30.0 {
        penalty += 5.0;
        reasons.push(format!("20日涨幅 {}% > 30%", round2(s.return20d)));
    }
    ChaseRisk { penalty, force_watch: reasons.len() >= 2 || s.return20d > 45.0, reasons }
}

/// 盈亏比（calculateProfitLossRatio）。
pub fn profit_loss_ratio(trades: &[TradeRecord]) -> f64 {
    let sells: Vec<f64> = trades
        .iter()
        .filter(|t| t.action == TradeAction::Sell && t.pnl_percent.is_some())
        .map(|t| t.pnl_percent.unwrap())
        .collect();
    let wins: Vec<f64> = sells.iter().copied().filter(|v| *v > 0.0).collect();
    let losses: Vec<f64> = sells.iter().copied().filter(|v| *v < 0.0).map(f64::abs).collect();
    round_to(safe_divide(average(&wins), average(&losses)), 3)
}

/// [M5] 半 Kelly 仓位（calculateKellyPosition）。
pub fn kelly_position(
    action: SignalAction,
    learned: Option<&LearnedWeights>,
    trades: Option<&[TradeRecord]>,
) -> f64 {
    if action != SignalAction::StrongBuy && action != SignalAction::Buy {
        return 0.0;
    }
    let latest = learned.and_then(|l| l.history.first());
    let Some(latest) = latest.filter(|e| e.sample_count >= 10) else {
        // 回退固定比例
        return if action == SignalAction::StrongBuy { 0.3 } else { 0.2 };
    };

    let win_rate = latest.win_rate;
    const DEFAULT_PLR: f64 = 1.5;
    let mut plr = DEFAULT_PLR;
    if let Some(trades) = trades {
        if trades.len() >= 10 {
            let actual = profit_loss_ratio(trades);
            if actual > 0.0 && actual.is_finite() {
                plr = actual;
            }
        }
    }

    let kelly = win_rate - (1.0 - win_rate) / plr;
    if kelly <= 0.0 {
        return 0.05;
    }
    let half = kelly / 2.0;
    if action == SignalAction::StrongBuy {
        round_to(half.clamp(0.05, 0.3), 4)
    } else {
        round_to(half.clamp(0.05, 0.2), 4)
    }
}

/// Override 正反馈统计（buildOverrideStats）。
pub fn build_override_stats(trades: &[TradeRecord]) -> OverrideStats {
    let mut buy_by_position: std::collections::HashMap<&str, &TradeRecord> = Default::default();
    for t in trades {
        if t.action == TradeAction::Buy {
            if let Some(pid) = &t.related_position_id {
                buy_by_position.insert(pid, t);
            }
        }
    }
    let mut override_returns = vec![];
    let mut system_returns = vec![];
    for sell in trades {
        if sell.action != TradeAction::Sell || sell.pnl_percent.is_none() {
            continue;
        }
        let buy = sell
            .related_position_id
            .as_deref()
            .and_then(|pid| buy_by_position.get(pid));
        match buy.map(|b| b.source_decision) {
            Some(DecisionSource::UserOverride) => override_returns.push(sell.pnl_percent.unwrap()),
            Some(DecisionSource::UserConfirmed) => system_returns.push(sell.pnl_percent.unwrap()),
            _ => {}
        }
    }
    let win = |v: &[f64]| v.iter().filter(|r| **r > 0.0).count();
    OverrideStats {
        total_count: override_returns.len() as u32,
        win_count: win(&override_returns) as u32,
        win_rate: round_to(safe_divide(win(&override_returns) as f64, override_returns.len() as f64), 4),
        average_return: round2(average(&override_returns)),
        system_win_rate: round_to(safe_divide(win(&system_returns) as f64, system_returns.len() as f64), 4),
        system_average_return: round2(average(&system_returns)),
    }
}

/// buildSignal 的纯函数输入（LLM/IO 依赖均由调用方备好）。
pub struct SignalInputs<'a> {
    pub snapshot: &'a StockSnapshot,
    pub market_state: &'a MarketState,
    pub config: &'a StrategyConfig,
    /// 专家评分：M4 用 fallback；M5 起由 LLM 投票产出
    pub expert: Option<ExpertScore>,
    pub learned_weights: Option<&'a LearnedWeights>,
    pub history: Option<&'a [KlinePoint]>,
    /// 重大事件一票否决：code → 理由
    pub event_veto: Option<&'a str>,
    pub trades: Option<&'a [TradeRecord]>,
    /// 交易日（signal.id / trade_date）
    pub trade_date: &'a str,
    /// 创建时间 ISO 字符串
    pub created_at: &'a str,
}

/// 融合评分 + Conviction Filter + 动作判定（buildSignal 除 LLM 外的全部逻辑）。
pub fn build_signal(inputs: SignalInputs<'_>) -> Signal {
    let SignalInputs {
        snapshot: s,
        market_state: m,
        config,
        expert,
        learned_weights,
        history,
        event_veto,
        trades,
        trade_date,
        created_at,
    } = inputs;

    let expert = expert.unwrap_or_else(|| build_expert_score_fallback(s, m));
    let technical = crate::scoring::build_technical_score(s);
    let quant = crate::scoring::build_quant_score(s, m);
    let thresholds = get_thresholds(config, m);
    let regime = market_regime(m);
    let base_weights = get_fusion_weights(config, m);
    let fusion_weights = adjusted_fusion_weights(&base_weights, learned_weights);

    // [M4] 专家降级降权：全模拟减半；部分规则降级按比例温和缩减
    let mut effective = fusion_weights.clone();
    let rule_fallback = expert.rule_fallback_count.unwrap_or(0);
    if expert.is_simulated {
        let reduction = effective.expert * 0.5;
        effective = FusionWeights {
            expert: effective.expert - reduction,
            technical: effective.technical + reduction * 0.5,
            quant: effective.quant + reduction * 0.5,
        };
    } else if rule_fallback > 0 && expert.llm_success_count > 0 {
        let llm_voter_count = expert.llm_success_count + rule_fallback;
        let degrade_ratio = rule_fallback as f64 / llm_voter_count as f64;
        let reduction = effective.expert * degrade_ratio * 0.3;
        effective = FusionWeights {
            expert: effective.expert - reduction,
            technical: effective.technical + reduction * 0.5,
            quant: effective.quant + reduction * 0.5,
        };
    }

    let mut composite = effective.expert * expert.score
        + effective.technical * technical.total
        + effective.quant * quant.total;
    let mut passing_checks = vec![];
    let mut veto_reasons = vec![];
    let mut watch_reasons = vec![];

    if m.trend == MarketTrend::BearTrend && m.csi500_return20d < -10.0 {
        veto_reasons.push("极端熊市（20日跌幅>10%），限制新开仓".to_string());
    }
    if m.volatility == MarketVolatility::HighVolatility && m.volatility_percentile.unwrap_or(0.0) > 0.95 {
        veto_reasons.push("极端波动（波动率>95th百分位），仓位上限降至50%".to_string());
    }
    if is_liquidity_crisis(m, config) {
        veto_reasons.push("流动性危机（缩量 + 普跌 + 悲观情绪共振），仅允许卖出".to_string());
    } else if is_low_liquidity_guardrail(m, config) {
        watch_reasons.push("成交额分位偏低，但未达到流动性危机，不执行一票否决".to_string());
        composite = (composite - config.low_liquidity_guardrail.score_penalty).max(0.0);
    }
    if m.volatility == MarketVolatility::HighVolatility
        && m.annualized_volatility20d > 35.0
        && m.volatility_percentile.unwrap_or(0.0) <= 0.95
    {
        veto_reasons.push("市场波动率偏高".to_string());
    }
    if m.trend == MarketTrend::BullTrend
        && (m.rising_ratio < BULL_TREND_WEAK_BREADTH_THRESHOLD || m.sentiment == MarketSentiment::Pessimistic)
    {
        watch_reasons.push("牛市趋势但上涨广度/情绪走弱，按普通震荡体制收紧".to_string());
    }
    // [MH1] 重大事件一票否决
    if let Some(reason) = event_veto {
        veto_reasons.push(reason.to_string());
    }

    if expert.consensus >= thresholds.min_expert_consensus {
        passing_checks.push("专家共识达标".to_string());
    } else {
        watch_reasons.push(format!(
            "专家共识 {} 低于门槛 {}",
            expert.consensus, thresholds.min_expert_consensus
        ));
    }
    let extreme_low_consensus = expert.consensus < EXTREME_LOW_EXPERT_CONSENSUS;
    if extreme_low_consensus {
        watch_reasons.push(format!(
            "专家共识 {} 极低，禁止按技术/量化单独升级为买入",
            expert.consensus
        ));
    }
    if technical.total >= thresholds.min_technical_score {
        passing_checks.push("技术分达标".to_string());
    } else {
        watch_reasons.push(format!(
            "技术分 {} 低于门槛 {}",
            technical.total, thresholds.min_technical_score
        ));
    }
    if quant.total >= thresholds.min_quant_score {
        passing_checks.push("量化分达标".to_string());
    } else {
        watch_reasons.push(format!("量化分 {} 低于门槛 {}", quant.total, thresholds.min_quant_score));
    }

    // P2-A1: 仅保留三流方向一致加分
    let same_direction_bonus =
        if s.return20d > 0.0 && technical.total > 70.0 && quant.total > 65.0 { 5.0 } else { 0.0 };
    composite += same_direction_bonus;
    if same_direction_bonus > 0.0 {
        passing_checks.push("三流方向一致加分".to_string());
    }
    let chase = chase_risk_penalty(s);
    if chase.penalty > 0.0 {
        composite = (composite - chase.penalty).max(0.0);
        watch_reasons.push(format!("追高风险扣 {} 分：{}", chase.penalty, chase.reasons.join("；")));
    }
    if expert.consensus > 0.75 {
        passing_checks.push("专家共识高于 0.75".to_string());
    }
    if s.volume_breakout > 1.2 {
        passing_checks.push("放量突破".to_string());
    }
    if s.price_position20d > 0.8 {
        passing_checks.push("接近20日强势区间上沿".to_string());
    }

    let base_composite = composite.clamp(0.0, 100.0);
    let final_score = base_composite;

    // v1.35.0 [A3-P0-3] LLM 全降级保护
    if expert.is_simulated {
        veto_reasons.push("LLM 全降级（所有模型不可用，仅规则引擎 fallback），禁止自动买入".to_string());
    }

    let mut action = if !veto_reasons.is_empty() {
        SignalAction::Watch
    } else if final_score >= 80.0 {
        SignalAction::StrongBuy
    } else if final_score >= thresholds.min_composite_score {
        SignalAction::Buy
    } else if final_score >= 65.0 {
        SignalAction::Watch
    } else {
        SignalAction::None
    };

    if (extreme_low_consensus || chase.force_watch)
        && matches!(action, SignalAction::StrongBuy | SignalAction::Buy)
    {
        action = SignalAction::Watch;
    }

    // Override 正反馈：接近门槛的 watch 放宽为 buy
    if action == SignalAction::Watch && veto_reasons.is_empty() {
        if let Some(trades) = trades.filter(|t| !t.is_empty()) {
            let score_delta = thresholds.min_composite_score - final_score;
            if score_delta > 0.0 && score_delta <= 5.0 {
                let stats = build_override_stats(trades);
                if stats.total_count >= 3 && stats.win_rate > 0.6 {
                    action = SignalAction::Buy;
                    passing_checks.push(format!(
                        "用户判断放宽（override胜率{}%，差{}分）",
                        (stats.win_rate * 100.0).round(),
                        round2(score_delta)
                    ));
                }
            }
        }
    }

    let suggested_price_range = if let Some(h) = history.filter(|h| h.len() >= 20) {
        let sr = crate::indicators::support_resistance(h, s.latest_price);
        PriceRange {
            min: round2(sr.support1),
            max: round2((s.latest_price * 1.005).min(sr.resistance1)),
        }
    } else {
        PriceRange { min: round2(s.latest_price * 0.995), max: round2(s.latest_price * 1.01) }
    };
    let support_resistance = history
        .filter(|h| h.len() >= 20)
        .map(|h| crate::indicators::support_resistance(h, s.latest_price));

    Signal {
        id: format!("signal-{}-{}", s.code, trade_date),
        trade_date: trade_date.to_string(),
        code: s.code.clone(),
        name: s.name.clone(),
        latest_price: s.latest_price,
        sector: s.sector.clone(),
        snapshot: s.clone(),
        market_state: m.clone(),
        market_regime: regime,
        fusion_weights: effective,
        thresholds: thresholds.clone(),
        composite_score: round2(base_composite),
        score_bonus: round2(same_direction_bonus),
        final_score: round2(final_score),
        action,
        suggested_position: kelly_position(action, learned_weights, trades),
        suggested_price_range,
        support_resistance,
        stop_loss_price: round2(s.latest_price * (1.0 - config.stop_loss_percent / 100.0)),
        take_profit_price1: round2(s.latest_price * (1.0 + config.take_profit_percent1 / 100.0)),
        take_profit_price2: round2(s.latest_price * (1.0 + config.take_profit_percent2 / 100.0)),
        passing_checks,
        veto_reasons,
        watch_reasons,
        reasoning: {
            let mut r = vec![
                format!(
                    "市场状态：{:?} / {:?} / {:?}（体制：{:?}）",
                    m.trend, m.volatility, m.liquidity, regime
                ),
                format!(
                    "融合权重：专家 {} / 技术 {} / 量化 {}",
                    fusion_weights.expert, fusion_weights.technical, fusion_weights.quant
                ),
                format!(
                    "20日收益 {}% ，20日振幅 {}% ，换手率 {}%",
                    s.return20d, s.amplitude20d, s.turnover_rate
                ),
            ];
            r.extend(expert.highlights.iter().cloned());
            r.extend(technical.notes.iter().cloned());
            r.extend(quant.notes.iter().cloned());
            r.truncate(8);
            r
        },
        confidence: round_to((final_score / 100.0).min(1.0), 4),
        created_at: created_at.to_string(),
        decision_source: DecisionSource::System,
        user_decision_note: None,
        realtime: None,
        expert,
        technical,
        quant,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scoring::tests_support::{market_fixture, snapshot_fixture, strategy_fixture};

    #[test]
    fn adjusted_weights_respect_expert_clamp() {
        let base = FusionWeights { expert: 0.5, technical: 0.3, quant: 0.2 };
        // 学习样本不足 → 原样返回
        let learned = LearnedWeights {
            updated_at: String::new(),
            sample_count: 3,
            dimension_accuracy: DimensionTriple { expert: 0.5, technical: 0.5, quant: 0.5 },
            adjustment_factors: DimensionTriple { expert: 0.2, technical: -0.1, quant: -0.1 },
            history: vec![],
        };
        let w = adjusted_fusion_weights(&base, Some(&learned));
        assert_eq!(w.expert, base.expert);

        // 样本充足：专家权重被钳在 [0.32, 0.45]
        let learned = LearnedWeights { sample_count: 10, ..learned };
        let w = adjusted_fusion_weights(&base, Some(&learned));
        assert!(w.expert <= MAX_EXPERT_FUSION_WEIGHT + 1e-9);
        assert!((w.expert + w.technical + w.quant - 1.0).abs() < 1e-6);
    }

    #[test]
    fn chase_risk_force_watch() {
        let mut s = snapshot_fixture();
        s.rsi14 = Some(75.0);
        s.price_position20d = 0.97;
        let risk = chase_risk_penalty(&s);
        assert_eq!(risk.penalty, 8.0);
        assert!(risk.force_watch); // 两条理由

        s.return20d = 50.0;
        let risk = chase_risk_penalty(&s);
        assert!(risk.force_watch); // 20日涨幅 > 45 直接强制
    }

    #[test]
    fn kelly_falls_back_without_history() {
        assert_eq!(kelly_position(SignalAction::StrongBuy, None, None), 0.3);
        assert_eq!(kelly_position(SignalAction::Buy, None, None), 0.2);
        assert_eq!(kelly_position(SignalAction::Watch, None, None), 0.0);
    }

    #[test]
    fn kelly_uses_learned_win_rate() {
        let learned = LearnedWeights {
            updated_at: String::new(),
            sample_count: 20,
            dimension_accuracy: DimensionTriple { expert: 0.5, technical: 0.5, quant: 0.5 },
            adjustment_factors: DimensionTriple { expert: 0.0, technical: 0.0, quant: 0.0 },
            history: vec![WeightUpdateEntry {
                timestamp: String::new(),
                sample_count: 20,
                win_rate: 0.6,
                dimension_accuracy: DimensionTriple { expert: 0.5, technical: 0.5, quant: 0.5 },
                adjustment_factors: DimensionTriple { expert: 0.0, technical: 0.0, quant: 0.0 },
            }],
        };
        // kelly = 0.6 - 0.4/1.5 = 0.3333… → half = 0.1667
        let pos = kelly_position(SignalAction::Buy, Some(&learned), None);
        assert!((pos - 0.1667).abs() < 1e-3, "pos = {pos}");
    }

    #[test]
    fn simulated_expert_forces_watch_and_downweights() {
        let s = snapshot_fixture();
        let m = market_fixture(MarketTrend::BullTrend);
        let config = strategy_fixture();
        let signal = build_signal(SignalInputs {
            snapshot: &s,
            market_state: &m,
            config: &config,
            expert: None, // 触发 fallback → is_simulated
            learned_weights: None,
            history: None,
            event_veto: None,
            trades: None,
            trade_date: "2026-07-14",
            created_at: "2026-07-14T08:05:00Z",
        });
        // LLM 全降级：无论分数多高都必须 watch
        assert_eq!(signal.action, SignalAction::Watch);
        assert!(signal.veto_reasons.iter().any(|r| r.contains("LLM 全降级")));
        // 专家权重被减半后总和仍为 1
        let w = &signal.fusion_weights;
        assert!((w.expert + w.technical + w.quant - 1.0).abs() < 1e-6);
        assert!(w.expert < get_fusion_weights(&config, &m).expert);
    }

    #[test]
    fn real_expert_high_score_buys() {
        let s = snapshot_fixture();
        let m = market_fixture(MarketTrend::BullTrend);
        let config = strategy_fixture();
        let expert = ExpertScore {
            bullish_count: 30,
            bearish_count: 5,
            neutral_count: 10,
            consensus: 0.857,
            score: 85.0,
            highlights: vec![],
            risks: vec![],
            votes: vec![],
            llm_success_count: 45,
            llm_fallback_count: Some(0),
            rule_fallback_count: Some(0),
            fallback_count: 0,
            is_simulated: false,
        };
        let signal = build_signal(SignalInputs {
            snapshot: &s,
            market_state: &m,
            config: &config,
            expert: Some(expert),
            learned_weights: None,
            history: None,
            event_veto: None,
            trades: None,
            trade_date: "2026-07-14",
            created_at: "2026-07-14T08:05:00Z",
        });
        assert!(signal.veto_reasons.is_empty(), "veto: {:?}", signal.veto_reasons);
        assert!(
            matches!(signal.action, SignalAction::StrongBuy | SignalAction::Buy),
            "action = {:?} finalScore = {}",
            signal.action,
            signal.final_score
        );
        assert!(signal.suggested_position > 0.0);
        assert!(signal.stop_loss_price < s.latest_price);
        assert!(signal.take_profit_price1 > s.latest_price);
    }

    #[test]
    fn event_veto_forces_watch() {
        let s = snapshot_fixture();
        let m = market_fixture(MarketTrend::BullTrend);
        let config = strategy_fixture();
        let expert = ExpertScore {
            bullish_count: 30,
            bearish_count: 5,
            neutral_count: 10,
            consensus: 0.857,
            score: 85.0,
            highlights: vec![],
            risks: vec![],
            votes: vec![],
            llm_success_count: 45,
            llm_fallback_count: Some(0),
            rule_fallback_count: Some(0),
            fallback_count: 0,
            is_simulated: false,
        };
        let signal = build_signal(SignalInputs {
            snapshot: &s,
            market_state: &m,
            config: &config,
            expert: Some(expert),
            learned_weights: None,
            history: None,
            event_veto: Some("明日财报披露，重大事件一票否决"),
            trades: None,
            trade_date: "2026-07-14",
            created_at: "2026-07-14T08:05:00Z",
        });
        assert_eq!(signal.action, SignalAction::Watch);
    }
}
