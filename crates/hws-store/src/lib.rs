//! hws-store：sqlx repository 层。
//!
//! 约束（M8 拆分关口 1）：
//! - 所有 SQL 收口在本 crate 的 repository 中，业务代码不直接写 SQL；
//! - SQL 只使用 SQLite / PostgreSQL 兼容子集（避免 `AUTOINCREMENT`、
//!   `datetime()` 等 SQLite 方言），M8 切 PG 时只换连接串与 migrations。
//!
//! M1 将建立 schema、migrations 与老 JSON 数据导入工具。

/// M0 占位：验证 sqlx/SQLite 编译链路的最小连接测试见 `tests`。
pub async fn open_memory_db() -> anyhow::Result<sqlx::SqlitePool> {
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .connect("sqlite::memory:")
        .await?;
    Ok(pool)
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn sqlite_pool_opens() {
        let pool = super::open_memory_db().await.unwrap();
        let row: (i64,) = sqlx::query_as("SELECT 1").fetch_one(&pool).await.unwrap();
        assert_eq!(row.0, 1);
    }
}
