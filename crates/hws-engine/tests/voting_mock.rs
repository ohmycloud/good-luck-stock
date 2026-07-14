//! Mock HTTP 集成测试：本地起一个极简 OpenAI 兼容服务器，
//! 验证 45 专家投票编排全链路（并发、fallback、聚合）不真调外部 LLM。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use hws_core::types::*;
use hws_engine::llm::voting::{run_expert_voting, VotingInputs};

/// 极简 OpenAI 兼容 mock：POST /chat/completions → 固定 JSON 投票。
/// fail_first_n：前 N 个请求返回 500（测试 fallback 链）。
async fn spawn_mock_server(verdict: &'static str, fail_first_n: u32) -> (String, Arc<AtomicU32>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let counter = Arc::new(AtomicU32::new(0));
    let counter_clone = counter.clone();

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { break };
            let n = counter_clone.fetch_add(1, Ordering::SeqCst);
            let body = if n < fail_first_n {
                r#"{"error": "mock failure"}"#.to_string()
            } else {
                format!(
                    r#"{{"choices":[{{"message":{{"content":"{{\"verdict\":\"{verdict}\",\"confidence\":66,\"reason\":\"mock\"}}"}}}}],"usage":{{"prompt_tokens":10,"completion_tokens":5}}}}"#
                )
            };
            let status = if n < fail_first_n { "500 Internal Server Error" } else { "200 OK" };
            tokio::spawn(async move {
                // 读掉请求（不解析，读到 header 结束 + 简单排空）
                let mut buf = vec![0u8; 65536];
                let _ = socket.read(&mut buf).await;
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    (format!("http://{addr}/v1"), counter)
}

fn provider(id: &str, base_url: &str, models: &[&str]) -> AIProvider {
    AIProvider {
        id: id.into(),
        name: id.into(),
        base_url: base_url.into(),
        api_key: "sk-test".into(),
        models: models.iter().map(|m| m.to_string()).collect(),
        concurrency: 4,
        max_tokens: Some(1024),
        enabled: true,
        created_at: String::new(),
        updated_at: String::new(),
    }
}

fn llm_expert(id: &str, provider_id: &str, model: &str) -> ExpertDefinition {
    ExpertDefinition {
        id: id.into(),
        name: format!("专家{id}"),
        layer: ExpertLayer::MarketTrading,
        stance: ExpertStance::Neutral,
        assigned_model: Some(AIModelRef {
            provider_id: provider_id.into(),
            provider_name: provider_id.into(),
            model_id: model.into(),
            display_name: format!("{model} ({provider_id})"),
        }),
        info_subset: vec![],
        framework_prompt: String::new(),
        system_prompt: "测试专家".into(),
        enabled: true,
    }
}

fn rule_expert(name: &str) -> ExpertDefinition {
    ExpertDefinition {
        id: format!("rule-{name}"),
        name: name.into(),
        layer: ExpertLayer::RuleFunctions,
        stance: ExpertStance::Neutral,
        assigned_model: None,
        info_subset: vec![],
        framework_prompt: String::new(),
        system_prompt: String::new(),
        enabled: true,
    }
}

fn snapshot() -> StockSnapshot {
    StockSnapshot {
        code: "600519".into(),
        name: "贵州茅台".into(),
        market: Market::Sh,
        exchange: String::new(),
        sector: "白酒".into(),
        latest_price: 1500.0,
        change_percent: 1.0,
        open: 1490.0,
        high: 1510.0,
        low: 1480.0,
        previous_close: 1485.0,
        turnover_rate: 2.0,
        total_market_cap: 1.9e12,
        circulating_market_cap: 1.9e12,
        average_turnover_amount20d: 5e9,
        amplitude20d: 2.5,
        decline_days20d: 0.0,
        return5d: 3.0,
        return20d: 8.0,
        return60d: 12.0,
        return120d: 18.0,
        momentum_rank20d: Some(0.8),
        momentum_rank60d: Some(0.7),
        volume_breakout: 1.3,
        volatility20d: 20.0,
        volatility_rank: 0.4,
        price_position20d: 0.75,
        moving_average5: 1495.0,
        moving_average20: 1460.0,
        moving_average60: 1430.0,
        moving_average120: 1400.0,
        moving_average20_slope: 0.8,
        moving_average60_slope: 0.5,
        rsi14: Some(60.0),
        macd_line: Some(3.0),
        macd_signal: Some(2.0),
        macd_histogram: Some(1.0),
        atr14: Some(20.0),
        atr_percent: Some(1.3),
        distance_to_resistance1: Some(3.0),
        distance_to_support1: Some(4.0),
        industry_strength: Some(0.8),
        industry_breadth: Some(0.7),
        industry_return20d: Some(5.0),
        industry_return60d: Some(9.0),
        industry_trend_strength: Some(0.8),
        score_reason: vec![],
    }
}

fn market_state() -> MarketState {
    MarketState {
        as_of_date: "2026-07-14".into(),
        trend: MarketTrend::RangeBound,
        volatility: MarketVolatility::NormalVolatility,
        liquidity: MarketLiquidity::NormalLiquidity,
        sentiment: MarketSentiment::Neutral,
        style: MarketStyle::Balanced,
        csi500_return20d: 1.0,
        annualized_volatility20d: 20.0,
        average_turnover20d: 1e11,
        rising_ratio: 0.55,
        volatility_percentile: Some(0.5),
        volume_percentile: Some(0.5),
        social_sentiment_score: None,
        social_sentiment_source_count: None,
    }
}

#[tokio::test]
async fn voting_end_to_end_with_mock_llm() {
    let (base_url, counter) = spawn_mock_server("bullish", 0).await;
    let ai_config = AIConfig {
        version: 1,
        updated_at: String::new(),
        providers: vec![provider("mock", &base_url, &["mock-model"])],
        experts: (0..10)
            .map(|i| llm_expert(&format!("llm-{i}"), "mock", "mock-model"))
            .chain([rule_expert("20日动量"), rule_expert("量比评分")])
            .collect(),
        layer_assignments: vec![],
        extraction_agents: vec![],
    };

    let s = snapshot();
    let m = market_state();
    let result = run_expert_voting(VotingInputs {
        snapshot: &s,
        market_state: &m,
        ai_config: &ai_config,
        expert_weights: None,
        profiles: None,
        fact_pool_summary: None,
        memory_store: None,
        history: None,
        fact_pool: None,
        fundamentals: None,
    })
    .await;

    // 10 个 LLM 专家全部 bullish（mock 固定），2 个规则专家本地计算
    assert_eq!(counter.load(Ordering::SeqCst), 10, "应发出 10 次 LLM 调用");
    assert_eq!(result.score.llm_success_count, 10);
    assert_eq!(result.score.rule_fallback_count, Some(0));
    assert!(!result.score.is_simulated);
    assert!(result.score.bullish_count >= 10); // 规则专家也可能 bullish
    assert_eq!(result.score.votes.len(), 12);
    assert_eq!(result.degrade_ratio, 0.0);
    // MIN_EFFECTIVE_LLM_VOTES=8：10 个成功 > 8，不触发全降级
}

#[tokio::test]
async fn voting_falls_back_to_second_provider() {
    // primary provider 永远 500；fallback provider 正常
    let (bad_url, bad_counter) = spawn_mock_server("bullish", u32::MAX).await;
    let (good_url, good_counter) = spawn_mock_server("bearish", 0).await;
    let ai_config = AIConfig {
        version: 1,
        updated_at: String::new(),
        providers: vec![
            provider("bad", &bad_url, &["bad-model"]),
            provider("good", &good_url, &["good-model"]),
        ],
        // 10 个专家都主分配到 bad provider（8 个以上才能过 MIN_EFFECTIVE_LLM_VOTES）
        experts: (0..10).map(|i| llm_expert(&format!("e{i}"), "bad", "bad-model")).collect(),
        layer_assignments: vec![],
        extraction_agents: vec![],
    };

    let s = snapshot();
    let m = market_state();
    let result = run_expert_voting(VotingInputs {
        snapshot: &s,
        market_state: &m,
        ai_config: &ai_config,
        expert_weights: None,
        profiles: None,
        fact_pool_summary: None,
        memory_store: None,
        history: None,
        fact_pool: None,
        fundamentals: None,
    })
    .await;

    // bad provider 被调用过（熔断后跳过部分）；good provider 接住 fallback
    assert!(bad_counter.load(Ordering::SeqCst) >= 3, "主 provider 应被尝试");
    assert!(good_counter.load(Ordering::SeqCst) >= 8, "fallback provider 应接住全部专家");
    assert_eq!(result.score.llm_success_count, 10);
    assert_eq!(result.score.llm_fallback_count, Some(10), "全部走 fallback");
    assert!(!result.score.is_simulated);
    // fallback 后 verdict 来自 good provider（bearish）
    assert_eq!(result.score.bearish_count, 10);
}

#[tokio::test]
async fn voting_degrades_to_rules_when_all_llm_fail() {
    // 只有一个 provider 且永远失败：全部规则降级 → isSimulated
    let (bad_url, _) = spawn_mock_server("bullish", u32::MAX).await;
    let ai_config = AIConfig {
        version: 1,
        updated_at: String::new(),
        providers: vec![provider("bad", &bad_url, &["bad-model"])],
        experts: (0..10).map(|i| llm_expert(&format!("e{i}"), "bad", "bad-model")).collect(),
        layer_assignments: vec![],
        extraction_agents: vec![],
    };

    let s = snapshot();
    let m = market_state();
    let result = run_expert_voting(VotingInputs {
        snapshot: &s,
        market_state: &m,
        ai_config: &ai_config,
        expert_weights: None,
        profiles: None,
        fact_pool_summary: None,
        memory_store: None,
        history: None,
        fact_pool: None,
        fundamentals: None,
    })
    .await;

    assert_eq!(result.score.llm_success_count, 0);
    assert_eq!(result.score.rule_fallback_count, Some(10));
    assert!(result.score.is_simulated, "全降级必须标记 isSimulated");
    assert_eq!(result.degrade_ratio, 1.0);
}
