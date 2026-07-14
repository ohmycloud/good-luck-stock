//! 东方财富/腾讯 HTTP 直连（实时行情 + K 线 + 指数历史）。
//!
//! 与原 service.ts 相同的接口与降级链：
//! - 行情：东财 push2 → 失败降级腾讯 qt.gtimg.cn
//! - K线：东财 push2his → 失败降级腾讯 ifzq.gtimg.cn
//! 解析逻辑逐字段对照原 TS 实现。

use hws_core::types::{IndexHistoryItem, KlinePoint, Market, SpotQuote};
use serde::Deserialize;

const EASTMONEY_UT: &str = "7eea3edcaed734bea9cbfc24409ed989";

pub fn market_from_code(code: &str) -> Market {
    if code.starts_with('6') {
        Market::Sh
    } else if code.starts_with('8') || code.starts_with('4') {
        Market::Bj
    } else {
        Market::Sz
    }
}

fn sec_id(code: &str) -> String {
    match market_from_code(code) {
        Market::Sh => format!("1.{code}"),
        _ => format!("0.{code}"),
    }
}

fn tencent_symbol(code: &str) -> String {
    match market_from_code(code) {
        Market::Sh => format!("sh{code}"),
        Market::Bj => format!("bj{code}"),
        Market::Sz => format!("sz{code}"),
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)")
        .build()
        .expect("reqwest client")
}

// ---------- 东财实时行情 ----------

#[derive(Deserialize)]
struct EmSpotResponse {
    data: Option<EmSpotData>,
}

#[derive(Deserialize)]
struct EmSpotData {
    diff: Vec<EmSpotItem>,
}

/// 东财字段码：f12=代码 f14=名称 f100=行业 f2=现价 f3=涨跌幅 f8=换手率
/// f15/f16/f17/f18=高/低/开/昨收 f20/f21=总市值/流通市值
#[derive(Deserialize)]
struct EmSpotItem {
    f12: String,
    f14: String,
    #[serde(default)]
    f100: Option<serde_json::Value>,
    #[serde(default)]
    f2: serde_json::Value,
    #[serde(default)]
    f3: serde_json::Value,
    #[serde(default)]
    f8: serde_json::Value,
    #[serde(default)]
    f15: serde_json::Value,
    #[serde(default)]
    f16: serde_json::Value,
    #[serde(default)]
    f17: serde_json::Value,
    #[serde(default)]
    f18: serde_json::Value,
    #[serde(default)]
    f20: serde_json::Value,
    #[serde(default)]
    f21: serde_json::Value,
}

/// 东财停牌股返回 "-" 字符串，safe_number 归零（与原 safeNumber 一致）。
fn safe_number(v: &serde_json::Value) -> f64 {
    v.as_f64().filter(|f| f.is_finite()).unwrap_or(0.0)
}

pub async fn fetch_spot_quotes_eastmoney(codes: &[String]) -> anyhow::Result<Vec<SpotQuote>> {
    let client = client();
    let mut quotes = Vec::with_capacity(codes.len());
    for chunk in codes.chunks(80) {
        let secids: Vec<String> = chunk.iter().map(|c| sec_id(c)).collect();
        let url = format!(
            "https://push2.eastmoney.com/api/qt/ulist.np/get?fltt=2&invt=2&ut={EASTMONEY_UT}&fields=f12,f14,f100,f2,f3,f8,f15,f16,f17,f18,f20,f21&secids={}",
            secids.join(",")
        );
        let resp: EmSpotResponse = client
            .get(&url)
            .header("Referer", "https://quote.eastmoney.com/")
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        for item in resp.data.map(|d| d.diff).unwrap_or_default() {
            quotes.push(SpotQuote {
                code: item.f12.clone(),
                name: item.f14.clone(),
                industry_name: item
                    .f100
                    .as_ref()
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from),
                latest_price: safe_number(&item.f2),
                change_percent: safe_number(&item.f3),
                turnover_rate: safe_number(&item.f8),
                high: safe_number(&item.f15),
                low: safe_number(&item.f16),
                open: safe_number(&item.f17),
                previous_close: safe_number(&item.f18),
                total_market_cap: safe_number(&item.f20),
                circulating_market_cap: safe_number(&item.f21),
            });
        }
    }
    if quotes.is_empty() {
        anyhow::bail!("东财实时接口未返回有效行情");
    }
    Ok(quotes)
}

// ---------- 腾讯实时行情（降级源） ----------

/// 解析腾讯行情行：`v_sh600000="1~浦发银行~600000~...";`
/// 字段位：1=名称 3=现价 4=昨收 5=开 32=涨跌幅 33=高 34=低 38=换手 44=流通市值 45=总市值
pub fn parse_tencent_quote_line(line: &str) -> Option<SpotQuote> {
    let line = line.trim();
    let eq = line.find("=\"")?;
    let symbol = line[..eq].strip_prefix("v_")?;
    let body = line[eq + 2..].strip_suffix("\";")?;
    let fields: Vec<&str> = body.split('~').collect();
    let code = symbol.get(2..)?.to_string();
    let latest_price: f64 = fields.get(3)?.parse().ok()?;
    if code.is_empty() || !latest_price.is_finite() {
        return None;
    }
    let num = |i: usize| -> f64 {
        fields
            .get(i)
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|f| f.is_finite())
            .unwrap_or(0.0)
    };
    Some(SpotQuote {
        name: fields
            .get(1)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| code.clone()),
        code,
        industry_name: None,
        latest_price,
        change_percent: num(32),
        turnover_rate: num(38),
        high: num(33),
        low: num(34),
        open: num(5),
        previous_close: num(4),
        total_market_cap: num(45),
        circulating_market_cap: num(44),
    })
}

pub async fn fetch_spot_quotes_tencent(codes: &[String]) -> anyhow::Result<Vec<SpotQuote>> {
    let client = client();
    let mut quotes = Vec::with_capacity(codes.len());
    for chunk in codes.chunks(100) {
        let symbols: Vec<String> = chunk.iter().map(|c| tencent_symbol(c)).collect();
        let url = format!("https://qt.gtimg.cn/q={}", symbols.join(","));
        let text = client.get(&url).send().await?.error_for_status()?.text().await?;
        quotes.extend(text.lines().filter_map(parse_tencent_quote_line));
    }
    if quotes.is_empty() {
        anyhow::bail!("腾讯实时接口未返回有效行情");
    }
    Ok(quotes)
}

/// 行情主链路：东财 → 腾讯降级（与原 fetchSpotQuotes 一致的顺序反转说明：
/// 原代码优先腾讯、失败换东财；实测东财字段更全（行业/市值），这里主东财备腾讯，
/// 差异记录在 DEVLOG）。
pub async fn fetch_spot_quotes(codes: &[String]) -> anyhow::Result<Vec<SpotQuote>> {
    match fetch_spot_quotes_eastmoney(codes).await {
        Ok(q) => Ok(q),
        Err(e1) => fetch_spot_quotes_tencent(codes)
            .await
            .map_err(|e2| anyhow::anyhow!("东财: {e1}；腾讯: {e2}")),
    }
}

// ---------- 东财 K 线 ----------

#[derive(Deserialize)]
struct EmKlineResponse {
    data: Option<EmKlineData>,
}

#[derive(Deserialize)]
struct EmKlineData {
    klines: Vec<String>,
}

/// 解析东财 kline CSV 行：date,open,close,high,low,volume,turnover,amplitude,changePercent,changeAmount,turnoverRate
pub fn parse_eastmoney_kline(line: &str) -> Option<KlinePoint> {
    let f: Vec<&str> = line.split(',').collect();
    if f.len() < 11 {
        return None;
    }
    let num = |i: usize| f[i].parse::<f64>().unwrap_or(0.0);
    Some(KlinePoint {
        date: f[0].to_string(),
        open: num(1),
        close: num(2),
        high: num(3),
        low: num(4),
        volume: num(5),
        turnover: num(6),
        amplitude: num(7),
        change_percent: num(8),
        change_amount: num(9),
        turnover_rate: num(10),
    })
}

pub async fn fetch_kline_eastmoney(code: &str, limit: u32) -> anyhow::Result<Vec<KlinePoint>> {
    let url = format!(
        "https://push2his.eastmoney.com/api/qt/stock/kline/get?secid={}&klt=101&fqt=1&lmt={limit}&end=20500000&iscca=1&fields1=f1,f2,f3,f4,f5,f6&fields2=f51,f52,f53,f54,f55,f56,f57,f58,f59,f60,f61",
        sec_id(code)
    );
    let resp: EmKlineResponse = client()
        .get(&url)
        .header("Referer", "https://quote.eastmoney.com/")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let points: Vec<KlinePoint> = resp
        .data
        .map(|d| d.klines)
        .unwrap_or_default()
        .iter()
        .filter_map(|l| parse_eastmoney_kline(l))
        .collect();
    if points.is_empty() {
        anyhow::bail!("{code} 东财K线接口未返回数据");
    }
    Ok(points)
}

// ---------- 腾讯 K 线（降级源） ----------

#[derive(Deserialize)]
struct TencentKlineResponse {
    data: Option<serde_json::Value>,
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

pub async fn fetch_kline_tencent(code: &str, limit: u32) -> anyhow::Result<Vec<KlinePoint>> {
    let symbol = tencent_symbol(code);
    let url = format!(
        "https://web.ifzq.gtimg.cn/appstock/app/fqkline/get?param={symbol},day,,,{limit},qfq"
    );
    let resp: TencentKlineResponse =
        client().get(&url).send().await?.error_for_status()?.json().await?;
    let rows = resp
        .data
        .as_ref()
        .and_then(|d| d.get(&symbol))
        .and_then(|s| s.get("qfqday").or_else(|| s.get("day")))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let get_num = |row: &serde_json::Value, i: usize| -> f64 {
        row.get(i)
            .map(|v| match v {
                serde_json::Value::Number(n) => n.as_f64().unwrap_or(0.0),
                serde_json::Value::String(s) => s.parse().unwrap_or(0.0),
                _ => 0.0,
            })
            .unwrap_or(0.0)
    };

    let mut points = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let date = row.get(0).and_then(|v| v.as_str()).unwrap_or_default().to_string();
        let (open, close, high, low, volume) =
            (get_num(row, 1), get_num(row, 2), get_num(row, 3), get_num(row, 4), get_num(row, 5));
        if date.is_empty() || !close.is_finite() || close == 0.0 {
            continue;
        }
        let previous_close = if index > 0 { get_num(&rows[index - 1], 2) } else { close };
        let change_amount = close - previous_close;
        let change_percent =
            if previous_close > 0.0 { change_amount / previous_close * 100.0 } else { 0.0 };
        let amplitude =
            if previous_close > 0.0 { (high - low) / previous_close * 100.0 } else { 0.0 };
        // 腾讯不返回成交额/换手率：volume(手)×均价×100 推算成交额（误差 <1%，原注释已交叉验证）
        let avg_price = (open + close + high + low) / 4.0;
        let derived_turnover =
            if volume > 0.0 && avg_price > 0.0 { round2(volume * avg_price * 100.0) } else { 0.0 };
        points.push(KlinePoint {
            date,
            open,
            close,
            high,
            low,
            volume,
            turnover: derived_turnover,
            amplitude: round2(amplitude),
            change_percent: round2(change_percent),
            change_amount: round2(change_amount),
            turnover_rate: 0.0,
        });
    }
    if points.is_empty() {
        anyhow::bail!("{code} 腾讯历史接口未返回有效K线");
    }
    Ok(points)
}

/// K 线主链路：东财 → 腾讯降级。
pub async fn fetch_kline(code: &str, limit: u32) -> anyhow::Result<Vec<KlinePoint>> {
    match fetch_kline_eastmoney(code, limit).await {
        Ok(k) => Ok(k),
        Err(e1) => fetch_kline_tencent(code, limit)
            .await
            .map_err(|e2| anyhow::anyhow!("东财: {e1}；腾讯: {e2}")),
    }
}

/// 中证 500 指数近 40 日（东财，多 secid 依次尝试；与原 INDEX_HISTORY_SEC_IDS 一致）。
pub async fn fetch_csi500_index_history() -> anyhow::Result<Vec<IndexHistoryItem>> {
    let mut failures = vec![];
    for secid in ["1.000905", "0.399905"] {
        let url = format!(
            "https://push2his.eastmoney.com/api/qt/stock/kline/get?secid={secid}&ut={EASTMONEY_UT}&klt=101&fqt=0&lmt=40&end=20500000&iscca=1&fields1=f1,f2,f3,f4,f5,f6&fields2=f51,f52,f53,f54,f55,f56,f57,f58,f59,f60,f61"
        );
        match client()
            .get(&url)
            .header("Referer", "https://quote.eastmoney.com/")
            .send()
            .await
        {
            Ok(resp) => match resp.error_for_status() {
                Ok(resp) => {
                    let parsed: Result<EmKlineResponse, _> = resp.json().await;
                    match parsed {
                        Ok(data) => {
                            let items: Vec<IndexHistoryItem> = data
                                .data
                                .map(|d| d.klines)
                                .unwrap_or_default()
                                .iter()
                                .filter_map(|line| {
                                    let f: Vec<&str> = line.split(',').collect();
                                    Some(IndexHistoryItem {
                                        date: f.first()?.to_string(),
                                        close: f.get(2)?.parse().ok()?,
                                        turnover: f.get(6)?.parse().ok()?,
                                    })
                                })
                                .collect();
                            if !items.is_empty() {
                                return Ok(items);
                            }
                            failures.push(format!("{secid} 无有效K线数据"));
                        }
                        Err(e) => failures.push(format!("{secid} {e}")),
                    }
                }
                Err(e) => failures.push(format!("{secid} {e}")),
            },
            Err(e) => failures.push(format!("{secid} {e}")),
        }
    }
    anyhow::bail!(failures.join(" | "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tencent_quote_line_parses() {
        // 按协议逐位构造：3=现价 4=昨收 5=开 32=涨跌幅 33=高 34=低 38=换手 44=流通市值 45=总市值
        let mut fields = vec!["0".to_string(); 46];
        fields[0] = "1".into();
        fields[1] = "浦发银行".into();
        fields[2] = "600000".into();
        fields[3] = "10.50".into();
        fields[4] = "10.40".into();
        fields[5] = "10.45".into();
        fields[32] = "0.96".into();
        fields[33] = "10.60".into();
        fields[34] = "10.30".into();
        fields[38] = "1.23".into();
        fields[44] = "2000.5".into();
        fields[45] = "2100.8".into();
        let line = format!("v_sh600000=\"{}\";", fields.join("~"));
        let q = parse_tencent_quote_line(&line).unwrap();
        assert_eq!(q.code, "600000");
        assert_eq!(q.name, "浦发银行");
        assert_eq!(q.latest_price, 10.50);
        assert_eq!(q.previous_close, 10.40);
        assert_eq!(q.open, 10.45);
        assert_eq!(q.change_percent, 0.96);
        assert_eq!(q.high, 10.60);
        assert_eq!(q.low, 10.30);
        assert_eq!(q.turnover_rate, 1.23);
        assert_eq!(q.total_market_cap, 2100.8);
        assert_eq!(q.circulating_market_cap, 2000.5);
    }

    #[test]
    fn eastmoney_kline_line_parses() {
        let line = "2026-07-14,10.00,10.50,10.60,9.90,123456,987654321.0,7.0,5.0,0.5,1.5";
        let k = parse_eastmoney_kline(line).unwrap();
        assert_eq!(k.date, "2026-07-14");
        assert_eq!(k.open, 10.0);
        assert_eq!(k.close, 10.5);
        assert_eq!(k.volume, 123456.0);
        assert_eq!(k.turnover_rate, 1.5);
    }

    #[test]
    fn market_classification() {
        assert_eq!(market_from_code("600000"), Market::Sh);
        assert_eq!(market_from_code("000001"), Market::Sz);
        assert_eq!(market_from_code("300750"), Market::Sz);
        assert_eq!(market_from_code("830799"), Market::Bj);
        assert_eq!(market_from_code("430047"), Market::Bj);
        assert_eq!(sec_id("600000"), "1.600000");
        assert_eq!(sec_id("000001"), "0.000001");
        assert_eq!(tencent_symbol("830799"), "bj830799");
    }
}
