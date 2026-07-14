//! hws-engined：无头引擎守护进程（M8 生产形态）。
//!
//! 职责：调度器（08:05 盘前 / 09:31 自动执行 / 盘中轮询 / 16:00 盘后）+
//! 在线交易日历同步 + 心跳日志。GUI 通过共享数据库（HWS_DB_URL 指向同一 PG）
//! 观察状态、下达交易指令（M8 阶段 GUI 直接落库操作，指令流网络化留待后续）。
//!
//! 环境变量：
//! - `HWS_DB_URL`   数据库（默认 sqlite://data/hws.db?mode=rwc）
//! - `HWS_LLM_TOP`  盘前分析 LLM 投票的候选数（默认 0 = 规则 fallback）
//! - `RUST_LOG`     日志级别（默认 info）

use std::sync::Arc;

use hws_engine::trading::TradingContext;

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .init();

    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(run())
}

async fn run() -> anyhow::Result<()> {
    let db_url = hws_store::db_url_from_env();
    let backend = if db_url.starts_with("postgres") { "PostgreSQL" } else { "SQLite" };
    tracing::info!("hws-engined v{} 启动，后端 {backend}", hws_core::APP_VERSION);

    let pool = hws_store::open_db_url(&db_url).await?;
    let repo = Arc::new(hws_store::repo::Repo::new(pool));
    let source = Arc::new(hws_engine::data::akshare::AkshareSubprocess);

    // akshare 探测（失败只警告：行情/K线走 HTTP 直连不依赖它）
    match hws_engine::python::probe_akshare().await {
        Ok(version) => tracing::info!("akshare {version} 可用"),
        Err(e) => tracing::warn!("akshare 不可用（股票池/日历同步受限）: {e}"),
    }

    let ctx = Arc::new(TradingContext::new(repo, source.clone()));

    // 在线交易日历：启动同步当年 + 每日 05:00 重同步
    sync_calendar(&ctx, &source).await;
    let calendar_ctx = ctx.clone();
    let calendar_source = source.clone();
    tokio::spawn(async move {
        let mut last_sync_day = String::new();
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(600)).await;
            let beijing = chrono::Utc::now() + chrono::Duration::hours(8);
            let today = beijing.date_naive().to_string();
            if chrono::Timelike::hour(&beijing.time()) >= 5 && last_sync_day != today {
                last_sync_day = today;
                sync_calendar(&calendar_ctx, &calendar_source).await;
            }
        }
    });

    // 调度器（盘前/自动执行/盘中/盘后全时刻表）
    let scheduler = hws_engine::pipeline::spawn_scheduler(ctx.clone());

    // 心跳：每 10 分钟报一次存活与持仓概况
    let heartbeat_ctx = ctx.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(600)).await;
            match heartbeat_ctx.repo.all_positions().await {
                Ok(positions) => {
                    let exposure: f64 = positions.iter().map(|p| p.weight).sum();
                    tracing::info!(
                        "[心跳] 持仓 {} 只，总仓位 {:.0}%",
                        positions.len(),
                        exposure * 100.0
                    );
                }
                Err(e) => tracing::error!("[心跳] 数据库不可达: {e}"),
            }
        }
    });

    tracing::info!("调度器已启动，等待时刻表（Ctrl-C 退出）");
    tokio::signal::ctrl_c().await?;
    tracing::info!("收到退出信号，停止调度器");
    scheduler.abort();
    Ok(())
}

/// 拉取当年（12 月起含下一年）在线交易日历注入 TradingContext。
async fn sync_calendar(
    ctx: &TradingContext,
    source: &Arc<hws_engine::data::akshare::AkshareSubprocess>,
) {
    use hws_engine::data::DataSource;
    let beijing = chrono::Utc::now() + chrono::Duration::hours(8);
    let year = chrono::Datelike::year(&beijing.date_naive());
    let mut years = vec![year];
    if chrono::Datelike::month(&beijing.date_naive()) == 12 {
        years.push(year + 1);
    }
    for y in years {
        match source.fetch_trade_dates(y).await {
            Ok(dates) => {
                let count = dates.len();
                ctx.calendar.write().unwrap().load_online_year(y, dates);
                tracing::info!("[日历] {y} 年在线交易日历已同步（{count} 天）");
            }
            Err(e) => tracing::warn!("[日历] {y} 年同步失败，降级静态表: {e}"),
        }
    }
}
