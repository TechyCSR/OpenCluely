use crate::config::settings::LlmProviderId;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use eventsource_stream::Eventsource;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub role: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct InferenceRequest {
    pub system_prompt: String,
    pub history: Vec<ChatMessage>,
    pub user_prompt: String,
    pub image_jpeg: Option<Vec<u8>>,
}

pub fn endpoint_for_provider(
    provider: LlmProviderId,
    custom_base: Option<&str>,
    model: &str,
) -> String {
    match provider {
        LlmProviderId::Gemini => format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{model}:streamGenerateContent?alt=sse"
        ),
        LlmProviderId::Groq => "https://api.groq.com/openai/v1/chat/completions".to_string(),
        LlmProviderId::Openrouter => "https://openrouter.ai/api/v1/chat/completions".to_string(),
        LlmProviderId::Openai => "https://api.openai.com/v1/chat/completions".to_string(),
        LlmProviderId::Anthropic => "https://api.anthropic.com/v1/messages".to_string(),
        LlmProviderId::Ollama => {
            let base = custom_base
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("http://127.0.0.1:11434")
                .trim_end_matches('/');
            if base.ends_with("/v1") {
                format!("{base}/chat/completions")
            } else {
                format!("{base}/v1/chat/completions")
            }
        }
        LlmProviderId::Custom => {
            let base = custom_base
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("https://api.openai.com/v1")
                .trim_end_matches('/');
            if base.ends_with("/chat/completions") {
                base.to_string()
            } else {
                format!("{base}/chat/completions")
            }
        }
    }
}

pub fn extract_openai_sse_delta(raw_json: &str) -> Option<String> {
    let parsed: Value = serde_json::from_str(raw_json).ok()?;
    let delta = parsed.pointer("/choices/0/delta")?;
    let content = delta.get("content")?.as_str()?;
    if content.is_empty() {
        None
    } else {
        Some(content.to_string())
    }
}

pub fn extract_gemini_sse_delta(raw_json: &str) -> Option<String> {
    let parsed: Value = serde_json::from_str(raw_json).ok()?;
    let parts = parsed.pointer("/candidates/0/content/parts")?.as_array()?;
    let mut out = String::new();
    for part in parts {
        if part.get("thought").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        if let Some(txt) = part.get("text").and_then(Value::as_str) {
            out.push_str(txt);
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn extract_anthropic_sse_delta(event_type: &str, raw_json: &str) -> Option<String> {
    if event_type != "content_block_delta" {
        return None;
    }
    let parsed: Value = serde_json::from_str(raw_json).ok()?;
    if parsed.pointer("/delta/type").and_then(Value::as_str) != Some("text_delta") {
        return None;
    }
    let text = parsed.pointer("/delta/text").and_then(Value::as_str)?;
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

pub async fn stream_provider_response<F>(
    client: &reqwest::Client,
    provider: LlmProviderId,
    model: &str,
    base_url: Option<&str>,
    api_key: Option<&str>,
    req: &InferenceRequest,
    mut on_raw_chunk: F,
) -> Result<(), String>
where
    F: FnMut(&str),
{
    let url = endpoint_for_provider(provider, base_url, model);

    let response = match provider {
        LlmProviderId::Gemini => {
            let key = api_key.ok_or_else(|| "Missing Gemini API key".to_string())?;
            let mut contents = Vec::new();
            for msg in &req.history {
                let role = if msg.role == "assistant" {
                    "model"
                } else {
                    "user"
                };
                contents.push(json!({
                    "role": role,
                    "parts": [{ "text": msg.text }]
                }));
            }
            let mut user_parts = vec![json!({ "text": req.user_prompt })];
            if let Some(jpeg) = &req.image_jpeg {
                user_parts.push(json!({
                    "inline_data": {
                        "mime_type": "image/jpeg",
                        "data": BASE64.encode(jpeg),
                    }
                }));
            }
            contents.push(json!({ "role": "user", "parts": user_parts }));

            let payload = json!({
                "system_instruction": { "parts": [{ "text": req.system_prompt }] },
                "contents": contents,
                "generationConfig": { "temperature": 0.25 }
            });

            client
                .post(url)
                .header("x-goog-api-key", key)
                .json(&payload)
                .send()
                .await
                .map_err(|e| format!("Gemini connection error: {e}"))?
        }
        LlmProviderId::Anthropic => {
            let key = api_key.ok_or_else(|| "Missing Anthropic API key".to_string())?;
            let mut messages = Vec::new();
            for msg in &req.history {
                messages.push(json!({
                    "role": if msg.role == "assistant" { "assistant" } else { "user" },
                    "content": msg.text
                }));
            }
            let user_content = if let Some(jpeg) = &req.image_jpeg {
                json!([
                    { "type": "image", "source": { "type": "base64", "media_type": "image/jpeg", "data": BASE64.encode(jpeg) } },
                    { "type": "text", "text": req.user_prompt }
                ])
            } else {
                json!(req.user_prompt)
            };
            messages.push(json!({ "role": "user", "content": user_content }));

            let payload = json!({
                "model": model,
                "max_tokens": 4096,
                "stream": true,
                "system": req.system_prompt,
                "messages": messages
            });

            client
                .post(url)
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01")
                .json(&payload)
                .send()
                .await
                .map_err(|e| format!("Anthropic connection error: {e}"))?
        }
        LlmProviderId::Groq
        | LlmProviderId::Openrouter
        | LlmProviderId::Openai
        | LlmProviderId::Ollama
        | LlmProviderId::Custom => {
            let mut messages = vec![json!({ "role": "system", "content": req.system_prompt })];
            for msg in &req.history {
                messages.push(json!({ "role": msg.role, "content": msg.text }));
            }
            let user_content = if let Some(jpeg) = &req.image_jpeg {
                json!([
                    { "type": "text", "text": req.user_prompt },
                    { "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{}", BASE64.encode(jpeg)) } }
                ])
            } else {
                json!(req.user_prompt)
            };
            messages.push(json!({ "role": "user", "content": user_content }));

            let payload = json!({
                "model": model,
                "stream": true,
                "temperature": 0.25,
                "messages": messages
            });

            let mut builder = client.post(url).json(&payload);
            if let Some(key) = api_key.filter(|k| !k.is_empty()) {
                builder = builder.bearer_auth(key);
            } else if provider != LlmProviderId::Ollama && provider != LlmProviderId::Custom {
                return Err(format!("Missing API key for `{provider:?}`"));
            }
            if provider == LlmProviderId::Openrouter {
                builder = builder
                    .header("HTTP-Referer", "https://github.com/TechyCSR/OpenCluely")
                    .header("X-Title", "OpenCluely");
            }

            builder
                .send()
                .await
                .map_err(|e| format!("{provider:?} connection error: {e}"))?
        }
    };

    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        let snippet: String = body.chars().take(180).collect();
        let reason = if status.as_u16() == 401 || status.as_u16() == 403 {
            "Invalid or rejected API key — check your key in Settings -> AI Models"
        } else if status.as_u16() == 429 {
            "Rate limit or quota reached — wait briefly or switch model/provider"
        } else {
            "Request failed"
        };
        return Err(format!(
            "{reason} (HTTP {status} from {provider:?}): {snippet}"
        ));
    }

    let mut sse = response.bytes_stream().eventsource();
    while let Some(event_res) = sse.next().await {
        let event = event_res.map_err(|e| format!("SSE stream error: {e}"))?;
        let data = event.data.trim();
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        let delta = match provider {
            LlmProviderId::Gemini => extract_gemini_sse_delta(data),
            LlmProviderId::Anthropic => extract_anthropic_sse_delta(&event.event, data),
            _ => extract_openai_sse_delta(data),
        };
        if let Some(chunk) = delta {
            on_raw_chunk(&chunk);
        }
    }

    Ok(())
}

/// Validates a provider API key with a minimal metadata/ping request before running real prompts.
pub async fn verify_provider_api_key(
    client: &reqwest::Client,
    provider: LlmProviderId,
    base_url: Option<&str>,
    api_key: &str,
) -> Result<String, String> {
    let key = api_key.trim();
    if key.is_empty() && !matches!(provider, LlmProviderId::Ollama | LlmProviderId::Custom) {
        return Err("No API key stored for this provider".to_string());
    }

    let res = match provider {
        LlmProviderId::Gemini => client
            .get("https://generativelanguage.googleapis.com/v1beta/models")
            .header("x-goog-api-key", key)
            .send()
            .await
            .map_err(|e| format!("Gemini check failed: {e}"))?,
        LlmProviderId::Groq => client
            .get("https://api.groq.com/openai/v1/models")
            .bearer_auth(key)
            .send()
            .await
            .map_err(|e| format!("Groq check failed: {e}"))?,
        LlmProviderId::Openrouter => client
            .get("https://openrouter.ai/api/v1/models")
            .bearer_auth(key)
            .send()
            .await
            .map_err(|e| format!("OpenRouter check failed: {e}"))?,
        LlmProviderId::Openai => client
            .get("https://api.openai.com/v1/models")
            .bearer_auth(key)
            .send()
            .await
            .map_err(|e| format!("OpenAI check failed: {e}"))?,
        LlmProviderId::Anthropic => client
            .get("https://api.anthropic.com/v1/models")
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
            .send()
            .await
            .map_err(|e| format!("Anthropic check failed: {e}"))?,
        LlmProviderId::Ollama => {
            let base = base_url
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("http://127.0.0.1:11434")
                .trim_end_matches('/');
            client
                .get(format!("{base}/api/tags"))
                .send()
                .await
                .map_err(|e| format!("Ollama unreachable: {e}"))?
        }
        LlmProviderId::Custom => {
            let base = base_url
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != "https://api.example.com/v1")
                .ok_or_else(|| "Set a valid Custom Base URL before testing".to_string())?
                .trim_end_matches('/');
            let mut req = client.get(format!("{base}/models"));
            if !key.is_empty() {
                req = req.bearer_auth(key);
            }
            req.send()
                .await
                .map_err(|e| format!("Custom endpoint check failed: {e}"))?
        }
    };

    let status = res.status();
    if status.is_success() {
        Ok(format!("{provider:?} key verified (HTTP {status})"))
    } else {
        let body = res.text().await.unwrap_or_default();
        let snippet: String = body.chars().take(160).collect();
        Err(format!("HTTP {status}: {snippet}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_openai_gemini_and_anthropic_sse_chunks_cleanly() {
        let openai = r#"{"choices":[{"delta":{"content":"Hello "}}]}"#;
        assert_eq!(extract_openai_sse_delta(openai).as_deref(), Some("Hello "));

        let gemini_thought = r#"{"candidates":[{"content":{"parts":[{"thought":true,"text":"hidden"},{"text":"Visible"}]}}]}"#;
        assert_eq!(
            extract_gemini_sse_delta(gemini_thought).as_deref(),
            Some("Visible")
        );

        let claude =
            r#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"World"}}"#;
        assert_eq!(
            extract_anthropic_sse_delta("content_block_delta", claude).as_deref(),
            Some("World")
        );
    }
}
