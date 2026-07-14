//! 老 JSON 数据一次性导入（原项目 `~/文档/AI炒股分析/` → SQLite）。
//!
//! 目录布局对照原 `store.ts:268-876` 的文件名模式。
//! 所有文件都是「解析为强类型 → 存 payload」，解析失败立即报错中止，
//! 不静默跳过（宁可失败也不导入残缺数据）。

use std::path::{Path, PathBuf};

use hws_core::types::*;
use serde::de::DeserializeOwned;

use crate::documents::{DocKind, SINGLETON};
use crate::repo::Repo;

/// 导入统计（按数据类别计数，验收时与原目录文件数核对）。
#[derive(Debug, Default)]
pub struct ImportReport {
    pub entries: Vec<(String, usize)>,
}

impl ImportReport {
    fn add(&mut self, label: impl Into<String>, count: usize) {
        self.entries.push((label.into(), count));
    }

    pub fn total(&self) -> usize {
        self.entries.iter().map(|(_, n)| n).sum()
    }
}

fn read_json<T: DeserializeOwned>(path: &Path) -> anyhow::Result<T> {
    let raw = std::fs::read_to_string(path)?;
    serde_json::from_str(&raw)
        .map_err(|e| anyhow::anyhow!("解析 {} 失败: {e}", path.display()))
}

fn read_json_opt<T: DeserializeOwned>(path: &Path) -> anyhow::Result<Option<T>> {
    if path.exists() {
        Ok(Some(read_json(path)?))
    } else {
        Ok(None)
    }
}

/// 遍历目录下 `prefix + <key> + .json`，返回 (key, 路径)。
fn dated_files(dir: &Path, prefix: &str) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    let mut out: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let key = name.strip_prefix(prefix)?.strip_suffix(".json")?.to_string();
            Some((key, e.path()))
        })
        .collect();
    out.sort();
    out
}

pub async fn import_legacy_dir(repo: &Repo, legacy: &Path) -> anyhow::Result<ImportReport> {
    anyhow::ensure!(legacy.is_dir(), "目录不存在: {}", legacy.display());
    let mut report = ImportReport::default();

    // ---- market/<date>.json → documents(market_state) ----
    let mut n = 0;
    for (date, path) in dated_files(&legacy.join("market"), "") {
        let v: MarketState = read_json(&path)?;
        repo.put_doc(DocKind::MarketState, &date, &v.as_of_date, &v).await?;
        n += 1;
    }
    report.add("market_state", n);

    // ---- signals/<date>.json → signals 表 ----
    let mut n = 0;
    for (_, path) in dated_files(&legacy.join("signals"), "") {
        let signals: Vec<Signal> = read_json(&path)?;
        for s in &signals {
            repo.upsert_signal(s).await?;
            n += 1;
        }
    }
    report.add("signals", n);

    // ---- portfolio ----
    let positions: Vec<Position> = read_json(&legacy.join("portfolio/positions.json"))?;
    for p in &positions {
        repo.upsert_position(p).await?;
    }
    report.add("positions", positions.len());

    if let Some(equity) =
        read_json_opt::<Vec<DailyEquitySnapshot>>(&legacy.join("portfolio/daily-equity.json"))?
    {
        for s in &equity {
            repo.upsert_daily_equity(s).await?;
        }
        report.add("daily_equity", equity.len());
    }

    // ---- journal ----
    let trades: Vec<TradeRecord> = read_json(&legacy.join("journal/trades.json"))?;
    for t in &trades {
        repo.upsert_trade(t).await?;
    }
    report.add("trades", trades.len());

    let watch_logs: Vec<WatchLogEntry> = read_json(&legacy.join("journal/watch-logs.json"))?;
    for w in &watch_logs {
        repo.upsert_watch_log(w).await?;
    }
    report.add("watch_logs", watch_logs.len());

    let risk_events: Vec<RiskEvent> = read_json(&legacy.join("journal/risk-events.json"))?;
    for e in &risk_events {
        repo.upsert_risk_event(e).await?;
    }
    report.add("risk_events", risk_events.len());

    if let Some(reviews) =
        read_json_opt::<Vec<ReviewRecord>>(&legacy.join("journal/reviews.json"))?
    {
        for r in &reviews {
            repo.put_doc(DocKind::Review, &r.id, &r.created_at, r).await?;
        }
        report.add("reviews", reviews.len());
    }

    // ---- config ----
    let strategy: StrategyConfig = read_json(&legacy.join("config/strategy.json"))?;
    repo.put_doc(DocKind::StrategyConfig, SINGLETON, "", &strategy).await?;
    let runtime: RuntimeStatus = read_json(&legacy.join("config/runtime-status.json"))?;
    repo.put_doc(DocKind::RuntimeStatus, SINGLETON, "", &runtime).await?;
    let ai: AIConfig = read_json(&legacy.join("config/ai-config.json"))?;
    repo.put_doc(DocKind::AiConfig, SINGLETON, &ai.updated_at, &ai).await?;
    let mut n = 3;
    if let Some(blacklist) = read_json_opt::<Vec<String>>(&legacy.join("config/blacklist.json"))? {
        repo.put_doc(DocKind::Blacklist, SINGLETON, "", &blacklist).await?;
        n += 1;
    }
    if let Some(th) =
        read_json_opt::<ThresholdHistory>(&legacy.join("config/threshold-history.json"))?
    {
        repo.put_doc(DocKind::ThresholdHistory, SINGLETON, &th.updated_at, &th).await?;
        n += 1;
    }
    report.add("configs", n);

    // ---- experts ----
    let memory: ExpertMemoryStore = read_json(&legacy.join("experts/memory-store.json"))?;
    for (expert_id, mem) in &memory.memories {
        repo.put_doc(DocKind::ExpertMemory, expert_id, &mem.updated_at, mem).await?;
    }
    report.add("expert_memories", memory.memories.len());

    let mut n = 0;
    if let Some(perf) =
        read_json_opt::<ExpertPerformanceData>(&legacy.join("experts/expert-performance.json"))?
    {
        repo.put_doc(DocKind::ExpertPerformance, SINGLETON, &perf.updated_at, &perf).await?;
        n += 1;
    }
    if let Some(groups) =
        read_json_opt::<Vec<ModelGroupPerformance>>(&legacy.join("experts/model-groups.json"))?
    {
        repo.put_doc(DocKind::ModelGroups, SINGLETON, "", &groups).await?;
        n += 1;
    }
    if let Some(weights) =
        read_json_opt::<LearnedWeights>(&legacy.join("experts/weights.json"))?
    {
        repo.put_doc(DocKind::LearnedWeights, SINGLETON, &weights.updated_at, &weights).await?;
        n += 1;
    }
    report.add("expert_aggregates", n);

    // ---- data-agents ----
    let mut n = 0;
    for (date, path) in dated_files(&legacy.join("data-agents"), "fact-pool-") {
        let v: FactPool = read_json(&path)?;
        repo.put_doc(DocKind::FactPool, &date, &v.updated_at, &v).await?;
        n += 1;
    }
    report.add("fact_pools", n);

    let mut n = 0;
    for (date, path) in dated_files(&legacy.join("data-agents"), "llm-extraction-") {
        let v: LLMExtractionResult = read_json(&path)?;
        repo.put_doc(DocKind::LlmExtraction, &date, &v.extracted_at, &v).await?;
        n += 1;
    }
    report.add("llm_extractions", n);

    // ---- reports ----
    let mut n = 0;
    for (date, path) in dated_files(&legacy.join("reports/daily-runs"), "") {
        let v: DailyRunResult = read_json(&path)?;
        repo.put_doc(DocKind::DailyRun, &date, &v.generated_at, &v).await?;
        n += 1;
    }
    report.add("daily_runs", n);

    let mut n = 0;
    for (date, path) in dated_files(&legacy.join("reports"), "post-market-") {
        let v: PostMarketResult = read_json(&path)?;
        repo.put_doc(DocKind::PostMarket, &date, &v.generated_at, &v).await?;
        n += 1;
    }
    report.add("post_market", n);

    let notifications: Vec<AutoReportNotification> =
        read_json(&legacy.join("reports/notifications.json"))?;
    for r in &notifications {
        repo.put_doc(DocKind::Notification, &r.id, &r.generated_at, r).await?;
    }
    report.add("notifications", notifications.len());

    let mut n = 0;
    if let Some(reports) =
        read_json_opt::<Vec<MonthlyReport>>(&legacy.join("reports/monthly-reports.json"))?
    {
        for r in &reports {
            repo.put_doc(DocKind::MonthlyReport, &r.id, &r.generated_at, r).await?;
        }
        n = reports.len();
    }
    report.add("monthly_reports", n);

    for (kind, file) in [
        (DocKind::WeeklySummary, "reports/weekly-summary.json"),
        (DocKind::MonthlySummary, "reports/monthly-summary.json"),
    ] {
        if let Some(v) = read_json_opt::<serde_json::Value>(&legacy.join(file))? {
            // 汇总文件结构简单（Vec<…Summary>），直接透传 JSON 保真
            repo.put_doc(kind, SINGLETON, "", &v).await?;
        }
    }
    if let Some(dash) = read_json_opt::<PerformanceDashboard>(
        &legacy.join("reports/performance-dashboard.json"),
    )? {
        repo.put_doc(DocKind::PerformanceDashboard, SINGLETON, "", &dash).await?;
    }
    report.add("report_aggregates", 3);

    // ---- intraday ----
    let alerts: Vec<IntradayAlert> = read_json(&legacy.join("intraday/alerts.json"))?;
    for a in &alerts {
        repo.put_doc(DocKind::IntradayAlert, &a.id, &a.timestamp, a).await?;
    }
    report.add("intraday_alerts", alerts.len());

    // ---- cache（可再生数据，但导入后 M3 UI 立即有 K 线可画） ----
    let mut n = 0;
    for (code, path) in dated_files(&legacy.join("cache/histories"), "") {
        let v: HistoryCache = read_json(&path)?;
        for k in &v.items {
            repo.upsert_kline(&code, k).await?;
            n += 1;
        }
    }
    report.add("kline_points", n);

    if let Some(quotes) = read_json_opt::<QuoteCache>(&legacy.join("cache/quotes.json"))? {
        repo.put_doc(DocKind::QuoteCache, SINGLETON, &quotes.fetched_at, &quotes).await?;
    }
    if let Some(idx) =
        read_json_opt::<IndexHistoryCache>(&legacy.join("cache/index-history.json"))?
    {
        repo.put_doc(DocKind::IndexHistoryCache, SINGLETON, &idx.fetched_at, &idx).await?;
    }
    if let Some(pool) =
        read_json_opt::<Vec<WatchlistCandidate>>(&legacy.join("cache/stock-pool.json"))?
    {
        repo.put_doc(DocKind::StockPool, SINGLETON, "", &pool).await?;
        report.add("stock_pool", pool.len());
    }
    if let Some(all) =
        read_json_opt::<Vec<WatchlistCandidate>>(&legacy.join("cache/a-stock-all.json"))?
    {
        repo.put_doc(DocKind::AStockAll, SINGLETON, "", &all).await?;
        report.add("a_stock_all", all.len());
    }

    Ok(report)
}
