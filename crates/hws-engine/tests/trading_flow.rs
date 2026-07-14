//! 模拟完整交易日：盘前分析 → 自动执行 → 盘中轮询/告警/自动平仓 →
//! 确认/拒绝/平仓/减仓/风控熔断，全链不出网（MockSource 提供行情与K线）。

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::NaiveDate;
use hws_core::types::*;
use hws_engine::data::DataSource;
use hws_engine::pipeline::{run_auto_decisions, run_daily_analysis, DailyRunOptions};
use hws_engine::trading::TradingContext;
use hws_store::documents::{DocKind, SINGLETON};
use hws_store::repo::Repo;

/// 可变价格的 mock 数据源。
struct MockSource {
    /// code → (基准价, 当前波动系数)
    prices: std::sync::RwLock<HashMap<String, f64>>,
}

impl MockSource {
    fn new(codes: &[(&str, f64)]) -> Self {
        Self {
            prices: std::sync::RwLock::new(
                codes.iter().map(|(c, p)| (c.to_string(), *p)).collect(),
            ),
        }
    }

    fn set_price(&self, code: &str, price: f64) {
        self.prices.write().unwrap().insert(code.to_string(), price);
    }
}

#[async_trait]
impl DataSource for MockSource {
    async fn fetch_csi500_constituents(&self) -> anyhow::Result<Vec<WatchlistCandidate>> {
        Ok(self
            .prices
            .read()
            .unwrap()
            .keys()
            .map(|code| WatchlistCandidate {
                code: code.clone(),
                name: format!("股票{code}"),
                market: Market::Sh,
                exchange: "测试".into(),
                industry_name: Some("测试行业".into()),
            })
            .collect())
    }

    async fn fetch_all_a_stocks(&self) -> anyhow::Result<Vec<WatchlistCandidate>> {
        self.fetch_csi500_constituents().await
    }

    async fn fetch_spot_quotes(&self, codes: &[String]) -> anyhow::Result<Vec<SpotQuote>> {
        let prices = self.prices.read().unwrap();
        Ok(codes
            .iter()
            .filter_map(|code| {
                let price = *prices.get(code)?;
                Some(SpotQuote {
                    code: code.clone(),
                    name: format!("股票{code}"),
                    industry_name: Some("测试行业".into()),
                    latest_price: price,
                    change_percent: 1.0,
                    turnover_rate: 5.0,
                    high: price * 1.02,
                    low: price * 0.99,
                    open: price * 0.995,
                    previous_close: price / 1.01,
                    total_market_cap: 1e10,
                    circulating_market_cap: 8e9,
                })
            })
            .collect())
    }

    async fn fetch_kline(&self, code: &str, limit: u32) -> anyhow::Result<Vec<KlinePoint>> {
        let base = *self.prices.read().unwrap().get(code).unwrap_or(&10.0);
        // 温和上升趋势 + 足量流动性，能通过硬性过滤并拿到不错的技术分
        Ok((0..limit.min(120))
            .map(|i| {
                let n = limit.min(120);
                let price = base * (0.85 + 0.15 * (i as f64 / n as f64));
                KlinePoint {
                    date: format!("2026-{:02}-{:02}", 1 + i / 28, 1 + i % 28),
                    open: price * 0.995,
                    close: price,
                    high: price * 1.015,
                    low: price * 0.985,
                    volume: 500_000.0,
                    turnover: price * 500_000.0 * 100.0,
                    amplitude: 3.0,
                    change_percent: 0.5,
                    change_amount: price * 0.005,
                    turnover_rate: 4.0,
                }
            })
            .collect())
    }

    async fn fetch_csi500_index_history(&self) -> anyhow::Result<Vec<IndexHistoryItem>> {
        Ok((0..40)
            .map(|i| IndexHistoryItem {
                date: format!("2026-06-{:02}", 1 + i % 28),
                close: 8000.0 + i as f64 * 10.0,
                turnover: 1e11,
            })
            .collect())
    }

    async fn fetch_trade_dates(&self, _year: i32) -> anyhow::Result<Vec<NaiveDate>> {
        Ok(vec![])
    }
}

async fn setup() -> (Arc<TradingContext>, Arc<MockSource>) {
    let pool = hws_store::open_memory_db().await.unwrap();
    let repo = Arc::new(Repo::new(pool));

    // 基础配置
    use hws_core::types::*;
    let regimes = [
        MarketRegime::BullTrend,
        MarketRegime::BearTrend,
        MarketRegime::HighVolatility,
        MarketRegime::LowVolatilityRange,
        MarketRegime::NormalRange,
    ];
    let mut market_thresholds = std::collections::BTreeMap::new();
    let mut fusion = std::collections::BTreeMap::new();
    for r in regimes {
        market_thresholds.insert(
            r,
            Thresholds {
                min_composite_score: 60.0, // 放低门槛让 mock 数据能出 buy
                min_expert_consensus: 0.5,
                min_technical_score: 40.0,
                min_quant_score: 40.0,
            },
        );
        fusion.insert(r, FusionWeights { expert: 0.4, technical: 0.35, quant: 0.25 });
    }
    let config = StrategyConfig {
        max_positions: 5,
        max_single_position: 0.3,
        max_total_position: 1.0,
        stop_loss_percent: 5.0,
        intraday_auto_close_loss_percent: Some(3.0),
        intraday_auto_close_profit_percent: Some(50.0), // 不触发止盈干扰测试
        take_profit_percent1: 8.0,
        take_profit_percent2: 15.0,
        max_hold_days: 10,
        min_turnover_amount20d: 1_000_000.0,
        min_amplitude20d: 1.0,
        max_continuous_decline_days: 12,
        market_thresholds,
        fusion_weights_by_regime: fusion,
        low_liquidity_guardrail: LowLiquidityGuardrail {
            volume_percentile_threshold: 0.05,
            crisis_rising_ratio_threshold: 0.2,
            score_penalty: 5.0,
            max_position_ratio: 0.65,
            crisis_max_position_ratio: 0.35,
        },
        trailing_stop: TrailingStopConfig { activation_percent: 6.0, pullback_percent: 3.0 },
        portfolio_risk_limits: PortfolioRiskLimits {
            max_daily_loss_percent: 10.0,
            max_weekly_loss_percent: 20.0,
            max_monthly_loss_percent: 30.0,
            max_drawdown_percent: 40.0,
        },
    };
    repo.put_doc(DocKind::StrategyConfig, SINGLETON, "", &config).await.unwrap();
    let runtime = RuntimeStatus {
        last_run_at: None,
        last_success_at: None,
        last_error: None,
        stock_pool_refreshed_at: None,
        latest_signal_date: None,
        run_state: RunState::Idle,
        current_run: None,
        quote_cache_at: None,
        index_history_cache_at: None,
        latest_successful_signal_date: None,
        is_using_fallback: false,
        stale_reasons: vec![],
        risk_control: RiskControlState {
            paused: false,
            pause_reason: None,
            paused_at: None,
            daily_loss_percent: 0.0,
            weekly_loss_percent: 0.0,
            monthly_loss_percent: 0.0,
            max_drawdown_percent: 0.0,
            daily_loss_breached: false,
            weekly_loss_breached: false,
            monthly_loss_breached: false,
            max_drawdown_breached: false,
            last_checked_at: None,
        },
        post_market_at: None,
    };
    repo.put_doc(DocKind::RuntimeStatus, SINGLETON, "", &runtime).await.unwrap();

    let source = Arc::new(MockSource::new(&[
        ("600001", 10.0),
        ("600002", 20.0),
        ("600003", 30.0),
    ]));
    let mut ctx = TradingContext::new(repo, source.clone());
    ctx.bypass_trading_hours = true; // 测试不受真实时刻限制
    (Arc::new(ctx), source)
}

#[tokio::test]
async fn full_trading_day_simulation() {
    let (ctx, source) = setup().await;

    // ---- 08:05 盘前分析 ----
    let summary = run_daily_analysis(&ctx, &DailyRunOptions::default()).await.unwrap();
    assert_eq!(summary.stock_pool_size, 3);
    assert!(summary.signal_count > 0, "应产出信号");
    let trade_date = summary.trade_date.clone();

    // 专家是规则 fallback（isSimulated）→ 全部被压 watch，无 strong_buy
    let signals = ctx.repo.signals_by_date(&trade_date).await.unwrap();
    assert!(signals.iter().all(|s| s.expert.is_simulated));
    assert!(
        signals.iter().all(|s| !matches!(s.action, SignalAction::StrongBuy | SignalAction::Buy)),
        "LLM 全降级必须禁止自动买入"
    );

    // ---- 09:31 自动执行：无 strong_buy → 0 笔 ----
    let executed = run_auto_decisions(&ctx, &trade_date).await.unwrap();
    assert_eq!(executed, 0, "isSimulated 信号不可自动买入");

    // ---- 用户推翻观望，手动开仓（user_override 路径） ----
    let watch_signal = signals
        .iter()
        .find(|s| s.action == SignalAction::Watch)
        .expect("应有 watch 信号");
    let request = TradeRequest {
        quantity: Some(100.0),
        weight: Some(0.2),
        note: Some("测试开仓".into()),
        ..Default::default()
    };
    let position = ctx
        .confirm_signal(&watch_signal.id, &request, false, true)
        .await
        .unwrap()
        .expect("应成功开仓");
    assert_eq!(position.weight, 0.2);
    assert_eq!(position.action, PositionAction::Hold);
    // 交易记录 sourceDecision = user_override
    let trades = ctx.repo.all_trades().await.unwrap();
    assert_eq!(trades.len(), 1);
    assert_eq!(trades[0].source_decision, DecisionSource::UserOverride);

    // 重复确认同一信号 → 拒绝
    assert!(ctx.confirm_signal(&watch_signal.id, &request, false, true).await.is_err());

    // ---- 拒绝另一个信号 ----
    if let Some(other) = signals.iter().find(|s| s.id != watch_signal.id) {
        let rejected = ctx
            .reject_signal(&other.id, "不看好", DecisionSource::UserRejected)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(rejected.decision_source, DecisionSource::UserRejected);
    }

    // ---- 盘中：价格暴跌 6% → 止损告警 + 自动平仓（3% 阈值） ----
    let code = position.code.clone();
    let crash_price = position.cost_price * 0.94;
    source.set_price(&code, crash_price);
    let alerts = ctx.poll_intraday_once().await.unwrap();
    assert!(
        alerts.iter().any(|a| a.alert_type == IntradayAlertType::StopLoss),
        "6% 亏损应产生止损告警: {alerts:?}"
    );
    // 但 T+1：开仓当天不可卖出 → 自动平仓被 T+1 拦截，持仓应还在
    let positions = ctx.repo.all_positions().await.unwrap();
    assert_eq!(positions.len(), 1, "T+1 限制下当天不可自动平仓");

    // 同类型告警去重：再轮询一次不新增
    let alerts2 = ctx.poll_intraday_once().await.unwrap();
    assert!(
        !alerts2.iter().any(|a| a.alert_type == IntradayAlertType::StopLoss),
        "未确认的同类型告警不应重复"
    );

    // ---- 次日场景：改 open_date 模拟隔日，减仓 + 平仓 ----
    let mut position = ctx.repo.all_positions().await.unwrap().remove(0);
    position.open_date = "2026-07-10".into(); // 早于今天
    position.opened_at = "2026-07-10T09:31:00+00:00".into();
    position.last_trade_at = None;
    ctx.repo.upsert_position(&position).await.unwrap();

    // 价格回升到 +10%
    source.set_price(&code, position.cost_price * 1.10);

    // 减仓一半仓位的 25%
    let reduce_request = TradeRequest {
        weight_delta: Some(0.05),
        client_nonce: Some("reduce-1".into()),
        ..Default::default()
    };
    let reduce_trade =
        ctx.reduce_position(&position.id, &reduce_request).await.unwrap().unwrap();
    assert_eq!(reduce_trade.weight, 0.05);
    assert_eq!(reduce_trade.pnl_percent, Some(10.0));
    // clientNonce 幂等：同 nonce 重复减仓被拒
    assert!(ctx.reduce_position(&position.id, &reduce_request).await.is_err());
    // 2 秒幂等窗口：即使换 nonce 也被拒
    let reduce_request2 = TradeRequest {
        weight_delta: Some(0.05),
        client_nonce: Some("reduce-2".into()),
        ..Default::default()
    };
    assert!(ctx.reduce_position(&position.id, &reduce_request2).await.is_err());

    // 清掉幂等窗口后平仓
    let mut p = ctx.repo.all_positions().await.unwrap().remove(0);
    p.last_trade_at = None;
    ctx.repo.upsert_position(&p).await.unwrap();
    let close_trade = ctx
        .close_position(&p.id, &TradeRequest::default())
        .await
        .unwrap()
        .expect("应成功平仓");
    assert_eq!(close_trade.pnl_percent, Some(10.0));
    assert!(ctx.repo.all_positions().await.unwrap().is_empty());

    // 风控状态已刷新（盈利不触发熔断）
    let runtime: RuntimeStatus =
        ctx.repo.get_doc(DocKind::RuntimeStatus, SINGLETON).await.unwrap().unwrap();
    assert!(!runtime.risk_control.paused);
    assert!(runtime.risk_control.last_checked_at.is_some());
}

#[tokio::test]
async fn risk_pause_blocks_new_position() {
    let (ctx, _source) = setup().await;
    let summary = run_daily_analysis(&ctx, &DailyRunOptions::default()).await.unwrap();
    let signals = ctx.repo.signals_by_date(&summary.trade_date).await.unwrap();
    let signal = &signals[0];

    // 手动把风控置为 paused
    let mut runtime: RuntimeStatus =
        ctx.repo.get_doc(DocKind::RuntimeStatus, SINGLETON).await.unwrap().unwrap();
    runtime.risk_control.paused = true;
    runtime.risk_control.pause_reason = Some("测试熔断".into());
    ctx.repo.put_doc(DocKind::RuntimeStatus, SINGLETON, "", &runtime).await.unwrap();

    let request = TradeRequest {
        quantity: Some(100.0),
        weight: Some(0.1),
        ..Default::default()
    };
    let err = ctx.confirm_signal(&signal.id, &request, false, true).await.unwrap_err();
    assert!(err.to_string().contains("风控"), "err = {err}");
    // veto_paused 事件已落库
    let events = ctx.repo.all_risk_events().await.unwrap();
    assert!(events.iter().any(|e| e.event_type == RiskEventType::VetoPaused));
}

#[tokio::test]
async fn dismiss_action_flow() {
    let (ctx, source) = setup().await;
    let summary = run_daily_analysis(&ctx, &DailyRunOptions::default()).await.unwrap();
    let signals = ctx.repo.signals_by_date(&summary.trade_date).await.unwrap();
    let request = TradeRequest {
        quantity: Some(100.0),
        weight: Some(0.2),
        ..Default::default()
    };
    let position =
        ctx.confirm_signal(&signals[0].id, &request, false, true).await.unwrap().unwrap();

    // 触发 tp1（+9%）→ 刷新运行时 → action=reduce
    source.set_price(&position.code, position.cost_price * 1.09);
    ctx.refresh_positions_runtime().await.unwrap();
    let p = ctx.repo.all_positions().await.unwrap().remove(0);
    assert_eq!(p.action, PositionAction::Reduce);

    // 忽略提醒 → hold + dismissed
    let dismissed = ctx.dismiss_position_action(&p.id).await.unwrap().unwrap();
    assert_eq!(dismissed.action, PositionAction::Hold);
    assert_eq!(dismissed.dismissed_action, Some(PositionAction::Reduce));

    // 再刷新：同级别提醒被抑制
    ctx.refresh_positions_runtime().await.unwrap();
    let p = ctx.repo.all_positions().await.unwrap().remove(0);
    assert_eq!(p.action, PositionAction::Hold);
}

#[tokio::test]
async fn post_market_full_chain() {
    let (ctx, source) = setup().await;
    // 盘前 → 开仓 → 拉高价格 → 盘后
    let summary = run_daily_analysis(&ctx, &DailyRunOptions::default()).await.unwrap();
    let signals = ctx.repo.signals_by_date(&summary.trade_date).await.unwrap();
    let request = TradeRequest {
        quantity: Some(100.0),
        weight: Some(0.2),
        ..Default::default()
    };
    let position =
        ctx.confirm_signal(&signals[0].id, &request, false, true).await.unwrap().unwrap();
    source.set_price(&position.code, position.cost_price * 1.05);

    let result = hws_engine::postmarket::run_post_market(
        &ctx,
        Some(summary.trade_date.clone()),
        true, // 强制生成周报月报
    )
    .await
    .unwrap();

    // 信号 realtime 已结算（收盘价定格）
    let refreshed = ctx.repo.signals_by_date(&summary.trade_date).await.unwrap();
    assert!(refreshed.iter().all(|s| s.realtime.is_some()), "盘后应回填 realtime");

    // 权益快照已写入
    let equity = ctx.repo.all_daily_equity().await.unwrap();
    assert_eq!(equity.len(), 1);
    assert_eq!(equity[0].position_count, 1);
    assert!(equity[0].exposure > 0.19 && equity[0].exposure < 0.21);

    // 周报月报通知已生成
    assert!(result.weekly_report && result.monthly_report);
    let notifications: Vec<(String, AutoReportNotification)> =
        ctx.repo.list_docs(hws_store::documents::DocKind::Notification).await.unwrap();
    assert_eq!(notifications.len(), 2);

    // 汇总与面板已落库
    let weekly: Option<Vec<WeeklySummary>> = ctx
        .repo
        .get_doc(hws_store::documents::DocKind::WeeklySummary, SINGLETON)
        .await
        .unwrap();
    assert!(weekly.is_some_and(|w| !w.is_empty()));
    let dashboard: Option<PerformanceDashboard> = ctx
        .repo
        .get_doc(hws_store::documents::DocKind::PerformanceDashboard, SINGLETON)
        .await
        .unwrap();
    assert!(dashboard.is_some());

    // 记忆条目：规则 fallback 专家的投票为空数组（votes=[]），
    // 结算数为 0 是 mock 环境的正常结果——LLM 投票才有 votes
    assert_eq!(result.settled_entries, 0);

    // 运行状态 post_market_at 已标记
    let runtime: RuntimeStatus = ctx
        .repo
        .get_doc(hws_store::documents::DocKind::RuntimeStatus, SINGLETON)
        .await
        .unwrap()
        .unwrap();
    assert!(runtime.post_market_at.is_some());
}
