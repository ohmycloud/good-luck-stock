//! 中国 A 股交易日历（移植自原 `trading-calendar.ts`）。
//!
//! 纯逻辑：静态节假日表 + 可注入的在线日历缓存。
//! 在线数据的拉取/落盘在 hws-engine（本 crate 不做 IO）。
//!
//! 判断优先级（与 TS 版一致）：
//! 1. 调休补班日 → 交易日（即使是周末）
//! 2. 周末 → 非交易日
//! 3. 在线缓存命中年份 → 以在线数据为准
//! 4. 降级静态节假日表

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Datelike, Duration, NaiveDate, NaiveTime, Timelike, Weekday};
use serde::{Deserialize, Serialize};

/// 假日数据覆盖的年份范围（含两端）。
pub const HOLIDAY_DATA_MIN_YEAR: i32 = 2025;
pub const HOLIDAY_DATA_MAX_YEAR: i32 = 2027;

/// 法定休市日（2025-2027）。每年底按国务院通知更新下一年。
pub const CHINA_MARKET_HOLIDAYS: &[&str] = &[
    // 2025 年
    "2025-01-01",
    "2025-01-28", "2025-01-29", "2025-01-30", "2025-01-31",
    "2025-02-01", "2025-02-02", "2025-02-03", "2025-02-04",
    "2025-04-04", "2025-04-05", "2025-04-06",
    "2025-05-01", "2025-05-02", "2025-05-03", "2025-05-04", "2025-05-05",
    "2025-05-31", "2025-06-01", "2025-06-02",
    "2025-10-01", "2025-10-02", "2025-10-03", "2025-10-04",
    "2025-10-05", "2025-10-06", "2025-10-07", "2025-10-08",
    // 2026 年（国办发明电〔2025〕7号）
    "2026-01-01", "2026-01-02", "2026-01-03",
    "2026-02-16", "2026-02-17", "2026-02-18", "2026-02-19",
    "2026-02-20", "2026-02-21", "2026-02-22", "2026-02-23",
    "2026-04-04", "2026-04-05", "2026-04-06",
    "2026-05-01", "2026-05-02", "2026-05-03",
    "2026-05-04", "2026-05-05",
    "2026-06-19", "2026-06-20", "2026-06-21",
    "2026-09-25", "2026-09-26", "2026-09-27",
    "2026-10-01", "2026-10-02", "2026-10-03", "2026-10-04",
    "2026-10-05", "2026-10-06", "2026-10-07",
    // 2027 年（预估）
    "2027-01-01", "2027-01-02", "2027-01-03",
    "2027-02-05", "2027-02-06", "2027-02-07", "2027-02-08",
    "2027-02-09", "2027-02-10", "2027-02-11",
    "2027-04-05", "2027-04-06", "2027-04-07",
    "2027-05-01", "2027-05-02", "2027-05-03",
    "2027-06-09", "2027-06-10", "2027-06-11",
    "2027-09-15", "2027-09-16", "2027-09-17",
    "2027-10-01", "2027-10-02", "2027-10-03", "2027-10-04",
    "2027-10-05", "2027-10-06", "2027-10-07",
];

/// [H3] 调休补班日（周末但正常开市）。
pub const CHINA_MARKET_EXTRA_TRADING_DAYS: &[&str] = &[
    // 2025
    "2025-01-26", "2025-02-08", "2025-04-27", "2025-09-28", "2025-10-11",
    // 2026（国办发明电〔2025〕7号）
    "2026-01-04", "2026-02-14", "2026-02-28", "2026-05-09", "2026-09-20", "2026-10-10",
    // 2027（预估）
    "2027-02-20", "2027-10-09",
];

/// 在线日历缓存文件结构（与老 `cache/trading-calendar-<year>.json` 兼容）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineCalendarCache {
    pub year: i32,
    pub fetched_at: String,
    pub source: String,
    pub trade_dates: Vec<String>,
}

/// 交易日历：静态表 + 注入的在线数据。
///
/// 不做 IO，也不隐式取「当前时间」——所有查询显式传日期/时间，
/// 便于测试与跨时区正确性（调用方负责换算 Asia/Shanghai）。
#[derive(Debug, Default)]
pub struct TradingCalendar {
    /// 在线交易日缓存：年份 → 该年交易日集合
    online: BTreeMap<i32, BTreeSet<NaiveDate>>,
}

fn parse(dates: &[&str]) -> BTreeSet<NaiveDate> {
    dates
        .iter()
        .map(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").expect("静态日历日期格式错误"))
        .collect()
}

fn holidays() -> &'static BTreeSet<NaiveDate> {
    static SET: std::sync::OnceLock<BTreeSet<NaiveDate>> = std::sync::OnceLock::new();
    SET.get_or_init(|| parse(CHINA_MARKET_HOLIDAYS))
}

fn extra_trading_days() -> &'static BTreeSet<NaiveDate> {
    static SET: std::sync::OnceLock<BTreeSet<NaiveDate>> = std::sync::OnceLock::new();
    SET.get_or_init(|| parse(CHINA_MARKET_EXTRA_TRADING_DAYS))
}

fn is_weekend(date: NaiveDate) -> bool {
    matches!(date.weekday(), Weekday::Sat | Weekday::Sun)
}

impl TradingCalendar {
    pub fn new() -> Self {
        Self::default()
    }

    /// 注入某年的在线交易日数据（来自磁盘缓存或 AKShare 同步）。
    pub fn load_online_year(&mut self, year: i32, trade_dates: impl IntoIterator<Item = NaiveDate>) {
        self.online.insert(year, trade_dates.into_iter().collect());
    }

    pub fn has_online_year(&self, year: i32) -> bool {
        self.online.get(&year).is_some_and(|s| !s.is_empty())
    }

    pub fn online_years(&self) -> Vec<i32> {
        self.online.keys().copied().collect()
    }

    /// 判断是否为交易日。
    pub fn is_trading_day(&self, date: NaiveDate) -> bool {
        // [H3] 补班日优先：周末也可能开市
        if extra_trading_days().contains(&date) {
            return true;
        }
        if is_weekend(date) {
            return false;
        }
        // 在线缓存命中年份则以在线数据为准（在线数据不含周末补班日）
        if let Some(online) = self.online.get(&date.year()) {
            if !online.is_empty() {
                return online.contains(&date);
            }
        }
        !holidays().contains(&date)
    }

    /// 静态数据单独判断（不看在线缓存），用于在线/静态交叉校验。
    pub fn is_trading_day_static(&self, date: NaiveDate) -> bool {
        if extra_trading_days().contains(&date) {
            return true;
        }
        if is_weekend(date) {
            return false;
        }
        !holidays().contains(&date)
    }

    /// 与在线数据交叉校验，返回差异日期（仅工作日；在线数据不含周末补班日）。
    /// `(日期, 在线=交易日?, 静态=交易日?)`
    pub fn diff_online_vs_static(&self, year: i32) -> Vec<(NaiveDate, bool, bool)> {
        let Some(online) = self.online.get(&year) else { return vec![] };
        let mut diffs = vec![];
        let mut d = NaiveDate::from_ymd_opt(year, 1, 1).unwrap();
        let end = NaiveDate::from_ymd_opt(year, 12, 31).unwrap();
        while d <= end {
            if !is_weekend(d) {
                let online_trading = online.contains(&d);
                let static_trading = self.is_trading_day_static(d);
                if online_trading != static_trading {
                    diffs.push((d, online_trading, static_trading));
                }
            }
            d += Duration::days(1);
        }
        diffs
    }

    /// 近 N 个交易日（含 from 当日，往前回溯，降序）。
    /// [L10] 安全上限 max(count*5, 30)，覆盖国庆等长假。
    pub fn recent_trade_dates(&self, from: NaiveDate, count: usize) -> Vec<NaiveDate> {
        let mut dates = Vec::with_capacity(count);
        let max_iterations = (count * 5).max(30);
        let mut current = from;
        for _ in 0..max_iterations {
            if dates.len() >= count {
                break;
            }
            if self.is_trading_day(current) {
                dates.push(current);
            }
            current -= Duration::days(1);
        }
        dates
    }
}

/// 连续竞价时段：09:30-11:30、13:00-14:59。
/// [L11] 15:00 整点算已收盘。时间须为 Asia/Shanghai 本地时间。
pub fn is_within_trading_hours(t: NaiveTime) -> bool {
    let hhmm = t.hour() * 100 + t.minute();
    (930..=1130).contains(&hhmm) || (1300..1500).contains(&hhmm)
}

/// [L12] 集合竞价时段：09:15-09:25（开盘）、14:57-15:00（收盘）。
pub fn is_within_auction_hours(t: NaiveTime) -> bool {
    let hhmm = t.hour() * 100 + t.minute();
    (915..925).contains(&hhmm) || (1457..=1500).contains(&hhmm)
}

/// 综合判断能否交易，含不可交易原因（供 UI 展示）。
pub fn check_trading_availability(
    calendar: &TradingCalendar,
    date: NaiveDate,
    time: NaiveTime,
) -> (bool, Option<&'static str>) {
    if !calendar.is_trading_day(date) {
        if is_weekend(date) && !extra_trading_days().contains(&date) {
            return (false, Some("当前为周末，A 股休市"));
        }
        return (false, Some("当前为法定节假日，A 股休市"));
    }
    if !is_within_trading_hours(time) {
        let hhmm = time.hour() * 100 + time.minute();
        if hhmm < 930 {
            return (false, Some("尚未开盘（09:30 开盘）"));
        }
        if hhmm > 1130 && hhmm < 1300 {
            return (false, Some("午间休市（13:00 恢复交易）"));
        }
        return (false, Some("已收盘（15:00 收盘）"));
    }
    (true, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    fn t(s: &str) -> NaiveTime {
        NaiveTime::parse_from_str(s, "%H:%M").unwrap()
    }

    #[test]
    fn holidays_are_not_trading_days() {
        let cal = TradingCalendar::new();
        assert!(!cal.is_trading_day(d("2026-02-16"))); // 春节
        assert!(!cal.is_trading_day(d("2026-10-01"))); // 国庆
        assert!(!cal.is_trading_day(d("2025-05-01"))); // 五一
    }

    #[test]
    fn weekends_are_not_trading_days() {
        let cal = TradingCalendar::new();
        assert!(!cal.is_trading_day(d("2026-07-11"))); // 周六
        assert!(!cal.is_trading_day(d("2026-07-12"))); // 周日
    }

    #[test]
    fn extra_trading_days_override_weekend() {
        let cal = TradingCalendar::new();
        // [H3] 2026-02-14 周六，春节调休补班 → 交易日
        assert!(cal.is_trading_day(d("2026-02-14")));
        assert!(cal.is_trading_day(d("2026-10-10")));
    }

    #[test]
    fn normal_weekdays_are_trading_days() {
        let cal = TradingCalendar::new();
        assert!(cal.is_trading_day(d("2026-07-14"))); // 周二
        assert!(cal.is_trading_day(d("2026-07-13"))); // 周一
    }

    #[test]
    fn online_cache_takes_priority_on_weekdays() {
        let mut cal = TradingCalendar::new();
        // 在线数据说 2026-07-14 不是交易日（假设临时休市）
        cal.load_online_year(2026, [d("2026-07-13")]);
        assert!(!cal.is_trading_day(d("2026-07-14")));
        assert!(cal.is_trading_day(d("2026-07-13")));
        // 但静态判断不受影响
        assert!(cal.is_trading_day_static(d("2026-07-14")));
    }

    #[test]
    fn recent_trade_dates_skips_long_holiday() {
        let cal = TradingCalendar::new();
        // 从 2026-10-08（国庆后第一个交易日，周四）回溯 3 个交易日：
        // 10-08(四) → 跳过 10-01~10-07 假期与周末 → 09-30(三) → 09-29(二)
        let dates = cal.recent_trade_dates(d("2026-10-08"), 3);
        assert_eq!(dates, vec![d("2026-10-08"), d("2026-09-30"), d("2026-09-29")]);
    }

    #[test]
    fn trading_hours_boundaries() {
        assert!(!is_within_trading_hours(t("09:29")));
        assert!(is_within_trading_hours(t("09:30")));
        assert!(is_within_trading_hours(t("11:30")));
        assert!(!is_within_trading_hours(t("11:31")));
        assert!(!is_within_trading_hours(t("12:59")));
        assert!(is_within_trading_hours(t("13:00")));
        assert!(is_within_trading_hours(t("14:59")));
        // [L11] 15:00 整点已收盘
        assert!(!is_within_trading_hours(t("15:00")));
    }

    #[test]
    fn auction_hours_boundaries() {
        assert!(is_within_auction_hours(t("09:15")));
        assert!(is_within_auction_hours(t("09:24")));
        assert!(!is_within_auction_hours(t("09:25")));
        assert!(is_within_auction_hours(t("14:57")));
        assert!(is_within_auction_hours(t("15:00")));
        assert!(!is_within_auction_hours(t("15:01")));
    }

    #[test]
    fn availability_reasons() {
        let cal = TradingCalendar::new();
        let (ok, why) = check_trading_availability(&cal, d("2026-07-12"), t("10:00"));
        assert!(!ok);
        assert_eq!(why, Some("当前为周末，A 股休市"));

        let (ok, why) = check_trading_availability(&cal, d("2026-10-01"), t("10:00"));
        assert!(!ok);
        assert_eq!(why, Some("当前为法定节假日，A 股休市"));

        let (ok, why) = check_trading_availability(&cal, d("2026-07-14"), t("09:00"));
        assert!(!ok);
        assert_eq!(why, Some("尚未开盘（09:30 开盘）"));

        let (ok, why) = check_trading_availability(&cal, d("2026-07-14"), t("12:00"));
        assert!(!ok);
        assert_eq!(why, Some("午间休市（13:00 恢复交易）"));

        let (ok, why) = check_trading_availability(&cal, d("2026-07-14"), t("15:30"));
        assert!(!ok);
        assert_eq!(why, Some("已收盘（15:00 收盘）"));

        let (ok, why) = check_trading_availability(&cal, d("2026-07-14"), t("10:30"));
        assert!(ok);
        assert_eq!(why, None);

        // 补班日（周六）在交易时段内可交易
        let (ok, _) = check_trading_availability(&cal, d("2026-02-14"), t("10:00"));
        assert!(ok);
    }

    #[test]
    fn diff_online_vs_static_detects_mismatch() {
        let mut cal = TradingCalendar::new();
        // 构造在线数据：2026 年只有两个交易日（其余全部与静态数据不一致）
        cal.load_online_year(2026, [d("2026-07-13"), d("2026-07-14")]);
        let diffs = cal.diff_online_vs_static(2026);
        // 大量工作日在线说非交易日、静态说交易日 → 差异非空
        assert!(!diffs.is_empty());
        // 而这两天本身一致，不在差异中
        assert!(!diffs.iter().any(|(date, _, _)| *date == d("2026-07-13")));
    }
}
