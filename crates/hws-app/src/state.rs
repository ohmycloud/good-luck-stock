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
});

/// 后台线程 → UI 线程的通知动作。
#[derive(Debug, Clone, PartialEq)]
pub enum DataAction {
    SnapshotReady,
    KlineReady,
    LoadFailed,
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
    })
}

/// 加载某只股票的 K 线到快照（自选页点击行时调用）。
pub async fn load_kline(repo: &Repo, code: &str) -> anyhow::Result<Vec<KlinePoint>> {
    repo.kline_history(code, 120).await
}
