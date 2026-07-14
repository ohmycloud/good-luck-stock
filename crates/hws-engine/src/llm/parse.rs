//! LLM 响应解析（llm-inference.ts 727-795 + llm-extraction.ts 78-154）。

use serde::de::DeserializeOwned;

use hws_core::types::Verdict;

/// P1-9: 剥离 `<think>...</think>` 块。
pub fn strip_thinking_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let lower = rest.to_lowercase();
        let Some(start) = lower.find("<think>") else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        let after_lower = lower[start..].to_string();
        if let Some(end) = after_lower.find("</think>") {
            rest = &after[end + "</think>".len()..];
        } else {
            // 未闭合：丢弃剩余（与 TS 正则非贪婪失配时保留不同，
            // 但未闭合 think 意味着截断，剩余内容不可信）
            break;
        }
    }
    out.trim().to_string()
}

/// [L3] 括号平衡提取第一个完整 JSON 结构（支持字符串内转义）。
pub fn extract_balanced_json(text: &str, open: char, close: char) -> Option<&str> {
    let bytes = text.as_bytes();
    let start = text.find(open)?;
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escape = false;
    for (i, &b) in bytes.iter().enumerate().skip(start) {
        let ch = b as char;
        if escape {
            escape = false;
            continue;
        }
        if ch == '\\' && in_string {
            escape = true;
            continue;
        }
        if ch == '"' {
            in_string = !in_string;
            continue;
        }
        if in_string {
            continue;
        }
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return Some(&text[start..=i]);
            }
        }
    }
    None
}

/// [P2-12] 从截断的 JSON 数组文本中逐元素恢复。
pub fn recover_array_items<T: DeserializeOwned>(text: &str) -> Vec<T> {
    let mut items = vec![];
    let mut pos = 0;
    while pos < text.len() {
        let Some(rel_start) = text[pos..].find('{') else { break };
        let start = pos + rel_start;
        let Some(fragment) = extract_balanced_json(&text[start..], '{', '}') else { break };
        if let Ok(item) = serde_json::from_str::<T>(fragment) {
            items.push(item);
        }
        pos = start + fragment.len();
    }
    items
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonExtractionMode {
    ObjectFirst,
    ArrayFirst,
}

/// 从 LLM 文本提取 JSON（代码块 → 平衡匹配 → 逐元素恢复）。
pub fn extract_json_from_text<T: DeserializeOwned>(
    text: &str,
    mode: JsonExtractionMode,
) -> Option<T> {
    // ```json ... ``` 代码块
    let json_str = extract_code_block(text).unwrap_or(text);

    let candidate = match mode {
        JsonExtractionMode::ObjectFirst => extract_balanced_json(json_str, '{', '}')
            .or_else(|| extract_balanced_json(json_str, '[', ']')),
        JsonExtractionMode::ArrayFirst => extract_balanced_json(json_str, '[', ']')
            .or_else(|| extract_balanced_json(json_str, '{', '}')),
    };

    match candidate {
        Some(c) => match serde_json::from_str(c) {
            Ok(v) => Some(v),
            Err(_) => {
                let recovered: Vec<serde_json::Value> = recover_array_items(c);
                if recovered.is_empty() {
                    None
                } else {
                    serde_json::from_value(serde_json::Value::Array(recovered)).ok()
                }
            }
        },
        None => {
            let recovered: Vec<serde_json::Value> = recover_array_items(json_str);
            if recovered.is_empty() {
                None
            } else {
                serde_json::from_value(serde_json::Value::Array(recovered)).ok()
            }
        }
    }
}

fn extract_code_block(text: &str) -> Option<&str> {
    let start_tag = text.find("```")?;
    let after = &text[start_tag + 3..];
    // 跳过语言标记行（json 等）
    let content_start = after.find('\n').map(|i| i + 1).unwrap_or(0);
    let content = &after[content_start..];
    let end = content.find("```")?;
    Some(content[..end].trim())
}

/// 专家投票响应。
#[derive(Debug, Clone)]
pub struct VoteResponse {
    pub verdict: Verdict,
    pub confidence: f64,
    pub reason: String,
}

/// parseLLMResponse + validateLLMResponse。
pub fn parse_vote_response(content: &str) -> anyhow::Result<VoteResponse> {
    let raw: serde_json::Value = serde_json::from_str(content)
        .ok()
        .or_else(|| {
            extract_code_block(content).and_then(|block| serde_json::from_str(block).ok())
        })
        .or_else(|| {
            extract_balanced_json(content, '{', '}')
                .and_then(|json| serde_json::from_str(json).ok())
        })
        .ok_or_else(|| {
            anyhow::anyhow!("无法解析 LLM 返回内容: {}", &content[..content.len().min(100)])
        })?;

    let verdict = match raw
        .get("verdict")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "bullish" => Verdict::Bullish,
        "bearish" => Verdict::Bearish,
        "neutral" => Verdict::Neutral,
        other => anyhow::bail!("无效的 verdict: {other}"),
    };
    let confidence = raw
        .get("confidence")
        .and_then(|v| v.as_f64())
        .unwrap_or(50.0)
        .round()
        .clamp(0.0, 100.0);
    let reason: String = raw
        .get("reason")
        .and_then(|v| v.as_str())
        .unwrap_or("无理由")
        .chars()
        .take(100)
        .collect();

    Ok(VoteResponse { verdict, confidence, reason })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_think_tags() {
        assert_eq!(
            strip_thinking_tags("<think>盘算中…</think>{\"a\":1}"),
            "{\"a\":1}"
        );
        assert_eq!(strip_thinking_tags("无标签"), "无标签");
        // 未闭合 think：内容不可信，丢弃
        assert_eq!(strip_thinking_tags("<think>截断了"), "");
    }

    #[test]
    fn parses_plain_json_vote() {
        let v = parse_vote_response(r#"{"verdict":"bullish","confidence":72,"reason":"量价齐升"}"#).unwrap();
        assert_eq!(v.verdict, Verdict::Bullish);
        assert_eq!(v.confidence, 72.0);
        assert_eq!(v.reason, "量价齐升");
    }

    #[test]
    fn parses_code_block_vote() {
        let content = "分析如下：\n```json\n{\"verdict\": \"bearish\", \"confidence\": 61, \"reason\": \"MACD 死叉\"}\n```\n以上。";
        let v = parse_vote_response(content).unwrap();
        assert_eq!(v.verdict, Verdict::Bearish);
    }

    #[test]
    fn parses_embedded_json_vote() {
        let content = r#"我的判断是 {"verdict":"neutral","confidence":50,"reason":"信号混杂 {多空均有}"} 供参考"#;
        let v = parse_vote_response(content).unwrap();
        assert_eq!(v.verdict, Verdict::Neutral);
        assert!(v.reason.contains("多空均有"));
    }

    #[test]
    fn invalid_verdict_rejected() {
        assert!(parse_vote_response(r#"{"verdict":"buy","confidence":80,"reason":"x"}"#).is_err());
        assert!(parse_vote_response("完全不是 JSON").is_err());
    }

    #[test]
    fn confidence_clamped_and_defaulted() {
        let v = parse_vote_response(r#"{"verdict":"bullish","confidence":150,"reason":"x"}"#).unwrap();
        assert_eq!(v.confidence, 100.0);
        let v = parse_vote_response(r#"{"verdict":"bullish","reason":"x"}"#).unwrap();
        assert_eq!(v.confidence, 50.0);
    }

    #[test]
    fn recovers_truncated_array() {
        #[derive(serde::Deserialize, Debug)]
        struct Item {
            a: i32,
        }
        let truncated = r#"[{"a":1},{"a":2},{"a":3"#; // 第三个元素截断
        let items: Vec<Item> = recover_array_items(truncated);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].a, 1);
    }

    #[test]
    fn extract_json_array_first() {
        let text = "结果：\n```json\n[{\"x\": 1}, {\"x\": 2}]\n```";
        let v: Option<Vec<serde_json::Value>> =
            extract_json_from_text(text, JsonExtractionMode::ArrayFirst);
        assert_eq!(v.unwrap().len(), 2);
    }
}
