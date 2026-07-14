//! 记忆复盘与报表纯函数（memory.ts 写入侧 + service.ts 复盘/周报/面板）。
//!
//! IO（读写库、LLM 压缩调用）在 hws-engine::postmarket。

use std::collections::{BTreeMap, HashMap};

use crate::indicators::{average, round_to, round2, safe_divide, stddev};
use crate::types::*;

/// 短期记忆保留交易日数（store.ts MAX_SHORT_TERM_DAYS）。
pub const MAX_SHORT_TERM_DAYS: usize = 5;

// ==================== 记忆条目提取与结算 ====================

/// extractMemoryEntriesFromSignals：信号里的专家投票 → 当日记忆条目。
pub fn extract_memory_entries(signals: &[Signal], trade_date: &str) -> Vec<ExpertDailyMemoryEntry> {
    let mut entries = vec![];
    for signal in signals {
        for vote in &signal.expert.votes {
            entries.push(ExpertDailyMemoryEntry {
                trade_date: trade_date.to_string(),
                expert_id: vote.expert_id.clone(),
                expert_name: Some(vote.expert_name.clone()),
                layer: Some(vote.layer),
                code: signal.code.clone(),
                name: signal.name.clone(),
                verdict: vote.verdict,
                confidence: vote.confidence,
                reason: vote.reason.clone(),
                model_id: Some(vote.model_id.clone()),
                provider_id: vote.provider_id.clone(),
                provider_name: vote.provider_name.clone(),
                assigned_model_id: vote.assigned_model_id.clone(),
                used_fallback: Some(vote.used_fallback),
                actual_return_next_day: None,
                was_correct: None,
            });
        }
    }
    entries
}

/// P2-C4: neutral 判定阈值 0.5%（calculateEntryCorrectness）。
pub fn entry_correctness(verdict: Verdict, actual_return: f64) -> bool {
    match verdict {
        Verdict::Bullish => actual_return > 0.0,
        Verdict::Bearish => actual_return < 0.0,
        Verdict::Neutral => actual_return.abs() < 0.5,
    }
}

/// settleTradeDateResults：用收盘涨跌幅回填记忆条目。
/// `change_map`: code → 当日收盘涨跌幅（信号 realtime 优先，quote cache 兜底，调用方备好）。
pub fn settle_entries(
    entries: &mut [ExpertDailyMemoryEntry],
    change_map: &HashMap<String, f64>,
) -> usize {
    let mut settled = 0;
    for entry in entries.iter_mut() {
        if entry.actual_return_next_day.is_some() {
            continue;
        }
        let Some(&actual) = change_map.get(&entry.code) else { continue };
        entry.actual_return_next_day = Some(actual);
        entry.was_correct = Some(entry_correctness(entry.verdict, actual));
        settled += 1;
    }
    settled
}

// ==================== 专家表现 ====================

pub const MIN_PREDICTIONS_FOR_WEIGHT: u32 = 5;
pub const EXPERT_WEIGHT_MIN: f64 = 0.1;
pub const EXPERT_WEIGHT_MAX: f64 = 2.0;
pub const EXPERT_WEIGHT_DECAY_HALF_LIFE_DAYS: f64 = 60.0;

/// 专家动态权重：胜率偏离 + 时间衰减（computeExpertWeight）。
/// `age_days`：最近一次预测距今天数。
pub fn compute_expert_weight(entry: &ExpertPerformanceEntry, age_days: f64) -> f64 {
    if entry.prediction_count < MIN_PREDICTIONS_FOR_WEIGHT {
        return 1.0;
    }
    let base = 1.0 + (entry.win_rate - 0.5) * 2.0;
    let decay = 2f64.powf(-age_days.max(0.0) / EXPERT_WEIGHT_DECAY_HALF_LIFE_DAYS);
    let weight = base * (0.5 + 0.5 * decay);
    round_to(weight.clamp(EXPERT_WEIGHT_MIN, EXPERT_WEIGHT_MAX), 4)
}

/// syncExpertPerformanceFromDailyMemory 的纯状态变换：
/// 已结算条目合并进表现数据（去重 + 增量统计 + 权重重算）。
/// `today_for_age`: 用于时间衰减的“今天”（YYYY-MM-DD）。
pub fn sync_expert_performance(
    existing: &ExpertPerformanceData,
    trade_date: &str,
    entries: &[ExpertDailyMemoryEntry],
    now_iso: &str,
    today_for_age: &str,
) -> ExpertPerformanceData {
    let settled: Vec<&ExpertDailyMemoryEntry> = entries
        .iter()
        .filter(|e| e.actual_return_next_day.is_some() && e.was_correct.is_some())
        .collect();
    if settled.is_empty() {
        return existing.clone();
    }

    let mut entry_map: BTreeMap<String, ExpertPerformanceEntry> =
        existing.entries.iter().map(|e| (e.expert_id.clone(), e.clone())).collect();

    for memory_entry in settled {
        let actual = memory_entry.actual_return_next_day.unwrap_or(0.0);
        let correct = memory_entry.was_correct.unwrap_or(false);
        let outcome_key = format!("{trade_date}:{}:{:?}", memory_entry.code, memory_entry.verdict);
        let outcome = ExpertOutcome {
            trade_date: trade_date.to_string(),
            code: memory_entry.code.clone(),
            model_id: memory_entry.model_id.clone(),
            provider_id: memory_entry.provider_id.clone(),
            provider_name: memory_entry.provider_name.clone(),
            assigned_model_id: memory_entry.assigned_model_id.clone(),
            used_fallback: memory_entry.used_fallback,
            verdict: memory_entry.verdict,
            confidence: memory_entry.confidence,
            actual_return_percent: round_to(actual, 4),
            correct,
            source: Some(OutcomeSource::DailyClose),
        };

        match entry_map.get_mut(&memory_entry.expert_id) {
            Some(perf) => {
                let already = perf.recent_outcomes.iter().any(|o| {
                    format!("{}:{}:{:?}", o.trade_date, o.code, o.verdict) == outcome_key
                        && o.source == Some(OutcomeSource::DailyClose)
                });
                if already {
                    continue;
                }
                perf.prediction_count += 1;
                if correct {
                    perf.correct_count += 1;
                }
                perf.win_rate =
                    round_to(perf.correct_count as f64 / perf.prediction_count as f64, 4);
                perf.average_confidence = round_to(
                    (perf.average_confidence * (perf.prediction_count - 1) as f64
                        + memory_entry.confidence)
                        / perf.prediction_count as f64,
                    4,
                );
                perf.calibration =
                    round_to((perf.average_confidence / 100.0 - perf.win_rate).abs(), 4);
                perf.last_prediction_date = trade_date.to_string();
                perf.recent_outcomes.insert(0, outcome);
                perf.recent_outcomes.truncate(50);
            }
            None => {
                entry_map.insert(
                    memory_entry.expert_id.clone(),
                    ExpertPerformanceEntry {
                        expert_id: memory_entry.expert_id.clone(),
                        expert_name: memory_entry
                            .expert_name
                            .clone()
                            .unwrap_or_else(|| memory_entry.expert_id.clone()),
                        layer: memory_entry.layer.unwrap_or(ExpertLayer::RuleFunctions),
                        prediction_count: 1,
                        correct_count: correct as u32,
                        win_rate: if correct { 1.0 } else { 0.0 },
                        average_confidence: memory_entry.confidence,
                        calibration: round_to(
                            (memory_entry.confidence / 100.0 - if correct { 1.0 } else { 0.0 }).abs(),
                            4,
                        ),
                        weight: 1.0,
                        last_prediction_date: trade_date.to_string(),
                        recent_outcomes: vec![outcome],
                    },
                );
            }
        }
    }

    // 权重重算（时间衰减以最近 outcome 日期为准）
    let entries: Vec<ExpertPerformanceEntry> = entry_map
        .into_values()
        .map(|mut e| {
            let age_days = e
                .recent_outcomes
                .first()
                .and_then(|o| days_between(&o.trade_date, today_for_age))
                .unwrap_or(0.0);
            e.weight = compute_expert_weight(&e, age_days);
            e
        })
        .collect();

    ExpertPerformanceData { updated_at: now_iso.to_string(), entries }
}

fn days_between(from: &str, to: &str) -> Option<f64> {
    let from = chrono::NaiveDate::parse_from_str(from, "%Y-%m-%d").ok()?;
    let to = chrono::NaiveDate::parse_from_str(to, "%Y-%m-%d").ok()?;
    Some((to - from).num_days().max(0) as f64)
}

/// 专家画像（buildExpertProfile）。
pub fn build_expert_profile(entry: &ExpertPerformanceEntry) -> ExpertProfile {
    let outcomes: Vec<bool> = entry.recent_outcomes.iter().map(|o| o.correct).collect();
    ExpertProfile {
        expert_id: entry.expert_id.clone(),
        expert_name: entry.expert_name.clone(),
        prediction_count: entry.prediction_count,
        win_rate: entry.win_rate,
        avg_confidence: entry.average_confidence,
        calibration: entry.calibration,
        best_market_regime: None,
        worst_market_regime: None,
        recent_streak: recent_streak(&outcomes),
    }
}

fn recent_streak(outcomes: &[bool]) -> String {
    if outcomes.is_empty() {
        return "暂无预测记录".into();
    }
    let recent = &outcomes[..outcomes.len().min(10)];
    let first = recent[0];
    let streak = recent.iter().take_while(|&&r| r == first).count();
    let total = recent.len();
    let correct = recent.iter().filter(|&&r| r).count();
    if streak >= 3 {
        if first {
            format!("最近{streak}次连续正确（近{total}次中{correct}次正确）")
        } else {
            format!("最近{streak}次连续错误（近{total}次中{correct}次正确）")
        }
    } else {
        format!("近{total}次预测中{correct}次正确")
    }
}

// ==================== 短期记忆维护与中期压缩 ====================

/// updateMemoryStore 的纯状态变换：按交易日截断短期记忆，返回溢出条目。
/// `all_recent_entries`: 最近 N 日的全部记忆条目（调用方从库聚合）。
pub fn update_short_term_memories(
    store: &mut ExpertMemoryStore,
    all_recent_entries: &[ExpertDailyMemoryEntry],
    now_iso: &str,
) -> Vec<(String, Vec<ExpertDailyMemoryEntry>)> {
    let mut by_expert: BTreeMap<String, Vec<ExpertDailyMemoryEntry>> = BTreeMap::new();
    for entry in all_recent_entries {
        by_expert.entry(entry.expert_id.clone()).or_default().push(entry.clone());
    }

    let mut needs_compression = vec![];
    for (expert_id, mut entries) in by_expert {
        entries.sort_by(|a, b| b.trade_date.cmp(&a.trade_date));
        // 按交易日截断（每天可能多只股票）
        let mut unique_dates: Vec<String> =
            entries.iter().map(|e| e.trade_date.clone()).collect();
        unique_dates.sort_by(|a, b| b.cmp(a));
        unique_dates.dedup();
        let keep: std::collections::HashSet<&String> =
            unique_dates.iter().take(MAX_SHORT_TERM_DAYS).collect();
        let (short_term, overflow): (Vec<_>, Vec<_>) =
            entries.into_iter().partition(|e| keep.contains(&e.trade_date));

        let memory = store.memories.entry(expert_id.clone()).or_insert_with(|| ExpertMemory {
            expert_id: expert_id.clone(),
            short_term: ExpertShortTermMemory { entries: vec![] },
            mid_term: None,
            long_term: None,
            updated_at: now_iso.to_string(),
        });
        memory.short_term.entries = short_term;
        memory.updated_at = now_iso.to_string();
        if !overflow.is_empty() {
            needs_compression.push((expert_id, overflow));
        }
    }
    needs_compression
}

/// 统计式中期压缩（buildStatisticalMidTermMemory，LLM 降级路径）。
/// [M12]+[P2-C3]：样本量加权平均，旧样本按 0.8 衰减。
pub fn statistical_mid_term(
    entries: &[ExpertDailyMemoryEntry],
    existing: Option<&ExpertMidTermMemory>,
    now_iso: &str,
) -> ExpertMidTermMemory {
    let filled: Vec<&ExpertDailyMemoryEntry> =
        entries.iter().filter(|e| e.was_correct.is_some()).collect();
    let win_count = filled.iter().filter(|e| e.was_correct == Some(true)).count();
    let win_rate = if filled.is_empty() { 0.0 } else { win_count as f64 / filled.len() as f64 };
    let avg_confidence = if entries.is_empty() {
        50.0
    } else {
        entries.iter().map(|e| e.confidence).sum::<f64>() / entries.len() as f64
    };

    let (mut bullish, mut bearish, mut neutral) = (0, 0, 0);
    for e in entries {
        match e.verdict {
            Verdict::Bullish => bullish += 1,
            Verdict::Bearish => bearish += 1,
            Verdict::Neutral => neutral += 1,
        }
    }
    let dominant = if bullish >= bearish && bullish >= neutral {
        Verdict::Bullish
    } else if bearish >= neutral {
        Verdict::Bearish
    } else {
        Verdict::Neutral
    };

    let mut dates: Vec<&str> = entries.iter().map(|e| e.trade_date.as_str()).collect();
    dates.sort();
    let period = MemoryPeriod {
        from: existing
            .map(|m| m.period.from.clone())
            .filter(|f| !f.is_empty())
            .unwrap_or_else(|| dates.first().map(|d| d.to_string()).unwrap_or_default()),
        to: dates.last().map(|d| d.to_string()).unwrap_or_default(),
    };

    const DECAY_FACTOR: f64 = 0.8;
    let new_count = if filled.is_empty() { entries.len() } else { filled.len() } as f64;
    let raw_existing = existing.map(|m| m.sample_count.unwrap_or(1)).unwrap_or(0) as f64;
    let existing_count = (raw_existing * DECAY_FACTOR).round();
    let total_count = existing_count + new_count;

    let merged_win_rate = match existing {
        Some(m) if existing_count > 0.0 => {
            (m.win_rate * existing_count + win_rate * new_count) / total_count
        }
        _ => win_rate,
    };
    let merged_avg_confidence = match existing {
        Some(m) if existing_count > 0.0 => {
            (m.avg_confidence * existing_count + avg_confidence * new_count) / total_count
        }
        _ => avg_confidence,
    };

    ExpertMidTermMemory {
        summary: existing.map(|m| m.summary.clone()).unwrap_or_default(),
        period,
        win_rate: merged_win_rate,
        avg_confidence: merged_avg_confidence,
        dominant_verdict: dominant,
        key_patterns: existing.map(|m| m.key_patterns.iter().take(5).cloned().collect()).unwrap_or_default(),
        compressed_at: now_iso.to_string(),
        sample_count: Some(total_count as u32),
    }
}

// ==================== 复盘记录 ====================

/// buildReviewRecord 的纯函数版（买入信号数据由调用方查好传入）。
pub struct ReviewInputs<'a> {
    pub position: &'a Position,
    pub sell_price: f64,
    pub sell_reason: &'a str,
    /// 买入信号的 (consensus, technical.total, quant.total, compositeScore, regime)
    pub buy_signal: Option<(f64, f64, f64, f64, MarketRegime)>,
    /// 交易日口径持仓天数
    pub holding_days: u32,
    pub now_iso: &'a str,
}

pub fn build_review_record(inputs: ReviewInputs<'_>) -> ReviewRecord {
    let p = inputs.position;
    let pnl = round2(safe_divide(inputs.sell_price - p.cost_price, p.cost_price) * 100.0);
    let (expert, technical, quant, composite, regime) = inputs
        .buy_signal
        .map(|(e, t, q, c, r)| (e, t, q, c, Some(r)))
        .unwrap_or((0.0, 0.0, 0.0, 0.0, None));

    let mut lessons = vec![];
    if pnl < -5.0 {
        lessons.push("亏损超过5%，需检查入场时机和止损设置".to_string());
    }
    if pnl > 0.0 && inputs.holding_days <= 2 {
        lessons.push("短期盈利，确认是否趋势起点或仅是反弹".to_string());
    }
    if inputs.holding_days >= 15 {
        lessons.push("持仓时间较长，评估是否错过最佳卖出时机".to_string());
    }
    if pnl > 5.0 {
        lessons.push("盈利超过5%，确认是否按计划止盈".to_string());
    }

    ReviewRecord {
        id: format!("review-{}-{}", p.code, inputs.now_iso),
        trade_date: inputs.now_iso.to_string(),
        code: p.code.clone(),
        name: p.name.clone(),
        action: TradeAction::Sell,
        buy_signal_id: p.source_signal_id.clone(),
        buy_date: p.opened_at.clone(),
        buy_price: p.cost_price,
        sell_price: inputs.sell_price,
        holding_days: inputs.holding_days.max(1) as f64,
        pnl_percent: pnl,
        buy_expert_score: expert,
        buy_technical_score: technical,
        buy_quant_score: quant,
        buy_composite_score: composite,
        buy_market_regime: regime,
        sell_reason: inputs.sell_reason.to_string(),
        lessons_learned: lessons,
        created_at: inputs.now_iso.to_string(),
        dimension_analysis: Some(build_dimension_analysis(
            p,
            inputs.sell_price,
            pnl,
            inputs.holding_days,
            expert,
            technical,
            quant,
        )),
    }
}

/// Phase 4.3: 四维复盘分析（buildDimensionAnalysis）。
pub fn build_dimension_analysis(
    position: &Position,
    sell_price: f64,
    pnl_percent: f64,
    holding_days: u32,
    buy_expert_consensus: f64,
    buy_technical_score: f64,
    buy_quant_score: f64,
) -> DimensionAnalysis {
    let price_went_up = pnl_percent > 0.0;

    let expert_predicted = if buy_expert_consensus >= 0.6 {
        Verdict::Bullish
    } else if buy_expert_consensus <= 0.4 {
        Verdict::Bearish
    } else {
        Verdict::Neutral
    };
    let expert_actual = if pnl_percent > 1.0 {
        PriceDirection::Up
    } else if pnl_percent < -1.0 {
        PriceDirection::Down
    } else {
        PriceDirection::Flat
    };
    let expert_correct = matches!(
        (expert_predicted, expert_actual),
        (Verdict::Bullish, PriceDirection::Up)
            | (Verdict::Bearish, PriceDirection::Down)
            | (Verdict::Neutral, PriceDirection::Flat)
    );
    let actual_text = match expert_actual {
        PriceDirection::Up => "上涨",
        PriceDirection::Down => "下跌",
        PriceDirection::Flat => "平盘",
    };
    let expert_note = if expert_correct {
        format!("专家共识 {buy_expert_consensus:.2} 预测正确（实际{actual_text}）")
    } else {
        let predicted_text = match expert_predicted {
            Verdict::Bullish => "看涨",
            Verdict::Bearish => "看跌",
            Verdict::Neutral => "中性",
        };
        format!("专家共识 {buy_expert_consensus:.2} 预测偏差（预测{predicted_text}，实际{actual_text}）")
    };

    let price_hit_target = sell_price >= position.take_profit_price1;
    let technical_note = if buy_technical_score >= 60.0 {
        if price_hit_target {
            "技术分较高且价格达到止盈目标".to_string()
        } else {
            format!("技术分 {buy_technical_score} 较高但未达止盈")
        }
    } else if price_went_up {
        format!("技术分 {buy_technical_score} 偏低但仍盈利")
    } else {
        format!("技术分 {buy_technical_score} 偏低，未能支撑上涨")
    };

    let momentum_correct =
        (buy_quant_score >= 55.0 && price_went_up) || (buy_quant_score < 45.0 && !price_went_up);
    let quant_note = if momentum_correct {
        format!("量化分 {buy_quant_score} 与实际走势一致")
    } else {
        format!(
            "量化分 {buy_quant_score} 与实际走势不一致（{}）",
            if price_went_up { "上涨" } else { "下跌" }
        )
    };

    let slippage =
        round2((sell_price - position.current_price).abs() / position.current_price * 100.0);
    let max_possible =
        (position.take_profit_price1 - position.cost_price) / position.cost_price * 100.0;
    let holding_efficiency = if max_possible > 0.0 {
        round2((pnl_percent / max_possible).clamp(0.0, 1.0))
    } else {
        0.0
    };
    let followed_plan = (pnl_percent < 0.0 && sell_price <= position.stop_loss_price * 1.02)
        || (pnl_percent > 0.0 && sell_price >= position.take_profit_price1 * 0.98)
        || (holding_days as f64) <= position.holding_days;
    let execution_note = if followed_plan {
        format!(
            "执行符合计划（滑点 {slippage:.2}%，效率 {:.0}%）",
            holding_efficiency * 100.0
        )
    } else {
        format!(
            "执行偏离计划（滑点 {slippage:.2}%，效率 {:.0}%，需复查卖出时机）",
            holding_efficiency * 100.0
        )
    };

    DimensionAnalysis {
        expert: ExpertDimension {
            predicted: expert_predicted,
            actual: expert_actual,
            correct: expert_correct,
            note: expert_note,
        },
        technical: TechnicalDimension {
            buy_score: buy_technical_score,
            sell_score: 0.0,
            price_hit_target,
            note: technical_note,
        },
        quant: QuantDimension {
            buy_score: buy_quant_score,
            momentum_correct,
            note: quant_note,
        },
        execution: ExecutionDimension {
            slippage,
            holding_efficiency,
            followed_plan,
            note: execution_note,
        },
    }
}

// ==================== 周报 / 月报 / 表现面板 ====================

/// ISO 周标签（getWeekLabel：YYYY-Www）。
pub fn week_label(date: &str) -> String {
    chrono::NaiveDate::parse_from_str(&date[..10.min(date.len())], "%Y-%m-%d")
        .map(|d| {
            let iso = chrono::Datelike::iso_week(&d);
            format!("{}-W{:02}", iso.year(), iso.week())
        })
        .unwrap_or_default()
}

pub fn month_label(date: &str) -> String {
    date.get(..7).unwrap_or_default().to_string()
}

/// buildWeeklySummary：近 8 周，倒序。
pub fn build_weekly_summary(
    trades: &[TradeRecord],
    watch_logs: &[WatchLogEntry],
) -> Vec<WeeklySummary> {
    let mut week_map: BTreeMap<String, WeeklySummary> = BTreeMap::new();
    let mut week_trades: BTreeMap<String, Vec<&TradeRecord>> = BTreeMap::new();
    for trade in trades {
        let label = week_label(&trade.trade_date);
        if label.is_empty() {
            continue;
        }
        let summary = week_map.entry(label.clone()).or_insert_with(|| WeeklySummary {
            week_label: label.clone(),
            trade_count: 0,
            watch_days: 0,
            win_rate: 0.0,
            average_profit_loss_ratio: 0.0,
            weekly_return: 0.0,
            cumulative_return: 0.0,
            max_drawdown: 0.0,
        });
        summary.trade_count += 1;
        if let Some(pnl) = trade.pnl_percent {
            summary.weekly_return = round2(summary.weekly_return + pnl);
        }
        week_trades.entry(label).or_default().push(trade);
    }
    for watch in watch_logs {
        let label = week_label(&watch.trade_date);
        if label.is_empty() {
            continue;
        }
        week_map
            .entry(label.clone())
            .or_insert_with(|| WeeklySummary {
                week_label: label,
                trade_count: 0,
                watch_days: 0,
                win_rate: 0.0,
                average_profit_loss_ratio: 0.0,
                weekly_return: 0.0,
                cumulative_return: 0.0,
                max_drawdown: 0.0,
            })
            .watch_days += 1;
    }
    for (label, summary) in week_map.iter_mut() {
        let in_week: Vec<TradeRecord> = week_trades
            .get(label)
            .map(|v| v.iter().map(|t| (*t).clone()).collect())
            .unwrap_or_default();
        summary.average_profit_loss_ratio = crate::fusion::profit_loss_ratio(&in_week);
        summary.max_drawdown = crate::trading::max_drawdown_from_trades(&in_week);
        let sells: Vec<&TradeRecord> = in_week
            .iter()
            .filter(|t| t.action == TradeAction::Sell && t.pnl_percent.is_some())
            .collect();
        let wins = sells.iter().filter(|t| t.pnl_percent.unwrap_or(0.0) > 0.0).count();
        summary.win_rate =
            if sells.is_empty() { 0.0 } else { round_to(wins as f64 / sells.len() as f64, 4) };
    }
    // B2: 正序累加 cumulative，再倒序取 8
    let mut sorted: Vec<WeeklySummary> = week_map.into_values().collect();
    sorted.sort_by(|a, b| a.week_label.cmp(&b.week_label));
    let mut cumulative = 0.0;
    for week in sorted.iter_mut() {
        cumulative = round2(cumulative + week.weekly_return);
        week.cumulative_return = cumulative;
    }
    sorted.reverse();
    sorted.truncate(8);
    sorted
}

/// buildMonthlySummary。
pub fn build_monthly_summary(
    trades: &[TradeRecord],
    watch_logs: &[WatchLogEntry],
) -> Vec<MonthlySummary> {
    let mut month_map: BTreeMap<String, MonthlySummary> = BTreeMap::new();
    let mut month_trades: BTreeMap<String, Vec<&TradeRecord>> = BTreeMap::new();
    for trade in trades {
        let label = month_label(&trade.trade_date);
        if label.is_empty() {
            continue;
        }
        let summary = month_map.entry(label.clone()).or_insert_with(|| MonthlySummary {
            month_label: label.clone(),
            trade_count: 0,
            watch_days: 0,
            win_rate: 0.0,
            monthly_return: 0.0,
            cumulative_return: 0.0,
            max_drawdown: 0.0,
        });
        summary.trade_count += 1;
        if let Some(pnl) = trade.pnl_percent {
            summary.monthly_return = round2(summary.monthly_return + pnl);
        }
        month_trades.entry(label).or_default().push(trade);
    }
    for watch in watch_logs {
        let label = month_label(&watch.trade_date);
        if label.is_empty() {
            continue;
        }
        month_map
            .entry(label.clone())
            .or_insert_with(|| MonthlySummary {
                month_label: label,
                trade_count: 0,
                watch_days: 0,
                win_rate: 0.0,
                monthly_return: 0.0,
                cumulative_return: 0.0,
                max_drawdown: 0.0,
            })
            .watch_days += 1;
    }
    for (label, summary) in month_map.iter_mut() {
        let in_month: Vec<TradeRecord> = month_trades
            .get(label)
            .map(|v| v.iter().map(|t| (*t).clone()).collect())
            .unwrap_or_default();
        summary.max_drawdown = crate::trading::max_drawdown_from_trades(&in_month);
        let sells: Vec<&TradeRecord> = in_month
            .iter()
            .filter(|t| t.action == TradeAction::Sell && t.pnl_percent.is_some())
            .collect();
        let wins = sells.iter().filter(|t| t.pnl_percent.unwrap_or(0.0) > 0.0).count();
        summary.win_rate =
            if sells.is_empty() { 0.0 } else { round_to(wins as f64 / sells.len() as f64, 4) };
    }
    let mut sorted: Vec<MonthlySummary> = month_map.into_values().collect();
    sorted.sort_by(|a, b| a.month_label.cmp(&b.month_label));
    let mut cumulative = 0.0;
    for month in sorted.iter_mut() {
        cumulative = round2(cumulative + month.monthly_return);
        month.cumulative_return = cumulative;
    }
    sorted.reverse();
    sorted
}

/// buildPerformanceDashboard。
pub fn build_performance_dashboard(
    signals: &[Signal],
    watch_logs: &[WatchLogEntry],
    trades: &[TradeRecord],
    model_groups: &[ModelGroupPerformance],
    market_state: &MarketState,
) -> PerformanceDashboard {
    let pass_count = signals
        .iter()
        .filter(|s| matches!(s.action, SignalAction::Buy | SignalAction::StrongBuy))
        .count();
    let conviction_pass_rate =
        round_to(safe_divide(pass_count as f64, signals.len() as f64), 4);
    let evaluated: Vec<&WatchLogEntry> =
        watch_logs.iter().filter(|w| w.outcome != WatchOutcome::Pending).collect();
    let correct = evaluated.iter().filter(|w| w.outcome == WatchOutcome::Correct).count();
    let watch_accuracy = round_to(safe_divide(correct as f64, evaluated.len() as f64), 4);

    let returns: Vec<f64> = trades
        .iter()
        .filter(|t| t.action == TradeAction::Sell && t.pnl_percent.is_some())
        .map(|t| t.pnl_percent.unwrap())
        .collect();
    let sharpe_like = if returns.len() <= 1 {
        0.0
    } else {
        let avg = average(&returns);
        let std = stddev(&returns);
        if std == 0.0 { 0.0 } else { round_to(avg / std, 3) }
    };

    let mut sorted_groups: Vec<&ModelGroupPerformance> = model_groups.iter().collect();
    sorted_groups.sort_by(|a, b| b.win_rate.total_cmp(&a.win_rate));
    let best = sorted_groups.first().map(|g| g.group.clone());
    let worst = sorted_groups.last().map(|g| g.group.clone());

    let mut alerts = vec![];
    let mut suggestions = vec![];
    if conviction_pass_rate < 0.1 {
        alerts.push("Conviction Filter 通过率偏低，近期策略过于保守".to_string());
        suggestions.push("可考虑将综合门槛下调 1-2 分并继续观察一周".to_string());
    }
    if conviction_pass_rate > 0.3 {
        alerts.push("Conviction Filter 通过率偏高，需警惕信号质量下滑".to_string());
        suggestions.push("建议上调综合门槛 2-3 分，避免过度交易".to_string());
    }
    if watch_accuracy > 0.0 && watch_accuracy < 0.6 {
        alerts.push("观望准确率偏低，需复核观望判定逻辑".to_string());
        suggestions.push("优先复核专家共识与技术分的最低门槛设置".to_string());
    }
    if let Some(worst_group) = &worst {
        if let Some(group) = model_groups.iter().find(|g| &g.group == worst_group) {
            if group.win_rate < 0.45 {
                alerts.push(format!("{worst_group} 组近期表现较弱"));
                suggestions.push(format!(
                    "建议将 {worst_group} 组权重从 {:.2} 下调至 {:.2}",
                    group.weight,
                    (group.weight - 0.2).max(0.5)
                ));
            }
        }
    }
    if market_state.trend == MarketTrend::BearTrend {
        suggestions.push("当前熊市趋势，建议提高综合分与专家共识门槛".to_string());
    }
    let override_stats = crate::fusion::build_override_stats(trades);
    if override_stats.total_count >= 3 && override_stats.win_rate > 0.6 {
        alerts.push(format!(
            "用户主观判断胜率 {}%（{}/{}），表现优于系统",
            (override_stats.win_rate * 100.0).round(),
            override_stats.win_count,
            override_stats.total_count
        ));
        suggestions.push("用户 override 历史表现出色，已自动纳入信号放宽逻辑".to_string());
    }

    alerts.dedup();
    suggestions.dedup();
    PerformanceDashboard {
        conviction_pass_rate,
        watch_accuracy,
        sharpe_like,
        best_model_group: best,
        worst_model_group: worst,
        override_stats,
        alerts,
        tuning_suggestions: suggestions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(
        expert_id: &str,
        trade_date: &str,
        code: &str,
        verdict: Verdict,
        confidence: f64,
        actual: Option<f64>,
    ) -> ExpertDailyMemoryEntry {
        ExpertDailyMemoryEntry {
            trade_date: trade_date.into(),
            expert_id: expert_id.into(),
            expert_name: Some(format!("专家{expert_id}")),
            layer: Some(ExpertLayer::MarketTrading),
            code: code.into(),
            name: format!("股票{code}"),
            verdict,
            confidence,
            reason: "测试".into(),
            model_id: Some("m1".into()),
            provider_id: None,
            provider_name: None,
            assigned_model_id: None,
            used_fallback: Some(false),
            actual_return_next_day: actual,
            was_correct: actual.map(|a| entry_correctness(verdict, a)),
        }
    }

    #[test]
    fn correctness_thresholds() {
        assert!(entry_correctness(Verdict::Bullish, 0.1));
        assert!(!entry_correctness(Verdict::Bullish, -0.1));
        assert!(entry_correctness(Verdict::Bearish, -0.1));
        // P2-C4: neutral 阈值 0.5%
        assert!(entry_correctness(Verdict::Neutral, 0.4));
        assert!(!entry_correctness(Verdict::Neutral, 0.6));
    }

    #[test]
    fn settle_fills_and_judges() {
        let mut entries = vec![
            entry("e1", "2026-07-14", "600001", Verdict::Bullish, 70.0, None),
            entry("e1", "2026-07-14", "600002", Verdict::Bearish, 60.0, None),
        ];
        let mut change_map = HashMap::new();
        change_map.insert("600001".to_string(), 2.0);
        change_map.insert("600002".to_string(), 1.0);
        let settled = settle_entries(&mut entries, &change_map);
        assert_eq!(settled, 2);
        assert_eq!(entries[0].was_correct, Some(true)); // bullish + 涨
        assert_eq!(entries[1].was_correct, Some(false)); // bearish + 涨
    }

    #[test]
    fn performance_sync_dedupes_and_computes() {
        let existing = ExpertPerformanceData { updated_at: String::new(), entries: vec![] };
        let entries = vec![
            entry("e1", "2026-07-14", "600001", Verdict::Bullish, 70.0, Some(2.0)),
            entry("e1", "2026-07-14", "600002", Verdict::Bullish, 60.0, Some(-1.0)),
        ];
        let synced =
            sync_expert_performance(&existing, "2026-07-14", &entries, "t1", "2026-07-14");
        assert_eq!(synced.entries.len(), 1);
        let e1 = &synced.entries[0];
        assert_eq!(e1.prediction_count, 2);
        assert_eq!(e1.correct_count, 1);
        assert_eq!(e1.win_rate, 0.5);
        assert_eq!(e1.average_confidence, 65.0);
        // 同数据重复同步：去重不变
        let synced2 =
            sync_expert_performance(&synced, "2026-07-14", &entries, "t2", "2026-07-14");
        assert_eq!(synced2.entries[0].prediction_count, 2);
    }

    #[test]
    fn expert_weight_decay_and_clamp() {
        let mut e = ExpertPerformanceEntry {
            expert_id: "e1".into(),
            expert_name: "专家".into(),
            layer: ExpertLayer::MarketTrading,
            prediction_count: 10,
            correct_count: 7,
            win_rate: 0.7,
            average_confidence: 65.0,
            calibration: 0.05,
            weight: 1.0,
            last_prediction_date: "2026-07-14".into(),
            recent_outcomes: vec![],
        };
        // 无衰减：1 + 0.2*2 = 1.4
        assert_eq!(compute_expert_weight(&e, 0.0), 1.4);
        // 60 天半衰期：1.4 * 0.75 = 1.05
        assert_eq!(compute_expert_weight(&e, 60.0), 1.05);
        // 样本不足 → 1.0
        e.prediction_count = 3;
        assert_eq!(compute_expert_weight(&e, 0.0), 1.0);
    }

    #[test]
    fn short_term_truncates_by_date_and_overflows() {
        let mut store =
            ExpertMemoryStore { version: 1, updated_at: String::new(), memories: BTreeMap::new() };
        // 7 个交易日 × 2 只股票 = 14 条
        let mut all = vec![];
        for day in 8..15 {
            let date = format!("2026-07-{day:02}");
            all.push(entry("e1", &date, "600001", Verdict::Bullish, 70.0, Some(1.0)));
            all.push(entry("e1", &date, "600002", Verdict::Neutral, 50.0, Some(0.2)));
        }
        let overflow = update_short_term_memories(&mut store, &all, "t1");
        let memory = &store.memories["e1"];
        // 保留最近 5 个交易日 = 10 条
        assert_eq!(memory.short_term.entries.len(), 10);
        assert_eq!(overflow.len(), 1);
        assert_eq!(overflow[0].1.len(), 4); // 2 天 × 2 只溢出
    }

    #[test]
    fn statistical_compression_merges_with_decay() {
        let entries: Vec<ExpertDailyMemoryEntry> = (0..10)
            .map(|i| {
                entry(
                    "e1",
                    &format!("2026-07-{:02}", i + 1),
                    "600001",
                    Verdict::Bullish,
                    60.0,
                    Some(if i < 8 { 1.0 } else { -1.0 }), // 8 胜 2 负
                )
            })
            .collect();
        let first = statistical_mid_term(&entries, None, "t1");
        assert_eq!(first.win_rate, 0.8);
        assert_eq!(first.sample_count, Some(10));
        assert_eq!(first.dominant_verdict, Verdict::Bullish);

        // 二次压缩：旧样本衰减 0.8（10→8），新 10 条 5 胜 → (0.8*8 + 0.5*10)/18
        let entries2: Vec<ExpertDailyMemoryEntry> = (0..10)
            .map(|i| {
                entry(
                    "e1",
                    &format!("2026-08-{:02}", i + 1),
                    "600001",
                    Verdict::Bullish,
                    60.0,
                    Some(if i < 5 { 1.0 } else { -1.0 }),
                )
            })
            .collect();
        let second = statistical_mid_term(&entries2, Some(&first), "t2");
        assert_eq!(second.sample_count, Some(18));
        assert!((second.win_rate - (0.8 * 8.0 + 0.5 * 10.0) / 18.0).abs() < 1e-9);
        assert_eq!(second.period.from, first.period.from); // 起点延续
    }

    fn position_fixture() -> Position {
        Position {
            id: "p1".into(),
            code: "600001".into(),
            name: "测试".into(),
            opened_at: "2026-07-10T09:31:00Z".into(),
            open_date: "2026-07-10".into(),
            source_signal_id: Some("signal-600001-2026-07-10".into()),
            quantity: 100.0,
            weight: 0.2,
            cost_price: 10.0,
            current_price: 10.8,
            return_percent: 8.0,
            holding_days: 3.0,
            stop_loss_price: 9.5,
            take_profit_price1: 10.8,
            take_profit_price2: 11.5,
            trailing_stop_enabled: true,
            highest_price_since_open: 10.9,
            action: PositionAction::Hold,
            action_reason: String::new(),
            dismissed_action: None,
            last_trade_at: None,
        }
    }

    #[test]
    fn review_record_and_dimensions() {
        let p = position_fixture();
        let review = build_review_record(ReviewInputs {
            position: &p,
            sell_price: 10.9,
            sell_reason: "止盈",
            buy_signal: Some((0.7, 75.0, 68.0, 72.0, MarketRegime::BullTrend)),
            holding_days: 3,
            now_iso: "2026-07-14T15:00:00Z",
        });
        assert_eq!(review.pnl_percent, 9.0);
        assert!(review.lessons_learned.iter().any(|l| l.contains("盈利超过5%")));
        let dims = review.dimension_analysis.as_ref().unwrap();
        // 共识 0.7 看涨 + 实际涨 9% → 专家正确
        assert!(dims.expert.correct);
        // 卖价 10.9 >= tp1 10.8 → 达标
        assert!(dims.technical.price_hit_target);
        // 量化 68 >= 55 且涨 → 动量正确
        assert!(dims.quant.momentum_correct);
    }

    fn trade(date: &str, action: TradeAction, pnl: Option<f64>) -> TradeRecord {
        TradeRecord {
            id: format!("t-{date}-{pnl:?}"),
            action,
            code: "600001".into(),
            name: "测试".into(),
            trade_date: date.into(),
            price: 10.0,
            quantity: 100.0,
            weight: 0.2,
            source_signal_id: None,
            source_decision: DecisionSource::UserConfirmed,
            note: None,
            related_position_id: None,
            pnl_percent: pnl,
            buy_date: None,
            sell_date: None,
        }
    }

    #[test]
    fn weekly_summary_cumulative_ordering() {
        let trades = vec![
            trade("2026-07-06", TradeAction::Sell, Some(3.0)),  // W28
            trade("2026-07-13", TradeAction::Sell, Some(-1.0)), // W29
            trade("2026-07-14", TradeAction::Sell, Some(2.0)),  // W29
        ];
        let weeks = build_weekly_summary(&trades, &[]);
        assert_eq!(weeks.len(), 2);
        // 倒序：最新的周在前
        assert_eq!(weeks[0].week_label, "2026-W29");
        assert_eq!(weeks[0].weekly_return, 1.0);
        assert_eq!(weeks[0].cumulative_return, 4.0); // 3 + 1
        assert_eq!(weeks[0].win_rate, 0.5);
        assert_eq!(weeks[1].cumulative_return, 3.0);
    }

    #[test]
    fn dashboard_alerts() {
        use crate::scoring::tests_support::market_fixture;
        let m = market_fixture(MarketTrend::BearTrend);
        // 无信号（避免除零→NaN）；trades 少
        let dash = build_performance_dashboard(&[], &[], &[], &[], &m);
        assert!(dash
            .tuning_suggestions
            .iter()
            .any(|s| s.contains("熊市")));
    }
}
