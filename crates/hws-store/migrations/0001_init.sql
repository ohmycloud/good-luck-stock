-- M1 初始 schema。
-- 约定：只使用 SQLite/PostgreSQL 兼容子集（TEXT/BIGINT/DOUBLE PRECISION/BOOLEAN，
-- 无 AUTOINCREMENT、无方言函数）；ID 均为业务层生成的字符串。
--
-- 设计：高频查询字段提升为列（可索引），完整领域对象存 payload（JSON 文本）。
-- 读路径始终反序列化 payload，列只用于 WHERE/ORDER BY——保证与老数据逐字段一致。

CREATE TABLE IF NOT EXISTS signals (
    id              TEXT PRIMARY KEY,
    trade_date      TEXT NOT NULL,
    code            TEXT NOT NULL,
    action          TEXT NOT NULL,
    final_score     DOUBLE PRECISION NOT NULL,
    decision_source TEXT NOT NULL,
    payload         TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_signals_trade_date ON signals (trade_date);
CREATE INDEX IF NOT EXISTS idx_signals_code ON signals (code, trade_date);

CREATE TABLE IF NOT EXISTS positions (
    id      TEXT PRIMARY KEY,
    code    TEXT NOT NULL,
    payload TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS trades (
    id          TEXT PRIMARY KEY,
    trade_date  TEXT NOT NULL,
    code        TEXT NOT NULL,
    action      TEXT NOT NULL,
    pnl_percent DOUBLE PRECISION,
    payload     TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_trades_trade_date ON trades (trade_date);
CREATE INDEX IF NOT EXISTS idx_trades_code ON trades (code, trade_date);

CREATE TABLE IF NOT EXISTS watch_logs (
    id         TEXT PRIMARY KEY,
    trade_date TEXT NOT NULL,
    payload    TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_watch_logs_trade_date ON watch_logs (trade_date);

CREATE TABLE IF NOT EXISTS risk_events (
    id         TEXT PRIMARY KEY,
    event_time TEXT NOT NULL,
    event_type TEXT NOT NULL,
    payload    TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_risk_events_time ON risk_events (event_time);

CREATE TABLE IF NOT EXISTS kline_points (
    code     TEXT NOT NULL,
    date     TEXT NOT NULL,
    open     DOUBLE PRECISION NOT NULL,
    close    DOUBLE PRECISION NOT NULL,
    high     DOUBLE PRECISION NOT NULL,
    low      DOUBLE PRECISION NOT NULL,
    volume   DOUBLE PRECISION NOT NULL,
    payload  TEXT NOT NULL,
    PRIMARY KEY (code, date)
);

CREATE TABLE IF NOT EXISTS daily_equity (
    date    TEXT PRIMARY KEY,
    payload TEXT NOT NULL
);

-- 低频/整文档数据统一放 documents：市场状态、FactPool、LLM 提取、
-- 每日运行结果、盘后结果、专家记忆、专家表现、模型组、通知、月报、
-- 复盘记录、盘中告警、运行状态、缓存元信息等。
-- kind = 文档类型（如 'market_state'），key = 业务键（如交易日、expertId、id）。
CREATE TABLE IF NOT EXISTS documents (
    kind       TEXT NOT NULL,
    key        TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    payload    TEXT NOT NULL,
    PRIMARY KEY (kind, key)
);
CREATE INDEX IF NOT EXISTS idx_documents_kind ON documents (kind, updated_at);
