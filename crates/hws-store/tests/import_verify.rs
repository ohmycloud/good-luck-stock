//! 验收测试：导入真实老数据 → 从 SQLite 查询 → 与原 JSON 文件逐字段一致。
//!
//! `HWS_LEGACY_DIR` 指定数据目录（默认 `~/文档/AI炒股分析`），不存在则跳过。

use std::path::{Path, PathBuf};

use hws_core::types::*;
use hws_store::documents::{DocKind, SINGLETON};
use hws_store::import::import_legacy_dir;
use hws_store::repo::Repo;

fn legacy_dir() -> Option<PathBuf> {
    let dir = std::env::var("HWS_LEGACY_DIR").map(PathBuf::from).unwrap_or_else(|_| {
        let home = std::env::var("HOME").expect("HOME not set");
        Path::new(&home).join("文档").join("AI炒股分析")
    });
    dir.is_dir().then_some(dir)
}

fn json_of<T: serde::Serialize>(v: &T) -> serde_json::Value {
    serde_json::to_value(v).unwrap()
}

#[tokio::test]
async fn import_then_query_matches_source_files() {
    let Some(legacy) = legacy_dir() else {
        eprintln!("HWS_LEGACY_DIR 不存在，跳过");
        return;
    };

    let pool = hws_store::open_memory_db().await.unwrap();
    let repo = Repo::new(pool);
    let report = import_legacy_dir(&repo, &legacy).await.unwrap();

    println!("导入统计:");
    for (label, count) in &report.entries {
        println!("  {label}: {count}");
    }
    assert!(report.total() > 0, "什么都没导入");

    // --- 验证 1: positions 与原文件一致 ---
    let raw: Vec<Position> = serde_json::from_str(
        &std::fs::read_to_string(legacy.join("portfolio/positions.json")).unwrap(),
    )
    .unwrap();
    let mut from_db = repo.all_positions().await.unwrap();
    from_db.sort_by(|a, b| a.id.cmp(&b.id));
    let mut raw_sorted = raw;
    raw_sorted.sort_by(|a, b| a.id.cmp(&b.id));
    assert_eq!(json_of(&from_db), json_of(&raw_sorted), "positions 不一致");

    // --- 验证 2: trades 与原文件一致 ---
    let raw: Vec<TradeRecord> = serde_json::from_str(
        &std::fs::read_to_string(legacy.join("journal/trades.json")).unwrap(),
    )
    .unwrap();
    let from_db = repo.all_trades().await.unwrap();
    assert_eq!(from_db.len(), raw.len(), "trades 数量不一致");
    for t in &raw {
        let in_db = from_db.iter().find(|x| x.id == t.id).expect("trade 丢失");
        assert_eq!(json_of(&in_db), json_of(&t), "trade {} 不一致", t.id);
    }

    // --- 验证 3: 每个交易日的 signals 与原文件一致 ---
    for entry in std::fs::read_dir(legacy.join("signals")).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(date) = name.strip_suffix(".json") else { continue };
        let raw: Vec<Signal> =
            serde_json::from_str(&std::fs::read_to_string(entry.path()).unwrap()).unwrap();
        let from_db = repo.signals_by_date(date).await.unwrap();
        assert_eq!(from_db.len(), raw.len(), "{date} signals 数量不一致");
        for s in &raw {
            let in_db = from_db.iter().find(|x| x.id == s.id).expect("signal 丢失");
            assert_eq!(json_of(&in_db), json_of(&s), "signal {} 不一致", s.id);
        }
    }

    // --- 验证 4: 策略配置 ---
    let raw: StrategyConfig = serde_json::from_str(
        &std::fs::read_to_string(legacy.join("config/strategy.json")).unwrap(),
    )
    .unwrap();
    let from_db: StrategyConfig = repo
        .get_doc(DocKind::StrategyConfig, SINGLETON)
        .await
        .unwrap()
        .expect("strategy 未导入");
    assert_eq!(json_of(&from_db), json_of(&raw), "strategy 不一致");

    // --- 验证 5: 专家记忆逐个一致 ---
    let raw: ExpertMemoryStore = serde_json::from_str(
        &std::fs::read_to_string(legacy.join("experts/memory-store.json")).unwrap(),
    )
    .unwrap();
    for (expert_id, mem) in &raw.memories {
        let in_db: ExpertMemory = repo
            .get_doc(DocKind::ExpertMemory, expert_id)
            .await
            .unwrap()
            .unwrap_or_else(|| panic!("专家记忆丢失: {expert_id}"));
        assert_eq!(json_of(&in_db), json_of(&mem), "专家记忆 {expert_id} 不一致");
    }

    // --- 验证 6: K 线条数与原文件合计一致 ---
    let mut expected = 0usize;
    let hist_dir = legacy.join("cache/histories");
    if hist_dir.is_dir() {
        for entry in std::fs::read_dir(&hist_dir).unwrap().flatten() {
            let cache: HistoryCache =
                serde_json::from_str(&std::fs::read_to_string(entry.path()).unwrap()).unwrap();
            expected += cache.items.len();
            let name = entry.file_name().to_string_lossy().into_owned();
            let code = name.strip_suffix(".json").unwrap();
            let from_db = repo.kline_history(code, 10_000).await.unwrap();
            assert_eq!(from_db.len(), cache.items.len(), "{code} K线条数不一致");
        }
    }
    let (total,): (i64,) = sqlx::query_as("SELECT count(*) FROM kline_points")
        .fetch_one(repo.pool())
        .await
        .unwrap();
    assert_eq!(total as usize, expected, "kline 总数不一致");
}
