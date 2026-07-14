//! 盘前分析编排 + 调度器（runStockAnalysisDaily 核心链 + scheduler.ts）。
//!
//! 编排链：股票池 → 行情 → 指数历史 → 市场状态 → K线 → 快照 → 横截面
//! → 候选池预筛 → LLM 投票（可选）→ 信号 → 持仓评估 → 落库。
//!
//! 调度（北京时间，仅交易日）：
//! - 08:05 盘前分析
//! - 09:31 开盘自动执行（strong_buy 自动买入）
//! - 09:30-15:00 每 60s 盘中轮询 + 每 5min 刷新持仓运行时
//! - 16:00 盘后（M7 完整实现；本期占位刷新持仓与风控）

use std::collections::HashMap;
use std::sync::Arc;

use hws_core::calendar::is_within_trading_hours;
use hws_core::types::*;
use hws_store::documents::{DocKind, SINGLETON};

use crate::trading::TradingContext;

/// 盘前分析选项。
pub struct DailyRunOptions {
    /// 对候选池预筛 TOP N 跑 LLM 投票（0 = 全用规则 fallback）
    pub llm_top: usize,
    /// 覆盖交易日（默认北京今日；终极对照/重放用）
    pub trade_date: Option<String>,
    /// 每只候选的 K 线根数
    pub kline_limit: u32,
    /// 候选池上限（预筛后进入完整评分的数量）
    pub candidate_limit: usize,
}

impl Default for DailyRunOptions {
    fn default() -> Self {
        Self { llm_top: 0, trade_date: None, kline_limit: 250, candidate_limit: 40 }
    }
}

pub struct DailyRunSummary {
    pub trade_date: String,
    pub stock_pool_size: usize,
    pub candidate_pool_size: usize,
    pub signal_count: usize,
    pub buy_count: usize,
    pub llm_voted: usize,
}

/// runStockAnalysisDaily：完整盘前分析。
pub async fn run_daily_analysis(
    ctx: &TradingContext,
    options: &DailyRunOptions,
) -> anyhow::Result<DailyRunSummary> {
    let now_iso = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let beijing_today =
        (chrono::Utc::now() + chrono::Duration::hours(8)).date_naive().to_string();
    let trade_date = options.trade_date.clone().unwrap_or(beijing_today);

    // 1. 股票池（缓存 → 过期刷新）
    let mut stock_pool: Vec<WatchlistCandidate> =
        ctx.repo.get_doc(DocKind::StockPool, SINGLETON).await?.unwrap_or_default();
    if stock_pool.is_empty() {
        stock_pool = ctx.source.fetch_csi500_constituents().await?;
        ctx.repo.put_doc(DocKind::StockPool, SINGLETON, &now_iso, &stock_pool).await?;
    }
    tracing::info!("[盘前] 股票池 {} 只", stock_pool.len());

    // 2. 全池行情
    let codes: Vec<String> = stock_pool.iter().map(|c| c.code.clone()).collect();
    let quotes_vec = ctx.source.fetch_spot_quotes(&codes).await?;
    let quote_cache = QuoteCache { fetched_at: now_iso.clone(), quotes: quotes_vec.clone() };
    ctx.repo.put_doc(DocKind::QuoteCache, SINGLETON, &now_iso, &quote_cache).await?;
    let quotes: HashMap<String, SpotQuote> =
        quotes_vec.into_iter().map(|q| (q.code.clone(), q)).collect();
    tracing::info!("[盘前] 行情 {} 条", quotes.len());

    // 3. 指数历史 → 市场状态
    let index_history = match ctx.source.fetch_csi500_index_history().await {
        Ok(items) => {
            let cache = IndexHistoryCache { fetched_at: now_iso.clone(), items: items.clone() };
            ctx.repo.put_doc(DocKind::IndexHistoryCache, SINGLETON, &now_iso, &cache).await?;
            items
        }
        Err(e) => {
            tracing::warn!("[盘前] 指数历史拉取失败，回退缓存: {e}");
            ctx.repo
                .get_doc::<IndexHistoryCache>(DocKind::IndexHistoryCache, SINGLETON)
                .await?
                .map(|c| c.items)
                .unwrap_or_default()
        }
    };
    let stock_returns: Vec<f64> = stock_pool
        .iter()
        .filter_map(|c| quotes.get(&c.code))
        .map(|q| q.change_percent)
        .collect();
    let market_state = hws_core::market::build_market_state(
        &trade_date,
        &stock_returns,
        &index_history,
        hws_core::market::SocialSentimentInput::default(),
    );
    ctx.repo.put_doc(DocKind::MarketState, &trade_date, &now_iso, &market_state).await?;
    tracing::info!(
        "[盘前] 市场状态 {:?}/{:?} regime={:?}",
        market_state.trend,
        market_state.volatility,
        hws_core::market::market_regime(&market_state)
    );

    let config: StrategyConfig = ctx
        .repo
        .get_doc(DocKind::StrategyConfig, SINGLETON)
        .await?
        .ok_or_else(|| anyhow::anyhow!("无策略配置"))?;

    // 4. 硬性过滤（成交额/振幅/连跌）后按候选池分预筛
    let strength_map = hws_core::scoring::build_industry_strength_map(&stock_pool, &quotes);

    // K 线：优先库内缓存（>=60 根），缺的拉新
    let mut history_map: HashMap<String, Vec<KlinePoint>> = HashMap::new();
    for candidate in &stock_pool {
        if !quotes.contains_key(&candidate.code) {
            continue;
        }
        let cached = ctx.repo.kline_history(&candidate.code, options.kline_limit as i64).await?;
        if cached.len() >= 60 {
            history_map.insert(candidate.code.clone(), cached);
        }
    }
    // 缓存不足的拉取（限流：顺序拉，最多补 candidate_limit*2 只）
    let mut fetched = 0usize;
    for candidate in &stock_pool {
        if history_map.contains_key(&candidate.code) || !quotes.contains_key(&candidate.code) {
            continue;
        }
        if fetched >= options.candidate_limit * 2 {
            break;
        }
        match ctx.source.fetch_kline(&candidate.code, options.kline_limit).await {
            Ok(points) => {
                for k in &points {
                    ctx.repo.upsert_kline(&candidate.code, k).await?;
                }
                history_map.insert(candidate.code.clone(), points);
                fetched += 1;
            }
            Err(e) => tracing::warn!("[盘前] {} K线拉取失败: {e}", candidate.code),
        }
    }
    tracing::info!("[盘前] K线覆盖 {} 只（新拉 {fetched}）", history_map.len());

    let trend_map =
        hws_core::scoring::build_industry_trend_map(&stock_pool, &quotes, &history_map);

    // 快照 + 横截面
    let mut snapshots: Vec<StockSnapshot> = stock_pool
        .iter()
        .filter_map(|c| {
            let quote = quotes.get(&c.code)?;
            let history = history_map.get(&c.code)?;
            Some(hws_core::scoring::build_snapshot(
                c,
                quote,
                history,
                &config,
                Some(&strength_map),
                Some(&trend_map),
            ))
        })
        .collect();
    hws_core::scoring::apply_cross_sectional_momentum_ranks(&mut snapshots);

    // 候选池预筛
    let mut ranked: Vec<(usize, f64)> = snapshots
        .iter()
        .enumerate()
        .map(|(i, s)| (i, hws_core::scoring::build_candidate_pool_score(s)))
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    let candidate_indices: Vec<usize> =
        ranked.iter().take(options.candidate_limit).map(|(i, _)| *i).collect();
    tracing::info!("[盘前] 候选池 {} 只（快照 {}）", candidate_indices.len(), snapshots.len());

    // 5. LLM 投票（TOP N）
    let mut expert_scores: HashMap<String, ExpertScore> = HashMap::new();
    let mut llm_voted = 0;
    if options.llm_top > 0 {
        let ai_config: Option<AIConfig> = ctx.repo.get_doc(DocKind::AiConfig, SINGLETON).await?;
        if let Some(ai_config) = ai_config.filter(|c| {
            c.providers.iter().any(|p| p.enabled && !p.api_key.is_empty())
                && c.experts.iter().any(|e| e.enabled && e.assigned_model.is_some())
        }) {
            for &idx in candidate_indices.iter().take(options.llm_top) {
                let s = &snapshots[idx];
                let result = crate::llm::voting::run_expert_voting(
                    crate::llm::voting::VotingInputs {
                        snapshot: s,
                        market_state: &market_state,
                        ai_config: &ai_config,
                        expert_weights: None,
                        profiles: None,
                        fact_pool_summary: None,
                        memory_store: None,
                        history: history_map.get(&s.code).map(Vec::as_slice),
                        fact_pool: None,
                        fundamentals: None,
                    },
                )
                .await;
                expert_scores.insert(s.code.clone(), result.score);
                llm_voted += 1;
            }
        } else {
            tracing::warn!("[盘前] AI 配置不可用（无启用 provider 或专家未分配模型），全部规则 fallback");
        }
    }

    // 6. 信号
    let trades = ctx.repo.all_trades().await?;
    let mut signals: Vec<Signal> = candidate_indices
        .iter()
        .map(|&idx| {
            let s = &snapshots[idx];
            hws_core::fusion::build_signal(hws_core::fusion::SignalInputs {
                snapshot: s,
                market_state: &market_state,
                config: &config,
                expert: expert_scores.get(&s.code).cloned(),
                learned_weights: None,
                history: history_map.get(&s.code).map(Vec::as_slice),
                event_veto: None,
                trades: Some(&trades),
                trade_date: &trade_date,
                created_at: &now_iso,
            })
        })
        .collect();
    signals.sort_by(|a, b| b.final_score.total_cmp(&a.final_score));
    for signal in &signals {
        ctx.repo.upsert_signal(signal).await?;
    }
    let buy_count = signals
        .iter()
        .filter(|s| matches!(s.action, SignalAction::StrongBuy | SignalAction::Buy))
        .count();

    // 7. 持仓运行时刷新 + 运行状态
    let _ = ctx.refresh_positions_runtime().await;
    let mut runtime: RuntimeStatus = ctx
        .repo
        .get_doc(DocKind::RuntimeStatus, SINGLETON)
        .await?
        .ok_or_else(|| anyhow::anyhow!("无运行状态"))?;
    runtime.last_run_at = Some(now_iso.clone());
    runtime.last_success_at = Some(now_iso.clone());
    runtime.last_error = None;
    runtime.latest_signal_date = Some(trade_date.clone());
    runtime.run_state = RunState::Success;
    ctx.repo.put_doc(DocKind::RuntimeStatus, SINGLETON, &now_iso, &runtime).await?;

    tracing::info!(
        "[盘前] 完成: 信号 {} 条（买入 {buy_count}），LLM 投票 {llm_voted} 只",
        signals.len()
    );
    Ok(DailyRunSummary {
        trade_date,
        stock_pool_size: stock_pool.len(),
        candidate_pool_size: candidate_indices.len(),
        signal_count: signals.len(),
        buy_count,
        llm_voted,
    })
}

/// runAutoDecisions：开盘自动执行 strong_buy 信号（09:31）。
pub async fn run_auto_decisions(ctx: &TradingContext, trade_date: &str) -> anyhow::Result<usize> {
    let signals = ctx.repo.signals_by_date(trade_date).await?;
    let mut executed = 0;
    for signal in signals {
        if signal.action != SignalAction::StrongBuy
            || signal.decision_source != DecisionSource::System
        {
            continue;
        }
        let request = TradeRequest {
            quantity: Some(1.0),
            weight: Some(signal.suggested_position.max(0.05)),
            note: Some("系统自动买入：强烈买入信号".into()),
            client_nonce: Some(format!("auto-buy-{}", signal.id)),
            ..Default::default()
        };
        match ctx.confirm_signal(&signal.id, &request, true, true).await {
            Ok(Some(_)) => {
                executed += 1;
                tracing::info!("[自动执行] 开仓 {}", signal.code);
            }
            Ok(None) => {}
            Err(e) => tracing::warn!("[自动执行] {} 被拒: {e}", signal.code),
        }
    }
    Ok(executed)
}

/// 调度器：常驻 tokio 任务，每 30s 检查一次时刻表。
/// 返回 JoinHandle；drop 掉 TradingContext 前应先 abort。
pub fn spawn_scheduler(ctx: Arc<TradingContext>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut last_daily_run: Option<String> = None;
        let mut last_auto_exec: Option<String> = None;
        let mut last_post_market: Option<String> = None;
        let mut last_intraday_poll = std::time::Instant::now() - std::time::Duration::from_secs(120);
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            let beijing = chrono::Utc::now() + chrono::Duration::hours(8);
            let today = beijing.date_naive();
            let time = beijing.time();
            let today_str = today.to_string();

            let is_trading_day = { ctx.calendar.read().unwrap().is_trading_day(today) };
            if !is_trading_day {
                continue;
            }

            // 08:05 盘前分析（当天只跑一次）
            let hhmm = chrono::Timelike::hour(&time) * 100 + chrono::Timelike::minute(&time);
            if hhmm >= 805 && hhmm < 930 && last_daily_run.as_deref() != Some(&today_str) {
                last_daily_run = Some(today_str.clone());
                tracing::info!("[调度] 08:05 盘前分析启动");
                if let Err(e) = run_daily_analysis(&ctx, &DailyRunOptions::default()).await {
                    tracing::error!("[调度] 盘前分析失败: {e:#}");
                }
            }

            // 09:31 自动执行（当天只跑一次）
            if hhmm >= 931 && hhmm < 1000 && last_auto_exec.as_deref() != Some(&today_str) {
                last_auto_exec = Some(today_str.clone());
                tracing::info!("[调度] 09:31 开盘自动执行");
                if let Err(e) = run_auto_decisions(&ctx, &today_str).await {
                    tracing::error!("[调度] 自动执行失败: {e:#}");
                }
            }

            // 交易时段：每 60s 盘中轮询
            if is_within_trading_hours(time)
                && last_intraday_poll.elapsed() >= std::time::Duration::from_secs(60)
            {
                last_intraday_poll = std::time::Instant::now();
                if let Err(e) = ctx.poll_intraday_once().await {
                    tracing::error!("[调度] 盘中轮询失败: {e:#}");
                }
            }

            // 16:00 盘后分析（当天只跑一次）
            if hhmm >= 1600 && hhmm < 1800 && last_post_market.as_deref() != Some(&today_str) {
                last_post_market = Some(today_str.clone());
                tracing::info!("[调度] 16:00 盘后分析启动");
                if let Err(e) =
                    crate::postmarket::run_post_market(&ctx, Some(today_str.clone()), false).await
                {
                    tracing::error!("[调度] 盘后分析失败: {e:#}");
                }
            }
        }
    })
}
