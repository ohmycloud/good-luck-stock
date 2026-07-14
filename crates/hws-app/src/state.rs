//! UI 状态快照（M8 拆分关口 3 的数据形态）。
//!
//! Elm 架构：这里是 UI 的唯一数据源。tokio 后台任务写入快照 →
//! `Cx::post_action(DataLoaded)` 通知 → UI 线程只读渲染。
//! UI 永远不直接碰 hws-store。

use hws_core::types::*;
use hws_store::documents::{DocKind, SINGLETON};
use hws_store::repo::Repo;

/// Dashboard 顶部统计卡片。
#[derive(Debug, Default, Clone)]
pub struct DashboardStats {
    pub trade_date: String,
    pub signal_count: usize,
    pub buy_signal_count: usize,
    pub open_positions: usize,
    pub total_weight: f64,
    pub trade_count: usize,
    pub win_rate: f64,      // 已平仓交易胜率 0-1
    pub cumulative_pnl: f64, // 已平仓收益率合计（%，weight 加权前的简单和）
}

/// 自选/持仓页的行情行。
#[derive(Debug, Clone)]
pub struct WatchRow {
    pub code: String,
    pub name: String,
    pub industry: String,
    pub latest_price: f64,
    pub change_percent: f64,
    pub turnover_rate: f64,
}

/// 全量 UI 快照。后台加载完成后整体替换。
#[derive(Debug, Default)]
pub struct Snapshot {
    pub loaded: bool,
    pub load_error: Option<String>,
    pub stats: DashboardStats,
    pub market_state: Option<MarketState>,
    /// 最新交易日信号，按 final_score 降序
    pub signals: Vec<Signal>,
    pub positions: Vec<Position>,
    pub trades: Vec<TradeRecord>,
    /// 行情表（来自 quote_cache），按涨跌幅降序
    pub watch_rows: Vec<WatchRow>,
    pub quote_fetched_at: String,
    /// 当前选中股票的 K 线（code, 日K 列表）
    pub kline: Option<(String, Vec<KlinePoint>)>,
    /// 最新未确认通知（周报/月报）
    pub latest_notice: Option<String>,
    /// 复盘记录（按时间倒序）
    pub reviews: Vec<ReviewRecord>,
    /// 专家表现（按胜率降序）
    pub expert_performance: Vec<ExpertPerformanceEntry>,
    /// 周报汇总（最新在前）
    pub weekly: Vec<WeeklySummary>,
    /// 月报汇总（最新在前）
    pub monthly: Vec<MonthlySummary>,
    /// 最新权益快照
    pub latest_equity: Option<DailyEquitySnapshot>,
}

/// UI 全局快照存储。写者：后台 loader；读者：draw_walk。
pub static SNAPSHOT: std::sync::RwLock<Snapshot> = std::sync::RwLock::new(Snapshot {
    loaded: false,
    load_error: None,
    stats: DashboardStats {
        trade_date: String::new(),
        signal_count: 0,
        buy_signal_count: 0,
        open_positions: 0,
        total_weight: 0.0,
        trade_count: 0,
        win_rate: 0.0,
        cumulative_pnl: 0.0,
    },
    market_state: None,
    signals: Vec::new(),
    positions: Vec::new(),
    trades: Vec::new(),
    watch_rows: Vec::new(),
    quote_fetched_at: String::new(),
    kline: None,
    latest_notice: None,
    reviews: Vec::new(),
    expert_performance: Vec::new(),
    weekly: Vec::new(),
    monthly: Vec::new(),
    latest_equity: None,
});

/// 后台线程 → UI 线程的通知动作。
#[derive(Debug, Clone, PartialEq)]
pub enum DataAction {
    SnapshotReady,
    KlineReady,
    LoadFailed,
    /// AI 配置已从库加载/保存完成
    AiConfigReady,
    /// 模型连通性测试完成（provider_id, model_id, 结果描述, 是否成功）
    ModelTestDone(String, String, String, bool),
    /// 引擎事件（交易指令回执等）；message + 是否成功 + 是否需重载快照
    EngineNotice { message: String, ok: bool, reload: bool },
}

/// 设置页状态（AI 配置的 UI 工作副本）。
#[derive(Debug, Default)]
pub struct SettingsState {
    pub config: Option<hws_core::types::AIConfig>,
    /// 当前选中的 provider id
    pub selected_provider: Option<String>,
    /// 保存状态提示
    pub status: String,
}

pub static SETTINGS: std::sync::RwLock<SettingsState> = std::sync::RwLock::new(SettingsState {
    config: None,
    selected_provider: None,
    status: String::new(),
});

/// 从库加载 AI 配置；不存在时给默认骨架，存在时补齐缺失的预置提供商
/// （对齐设置页的固定清单；按名称小写匹配去重，不动用户已有配置）。
pub async fn load_ai_config(repo: &Repo) -> anyhow::Result<hws_core::types::AIConfig> {
    use hws_store::documents::{DocKind, SINGLETON};
    let existing: Option<hws_core::types::AIConfig> =
        repo.get_doc(DocKind::AiConfig, SINGLETON).await?;
    let mut config = existing.unwrap_or_else(default_ai_config);
    let have: std::collections::HashSet<String> =
        config.providers.iter().map(|p| p.name.to_lowercase()).collect();
    for preset in default_ai_config().providers {
        if !have.contains(&preset.name.to_lowercase()) {
            config.providers.push(preset);
        }
    }
    Ok(config)
}

/// 预置常见提供商骨架（与截图一致的清单；enabled=false 等用户配 key）。
pub fn default_ai_config() -> hws_core::types::AIConfig {
    use hws_core::types::{AIConfig, AIProvider};
    let preset = |id: &str, name: &str, base_url: &str| AIProvider {
        id: id.into(),
        name: name.into(),
        base_url: base_url.into(),
        api_key: String::new(),
        models: vec![],
        concurrency: 3,
        max_tokens: None,
        enabled: false,
        created_at: String::new(),
        updated_at: String::new(),
    };
    AIConfig {
        version: 1,
        updated_at: String::new(),
        providers: vec![
            preset("openai", "OpenAI", "https://api.openai.com/v1"),
            preset("anthropic", "Anthropic", "https://api.anthropic.com/v1"),
            preset("openrouter", "OpenRouter", "https://openrouter.ai/api/v1"),
            preset("grok", "Grok", "https://api.x.ai/v1"),
            preset("gemini", "Gemini", "https://generativelanguage.googleapis.com/v1beta/openai"),
            preset("deepseek", "DeepSeek", "https://api.deepseek.com/v1"),
        ],
        experts: vec![],
        layer_assignments: vec![],
        extraction_agents: vec![],
    }
}

/// 保存 AI 配置到库。
pub async fn save_ai_config(
    repo: &Repo,
    config: &hws_core::types::AIConfig,
    updated_at: &str,
) -> anyhow::Result<()> {
    use hws_store::documents::{DocKind, SINGLETON};
    repo.put_doc(DocKind::AiConfig, SINGLETON, updated_at, config).await
}

/// 从 SQLite 加载全量快照（在 tokio 运行时内调用）。
pub async fn load_snapshot(repo: &Repo) -> anyhow::Result<Snapshot> {
    // 最新交易日的信号
    let dates = repo.signal_dates().await?;
    let latest_date = dates.first().cloned().unwrap_or_default();
    let signals = if latest_date.is_empty() {
        vec![]
    } else {
        repo.signals_by_date(&latest_date).await?
    };

    let positions = repo.all_positions().await?;
    let mut trades = repo.all_trades().await?;
    // 最近的排前面
    trades.reverse();

    let market_state: Option<MarketState> = if latest_date.is_empty() {
        None
    } else {
        repo.get_doc(DocKind::MarketState, &latest_date).await?
    };

    // 行情表
    let quote_cache: Option<QuoteCache> = repo.get_doc(DocKind::QuoteCache, SINGLETON).await?;
    let (mut watch_rows, quote_fetched_at) = match quote_cache {
        Some(cache) => {
            let rows: Vec<WatchRow> = cache
                .quotes
                .iter()
                .map(|q| WatchRow {
                    code: q.code.clone(),
                    name: q.name.clone(),
                    industry: q.industry_name.clone().unwrap_or_default(),
                    latest_price: q.latest_price,
                    change_percent: q.change_percent,
                    turnover_rate: q.turnover_rate,
                })
                .collect();
            (rows, cache.fetched_at)
        }
        None => (vec![], String::new()),
    };
    watch_rows.sort_by(|a, b| b.change_percent.total_cmp(&a.change_percent));

    // 统计
    let closed: Vec<&TradeRecord> = trades
        .iter()
        .filter(|t| t.action == TradeAction::Sell && t.pnl_percent.is_some())
        .collect();
    let win_count = closed
        .iter()
        .filter(|t| t.pnl_percent.unwrap_or(0.0) > 0.0)
        .count();
    let stats = DashboardStats {
        trade_date: latest_date,
        signal_count: signals.len(),
        buy_signal_count: signals
            .iter()
            .filter(|s| matches!(s.action, SignalAction::StrongBuy | SignalAction::Buy))
            .count(),
        open_positions: positions.len(),
        total_weight: positions.iter().map(|p| p.weight).sum(),
        trade_count: trades.len(),
        win_rate: if closed.is_empty() {
            0.0
        } else {
            win_count as f64 / closed.len() as f64
        },
        cumulative_pnl: closed.iter().filter_map(|t| t.pnl_percent).sum(),
    };

    // 最新未确认通知
    let notifications: Vec<(String, AutoReportNotification)> =
        repo.list_docs(DocKind::Notification).await.unwrap_or_default();
    let latest_notice = notifications
        .iter()
        .filter(|(_, n)| !n.acknowledged)
        .max_by(|a, b| a.1.generated_at.cmp(&b.1.generated_at))
        .map(|(_, n)| format!("📋 {}：{}", n.title, n.summary));

    // 复盘页数据
    let mut reviews: Vec<ReviewRecord> = repo
        .list_docs::<ReviewRecord>(DocKind::Review)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|(_, r)| r)
        .collect();
    reviews.sort_by(|a, b| b.trade_date.cmp(&a.trade_date));
    let mut expert_performance: Vec<ExpertPerformanceEntry> = repo
        .get_doc::<ExpertPerformanceData>(DocKind::ExpertPerformance, SINGLETON)
        .await
        .unwrap_or_default()
        .map(|d| d.entries)
        .unwrap_or_default();
    expert_performance.sort_by(|a, b| b.win_rate.total_cmp(&a.win_rate));
    let weekly: Vec<WeeklySummary> = repo
        .get_doc(DocKind::WeeklySummary, SINGLETON)
        .await
        .unwrap_or_default()
        .unwrap_or_default();
    let monthly: Vec<MonthlySummary> = repo
        .get_doc(DocKind::MonthlySummary, SINGLETON)
        .await
        .unwrap_or_default()
        .unwrap_or_default();
    let latest_equity = repo.all_daily_equity().await.unwrap_or_default().pop();

    Ok(Snapshot {
        loaded: true,
        load_error: None,
        stats,
        market_state,
        signals,
        positions,
        trades,
        watch_rows,
        quote_fetched_at,
        kline: None,
        latest_notice,
        reviews,
        expert_performance,
        weekly,
        monthly,
        latest_equity,
    })
}

/// 加载某只股票的 K 线到快照（自选页点击行时调用）。
pub async fn load_kline(repo: &Repo, code: &str) -> anyhow::Result<Vec<KlinePoint>> {
    repo.kline_history(code, 120).await
}
