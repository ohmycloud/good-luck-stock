//! 验收：快照加载能从 M1 导入的真实库里读出数据。
//! 需要 data/hws.db 存在（`hws import` 产物）；不存在则跳过。

#[path = "../src/state.rs"]
mod state;

#[tokio::test]
async fn snapshot_loads_real_data() {
    let db = std::path::Path::new("data/hws.db");
    // 测试运行目录是 crate 根，仓库根的 data/ 在上两级
    let db = if db.exists() {
        db.to_path_buf()
    } else {
        let alt = std::path::Path::new("../../data/hws.db");
        if !alt.exists() {
            eprintln!("data/hws.db 不存在，跳过");
            return;
        }
        alt.to_path_buf()
    };

    let pool = hws_store::open_db(&db).await.unwrap();
    let repo = hws_store::repo::Repo::new(pool);
    let snap = state::load_snapshot(&repo).await.unwrap();

    assert!(snap.loaded);
    assert!(!snap.stats.trade_date.is_empty(), "应有最新信号日");
    assert!(snap.stats.signal_count > 0, "最新交易日应有信号");
    assert!(!snap.signals.is_empty());
    // 信号按 final_score 降序
    for w in snap.signals.windows(2) {
        assert!(w[0].final_score >= w[1].final_score);
    }
    assert!(snap.stats.open_positions > 0, "导入数据有 3 个持仓");
    assert!(snap.stats.trade_count > 0);
    assert!(snap.market_state.is_some(), "最新交易日应有市场状态");

    // K 线加载（导入了 70000 根，随便取一个信号的代码）
    let code = snap.signals[0].code.clone();
    let kline = state::load_kline(&repo, &code).await.unwrap();
    assert!(!kline.is_empty(), "{code} 应有K线缓存");
    println!(
        "快照验收: {} 信号 {} · 持仓 {} · 交易 {} · 行情 {} · {code} K线 {} 根",
        snap.stats.trade_date,
        snap.stats.signal_count,
        snap.stats.open_positions,
        snap.stats.trade_count,
        snap.watch_rows.len(),
        kline.len(),
    );
}
