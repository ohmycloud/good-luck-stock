//! Prompt 组装（llm-inference.ts 99-526 + memory.ts 49-429 的格式化部分）。
//!
//! 全部纯字符串处理，零 LLM 成本。数字格式化逐处对照 TS 的 toFixed 行为。

use hws_core::types::*;

/// 输入 prompt 总字符数上限（约 75-100K token）。
pub const MAX_PROMPT_CHARS: usize = 50_000;

fn fmt_opt(v: Option<f64>, digits: usize) -> String {
    match v {
        Some(x) if x.is_finite() => format!("{x:.digits$}"),
        _ => "N/A".into(),
    }
}

// ==================== FactPool 摘要（memory.ts） ====================

/// buildFactPoolSummary：全局视角。
pub fn build_fact_pool_summary(fp: &FactPool) -> FactPoolSummary {
    FactPoolSummary {
        macro_summary: build_macro_summary(fp),
        policy_summary: build_policy_summary(fp),
        announcement_highlights: build_announcement_highlights(fp),
        industry_highlights: build_industry_highlights(fp),
        sentiment_summary: build_sentiment_summary(fp),
        global_market_summary: build_global_market_summary(fp),
        money_flow_summary: build_money_flow_summary(fp),
    }
}

/// buildFactPoolSummaryForStock：个股视角（公告/行业新闻个股优先）。
pub fn build_fact_pool_summary_for_stock(
    fp: &FactPool,
    stock_code: &str,
    sector: Option<&str>,
) -> FactPoolSummary {
    FactPoolSummary {
        macro_summary: build_macro_summary(fp),
        policy_summary: build_policy_summary(fp),
        announcement_highlights: build_announcement_highlights_for_stock(fp, stock_code),
        industry_highlights: build_industry_highlights_for_stock(fp, sector),
        sentiment_summary: build_sentiment_summary(fp),
        global_market_summary: build_global_market_summary(fp),
        money_flow_summary: build_money_flow_summary(fp),
    }
}

fn build_macro_summary(fp: &FactPool) -> Option<String> {
    let m = fp.macro_data.as_ref()?;
    let mut parts = vec![];
    if let Some(v) = m.gdp_growth {
        parts.push(format!("GDP增速{v}%"));
    }
    if let Some(v) = m.cpi {
        parts.push(format!("CPI同比{v}%"));
    }
    if let Some(v) = m.pmi {
        parts.push(format!("PMI {v}"));
    }
    if let Some(v) = m.interest_rate {
        parts.push(format!("LPR {v}%"));
    }
    if let Some(v) = m.exchange_rate_usd_cny {
        parts.push(format!("美元/人民币 {v:.2}"));
    }
    if let Some(v) = m.treasury_yield_10y {
        parts.push(format!("10Y国债 {v:.2}%"));
    }
    (!parts.is_empty()).then(|| parts.join("，"))
}

fn build_policy_summary(fp: &FactPool) -> Option<String> {
    if fp.policy_events.is_empty() {
        return None;
    }
    Some(
        fp.policy_events
            .iter()
            .take(3)
            .map(|e| e.title.clone())
            .collect::<Vec<_>>()
            .join("；"),
    )
}

fn build_announcement_highlights(fp: &FactPool) -> Vec<String> {
    let items = &fp.company_announcements;
    if items.is_empty() {
        return vec![];
    }
    let major: Vec<&CompanyAnnouncement> = items
        .iter()
        .filter(|a| a.importance == AnnouncementImportance::Major)
        .collect();
    let selected: Vec<&CompanyAnnouncement> =
        if major.is_empty() { items.iter().collect() } else { major };
    selected.iter().take(5).map(|a| format!("{}: {}", a.name, a.title)).collect()
}

fn normalize_code(code: &str) -> String {
    let lower = code.to_lowercase();
    lower
        .strip_prefix("sh")
        .or_else(|| lower.strip_prefix("sz"))
        .or_else(|| lower.strip_prefix("bj"))
        .unwrap_or(&lower)
        .trim()
        .to_string()
}

fn build_announcement_highlights_for_stock(fp: &FactPool, stock_code: &str) -> Vec<String> {
    let items = &fp.company_announcements;
    if items.is_empty() {
        return vec![];
    }
    let target = normalize_code(stock_code);
    let mut own = vec![];
    let mut others_major = vec![];
    for a in items {
        let line = format!("{}: {}", a.name, a.title);
        if normalize_code(&a.code) == target {
            own.push(format!("【本股】{line}"));
        } else if a.importance == AnnouncementImportance::Major {
            others_major.push(format!("【其他】{line}"));
        }
    }
    let mut combined = own;
    for entry in others_major {
        if combined.len() >= 5 {
            break;
        }
        combined.push(entry);
    }
    combined
}

fn build_industry_highlights(fp: &FactPool) -> Vec<String> {
    fp.industry_news.iter().take(5).map(|n| n.title.clone()).collect()
}

fn build_industry_highlights_for_stock(fp: &FactPool, sector: Option<&str>) -> Vec<String> {
    let items = &fp.industry_news;
    if items.is_empty() {
        return vec![];
    }
    let sector_key = sector.unwrap_or("").trim();
    if sector_key.is_empty() {
        return build_industry_highlights(fp);
    }
    let mut own = vec![];
    let mut others = vec![];
    for n in items {
        let matched = n
            .sectors
            .iter()
            .any(|s| s.contains(sector_key) || sector_key.contains(s.as_str()));
        if matched {
            own.push(format!("【本行业】{}", n.title));
        } else {
            others.push(format!("【其他行业】{}", n.title));
        }
    }
    let mut combined = own;
    for entry in others {
        if combined.len() >= 5 {
            break;
        }
        combined.push(entry);
    }
    combined
}

fn build_sentiment_summary(fp: &FactPool) -> Option<String> {
    let primary: Vec<&SocialSentimentSnapshot> = fp
        .social_sentiment
        .iter()
        .filter(|s| s.source_kind == SentimentSourceKind::PrimarySentiment)
        .collect();
    let snapshots: Vec<&SocialSentimentSnapshot> =
        if primary.is_empty() { fp.social_sentiment.iter().collect() } else { primary };
    if snapshots.is_empty() {
        return None;
    }

    let total_bull: f64 = snapshots.iter().map(|s| s.overall_bull_bear_ratio.bull).sum();
    let total_bear: f64 = snapshots.iter().map(|s| s.overall_bull_bear_ratio.bear).sum();
    let avg_bull = total_bull / snapshots.len() as f64;
    let avg_bear = total_bear / snapshots.len() as f64;
    let ratio = if avg_bear > 0.0 { format!("{:.1}", avg_bull / avg_bear) } else { "∞".into() };

    let mut topics = vec![];
    'outer: for s in &snapshots {
        for topic in s.hot_topics.iter().take(3) {
            if !topics.contains(topic) {
                topics.push(topic.clone());
            }
            if topics.len() >= 5 {
                break 'outer;
            }
        }
    }

    let sentiment = if avg_bull > avg_bear {
        "偏乐观"
    } else if avg_bull < avg_bear {
        "偏悲观"
    } else {
        "中性"
    };
    let topic_str =
        if topics.is_empty() { String::new() } else { format!("，热门话题: {}", topics.join("、")) };
    Some(format!("市场情绪{sentiment}，牛熊比 {ratio}:1{topic_str}"))
}

fn format_change(pct: f64) -> String {
    format!("{}{:.2}%", if pct >= 0.0 { "+" } else { "" }, pct)
}

fn build_global_market_summary(fp: &FactPool) -> Option<String> {
    let g = fp.global_markets.as_ref()?;
    let mut parts = vec![];
    if let Some(v) = g.sp500_change {
        parts.push(format!("标普500 {}", format_change(v)));
    }
    if let Some(v) = g.nasdaq_change {
        parts.push(format!("纳指 {}", format_change(v)));
    }
    if let Some(v) = g.hsi_change {
        parts.push(format!("恒指 {}", format_change(v)));
    }
    if let Some(v) = g.a50_futures_change {
        parts.push(format!("A50期货 {}", format_change(v)));
    }
    if let Some(v) = g.crude_oil_change {
        parts.push(format!("原油 {}", format_change(v)));
    }
    if let Some(v) = g.gold_change {
        parts.push(format!("黄金 {}", format_change(v)));
    }
    (!parts.is_empty()).then(|| parts.join("，"))
}

fn build_money_flow_summary(fp: &FactPool) -> Option<String> {
    let extras = fp.price_volume_extras.as_ref()?;
    let mut parts = vec![];
    if !extras.money_flow.is_empty() {
        let top3 = extras
            .money_flow
            .iter()
            .take(3)
            .map(|m| {
                format!(
                    "{}({}{:.0}万)",
                    m.name,
                    if m.main_net_inflow > 0.0 { "+" } else { "" },
                    m.main_net_inflow
                )
            })
            .collect::<Vec<_>>()
            .join("、");
        parts.push(format!("主力净流入: {top3}"));
    }
    if !extras.sector_flow.is_empty() {
        let top3 = extras
            .sector_flow
            .iter()
            .take(3)
            .map(|s| {
                format!(
                    "{}({}{:.0}万)",
                    s.sector_name,
                    if s.net_inflow > 0.0 { "+" } else { "" },
                    s.net_inflow
                )
            })
            .collect::<Vec<_>>()
            .join("、");
        parts.push(format!("板块资金: {top3}"));
    }
    if let Some(dt) = &extras.dragon_tiger {
        parts.push(format!("龙虎榜 {} 只上榜", dt.stock_count));
    }
    if let Some(bt) = &extras.block_trade {
        parts.push(format!("大宗交易 {} 笔", bt.trade_count));
    }
    (!parts.is_empty()).then(|| parts.join("；"))
}

/// formatFactPoolSummaryForPrompt。
pub fn format_fact_pool_summary(summary: &FactPoolSummary) -> String {
    let mut lines = vec![];
    if let Some(s) = &summary.macro_summary {
        lines.push(format!("- 宏观: {s}"));
    }
    if let Some(s) = &summary.policy_summary {
        lines.push(format!("- 政策: {s}"));
    }
    if !summary.announcement_highlights.is_empty() {
        lines.push(format!("- 公告: {}", summary.announcement_highlights.join("；")));
    }
    if !summary.industry_highlights.is_empty() {
        lines.push(format!("- 行业: {}", summary.industry_highlights.join("；")));
    }
    if let Some(s) = &summary.sentiment_summary {
        lines.push(format!("- 舆情: {s}"));
    }
    if let Some(s) = &summary.global_market_summary {
        lines.push(format!("- 全球: {s}"));
    }
    if let Some(s) = &summary.money_flow_summary {
        lines.push(format!("- 资金: {s}"));
    }
    lines.join("\n")
}

// ==================== 专家画像与记忆（memory.ts） ====================

/// formatExpertProfileForPrompt。
pub fn format_expert_profile(profile: &ExpertProfile) -> String {
    let mut lines = vec![
        "## 你的历史表现".to_string(),
        format!(
            "- 预测次数: {}，胜率: {:.1}%，校准度: {:.2}",
            profile.prediction_count,
            profile.win_rate * 100.0,
            profile.calibration
        ),
    ];
    if let Some(best) = &profile.best_market_regime {
        lines.push(format!("- 擅长: {best}"));
    }
    if let Some(worst) = &profile.worst_market_regime {
        lines.push(format!("- 不足: {worst}"));
    }
    lines.push(format!("- 近期: {}", profile.recent_streak));
    lines.join("\n")
}

/// buildMemoryContext：短/中/长期记忆 → prompt 文本。
pub fn build_memory_context(memory: Option<&ExpertMemory>) -> String {
    let Some(memory) = memory else { return String::new() };
    let mut sections = vec![];

    if !memory.short_term.entries.is_empty() {
        let entries = &memory.short_term.entries;
        let mut lines = vec![format!("## 你的近期预测回顾（最近{}日）", entries.len())];
        for e in entries {
            let verdict_text = match e.verdict {
                Verdict::Bullish => "看多",
                Verdict::Bearish => "看空",
                Verdict::Neutral => "中性",
            };
            let result_text = match (e.actual_return_next_day, e.was_correct) {
                (Some(ret), Some(correct)) => format!(
                    "实际{}{:.2}% {}",
                    if ret >= 0.0 { "+" } else { "" },
                    ret,
                    if correct { "✓" } else { "✗" }
                ),
                _ => "待验证".into(),
            };
            lines.push(format!(
                "- {} [{}]: {}(信心{}) → {}",
                e.trade_date, e.code, verdict_text, e.confidence, result_text
            ));
        }
        sections.push(lines.join("\n"));
    }

    if let Some(mid) = &memory.mid_term {
        let dominant = match mid.dominant_verdict {
            Verdict::Bullish => "看多",
            Verdict::Bearish => "看空",
            Verdict::Neutral => "中性",
        };
        let mut lines = vec![
            format!("## 中期总结（{} ~ {}）", mid.period.from, mid.period.to),
            format!(
                "胜率 {:.1}%，平均信心 {:.0}，倾向{}。",
                mid.win_rate * 100.0,
                mid.avg_confidence,
                dominant
            ),
        ];
        if !mid.key_patterns.is_empty() {
            lines.push(format!("关键规律: {}", mid.key_patterns.join("；")));
        }
        if !mid.summary.is_empty() {
            lines.push(mid.summary.clone());
        }
        sections.push(lines.join("\n"));
    }

    if let Some(lt) = &memory.long_term {
        let mut lines = vec![];
        if !lt.lessons.is_empty() {
            lines.push("## 长期教训".to_string());
            lines.extend(lt.lessons.iter().take(10).map(|l| format!("- {l}")));
        }
        if !lt.strengths.is_empty() {
            lines.push("## 擅长的市场环境".to_string());
            lines.extend(lt.strengths.iter().take(5).map(|s| format!("- {s}")));
        }
        if !lt.weaknesses.is_empty() {
            lines.push("## 不擅长的市场环境".to_string());
            lines.extend(lt.weaknesses.iter().take(5).map(|w| format!("- {w}")));
        }
        if !lines.is_empty() {
            sections.push(lines.join("\n"));
        }
    }

    sections.join("\n\n")
}

// ==================== 股票上下文（llm-inference.ts） ====================

/// v1.33.0 P0-1：必读技术指标块（全专家强制可见）。
pub fn build_indicator_block(s: &StockSnapshot) -> Vec<String> {
    let mut lines = vec![
        format!("- RSI14：{}（>70 超买、<30 超卖）", fmt_opt(s.rsi14, 1)),
        format!(
            "- MACD：DIF={}，DEA={}，柱={}（柱>0 金叉区、柱<0 死叉区）",
            fmt_opt(s.macd_line, 3),
            fmt_opt(s.macd_signal, 3),
            fmt_opt(s.macd_histogram, 3)
        ),
        format!(
            "- ATR14：{}，占价比：{}%（日内波动幅度）",
            fmt_opt(s.atr14, 2),
            fmt_opt(s.atr_percent, 2)
        ),
    ];
    if s.distance_to_resistance1.is_some() {
        lines.push(format!(
            "- 距上方压力：{}%，距下方支撑：{}%",
            fmt_opt(s.distance_to_resistance1, 2),
            fmt_opt(s.distance_to_support1, 2)
        ));
    }
    lines.push(format!(
        "- MA20 斜率：{}，MA60 斜率：{}（正=上行趋势）",
        fmt_opt(Some(s.moving_average20_slope), 3),
        fmt_opt(Some(s.moving_average60_slope), 3)
    ));
    if s.industry_strength.is_some() {
        lines.push(format!(
            "- 产业强度：{}，广度：{}，20日行业涨幅：{}%，行业趋势强度：{}",
            fmt_opt(s.industry_strength, 2),
            fmt_opt(s.industry_breadth, 2),
            fmt_opt(s.industry_return20d, 2),
            fmt_opt(s.industry_trend_strength, 2)
        ));
    }
    lines
}

/// v1.33.0 阶段 E：基本面块。
pub fn build_fundamentals_block(f: Option<&StockFundamentals>) -> Vec<String> {
    let Some(f) = f else { return vec![] };
    let mut lines = vec![];
    if let Some(pe) = f.pe_ratio {
        lines.push(format!(
            "- 市盈率 TTM：{pe:.2}（<0 亏损、15-25 正常、>40 高估、<10 可能被低估）"
        ));
    }
    if let Some(pb) = f.pb_ratio {
        lines.push(format!("- 市净率：{pb:.2}（<1 破净，>3 偏高）"));
    }
    if let Some(cap) = f.total_market_cap_yi {
        lines.push(format!("- 总市值：{cap:.2} 亿元"));
    }
    if let Some(roe) = f.roe_percent {
        lines.push(format!("- ROE：{roe:.2}%（>15 优秀、5-15 一般、<5 偏弱、<0 亏损）"));
    }
    if lines.is_empty() {
        return vec![];
    }
    let source = serde_json::to_value(f.source)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default();
    lines.push(format!("- 数据源：{source}，抓取日：{}", f.fetched_date));
    lines
}

/// v1.33.0 P0-2：近 30 日 K 线压缩摘要。
pub fn build_kline_summary(history: Option<&[KlinePoint]>) -> Vec<String> {
    let Some(history) = history else { return vec![] };
    if history.is_empty() {
        return vec![];
    }
    let recent = &history[history.len().saturating_sub(30)..];
    if recent.len() < 5 {
        return vec![];
    }
    let mut lines = vec![];

    // 1. 统计概览
    let closes: Vec<f64> = recent.iter().map(|p| p.close).collect();
    let avg_close = closes.iter().sum::<f64>() / closes.len() as f64;
    let max_high = recent.iter().map(|p| p.high).fold(f64::NEG_INFINITY, f64::max);
    let min_low = recent.iter().map(|p| p.low).fold(f64::INFINITY, f64::min);
    let first_close = recent[0].close;
    let last_close = recent[recent.len() - 1].close;
    let total_return =
        if first_close > 0.0 { (last_close - first_close) / first_close * 100.0 } else { 0.0 };
    let avg_turnover =
        recent.iter().map(|p| p.turnover_rate).sum::<f64>() / recent.len() as f64;
    let avg_volume = recent.iter().map(|p| p.volume).sum::<f64>() / recent.len() as f64;

    lines.push(format!(
        "- 区间：{} 至 {}（共 {} 根）",
        recent[0].date,
        recent[recent.len() - 1].date,
        recent.len()
    ));
    lines.push(format!(
        "- 均价：{avg_close:.2}，最高：{max_high:.2}，最低：{min_low:.2}"
    ));
    lines.push(format!(
        "- 区间总涨跌：{}{total_return:.2}%，平均换手：{avg_turnover:.2}%",
        if total_return >= 0.0 { "+" } else { "" }
    ));

    // 2. 早期折叠（每 4 根一段）
    let early_count = recent.len().saturating_sub(10);
    if early_count >= 4 {
        let early = &recent[..early_count];
        let mut chunk_lines = vec![];
        for chunk in early.chunks(4) {
            if chunk.is_empty() {
                continue;
            }
            let open = chunk[0].open;
            let close = chunk[chunk.len() - 1].close;
            let high = chunk.iter().map(|p| p.high).fold(f64::NEG_INFINITY, f64::max);
            let low = chunk.iter().map(|p| p.low).fold(f64::INFINITY, f64::min);
            let chg = if open > 0.0 { (close - open) / open * 100.0 } else { 0.0 };
            let chunk_avg_vol =
                chunk.iter().map(|p| p.volume).sum::<f64>() / chunk.len() as f64;
            let vol_ratio = if avg_volume > 0.0 { chunk_avg_vol / avg_volume } else { 1.0 };
            chunk_lines.push(format!(
                "  · {}~{}：开{open:.2} 收{close:.2} 高{high:.2} 低{low:.2} 涨幅{}{chg:.2}% 量比{vol_ratio:.2}",
                chunk[0].date,
                chunk[chunk.len() - 1].date,
                if chg >= 0.0 { "+" } else { "" }
            ));
        }
        if !chunk_lines.is_empty() {
            lines.push("- 早期走势（每 4 日合并）：".to_string());
            lines.extend(chunk_lines);
        }
    }

    // 3. 近 10 日逐日
    let latest = &recent[recent.len().saturating_sub(10)..];
    lines.push(format!(
        "- 近 {} 日逐日（日期/开/收/高/低/涨跌%/换手%）：",
        latest.len()
    ));
    for p in latest {
        lines.push(format!(
            "  · {} {:.2}/{:.2}/{:.2}/{:.2} {}{:.2}% 换手{:.2}%",
            p.date,
            p.open,
            p.close,
            p.high,
            p.low,
            if p.change_percent >= 0.0 { "+" } else { "" },
            p.change_percent,
            p.turnover_rate
        ));
    }

    // 4. 关键形态
    let mut consec_up = 0;
    let mut consec_down = 0;
    for p in recent.iter().rev() {
        if p.change_percent > 0.0 {
            if consec_down > 0 {
                break;
            }
            consec_up += 1;
        } else if p.change_percent < 0.0 {
            if consec_up > 0 {
                break;
            }
            consec_down += 1;
        } else {
            break;
        }
    }
    let max_amp = recent.iter().map(|p| p.amplitude).fold(f64::NEG_INFINITY, f64::max);
    let max_amp_date = recent
        .iter()
        .find(|p| p.amplitude == max_amp)
        .map(|p| p.date.clone())
        .unwrap_or_default();
    let mut bits = vec![];
    if consec_up >= 2 {
        bits.push(format!("近期连涨 {consec_up} 日"));
    }
    if consec_down >= 2 {
        bits.push(format!("近期连跌 {consec_down} 日"));
    }
    bits.push(format!("区间最大振幅 {max_amp:.2}%（{max_amp_date}）"));
    lines.push(format!("- 形态特征：{}", bits.join("，")));

    lines
}

fn get_data_sections(s: &StockSnapshot, m: &MarketState) -> Vec<(&'static str, Vec<String>)> {
    vec![
        (
            "basic",
            vec![
                format!("- 代码：{}，名称：{}，板块：{}", s.code, s.name, s.sector),
                format!("- 最新价：{}，涨跌幅：{}%", s.latest_price, s.change_percent),
                format!(
                    "- 换手率：{}%，总市值：{:.1}亿",
                    s.turnover_rate,
                    s.total_market_cap / 1e8
                ),
            ],
        ),
        ("price", vec![format!("- 最新价：{}，涨跌幅：{}%", s.latest_price, s.change_percent)]),
        (
            "momentum",
            vec![format!(
                "- 5日收益：{}%，20日收益：{}%，60日收益：{}%",
                s.return5d, s.return20d, s.return60d
            )],
        ),
        (
            "ma",
            vec![
                format!(
                    "- MA5：{}，MA20：{}，MA60：{}",
                    s.moving_average5, s.moving_average20, s.moving_average60
                ),
                format!(
                    "- 20日价格位置：{:.1}%（0=最低,100=最高）",
                    s.price_position20d * 100.0
                ),
            ],
        ),
        (
            "volume",
            vec![
                format!("- 量比：{}（>1 放量）", s.volume_breakout),
                format!("- 换手率：{}%", s.turnover_rate),
                format!("- 20日日均成交额：{:.1}亿", s.average_turnover_amount20d / 1e8),
            ],
        ),
        (
            "volatility",
            vec![
                format!(
                    "- 20日波动率：{}，波动率分位：{:.1}%",
                    s.volatility20d,
                    s.volatility_rank * 100.0
                ),
                format!(
                    "- 20日振幅：{}%，连跌天数：{}天",
                    s.amplitude20d, s.decline_days20d
                ),
            ],
        ),
        (
            "market",
            vec![
                format!(
                    "- 趋势：{}，波动率：{}",
                    enum_str(&m.trend),
                    enum_str(&m.volatility)
                ),
                format!(
                    "- 流动性：{}，情绪：{}，风格：{}",
                    enum_str(&m.liquidity),
                    enum_str(&m.sentiment),
                    enum_str(&m.style)
                ),
                format!("- 中证500 20日涨幅：{}%", m.csi500_return20d),
                format!("- 年化波动率：{}%", m.annualized_volatility20d),
                format!("- 上涨股占比：{:.1}%", m.rising_ratio * 100.0),
            ],
        ),
    ]
}

/// 枚举 → TS 侧的 snake_case 字符串（prompt 与 TS 版一致）。
fn enum_str<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|j| j.as_str().map(String::from))
        .unwrap_or_default()
}

/// buildStockContext：infoSubset 过滤 + 必读块。
pub fn build_stock_context(
    s: &StockSnapshot,
    m: &MarketState,
    info_subset: &[String],
    history: Option<&[KlinePoint]>,
    fundamentals: Option<&StockFundamentals>,
) -> String {
    let sections: std::collections::HashMap<&str, Vec<String>> =
        get_data_sections(s, m).into_iter().collect();
    let indicator_lines = build_indicator_block(s);
    let kline_lines = build_kline_summary(history);
    let fundamentals_lines = build_fundamentals_block(fundamentals);

    // 无 infoSubset：全量
    if info_subset.is_empty() {
        let mut parts = vec!["## 股票信息".to_string()];
        parts.extend(sections["basic"].clone());
        parts.push(String::new());
        parts.push("## 技术指标".to_string());
        parts.extend(sections["momentum"].clone());
        parts.extend(sections["ma"].clone());
        parts.extend(sections["volume"].clone());
        parts.extend(sections["volatility"].clone());
        parts.push(String::new());
        parts.push("## 必读核心指标".to_string());
        parts.extend(indicator_lines);
        parts.push(String::new());
        parts.push("## 市场环境".to_string());
        parts.extend(sections["market"].clone());
        if !kline_lines.is_empty() {
            parts.push(String::new());
            parts.push("## 近 30 日 K 线摘要".to_string());
            parts.extend(kline_lines);
        }
        if !fundamentals_lines.is_empty() {
            parts.push(String::new());
            parts.push("## 公司基本面".to_string());
            parts.extend(fundamentals_lines);
        }
        return parts.join("\n");
    }

    // technical 别名展开
    let mut resolved: std::collections::HashSet<&str> = Default::default();
    for key in info_subset {
        if key == "technical" {
            resolved.extend(["price", "ma", "volume"]);
        } else {
            resolved.insert(key.as_str());
        }
    }

    let mut lines = vec![];
    if resolved.contains("basic") || resolved.contains("price") {
        lines.push("## 股票信息".to_string());
        if resolved.contains("basic") {
            lines.extend(sections["basic"].clone());
        } else {
            lines.extend(sections["price"].clone());
        }
        lines.push(String::new());
    }

    let mut tech = vec![];
    if resolved.contains("momentum") {
        tech.extend(sections["momentum"].clone());
    }
    if resolved.contains("ma") {
        tech.extend(sections["ma"].clone());
    }
    if resolved.contains("volume") {
        tech.extend(sections["volume"].clone());
    }
    if resolved.contains("volatility") {
        tech.extend(sections["volatility"].clone());
    }
    if !tech.is_empty() {
        lines.push("## 技术指标".to_string());
        lines.extend(tech);
        lines.push(String::new());
    }

    if resolved.contains("market") {
        lines.push("## 市场环境".to_string());
        lines.extend(sections["market"].clone());
        lines.push(String::new());
    }

    lines.push("## 必读核心指标".to_string());
    lines.extend(indicator_lines);
    if !kline_lines.is_empty() {
        lines.push(String::new());
        lines.push("## 近 30 日 K 线摘要".to_string());
        lines.extend(kline_lines);
    }
    if !fundamentals_lines.is_empty() {
        lines.push(String::new());
        lines.push("## 公司基本面".to_string());
        lines.extend(fundamentals_lines);
    }
    lines.join("\n")
}

// ==================== 专家消息组装 ====================

const LAYER_PROMPTS: &[(ExpertLayer, &str)] = &[
    (ExpertLayer::IndustryChain, "你是一位产业链分析专家。请从上下游供需关系、行业景气度、产业政策等角度分析该股票。"),
    (ExpertLayer::CompanyFundamentals, "你是一位公司基本面分析专家。请从盈利能力、财务健康度、竞争优势、管理层质量等角度分析该股票。"),
    (ExpertLayer::SellSideResearch, "你是一位卖方研究员。请从估值水平、盈利预测、目标价位、行业比较等角度分析该股票。"),
    (ExpertLayer::WorldPower, "你是一位地缘政治与世界格局分析专家。请从国际关系、贸易政策、地缘冲突对 A 股市场和该行业的影响角度分析。"),
    (ExpertLayer::GlobalMacro, "你是一位全球宏观经济分析专家。请从货币政策、通胀预期、经济增长、利率走势等角度分析对该股票的影响。"),
    (ExpertLayer::RiskGovernance, "你是一位风控与治理分析专家。请从公司治理风险、合规风险、信息披露质量、股权质押等角度分析该股票的风险。"),
    (ExpertLayer::Sentiment, "你是一位市场情绪分析专家。请从市场情绪、资金流向、投资者行为、恐慌/贪婪指数等角度分析该股票的短期走势。"),
    (ExpertLayer::MarketTrading, "你是一位市场交易分析专家。请从技术形态、量价关系、筹码分布、主力资金动向等角度分析该股票。"),
    (ExpertLayer::BuySide, "你是一位买方机构投资经理。请从组合配置、风险收益比、持仓周期、资金管理等角度评估是否值得买入该股票。"),
];

fn stance_guide(stance: ExpertStance) -> &'static str {
    match stance {
        ExpertStance::Bullish => "你的审视视角偏向\"机会发现\"：优先识别上涨催化、潜在利好、估值修复空间。但分析必须完全基于事实，数据明确指向风险时应诚实给出 bearish/neutral，不得为\"偏多\"而强行看多。",
        ExpertStance::Bearish => "你的审视视角偏向\"风险识别\"：优先关注下行风险、估值过热、负面催化。但分析必须完全基于事实，数据明确指向机会时应诚实给出 bullish/neutral，不得为\"偏空\"而强行看空。",
        ExpertStance::Neutral => "你以平衡视角审视机会与风险，不偏向任何预设结论，完全基于数据做出判断。",
    }
}

/// buildExpertSystemMessage。
pub fn build_expert_system_message(
    expert: &ExpertDefinition,
    profile: Option<&ExpertProfile>,
) -> String {
    let profile_section = profile
        .filter(|p| p.prediction_count > 0)
        .map(|p| format!("\n\n{}", format_expert_profile(p)))
        .unwrap_or_default();

    if !expert.system_prompt.is_empty() {
        return [
            format!("你是\"{}\"。", expert.name),
            String::new(),
            expert.system_prompt.clone(),
            profile_section,
            String::new(),
            "请严格按 JSON 格式返回分析结果，不要添加任何额外文本。".to_string(),
        ]
        .iter()
        .filter(|s| !s.is_empty() || true)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    }

    let layer_prompt = LAYER_PROMPTS
        .iter()
        .find(|(l, _)| *l == expert.layer)
        .map(|(_, p)| *p)
        .unwrap_or("");
    let framework = if expert.framework_prompt.is_empty() {
        String::new()
    } else {
        format!("补充要求：{}", expert.framework_prompt)
    };
    [
        format!("你是\"{}\"，一位专业的 A 股分析师。", expert.name),
        String::new(),
        layer_prompt.to_string(),
        stance_guide(expert.stance).to_string(),
        framework,
        profile_section,
        String::new(),
        "请严格按 JSON 格式返回分析结果，不要添加任何额外文本。".to_string(),
    ]
    .iter()
    .filter(|s| !s.is_empty() || true)
    .cloned()
    .collect::<Vec<_>>()
    .join("\n")
}

/// buildExpertUserMessage：数据 + FactPool + 记忆（预算截断）+ 任务。
#[allow(clippy::too_many_arguments)]
pub fn build_expert_user_message(
    expert: &ExpertDefinition,
    snapshot: &StockSnapshot,
    market_state: &MarketState,
    fact_pool_summary: Option<&FactPoolSummary>,
    memory_store: Option<&ExpertMemoryStore>,
    history: Option<&[KlinePoint]>,
    fact_pool: Option<&FactPool>,
    fundamentals: Option<&StockFundamentals>,
) -> String {
    let stock_context =
        build_stock_context(snapshot, market_state, &expert.info_subset, history, fundamentals);
    let mut sections = vec![stock_context.clone()];

    // FactPool 摘要（有原始 factPool 时按个股视角重建）
    let effective_summary = fact_pool
        .map(|fp| build_fact_pool_summary_for_stock(fp, &snapshot.code, Some(&snapshot.sector)));
    let summary_ref = effective_summary.as_ref().or(fact_pool_summary);
    let fact_pool_text = summary_ref.map(format_fact_pool_summary).unwrap_or_default();
    if !fact_pool_text.is_empty() {
        sections.push(format!("\n## 宏观与市场情报\n{fact_pool_text}"));
    }

    // 记忆（长度预算保护）
    if let Some(store) = memory_store {
        let memory = store.memories.get(&expert.id);
        let mut memory_text = build_memory_context(memory);
        if !memory_text.is_empty() {
            let used_chars = stock_context.chars().count() + fact_pool_text.chars().count() + 400;
            let memory_budget = MAX_PROMPT_CHARS.saturating_sub(used_chars);
            if memory_text.chars().count() > memory_budget && memory_budget > 500 {
                memory_text = memory_text.chars().take(memory_budget).collect::<String>()
                    + "\n...(记忆内容已截断)";
            }
            if memory_budget > 500 {
                sections.push(format!("\n{memory_text}"));
            }
        }
    }

    sections.push(
        [
            "",
            "## 任务",
            "基于以上数据，给出你的分析判断。请严格按以下 JSON 格式返回（不要附加任何其他内容）：",
            "",
            "```json",
            "{",
            "  \"verdict\": \"bullish 或 bearish 或 neutral\",",
            "  \"confidence\": 0到100的整数,",
            "  \"reason\": \"一句话简要理由（不超过50字）\"",
            "}",
            "```",
        ]
        .join("\n"),
    );

    sections.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> StockSnapshot {
        StockSnapshot {
            code: "600519".into(),
            name: "贵州茅台".into(),
            market: Market::Sh,
            exchange: String::new(),
            sector: "白酒".into(),
            latest_price: 1500.0,
            change_percent: 1.2,
            open: 1490.0,
            high: 1510.0,
            low: 1480.0,
            previous_close: 1482.0,
            turnover_rate: 0.5,
            total_market_cap: 1.9e12,
            circulating_market_cap: 1.9e12,
            average_turnover_amount20d: 5e9,
            amplitude20d: 2.0,
            decline_days20d: 0.0,
            return5d: 2.0,
            return20d: 5.0,
            return60d: 10.0,
            return120d: 12.0,
            momentum_rank20d: Some(0.7),
            momentum_rank60d: Some(0.6),
            volume_breakout: 1.1,
            volatility20d: 18.0,
            volatility_rank: 0.3,
            price_position20d: 0.8,
            moving_average5: 1495.0,
            moving_average20: 1470.0,
            moving_average60: 1450.0,
            moving_average120: 1430.0,
            moving_average20_slope: 0.5,
            moving_average60_slope: 0.3,
            rsi14: Some(58.0),
            macd_line: Some(5.0),
            macd_signal: Some(3.0),
            macd_histogram: Some(2.0),
            atr14: Some(25.0),
            atr_percent: Some(1.7),
            distance_to_resistance1: Some(2.0),
            distance_to_support1: Some(3.0),
            industry_strength: Some(0.8),
            industry_breadth: Some(0.7),
            industry_return20d: Some(4.0),
            industry_return60d: Some(9.0),
            industry_trend_strength: Some(0.85),
            score_reason: vec![],
        }
    }

    fn market() -> MarketState {
        MarketState {
            as_of_date: "2026-07-14".into(),
            trend: MarketTrend::BullTrend,
            volatility: MarketVolatility::NormalVolatility,
            liquidity: MarketLiquidity::NormalLiquidity,
            sentiment: MarketSentiment::Optimistic,
            style: MarketStyle::Balanced,
            csi500_return20d: 6.0,
            annualized_volatility20d: 20.0,
            average_turnover20d: 1e11,
            rising_ratio: 0.65,
            volatility_percentile: Some(0.5),
            volume_percentile: Some(0.5),
            social_sentiment_score: None,
            social_sentiment_source_count: None,
        }
    }

    fn expert(system_prompt: &str, subset: &[&str]) -> ExpertDefinition {
        ExpertDefinition {
            id: "expert-1".into(),
            name: "产业链-景气度".into(),
            layer: ExpertLayer::IndustryChain,
            stance: ExpertStance::Bullish,
            assigned_model: None,
            info_subset: subset.iter().map(|s| s.to_string()).collect(),
            framework_prompt: String::new(),
            system_prompt: system_prompt.into(),
            enabled: true,
        }
    }

    #[test]
    fn full_context_without_subset() {
        let ctx = build_stock_context(&snapshot(), &market(), &[], None, None);
        assert!(ctx.contains("## 股票信息"));
        assert!(ctx.contains("贵州茅台"));
        assert!(ctx.contains("## 必读核心指标"));
        assert!(ctx.contains("RSI14：58.0"));
        assert!(ctx.contains("## 市场环境"));
        // 枚举以 TS snake_case 字符串呈现
        assert!(ctx.contains("bull_trend"));
    }

    #[test]
    fn subset_filters_but_mandatory_blocks_stay() {
        let ctx = build_stock_context(
            &snapshot(),
            &market(),
            &["momentum".to_string()],
            None,
            None,
        );
        assert!(ctx.contains("5日收益"));
        assert!(!ctx.contains("## 市场环境")); // 未订阅 market
        assert!(ctx.contains("## 必读核心指标")); // 必读块不受过滤
    }

    #[test]
    fn technical_alias_expands() {
        let ctx = build_stock_context(
            &snapshot(),
            &market(),
            &["technical".to_string()],
            None,
            None,
        );
        assert!(ctx.contains("MA5")); // ma
        assert!(ctx.contains("量比")); // volume
        assert!(ctx.contains("## 股票信息")); // price 触发
    }

    #[test]
    fn system_message_uses_custom_prompt() {
        let e = expert("你专注白酒产业链上下游库存周期分析。", &[]);
        let msg = build_expert_system_message(&e, None);
        assert!(msg.contains("你是\"产业链-景气度\"。"));
        assert!(msg.contains("白酒产业链上下游"));
        assert!(msg.contains("JSON 格式"));
        // 有自定义 prompt 时不用 layer 模板
        assert!(!msg.contains("产业链分析专家。请从上下游"));
    }

    #[test]
    fn system_message_falls_back_to_layer_stance() {
        let e = expert("", &[]);
        let msg = build_expert_system_message(&e, None);
        assert!(msg.contains("产业链分析专家"));
        assert!(msg.contains("机会发现")); // bullish stance
    }

    #[test]
    fn user_message_contains_task_and_json_schema() {
        let e = expert("", &[]);
        let msg = build_expert_user_message(
            &e, &snapshot(), &market(), None, None, None, None, None,
        );
        assert!(msg.contains("## 任务"));
        assert!(msg.contains("\"verdict\""));
    }

    #[test]
    fn kline_summary_shapes() {
        let history: Vec<KlinePoint> = (0..30)
            .map(|i| KlinePoint {
                date: format!("2026-06-{:02}", i + 1),
                open: 100.0 + i as f64,
                close: 101.0 + i as f64,
                high: 102.0 + i as f64,
                low: 99.0 + i as f64,
                volume: 10000.0,
                turnover: 1e6,
                amplitude: 2.0,
                change_percent: 1.0,
                change_amount: 1.0,
                turnover_rate: 1.5,
            })
            .collect();
        let lines = build_kline_summary(Some(&history));
        let text = lines.join("\n");
        assert!(text.contains("共 30 根"));
        assert!(text.contains("早期走势"));
        assert!(text.contains("近 10 日逐日"));
        assert!(text.contains("近期连涨 30 日") || text.contains("连涨"));
        // 少于 5 根不出摘要
        assert!(build_kline_summary(Some(&history[..4])).is_empty());
    }

    #[test]
    fn fact_pool_summary_for_stock_prioritizes_own() {
        let fp = FactPool {
            updated_at: String::new(),
            trade_date: "2026-07-14".into(),
            macro_data: None,
            policy_events: vec![],
            company_announcements: vec![
                CompanyAnnouncement {
                    code: "600519".into(),
                    name: "贵州茅台".into(),
                    title: "分红预案".into(),
                    published_at: String::new(),
                    category: AnnouncementCategory::Earnings,
                    importance: AnnouncementImportance::Normal,
                    raw_text: String::new(),
                },
                CompanyAnnouncement {
                    code: "000001".into(),
                    name: "平安银行".into(),
                    title: "重大重组".into(),
                    published_at: String::new(),
                    category: AnnouncementCategory::Other,
                    importance: AnnouncementImportance::Major,
                    raw_text: String::new(),
                },
            ],
            industry_news: vec![],
            social_sentiment: vec![],
            global_markets: None,
            price_volume_extras: None,
            data_quality: None,
            agent_logs: vec![],
        };
        let summary = build_fact_pool_summary_for_stock(&fp, "sh600519", Some("白酒"));
        assert!(summary.announcement_highlights[0].contains("【本股】"));
        assert!(summary.announcement_highlights[1].contains("【其他】"));
    }

    #[test]
    fn memory_context_formats_three_tiers() {
        let memory = ExpertMemory {
            expert_id: "e1".into(),
            short_term: ExpertShortTermMemory {
                entries: vec![ExpertDailyMemoryEntry {
                    trade_date: "2026-07-10".into(),
                    expert_id: "e1".into(),
                    expert_name: None,
                    layer: None,
                    code: "600519".into(),
                    name: "贵州茅台".into(),
                    verdict: Verdict::Bullish,
                    confidence: 70.0,
                    reason: String::new(),
                    model_id: None,
                    provider_id: None,
                    provider_name: None,
                    assigned_model_id: None,
                    used_fallback: None,
                    actual_return_next_day: Some(1.5),
                    was_correct: Some(true),
                }],
            },
            mid_term: Some(ExpertMidTermMemory {
                summary: "整体判断稳健".into(),
                period: MemoryPeriod { from: "2026-06-01".into(), to: "2026-06-30".into() },
                win_rate: 0.62,
                avg_confidence: 65.0,
                dominant_verdict: Verdict::Bullish,
                key_patterns: vec!["放量突破后胜率高".into()],
                compressed_at: String::new(),
                sample_count: Some(30),
            }),
            long_term: Some(ExpertLongTermMemory {
                lessons: vec!["高波动期减少交易".into()],
                strengths: vec!["牛市趋势".into()],
                weaknesses: vec!["震荡市".into()],
                updated_at: String::new(),
            }),
            updated_at: String::new(),
        };
        let text = build_memory_context(Some(&memory));
        assert!(text.contains("近期预测回顾"));
        assert!(text.contains("实际+1.50% ✓"));
        assert!(text.contains("中期总结"));
        assert!(text.contains("长期教训"));
        assert_eq!(build_memory_context(None), "");
    }
}
