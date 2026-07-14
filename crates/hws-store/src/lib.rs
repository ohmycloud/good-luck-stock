//! hws-store：sqlx repository 层。
//!
//! 约束（M8 拆分关口 1）：
//! - 所有 SQL 收口在本 crate，业务代码不直接写 SQL；
//! - SQL 只使用 SQLite/PG 兼容子集，M8 切 PG 时只换连接串与 migrations。
//!
//! 存储设计：高频查询字段提升为列，完整领域对象存 `payload`（JSON）。
//! 读路径始终反序列化 payload——保证读出的对象与写入（含老数据导入）逐字段一致。

pub mod documents;
pub mod import;
pub mod repo;

use std::path::Path;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;

pub use documents::DocKind;

/// 打开（或创建）数据库并跑 migrations。
pub async fn open_db(path: &Path) -> anyhow::Result<SqlitePool> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        // WAL：写入崩溃安全 + 读写并发（GUI 读、引擎写）
        .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
    let pool = SqlitePoolOptions::new().connect_with(options).await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

/// 内存库（测试用）。
pub async fn open_memory_db() -> anyhow::Result<SqlitePool> {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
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
}
