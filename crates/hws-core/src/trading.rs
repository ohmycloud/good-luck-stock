//! 持仓运行时、风控状态机与交易构建（移植自 service.ts 2452-2495、2612-2760、
//! 5292-5303、5545-6260 的纯逻辑部分）。
//!
//! IO（读写库、拉行情）在 hws-engine::trading；本模块只做计算与校验，
//! 所有「当前时间」显式传参。

use crate::indicators::{round_to, round2, safe_divide};
use crate::types::*;

// ==================== 持仓运行时 ====================

/// updatePositionRuntime：按实时行情更新持仓并评估动作。
/// `holding_days` 为交易日口径（调用方用 calendar.recent_trade_dates 算好传入）。
pub fn update_position_runtime(
    position: &Position,
    quote: &SpotQuote,
    config: &StrategyConfig,
    holding_days: u32,
) -> Position {
    let return_percent = safe_divide(quote.latest_price - position.cost_price, position.cost_price) * 100.0;
    let highest = position.highest_price_since_open.max(quote.high);

    let mut action = PositionAction::Hold;
    let mut action_reason = "仓位运行正常".to_string();

    if quote.latest_price <= position.stop_loss_price {
        action = PositionAction::StopLoss;
        action_reason = "已触发硬止损".into();
    } else if position.trailing_stop_enabled && return_percent >= config.trailing_stop.activation_percent {
        let pullback = safe_divide(highest - quote.latest_price, highest) * 100.0;
        if pullback >= config.trailing_stop.pullback_percent {
            action = PositionAction::StopLoss;
            action_reason = format!(
                "已触发移动止损（从最高价 {} 回撤 {}%）",
                round2(highest),
                round2(pullback)
            );
        }
    }
    if action == PositionAction::Hold {
        if quote.latest_price >= position.take_profit_price2 {
            action = PositionAction::TakeProfit;
            action_reason = "已触发第二止盈".into();
        } else if quote.latest_price >= position.take_profit_price1 {
            action = PositionAction::Reduce;
            action_reason = "已触发第一止盈，建议减半仓".into();
        } else if holding_days >= config.max_hold_days {
            action = PositionAction::Review;
            action_reason = "持仓天数达到上限，需强制评估".into();
        }
    }

    // dismiss 保护：同级别提醒已被忽略 → 保持 hold；动作变化 → 清除 dismiss
    let mut dismissed = position.dismissed_action;
    if let Some(d) = dismissed {
        if action == d {
            action = PositionAction::Hold;
            action_reason = format!(
                "用户已忽略{}提醒",
                match d {
                    PositionAction::StopLoss => "止损",
                    PositionAction::TakeProfit => "止盈",
                    PositionAction::Reduce => "减仓",
                    _ => "评估",
                }
            );
        } else if action != PositionAction::Hold {
            dismissed = None;
        }
    }

    Position {
        current_price: quote.latest_price,
        highest_price_since_open: highest,
        return_percent: round2(return_percent),
        holding_days: holding_days.max(1) as f64,
        action,
        action_reason,
        dismissed_action: dismissed,
        ..position.clone()
    }
}

/// A股 T+1：开仓当天不可卖出。`today` 为北京日期 YYYY-MM-DD。
pub fn assert_can_sell_today(position: &Position, today: &str) -> Result<(), String> {
    // 优先 open_date（写入时的北京日期快照），否则取 opened_at 前 10 位
    let opened = if position.open_date.len() == 10 {
        position.open_date.as_str()
    } else {
        &position.opened_at[..10.min(position.opened_at.len())]
    };
    if opened == today {
        return Err(format!(
            "A股 T+1 限制：{}({}) 于 {} 买入，当天不可卖出",
            position.name, position.code, opened
        ));
    }
    Ok(())
}

// ==================== 风控状态机 ====================

pub struct RiskAssessment {
    pub state: RiskControlState,
    pub new_events: Vec<RiskEvent>,
}

/// 累计收益峰值回撤（calculateMaxDrawdownFromTrades，简单求和口径）。
pub fn max_drawdown_from_trades(trades: &[TradeRecord]) -> f64 {
    let mut sells: Vec<&TradeRecord> = trades
        .iter()
        .filter(|t| t.action == TradeAction::Sell && t.pnl_percent.is_some())
        .collect();
    sells.sort_by(|a, b| a.trade_date.cmp(&b.trade_date));
    let mut cumulative = 0.0;
    let mut peak = 0.0f64;
    let mut max_drawdown = 0.0f64;
    for t in sells {
        cumulative += t.pnl_percent.unwrap_or(0.0);
        peak = peak.max(cumulative);
        max_drawdown = max_drawdown.min(cumulative - peak);
    }
    round2(max_drawdown)
}

/// assessPortfolioRisk：日/周/月亏损 + 回撤熔断，含自动恢复。
/// `recent_trade_days` 为按日期降序的最近交易日（[0]=今天），
/// `now_iso` 为当前时间戳（事件与状态标记用）。
pub fn assess_portfolio_risk(
    trades: &[TradeRecord],
    limits: &PortfolioRiskLimits,
    existing: &RiskControlState,
    recent_trade_days: &[String],
    now_iso: &str,
) -> RiskAssessment {
    let today = recent_trade_days.first().cloned().unwrap_or_default();
    let last = recent_trade_days.last().cloned().unwrap_or_else(|| today.clone());
    let one_day_ago = recent_trade_days.get(1).cloned().unwrap_or_else(|| today.clone());
    let one_week_ago = recent_trade_days.get(5).cloned().unwrap_or(last.clone());
    let one_month_ago = recent_trade_days.get(22).cloned().unwrap_or(last);

    let sells: Vec<&TradeRecord> = trades
        .iter()
        .filter(|t| t.action == TradeAction::Sell && t.pnl_percent.is_some())
        .collect();
    let loss_since = |cutoff: &str| -> f64 {
        sells
            .iter()
            .filter(|t| &t.trade_date[..10.min(t.trade_date.len())] >= cutoff)
            .map(|t| t.pnl_percent.unwrap_or(0.0).min(0.0))
            .sum()
    };
    let daily_loss = loss_since(&one_day_ago);
    let weekly_loss = loss_since(&one_week_ago);
    let monthly_loss = loss_since(&one_month_ago);
    let max_drawdown = max_drawdown_from_trades(trades).abs();

    let daily_breached = daily_loss.abs() >= limits.max_daily_loss_percent;
    let weekly_breached = weekly_loss.abs() >= limits.max_weekly_loss_percent;
    let monthly_breached = monthly_loss.abs() >= limits.max_monthly_loss_percent;
    let drawdown_breached = max_drawdown >= limits.max_drawdown_percent;

    let metrics = RiskEventMetrics {
        daily_loss_percent: Some(round2(daily_loss)),
        weekly_loss_percent: Some(round2(weekly_loss)),
        monthly_loss_percent: Some(round2(monthly_loss)),
        max_drawdown_percent: Some(round2(max_drawdown)),
    };

    let mut new_events = vec![];
    let mut seq = 0u32;
    let mut emit = |event_type: RiskEventType, reason: String, seq: &mut u32| {
        *seq += 1;
        new_events.push(RiskEvent {
            id: format!("risk-{}-{}-{}", event_type_str(event_type), now_iso, seq),
            timestamp: now_iso.to_string(),
            event_type,
            reason,
            metrics: metrics.clone(),
            related_code: None,
            related_position_id: None,
        });
    };

    // 状态变迁才发事件（false → true）
    if daily_breached && !existing.daily_loss_breached {
        emit(
            RiskEventType::DailyLossBreached,
            format!("日内亏损 {}% 超过阈值 {}%", round2(daily_loss.abs()), limits.max_daily_loss_percent),
            &mut seq,
        );
    }
    if weekly_breached && !existing.weekly_loss_breached {
        emit(
            RiskEventType::WeeklyLossBreached,
            format!("周度亏损 {}% 超过阈值 {}%", round2(weekly_loss.abs()), limits.max_weekly_loss_percent),
            &mut seq,
        );
    }
    if monthly_breached && !existing.monthly_loss_breached {
        emit(
            RiskEventType::MonthlyLossBreached,
            format!("月度亏损 {}% 超过阈值 {}%", round2(monthly_loss.abs()), limits.max_monthly_loss_percent),
            &mut seq,
        );
    }
    if drawdown_breached && !existing.max_drawdown_breached {
        emit(
            RiskEventType::MaxDrawdownBreached,
            format!("最大回撤 {}% 超过阈值 {}%", round2(max_drawdown), limits.max_drawdown_percent),
            &mut seq,
        );
    }

    let should_pause = drawdown_breached || monthly_breached;
    let mut paused = existing.paused;
    let mut pause_reason = existing.pause_reason.clone();
    let mut paused_at = existing.paused_at.clone();

    if should_pause && !existing.paused {
        paused = true;
        paused_at = Some(now_iso.to_string());
        pause_reason = Some(if drawdown_breached {
            format!("最大回撤 {}% 已超过阈值 {}%", round2(max_drawdown), limits.max_drawdown_percent)
        } else {
            format!("月度亏损 {}% 已超过阈值 {}%", round2(monthly_loss.abs()), limits.max_monthly_loss_percent)
        });
        emit(RiskEventType::PauseTriggered, pause_reason.clone().unwrap(), &mut seq);
    }
    // P1-7: 自动恢复
    if existing.paused && !should_pause {
        paused = false;
        pause_reason = None;
        paused_at = None;
        emit(RiskEventType::PauseLifted, "风控条件已恢复正常，自动解除暂停".into(), &mut seq);
    }

    RiskAssessment {
        state: RiskControlState {
            paused,
            pause_reason,
            paused_at,
            daily_loss_percent: round2(daily_loss),
            weekly_loss_percent: round2(weekly_loss),
            monthly_loss_percent: round2(monthly_loss),
            max_drawdown_percent: round2(max_drawdown),
            daily_loss_breached: daily_breached,
            weekly_loss_breached: weekly_breached,
            monthly_loss_breached: monthly_breached,
            max_drawdown_breached: drawdown_breached,
            last_checked_at: Some(now_iso.to_string()),
        },
        new_events,
    }
}

fn event_type_str(t: RiskEventType) -> &'static str {
    match t {
        RiskEventType::DailyLossBreached => "daily_loss_breached",
        RiskEventType::WeeklyLossBreached => "weekly_loss_breached",
        RiskEventType::MonthlyLossBreached => "monthly_loss_breached",
        RiskEventType::MaxDrawdownBreached => "max_drawdown_breached",
        RiskEventType::PauseTriggered => "pause_triggered",
        RiskEventType::PauseLifted => "pause_lifted",
        RiskEventType::TrailingStopTriggered => "trailing_stop_triggered",
        RiskEventType::VetoMaxPositions => "veto_max_positions",
        RiskEventType::VetoBlacklist => "veto_blacklist",
        RiskEventType::VetoPaused => "veto_paused",
    }
}

// ==================== 开仓校验与构建 ====================

/// 开仓前风控校验的输入。
pub struct OpenGuardInputs<'a> {
    pub signal: &'a Signal,
    pub positions: &'a [Position],
    pub config: &'a StrategyConfig,
    pub blacklist: &'a [String],
    pub risk_control: &'a RiskControlState,
    pub market_state: Option<&'a MarketState>,
    /// 请求仓位（None 时用 signal.suggested_position）
    pub requested_weight: Option<f64>,
}

/// 校验失败的分类（决定是否落 risk_event）。
#[derive(Debug, Clone, PartialEq)]
pub enum OpenVeto {
    /// 普通拒绝（重复持仓/weight 非法等，不发 risk_event）
    Plain(String),
    /// 需落 risk_event 的否决
    WithEvent(RiskEventType, String),
}

/// confirmStockAnalysisSignal 的开仓校验链（纯函数部分）。
/// 通过时返回校验后的 weight。
pub fn validate_open_position(inputs: &OpenGuardInputs<'_>) -> Result<f64, OpenVeto> {
    let signal = inputs.signal;
    if inputs.positions.iter().any(|p| p.code == signal.code) {
        return Err(OpenVeto::Plain("该标的已在持仓中".into()));
    }
    if inputs.positions.len() >= inputs.config.max_positions as usize {
        return Err(OpenVeto::WithEvent(
            RiskEventType::VetoMaxPositions,
            format!(
                "持仓数量已达上限（{}），否决买入 {}({})",
                inputs.config.max_positions, signal.name, signal.code
            ),
        ));
    }
    // P1-5: 市场级风控硬拦截
    if let Some(m) = inputs.market_state {
        let risk = crate::market::evaluate_market_level_risk(m, inputs.config, "");
        if risk.extreme_bear_active {
            return Err(OpenVeto::Plain("市场级风控：极端熊市状态，已限制新开仓".into()));
        }
        if risk.liquidity_crisis_active {
            return Err(OpenVeto::Plain("市场级风控：流动性危机状态，已限制新开仓".into()));
        }
    }
    // v1.35.0 [A3-P0-2] weight 强校验
    let requested = inputs.requested_weight.unwrap_or(signal.suggested_position);
    if !requested.is_finite() {
        return Err(OpenVeto::Plain(format!("weight 非法（NaN/Infinity）：{requested}")));
    }
    if requested <= 0.0 || requested > 1.0 {
        return Err(OpenVeto::Plain(format!("weight 必须在 (0, 1] 区间，收到 {requested}")));
    }
    let target = round_to(requested, 4);
    if target > inputs.config.max_single_position {
        return Err(OpenVeto::Plain(format!(
            "单只股票仓位不能超过 {:.0}%",
            inputs.config.max_single_position * 100.0
        )));
    }
    // P1-6: 总仓位上限
    let total: f64 = inputs.positions.iter().map(|p| p.weight).sum();
    let max_total = inputs.config.max_total_position;
    if total + target > max_total {
        return Err(OpenVeto::Plain(format!(
            "总仓位权重已达上限（当前 {}%，新增 {}%，上限 {}%），请先减仓后再开新仓",
            round2(total * 100.0),
            round2(target * 100.0),
            round2(max_total * 100.0)
        )));
    }
    if inputs.blacklist.contains(&signal.code) {
        return Err(OpenVeto::WithEvent(
            RiskEventType::VetoBlacklist,
            format!("标的 {}（{}）在黑名单中，否决买入", signal.code, signal.name),
        ));
    }
    if inputs.risk_control.paused {
        return Err(OpenVeto::WithEvent(
            RiskEventType::VetoPaused,
            format!(
                "系统风控已限制新开仓，否决买入 {}({})：{}",
                signal.name,
                signal.code,
                inputs.risk_control.pause_reason.as_deref().unwrap_or("未知原因")
            ),
        ));
    }
    Ok(target)
}

/// 开仓产物：持仓 + 买入交易记录（P1-3: 止损止盈按实际成交价重算）。
#[allow(clippy::too_many_arguments)]
pub fn build_open_position(
    signal: &Signal,
    weight: f64,
    price: f64,
    quantity: f64,
    source_decision: DecisionSource,
    note: Option<&str>,
    config: &StrategyConfig,
    now_iso: &str,
) -> (Position, TradeRecord) {
    let is_watch_or_none = matches!(signal.action, SignalAction::Watch | SignalAction::None);
    let auto_buy = source_decision == DecisionSource::SystemAutoBuy;
    let position = Position {
        id: format!("position-{}-{}", signal.code, now_iso),
        code: signal.code.clone(),
        name: signal.name.clone(),
        opened_at: now_iso.to_string(),
        open_date: signal.trade_date.clone(),
        source_signal_id: Some(signal.id.clone()),
        quantity,
        weight,
        cost_price: price,
        current_price: price,
        return_percent: 0.0,
        holding_days: 1.0,
        stop_loss_price: round2(price * (1.0 - config.stop_loss_percent / 100.0)),
        take_profit_price1: round2(price * (1.0 + config.take_profit_percent1 / 100.0)),
        take_profit_price2: round2(price * (1.0 + config.take_profit_percent2 / 100.0)),
        trailing_stop_enabled: true,
        highest_price_since_open: price,
        action: PositionAction::Hold,
        action_reason: if auto_buy {
            "系统自动开仓（强烈买入信号）"
        } else if is_watch_or_none {
            "用户推翻观望，主动开仓"
        } else {
            "新开仓"
        }
        .into(),
        dismissed_action: None,
        last_trade_at: Some(now_iso.to_string()),
    };
    let trade = TradeRecord {
        id: format!("trade-{now_iso}"),
        action: TradeAction::Buy,
        code: signal.code.clone(),
        name: signal.name.clone(),
        trade_date: now_iso.to_string(),
        price,
        quantity,
        weight,
        source_signal_id: Some(signal.id.clone()),
        source_decision,
        note: Some(
            note.map(str::trim)
                .filter(|n| !n.is_empty())
                .map(String::from)
                .unwrap_or_else(|| {
                    if auto_buy {
                        "系统自动买入：根据强烈买入信号自动开仓".into()
                    } else if is_watch_or_none {
                        "用户推翻观望建议，主动买入".into()
                    } else {
                        "用户确认执行 AI 策略".into()
                    }
                }),
        ),
        related_position_id: Some(position.id.clone()),
        pnl_percent: None,
        buy_date: Some(now_iso.to_string()),
        sell_date: None,
    };
    (position, trade)
}

/// 平仓产物：卖出交易记录。
pub fn build_close_trade(
    position: &Position,
    price: f64,
    note: Option<&str>,
    now_iso: &str,
) -> TradeRecord {
    let pnl = round2(safe_divide(price - position.cost_price, position.cost_price) * 100.0);
    TradeRecord {
        id: format!("trade-{now_iso}"),
        action: TradeAction::Sell,
        code: position.code.clone(),
        name: position.name.clone(),
        trade_date: now_iso.to_string(),
        price,
        quantity: position.quantity,
        weight: position.weight,
        source_signal_id: position.source_signal_id.clone(),
        source_decision: DecisionSource::UserConfirmed,
        note: Some(
            note.map(str::trim)
                .filter(|n| !n.is_empty())
                .map(String::from)
                .unwrap_or_else(|| {
                    format!("用户手动平仓 {} {}%", if pnl > 0.0 { "盈利" } else { "亏损" }, pnl)
                }),
        ),
        related_position_id: Some(position.id.clone()),
        pnl_percent: Some(pnl),
        buy_date: Some(position.opened_at.clone()),
        sell_date: Some(now_iso.to_string()),
    }
}

/// 减仓产物：卖出记录 + 更新后的持仓。weight_delta 已由调用方校验。
pub fn build_reduce(
    position: &Position,
    weight_delta: f64,
    price: f64,
    note: Option<&str>,
    now_iso: &str,
) -> Result<(TradeRecord, Position), String> {
    if !weight_delta.is_finite() {
        return Err("减仓失败：weightDelta 非法（NaN/Infinity）".into());
    }
    if weight_delta <= 0.0 {
        return Err(format!("减仓失败：weightDelta 必须为正数（当前={weight_delta}）"));
    }
    if weight_delta >= position.weight {
        return Err(format!(
            "减仓比例 ({:.2}%) 必须小于持仓比例 ({:.2}%)，如需全部卖出请使用平仓",
            weight_delta * 100.0,
            position.weight * 100.0
        ));
    }
    let pnl = round2(safe_divide(price - position.cost_price, position.cost_price) * 100.0);
    let remaining_weight = round_to(position.weight - weight_delta, 4);
    let sell_quantity = ((position.quantity * (weight_delta / position.weight)).round()).max(1.0);
    let remaining_quantity = (position.quantity - sell_quantity).max(1.0);

    let trade = TradeRecord {
        id: format!("trade-{now_iso}"),
        action: TradeAction::Sell,
        code: position.code.clone(),
        name: position.name.clone(),
        trade_date: now_iso.to_string(),
        price,
        quantity: sell_quantity,
        weight: weight_delta,
        source_signal_id: position.source_signal_id.clone(),
        source_decision: DecisionSource::UserConfirmed,
        note: Some(
            note.map(str::trim)
                .filter(|n| !n.is_empty())
                .map(String::from)
                .unwrap_or_else(|| {
                    format!(
                        "用户减仓 {:.2}% 仓位 (剩余{:.2}%) {} {}%",
                        weight_delta * 100.0,
                        remaining_weight * 100.0,
                        if pnl > 0.0 { "盈利" } else { "亏损" },
                        pnl
                    )
                }),
        ),
        related_position_id: Some(position.id.clone()),
        pnl_percent: Some(pnl),
        buy_date: Some(position.opened_at.clone()),
        sell_date: Some(now_iso.to_string()),
    };
    let updated = Position {
        quantity: remaining_quantity,
        weight: remaining_weight,
        current_price: price,
        return_percent: pnl,
        action: PositionAction::Reduce,
        action_reason: format!("减仓 {:.2}% 仓位 @ {price:.2}", weight_delta * 100.0),
        last_trade_at: Some(now_iso.to_string()),
        ..position.clone()
    };
    Ok((trade, updated))
}

// ==================== 盘中告警（纯判定部分） ====================

/// 盘中单持仓检查产出的告警意图（IO 侧据此生成 IntradayAlert 并去重）。
#[derive(Debug, Clone, PartialEq)]
pub struct AlertIntent {
    pub alert_type: IntradayAlertType,
    pub trigger_price: f64,
    pub message: String,
}

/// pollIntradayOnce 的单持仓判定（不含自动平仓与板块异动——那是 IO 编排）。
/// `hold_days_natural` 为自然日口径（与 TS 一致：Math.ceil((now-openedAt)/天)）。
pub fn evaluate_intraday_alerts(
    position: &Position,
    quote: &SpotQuote,
    config: &StrategyConfig,
    hold_days_natural: u32,
) -> Vec<AlertIntent> {
    let mut intents = vec![];
    if quote.latest_price <= 0.0 {
        return intents;
    }
    let current = quote.latest_price;
    let buy = position.cost_price;
    let pnl = if buy > 0.0 { (current - buy) / buy * 100.0 } else { 0.0 };

    if pnl <= -config.stop_loss_percent {
        intents.push(AlertIntent {
            alert_type: IntradayAlertType::StopLoss,
            trigger_price: buy * (1.0 - config.stop_loss_percent / 100.0),
            message: format!(
                "{} 触发止损: 当前价 {current}, 亏损 {:.1}% 超过止损线 {}%",
                position.name, pnl, config.stop_loss_percent
            ),
        });
    }
    if pnl >= config.take_profit_percent1 {
        intents.push(AlertIntent {
            alert_type: IntradayAlertType::TakeProfit1,
            trigger_price: buy * (1.0 + config.take_profit_percent1 / 100.0),
            message: format!(
                "{} 触发止盈1: 当前价 {current}, 盈利 {:.1}% 达到止盈线 {}%",
                position.name, pnl, config.take_profit_percent1
            ),
        });
    }
    if pnl >= config.take_profit_percent2 {
        intents.push(AlertIntent {
            alert_type: IntradayAlertType::TakeProfit2,
            trigger_price: buy * (1.0 + config.take_profit_percent2 / 100.0),
            message: format!(
                "{} 触发止盈2: 当前价 {current}, 盈利 {:.1}% 达到止盈线 {}%",
                position.name, pnl, config.take_profit_percent2
            ),
        });
    }
    if hold_days_natural >= config.max_hold_days {
        intents.push(AlertIntent {
            alert_type: IntradayAlertType::MaxHoldDays,
            trigger_price: 0.0,
            message: format!(
                "{} 持仓已达 {hold_days_natural} 天，超过最大持仓天数 {} 天",
                position.name, config.max_hold_days
            ),
        });
    }
    // [MH2] 波动率飙升：盘中振幅 > 6%
    if quote.previous_close > 0.0 && quote.high > 0.0 && quote.low > 0.0 {
        let amplitude = (quote.high - quote.low) / quote.previous_close * 100.0;
        const VOLATILITY_SPIKE_THRESHOLD: f64 = 6.0;
        if amplitude > VOLATILITY_SPIKE_THRESHOLD {
            intents.push(AlertIntent {
                alert_type: IntradayAlertType::VolatilitySpike,
                trigger_price: 0.0,
                message: format!(
                    "{} 盘中振幅异常: {:.1}% (阈值 {VOLATILITY_SPIKE_THRESHOLD}%)，当前价 {current}",
                    position.name, amplitude
                ),
            });
        }
    }
    intents
}

/// 盘中自动平仓判定（与告警独立；调用方在交易时段内才执行）。
pub enum AutoCloseAction {
    None,
    /// 止损平仓（亏损超过 intraday_auto_close_loss_percent）
    StopLoss(f64),
    /// 止盈平仓（盈利超过 intraday_auto_close_profit_percent）
    TakeProfit(f64),
}

pub fn evaluate_auto_close(position: &Position, quote: &SpotQuote, config: &StrategyConfig) -> AutoCloseAction {
    if quote.latest_price <= 0.0 || position.cost_price <= 0.0 {
        return AutoCloseAction::None;
    }
    let pnl = (quote.latest_price - position.cost_price) / position.cost_price * 100.0;
    if let Some(threshold) = config.intraday_auto_close_loss_percent {
        if pnl <= -threshold {
            return AutoCloseAction::StopLoss(pnl);
        }
    }
    if let Some(threshold) = config.intraday_auto_close_profit_percent {
        if pnl >= threshold {
            return AutoCloseAction::TakeProfit(pnl);
        }
    }
    AutoCloseAction::None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scoring::tests_support::strategy_fixture;

    fn position(cost: f64, stop: f64, tp1: f64, tp2: f64) -> Position {
        Position {
            id: "position-600000-t0".into(),
            code: "600000".into(),
            name: "测试".into(),
            opened_at: "2026-07-10T09:31:00Z".into(),
            open_date: "2026-07-10".into(),
            source_signal_id: None,
            quantity: 100.0,
            weight: 0.2,
            cost_price: cost,
            current_price: cost,
            return_percent: 0.0,
            holding_days: 1.0,
            stop_loss_price: stop,
            take_profit_price1: tp1,
            take_profit_price2: tp2,
            trailing_stop_enabled: true,
            highest_price_since_open: cost,
            action: PositionAction::Hold,
            action_reason: String::new(),
            dismissed_action: None,
            last_trade_at: None,
        }
    }

    fn quote(price: f64, high: f64) -> SpotQuote {
        SpotQuote {
            code: "600000".into(),
            name: "测试".into(),
            industry_name: None,
            latest_price: price,
            change_percent: 0.0,
            turnover_rate: 1.0,
            high,
            low: price * 0.99,
            open: price,
            previous_close: price,
            total_market_cap: 0.0,
            circulating_market_cap: 0.0,
        }
    }

    #[test]
    fn runtime_hard_stop_loss() {
        let config = strategy_fixture();
        let p = position(10.0, 9.5, 10.8, 11.5);
        let updated = update_position_runtime(&p, &quote(9.4, 10.0), &config, 3);
        assert_eq!(updated.action, PositionAction::StopLoss);
        assert_eq!(updated.action_reason, "已触发硬止损");
        assert_eq!(updated.return_percent, -6.0);
    }

    #[test]
    fn runtime_trailing_stop() {
        let config = strategy_fixture(); // activation 6%, pullback 3%
        let mut p = position(10.0, 9.5, 12.0, 13.0);
        p.highest_price_since_open = 11.0; // 曾 +10%
        // 现价 10.65：收益 +6.5%（已激活），从 11.0 回撤 3.18% > 3% → 移动止损
        let updated = update_position_runtime(&p, &quote(10.65, 10.7), &config, 3);
        assert_eq!(updated.action, PositionAction::StopLoss);
        assert!(updated.action_reason.contains("移动止损"));
    }

    #[test]
    fn runtime_take_profits_and_review() {
        let config = strategy_fixture(); // tp1=8% tp2=15% maxHold=10
        let p = position(10.0, 9.5, 10.8, 11.5);
        // 触发 tp2
        let updated = update_position_runtime(&p, &quote(11.6, 11.6), &config, 3);
        assert_eq!(updated.action, PositionAction::TakeProfit);
        // 触发 tp1 → reduce
        let updated = update_position_runtime(&p, &quote(10.9, 10.9), &config, 3);
        assert_eq!(updated.action, PositionAction::Reduce);
        // 超期 → review
        let updated = update_position_runtime(&p, &quote(10.1, 10.2), &config, 10);
        assert_eq!(updated.action, PositionAction::Review);
    }

    #[test]
    fn runtime_dismiss_protection() {
        let config = strategy_fixture();
        let mut p = position(10.0, 9.5, 10.8, 11.5);
        p.dismissed_action = Some(PositionAction::Reduce);
        // 同级别（tp1→reduce）被忽略 → 保持 hold
        let updated = update_position_runtime(&p, &quote(10.9, 10.9), &config, 3);
        assert_eq!(updated.action, PositionAction::Hold);
        assert_eq!(updated.dismissed_action, Some(PositionAction::Reduce));
        // 动作升级（止损）→ 清除 dismiss，正常提醒
        let updated = update_position_runtime(&p, &quote(9.4, 10.0), &config, 3);
        assert_eq!(updated.action, PositionAction::StopLoss);
        assert_eq!(updated.dismissed_action, None);
    }

    #[test]
    fn t_plus_1_guard() {
        let p = position(10.0, 9.5, 10.8, 11.5); // open_date = 2026-07-10
        assert!(assert_can_sell_today(&p, "2026-07-10").is_err());
        assert!(assert_can_sell_today(&p, "2026-07-11").is_ok());
    }

    fn sell(date: &str, pnl: f64) -> TradeRecord {
        TradeRecord {
            id: format!("trade-{date}-{pnl}"),
            action: TradeAction::Sell,
            code: "600000".into(),
            name: "测试".into(),
            trade_date: date.to_string(),
            price: 10.0,
            quantity: 100.0,
            weight: 0.2,
            source_signal_id: None,
            source_decision: DecisionSource::UserConfirmed,
            note: None,
            related_position_id: None,
            pnl_percent: Some(pnl),
            buy_date: None,
            sell_date: None,
        }
    }

    fn default_risk_state() -> RiskControlState {
        RiskControlState {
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
        }
    }

    fn trade_days() -> Vec<String> {
        // [0]=今天，往前 25 个交易日
        (0..25).map(|i| format!("2026-07-{:02}", 14 - i.min(13))).collect()
    }

    #[test]
    fn risk_pause_and_auto_recovery() {
        let limits = PortfolioRiskLimits {
            max_daily_loss_percent: 3.0,
            max_weekly_loss_percent: 6.0,
            max_monthly_loss_percent: 10.0,
            max_drawdown_percent: 15.0,
        };
        // 月内累计亏 12% → 触发 monthly 熔断 + 暂停
        let trades = vec![sell("2026-07-14", -5.0), sell("2026-07-13", -7.0)];
        let result =
            assess_portfolio_risk(&trades, &limits, &default_risk_state(), &trade_days(), "2026-07-14T15:00:00Z");
        assert!(result.state.paused);
        assert!(result.state.monthly_loss_breached);
        assert!(result.state.daily_loss_breached); // -5 也超日限 3
        assert!(result
            .new_events
            .iter()
            .any(|e| e.event_type == RiskEventType::PauseTriggered));

        // 亏损交易滚出窗口后（用盈利交易替代）→ 自动恢复
        let recovered_trades = vec![sell("2026-07-14", 2.0)];
        let result2 = assess_portfolio_risk(
            &recovered_trades,
            &limits,
            &result.state,
            &trade_days(),
            "2026-07-15T09:00:00Z",
        );
        assert!(!result2.state.paused);
        assert!(result2
            .new_events
            .iter()
            .any(|e| e.event_type == RiskEventType::PauseLifted));
    }

    #[test]
    fn risk_events_only_on_transition() {
        let limits = PortfolioRiskLimits {
            max_daily_loss_percent: 3.0,
            max_weekly_loss_percent: 6.0,
            max_monthly_loss_percent: 10.0,
            max_drawdown_percent: 15.0,
        };
        let trades = vec![sell("2026-07-14", -4.0)];
        let first =
            assess_portfolio_risk(&trades, &limits, &default_risk_state(), &trade_days(), "t1");
        assert_eq!(
            first.new_events.iter().filter(|e| e.event_type == RiskEventType::DailyLossBreached).count(),
            1
        );
        // 已 breached 状态下再评估：不重复发事件
        let second = assess_portfolio_risk(&trades, &limits, &first.state, &trade_days(), "t2");
        assert!(second.new_events.is_empty());
    }

    #[test]
    fn open_position_guards() {
        let config = strategy_fixture();
        let signal_json = serde_json::json!({});
        let _ = signal_json;
        // 构造最小信号
        let mut signal = {
            use crate::fusion::{build_signal, SignalInputs};
            use crate::scoring::tests_support::{market_fixture, snapshot_fixture};
            let s = snapshot_fixture();
            let m = market_fixture(MarketTrend::RangeBound);
            build_signal(SignalInputs {
                snapshot: &s,
                market_state: &m,
                config: &config,
                expert: None,
                learned_weights: None,
                history: None,
                event_veto: None,
                trades: None,
                trade_date: "2026-07-14",
                created_at: "2026-07-14T08:05:00Z",
            })
        };
        signal.suggested_position = 0.2;

        let base = OpenGuardInputs {
            signal: &signal,
            positions: &[],
            config: &config,
            blacklist: &[],
            risk_control: &default_risk_state(),
            market_state: None,
            requested_weight: None,
        };
        assert_eq!(validate_open_position(&base).unwrap(), 0.2);

        // 重复持仓
        let dup = position(10.0, 9.5, 10.8, 11.5);
        let mut dup2 = dup.clone();
        dup2.code = signal.code.clone();
        let inputs = OpenGuardInputs { positions: std::slice::from_ref(&dup2), ..base_clone(&base) };
        assert!(matches!(validate_open_position(&inputs), Err(OpenVeto::Plain(_))));

        // 黑名单 → 带事件否决
        let blacklist = vec![signal.code.clone()];
        let inputs = OpenGuardInputs { blacklist: &blacklist, ..base_clone(&base) };
        assert!(matches!(
            validate_open_position(&inputs),
            Err(OpenVeto::WithEvent(RiskEventType::VetoBlacklist, _))
        ));

        // 风控暂停 → 带事件否决
        let paused = RiskControlState { paused: true, ..default_risk_state() };
        let inputs = OpenGuardInputs { risk_control: &paused, ..base_clone(&base) };
        assert!(matches!(
            validate_open_position(&inputs),
            Err(OpenVeto::WithEvent(RiskEventType::VetoPaused, _))
        ));

        // weight 越界
        let inputs = OpenGuardInputs { requested_weight: Some(1.5), ..base_clone(&base) };
        assert!(validate_open_position(&inputs).is_err());
        let inputs = OpenGuardInputs { requested_weight: Some(f64::NAN), ..base_clone(&base) };
        assert!(validate_open_position(&inputs).is_err());
    }

    fn base_clone<'a>(b: &OpenGuardInputs<'a>) -> OpenGuardInputs<'a> {
        OpenGuardInputs {
            signal: b.signal,
            positions: b.positions,
            config: b.config,
            blacklist: b.blacklist,
            risk_control: b.risk_control,
            market_state: b.market_state,
            requested_weight: b.requested_weight,
        }
    }

    #[test]
    fn reduce_validation_and_math() {
        let p = position(10.0, 9.5, 10.8, 11.5); // weight 0.2, qty 100
        // 非法 delta
        assert!(build_reduce(&p, 0.0, 11.0, None, "t").is_err());
        assert!(build_reduce(&p, 0.25, 11.0, None, "t").is_err()); // >= weight
        // 合法：卖 0.05 → 剩 0.15；qty 卖 25 剩 75
        let (trade, updated) = build_reduce(&p, 0.05, 11.0, None, "t").unwrap();
        assert_eq!(trade.weight, 0.05);
        assert_eq!(trade.pnl_percent, Some(10.0));
        assert_eq!(updated.weight, 0.15);
        assert_eq!(updated.quantity, 75.0);
        assert_eq!(updated.action, PositionAction::Reduce);
    }

    #[test]
    fn intraday_alert_intents() {
        let config = strategy_fixture(); // stop 5%, tp1 8%, tp2 15%, maxHold 10
        let p = position(10.0, 9.5, 10.8, 11.5);
        // 亏 6% → 止损告警
        let intents = evaluate_intraday_alerts(&p, &quote(9.4, 9.5), &config, 3);
        assert!(intents.iter().any(|i| i.alert_type == IntradayAlertType::StopLoss));
        // 盈 16% → tp1 + tp2 两条
        let intents = evaluate_intraday_alerts(&p, &quote(11.6, 11.6), &config, 3);
        assert!(intents.iter().any(|i| i.alert_type == IntradayAlertType::TakeProfit1));
        assert!(intents.iter().any(|i| i.alert_type == IntradayAlertType::TakeProfit2));
        // 振幅 > 6% → volatility_spike
        let mut q = quote(10.0, 10.8);
        q.low = 10.0;
        q.previous_close = 10.0;
        let intents = evaluate_intraday_alerts(&p, &q, &config, 3);
        assert!(intents.iter().any(|i| i.alert_type == IntradayAlertType::VolatilitySpike));
        // 超期 → max_hold_days
        let intents = evaluate_intraday_alerts(&p, &quote(10.0, 10.1), &config, 11);
        assert!(intents.iter().any(|i| i.alert_type == IntradayAlertType::MaxHoldDays));
    }

    #[test]
    fn auto_close_thresholds() {
        let config = strategy_fixture(); // auto close loss 3%, profit 5%
        let p = position(10.0, 9.5, 10.8, 11.5);
        assert!(matches!(
            evaluate_auto_close(&p, &quote(9.6, 9.7), &config),
            AutoCloseAction::StopLoss(_)
        ));
        assert!(matches!(
            evaluate_auto_close(&p, &quote(10.6, 10.7), &config),
            AutoCloseAction::TakeProfit(_)
        ));
        assert!(matches!(
            evaluate_auto_close(&p, &quote(10.1, 10.2), &config),
            AutoCloseAction::None
        ));
    }
}
