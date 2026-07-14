//! 自定义 K 线图 Widget：内置 CandlestickChart + MA5/MA20/MA60 均线叠加。
//!
//! CandlestickChart 不支持叠加线系列，直接基于 ChartView 低层 API 重画
//! （draw_candle + draw_line_series），复用其网格/坐标轴/缩放。

use hws_core::indicators::moving_average;
use hws_core::types::KlinePoint;
use makepad_widgets::*;

/// K 线 + 均线数据（UI 线程写入，draw_walk 读取）。
#[derive(Default)]
pub struct KlineData {
    pub candles: Vec<Candle>,
    pub ma5: Vec<DataPoint>,
    pub ma20: Vec<DataPoint>,
    pub ma60: Vec<DataPoint>,
}

impl KlineData {
    pub fn from_points(points: &[KlinePoint]) -> Self {
        let candles: Vec<Candle> = points
            .iter()
            .enumerate()
            .map(|(i, k)| Candle {
                time: i as f64,
                open: k.open,
                high: k.high,
                low: k.low,
                close: k.close,
                volume: k.volume,
            })
            .collect();
        // 均线：第 i 根的 MA = points[..=i] 尾部 period 均值（不足时全量均值，
        // 与 hws-core::indicators::moving_average 的回退一致）
        let ma_series = |period: usize| -> Vec<DataPoint> {
            (0..points.len())
                .map(|i| DataPoint { x: i as f64, y: moving_average(&points[..=i], period) })
                .collect()
        };
        Self { candles, ma5: ma_series(5), ma20: ma_series(20), ma60: ma_series(60) }
    }
}

#[derive(Script, ScriptHook, Widget)]
pub struct KlineChart {
    #[deref]
    chart_view: ChartView,
    #[rust]
    data: KlineData,
    #[rust]
    initialized: bool,
}

impl KlineChart {
    pub fn set_points(&mut self, points: &[KlinePoint]) {
        self.data = KlineData::from_points(points);
        self.initialized = false;
    }
}

impl Widget for KlineChart {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.chart_view.handle_event(cx, event, scope);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let source = FlatDataSource::new(self.data.candles.clone());
        if !self.initialized {
            if !source.is_empty() {
                self.chart_view.fit_data(&source);
            }
            self.initialized = true;
        }
        if !source.is_empty() {
            self.chart_view.fit_data_y(&source);
        }

        self.chart_view.begin(cx, walk);
        let vp = self.chart_view.viewport().clone();

        // 网格 + 边框
        let y_ticks = nice_ticks_pub(vp.y_min, vp.y_max, 8);
        let y_labels: Vec<String> = y_ticks.iter().map(|v| format!("{v:.2}")).collect();
        self.chart_view.draw_grid_y(cx, &y_ticks, &y_labels);
        self.chart_view.draw_plot_border(cx);

        // 蜡烛
        let start = (vp.x_min.floor() as isize - 1).max(0) as usize;
        let end = ((vp.x_max.ceil() as usize) + 2).min(source.len());
        if start < end {
            for candle in source.get_range(start, end) {
                self.chart_view.draw_candle(candle, 1.0);
            }
        }

        // 均线（A 股常用配色：MA5 白、MA20 黄、MA60 紫）
        if !self.data.ma5.is_empty() {
            self.chart_view.draw_line_series(&self.data.ma5, vec4f(0.9, 0.9, 0.95, 0.9), 1.0);
            self.chart_view.draw_line_series(&self.data.ma20, vec4f(0.85, 0.7, 0.3, 0.9), 1.0);
            self.chart_view.draw_line_series(&self.data.ma60, vec4f(0.7, 0.45, 0.85, 0.9), 1.0);
        }

        self.chart_view.end(cx);
        DrawStep::done()
    }
}

/// nice_ticks 是 chart.rs 私有函数，这里做等价实现。
fn nice_ticks_pub(min: f64, max: f64, target: usize) -> Vec<f64> {
    if !(max > min) || target == 0 {
        return vec![];
    }
    let raw_step = (max - min) / target as f64;
    let magnitude = 10f64.powf(raw_step.log10().floor());
    let normalized = raw_step / magnitude;
    let step = if normalized < 1.5 {
        1.0
    } else if normalized < 3.0 {
        2.0
    } else if normalized < 7.0 {
        5.0
    } else {
        10.0
    } * magnitude;
    let first = (min / step).ceil() * step;
    let mut ticks = vec![];
    let mut v = first;
    while v <= max {
        ticks.push(v);
        v += step;
    }
    ticks
}
