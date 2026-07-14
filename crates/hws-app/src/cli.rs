//! CLI 子命令（GUI 之外的运维入口）。

use std::path::PathBuf;

use hws_engine::data::{akshare::AkshareSubprocess, DataSource};
use hws_store::documents::{DocKind, SINGLETON};
use hws_store::repo::Repo;

/// `hws import <老目录> [db路径]`
///
/// db 路径缺省为 `./data/hws.db`。
pub fn run_import(args: &[String]) -> anyhow::Result<()> {
    let legacy = args
        .first()
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("用法: hws import <老数据目录> [db路径]"))?;
    let db_path = db_path_from(args.get(1));

    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async {
        let repo = open_repo(&db_path).await?;
        let report = hws_store::import::import_legacy_dir(&repo, &legacy).await?;
        println!("导入完成 → {}", db_path.display());
        for (label, count) in &report.entries {
            println!("  {label:<20} {count}");
        }
        println!("  合计 {} 条", report.total());
        anyhow::Ok(())
    })
}

/// `hws fetch <quotes|kline|pool|index|calendar|probe> [参数…] [--db 路径]`
///
/// M2 验收入口：拉真实数据 → 落库 → 打印摘要。
pub fn run_fetch(args: &[String]) -> anyhow::Result<()> {
    let sub = args
        .first()
        .map(String::as_str)
        .ok_or_else(|| anyhow::anyhow!(FETCH_USAGE))?;
    let rest: Vec<&String> = args[1..].iter().filter(|a| !a.starts_with("--db=")).collect();
    let db_path = db_path_from(
        args.iter()
            .find_map(|a| a.strip_prefix("--db="))
            .map(String::from)
            .as_ref(),
    );

    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async {
        let repo = open_repo(&db_path).await?;
        let source = AkshareSubprocess;
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        match sub {
            "probe" => {
                let version = hws_engine::python::probe_akshare().await?;
                println!("akshare {version} 可用");
            }
            "pool" => {
                let pool = source.fetch_csi500_constituents().await?;
                repo.put_doc(DocKind::StockPool, SINGLETON, &now, &pool).await?;
                println!("中证500成分股 {} 只已落库", pool.len());
                for c in pool.iter().take(3) {
                    println!("  {} {} [{}]", c.code, c.name, c.industry_name.as_deref().unwrap_or("-"));
                }
            }
            "quotes" => {
                // 无参数时取库里股票池前 10 只做验收
                let codes: Vec<String> = if rest.is_empty() {
                    let pool: Option<Vec<hws_core::types::WatchlistCandidate>> =
                        repo.get_doc(DocKind::StockPool, SINGLETON).await?;
                    pool.map(|p| p.iter().take(10).map(|c| c.code.clone()).collect())
                        .unwrap_or_default()
                } else {
                    rest.iter().map(|s| s.to_string()).collect()
                };
                anyhow::ensure!(!codes.is_empty(), "无代码可查：先 hws fetch pool 或显式传代码");
                let quotes = source.fetch_spot_quotes(&codes).await?;
                let cache = hws_core::types::QuoteCache { fetched_at: now.clone(), quotes };
                repo.put_doc(DocKind::QuoteCache, SINGLETON, &now, &cache).await?;
                println!("实时行情 {} 条已落库（{}）", cache.quotes.len(), now);
                for q in cache.quotes.iter().take(5) {
                    println!("  {} {} {:.2} ({:+.2}%)", q.code, q.name, q.latest_price, q.change_percent);
                }
            }
            "kline" => {
                let code = rest
                    .first()
                    .ok_or_else(|| anyhow::anyhow!("用法: hws fetch kline <代码> [数量]"))?;
                let limit: u32 = rest.get(1).and_then(|s| s.parse().ok()).unwrap_or(90);
                let points = source.fetch_kline(code, limit).await?;
                for k in &points {
                    repo.upsert_kline(code, k).await?;
                }
                let last = points.last().unwrap();
                println!("{code} K线 {} 根已落库，最新 {} 收 {:.2}", points.len(), last.date, last.close);
            }
            "index" => {
                let items = source.fetch_csi500_index_history().await?;
                let cache = hws_core::types::IndexHistoryCache { fetched_at: now.clone(), items };
                repo.put_doc(DocKind::IndexHistoryCache, SINGLETON, &now, &cache).await?;
                let last = cache.items.last().unwrap();
                println!("中证500指数 {} 日已落库，最新 {} 收 {:.2}", cache.items.len(), last.date, last.close);
            }
            "calendar" => {
                let year: i32 = rest
                    .first()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or_else(|| chrono::Local::now().format("%Y").to_string().parse().unwrap());
                let dates = source.fetch_trade_dates(year).await?;
                // 与静态日历交叉校验（原 validateAndSyncCalendarOnStartup 的核心逻辑）
                let mut cal = hws_core::calendar::TradingCalendar::new();
                cal.load_online_year(year, dates.iter().copied());
                let diffs = cal.diff_online_vs_static(year);
                let doc = hws_core::calendar::OnlineCalendarCache {
                    year,
                    fetched_at: now.clone(),
                    source: "akshare:tool_trade_date_hist_sina".into(),
                    trade_dates: dates.iter().map(|d| d.to_string()).collect(),
                };
                repo.put_doc(DocKind::TradingCalendar, &year.to_string(), &now, &doc).await?;
                println!("{year} 年交易日历 {} 天已落库", dates.len());
                if diffs.is_empty() {
                    println!("  与静态数据一致 ✓");
                } else {
                    for (d, online, _) in &diffs {
                        println!("  [差异] {d}: 在线={}，静态数据可能过期！", if *online { "交易日" } else { "休市" });
                    }
                }
            }
            other => anyhow::bail!("未知子命令 {other}\n{FETCH_USAGE}"),
        }
        anyhow::Ok(())
    })
}

const FETCH_USAGE: &str = "用法: hws fetch <probe|pool|quotes|kline|index|calendar> [参数…] [--db=路径]";

fn db_path_from(arg: Option<&String>) -> PathBuf {
    arg.map(PathBuf::from).unwrap_or_else(|| PathBuf::from("data/hws.db"))
}

async fn open_repo(db_path: &PathBuf) -> anyhow::Result<Repo> {
    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let pool = hws_store::open_db(db_path).await?;
    Ok(Repo::new(pool))
}
