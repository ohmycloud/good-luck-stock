//! AKShare python3 子进程数据源（DataSource 的默认实现）。
//!
//! python 脚本内容逐字对照原 service.ts / trading-calendar.ts 的内嵌脚本。
//! 行情/K线不走 akshare——与原项目一致直连东财/腾讯 HTTP（见 eastmoney.rs）。

use std::time::Duration;

use async_trait::async_trait;
use chrono::NaiveDate;
use hws_core::types::{IndexHistoryItem, KlinePoint, Market, SpotQuote, WatchlistCandidate};
use serde::Deserialize;

use super::{eastmoney, DataSource};
use crate::python::run_python_json;

/// AKShare 子进程超时。原 data-agents.ts 为 60s，但实测
/// index_stock_cons_csindex（下载中证官网 excel）波动 14~48s，放宽到 120s。
const AKSHARE_TIMEOUT: Duration = Duration::from_secs(120);

pub struct AkshareSubprocess;

/// 中证500成分股原始行（AKShare 中文列名）。
#[derive(Deserialize)]
struct ConstituentRow {
    #[serde(rename = "成分券代码")]
    code: String,
    #[serde(rename = "成分券名称")]
    name: String,
    #[serde(rename = "交易所")]
    exchange: String,
    #[serde(rename = "行业名称", default)]
    industry_name: Option<String>,
}

#[derive(Deserialize)]
struct CodeNameRow {
    code: String,
    name: String,
}

fn candidate_from(code: String, name: String, exchange: String, industry: Option<String>) -> WatchlistCandidate {
    WatchlistCandidate {
        market: eastmoney::market_from_code(&code),
        code,
        name,
        exchange,
        industry_name: industry,
    }
}

fn exchange_label(market: Market) -> &'static str {
    match market {
        Market::Sh => "上海证券交易所",
        Market::Sz => "深圳证券交易所",
        Market::Bj => "北京证券交易所",
    }
}

#[async_trait]
impl DataSource for AkshareSubprocess {
    async fn fetch_csi500_constituents(&self) -> anyhow::Result<Vec<WatchlistCandidate>> {
        let rows: Vec<ConstituentRow> = run_python_json(
            r#"
import json
import akshare as ak

try:
    df = ak.index_stock_cons_csindex(symbol='000905')
    columns = [col for col in ['成分券代码', '成分券名称', '交易所', '行业名称'] if col in df.columns]
    rows = df[columns].to_dict(orient='records')
    print(json.dumps({'success': True, 'data': rows}, ensure_ascii=False))
except Exception as exc:
    print(json.dumps({'success': False, 'error': str(exc)}, ensure_ascii=False))
"#,
            AKSHARE_TIMEOUT,
        )
        .await?;
        anyhow::ensure!(rows.len() >= 400, "中证500成分股数量异常: {}", rows.len());
        Ok(rows
            .into_iter()
            .map(|r| candidate_from(r.code, r.name, r.exchange, r.industry_name))
            .collect())
    }

    async fn fetch_all_a_stocks(&self) -> anyhow::Result<Vec<WatchlistCandidate>> {
        let rows: Vec<CodeNameRow> = run_python_json(
            r#"
import json
import akshare as ak

try:
    df = ak.stock_info_a_code_name()
    rows = df[['code', 'name']].to_dict(orient='records')
    print(json.dumps({'success': True, 'data': rows}, ensure_ascii=False))
except Exception as exc:
    print(json.dumps({'success': False, 'error': str(exc)}, ensure_ascii=False))
"#,
            AKSHARE_TIMEOUT,
        )
        .await?;
        anyhow::ensure!(rows.len() >= 3000, "A股全市场代码数量异常: {}", rows.len());
        Ok(rows
            .into_iter()
            .map(|r| {
                let market = eastmoney::market_from_code(&r.code);
                candidate_from(r.code, r.name, exchange_label(market).to_string(), None)
            })
            .collect())
    }

    async fn fetch_spot_quotes(&self, codes: &[String]) -> anyhow::Result<Vec<SpotQuote>> {
        eastmoney::fetch_spot_quotes(codes).await
    }

    async fn fetch_kline(&self, code: &str, limit: u32) -> anyhow::Result<Vec<KlinePoint>> {
        eastmoney::fetch_kline(code, limit).await
    }

    async fn fetch_csi500_index_history(&self) -> anyhow::Result<Vec<IndexHistoryItem>> {
        eastmoney::fetch_csi500_index_history().await
    }

    async fn fetch_trade_dates(&self, year: i32) -> anyhow::Result<Vec<NaiveDate>> {
        let script = format!(
            r#"
import json, sys
try:
    import akshare as ak
    df = ak.tool_trade_date_hist_sina()
    dates = [str(d) for d in df['trade_date'] if str(d).startswith('{year}-')]
    print(json.dumps({{"success": True, "data": dates}}))
except Exception as e:
    print(json.dumps({{"success": False, "error": str(e)}}), file=sys.stderr)
    sys.exit(1)
"#
        );
        let dates: Vec<String> = run_python_json(&script, Duration::from_secs(30)).await?;
        if dates.len() < 200 {
            tracing::warn!("AKShare 返回 {year} 年交易日数量异常偏少（{}）", dates.len());
        }
        dates
            .iter()
            .map(|d| {
                NaiveDate::parse_from_str(d, "%Y-%m-%d")
                    .map_err(|e| anyhow::anyhow!("交易日解析失败 {d}: {e}"))
            })
            .collect()
    }
}
