//! 交易执行编排（IO 层：读写库 + 拉行情 + 调 hws-core::trading 纯逻辑）。
//!
//! 对应 service.ts 的 confirmSignal / closePosition / reducePosition /
//! dismissPositionAction / pollIntradayOnce。
//! 互斥：所有交易操作经 tokio Mutex 串行（TS 版 withFileLock 的对等物）。

use std::collections::HashMap;
use std::sync::Arc;

use chrono::NaiveDate;
use hws_core::calendar::{check_trading_availability, TradingCalendar};
use hws_core::trading::{self, AlertIntent, AutoCloseAction, OpenVeto};
use hws_core::types::*;
use hws_store::documents::{DocKind, SINGLETON};
use hws_store::repo::Repo;
use tokio::sync::Mutex;

use crate::data::DataSource;

/// 交易上下文：库 + 数据源 + 交易锁 + 日历。
pub struct TradingContext {
    pub repo: Arc<Repo>,
    pub source: Arc<dyn DataSource>,
    pub calendar: Arc<std::sync::RwLock<TradingCalendar>>,
    trading_lock: Mutex<()>,
    /// clientNonce 幂等缓存（60s 窗口）
    nonce_cache: Mutex<HashMap<String, std::time::Instant>>,
    /// 测试旁路交易时间校验
    pub bypass_trading_hours: bool,
}

impl TradingContext {
    pub fn new(repo: Arc<Repo>, source: Arc<dyn DataSource>) -> Self {
        Self {
            repo,
            source,
            calendar: Arc::new(std::sync::RwLock::new(TradingCalendar::new())),
            trading_lock: Mutex::new(()),
            nonce_cache: Mutex::new(HashMap::new()),
            bypass_trading_hours: false,
        }
    }

    fn now_iso(&self) -> String {
        chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    }

    /// 北京时间今日 YYYY-MM-DD 与当前时刻。
    fn beijing_now(&self) -> (NaiveDate, chrono::NaiveTime) {
        let now = chrono::Utc::now() + chrono::Duration::hours(8);
        (now.date_naive(), now.time())
    }

    fn ensure_trading_hours(&self) -> anyhow::Result<()> {
        if self.bypass_trading_hours {
            return Ok(());
        }
        let (date, time) = self.beijing_now();
        let calendar = self.calendar.read().unwrap();
        let (can_trade, reason) = check_trading_availability(&calendar, date, time);
        anyhow::ensure!(can_trade, "当前不可交易：{}", reason.unwrap_or("未知原因"));
        Ok(())
    }

    async fn check_nonce(&self, nonce: Option<&str>, op: &str) -> anyhow::Result<()> {
        let Some(nonce) = nonce else { return Ok(()) };
        let mut cache = self.nonce_cache.lock().await;
        if let Some(seen) = cache.get(nonce) {
            if seen.elapsed() < std::time::Duration::from_secs(60) {
                anyhow::bail!("{op}请求重复提交（clientNonce={}...），已拒绝", &nonce[..8.min(nonce.len())]);
            }
        }
        // 清理过期
        if cache.len() > 200 {
            cache.retain(|_, t| t.elapsed() < std::time::Duration::from_secs(60));
        }
        Ok(())
    }

    async fn record_nonce(&self, nonce: Option<&str>) {
        if let Some(nonce) = nonce {
            self.nonce_cache.lock().await.insert(nonce.to_string(), std::time::Instant::now());
        }
    }

    /// 实时价：数据源 → 失败回退 fallback。
    async fn resolve_price(&self, code: &str, fallback: f64) -> f64 {
        match self.source.fetch_spot_quotes(&[code.to_string()]).await {
            Ok(quotes) => quotes
                .iter()
                .find(|q| q.code == code && q.latest_price > 0.0)
                .map(|q| q.latest_price)
                .unwrap_or(fallback),
            Err(_) => fallback,
        }
    }

    async fn recent_trade_days(&self, count: usize) -> Vec<String> {
        let (today, _) = self.beijing_now();
        let calendar = self.calendar.read().unwrap();
        calendar
            .recent_trade_dates(today, count)
            .into_iter()
            .map(|d| d.to_string())
            .collect()
    }

    async fn append_risk_event(&self, event_type: RiskEventType, reason: String, code: Option<String>) -> anyhow::Result<()> {
        let now = self.now_iso();
        let event = RiskEvent {
            id: format!("risk-{now}"),
            timestamp: now,
            event_type,
            reason,
            metrics: RiskEventMetrics::default(),
            related_code: code,
            related_position_id: None,
        };
        self.repo.upsert_risk_event(&event).await
    }

    // ==================== 信号确认（开仓） ====================

    /// confirmStockAnalysisSignal。
    pub async fn confirm_signal(
        &self,
        signal_id: &str,
        request: &TradeRequest,
        auto_buy: bool,
        bypass_trading_hours: bool,
    ) -> anyhow::Result<Option<Position>> {
        // 找信号
        let Some(mut signal) = self.find_signal(signal_id).await? else { return Ok(None) };
        anyhow::ensure!(
            signal.decision_source == DecisionSource::System,
            "该信号已被处理（{:?}），不可重复操作",
            signal.decision_source
        );

        let is_buy = matches!(signal.action, SignalAction::StrongBuy | SignalAction::Buy);
        let is_watch_or_none = matches!(signal.action, SignalAction::Watch | SignalAction::None);
        let has_quantity = request.quantity.unwrap_or(0.0) > 0.0;

        // watch/none 确认 + 无数量 = 仅标记已阅
        if is_watch_or_none && !has_quantity {
            signal.decision_source = DecisionSource::UserConfirmed;
            signal.user_decision_note =
                request.note.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(String::from);
            self.repo.upsert_signal(&signal).await?;
            return Ok(None);
        }
        anyhow::ensure!(!(is_buy && !has_quantity), "买入信号必须指定委托数量");
        if !bypass_trading_hours {
            self.ensure_trading_hours()?;
        }

        let _guard = self.trading_lock.lock().await;

        let positions = self.repo.all_positions().await?;
        let config: StrategyConfig = self
            .repo
            .get_doc(DocKind::StrategyConfig, SINGLETON)
            .await?
            .ok_or_else(|| anyhow::anyhow!("无策略配置"))?;
        let blacklist: Vec<String> =
            self.repo.get_doc(DocKind::Blacklist, SINGLETON).await?.unwrap_or_default();
        let runtime: RuntimeStatus = self
            .repo
            .get_doc(DocKind::RuntimeStatus, SINGLETON)
            .await?
            .ok_or_else(|| anyhow::anyhow!("无运行状态"))?;
        let (today, _) = self.beijing_now();
        let market_state: Option<MarketState> =
            self.repo.get_doc(DocKind::MarketState, &today.to_string()).await?;

        // 纯校验链
        let weight = trading::validate_open_position(&trading::OpenGuardInputs {
            signal: &signal,
            positions: &positions,
            config: &config,
            blacklist: &blacklist,
            risk_control: &runtime.risk_control,
            market_state: market_state.as_ref(),
            requested_weight: request.weight,
        })
        .map_err(|veto| match veto {
            OpenVeto::Plain(msg) => anyhow::anyhow!(msg),
            OpenVeto::WithEvent(event_type, msg) => {
                // 异步落事件：此处只能同步返回错误，事件在下方补录
                anyhow::anyhow!("__EVENT__{}__{msg}", event_type_tag(event_type))
            }
        });
        let weight = match weight {
            Ok(w) => w,
            Err(e) => {
                let text = e.to_string();
                if let Some(rest) = text.strip_prefix("__EVENT__") {
                    if let Some((tag, msg)) = rest.split_once("__") {
                        let _ = self
                            .append_risk_event(event_type_from_tag(tag), msg.to_string(), Some(signal.code.clone()))
                            .await;
                        anyhow::bail!("{msg}");
                    }
                }
                return Err(e);
            }
        };

        // 买入价：实时行情 → signal.realtime → signal.latest_price
        let price = match request.price {
            Some(p) if p > 0.0 => p,
            _ => {
                let fallback = signal
                    .realtime
                    .as_ref()
                    .filter(|r| r.latest_price > 0.0)
                    .map(|r| r.latest_price)
                    .unwrap_or(signal.latest_price);
                self.resolve_price(&signal.code, fallback).await
            }
        };
        let quantity = request.quantity.unwrap_or(1.0);
        let source_decision = if auto_buy {
            DecisionSource::SystemAutoBuy
        } else if is_watch_or_none {
            DecisionSource::UserOverride
        } else {
            DecisionSource::UserConfirmed
        };

        let now = self.now_iso();
        let (position, trade) = trading::build_open_position(
            &signal,
            weight,
            price,
            quantity,
            source_decision,
            request.note.as_deref(),
            &config,
            &now,
        );

        // 串行写入：trades → positions → signal
        self.repo.upsert_trade(&trade).await?;
        self.repo.upsert_position(&position).await?;
        signal.decision_source = source_decision;
        signal.user_decision_note =
            request.note.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(String::from);
        self.repo.upsert_signal(&signal).await?;
        tracing::info!("signal confirmed: {} qty={quantity} price={price}", signal.code);
        Ok(Some(position))
    }

    /// rejectStockAnalysisSignal。
    pub async fn reject_signal(
        &self,
        signal_id: &str,
        note: &str,
        decision: DecisionSource,
    ) -> anyhow::Result<Option<Signal>> {
        let Some(mut signal) = self.find_signal(signal_id).await? else { return Ok(None) };
        anyhow::ensure!(
            signal.decision_source == DecisionSource::System,
            "该信号已被处理（{:?}），不可重复操作",
            signal.decision_source
        );
        signal.decision_source = decision;
        signal.user_decision_note = Some(note.trim().to_string());
        self.repo.upsert_signal(&signal).await?;
        Ok(Some(signal))
    }

    async fn find_signal(&self, signal_id: &str) -> anyhow::Result<Option<Signal>> {
        // signal id 格式 signal-<code>-<date>；直接按日期倒序找
        for date in self.repo.signal_dates().await? {
            if let Some(signal) =
                self.repo.signals_by_date(&date).await?.into_iter().find(|s| s.id == signal_id)
            {
                return Ok(Some(signal));
            }
        }
        Ok(None)
    }

    // ==================== 平仓 / 减仓 / 忽略 ====================

    /// closeStockAnalysisPosition。
    pub async fn close_position(
        &self,
        position_id: &str,
        request: &TradeRequest,
    ) -> anyhow::Result<Option<TradeRecord>> {
        self.ensure_trading_hours()?;
        let _guard = self.trading_lock.lock().await;

        let positions = self.repo.all_positions().await?;
        let Some(position) = positions.iter().find(|p| p.id == position_id) else {
            return Ok(None);
        };
        let (today, _) = self.beijing_now();
        trading::assert_can_sell_today(position, &today.to_string())
            .map_err(|e| anyhow::anyhow!(e))?;

        // 幂等：2 秒窗口 + clientNonce
        if let Some(last) = &position.last_trade_at {
            if let Ok(t) = chrono::DateTime::parse_from_rfc3339(last) {
                let elapsed = chrono::Utc::now().signed_duration_since(t);
                anyhow::ensure!(
                    elapsed.num_milliseconds() >= 2000,
                    "平仓操作过于频繁（{}ms 内），请稍后再试",
                    elapsed.num_milliseconds()
                );
            }
        }
        self.check_nonce(request.client_nonce.as_deref(), "平仓").await?;

        let price = match request.price {
            Some(p) if p > 0.0 => p,
            _ => self.resolve_price(&position.code, position.current_price).await,
        };
        let now = self.now_iso();
        let trade = trading::build_close_trade(position, price, request.note.as_deref(), &now);

        // 风控评估
        let mut trades = self.repo.all_trades().await?;
        trades.insert(0, trade.clone());
        let config: StrategyConfig = self
            .repo
            .get_doc(DocKind::StrategyConfig, SINGLETON)
            .await?
            .ok_or_else(|| anyhow::anyhow!("无策略配置"))?;
        let mut runtime: RuntimeStatus = self
            .repo
            .get_doc(DocKind::RuntimeStatus, SINGLETON)
            .await?
            .ok_or_else(|| anyhow::anyhow!("无运行状态"))?;
        let trade_days = self.recent_trade_days(25).await;
        let assessment = trading::assess_portfolio_risk(
            &trades,
            &config.portfolio_risk_limits,
            &runtime.risk_control,
            &trade_days,
            &now,
        );

        // 串行写入
        self.repo.upsert_trade(&trade).await?;
        self.repo.delete_position(position_id).await?;
        runtime.risk_control = assessment.state;
        self.repo.put_doc(DocKind::RuntimeStatus, SINGLETON, &now, &runtime).await?;
        for event in &assessment.new_events {
            self.repo.upsert_risk_event(event).await?;
        }
        self.record_nonce(request.client_nonce.as_deref()).await;
        tracing::info!("position closed: {} price={price} pnl={:?}", position.code, trade.pnl_percent);
        Ok(Some(trade))
    }

    /// reduceStockAnalysisPosition。
    pub async fn reduce_position(
        &self,
        position_id: &str,
        request: &TradeRequest,
    ) -> anyhow::Result<Option<TradeRecord>> {
        self.ensure_trading_hours()?;
        let _guard = self.trading_lock.lock().await;

        let positions = self.repo.all_positions().await?;
        let Some(position) = positions.iter().find(|p| p.id == position_id) else {
            return Ok(None);
        };
        let (today, _) = self.beijing_now();
        trading::assert_can_sell_today(position, &today.to_string())
            .map_err(|e| anyhow::anyhow!(e))?;
        if let Some(last) = &position.last_trade_at {
            if let Ok(t) = chrono::DateTime::parse_from_rfc3339(last) {
                let elapsed = chrono::Utc::now().signed_duration_since(t);
                anyhow::ensure!(
                    elapsed.num_milliseconds() >= 2000,
                    "减仓操作过于频繁（{}ms 内），请稍后再试以避免重复扣减",
                    elapsed.num_milliseconds()
                );
            }
        }
        self.check_nonce(request.client_nonce.as_deref(), "减仓").await?;

        let weight_delta = request.weight_delta.unwrap_or(0.0);
        let price = match request.price {
            Some(p) if p > 0.0 => p,
            _ => self.resolve_price(&position.code, position.current_price).await,
        };
        let now = self.now_iso();
        let (trade, updated) =
            trading::build_reduce(position, weight_delta, price, request.note.as_deref(), &now)
                .map_err(|e| anyhow::anyhow!(e))?;

        let mut trades = self.repo.all_trades().await?;
        trades.insert(0, trade.clone());
        let config: StrategyConfig = self
            .repo
            .get_doc(DocKind::StrategyConfig, SINGLETON)
            .await?
            .ok_or_else(|| anyhow::anyhow!("无策略配置"))?;
        let mut runtime: RuntimeStatus = self
            .repo
            .get_doc(DocKind::RuntimeStatus, SINGLETON)
            .await?
            .ok_or_else(|| anyhow::anyhow!("无运行状态"))?;
        let trade_days = self.recent_trade_days(25).await;
        let assessment = trading::assess_portfolio_risk(
            &trades,
            &config.portfolio_risk_limits,
            &runtime.risk_control,
            &trade_days,
            &now,
        );

        self.repo.upsert_trade(&trade).await?;
        self.repo.upsert_position(&updated).await?;
        runtime.risk_control = assessment.state;
        self.repo.put_doc(DocKind::RuntimeStatus, SINGLETON, &now, &runtime).await?;
        for event in &assessment.new_events {
            self.repo.upsert_risk_event(event).await?;
        }
        self.record_nonce(request.client_nonce.as_deref()).await;
        Ok(Some(trade))
    }

    /// dismissPositionAction。
    pub async fn dismiss_position_action(&self, position_id: &str) -> anyhow::Result<Option<Position>> {
        let _guard = self.trading_lock.lock().await;
        let positions = self.repo.all_positions().await?;
        let Some(position) = positions.iter().find(|p| p.id == position_id) else {
            return Ok(None);
        };
        if position.action == PositionAction::Hold {
            return Ok(Some(position.clone()));
        }
        let runtime: RuntimeStatus = self
            .repo
            .get_doc(DocKind::RuntimeStatus, SINGLETON)
            .await?
            .ok_or_else(|| anyhow::anyhow!("无运行状态"))?;
        anyhow::ensure!(
            !runtime.risk_control.paused,
            "系统风控已限制新开仓，请先解除该限制再处理此告警：{}",
            runtime.risk_control.pause_reason.as_deref().unwrap_or("未知原因")
        );
        let previous = position.action;
        let updated = Position {
            action: PositionAction::Hold,
            action_reason: format!(
                "用户忽略了{}提醒",
                match previous {
                    PositionAction::StopLoss => "止损",
                    PositionAction::TakeProfit => "止盈",
                    PositionAction::Reduce => "减仓",
                    _ => "评估",
                }
            ),
            dismissed_action: Some(previous),
            ..position.clone()
        };
        self.repo.upsert_position(&updated).await?;
        Ok(Some(updated))
    }

    // ==================== 盘中轮询 ====================

    /// pollIntradayOnce：告警判定 + 自动平仓 + 状态更新。
    pub async fn poll_intraday_once(&self) -> anyhow::Result<Vec<IntradayAlert>> {
        let positions = self.repo.all_positions().await?;
        if positions.is_empty() {
            return Ok(vec![]);
        }
        let config: StrategyConfig = self
            .repo
            .get_doc(DocKind::StrategyConfig, SINGLETON)
            .await?
            .ok_or_else(|| anyhow::anyhow!("无策略配置"))?;
        let codes: Vec<String> = positions.iter().map(|p| p.code.clone()).collect();
        let quotes: HashMap<String, SpotQuote> = self
            .source
            .fetch_spot_quotes(&codes)
            .await?
            .into_iter()
            .map(|q| (q.code.clone(), q))
            .collect();

        let mut status: IntradayMonitorStatus = self
            .repo
            .get_doc(DocKind::IntradayMonitorStatus, SINGLETON)
            .await?
            .unwrap_or(IntradayMonitorStatus {
                state: IntradayMonitorState::Running,
                last_poll_at: None,
                poll_count: 0,
                alerts: vec![],
                started_at: None,
            });

        // 未确认告警去重集合
        let existing: Vec<(String, IntradayAlert)> =
            self.repo.list_docs(DocKind::IntradayAlert).await?;
        let mut unacked: std::collections::HashSet<String> = existing
            .iter()
            .filter(|(_, a)| !a.acknowledged)
            .map(|(_, a)| format!("{}-{:?}", a.position_id, a.alert_type))
            .collect();

        let now = self.now_iso();
        let (can_trade, _) = {
            let (date, time) = self.beijing_now();
            let calendar = self.calendar.read().unwrap();
            check_trading_availability(&calendar, date, time)
        };

        let mut new_alerts = vec![];
        for position in &positions {
            let Some(quote) = quotes.get(&position.code) else { continue };

            // 告警意图
            let hold_days = chrono::DateTime::parse_from_rfc3339(&position.opened_at)
                .map(|t| {
                    let days = chrono::Utc::now().signed_duration_since(t).num_hours() as f64 / 24.0;
                    days.ceil().max(0.0) as u32
                })
                .unwrap_or(1);
            let intents: Vec<AlertIntent> =
                trading::evaluate_intraday_alerts(position, quote, &config, hold_days);
            for intent in intents {
                let key = format!("{}-{:?}", position.id, intent.alert_type);
                if unacked.contains(&key) {
                    continue;
                }
                unacked.insert(key);
                let alert = IntradayAlert {
                    id: format!("alert-{:?}-{}-{now}", intent.alert_type, position.code),
                    timestamp: now.clone(),
                    position_id: position.id.clone(),
                    code: position.code.clone(),
                    name: position.name.clone(),
                    alert_type: intent.alert_type,
                    current_price: quote.latest_price,
                    trigger_price: intent.trigger_price,
                    message: intent.message,
                    acknowledged: false,
                };
                self.repo.put_doc(DocKind::IntradayAlert, &alert.id, &now, &alert).await?;
                new_alerts.push(alert);
            }

            // 盘中自动平仓（仅交易时段）
            if can_trade {
                match trading::evaluate_auto_close(position, quote, &config) {
                    AutoCloseAction::StopLoss(pnl) => {
                        let request = TradeRequest {
                            quantity: None,
                            weight_delta: None,
                            close_all: Some(true),
                            weight: None,
                            price: Some(quote.latest_price),
                            note: Some(format!(
                                "系统盘中自动止损平仓：{}({}) 亏损 {pnl:.2}% 超过阈值",
                                position.name, position.code
                            )),
                            client_nonce: Some(format!(
                                "intraday-auto-close-{}-{}",
                                position.id,
                                status.poll_count + 1
                            )),
                        };
                        if let Err(e) = self.close_position(&position.id, &request).await {
                            tracing::error!("[盘中] 自动平仓失败 {}: {e}", position.code);
                        }
                    }
                    AutoCloseAction::TakeProfit(pnl) => {
                        let request = TradeRequest {
                            quantity: None,
                            weight_delta: None,
                            close_all: Some(true),
                            weight: None,
                            price: Some(quote.latest_price),
                            note: Some(format!(
                                "系统盘中自动止盈平仓：{}({}) 盈利 {pnl:.2}% 超过阈值",
                                position.name, position.code
                            )),
                            client_nonce: Some(format!(
                                "intraday-auto-take-profit-{}-{}",
                                position.id,
                                status.poll_count + 1
                            )),
                        };
                        if let Err(e) = self.close_position(&position.id, &request).await {
                            tracing::error!("[盘中] 自动止盈失败 {}: {e}", position.code);
                        }
                    }
                    AutoCloseAction::None => {}
                }
            }
        }

        status.last_poll_at = Some(now.clone());
        status.poll_count += 1;
        status.alerts = new_alerts
            .iter()
            .cloned()
            .chain(status.alerts.into_iter())
            .take(100)
            .collect();
        self.repo.put_doc(DocKind::IntradayMonitorStatus, SINGLETON, &now, &status).await?;

        if !new_alerts.is_empty() {
            tracing::warn!("[盘中] 新增 {} 条告警", new_alerts.len());
        }
        Ok(new_alerts)
    }

    /// 用实时行情刷新全部持仓运行时状态（现价/收益/动作评估）。
    pub async fn refresh_positions_runtime(&self) -> anyhow::Result<usize> {
        let positions = self.repo.all_positions().await?;
        if positions.is_empty() {
            return Ok(0);
        }
        let config: StrategyConfig = self
            .repo
            .get_doc(DocKind::StrategyConfig, SINGLETON)
            .await?
            .ok_or_else(|| anyhow::anyhow!("无策略配置"))?;
        let codes: Vec<String> = positions.iter().map(|p| p.code.clone()).collect();
        let quotes: HashMap<String, SpotQuote> = self
            .source
            .fetch_spot_quotes(&codes)
            .await?
            .into_iter()
            .map(|q| (q.code.clone(), q))
            .collect();
        let trade_days = self.recent_trade_days(60).await;
        let mut updated_count = 0;
        for position in &positions {
            let Some(quote) = quotes.get(&position.code) else { continue };
            let open_date = &position.opened_at[..10.min(position.opened_at.len())];
            let holding_days =
                trade_days.iter().filter(|d| d.as_str() >= open_date).count().max(1) as u32;
            let updated = trading::update_position_runtime(position, quote, &config, holding_days);
            self.repo.upsert_position(&updated).await?;
            updated_count += 1;
        }
        Ok(updated_count)
    }
}

fn event_type_tag(t: RiskEventType) -> &'static str {
    match t {
        RiskEventType::VetoMaxPositions => "veto_max_positions",
        RiskEventType::VetoBlacklist => "veto_blacklist",
        RiskEventType::VetoPaused => "veto_paused",
        _ => "other",
    }
}

fn event_type_from_tag(tag: &str) -> RiskEventType {
    match tag {
        "veto_max_positions" => RiskEventType::VetoMaxPositions,
        "veto_blacklist" => RiskEventType::VetoBlacklist,
        _ => RiskEventType::VetoPaused,
    }
}
