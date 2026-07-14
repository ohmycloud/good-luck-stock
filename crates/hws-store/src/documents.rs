//! documents 表的类型化文档种类。

/// 文档种类（documents.kind 列的取值）。
///
/// key 语义随 kind 而定：交易日 / expertId / 业务 id / 固定 "singleton"。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocKind {
    /// key = 交易日
    MarketState,
    /// key = 交易日
    FactPool,
    /// key = 交易日
    LlmExtraction,
    /// key = 交易日
    DailyRun,
    /// key = 交易日
    PostMarket,
    /// key = expertId
    ExpertMemory,
    /// key = "singleton"
    ExpertPerformance,
    /// key = "singleton"（Vec<ModelGroupPerformance>）
    ModelGroups,
    /// key = 通知 id
    Notification,
    /// key = 月报 id
    MonthlyReport,
    /// key = 复盘记录 id
    Review,
    /// key = 告警 id
    IntradayAlert,
    /// key = "singleton"
    StrategyConfig,
    /// key = "singleton"
    RuntimeStatus,
    /// key = "singleton"
    AiConfig,
    /// key = "singleton"
    DataAgentConfig,
    /// key = "singleton"（Vec<UserWatchlistItem>）
    Watchlist,
    /// key = "singleton"（Vec<WatchlistCandidate>，中证500股票池）
    StockPool,
    /// key = "singleton"（Vec<WatchlistCandidate>，A股全市场）
    AStockAll,
    /// key = "singleton"
    QuoteCache,
    /// key = "singleton"
    IndexHistoryCache,
    /// key = "singleton"（LearnedWeights）
    LearnedWeights,
    /// key = "singleton"（ThresholdHistory）
    ThresholdHistory,
    /// key = "singleton"（Vec<WeeklySummary>）
    WeeklySummary,
    /// key = "singleton"（Vec<MonthlySummary>）
    MonthlySummary,
    /// key = "singleton"（PerformanceDashboard）
    PerformanceDashboard,
    /// key = "singleton"（IntradayMonitorStatus，不含 alerts）
    IntradayMonitorStatus,
    /// key = "singleton"（Vec<String> 黑名单代码）
    Blacklist,
    /// key = 年份字符串（OnlineCalendarCache，在线交易日历）
    TradingCalendar,
}

impl DocKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MarketState => "market_state",
            Self::FactPool => "fact_pool",
            Self::LlmExtraction => "llm_extraction",
            Self::DailyRun => "daily_run",
            Self::PostMarket => "post_market",
            Self::ExpertMemory => "expert_memory",
            Self::ExpertPerformance => "expert_performance",
            Self::ModelGroups => "model_groups",
            Self::Notification => "notification",
            Self::MonthlyReport => "monthly_report",
            Self::Review => "review",
            Self::IntradayAlert => "intraday_alert",
            Self::StrategyConfig => "strategy_config",
            Self::RuntimeStatus => "runtime_status",
            Self::AiConfig => "ai_config",
            Self::DataAgentConfig => "data_agent_config",
            Self::Watchlist => "watchlist",
            Self::StockPool => "stock_pool",
            Self::AStockAll => "a_stock_all",
            Self::QuoteCache => "quote_cache",
            Self::IndexHistoryCache => "index_history_cache",
            Self::LearnedWeights => "learned_weights",
            Self::ThresholdHistory => "threshold_history",
            Self::WeeklySummary => "weekly_summary",
            Self::MonthlySummary => "monthly_summary",
            Self::PerformanceDashboard => "performance_dashboard",
            Self::IntradayMonitorStatus => "intraday_monitor_status",
            Self::Blacklist => "blacklist",
            Self::TradingCalendar => "trading_calendar",
        }
    }
}

/// 单例文档的固定 key。
pub const SINGLETON: &str = "singleton";
