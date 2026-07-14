//! DataSource trait：数据采集层的唯一入口。
//!
//! M2 范围：股票池、实时行情、个股 K 线、指数历史、交易日历。
//! （宏观/舆情/公告等 FactPool 数据代理在 M5 前后按需补充。）
//!
//! 实现可替换：`AkshareSubprocess`（默认）→ 将来可换 PyO3 或纯 Rust 直连。
//! 行情/K线与原项目一致走东财/腾讯 HTTP 直连（原项目本来就没用 akshare 拉行情）。

use async_trait::async_trait;
use chrono::NaiveDate;
use hws_core::types::{KlinePoint, SpotQuote, WatchlistCandidate};

pub mod akshare;
pub mod eastmoney;

/// 数据源抽象。所有方法返回业务层类型（hws-core::types），
/// 解析/字段映射在实现内部完成。
#[async_trait]
pub trait DataSource: Send + Sync {
    /// 中证 500 成分股（股票池）。
    async fn fetch_csi500_constituents(&self) -> anyhow::Result<Vec<WatchlistCandidate>>;

    /// A 股全市场代码表（自选搜索用）。
    async fn fetch_all_a_stocks(&self) -> anyhow::Result<Vec<WatchlistCandidate>>;

    /// 批量实时行情。
    async fn fetch_spot_quotes(&self, codes: &[String]) -> anyhow::Result<Vec<SpotQuote>>;

    /// 个股日 K 线（前复权，最近 limit 根）。
    async fn fetch_kline(&self, code: &str, limit: u32) -> anyhow::Result<Vec<KlinePoint>>;

    /// 中证 500 指数近 40 日历史（市场状态计算用）。
    async fn fetch_csi500_index_history(&self)
        -> anyhow::Result<Vec<hws_core::types::IndexHistoryItem>>;

    /// 某年 A 股交易日列表（在线交易日历）。
    async fn fetch_trade_dates(&self, year: i32) -> anyhow::Result<Vec<NaiveDate>>;
}
