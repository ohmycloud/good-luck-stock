//! FactPool LLM 提取（llm-extraction.ts）：3 个 agent 并行，各自独立 fallback。

use std::time::Duration;

use hws_core::types::*;

use super::parse::{extract_json_from_text, strip_thinking_tags, JsonExtractionMode};
use super::provider::{call_provider_text, ProviderMessage};

const LLM_CALL_TIMEOUT: Duration = Duration::from_secs(360);
const AGENT_FALLBACK_BUDGET: Duration = Duration::from_secs(15 * 60);
const EXTRACTION_MAX_TOKENS: u32 = 50_000;

const ANNOUNCEMENT_SYSTEM_PROMPT: &str = r#"你是一位专业的上市公司公告解析专家。你的任务是从公告标题和摘要中提取结构化事件信息。

你必须输出一个 JSON 数组，每个元素包含：
- company: 股票代码（如 "600519"）或公司名称
- eventType: 事件类型（如 "业绩预增"、"股东减持"、"重大合同"、"分红派息"、"增发配股"、"诉讼仲裁"、"高管变动" 等）
- magnitude: 影响程度描述（"大幅超预期"、"符合预期"、"低于预期"、"重大变更" 等）
- sentiment: 情绪分数 -1.0 到 1.0（正面=正值，负面=负值）
- keyMetrics: 关键指标字典（如 {"revenue_growth": 0.35}），没有则为空对象 {}
- riskFlags: 风险标记数组（如 ["应收账款增长较快"]），没有则为空数组 []
- confidence: 置信度 0-1

只输出 JSON，不要添加其他文本。如果没有有意义的公告，输出空数组 []。"#;

const NEWS_IMPACT_SYSTEM_PROMPT: &str = r#"你是一位专业的行业新闻影响分析师。你的任务是评估新闻的市场影响。

你必须输出一个 JSON 数组，每个元素包含：
- topic: 新闻主题
- impactDirection: "利好" | "利空" | "中性"
- impactLevel: "重大" | "中等" | "轻微"
- affectedSectors: 受影响行业数组（如 ["新能源汽车", "锂电池"]）
- affectedStocks: 可能受影响的股票代码数组（如 ["300750"]），不确定则为空数组
- timeHorizon: "短期" | "中期" | "长期"
- confidence: 置信度 0-1

只输出 JSON，不要添加其他文本。如果没有有意义的新闻，输出空数组 []。"#;

const SENTIMENT_SYSTEM_PROMPT: &str = r#"你是一位社交媒体舆情分析专家。你的任务是从热门话题和讨论中量化市场情绪。

你必须输出一个 JSON 对象，包含：
- overallSentiment: 总体情绪分数 -1.0 到 1.0
- bullRatio: 看多比例 0-1
- bearRatio: 看空比例 0-1
- neutralRatio: 中性比例 0-1（三者之和应为 1.0）
- hotTopics: 热门话题数组（最多 10 个）
- sentimentChange24h: 24小时情绪变化 -1.0 到 1.0
- herdingSignal: "none" | "moderate" | "extreme"（羊群效应信号）

只输出 JSON 对象，不要添加其他文本。"#;

#[derive(Clone)]
struct Candidate<'a> {
    provider: &'a AIProvider,
    model_id: String,
}

fn provider_usable(p: &AIProvider) -> bool {
    p.enabled && !p.base_url.is_empty() && !p.api_key.is_empty()
}

/// pickPrimaryCandidate：per-agent 分配 → 第一个可用 provider 的第一个模型。
fn pick_primary_candidate<'a>(
    agent_id: ExtractionAgentId,
    ai_config: &'a AIConfig,
) -> Option<Candidate<'a>> {
    let agent_config = ai_config.extraction_agents.iter().find(|a| a.agent_id == agent_id);
    if let Some(model_ref) = agent_config.and_then(|a| a.assigned_model.as_ref()) {
        let provider = ai_config
            .providers
            .iter()
            .find(|p| p.id == model_ref.provider_id && provider_usable(p));
        if let Some(provider) = provider {
            if provider.models.contains(&model_ref.model_id)
                && !super::is_unsupported_candidate(&provider.name, &model_ref.model_id)
            {
                return Some(Candidate { provider, model_id: model_ref.model_id.clone() });
            }
        }
        tracing::warn!("Agent {agent_id:?} 分配的模型不可用，将使用 fallback");
    }
    for provider in &ai_config.providers {
        if !provider_usable(provider) {
            continue;
        }
        if let Some(model_id) = provider
            .models
            .iter()
            .find(|m| !super::is_unsupported_candidate(&provider.name, m))
        {
            return Some(Candidate { provider, model_id: model_id.clone() });
        }
    }
    None
}

fn build_fallback_candidates<'a>(
    ai_config: &'a AIConfig,
    exclude_provider_id: &str,
    exclude_model_id: &str,
) -> Vec<Candidate<'a>> {
    let mut candidates = vec![];
    for provider in &ai_config.providers {
        if !provider_usable(provider) {
            continue;
        }
        for model_id in &provider.models {
            if provider.id == exclude_provider_id && model_id == exclude_model_id {
                continue;
            }
            if super::is_unsupported_candidate(&provider.name, model_id) {
                continue;
            }
            candidates.push(Candidate { provider, model_id: model_id.clone() });
        }
    }
    candidates
}

async fn call_chat(
    provider: &AIProvider,
    model_id: &str,
    system: &str,
    user: &str,
) -> anyhow::Result<(String, u64)> {
    let response = call_provider_text(
        provider,
        model_id,
        &[
            ProviderMessage { role: "system".into(), content: system.into() },
            ProviderMessage { role: "user".into(), content: user.into() },
        ],
        provider.max_tokens.unwrap_or(EXTRACTION_MAX_TOKENS),
        0.2,
        "hws/StockAnalysis LLM-Extraction",
        LLM_CALL_TIMEOUT,
    )
    .await?;
    Ok((strip_thinking_tags(&response.content), response.latency_ms))
}

/// 单 agent 提取结果 + 调用日志。
struct AgentOutcome<T> {
    result: T,
    call_log: LLMCallLog,
}

/// 公告解析（doExtractAnnouncements）。
async fn extract_announcements(
    fp: &FactPool,
    provider: &AIProvider,
    model_id: &str,
) -> anyhow::Result<AgentOutcome<Vec<AnnouncementEvent>>> {
    const AGENT: &str = "announcement_parser";
    if fp.company_announcements.is_empty() {
        return Ok(AgentOutcome {
            result: vec![],
            call_log: ok_log(AGENT, model_id, 0),
        });
    }
    let sliced = &fp.company_announcements[..fp.company_announcements.len().min(30)];
    let text = sliced
        .iter()
        .enumerate()
        .map(|(i, a)| {
            format!(
                "{}. [{}] {}: {} ({})",
                i + 1,
                if a.code.is_empty() { "未知" } else { &a.code },
                a.name,
                a.title,
                a.published_at
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let user = format!("请分析以下 {} 条上市公司公告，提取结构化事件：\n\n{text}", sliced.len());
    let (content, latency_ms) =
        call_chat(provider, model_id, ANNOUNCEMENT_SYSTEM_PROMPT, &user).await?;

    // [P2-15] 宽松解析后逐字段校验（用 Value 中转，容忍缺省字段）
    let parsed: Option<Vec<serde_json::Value>> =
        extract_json_from_text(&content, JsonExtractionMode::ArrayFirst);
    let announcements: Vec<AnnouncementEvent> = parsed
        .clone()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| {
            let company = v.get("company")?.as_str()?.to_string();
            let event_type = v.get("eventType")?.as_str()?.to_string();
            if company.is_empty() || event_type.is_empty() {
                return None;
            }
            let sentiment = v.get("sentiment")?.as_f64()?;
            let confidence = v.get("confidence")?.as_f64()?;
            if !(-1.0..=1.0).contains(&sentiment) || !(0.0..=1.0).contains(&confidence) {
                return None;
            }
            Some(AnnouncementEvent {
                company,
                event_type,
                magnitude: v.get("magnitude").and_then(|m| m.as_str()).unwrap_or("").to_string(),
                sentiment,
                key_metrics: v
                    .get("keyMetrics")
                    .and_then(|m| serde_json::from_value(m.clone()).ok())
                    .unwrap_or_default(),
                risk_flags: v
                    .get("riskFlags")
                    .and_then(|m| serde_json::from_value(m.clone()).ok())
                    .unwrap_or_default(),
                confidence,
            })
        })
        .collect();

    // P2-B2: 有数据或解析出合法空数组都算成功
    let success = !announcements.is_empty() || parsed.is_some_and(|p| p.is_empty());
    Ok(AgentOutcome {
        result: announcements,
        call_log: LLMCallLog {
            agent: AGENT.into(),
            model: model_id.into(),
            latency_ms: latency_ms as f64,
            success,
            error: (!success)
                .then(|| format!("LLM 返回内容无法解析为有效公告（原始长度={}）", content.len())),
        },
    })
}

/// 新闻影响分析（doExtractNewsImpact）。
async fn extract_news_impact(
    fp: &FactPool,
    provider: &AIProvider,
    model_id: &str,
) -> anyhow::Result<AgentOutcome<Vec<NewsImpactEvent>>> {
    const AGENT: &str = "news_impact_analyzer";
    let all_news: Vec<String> = fp
        .policy_events
        .iter()
        .map(|e| format!("[政策] {}: {}", e.title, e.raw_text.chars().take(200).collect::<String>()))
        .chain(fp.industry_news.iter().map(|n| {
            format!("[行业] {}: {}", n.title, n.raw_summary.chars().take(200).collect::<String>())
        }))
        .collect();
    if all_news.is_empty() {
        return Ok(AgentOutcome { result: vec![], call_log: ok_log(AGENT, model_id, 0) });
    }
    let sliced = &all_news[..all_news.len().min(30)];
    let text = sliced
        .iter()
        .enumerate()
        .map(|(i, n)| format!("{}. {n}", i + 1))
        .collect::<Vec<_>>()
        .join("\n");
    let user = format!("请分析以下 {} 条新闻的市场影响：\n\n{text}", sliced.len());
    let (content, latency_ms) =
        call_chat(provider, model_id, NEWS_IMPACT_SYSTEM_PROMPT, &user).await?;

    let parsed: Option<Vec<serde_json::Value>> =
        extract_json_from_text(&content, JsonExtractionMode::ArrayFirst);
    let news_impacts: Vec<NewsImpactEvent> = parsed
        .clone()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| {
            // topic 是 string、impactDirection 合法、confidence 是数字才保留
            v.get("topic")?.as_str()?;
            v.get("confidence")?.as_f64()?;
            serde_json::from_value(v).ok()
        })
        .collect();

    let success = !news_impacts.is_empty() || parsed.is_some_and(|p| p.is_empty());
    Ok(AgentOutcome {
        result: news_impacts,
        call_log: LLMCallLog {
            agent: AGENT.into(),
            model: model_id.into(),
            latency_ms: latency_ms as f64,
            success,
            error: (!success)
                .then(|| format!("LLM 返回内容无法解析为有效新闻影响（原始长度={}）", content.len())),
        },
    })
}

/// 舆情情感分析（doExtractSentiment）。
async fn extract_sentiment(
    fp: &FactPool,
    provider: &AIProvider,
    model_id: &str,
) -> anyhow::Result<AgentOutcome<Option<SentimentIndex>>> {
    const AGENT: &str = "sentiment_analyzer";
    if fp.social_sentiment.is_empty() {
        return Ok(AgentOutcome { result: None, call_log: ok_log(AGENT, model_id, 0) });
    }
    let text = fp
        .social_sentiment
        .iter()
        .map(|s| {
            format!(
                "[{}/{}] {}; 热门话题: {}; 多空比: 多{}/空{}/中{}",
                enum_str(&s.platform),
                enum_str(&s.source_kind),
                s.summary,
                s.hot_topics.join(", "),
                s.overall_bull_bear_ratio.bull,
                s.overall_bull_bear_ratio.bear,
                s.overall_bull_bear_ratio.neutral
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let user = format!("请分析以下社交媒体数据的市场情绪：\n\n{text}");
    let (content, latency_ms) =
        call_chat(provider, model_id, SENTIMENT_SYSTEM_PROMPT, &user).await?;

    let parsed: Option<serde_json::Value> =
        extract_json_from_text(&content, JsonExtractionMode::ObjectFirst);
    let sentiment_index = parsed.and_then(|v| {
        let overall = v.get("overallSentiment")?.as_f64()?;
        let mut bull = v.get("bullRatio").and_then(|x| x.as_f64()).unwrap_or(0.5);
        let mut bear = v.get("bearRatio").and_then(|x| x.as_f64()).unwrap_or(0.3);
        let mut neutral = v.get("neutralRatio").and_then(|x| x.as_f64()).unwrap_or(0.2);
        // [P2-14] 归一化
        let total = bull + bear + neutral;
        if total > 0.0 && (total - 1.0).abs() > 0.001 {
            bull /= total;
            bear /= total;
            neutral /= total;
        }
        let herding = match v.get("herdingSignal").and_then(|x| x.as_str()) {
            Some("moderate") => HerdingSignal::Moderate,
            Some("extreme") => HerdingSignal::Extreme,
            _ => HerdingSignal::None,
        };
        Some(SentimentIndex {
            overall_sentiment: overall.clamp(-1.0, 1.0),
            bull_ratio: bull,
            bear_ratio: bear,
            neutral_ratio: neutral,
            hot_topics: v
                .get("hotTopics")
                .and_then(|x| serde_json::from_value(x.clone()).ok())
                .unwrap_or_default(),
            sentiment_change_24h: v
                .get("sentimentChange24h")
                .and_then(|x| x.as_f64())
                .map(|x| x.clamp(-1.0, 1.0))
                .unwrap_or(0.0),
            herding_signal: herding,
        })
    });

    let success = sentiment_index.is_some();
    Ok(AgentOutcome {
        result: sentiment_index,
        call_log: LLMCallLog {
            agent: AGENT.into(),
            model: model_id.into(),
            latency_ms: latency_ms as f64,
            success,
            error: (!success)
                .then(|| format!("LLM 返回内容无法解析为有效情感指数（原始长度={}）", content.len())),
        },
    })
}

fn ok_log(agent: &str, model: &str, latency_ms: u64) -> LLMCallLog {
    LLMCallLog {
        agent: agent.into(),
        model: model.into(),
        latency_ms: latency_ms as f64,
        success: true,
        error: None,
    }
}

fn enum_str<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|j| j.as_str().map(String::from))
        .unwrap_or_default()
}

/// 单 agent：主候选 → fallback 链（总预算 15 分钟）。
async fn run_agent_with_fallback<T, F, Fut>(
    agent_id: ExtractionAgentId,
    agent_name: &str,
    ai_config: &AIConfig,
    empty: T,
    call_fn: F,
) -> AgentOutcome<T>
where
    T: Clone,
    F: Fn(AIProvider, String) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<AgentOutcome<T>>>,
{
    let agent_config = ai_config.extraction_agents.iter().find(|a| a.agent_id == agent_id);
    if agent_config.is_some_and(|a| !a.enabled) {
        return AgentOutcome { result: empty, call_log: ok_log(agent_name, "disabled", 0) };
    }
    let Some(primary) = pick_primary_candidate(agent_id, ai_config) else {
        return AgentOutcome {
            result: empty,
            call_log: LLMCallLog {
                agent: agent_name.into(),
                model: "none".into(),
                latency_ms: 0.0,
                success: false,
                error: Some("无可用模型".into()),
            },
        };
    };
    let fallbacks = build_fallback_candidates(ai_config, &primary.provider.id, &primary.model_id);
    let candidates: Vec<Candidate> = std::iter::once(primary).chain(fallbacks).collect();
    let started = std::time::Instant::now();

    let total = candidates.len();
    let mut last_model = String::new();
    for (i, candidate) in candidates.into_iter().enumerate() {
        if started.elapsed() >= AGENT_FALLBACK_BUDGET {
            tracing::error!("Agent {agent_name} fallback 总预算超时");
            break;
        }
        last_model = candidate.model_id.clone();
        match call_fn(candidate.provider.clone(), candidate.model_id.clone()).await {
            Ok(outcome) if outcome.call_log.success => {
                if i > 0 {
                    tracing::info!("Agent {agent_name} fallback[{i}] 成功");
                }
                return outcome;
            }
            Ok(_) => {
                tracing::warn!("Agent {agent_name} 候选 {i} 解析失败，尝试下一个");
            }
            Err(e) => {
                tracing::warn!("Agent {agent_name} 候选 {i} 调用失败: {e}");
            }
        }
    }
    AgentOutcome {
        result: empty,
        call_log: LLMCallLog {
            agent: agent_name.into(),
            model: last_model,
            latency_ms: 0.0,
            success: false,
            error: Some(format!("所有 {total} 个候选模型均失败")),
        },
    }
}

/// runLLMExtraction：3 个 agent 并行。extracted_at 由调用方传入（可测试性）。
pub async fn run_llm_extraction(
    fact_pool: &FactPool,
    ai_config: &AIConfig,
    extracted_at: &str,
) -> LLMExtractionResult {
    let has_provider = ai_config
        .providers
        .iter()
        .any(|p| provider_usable(p) && !p.models.is_empty());
    if !has_provider {
        tracing::warn!("无可用 AI provider，跳过 LLM 信息提取");
        return LLMExtractionResult {
            extracted_at: extracted_at.to_string(),
            trade_date: fact_pool.trade_date.clone(),
            announcements: vec![],
            news_impacts: vec![],
            sentiment_index: None,
            llm_calls: vec![],
        };
    }

    let (ann, news, sent) = tokio::join!(
        run_agent_with_fallback(
            ExtractionAgentId::AnnouncementParser,
            "announcement_parser",
            ai_config,
            vec![],
            |p, m| async move { extract_announcements(fact_pool, &p, &m).await },
        ),
        run_agent_with_fallback(
            ExtractionAgentId::NewsImpactAnalyzer,
            "news_impact_analyzer",
            ai_config,
            vec![],
            |p, m| async move { extract_news_impact(fact_pool, &p, &m).await },
        ),
        run_agent_with_fallback(
            ExtractionAgentId::SentimentAnalyzer,
            "sentiment_analyzer",
            ai_config,
            None,
            |p, m| async move { extract_sentiment(fact_pool, &p, &m).await },
        ),
    );

    LLMExtractionResult {
        extracted_at: extracted_at.to_string(),
        trade_date: fact_pool.trade_date.clone(),
        announcements: ann.result,
        news_impacts: news.result,
        sentiment_index: sent.result,
        llm_calls: vec![ann.call_log, news.call_log, sent.call_log],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(id: &str, models: &[&str], enabled: bool) -> AIProvider {
        AIProvider {
            id: id.into(),
            name: id.into(),
            base_url: "https://example.com/v1".into(),
            api_key: "sk-test".into(),
            models: models.iter().map(|m| m.to_string()).collect(),
            concurrency: 3,
            max_tokens: None,
            enabled,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn config_with(providers: Vec<AIProvider>, agents: Vec<ExtractionAgentConfig>) -> AIConfig {
        AIConfig {
            version: 1,
            updated_at: String::new(),
            providers,
            experts: vec![],
            layer_assignments: vec![],
            extraction_agents: agents,
        }
    }

    #[test]
    fn primary_candidate_prefers_assignment() {
        let config = config_with(
            vec![provider("p1", &["m1"], true), provider("p2", &["m2"], true)],
            vec![ExtractionAgentConfig {
                agent_id: ExtractionAgentId::AnnouncementParser,
                label: "公告".into(),
                assigned_model: Some(AIModelRef {
                    provider_id: "p2".into(),
                    provider_name: "p2".into(),
                    model_id: "m2".into(),
                    display_name: "m2 (p2)".into(),
                }),
                enabled: true,
            }],
        );
        let c = pick_primary_candidate(ExtractionAgentId::AnnouncementParser, &config).unwrap();
        assert_eq!(c.provider.id, "p2");
        assert_eq!(c.model_id, "m2");
        // 未分配的 agent 回退第一个可用 provider
        let c = pick_primary_candidate(ExtractionAgentId::SentimentAnalyzer, &config).unwrap();
        assert_eq!(c.provider.id, "p1");
    }

    #[test]
    fn assignment_to_disabled_provider_falls_back() {
        let config = config_with(
            vec![provider("p1", &["m1"], false), provider("p2", &["m2"], true)],
            vec![ExtractionAgentConfig {
                agent_id: ExtractionAgentId::AnnouncementParser,
                label: "公告".into(),
                assigned_model: Some(AIModelRef {
                    provider_id: "p1".into(),
                    provider_name: "p1".into(),
                    model_id: "m1".into(),
                    display_name: "m1 (p1)".into(),
                }),
                enabled: true,
            }],
        );
        let c = pick_primary_candidate(ExtractionAgentId::AnnouncementParser, &config).unwrap();
        assert_eq!(c.provider.id, "p2");
    }

    #[test]
    fn fallback_candidates_exclude_primary_and_unsupported() {
        let config = config_with(
            vec![
                provider("p1", &["m1", "m1b"], true),
                provider("OpenCodeGo", &["GLM-5", "ok-model"], true),
            ],
            vec![],
        );
        let fallbacks = build_fallback_candidates(&config, "p1", "m1");
        let ids: Vec<String> =
            fallbacks.iter().map(|c| format!("{}/{}", c.provider.id, c.model_id)).collect();
        assert!(ids.contains(&"p1/m1b".to_string()));
        assert!(ids.contains(&"OpenCodeGo/ok-model".to_string()));
        assert!(!ids.contains(&"p1/m1".to_string())); // 排除主候选
        assert!(!ids.contains(&"OpenCodeGo/GLM-5".to_string())); // 不支持列表
    }

    #[tokio::test]
    async fn extraction_without_providers_returns_empty() {
        let config = config_with(vec![provider("p1", &["m1"], false)], vec![]);
        let fp = FactPool {
            updated_at: String::new(),
            trade_date: "2026-07-14".into(),
            macro_data: None,
            policy_events: vec![],
            company_announcements: vec![],
            industry_news: vec![],
            social_sentiment: vec![],
            global_markets: None,
            price_volume_extras: None,
            data_quality: None,
            agent_logs: vec![],
        };
        let result = run_llm_extraction(&fp, &config, "2026-07-14T16:00:00Z").await;
        assert!(result.llm_calls.is_empty());
        assert!(result.announcements.is_empty());
        assert_eq!(result.trade_date, "2026-07-14");
    }
}
