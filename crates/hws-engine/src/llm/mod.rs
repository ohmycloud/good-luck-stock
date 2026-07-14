//! LLM 层（移植自 llm-provider-adapter.ts / llm-inference.ts / llm-extraction.ts）。
//!
//! 模块划分：
//! - provider：OpenAI 兼容 HTTP 调用（+ Kimi coding 的 Anthropic 协议特例）
//! - parse：LLM 响应解析（think 标签剥离、JSON 提取、截断恢复）
//! - rules：15 个规则函数专家 + 规则降级投票（纯函数）
//! - prompt：专家 system/user prompt 组装（FactPool 摘要、K线摘要、记忆上下文）
//! - voting：45 专家投票编排（并发、熔断、fallback 链、聚合）
//! - extraction：3 个 FactPool 提取 agent

pub mod extraction;
pub mod parse;
pub mod prompt;
pub mod provider;
pub mod rules;
pub mod voting;

/// 已知不支持的 provider/model 组合（与 TS 版 UNSUPPORTED_CANDIDATES 一致）。
pub fn is_unsupported_candidate(provider_name: &str, model_id: &str) -> bool {
    matches!(
        format!("{provider_name}/{model_id}").as_str(),
        "OpenCodeGo/MiMo-V2-Pro" | "OpenCodeGo/GLM-5"
    )
}
