//! CLI 子命令（GUI 之外的运维入口）。

use std::path::PathBuf;

/// `hws import <老目录> [db路径]`
///
/// db 路径缺省为 `./data/hws.db`。
pub fn run_import(args: &[String]) -> anyhow::Result<()> {
    let legacy = args
        .first()
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("用法: hws import <老数据目录> [db路径]"))?;
    let db_path = args
        .get(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("data/hws.db"));

    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async {
        let pool = hws_store::open_db(&db_path).await?;
        let repo = hws_store::repo::Repo::new(pool);
        let report = hws_store::import::import_legacy_dir(&repo, &legacy).await?;
        println!("导入完成 → {}", db_path.display());
        for (label, count) in &report.entries {
            println!("  {label:<20} {count}");
        }
        println!("  合计 {} 条", report.total());
        anyhow::Ok(())
    })
}
