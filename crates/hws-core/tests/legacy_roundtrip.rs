//! Round-trip 真实老数据：解析 → 重新序列化 → 与原 JSON 逐字段比对。
//!
//! 任何「原文件有而重序列化后丢失/变形」的字段都会被揪出来，
//! 这是 M1 导入工具正确性的前置保证。
//!
//! 数据目录通过 `HWS_LEGACY_DIR` 环境变量指定，默认 `~/文档/AI炒股分析`；
//! 目录不存在时测试跳过（CI 环境无真实数据）。

use std::path::{Path, PathBuf};

use hws_core::types::*;
use serde::de::DeserializeOwned;
use serde::Serialize;

fn legacy_dir() -> Option<PathBuf> {
    let dir = std::env::var("HWS_LEGACY_DIR").map(PathBuf::from).unwrap_or_else(|_| {
        let home = std::env::var("HOME").expect("HOME not set");
        Path::new(&home).join("文档").join("AI炒股分析")
    });
    dir.is_dir().then_some(dir)
}

/// 深度比对：old 中的每个字段都必须在 new 中等值存在。
/// （new 允许多出 null 字段——serde 会把 TS 缺省的 Option 序列化为 null 或跳过。）
fn assert_subset(old: &serde_json::Value, new: &serde_json::Value, path: &str) {
    use serde_json::Value::*;
    match (old, new) {
        (Object(o), Object(n)) => {
            for (k, ov) in o {
                let p = format!("{path}.{k}");
                match n.get(k) {
                    Some(nv) => assert_subset(ov, nv, &p),
                    // 老数据显式 null 的字段，Rust 侧 skip 掉也算等价
                    None => assert!(ov.is_null(), "字段丢失: {p}（原值 {ov}）"),
                }
            }
        }
        (Array(o), Array(n)) => {
            assert_eq!(o.len(), n.len(), "数组长度不一致: {path}");
            for (i, (ov, nv)) in o.iter().zip(n).enumerate() {
                assert_subset(ov, nv, &format!("{path}[{i}]"));
            }
        }
        (Number(o), Number(n)) => {
            let (of, nf) = (o.as_f64().unwrap(), n.as_f64().unwrap());
            assert!(
                (of - nf).abs() < 1e-9,
                "数值不一致: {path}（{of} → {nf}）"
            );
        }
        _ => assert_eq!(old, new, "值不一致: {path}"),
    }
}

fn round_trip<T: DeserializeOwned + Serialize>(file: &Path) {
    let raw = std::fs::read_to_string(file).unwrap();
    let old: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let typed: T = serde_json::from_str(&raw)
        .unwrap_or_else(|e| panic!("解析失败 {}: {e}", file.display()));
    let new = serde_json::to_value(&typed).unwrap();
    assert_subset(&old, &new, file.file_name().unwrap().to_str().unwrap());
}

fn round_trip_glob<T: DeserializeOwned + Serialize>(dir: &Path, sub: &str, prefix: &str) -> usize {
    let mut count = 0;
    let target = dir.join(sub);
    let Ok(entries) = std::fs::read_dir(&target) else { return 0 };
    for entry in entries.flatten() {
        let p = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if p.extension().is_some_and(|e| e == "json") && name.starts_with(prefix) {
            round_trip::<T>(&p);
            count += 1;
        }
    }
    count
}

#[test]
fn market_states() {
    let Some(dir) = legacy_dir() else { return };
    let n = round_trip_glob::<MarketState>(&dir, "market", "");
    assert!(n > 0, "market/ 目录为空");
    println!("market: {n} 个文件 round-trip 通过");
}

#[test]
fn signals() {
    let Some(dir) = legacy_dir() else { return };
    let n = round_trip_glob::<Vec<Signal>>(&dir, "signals", "");
    assert!(n > 0, "signals/ 目录为空");
    println!("signals: {n} 个文件 round-trip 通过");
}

#[test]
fn fact_pools() {
    let Some(dir) = legacy_dir() else { return };
    let n = round_trip_glob::<FactPool>(&dir, "data-agents", "fact-pool-");
    assert!(n > 0, "data-agents/fact-pool-* 为空");
    let m = round_trip_glob::<LLMExtractionResult>(&dir, "data-agents", "llm-extraction-");
    println!("fact-pool: {n} + llm-extraction: {m} 个文件 round-trip 通过");
}

#[test]
fn portfolio_and_journal() {
    let Some(dir) = legacy_dir() else { return };
    round_trip::<Vec<Position>>(&dir.join("portfolio/positions.json"));
    round_trip::<Vec<TradeRecord>>(&dir.join("journal/trades.json"));
    round_trip::<Vec<WatchLogEntry>>(&dir.join("journal/watch-logs.json"));
    round_trip::<Vec<RiskEvent>>(&dir.join("journal/risk-events.json"));
    let equity = dir.join("portfolio/daily-equity.json");
    if equity.exists() {
        round_trip::<Vec<DailyEquitySnapshot>>(&equity);
    }
}

#[test]
fn configs() {
    let Some(dir) = legacy_dir() else { return };
    round_trip::<StrategyConfig>(&dir.join("config/strategy.json"));
    round_trip::<RuntimeStatus>(&dir.join("config/runtime-status.json"));
    round_trip::<AIConfig>(&dir.join("config/ai-config.json"));
}

#[test]
fn experts_and_memory() {
    let Some(dir) = legacy_dir() else { return };
    round_trip::<ExpertMemoryStore>(&dir.join("experts/memory-store.json"));
    let perf = dir.join("experts/expert-performance.json");
    if perf.exists() {
        round_trip::<ExpertPerformanceData>(&perf);
    }
    let groups = dir.join("experts/model-groups.json");
    if groups.exists() {
        round_trip::<Vec<ModelGroupPerformance>>(&groups);
    }
}

#[test]
fn intraday_and_reports() {
    let Some(dir) = legacy_dir() else { return };
    round_trip::<Vec<IntradayAlert>>(&dir.join("intraday/alerts.json"));
    round_trip::<Vec<AutoReportNotification>>(&dir.join("reports/notifications.json"));
    let n = round_trip_glob::<DailyRunResult>(&dir, "reports/daily-runs", "");
    println!("daily-runs: {n} 个文件 round-trip 通过");
}

#[test]
fn caches() {
    let Some(dir) = legacy_dir() else { return };
    round_trip::<QuoteCache>(&dir.join("cache/quotes.json"));
    round_trip::<IndexHistoryCache>(&dir.join("cache/index-history.json"));
    round_trip::<Vec<WatchlistCandidate>>(&dir.join("cache/stock-pool.json"));
    let n = round_trip_glob::<HistoryCache>(&dir, "cache/histories", "");
    println!("histories: {n} 个文件 round-trip 通过");
}
