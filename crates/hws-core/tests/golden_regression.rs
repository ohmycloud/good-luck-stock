//! 黄金回归测试：用 TS 版历史信号做输入，验证 Rust 版评分输出一致。
//!
//! 库里的每个信号都保存了完整的 snapshot / marketState / expert / thresholds /
//! fusionWeights ——正好构成「TS 版的输入与输出对」。把 snapshot+marketState
//! 喂给 Rust 版 build_technical_score / build_quant_score / build_signal，
//! 输出应与信号里存的 technical / quant / compositeScore 一致。
//!
//! 需要 data/hws.db（M1 导入产物），不存在则跳过。

use hws_core::fusion::{build_signal, SignalInputs};
use hws_core::scoring::{build_quant_score, build_technical_score};
use hws_core::types::*;

async fn load_signals() -> Option<Vec<Signal>> {
    let db = ["data/hws.db", "../../data/hws.db"]
        .iter()
        .map(std::path::Path::new)
        .find(|p| p.exists())?
        .to_path_buf();
    let pool = hws_store::open_db(&db).await.ok()?;
    let repo = hws_store::repo::Repo::new(pool);
    let dates = repo.signal_dates().await.ok()?;
    let mut all = vec![];
    for d in dates {
        all.extend(repo.signals_by_date(&d).await.ok()?);
    }
    Some(all)
}

#[tokio::test]
async fn technical_and_quant_scores_match_ts_outputs() {
    let Some(signals) = load_signals().await else {
        eprintln!("data/hws.db 不存在，跳过");
        return;
    };
    assert!(signals.len() > 100, "样本量不足: {}", signals.len());

    let mut technical_mismatches = 0;
    let mut quant_mismatches = 0;
    for signal in &signals {
        let t = build_technical_score(&signal.snapshot);
        // 容差 0.01：TS 的 round 与 Rust round 在 .005 边界可能差 1 个末位
        if (t.total - signal.technical.total).abs() > 0.011 {
            technical_mismatches += 1;
            if technical_mismatches <= 3 {
                eprintln!(
                    "[technical] {} {}: rust={} ts={} (trend {} vs {}, structure {} vs {})",
                    signal.trade_date, signal.code, t.total, signal.technical.total,
                    t.trend, signal.technical.trend, t.structure, signal.technical.structure,
                );
            }
        }
        let q = build_quant_score(&signal.snapshot, &signal.market_state);
        if (q.total - signal.quant.total).abs() > 0.011 {
            quant_mismatches += 1;
            if quant_mismatches <= 3 {
                eprintln!(
                    "[quant] {} {}: rust={} ts={} (momentum {} vs {})",
                    signal.trade_date, signal.code, q.total, signal.quant.total,
                    q.medium_term_momentum, signal.quant.medium_term_momentum,
                );
            }
        }
    }
    println!(
        "黄金回归: {} 个信号，technical 不一致 {}，quant 不一致 {}",
        signals.len(),
        technical_mismatches,
        quant_mismatches
    );
    assert_eq!(technical_mismatches, 0, "技术分与 TS 版不一致");
    assert_eq!(quant_mismatches, 0, "量化分与 TS 版不一致");
}

#[tokio::test]
async fn composite_score_and_action_match_ts_outputs() {
    let Some(signals) = load_signals().await else { return };

    // 重建 StrategyConfig：信号里存了 thresholds 和 fusionWeights，
    // 但 build_signal 需要完整 config——从库里读导入的 strategy.json。
    let db = ["data/hws.db", "../../data/hws.db"]
        .iter()
        .map(std::path::Path::new)
        .find(|p| p.exists())
        .unwrap()
        .to_path_buf();
    let pool = hws_store::open_db(&db).await.unwrap();
    let repo = hws_store::repo::Repo::new(pool);
    let config: StrategyConfig = repo
        .get_doc(hws_store::documents::DocKind::StrategyConfig, hws_store::documents::SINGLETON)
        .await
        .unwrap()
        .expect("strategy config 未导入");

    let mut composite_mismatches = 0;
    let mut action_mismatches = 0;
    let mut skipped = 0;
    for ts_signal in &signals {
        // 只回放当时 config 与当前一致的信号：thresholds/fusionWeights 是历史快照，
        // 若与当前 config 不同说明当时参数已被调过，输入不可复原，跳过。
        let regime = hws_core::market::market_regime(&ts_signal.market_state);
        let current_thresholds = &config.market_thresholds[&regime];
        let t = &ts_signal.thresholds;
        if (current_thresholds.min_composite_score - t.min_composite_score).abs() > 1e-9
            || (current_thresholds.min_expert_consensus - t.min_expert_consensus).abs() > 1e-9
        {
            skipped += 1;
            continue;
        }
        // fusion_weights 存的是降级调整后的 effective 权重；未降级时应等于 config 基础权重。
        // 有学习权重调整的信号（与基础权重不一致且非降级）无法复原 learned 输入，跳过。
        let base = &config.fusion_weights_by_regime[&regime];
        let is_degraded = ts_signal.expert.is_simulated
            || ts_signal.expert.rule_fallback_count.unwrap_or(0) > 0;
        let weights_match = (ts_signal.fusion_weights.expert - base.expert).abs() < 1e-6;
        if !is_degraded && !weights_match {
            skipped += 1;
            continue;
        }
        // 历史数据版本差异：抽查确认库里信号由旧版 TS 生成，缺两个后加行为——
        // 1) 追高风险扣分（P2-A1 后）：旧信号 watchReasons 无 "追高风险" 但快照会触发；
        // 2) LLM 全降级强制 watch（v1.35.0 A3-P0-3）：旧信号 isSimulated=true 仍 strong_buy。
        // 这类信号的「TS 输出」不再是现行为的黄金标准，跳过（Rust 版行为已由单测覆盖）。
        let s = &ts_signal.snapshot;
        let triggers_chase = s.rsi14.unwrap_or(0.0) > 70.0
            || s.price_position20d > 0.95
            || s.return20d > 30.0;
        let chase_missing_in_ts =
            triggers_chase && !ts_signal.watch_reasons.iter().any(|r| r.contains("追高风险"));
        let llm_veto_missing_in_ts = ts_signal.expert.is_simulated
            && !ts_signal.veto_reasons.iter().any(|r| r.contains("LLM 全降级"));
        // 追高扣分影响 composite 数值 → 整条跳过；
        // LLM veto 只影响 action → 仅跳过 action 对比，composite 仍可验证。
        if chase_missing_in_ts {
            skipped += 1;
            continue;
        }

        let rust_signal = build_signal(SignalInputs {
            snapshot: &ts_signal.snapshot,
            market_state: &ts_signal.market_state,
            config: &config,
            expert: Some(ts_signal.expert.clone()),
            learned_weights: None,
            history: None, // 历史K线输入不可复原；只影响 price_range/SR，不影响分数与动作
            event_veto: None,
            trades: None,
            trade_date: &ts_signal.trade_date,
            created_at: &ts_signal.created_at,
        });

        if (rust_signal.composite_score - ts_signal.composite_score).abs() > 0.011 {
            composite_mismatches += 1;
            if composite_mismatches <= 5 {
                eprintln!(
                    "[composite] {} {}: rust={} ts={} (bonus {} vs {}, veto {:?} vs {:?})",
                    ts_signal.trade_date, ts_signal.code,
                    rust_signal.composite_score, ts_signal.composite_score,
                    rust_signal.score_bonus, ts_signal.score_bonus,
                    rust_signal.veto_reasons.len(), ts_signal.veto_reasons.len(),
                );
            }
        }
        // 动作对比：排除 override 放宽路径（依赖 trades 输入，未复原）
        // 与旧版行为差异（LLM veto）已知，跳过 action 对比
        if rust_signal.action != ts_signal.action
            && !llm_veto_missing_in_ts
            && !ts_signal.passing_checks.iter().any(|c| c.contains("override"))
        {
            action_mismatches += 1;
            if action_mismatches <= 5 {
                eprintln!(
                    "[action] {} {}: rust={:?} ts={:?} (score {} vs {})",
                    ts_signal.trade_date, ts_signal.code,
                    rust_signal.action, ts_signal.action,
                    rust_signal.final_score, ts_signal.final_score,
                );
            }
        }
    }
    println!(
        "黄金回归: {} 个信号（跳过 {} 个参数已变的），composite 不一致 {}，action 不一致 {}",
        signals.len(),
        skipped,
        composite_mismatches,
        action_mismatches
    );
    assert_eq!(composite_mismatches, 0, "综合分与 TS 版不一致");
    assert_eq!(action_mismatches, 0, "动作判定与 TS 版不一致");
}
