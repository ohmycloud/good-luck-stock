//! Repository：所有 SQL 收口于此。
//!
//! 每类实体一组方法；documents 表提供泛型 get/put/list。
//! payload 是唯一事实来源，列仅用于过滤排序。

use hws_core::types::*;
use serde::de::DeserializeOwned;
use serde::Serialize;
use sqlx::SqlitePool;

use crate::documents::DocKind;

pub struct Repo {
    pool: SqlitePool,
}

impl Repo {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    // ---------- signals ----------

    pub async fn upsert_signal(&self, s: &Signal) -> anyhow::Result<()> {
        let payload = serde_json::to_string(s)?;
        let action = serde_json::to_value(s.action)?;
        let source = serde_json::to_value(s.decision_source)?;
        sqlx::query(
            "INSERT INTO signals (id, trade_date, code, action, final_score, decision_source, payload)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT (id) DO UPDATE SET trade_date = $2, code = $3, action = $4,
               final_score = $5, decision_source = $6, payload = $7",
        )
        .bind(&s.id)
        .bind(&s.trade_date)
        .bind(&s.code)
        .bind(action.as_str().unwrap())
        .bind(s.final_score)
        .bind(source.as_str().unwrap())
        .bind(&payload)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn signals_by_date(&self, trade_date: &str) -> anyhow::Result<Vec<Signal>> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT payload FROM signals WHERE trade_date = $1 ORDER BY final_score DESC",
        )
        .bind(trade_date)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(|(p,)| Ok(serde_json::from_str(p)?)).collect()
    }

    pub async fn signal_dates(&self) -> anyhow::Result<Vec<String>> {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT DISTINCT trade_date FROM signals ORDER BY trade_date DESC")
                .fetch_all(&self.pool)
                .await?;
        Ok(rows.into_iter().map(|(d,)| d).collect())
    }

    // ---------- positions ----------

    pub async fn upsert_position(&self, p: &Position) -> anyhow::Result<()> {
        let payload = serde_json::to_string(p)?;
        sqlx::query(
            "INSERT INTO positions (id, code, payload) VALUES ($1, $2, $3)
             ON CONFLICT (id) DO UPDATE SET code = $2, payload = $3",
        )
        .bind(&p.id)
        .bind(&p.code)
        .bind(&payload)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn all_positions(&self) -> anyhow::Result<Vec<Position>> {
        let rows: Vec<(String,)> = sqlx::query_as("SELECT payload FROM positions ORDER BY id")
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(|(p,)| Ok(serde_json::from_str(p)?)).collect()
    }

    pub async fn delete_position(&self, id: &str) -> anyhow::Result<()> {
        sqlx::query("DELETE FROM positions WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ---------- trades ----------

    pub async fn upsert_trade(&self, t: &TradeRecord) -> anyhow::Result<()> {
        let payload = serde_json::to_string(t)?;
        let action = serde_json::to_value(t.action)?;
        sqlx::query(
            "INSERT INTO trades (id, trade_date, code, action, pnl_percent, payload)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (id) DO UPDATE SET trade_date = $2, code = $3, action = $4,
               pnl_percent = $5, payload = $6",
        )
        .bind(&t.id)
        .bind(&t.trade_date)
        .bind(&t.code)
        .bind(action.as_str().unwrap())
        .bind(t.pnl_percent)
        .bind(&payload)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn all_trades(&self) -> anyhow::Result<Vec<TradeRecord>> {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT payload FROM trades ORDER BY trade_date, id")
                .fetch_all(&self.pool)
                .await?;
        rows.iter().map(|(p,)| Ok(serde_json::from_str(p)?)).collect()
    }

    // ---------- watch_logs ----------

    pub async fn upsert_watch_log(&self, w: &WatchLogEntry) -> anyhow::Result<()> {
        let payload = serde_json::to_string(w)?;
        sqlx::query(
            "INSERT INTO watch_logs (id, trade_date, payload) VALUES ($1, $2, $3)
             ON CONFLICT (id) DO UPDATE SET trade_date = $2, payload = $3",
        )
        .bind(&w.id)
        .bind(&w.trade_date)
        .bind(&payload)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn all_watch_logs(&self) -> anyhow::Result<Vec<WatchLogEntry>> {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT payload FROM watch_logs ORDER BY trade_date, id")
                .fetch_all(&self.pool)
                .await?;
        rows.iter().map(|(p,)| Ok(serde_json::from_str(p)?)).collect()
    }

    // ---------- risk_events ----------

    pub async fn upsert_risk_event(&self, e: &RiskEvent) -> anyhow::Result<()> {
        let payload = serde_json::to_string(e)?;
        let event_type = serde_json::to_value(e.event_type)?;
        sqlx::query(
            "INSERT INTO risk_events (id, event_time, event_type, payload) VALUES ($1, $2, $3, $4)
             ON CONFLICT (id) DO UPDATE SET event_time = $2, event_type = $3, payload = $4",
        )
        .bind(&e.id)
        .bind(&e.timestamp)
        .bind(event_type.as_str().unwrap())
        .bind(&payload)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn all_risk_events(&self) -> anyhow::Result<Vec<RiskEvent>> {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT payload FROM risk_events ORDER BY event_time")
                .fetch_all(&self.pool)
                .await?;
        rows.iter().map(|(p,)| Ok(serde_json::from_str(p)?)).collect()
    }

    // ---------- kline ----------

    pub async fn upsert_kline(&self, code: &str, k: &KlinePoint) -> anyhow::Result<()> {
        let payload = serde_json::to_string(k)?;
        sqlx::query(
            "INSERT INTO kline_points (code, date, open, close, high, low, volume, payload)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (code, date) DO UPDATE SET open = $3, close = $4, high = $5,
               low = $6, volume = $7, payload = $8",
        )
        .bind(code)
        .bind(&k.date)
        .bind(k.open)
        .bind(k.close)
        .bind(k.high)
        .bind(k.low)
        .bind(k.volume)
        .bind(&payload)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn kline_history(&self, code: &str, limit: i64) -> anyhow::Result<Vec<KlinePoint>> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT payload FROM (
                SELECT payload, date FROM kline_points WHERE code = $1
                ORDER BY date DESC LIMIT $2
             ) sub ORDER BY date ASC",
        )
        .bind(code)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(|(p,)| Ok(serde_json::from_str(p)?)).collect()
    }

    // ---------- daily_equity ----------

    pub async fn upsert_daily_equity(&self, s: &DailyEquitySnapshot) -> anyhow::Result<()> {
        let payload = serde_json::to_string(s)?;
        sqlx::query(
            "INSERT INTO daily_equity (date, payload) VALUES ($1, $2)
             ON CONFLICT (date) DO UPDATE SET payload = $2",
        )
        .bind(&s.date)
        .bind(&payload)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn all_daily_equity(&self) -> anyhow::Result<Vec<DailyEquitySnapshot>> {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT payload FROM daily_equity ORDER BY date")
                .fetch_all(&self.pool)
                .await?;
        rows.iter().map(|(p,)| Ok(serde_json::from_str(p)?)).collect()
    }

    // ---------- documents（泛型） ----------

    pub async fn put_doc<T: Serialize>(
        &self,
        kind: DocKind,
        key: &str,
        updated_at: &str,
        value: &T,
    ) -> anyhow::Result<()> {
        let payload = serde_json::to_string(value)?;
        sqlx::query(
            "INSERT INTO documents (kind, key, updated_at, payload) VALUES ($1, $2, $3, $4)
             ON CONFLICT (kind, key) DO UPDATE SET updated_at = $3, payload = $4",
        )
        .bind(kind.as_str())
        .bind(key)
        .bind(updated_at)
        .bind(&payload)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_doc<T: DeserializeOwned>(
        &self,
        kind: DocKind,
        key: &str,
    ) -> anyhow::Result<Option<T>> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT payload FROM documents WHERE kind = $1 AND key = $2")
                .bind(kind.as_str())
                .bind(key)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|(p,)| serde_json::from_str(&p)).transpose()?)
    }

    /// 按 key 升序列出某 kind 的全部文档。
    pub async fn list_docs<T: DeserializeOwned>(&self, kind: DocKind) -> anyhow::Result<Vec<(String, T)>> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT key, payload FROM documents WHERE kind = $1 ORDER BY key")
                .bind(kind.as_str())
                .fetch_all(&self.pool)
                .await?;
        rows.into_iter()
            .map(|(k, p)| Ok((k, serde_json::from_str(&p)?)))
            .collect()
    }

    pub async fn list_doc_keys(&self, kind: DocKind) -> anyhow::Result<Vec<String>> {
        let rows: Vec<(String,)> =
            sqlx::query_as("SELECT key FROM documents WHERE kind = $1 ORDER BY key")
                .bind(kind.as_str())
                .fetch_all(&self.pool)
                .await?;
        Ok(rows.into_iter().map(|(k,)| k).collect())
    }
}
