//! hws-store：sqlx repository 层（SQLite / PostgreSQL 双后端）。
//!
//! 约束（M8 拆分关口 1，已兑现）：
//! - 所有 SQL 收口在本 crate，业务代码不直接写 SQL；
//! - SQL 只使用 SQLite/PG 兼容子集（$N 占位符、TEXT/DOUBLE PRECISION/BIGINT），
//!   同一份 migrations 两个后端直接跑。
//!
//! 后端选择：连接串驱动。`sqlite://…` 单机模式；`postgres://…` 生产模式
//! （engine 守护进程 + 远程 GUI 共库）。

pub mod documents;
pub mod import;
pub mod repo;

use std::path::Path;

use sqlx::any::AnyPoolOptions;
use sqlx::AnyPool;

pub use documents::DocKind;

fn install_drivers() {
    // 幂等：重复调用无害
    sqlx::any::install_default_drivers();
}

/// 按连接串打开数据库并跑 migrations。
/// `sqlite://data/hws.db?mode=rwc` 或 `postgres://user:pass@host/db`。
pub async fn open_db_url(url: &str) -> anyhow::Result<AnyPool> {
    install_drivers();
    let pool = AnyPoolOptions::new()
        .max_connections(8)
        .connect(url)
        .await
        .map_err(|e| anyhow::anyhow!("连接数据库失败（{url}）: {e}"))?;
    if url.starts_with("sqlite") {
        // WAL：写入崩溃安全 + 读写并发（GUI 读、引擎写）
        sqlx::raw_sql("PRAGMA journal_mode=WAL;").execute(&pool).await.ok();
    }
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

/// 单机模式便捷入口：本地 SQLite 文件。
pub async fn open_db(path: &Path) -> anyhow::Result<AnyPool> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    // URL 里的相对路径（尤其含 ..）解析不可靠，绝对化后再拼
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    open_db_url(&format!("sqlite://{}?mode=rwc", absolute.display())).await
}

/// 内存库（测试用）。
pub async fn open_memory_db() -> anyhow::Result<AnyPool> {
    install_drivers();
    let pool = AnyPoolOptions::new()
        .max_connections(1)
        // Any 驱动的 URL 解析要求 host 部分非空，"sqlite::memory:" 才是规范写法
        .connect("sqlite::memory:")
        .await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

/// 环境变量决定的数据库地址：`HWS_DB_URL` 优先，否则本地 `data/hws.db`。
pub fn db_url_from_env() -> String {
    std::env::var("HWS_DB_URL")
        .unwrap_or_else(|_| "sqlite://data/hws.db?mode=rwc".to_string())
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn migrations_apply() {
        let pool = super::open_memory_db().await.unwrap();
        let row: (i64,) =
            sqlx::query_as("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name IN ('signals','positions','trades','documents')")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(row.0, 4);
    }

    /// PG 冒烟：需要 HWS_TEST_PG_URL（如 postgres://localhost/hws_test），未设置则跳过。
    #[tokio::test]
    async fn postgres_smoke() {
        let Ok(url) = std::env::var("HWS_TEST_PG_URL") else {
            eprintln!("HWS_TEST_PG_URL 未设置，跳过 PG 冒烟");
            return;
        };
        let pool = super::open_db_url(&url).await.unwrap();
        let repo = crate::repo::Repo::new(pool);
        // 写读一个 document 验证占位符/类型兼容
        repo.put_doc(crate::DocKind::Blacklist, "singleton", "t1", &vec!["600000".to_string()])
            .await
            .unwrap();
        let read: Option<Vec<String>> =
            repo.get_doc(crate::DocKind::Blacklist, "singleton").await.unwrap();
        assert_eq!(read.unwrap(), vec!["600000".to_string()]);
    }
}
