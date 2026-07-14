//! LLM 提供商适配器（llm-provider-adapter.ts）。
//!
//! OpenAI 兼容 `/chat/completions` 为主；Kimi coding 模型走 Anthropic
//! `/v1/messages` 协议（与 TS 版特例一致）。

use std::time::{Duration, Instant};

use hws_core::types::AIProvider;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize)]
pub struct ProviderMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub struct ProviderUsage {
    #[serde(default)]
    pub prompt_tokens: Option<u64>,
    #[serde(default)]
    pub completion_tokens: Option<u64>,
    #[serde(default)]
    pub total_tokens: Option<u64>,
    // Anthropic 风格
    #[serde(default)]
    pub input_tokens: Option<u64>,
    #[serde(default)]
    pub output_tokens: Option<u64>,
}

impl ProviderUsage {
    /// normalizeUsage：prompt/completion 兼容 input/output 命名。
    pub fn normalized(&self) -> (Option<u64>, Option<u64>, u64) {
        let prompt = self.prompt_tokens.or(self.input_tokens);
        let completion = self.completion_tokens.or(self.output_tokens);
        let total = self
            .total_tokens
            .unwrap_or(prompt.unwrap_or(0) + completion.unwrap_or(0));
        (prompt, completion, total)
    }
}

#[derive(Debug, Clone)]
pub struct ProviderTextResponse {
    pub content: String,
    pub reasoning_content: Option<String>,
    pub usage: Option<ProviderUsage>,
    pub latency_ms: u64,
}

pub fn is_kimi_coding_model(provider: &AIProvider, model_id: &str) -> bool {
    provider.base_url.contains("api.kimi.com/coding") && model_id == "kimi-for-coding"
}

pub fn build_anthropic_messages_url(base_url: &str) -> String {
    let normalized = base_url.trim_end_matches('/');
    if normalized.ends_with("/v1") {
        format!("{normalized}/messages")
    } else {
        format!("{normalized}/v1/messages")
    }
}

fn client(timeout: Duration) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .expect("reqwest client")
}

/// callProviderText：单次文本补全调用。
pub async fn call_provider_text(
    provider: &AIProvider,
    model_id: &str,
    messages: &[ProviderMessage],
    max_tokens: u32,
    temperature: f64,
    user_agent: &str,
    timeout: Duration,
) -> anyhow::Result<ProviderTextResponse> {
    let start = Instant::now();
    let http = client(timeout);

    if is_kimi_coding_model(provider, model_id) {
        // Anthropic messages 协议
        let system: Vec<&str> = messages
            .iter()
            .filter(|m| m.role == "system")
            .map(|m| m.content.as_str())
            .collect();
        let anthropic_messages: Vec<serde_json::Value> = messages
            .iter()
            .filter(|m| m.role != "system")
            .map(|m| {
                serde_json::json!({
                    "role": if m.role == "assistant" { "assistant" } else { "user" },
                    "content": m.content,
                })
            })
            .collect();

        let mut body = serde_json::json!({
            "model": model_id,
            "messages": anthropic_messages,
            "max_tokens": max_tokens,
            "temperature": temperature,
        });
        if !system.is_empty() {
            body["system"] = serde_json::Value::String(system.join("\n\n"));
        }

        let response = http
            .post(build_anthropic_messages_url(&provider.base_url))
            .header("Content-Type", "application/json")
            .header("User-Agent", user_agent)
            .header("Authorization", format!("Bearer {}", provider.api_key))
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send()
            .await?;
        let latency_ms = start.elapsed().as_millis() as u64;
        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_else(|_| "unknown".into());
            anyhow::bail!("HTTP {}: {}", status.as_u16(), &text[..text.len().min(200)]);
        }

        #[derive(Deserialize)]
        struct AnthropicBlock {
            #[serde(rename = "type", default)]
            block_type: Option<String>,
            #[serde(default)]
            text: Option<String>,
        }
        #[derive(Deserialize)]
        struct AnthropicResponse {
            #[serde(default)]
            content: Vec<AnthropicBlock>,
            #[serde(default)]
            usage: Option<ProviderUsage>,
        }
        let data: AnthropicResponse = response.json().await?;
        let content = data
            .content
            .iter()
            .filter(|b| b.block_type.as_deref() == Some("text"))
            .filter_map(|b| b.text.as_deref().map(str::trim))
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        return Ok(ProviderTextResponse {
            content,
            reasoning_content: None,
            usage: data.usage,
            latency_ms,
        });
    }

    // OpenAI 兼容
    let base_url = provider.base_url.trim_end_matches('/');
    let response = http
        .post(format!("{base_url}/chat/completions"))
        .header("Content-Type", "application/json")
        .header("User-Agent", user_agent)
        .header("Authorization", format!("Bearer {}", provider.api_key))
        .json(&serde_json::json!({
            "model": model_id,
            "messages": messages,
            "max_tokens": max_tokens,
            "temperature": temperature,
        }))
        .send()
        .await?;
    let latency_ms = start.elapsed().as_millis() as u64;
    let status = response.status();
    if !status.is_success() {
        let text = response.text().await.unwrap_or_else(|_| "unknown".into());
        anyhow::bail!("HTTP {}: {}", status.as_u16(), &text[..text.len().min(200)]);
    }

    #[derive(Deserialize)]
    struct ChoiceMessage {
        #[serde(default)]
        content: Option<String>,
        #[serde(default)]
        reasoning_content: Option<String>,
    }
    #[derive(Deserialize)]
    struct Choice {
        #[serde(default)]
        message: Option<ChoiceMessage>,
    }
    #[derive(Deserialize)]
    struct ChatResponse {
        #[serde(default)]
        choices: Vec<Choice>,
        #[serde(default)]
        usage: Option<ProviderUsage>,
    }
    let data: ChatResponse = response.json().await?;
    let message = data.choices.first().and_then(|c| c.message.as_ref());
    Ok(ProviderTextResponse {
        content: message.and_then(|m| m.content.clone()).unwrap_or_default(),
        reasoning_content: message.and_then(|m| m.reasoning_content.clone()),
        usage: data.usage,
        latency_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anthropic_url_building() {
        assert_eq!(
            build_anthropic_messages_url("https://api.kimi.com/coding/v1"),
            "https://api.kimi.com/coding/v1/messages"
        );
        assert_eq!(
            build_anthropic_messages_url("https://api.kimi.com/coding/"),
            "https://api.kimi.com/coding/v1/messages"
        );
    }

    #[test]
    fn usage_normalization() {
        let anthropic = ProviderUsage {
            input_tokens: Some(100),
            output_tokens: Some(50),
            ..Default::default()
        };
        assert_eq!(anthropic.normalized(), (Some(100), Some(50), 150));
        let openai = ProviderUsage {
            prompt_tokens: Some(80),
            completion_tokens: Some(20),
            total_tokens: Some(100),
            ..Default::default()
        };
        assert_eq!(openai.normalized(), (Some(80), Some(20), 100));
    }
}
