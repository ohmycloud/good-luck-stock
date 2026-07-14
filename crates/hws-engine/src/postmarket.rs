//! 盘后分析编排（runStockAnalysisPostMarket + 记忆更新 + 周报月报）。
//!
//! 16:00 链：收盘行情刷新 → 信号 realtime 结算 → 持仓运行时重评 →
//! 记忆写入/回填/压缩（LLM 可选，统计降级兜底）→ 专家表现同步 →
//! 权益快照 → 周报（周五）/月报（月末）。

use std::collections::HashMap;

use hws_core::memory as mem;
use hws_core::types::*;
use hws_store::documents::{DocKind, SINGLETON};

use crate::trading::TradingContext;

pub struct PostMarketSummary {
    pub trade_date: String,
    pub settled_entries: usize,
    pub compressed_experts: usize,
    pub positions_refreshed: usize,
    pub weekly_report: bool,
    pub monthly_report: bool,
}

/// 盘后分析全链。`force_reports` 强制生成周报月报（验收用）。
pub async fn run_post_market(
    ctx: &TradingContext,
    trade_date: Option<String>,
    force_reports: bool,
) -> anyhow::Result<PostMarketSummary> {
    let now_iso = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let beijing = chrono::Utc::now() + chrono::Duration::hours(8);
    let today = beijing.date_naive();
    let trade_date = trade_date.unwrap_or_else(|| today.to_string());

    // ---- 1. 收盘行情刷新（信号 realtime 结算基础） ----
    let mut signals = ctx.repo.signals_by_date(&trade_date).await?;
    let codes: Vec<String> = signals.iter().map(|s| s.code.clone()).collect();
    let quotes: HashMap<String, SpotQuote> = if codes.is_empty() {
        HashMap::new()
    } else {
        match ctx.source.fetch_spot_quotes(&codes).await {
            Ok(list) => list.into_iter().map(|q| (q.code.clone(), q)).collect(),
            Err(e) => {
                tracing::warn!("[盘后] 收盘行情拉取失败，用信号缓存结算: {e}");
                HashMap::new()
            }
        }
    };
    // 刷新信号 realtime（收盘价定格）
    for signal in signals.iter_mut() {
        if let Some(q) = quotes.get(&signal.code) {
            signal.realtime = Some(SignalRealtime {
                latest_price: q.latest_price,
                change_percent: q.change_percent,
                open: q.open,
                high: q.high,
                low: q.low,
                previous_close: q.previous_close,
                fetched_at: now_iso.clone(),
            });
            ctx.repo.upsert_signal(signal).await?;
        }
    }

    // ---- 2. 持仓运行时重评 ----
    let positions_refreshed = ctx.refresh_positions_runtime().await.unwrap_or(0);

    // ---- 3. 记忆写入与结算 ----
    let mut entries = mem::extract_memory_entries(&signals, &trade_date);
    let mut change_map: HashMap<String, f64> = HashMap::new();
    for signal in &signals {
        let change = signal
            .realtime
            .as_ref()
            .map(|r| r.change_percent)
            .unwrap_or(signal.snapshot.change_percent);
        change_map.insert(signal.code.clone(), if change.is_finite() { change } else { 0.0 });
    }
    // quote cache 补齐
    if let Some(cache) = ctx
        .repo
        .get_doc::<QuoteCache>(DocKind::QuoteCache, SINGLETON)
        .await?
    {
        for q in &cache.quotes {
            change_map.entry(q.code.clone()).or_insert(q.change_percent);
        }
    }
    let settled = mem::settle_entries(&mut entries, &change_map);
    // 当日记忆条目落库（kind=expert_memory 之外单独一类：daily 记忆按日存 documents）
    if !entries.is_empty() {
        ctx.repo
            .put_doc(DocKind::LlmExtraction, &format!("daily-memory-{trade_date}"), &now_iso, &entries)
            .await
            .ok(); // 容错：记忆写失败不阻断
    }

    // ---- 4. 专家表现同步 ----
    let existing_perf: ExpertPerformanceData = ctx
        .repo
        .get_doc(DocKind::ExpertPerformance, SINGLETON)
        .await?
        .unwrap_or(ExpertPerformanceData { updated_at: String::new(), entries: vec![] });
    let synced =
        mem::sync_expert_performance(&existing_perf, &trade_date, &entries, &now_iso, &trade_date);
    ctx.repo.put_doc(DocKind::ExpertPerformance, SINGLETON, &now_iso, &synced).await?;

    // ---- 5. 短期记忆维护 + 中期压缩（统计式；LLM 压缩后续接入） ----
    let mut store: ExpertMemoryStore = ctx
        .repo
        .get_doc(DocKind::ExpertMemory, "store")
        .await?
        .unwrap_or(ExpertMemoryStore {
            version: 1,
            updated_at: String::new(),
            memories: Default::default(),
        });
    let overflow = mem::update_short_term_memories(&mut store, &entries, &now_iso);
    let compressed_experts = overflow.len();
    for (expert_id, overflow_entries) in overflow {
        let existing_mid = store.memories.get(&expert_id).and_then(|m| m.mid_term.clone());
        let compressed =
            mem::statistical_mid_term(&overflow_entries, existing_mid.as_ref(), &now_iso);
        if let Some(memory) = store.memories.get_mut(&expert_id) {
            memory.mid_term = Some(compressed);
        }
    }
    store.updated_at = now_iso.clone();
    ctx.repo.put_doc(DocKind::ExpertMemory, "store", &now_iso, &store).await?;

    // ---- 6. 权益快照 ----
    let positions = ctx.repo.all_positions().await?;
    let trades = ctx.repo.all_trades().await?;
    let exposure: f64 = positions.iter().map(|p| p.weight).sum();
    let floating: f64 = positions.iter().map(|p| p.weight * p.return_percent / 100.0).sum();
    let realized_today: f64 = trades
        .iter()
        .filter(|t| {
            t.action == TradeAction::Sell
                && t.trade_date.starts_with(&trade_date)
                && t.pnl_percent.is_some()
        })
        .map(|t| t.weight * t.pnl_percent.unwrap() / 100.0)
        .sum();
    // 净值：以历史快照最后一条为基准复利
    let history = ctx.repo.all_daily_equity().await?;
    let prev_equity = history.last().map(|s| s.total_equity).unwrap_or(1.0);
    let total_equity = prev_equity * (1.0 + realized_today);
    let peak = history.iter().map(|s| s.total_equity).fold(total_equity, f64::max);
    let drawdown = if peak > 0.0 { (total_equity - peak) / peak * 100.0 } else { 0.0 };
    ctx.repo
        .upsert_daily_equity(&DailyEquitySnapshot {
            date: trade_date.clone(),
            total_equity: (total_equity * 10000.0).round() / 10000.0,
            exposure: (exposure * 10000.0).round() / 10000.0,
            floating_return_pct: (floating * 10000.0).round() / 100.0,
            realized_return_pct: (realized_today * 10000.0).round() / 100.0,
            drawdown_pct: (drawdown * 100.0).round() / 100.0,
            position_count: positions.len() as u32,
            generated_at: now_iso.clone(),
        })
        .await?;

    // ---- 7. 汇总与面板 ----
    let watch_logs = ctx.repo.all_watch_logs().await?;
    let weekly = mem::build_weekly_summary(&trades, &watch_logs);
    let monthly = mem::build_monthly_summary(&trades, &watch_logs);
    ctx.repo.put_doc(DocKind::WeeklySummary, SINGLETON, &now_iso, &weekly).await?;
    ctx.repo.put_doc(DocKind::MonthlySummary, SINGLETON, &now_iso, &monthly).await?;
    let model_groups: Vec<ModelGroupPerformance> = build_model_groups(&synced);
    ctx.repo.put_doc(DocKind::ModelGroups, SINGLETON, &now_iso, &model_groups).await?;
    let market_state: Option<MarketState> =
        ctx.repo.get_doc(DocKind::MarketState, &trade_date).await?;
    if let Some(m) = &market_state {
        let dashboard =
            mem::build_performance_dashboard(&signals, &watch_logs, &trades, &model_groups, m);
        ctx.repo.put_doc(DocKind::PerformanceDashboard, SINGLETON, &now_iso, &dashboard).await?;
    }

    // ---- 8. 周报（周五）/ 月报（月末） ----
    use chrono::Datelike;
    let is_friday = today.weekday() == chrono::Weekday::Fri;
    let is_month_end = {
        let next = today + chrono::Duration::days(1);
        next.month() != today.month()
    };
    let mut weekly_generated = false;
    let mut monthly_generated = false;
    if is_friday || force_reports {
        if let Some(week) = weekly.first() {
            let notification = AutoReportNotification {
                id: format!("weekly-{}", week.week_label),
                notification_type: ReportNotificationType::WeeklyReport,
                generated_at: now_iso.clone(),
                period_label: week.week_label.clone(),
                title: format!("周报 {}", week.week_label),
                summary: format!(
                    "本周交易 {} 笔，胜率 {:.0}%，收益 {:+.2}%，累计 {:+.2}%，最大回撤 {:.2}%",
                    week.trade_count,
                    week.win_rate * 100.0,
                    week.weekly_return,
                    week.cumulative_return,
                    week.max_drawdown
                ),
                acknowledged: false,
            };
            ctx.repo
                .put_doc(DocKind::Notification, &notification.id, &now_iso, &notification)
                .await?;
            weekly_generated = true;
        }
    }
    if is_month_end || force_reports {
        if let Some(month) = monthly.first() {
            let notification = AutoReportNotification {
                id: format!("monthly-{}", month.month_label),
                notification_type: ReportNotificationType::MonthlyReport,
                generated_at: now_iso.clone(),
                period_label: month.month_label.clone(),
                title: format!("月报 {}", month.month_label),
                summary: format!(
                    "本月交易 {} 笔，胜率 {:.0}%，收益 {:+.2}%，最大回撤 {:.2}%",
                    month.trade_count,
                    month.win_rate * 100.0,
                    month.monthly_return,
                    month.max_drawdown
                ),
                acknowledged: false,
            };
            ctx.repo
                .put_doc(DocKind::Notification, &notification.id, &now_iso, &notification)
                .await?;
            monthly_generated = true;
        }
    }

    // ---- 9. 运行状态 ----
    let mut runtime: RuntimeStatus = ctx
        .repo
        .get_doc(DocKind::RuntimeStatus, SINGLETON)
        .await?
        .ok_or_else(|| anyhow::anyhow!("无运行状态"))?;
    runtime.post_market_at = Some(now_iso.clone());
    ctx.repo.put_doc(DocKind::RuntimeStatus, SINGLETON, &now_iso, &runtime).await?;

    tracing::info!(
        "[盘后] 完成: 结算 {settled} 条记忆，压缩 {compressed_experts} 位专家，持仓刷新 {positions_refreshed}"
    );
    Ok(PostMarketSummary {
        trade_date,
        settled_entries: settled,
        compressed_experts,
        positions_refreshed,
        weekly_report: weekly_generated,
        monthly_report: monthly_generated,
    })
}

/// 模型组表现：按 providerId/modelId 分组聚合专家 outcomes。
fn build_model_groups(perf: &ExpertPerformanceData) -> Vec<ModelGroupPerformance> {
    struct Agg {
        provider_name: Option<String>,
        count: u32,
        correct: u32,
        confidence_sum: f64,
        simulated: bool,
    }
    let mut groups: HashMap<String, Agg> = HashMap::new();
    for entry in &perf.entries {
        for outcome in &entry.recent_outcomes {
            let group_key = match (&outcome.provider_id, &outcome.model_id) {
                (Some(p), Some(m)) if m != "rule-fallback" && m != "rule-engine" => {
                    format!("{p}/{m}")
                }
                _ => "rules".to_string(),
            };
            let agg = groups.entry(group_key).or_insert(Agg {
                provider_name: outcome.provider_name.clone(),
                count: 0,
                correct: 0,
                confidence_sum: 0.0,
                simulated: outcome.model_id.as_deref().is_none_or(|m| m == "rule-fallback"),
            });
            agg.count += 1;
            agg.correct += outcome.correct as u32;
            agg.confidence_sum += outcome.confidence;
        }
    }
    let mut result: Vec<ModelGroupPerformance> = groups
        .into_iter()
        .map(|(group, agg)| {
            let win_rate = if agg.count > 0 { agg.correct as f64 / agg.count as f64 } else { 0.0 };
            let avg_conf =
                if agg.count > 0 { agg.confidence_sum / agg.count as f64 } else { 50.0 };
            let (provider_id, model_id) = group
                .split_once('/')
                .map(|(p, m)| (Some(p.to_string()), Some(m.to_string())))
                .unwrap_or((None, None));
            ModelGroupPerformance {
                display_name: Some(match (&model_id, &agg.provider_name) {
                    (Some(m), Some(p)) => format!("{m} ({p})"),
                    _ => group.clone(),
                }),
                group,
                model_id,
                provider_id,
                provider_name: agg.provider_name,
                prediction_count: agg.count,
                win_rate: (win_rate * 10000.0).round() / 10000.0,
                average_confidence: (avg_conf * 100.0).round() / 100.0,
                calibration: ((avg_conf / 100.0 - win_rate).abs() * 10000.0).round() / 10000.0,
                weight: 1.0,
                is_simulated: agg.simulated,
            }
        })
        .collect();
    result.sort_by(|a, b| b.win_rate.total_cmp(&a.win_rate));
    result
}
