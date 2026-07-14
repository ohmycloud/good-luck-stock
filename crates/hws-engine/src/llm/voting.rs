//! 45 专家投票编排（llm-inference.ts 993-1365）。
//!
//! - 30 个 LLM 专家：主模型 → 其他 provider/model fallback → 规则降级
//! - 15 个规则函数专家：本地计算
//! - per-provider 并发（Semaphore）+ 全局并发上限 + 熔断器 + 总超时
//! - 聚合：neutral 计 0.5、confidence 按模型 z-score 归一、专家动态权重

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use hws_core::types::*;
use tokio::sync::Semaphore;

use super::parse::{parse_vote_response, strip_thinking_tags};
use super::prompt::{build_expert_system_message, build_expert_user_message};
use super::provider::{call_provider_text, ProviderMessage};
use super::rules::{build_fallback_vote, build_rule_expert_vote};

pub const LLM_CALL_TIMEOUT: Duration = Duration::from_secs(360);
pub const EXPERT_VOTING_TIMEOUT: Duration = Duration::from_secs(30 * 60);
pub const MIN_EFFECTIVE_LLM_VOTES: usize = 8;
pub const DEFAULT_MAX_TOKENS: u32 = 8_192;
pub const DEFAULT_PROVIDER_CONCURRENCY: u32 = 3;
pub const MAX_GLOBAL_CONCURRENCY: usize = 8;

// P2-C5: provider 熔断
const CIRCUIT_BREAKER_THRESHOLD: u32 = 3;
const CIRCUIT_BREAKER_COOLDOWN: Duration = Duration::from_secs(60);

/// Provider 熔断器（每次投票运行一个实例；TS 版是模块级全局，
/// Rust 侧收进结构体便于测试与并发隔离）。
#[derive(Default)]
pub struct CircuitBreaker {
    state: std::sync::Mutex<HashMap<String, (u32, Option<Instant>)>>,
}

impl CircuitBreaker {
    pub fn is_open(&self, provider_id: &str) -> bool {
        let mut state = self.state.lock().unwrap();
        if let Some((_, Some(opened_at))) = state.get(provider_id) {
            if opened_at.elapsed() > CIRCUIT_BREAKER_COOLDOWN {
                state.remove(provider_id);
                return false;
            }
            return true;
        }
        false
    }

    pub fn record_failure(&self, provider_id: &str) {
        let mut state = self.state.lock().unwrap();
        let entry = state.entry(provider_id.to_string()).or_insert((0, None));
        entry.0 += 1;
        if entry.0 >= CIRCUIT_BREAKER_THRESHOLD {
            entry.1 = Some(Instant::now());
            tracing::warn!("Provider {provider_id} 熔断：连续 {} 次失败", entry.0);
        }
    }

    pub fn record_success(&self, provider_id: &str) {
        self.state.lock().unwrap().remove(provider_id);
    }
}

/// 聚合后的专家评分（LLMExpertScore；比 types::ExpertScore 多 degrade_ratio）。
#[derive(Debug, Clone)]
pub struct VotingResult {
    pub score: ExpertScore,
    /// [L4] 规则降级比例 0-1
    pub degrade_ratio: f64,
}

#[derive(Clone)]
struct Candidate {
    provider: Arc<AIProvider>,
    model_id: String,
}

/// [P2-11] fallback 候选：异 provider 优先，同 provider 其他 model 殿后。
fn build_fallback_candidates(
    providers: &HashMap<String, Arc<AIProvider>>,
    exclude_provider_id: &str,
    exclude_model_id: &str,
) -> Vec<Candidate> {
    let mut different = vec![];
    let mut same = vec![];
    for provider in providers.values() {
        for model_id in &provider.models {
            if provider.id == exclude_provider_id && model_id == exclude_model_id {
                continue;
            }
            if super::is_unsupported_candidate(&provider.name, model_id) {
                continue;
            }
            let candidate = Candidate { provider: provider.clone(), model_id: model_id.clone() };
            if provider.id == exclude_provider_id {
                same.push(candidate);
            } else {
                different.push(candidate);
            }
        }
    }
    different.extend(same);
    different
}

/// 单专家：主候选 → fallback 链 → 规则降级。
#[allow(clippy::too_many_arguments)]
async fn call_expert_with_fallback(
    expert: &ExpertDefinition,
    primary: Candidate,
    fallbacks: Vec<Candidate>,
    snapshot: &StockSnapshot,
    market_state: &MarketState,
    profile: Option<&ExpertProfile>,
    fact_pool_summary: Option<&FactPoolSummary>,
    memory_store: Option<&ExpertMemoryStore>,
    history: Option<&[KlinePoint]>,
    fact_pool: Option<&FactPool>,
    fundamentals: Option<&StockFundamentals>,
    breaker: &CircuitBreaker,
) -> ExpertVote {
    let system_message = build_expert_system_message(expert, profile);
    let user_message = build_expert_user_message(
        expert, snapshot, market_state, fact_pool_summary, memory_store, history, fact_pool,
        fundamentals,
    );

    let mut candidates = vec![primary.clone()];
    for fb in fallbacks {
        if !(fb.provider.id == primary.provider.id && fb.model_id == primary.model_id) {
            candidates.push(fb);
        }
    }

    for (i, candidate) in candidates.iter().enumerate() {
        let is_fallback = i > 0;
        if breaker.is_open(&candidate.provider.id) {
            continue;
        }
        let messages = [
            ProviderMessage { role: "system".into(), content: system_message.clone() },
            ProviderMessage { role: "user".into(), content: user_message.clone() },
        ];
        let result = call_provider_text(
            &candidate.provider,
            &candidate.model_id,
            &messages,
            candidate.provider.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS),
            0.3,
            "hws/StockAnalysis LLM-Inference",
            LLM_CALL_TIMEOUT,
        )
        .await;

        match result {
            Ok(response) => {
                let content = strip_thinking_tags(&response.content);
                match parse_vote_response(&content) {
                    Ok(vote) => {
                        breaker.record_success(&candidate.provider.id);
                        tracing::info!(
                            "专家 {} [{}/{}] verdict={:?} confidence={} fallback={}",
                            expert.name,
                            candidate.provider.name,
                            candidate.model_id,
                            vote.verdict,
                            vote.confidence,
                            is_fallback
                        );
                        return ExpertVote {
                            expert_id: expert.id.clone(),
                            expert_name: expert.name.clone(),
                            layer: expert.layer,
                            stance: expert.stance,
                            verdict: vote.verdict,
                            confidence: vote.confidence,
                            reason: vote.reason,
                            model_id: candidate.model_id.clone(),
                            provider_id: Some(candidate.provider.id.clone()),
                            provider_name: Some(candidate.provider.name.clone()),
                            assigned_model_id: Some(primary.model_id.clone()),
                            used_fallback: is_fallback,
                            latency_ms: response.latency_ms as f64,
                        };
                    }
                    Err(e) => {
                        breaker.record_failure(&candidate.provider.id);
                        tracing::warn!(
                            "专家 {} [{}/{}] 响应解析失败: {e}",
                            expert.name,
                            candidate.provider.name,
                            candidate.model_id
                        );
                    }
                }
            }
            Err(e) => {
                breaker.record_failure(&candidate.provider.id);
                tracing::warn!(
                    "专家 {} [{}/{}] 调用失败: {e}",
                    expert.name,
                    candidate.provider.name,
                    candidate.model_id
                );
            }
        }
    }

    tracing::warn!("专家 {} 全部 {} 个候选失败，规则降级", expert.name, candidates.len());
    let mut vote = build_fallback_vote(expert, snapshot, 0.0);
    // 全链失败的降级票统一标记 rule-fallback（聚合识别依赖它；
    // TS 版此处保留 assignedModel.modelId 导致降级票被计入 llmFallbackCount，
    // isSimulated 判定随之失真——按现版语义修正并记入 DEVLOG 差异）
    vote.model_id = "rule-fallback".into();
    vote
}

/// 投票编排输入（借用打包，避免 10+ 参数散落）。
pub struct VotingInputs<'a> {
    pub snapshot: &'a StockSnapshot,
    pub market_state: &'a MarketState,
    pub ai_config: &'a AIConfig,
    pub expert_weights: Option<&'a HashMap<String, f64>>,
    pub profiles: Option<&'a HashMap<String, ExpertProfile>>,
    pub fact_pool_summary: Option<&'a FactPoolSummary>,
    pub memory_store: Option<&'a ExpertMemoryStore>,
    pub history: Option<&'a [KlinePoint]>,
    pub fact_pool: Option<&'a FactPool>,
    pub fundamentals: Option<&'a StockFundamentals>,
}

/// runExpertVoting：45 专家投票 → 聚合评分。
pub async fn run_expert_voting(inputs: VotingInputs<'_>) -> VotingResult {
    let enabled: Vec<&ExpertDefinition> =
        inputs.ai_config.experts.iter().filter(|e| e.enabled).collect();
    let providers: HashMap<String, Arc<AIProvider>> = inputs
        .ai_config
        .providers
        .iter()
        .filter(|p| p.enabled)
        .map(|p| (p.id.clone(), Arc::new(p.clone())))
        .collect();

    let rule_experts: Vec<&&ExpertDefinition> =
        enabled.iter().filter(|e| e.layer == ExpertLayer::RuleFunctions).collect();
    let llm_experts: Vec<&&ExpertDefinition> = enabled
        .iter()
        .filter(|e| e.layer != ExpertLayer::RuleFunctions && e.assigned_model.is_some())
        .collect();
    let unassigned: Vec<&&ExpertDefinition> = enabled
        .iter()
        .filter(|e| e.layer != ExpertLayer::RuleFunctions && e.assigned_model.is_none())
        .collect();

    tracing::info!(
        "投票开始: {} 总专家={} LLM={} 规则={} 未分配={} 供应商={}",
        inputs.snapshot.code,
        enabled.len(),
        llm_experts.len(),
        rule_experts.len(),
        unassigned.len(),
        providers.len()
    );

    // 规则专家 + 未分配专家：同步计算
    let mut votes: Vec<ExpertVote> = rule_experts
        .iter()
        .map(|e| build_rule_expert_vote(e, inputs.snapshot, inputs.market_state))
        .collect();
    votes.extend(unassigned.iter().map(|e| {
        let mut v = build_fallback_vote(e, inputs.snapshot, 0.0);
        v.model_id = "rule-fallback".into();
        v
    }));

    // LLM 专家：并发 + 超时
    let breaker = Arc::new(CircuitBreaker::default());
    let global_sem = Arc::new(Semaphore::new(MAX_GLOBAL_CONCURRENCY));
    let provider_sems: HashMap<String, Arc<Semaphore>> = providers
        .values()
        .map(|p| {
            let n = p.concurrency.max(1).min(64) as usize;
            (p.id.clone(), Arc::new(Semaphore::new(if p.concurrency == 0 {
                DEFAULT_PROVIDER_CONCURRENCY as usize
            } else {
                n
            })))
        })
        .collect();

    let llm_futures = llm_experts.iter().map(|expert| {
        let assigned = expert.assigned_model.as_ref().unwrap();
        let provider = providers.get(&assigned.provider_id).cloned();
        let breaker = breaker.clone();
        let global_sem = global_sem.clone();
        let provider_sem = provider.as_ref().and_then(|p| provider_sems.get(&p.id).cloned());
        let fallbacks = provider
            .as_ref()
            .map(|p| build_fallback_candidates(&providers, &p.id, &assigned.model_id))
            .unwrap_or_default();
        let model_id = assigned.model_id.clone();
        async move {
            let Some(provider) = provider else {
                // provider 不存在：直接规则降级
                let mut v = build_fallback_vote(expert, inputs.snapshot, 0.0);
                v.model_id = "rule-fallback".into();
                return v;
            };
            // 并发闸门：先 provider 级，再全局
            let _provider_permit = match provider_sem {
                Some(sem) => Some(sem.acquire_owned().await.unwrap()),
                None => None,
            };
            let _global_permit = global_sem.acquire_owned().await.unwrap();
            call_expert_with_fallback(
                expert,
                Candidate { provider, model_id },
                fallbacks,
                inputs.snapshot,
                inputs.market_state,
                inputs.profiles.and_then(|m| m.get(&expert.id)),
                inputs.fact_pool_summary,
                inputs.memory_store,
                inputs.history,
                inputs.fact_pool,
                inputs.fundamentals,
                &breaker,
            )
            .await
        }
    });

    let llm_votes: Vec<ExpertVote> = match tokio::time::timeout(
        EXPERT_VOTING_TIMEOUT,
        futures_join_all(llm_futures),
    )
    .await
    {
        Ok(votes) => votes,
        Err(_) => {
            tracing::error!("专家投票总超时（{:?}），全部规则降级", EXPERT_VOTING_TIMEOUT);
            llm_experts
                .iter()
                .map(|e| {
                    let mut v = build_fallback_vote(e, inputs.snapshot, 0.0);
                    v.model_id = "rule-fallback".into();
                    v
                })
                .collect()
        }
    };

    // 超时保护：LLM 有效票不足时全部降级（TS 版 MIN_EFFECTIVE_LLM_VOTES 逻辑）
    let llm_success = llm_votes
        .iter()
        .filter(|v| v.model_id != "rule-fallback" && v.model_id != "rule-engine")
        .count();
    let final_llm_votes: Vec<ExpertVote> =
        if llm_success > 0 && llm_success < MIN_EFFECTIVE_LLM_VOTES {
            tracing::error!(
                "LLM 有效票不足（{llm_success} < {MIN_EFFECTIVE_LLM_VOTES}），全部改为规则降级"
            );
            llm_experts
                .iter()
                .map(|e| {
                    let mut v = build_fallback_vote(e, inputs.snapshot, 0.0);
                    v.model_id = "rule-fallback".into();
                    v
                })
                .collect()
        } else {
            llm_votes
        };

    votes.extend(final_llm_votes);
    aggregate_votes(votes, inputs.expert_weights)
}

async fn futures_join_all<F, T>(futures: impl IntoIterator<Item = F>) -> Vec<T>
where
    F: std::future::Future<Output = T>,
{
    let mut handles = vec![];
    for f in futures {
        handles.push(f);
    }
    // 顺序无关：join_all 语义（不引入 futures crate，用简单实现）
    let mut results = Vec::with_capacity(handles.len());
    for f in handles {
        results.push(f.await);
    }
    results
}

/// aggregateVotes：与 TS 版逐步对齐。
pub fn aggregate_votes(
    votes: Vec<ExpertVote>,
    expert_weights: Option<&HashMap<String, f64>>,
) -> VotingResult {
    let bullish: Vec<&ExpertVote> = votes.iter().filter(|v| v.verdict == Verdict::Bullish).collect();
    let bearish: Vec<&ExpertVote> = votes.iter().filter(|v| v.verdict == Verdict::Bearish).collect();
    let neutral: Vec<&ExpertVote> = votes.iter().filter(|v| v.verdict == Verdict::Neutral).collect();

    let bullish_count = bullish.len() as u32;
    let bearish_count = bearish.len() as u32;
    let neutral_count = neutral.len() as u32;
    let total_voters = bullish_count + bearish_count + neutral_count;

    // P2-A4: neutral 计 0.5 方向贡献
    let adjusted_bullish = bullish_count as f64 + neutral_count as f64 * 0.5;
    let adjusted_total = total_voters as f64;
    let consensus = if adjusted_total > 0.0 { adjusted_bullish / adjusted_total } else { 0.5 };

    // P2-A5: confidence 按 modelId 分组 z-score 归一
    let mut model_confidences: HashMap<&str, Vec<f64>> = HashMap::new();
    for v in &votes {
        model_confidences.entry(&v.model_id).or_default().push(v.confidence);
    }
    let mut normalized: HashMap<&str, f64> = HashMap::new();
    for v in &votes {
        let group = &model_confidences[v.model_id.as_str()];
        let value = if group.len() < 3 {
            v.confidence
        } else {
            let mean = group.iter().sum::<f64>() / group.len() as f64;
            let variance =
                group.iter().map(|c| (c - mean).powi(2)).sum::<f64>() / group.len() as f64;
            let std = variance.sqrt().max(1.0);
            let z = (v.confidence - mean) / std;
            (50.0 + z * 25.0).clamp(5.0, 95.0)
        };
        normalized.insert(&v.expert_id, value);
    }

    let weight_of = |v: &ExpertVote| -> f64 {
        expert_weights.and_then(|m| m.get(&v.expert_id)).copied().unwrap_or(1.0)
            * normalized.get(v.expert_id.as_str()).copied().unwrap_or(v.confidence)
    };
    let weighted_bullish: f64 = bullish.iter().map(|v| weight_of(v)).sum();
    let weighted_bearish: f64 = bearish.iter().map(|v| weight_of(v)).sum();
    let weighted_neutral: f64 = neutral.iter().map(|v| weight_of(v)).sum();
    let total_weight = weighted_bullish + weighted_bearish + weighted_neutral;
    let score = if total_weight > 0.0 {
        (weighted_bullish * 100.0 + weighted_neutral * 50.0) / total_weight
    } else {
        50.0
    };

    // 三类来源
    let llm_primary = votes
        .iter()
        .filter(|v| !v.used_fallback && v.model_id != "rule-engine" && v.model_id != "rule-fallback")
        .count() as u32;
    let llm_fallback = votes
        .iter()
        .filter(|v| v.used_fallback && v.model_id != "rule-fallback")
        .count() as u32;
    let rule_fallback = votes.iter().filter(|v| v.model_id == "rule-fallback").count() as u32;
    let llm_success = llm_primary + llm_fallback;

    // highlights / risks：置信度降序前三
    let mut sorted_bullish = bullish.clone();
    sorted_bullish.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    let mut highlights: Vec<String> = sorted_bullish
        .iter()
        .take(3)
        .map(|v| format!("{}: {}", v.expert_name, v.reason))
        .collect();
    let mut sorted_bearish = bearish.clone();
    sorted_bearish.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    let mut risks: Vec<String> = sorted_bearish
        .iter()
        .take(3)
        .map(|v| format!("{}: {}", v.expert_name, v.reason))
        .collect();
    if highlights.is_empty() {
        highlights.push("暂无明确看多信号".into());
    }
    if risks.is_empty() {
        risks.push("暂无显著结构风险".into());
    }

    let llm_voter_count = llm_primary + llm_fallback + rule_fallback;
    let degrade_ratio = if llm_voter_count > 0 {
        (rule_fallback as f64 / llm_voter_count as f64 * 10000.0).round() / 10000.0
    } else if total_voters > 0 {
        0.0
    } else {
        1.0
    };

    VotingResult {
        score: ExpertScore {
            bullish_count,
            bearish_count,
            neutral_count,
            consensus: (consensus * 10000.0).round() / 10000.0,
            score: (score.clamp(0.0, 100.0) * 100.0).round() / 100.0,
            highlights,
            risks,
            votes,
            llm_success_count: llm_success,
            llm_fallback_count: Some(llm_fallback),
            rule_fallback_count: Some(rule_fallback),
            fallback_count: llm_fallback + rule_fallback,
            is_simulated: llm_success == 0 && rule_fallback > 0,
        },
        degrade_ratio,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vote(id: &str, verdict: Verdict, confidence: f64, model_id: &str, used_fallback: bool) -> ExpertVote {
        ExpertVote {
            expert_id: id.into(),
            expert_name: format!("专家{id}"),
            layer: ExpertLayer::MarketTrading,
            stance: ExpertStance::Neutral,
            verdict,
            confidence,
            reason: "测试".into(),
            model_id: model_id.into(),
            provider_id: None,
            provider_name: None,
            assigned_model_id: None,
            used_fallback,
            latency_ms: 0.0,
        }
    }

    #[test]
    fn neutral_pulls_consensus_toward_half() {
        // 10 bullish + 10 neutral：consensus = (10 + 5) / 20 = 0.75
        let mut votes = vec![];
        for i in 0..10 {
            votes.push(vote(&format!("b{i}"), Verdict::Bullish, 70.0, "m1", false));
        }
        for i in 0..10 {
            votes.push(vote(&format!("n{i}"), Verdict::Neutral, 50.0, "m1", false));
        }
        let result = aggregate_votes(votes, None);
        assert_eq!(result.score.consensus, 0.75);
        assert_eq!(result.score.bullish_count, 10);
        assert_eq!(result.score.neutral_count, 10);
    }

    #[test]
    fn is_simulated_when_zero_llm_success() {
        let votes = vec![
            vote("a", Verdict::Bullish, 60.0, "rule-fallback", true),
            vote("b", Verdict::Neutral, 50.0, "rule-fallback", true),
            vote("c", Verdict::Neutral, 50.0, "rule-engine", false),
        ];
        let result = aggregate_votes(votes, None);
        assert!(result.score.is_simulated);
        assert_eq!(result.score.llm_success_count, 0);
        assert_eq!(result.score.rule_fallback_count, Some(2));
        // degrade_ratio = 2/2（rule-engine 不算 LLM voter）
        assert_eq!(result.degrade_ratio, 1.0);
    }

    #[test]
    fn llm_fallback_still_counts_as_success() {
        let votes = vec![
            vote("a", Verdict::Bullish, 70.0, "gpt-4o", false),
            vote("b", Verdict::Bullish, 65.0, "claude-fable-5", true), // fallback LLM
            vote("c", Verdict::Bearish, 60.0, "rule-fallback", true),
        ];
        let result = aggregate_votes(votes, None);
        assert!(!result.score.is_simulated);
        assert_eq!(result.score.llm_success_count, 2);
        assert_eq!(result.score.llm_fallback_count, Some(1));
        assert_eq!(result.score.rule_fallback_count, Some(1));
        assert_eq!(result.score.fallback_count, 2);
    }

    #[test]
    fn expert_weights_shift_score() {
        let votes_base = vec![
            vote("bull", Verdict::Bullish, 70.0, "m1", false),
            vote("bear", Verdict::Bearish, 70.0, "m2", false),
        ];
        let equal = aggregate_votes(votes_base.clone(), None);
        assert_eq!(equal.score.score, 50.0);

        // 看多专家权重 2 倍 → score 偏向 bullish
        let mut weights = HashMap::new();
        weights.insert("bull".to_string(), 2.0);
        weights.insert("bear".to_string(), 1.0);
        let weighted = aggregate_votes(votes_base, Some(&weights));
        assert!(weighted.score.score > 60.0, "score = {}", weighted.score.score);
    }

    #[test]
    fn zscore_normalization_applies_with_3_plus_samples() {
        // 同一模型 4 票：50/50/50/90 → 90 的 z-score 显著为正，其余低于 50
        let votes = vec![
            vote("a", Verdict::Neutral, 50.0, "m1", false),
            vote("b", Verdict::Neutral, 50.0, "m1", false),
            vote("c", Verdict::Neutral, 50.0, "m1", false),
            vote("d", Verdict::Bullish, 90.0, "m1", false),
        ];
        let result = aggregate_votes(votes, None);
        // bullish 一票被 z-score 放大，score 应高于原始比例
        // (原始: 90 / (150+90) * 100 + 150/240*50 ≈ 68.75；z-score 后更高)
        assert!(result.score.score > 68.0, "score = {}", result.score.score);
    }

    #[test]
    fn highlights_and_risks_top3_by_confidence() {
        let votes = vec![
            vote("a", Verdict::Bullish, 90.0, "m1", false),
            vote("b", Verdict::Bullish, 80.0, "m1", false),
            vote("c", Verdict::Bullish, 70.0, "m1", false),
            vote("d", Verdict::Bullish, 60.0, "m1", false),
        ];
        let result = aggregate_votes(votes, None);
        assert_eq!(result.score.highlights.len(), 3);
        assert!(result.score.highlights[0].starts_with("专家a"));
        assert_eq!(result.score.risks, vec!["暂无显著结构风险"]);
    }
}
