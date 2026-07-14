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


/// `hws analyze [--db=路径] [--with-llm] [--model=模型名] [--top=N]`
///
/// M4 验收：完整评分链（默认专家=规则 fallback）。
/// M5 验收：`--with-llm` 时对 TOP N（默认 3）候选跑 45 专家 LLM 投票；
/// ai-config 未给专家分配模型时，用 `--model` 临时分配给全部 LLM 专家。
pub fn run_analyze(args: &[String]) -> anyhow::Result<()> {
    let with_llm = args.iter().any(|a| a == "--with-llm");
    let model_override = args.iter().find_map(|a| a.strip_prefix("--model=")).map(String::from);
    let llm_top: usize = args
        .iter()
        .find_map(|a| a.strip_prefix("--top="))
        .and_then(|s| s.parse().ok())
        .unwrap_or(3);
    let db_path = db_path_from(
        args.iter()
            .find_map(|a| a.strip_prefix("--db="))
            .map(String::from)
            .as_ref(),
    );
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async {
        let repo = open_repo(&db_path).await?;

        // 输入：股票池 + 行情缓存 + 指数历史 + K线 + 策略配置
        let stock_pool: Vec<hws_core::types::WatchlistCandidate> = repo
            .get_doc(DocKind::StockPool, SINGLETON)
            .await?
            .ok_or_else(|| anyhow::anyhow!("无股票池，先 hws fetch pool"))?;
        let quote_cache: hws_core::types::QuoteCache = repo
            .get_doc(DocKind::QuoteCache, SINGLETON)
            .await?
            .ok_or_else(|| anyhow::anyhow!("无行情缓存，先 hws fetch quotes"))?;
        let index_history: Option<hws_core::types::IndexHistoryCache> =
            repo.get_doc(DocKind::IndexHistoryCache, SINGLETON).await?;
        let config: hws_core::types::StrategyConfig = repo
            .get_doc(DocKind::StrategyConfig, SINGLETON)
            .await?
            .ok_or_else(|| anyhow::anyhow!("无策略配置（hws import 导入）"))?;

        let quotes: std::collections::HashMap<String, hws_core::types::SpotQuote> = quote_cache
            .quotes
            .iter()
            .map(|q| (q.code.clone(), q.clone()))
            .collect();

        // K 线（只取行情缓存覆盖的股票）
        let mut history_map = std::collections::HashMap::new();
        for code in quotes.keys() {
            let history = repo.kline_history(code, 250).await?;
            if history.len() >= 20 {
                history_map.insert(code.clone(), history);
            }
        }
        anyhow::ensure!(!history_map.is_empty(), "无K线数据，先 hws fetch kline <code>");

        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let now_iso = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        // 市场状态
        let stock_returns: Vec<f64> = stock_pool
            .iter()
            .filter_map(|c| quotes.get(&c.code))
            .map(|q| q.change_percent)
            .collect();
        let market_state = hws_core::market::build_market_state(
            &today,
            &stock_returns,
            index_history.as_ref().map(|c| c.items.as_slice()).unwrap_or(&[]),
            hws_core::market::SocialSentimentInput::default(),
        );
        let regime = hws_core::market::market_regime(&market_state);
        println!(
            "市场状态: {:?}/{:?}/{:?} 体制={:?} 中证500 20日 {:+.2}% 上涨占比 {:.0}%",
            market_state.trend, market_state.volatility, market_state.sentiment, regime,
            market_state.csi500_return20d, market_state.rising_ratio * 100.0,
        );

        // 快照 + 横截面排名
        let strength_map = hws_core::scoring::build_industry_strength_map(&stock_pool, &quotes);
        let trend_map =
            hws_core::scoring::build_industry_trend_map(&stock_pool, &quotes, &history_map);
        let mut snapshots: Vec<hws_core::types::StockSnapshot> = stock_pool
            .iter()
            .filter_map(|c| {
                let quote = quotes.get(&c.code)?;
                let history = history_map.get(&c.code)?;
                Some(hws_core::scoring::build_snapshot(
                    c, quote, history, &config,
                    Some(&strength_map), Some(&trend_map),
                ))
            })
            .collect();
        hws_core::scoring::apply_cross_sectional_momentum_ranks(&mut snapshots);
        println!("候选快照: {} 只（行情∩K线）", snapshots.len());

        // LLM 专家投票（--with-llm 时对预筛 TOP N 跑，其余规则 fallback）
        let mut expert_scores: std::collections::HashMap<String, hws_core::types::ExpertScore> =
            Default::default();
        if with_llm {
            let mut ai_config: hws_core::types::AIConfig = repo
                .get_doc(DocKind::AiConfig, SINGLETON)
                .await?
                .ok_or_else(|| anyhow::anyhow!("无 AI 配置（config/ai-config.json 未导入）"))?;
            // 临时模型分配：ai-config 未配置专家模型时用 --model 补齐
            if let Some(model) = &model_override {
                for provider in &mut ai_config.providers {
                    if provider.enabled && !provider.models.contains(model) {
                        provider.models.push(model.clone());
                    }
                }
                let provider = ai_config
                    .providers
                    .iter()
                    .find(|p| p.enabled && !p.api_key.is_empty())
                    .ok_or_else(|| anyhow::anyhow!("无启用的 provider"))?;
                let model_ref = hws_core::types::AIModelRef {
                    provider_id: provider.id.clone(),
                    provider_name: provider.name.clone(),
                    model_id: model.clone(),
                    display_name: format!("{model} ({})", provider.name),
                };
                for expert in &mut ai_config.experts {
                    if expert.layer != hws_core::types::ExpertLayer::RuleFunctions
                        && expert.assigned_model.is_none()
                    {
                        expert.assigned_model = Some(model_ref.clone());
                    }
                }
            }
            let has_assigned = ai_config.experts.iter().any(|e| e.assigned_model.is_some());
            anyhow::ensure!(
                has_assigned,
                "专家均未分配模型：加 --model=<模型名>（如 --model=deepseek-chat）"
            );

            // 预筛：候选池分 TOP N 跑 LLM
            let mut ranked: Vec<(&hws_core::types::StockSnapshot, f64)> = snapshots
                .iter()
                .map(|s| (s, hws_core::scoring::build_candidate_pool_score(s)))
                .collect();
            ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
            let targets: Vec<&hws_core::types::StockSnapshot> =
                ranked.iter().take(llm_top).map(|(s, _)| *s).collect();
            println!(
                "\nLLM 投票: {} 只候选（预筛 TOP {llm_top}），provider={}",
                targets.len(),
                ai_config
                    .providers
                    .iter()
                    .filter(|p| p.enabled)
                    .map(|p| p.name.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            );
            for s in targets {
                let start = std::time::Instant::now();
                let result =
                    hws_engine::llm::voting::run_expert_voting(hws_engine::llm::voting::VotingInputs {
                        snapshot: s,
                        market_state: &market_state,
                        ai_config: &ai_config,
                        expert_weights: None,
                        profiles: None,
                        fact_pool_summary: None,
                        memory_store: None,
                        history: history_map.get(&s.code).map(Vec::as_slice),
                        fact_pool: None,
                        fundamentals: None,
                    })
                    .await;
                println!(
                    "  {} {}: score={:.1} consensus={:.2} {}↑{}↓{}− LLM成功={} 规则降级={} 模拟={} 耗时{:.0}s",
                    s.code,
                    s.name,
                    result.score.score,
                    result.score.consensus,
                    result.score.bullish_count,
                    result.score.bearish_count,
                    result.score.neutral_count,
                    result.score.llm_success_count,
                    result.score.rule_fallback_count.unwrap_or(0),
                    result.score.is_simulated,
                    start.elapsed().as_secs_f64(),
                );
                expert_scores.insert(s.code.clone(), result.score);
            }
        }

        // 信号（有 LLM 结果的用真实专家分，其余规则 fallback）
        let mut signals: Vec<hws_core::types::Signal> = snapshots
            .iter()
            .map(|s| {
                hws_core::fusion::build_signal(hws_core::fusion::SignalInputs {
                    snapshot: s,
                    market_state: &market_state,
                    config: &config,
                    expert: expert_scores.get(&s.code).cloned(),
                    learned_weights: None,
                    history: history_map.get(&s.code).map(Vec::as_slice),
                    event_veto: None,
                    trades: None,
                    trade_date: &today,
                    created_at: &now_iso,
                })
            })
            .collect();
        signals.sort_by(|a, b| b.final_score.total_cmp(&a.final_score));

        println!("\nTOP 10 信号:");
        for s in signals.iter().take(10) {
            println!(
                "  {:?}\t{} {}\t综合 {:.1}\t技术 {:.1}\t量化 {:.1}\t{}",
                s.action, s.code, s.name, s.final_score,
                s.technical.total, s.quant.total,
                s.watch_reasons.first().map(String::as_str).unwrap_or("-"),
            );
        }
        anyhow::Ok(())
    })
}


/// `hws daily [--llm-top=N] [--db=路径]`
///
/// M6 验收：完整盘前分析编排（真实数据源），产出信号落库。
pub fn run_daily(args: &[String]) -> anyhow::Result<()> {
    let db_path = db_path_from(
        args.iter().find_map(|a| a.strip_prefix("--db=")).map(String::from).as_ref(),
    );
    let llm_top: usize = args
        .iter()
        .find_map(|a| a.strip_prefix("--llm-top="))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async {
        let repo = std::sync::Arc::new(open_repo(&db_path).await?);
        let source = std::sync::Arc::new(hws_engine::data::akshare::AkshareSubprocess);
        let ctx = hws_engine::trading::TradingContext::new(repo.clone(), source);
        let options = hws_engine::pipeline::DailyRunOptions { llm_top, ..Default::default() };
        let summary = hws_engine::pipeline::run_daily_analysis(&ctx, &options).await?;
        println!(
            "盘前分析完成: {} 股票池={} 候选={} 信号={}（买入 {}）LLM投票={}",
            summary.trade_date,
            summary.stock_pool_size,
            summary.candidate_pool_size,
            summary.signal_count,
            summary.buy_count,
            summary.llm_voted,
        );
        // TOP 10 打印
        let signals = repo.signals_by_date(&summary.trade_date).await?;
        for s in signals.iter().take(10) {
            println!(
                "  {:?}\t{} {}\t综合 {:.1}\t{}",
                s.action,
                s.code,
                s.name,
                s.final_score,
                s.watch_reasons.first().map(String::as_str).unwrap_or("-"),
            );
        }
        anyhow::Ok(())
    })
}

/// `hws compare <TS版signals.json> [--db=路径]`
///
/// M6 终极对照：读取 TS 版当日 signals 文件，与库里 Rust 版同日信号逐项比对
/// snapshot 指标/technical/quant/composite/action。
pub fn run_compare(args: &[String]) -> anyhow::Result<()> {
    let ts_file = args
        .first()
        .filter(|a| !a.starts_with("--"))
        .ok_or_else(|| anyhow::anyhow!("用法: hws compare <TS版signals.json> [--db=路径]"))?;
    let db_path = db_path_from(
        args.iter().find_map(|a| a.strip_prefix("--db=")).map(String::from).as_ref(),
    );
    let raw = std::fs::read_to_string(ts_file)?;
    let ts_signals: Vec<hws_core::types::Signal> = serde_json::from_str(&raw)?;
    anyhow::ensure!(!ts_signals.is_empty(), "TS 信号文件为空");
    let trade_date = ts_signals[0].trade_date.clone();

    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async {
        let repo = open_repo(&db_path).await?;
        let rust_signals = repo.signals_by_date(&trade_date).await?;
        anyhow::ensure!(
            !rust_signals.is_empty(),
            "库中无 {trade_date} 的 Rust 信号，先跑 hws daily"
        );
        let rust_map: std::collections::HashMap<&str, &hws_core::types::Signal> =
            rust_signals.iter().map(|s| (s.code.as_str(), s)).collect();

        println!("终极对照 {trade_date}: TS={} Rust={}", ts_signals.len(), rust_signals.len());
        let mut matched = 0;
        let mut snapshot_diff = 0;
        let mut score_diff = 0;
        for ts in &ts_signals {
            let Some(rust) = rust_map.get(ts.code.as_str()) else { continue };
            matched += 1;
            // 快照关键指标（两边独立采集行情，容差放宽到 1%——盘前静态数据应一致）
            let s1 = &ts.snapshot;
            let s2 = &rust.snapshot;
            let close_enough = |a: f64, b: f64| -> bool {
                if a == 0.0 && b == 0.0 { return true }
                ((a - b) / a.abs().max(1e-9)).abs() < 0.01
            };
            let snapshot_ok = close_enough(s1.return20d, s2.return20d)
                && close_enough(s1.moving_average20, s2.moving_average20)
                && s1.rsi14.zip(s2.rsi14).is_none_or(|(a, b)| close_enough(a, b));
            if !snapshot_ok {
                snapshot_diff += 1;
                if snapshot_diff <= 5 {
                    println!(
                        "  [快照差异] {}: r20 {}vs{} ma20 {}vs{} rsi {:?}vs{:?}",
                        ts.code, s1.return20d, s2.return20d,
                        s1.moving_average20, s2.moving_average20, s1.rsi14, s2.rsi14,
                    );
                }
            }
            if (ts.technical.total - rust.technical.total).abs() > 1.0
                || (ts.quant.total - rust.quant.total).abs() > 1.0
            {
                score_diff += 1;
                if score_diff <= 5 {
                    println!(
                        "  [评分差异] {}: technical {}vs{} quant {}vs{}",
                        ts.code, ts.technical.total, rust.technical.total,
                        ts.quant.total, rust.quant.total,
                    );
                }
            }
        }
        println!(
            "结果: 交集 {matched} 只，快照差异 {snapshot_diff}，评分差异 {score_diff}\n\
             （注意：两边行情抓取时刻不同会引入固有差异，盘前静态窗口对照最准）"
        );
        anyhow::Ok(())
    })
}


/// `hws postmarket [--force-reports] [--db=路径]`
///
/// M7 验收：盘后分析全链（收盘结算/持仓重评/记忆/权益/周报月报）。
pub fn run_postmarket(args: &[String]) -> anyhow::Result<()> {
    let db_path = db_path_from(
        args.iter().find_map(|a| a.strip_prefix("--db=")).map(String::from).as_ref(),
    );
    let force_reports = args.iter().any(|a| a == "--force-reports");
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async {
        let repo = std::sync::Arc::new(open_repo(&db_path).await?);
        let source = std::sync::Arc::new(hws_engine::data::akshare::AkshareSubprocess);
        let ctx = hws_engine::trading::TradingContext::new(repo.clone(), source);
        let summary = hws_engine::postmarket::run_post_market(&ctx, None, force_reports).await?;
        println!(
            "盘后分析完成: {} 结算记忆={} 压缩专家={} 持仓刷新={} 周报={} 月报={}",
            summary.trade_date,
            summary.settled_entries,
            summary.compressed_experts,
            summary.positions_refreshed,
            summary.weekly_report,
            summary.monthly_report,
        );
        anyhow::Ok(())
    })
}

const FETCH_USAGE: &str = "用法: hws fetch <probe|pool|quotes|kline|index|calendar> [参数…] [--db=路径]";

fn db_path_from(arg: Option<&String>) -> PathBuf {
    arg.map(PathBuf::from).unwrap_or_else(|| PathBuf::from("data/hws.db"))
}

async fn open_repo(db_path: &PathBuf) -> anyhow::Result<Repo> {
    // HWS_DB_URL 优先（生产模式连远程 PG）；否则本地 SQLite 文件
    let pool = if let Ok(url) = std::env::var("HWS_DB_URL") {
        hws_store::open_db_url(&url).await?
    } else {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        hws_store::open_db(db_path).await?
    };
    Ok(Repo::new(pool))
}
