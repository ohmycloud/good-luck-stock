//! 规则专家投票（llm-inference.ts 805-991，纯函数）。

use hws_core::types::*;

/// 单个专家的投票结果（TS 的 ExpertVote，与 types::ExpertVote 字段一致，
/// 直接复用领域类型）。
pub type Vote = ExpertVote;

/// v1.33.0 P1-3：LLM 失败时的规则降级投票——纯技术信号累计得分，
/// stance 只微调 confidence（±5/-3），不影响 verdict 方向。
pub fn build_fallback_vote(expert: &ExpertDefinition, s: &StockSnapshot, latency_ms: f64) -> Vote {
    let mut score: f64 = 0.0;
    let mut reasons: Vec<String> = vec![];

    // 1) 20 日收益
    if s.return20d > 5.0 {
        score += 2.0;
        reasons.push("20日涨".into());
    } else if s.return20d > 0.0 {
        score += 1.0;
    } else if s.return20d < -5.0 {
        score -= 2.0;
        reasons.push("20日跌".into());
    } else if s.return20d < 0.0 {
        score -= 1.0;
    }

    // 2) 价格相对 MA20
    if s.latest_price > s.moving_average20 {
        score += 1.0;
    } else if s.latest_price < s.moving_average20 {
        score -= 1.0;
    }

    // 3) MA20 斜率
    if s.moving_average20_slope > 0.05 {
        score += 1.0;
        reasons.push("MA20上行".into());
    } else if s.moving_average20_slope < -0.05 {
        score -= 1.0;
        reasons.push("MA20下行".into());
    }

    // 4) 连跌天数
    if s.decline_days20d > 5.0 {
        score -= 2.0;
        reasons.push(format!("连跌{}日", s.decline_days20d as i64));
    } else if s.decline_days20d > 3.0 {
        score -= 1.0;
    }

    // 5) RSI 超买超卖
    if let Some(rsi) = s.rsi14 {
        if rsi > 75.0 {
            score -= 1.0;
            reasons.push("RSI超买".into());
        } else if rsi < 25.0 {
            score += 1.0;
            reasons.push("RSI超卖".into());
        }
    }

    // 6) MACD 柱
    if let Some(h) = s.macd_histogram {
        if h > 0.0 {
            score += 0.5;
        } else if h < 0.0 {
            score -= 0.5;
        }
    }

    // 7) 产业强度
    if let Some(strength) = s.industry_strength {
        if strength > 0.7 {
            score += 0.5;
            reasons.push("行业强".into());
        } else if strength < 0.3 {
            score -= 0.5;
            reasons.push("行业弱".into());
        }
    }

    let verdict = if score >= 2.0 {
        Verdict::Bullish
    } else if score <= -2.0 {
        Verdict::Bearish
    } else {
        Verdict::Neutral
    };

    let base_conf = (35.0 + score.abs() * 6.0).min(70.0);
    let stance_bias = match (expert.stance, verdict) {
        (ExpertStance::Bullish, Verdict::Bullish) => 5.0,
        (ExpertStance::Bearish, Verdict::Bearish) => 5.0,
        (ExpertStance::Bullish, Verdict::Bearish) => -3.0,
        (ExpertStance::Bearish, Verdict::Bullish) => -3.0,
        _ => 0.0,
    };
    let confidence = (base_conf + stance_bias).round().clamp(20.0, 80.0);

    let reason = if reasons.is_empty() {
        format!("规则降级判断：信号中性（score={score:.1}）")
    } else {
        format!("规则降级判断：{}", reasons.iter().take(3).cloned().collect::<Vec<_>>().join("、"))
    };

    Vote {
        expert_id: expert.id.clone(),
        expert_name: expert.name.clone(),
        layer: expert.layer,
        stance: expert.stance,
        verdict,
        confidence,
        reason,
        model_id: expert
            .assigned_model
            .as_ref()
            .map(|m| m.model_id.clone())
            .unwrap_or_else(|| "rule-fallback".into()),
        provider_id: expert.assigned_model.as_ref().map(|m| m.provider_id.clone()),
        provider_name: expert.assigned_model.as_ref().map(|m| m.provider_name.clone()),
        assigned_model_id: expert.assigned_model.as_ref().map(|m| m.model_id.clone()),
        used_fallback: true,
        latency_ms,
    }
}

/// 修正：TS 的 buildFallbackVote 里 modelId 是 assignedModel?.modelId ?? 'rule-fallback'。
/// 但聚合时用 `modelId == 'rule-fallback'` 识别规则降级——有 assignedModel 的专家
/// 降级后 modelId 不是 rule-fallback，会被误计为 LLM 票？重看 TS：
/// aggregateVotes 判定 ruleFallbackCount 是 modelId === 'rule-fallback'，
/// 而 buildFallbackVote 确实可能返回真实 modelId。但 usedFallback=true 且
/// llmFallbackCount 判定是 `usedFallback && modelId != 'rule-fallback'`——
/// 即 TS 把「有 assignedModel 的规则降级票」算进了 llmFallbackCount。
/// 这是 TS 的既有语义，聚合逻辑（voting.rs）按原样复刻。
///
/// 15 个规则函数专家（不调 LLM，直接技术指标计算）。
pub fn build_rule_expert_vote(
    expert: &ExpertDefinition,
    s: &StockSnapshot,
    m: &MarketState,
) -> Vote {
    let (verdict, confidence, reason) = evaluate_rule_function(&expert.name, s, m);
    Vote {
        expert_id: expert.id.clone(),
        expert_name: expert.name.clone(),
        layer: expert.layer,
        stance: expert.stance,
        verdict,
        confidence,
        reason,
        model_id: "rule-engine".into(),
        provider_id: None,
        provider_name: None,
        assigned_model_id: None,
        used_fallback: false,
        latency_ms: 0.0,
    }
}

fn evaluate_rule_function(
    rule_name: &str,
    s: &StockSnapshot,
    m: &MarketState,
) -> (Verdict, f64, String) {
    use Verdict::*;
    match rule_name {
        "5日动量" => {
            if s.return5d > 2.0 {
                (Bullish, 65.0, format!("5日涨{}%", s.return5d))
            } else if s.return5d < -2.0 {
                (Bearish, 65.0, format!("5日跌{}%", s.return5d))
            } else {
                (Neutral, 50.0, "5日动量平缓".into())
            }
        }
        "20日动量" => {
            if s.return20d > 5.0 {
                (Bullish, 70.0, format!("20日涨{}%", s.return20d))
            } else if s.return20d < -5.0 {
                (Bearish, 70.0, format!("20日跌{}%", s.return20d))
            } else {
                (Neutral, 50.0, "20日动量一般".into())
            }
        }
        "60日动量" => {
            if s.return60d > 10.0 {
                (Bullish, 60.0, format!("60日涨{}%", s.return60d))
            } else if s.return60d < -10.0 {
                (Bearish, 60.0, format!("60日跌{}%", s.return60d))
            } else {
                (Neutral, 50.0, "60日动量平稳".into())
            }
        }
        "RSI均值回归" => {
            if s.price_position20d > 0.85 {
                (Bearish, 60.0, "价格位置偏高，超买风险".into())
            } else if s.price_position20d < 0.15 {
                (Bullish, 60.0, "价格位置偏低，超卖反弹".into())
            } else {
                (Neutral, 50.0, "RSI 区间正常".into())
            }
        }
        "布林带均值回归" => {
            if s.price_position20d > 0.9 {
                (Bearish, 55.0, "触及布林上轨".into())
            } else if s.price_position20d < 0.1 {
                (Bullish, 55.0, "触及布林下轨".into())
            } else {
                (Neutral, 50.0, "布林带内运行".into())
            }
        }
        "MA60偏离均值回归" => {
            if s.moving_average60 == 0.0 {
                return (Neutral, 50.0, "MA60 数据不足".into());
            }
            let deviation = (s.latest_price - s.moving_average60) / s.moving_average60 * 100.0;
            if deviation > 15.0 {
                (Bearish, 60.0, format!("偏离MA60+{deviation:.1}%"))
            } else if deviation < -15.0 {
                (Bullish, 60.0, format!("偏离MA60{deviation:.1}%"))
            } else {
                (Neutral, 50.0, "MA60偏离正常".into())
            }
        }
        "量比评分" => {
            if s.volume_breakout > 1.5 {
                (Bullish, 65.0, format!("量比{}放量", s.volume_breakout))
            } else if s.volume_breakout < 0.6 {
                (Bearish, 55.0, "缩量明显".into())
            } else {
                (Neutral, 50.0, "量能正常".into())
            }
        }
        "换手率评分" => {
            if s.turnover_rate > 5.0 {
                (Bullish, 60.0, format!("换手率{}%活跃", s.turnover_rate))
            } else if s.turnover_rate < 1.0 {
                (Bearish, 55.0, "换手率低迷".into())
            } else {
                (Neutral, 50.0, "换手率适中".into())
            }
        }
        "资金流向评分" => {
            if s.volume_breakout > 1.2 && s.change_percent > 0.0 {
                (Bullish, 65.0, "放量上涨，资金流入".into())
            } else if s.volume_breakout > 1.2 && s.change_percent < 0.0 {
                (Bearish, 65.0, "放量下跌，资金流出".into())
            } else {
                (Neutral, 50.0, "资金流向不明确".into())
            }
        }
        "ATR波动率" => {
            if s.volatility20d > 40.0 {
                (Bearish, 60.0, format!("波动率{}偏高", s.volatility20d))
            } else if s.volatility20d < 15.0 {
                (Bullish, 55.0, "低波动率蓄力".into())
            } else {
                (Neutral, 50.0, "波动率正常".into())
            }
        }
        "历史波动率分位" => {
            if s.volatility_rank > 0.8 {
                (Bearish, 60.0, "波动率处于历史高位".into())
            } else if s.volatility_rank < 0.2 {
                (Bullish, 55.0, "波动率处于历史低位".into())
            } else {
                (Neutral, 50.0, "波动率分位正常".into())
            }
        }
        "板块相对动量" => {
            if s.return20d > m.csi500_return20d + 5.0 {
                (Bullish, 65.0, "跑赢大盘明显".into())
            } else if s.return20d < m.csi500_return20d - 5.0 {
                (Bearish, 65.0, "跑输大盘明显".into())
            } else {
                (Neutral, 50.0, "与大盘走势接近".into())
            }
        }
        "板块排名变化" => {
            if s.return5d > s.return20d / 4.0 + 1.0 {
                (Bullish, 55.0, "近期加速上涨".into())
            } else if s.return5d < s.return20d / 4.0 - 1.0 {
                (Bearish, 55.0, "近期走弱".into())
            } else {
                (Neutral, 50.0, "节奏稳定".into())
            }
        }
        "组合风险" => {
            if m.volatility == MarketVolatility::HighVolatility {
                (Bearish, 60.0, "市场高波动，组合风险偏高".into())
            } else if m.sentiment == MarketSentiment::Pessimistic {
                (Bearish, 55.0, "市场情绪悲观".into())
            } else {
                (Neutral, 50.0, "组合风险可控".into())
            }
        }
        "个股风险" => {
            if s.decline_days20d >= 10.0 {
                (Bearish, 70.0, format!("连跌{}日", s.decline_days20d as i64))
            } else if s.volatility20d > 50.0 {
                (Bearish, 60.0, "个股波动率过高".into())
            } else {
                (Neutral, 50.0, "个股风险可控".into())
            }
        }
        _ => (Neutral, 50.0, "未识别的规则函数".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expert(name: &str, stance: ExpertStance) -> ExpertDefinition {
        ExpertDefinition {
            id: format!("e-{name}"),
            name: name.to_string(),
            layer: ExpertLayer::RuleFunctions,
            stance,
            assigned_model: None,
            info_subset: vec![],
            framework_prompt: String::new(),
            system_prompt: String::new(),
            enabled: true,
        }
    }

    fn strong_snapshot() -> StockSnapshot {
        StockSnapshot {
            code: "600000".into(),
            name: "测试".into(),
            market: Market::Sh,
            exchange: String::new(),
            sector: "银行".into(),
            latest_price: 11.0,
            change_percent: 2.0,
            open: 10.8,
            high: 11.2,
            low: 10.7,
            previous_close: 10.8,
            turnover_rate: 6.0,
            total_market_cap: 0.0,
            circulating_market_cap: 0.0,
            average_turnover_amount20d: 5e8,
            amplitude20d: 3.0,
            decline_days20d: 0.0,
            return5d: 4.0,
            return20d: 8.0,
            return60d: 15.0,
            return120d: 20.0,
            momentum_rank20d: None,
            momentum_rank60d: None,
            volume_breakout: 1.6,
            volatility20d: 22.0,
            volatility_rank: 0.4,
            price_position20d: 0.7,
            moving_average5: 10.9,
            moving_average20: 10.5,
            moving_average60: 10.0,
            moving_average120: 9.5,
            moving_average20_slope: 1.0,
            moving_average60_slope: 0.5,
            rsi14: Some(60.0),
            macd_line: Some(0.1),
            macd_signal: Some(0.05),
            macd_histogram: Some(0.05),
            atr14: Some(0.3),
            atr_percent: Some(3.0),
            distance_to_resistance1: Some(4.0),
            distance_to_support1: Some(3.0),
            industry_strength: Some(0.8),
            industry_breadth: Some(0.7),
            industry_return20d: Some(5.0),
            industry_return60d: Some(8.0),
            industry_trend_strength: Some(0.75),
            score_reason: vec![],
        }
    }

    fn market() -> MarketState {
        MarketState {
            as_of_date: "2026-07-14".into(),
            trend: MarketTrend::RangeBound,
            volatility: MarketVolatility::NormalVolatility,
            liquidity: MarketLiquidity::NormalLiquidity,
            sentiment: MarketSentiment::Neutral,
            style: MarketStyle::Balanced,
            csi500_return20d: 1.0,
            annualized_volatility20d: 20.0,
            average_turnover20d: 1e11,
            rising_ratio: 0.55,
            volatility_percentile: Some(0.5),
            volume_percentile: Some(0.5),
            social_sentiment_score: None,
            social_sentiment_source_count: None,
        }
    }

    #[test]
    fn fallback_vote_is_data_driven_not_stance_driven() {
        let s = strong_snapshot();
        // 强势股：无论专家立场，verdict 都是 bullish（数据驱动）
        let bull_vote = build_fallback_vote(&expert("多头", ExpertStance::Bullish), &s, 0.0);
        let bear_vote = build_fallback_vote(&expert("空头", ExpertStance::Bearish), &s, 0.0);
        assert_eq!(bull_vote.verdict, Verdict::Bullish);
        assert_eq!(bear_vote.verdict, Verdict::Bullish);
        // stance 只影响 confidence：认同己方立场 +5，违背 -3
        assert!(bull_vote.confidence > bear_vote.confidence);
        assert!(bull_vote.used_fallback && bear_vote.used_fallback);
    }

    #[test]
    fn rule_experts_produce_expected_verdicts() {
        let s = strong_snapshot();
        let m = market();
        let cases = [
            ("5日动量", Verdict::Bullish),      // return5d=4 > 2
            ("20日动量", Verdict::Bullish),     // return20d=8 > 5
            ("量比评分", Verdict::Bullish),     // 1.6 > 1.5
            ("换手率评分", Verdict::Bullish),   // 6 > 5
            ("资金流向评分", Verdict::Bullish), // 放量上涨
            ("板块相对动量", Verdict::Bullish), // 8 > 1+5
            ("个股风险", Verdict::Neutral),
            ("不存在的规则", Verdict::Neutral),
        ];
        for (name, expected) in cases {
            let vote = build_rule_expert_vote(&expert(name, ExpertStance::Neutral), &s, &m);
            assert_eq!(vote.verdict, expected, "{name}");
            assert_eq!(vote.model_id, "rule-engine");
        }
    }
}
