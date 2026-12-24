use crate::ai::claude_cli;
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

/// The default Custom route URL. It is a placeholder and must never receive prompts.
pub const CUSTOM_PLACEHOLDER_BASE_URL: &str = "https://api.example.com/v1";

/// Returns the Custom route Base URL only when the user set a real one.
pub fn custom_base_url(base_url: Option<&str>) -> Option<&str> {
    base_url
        .map(str::trim)
        .filter(|u| !u.is_empty() && *u != CUSTOM_PLACEHOLDER_BASE_URL)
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
        LlmProviderId::ClaudeCli => "claude -p".to_string(),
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
            // No fallback to a real provider: the Custom key must only go to the user's URL.
            // stream_provider_response refuses a Custom route without a real Base URL.
            let base = custom_base_url(custom_base)
                .unwrap_or_default()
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

/// Finds a failure reported inside a stream that started with HTTP 200: an Anthropic
/// `event: error` frame, an OpenAI-style or Gemini `{"error": ...}` frame (OpenRouter sends these
/// mid-stream), or a Gemini prompt block. Normal content frames return `None`.
pub fn extract_sse_error(event_type: &str, raw_json: &str) -> Option<String> {
    let parsed: Option<Value> = serde_json::from_str(raw_json).ok();
    if let Some(reason) = parsed
        .as_ref()
        .and_then(|v| v.pointer("/promptFeedback/blockReason"))
        .and_then(Value::as_str)
    {
        return Some(format!("prompt blocked by the provider ({reason})"));
    }
    let error = parsed
        .as_ref()
        .and_then(|v| v.get("error"))
        .filter(|e| !e.is_null());
    if error.is_none() && event_type != "error" {
        return None;
    }
    let message = error
        .and_then(|e| {
            e.get("message")
                .and_then(Value::as_str)
                .or_else(|| e.as_str())
        })
        .map(str::to_string)
        .unwrap_or_else(|| raw_json.chars().take(180).collect());
    let kind = error.and_then(|e| {
        ["type", "status", "code"]
            .iter()
            .find_map(|key| match e.get(*key) {
                Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
                Some(Value::Number(n)) => Some(n.to_string()),
                _ => None,
            })
    });
    Some(match kind {
        Some(kind) => format!("{kind}: {message}"),
        None => message,
    })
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
    if provider == LlmProviderId::Custom && custom_base_url(base_url).is_none() {
        return Err(
            "Custom route has no Base URL. Set your endpoint in Settings -> AI Models.".to_string(),
        );
    }
    let url = endpoint_for_provider(provider, base_url, model);

    let response = match provider {
        LlmProviderId::ClaudeCli => {
            return claude_cli::stream_response(model, req, on_raw_chunk).await;
        }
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
        let reason = failure_reason(status.as_u16(), &body);
        return Err(format!(
            "{reason} (HTTP {status} from {provider:?}): {snippet}"
        ));
    }

    // A 200 reply that is a web page or has no text must fail. Before, it ended as an empty
    // answer with no error, so the chat showed nothing.
    let url = response.url().to_string();
    let content_type = reply_content_type(response.headers());
    if content_type == "text/html" {
        return Err(web_page_error(provider, &url, status));
    }
    let mut got_text = false;
    if content_type == "application/json" {
        // Some servers ignore "stream": true and send the whole reply as one JSON object.
        let body = response
            .text()
            .await
            .map_err(|e| format!("{provider:?} reply could not be read: {e}"))?;
        if serde_json::from_str::<Value>(&body).is_ok() {
            if let Some(err) = extract_sse_error("", &body) {
                return Err(format!("{provider:?} error: {err}"));
            }
            if let Some(text) = answer_from_json(&body) {
                on_raw_chunk(&text);
                return Ok(());
            }
        } else {
            // An event stream that the server labels as JSON.
            for (event, data) in sse_text_events(&body) {
                got_text |= handle_stream_event(provider, &event, &data, &mut on_raw_chunk)?;
            }
        }
    } else {
        let mut sse = response.bytes_stream().eventsource();
        while let Some(event_res) = sse.next().await {
            let event = event_res.map_err(|e| format!("SSE stream error: {e}"))?;
            got_text |=
                handle_stream_event(provider, &event.event, &event.data, &mut on_raw_chunk)?;
        }
    }
    if !got_text {
        let kind = if content_type.is_empty() {
            "no content type"
        } else {
            content_type.as_str()
        };
        return Err(format!(
            "{provider:?} sent no answer text (HTTP {status}, {kind}) from {url}. {}",
            route_hint(provider)
        ));
    }
    Ok(())
}

/// Plain reason for a failed HTTP status. The reply body names some special cases.
fn failure_reason(status: u16, body: &str) -> &'static str {
    if body.to_ascii_lowercase().contains("unauthorized client") {
        // For example AgentRouter, which accepts only its own list of coding tools.
        "The server does not accept requests from this app (unauthorized client)"
    } else if status == 401 || status == 403 {
        "Invalid or rejected API key: check your key in Settings -> AI Models"
    } else if status == 402 {
        "No credits left on this provider account: add credits there or use another route"
    } else if status == 429 {
        "Rate limit or quota reached: wait briefly or switch model/provider"
    } else {
        "Request failed"
    }
}

/// Handles one server-sent event. Returns true when the event gave answer text.
fn handle_stream_event<F: FnMut(&str)>(
    provider: LlmProviderId,
    event: &str,
    data: &str,
    on_raw_chunk: &mut F,
) -> Result<bool, String> {
    let data = data.trim();
    if data.is_empty() || data == "[DONE]" {
        return Ok(false);
    }
    // An error frame must fail the stream, so the router can fail over (before any text)
    // or show the error (after text), instead of ending with an empty "done".
    if let Some(err) = extract_sse_error(event, data) {
        return Err(format!("{provider:?} stream error: {err}"));
    }
    let delta = match provider {
        LlmProviderId::Gemini => extract_gemini_sse_delta(data),
        LlmProviderId::Anthropic => extract_anthropic_sse_delta(event, data),
        _ => extract_openai_sse_delta(data),
    };
    match delta {
        Some(chunk) => {
            on_raw_chunk(&chunk);
            Ok(true)
        }
        None => Ok(false),
    }
}

/// Splits a whole event-stream text into (event name, data) pairs.
fn sse_text_events(body: &str) -> Vec<(String, String)> {
    let mut events = Vec::new();
    let mut event = String::new();
    let mut data = String::new();
    for line in body.lines().chain(std::iter::once("")) {
        if line.trim().is_empty() {
            if !data.is_empty() {
                events.push((std::mem::take(&mut event), std::mem::take(&mut data)));
            }
            event.clear();
        } else if let Some(value) = line.strip_prefix("event:") {
            event = value.trim().to_string();
        } else if let Some(value) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(value.trim_start());
        }
    }
    events
}

/// The answer text of a reply that is one JSON object (OpenAI style, Anthropic or Gemini).
fn answer_from_json(raw: &str) -> Option<String> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let text = if let Some(items) = value.as_array() {
        items
            .iter()
            .filter_map(|item| answer_from_json(&item.to_string()))
            .collect::<String>()
    } else if let Some(content) = value
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
    {
        content.to_string()
    } else if let Some(parts) = value.get("content").and_then(Value::as_array) {
        parts
            .iter()
            .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .collect::<String>()
    } else {
        extract_gemini_sse_delta(raw).unwrap_or_default()
    };
    (!text.is_empty()).then_some(text)
}

/// Content type of a reply in lower case, without parameters such as the charset.
fn reply_content_type(headers: &reqwest::header::HeaderMap) -> String {
    headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase())
        .unwrap_or_default()
}

fn route_hint(provider: LlmProviderId) -> &'static str {
    match provider {
        LlmProviderId::Custom => {
            "Check the Base URL and the model in Settings -> AI Models. Most servers need /v1 at \
             the end of the Base URL, such as https://example.com/v1."
        }
        LlmProviderId::Ollama => "Check the Ollama address and the model in Settings -> AI Models.",
        _ => "Check the model in Settings -> AI Models.",
    }
}

/// A web page in place of an API reply: the address goes to a website, not to the API.
fn web_page_error(provider: LlmProviderId, url: &str, status: reqwest::StatusCode) -> String {
    let hint = match provider {
        LlmProviderId::Custom | LlmProviderId::Ollama => route_hint(provider),
        _ => "A proxy or a network sign-in page may answer in place of the provider.",
    };
    format!("{provider:?} sent a web page (HTTP {status}) from {url}, not an AI reply. {hint}")
}

/// Validates a provider API key with a minimal metadata/ping request before running real prompts.
pub async fn verify_provider_api_key(
    client: &reqwest::Client,
    provider: LlmProviderId,
    base_url: Option<&str>,
    api_key: &str,
) -> Result<String, String> {
    let key = api_key.trim();
    if key.is_empty() && provider.requires_key() {
        return Err("No API key stored for this provider".to_string());
    }

    let res = match provider {
        LlmProviderId::ClaudeCli => return claude_cli::verify().await,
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
            let url = crate::ai::model_list::models_url(provider, base_url)?;
            client
                .get(url)
                .send()
                .await
                .map_err(|e| format!("Ollama unreachable: {e}"))?
        }
        LlmProviderId::Custom => {
            let url = crate::ai::model_list::models_url(provider, base_url)?;
            let mut req = client.get(url);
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
        // A website answers 200 to any address, so a web page does not prove the key.
        if reply_content_type(res.headers()) == "text/html" {
            return Err(web_page_error(provider, res.url().as_str(), status));
        }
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

    #[tokio::test]
    async fn custom_route_without_a_base_url_never_goes_to_openai() {
        for base in [
            None,
            Some(""),
            Some("  "),
            Some(CUSTOM_PLACEHOLDER_BASE_URL),
        ] {
            assert!(
                !endpoint_for_provider(LlmProviderId::Custom, base, "m").contains("openai.com"),
                "{base:?}"
            );
            // Refused before any request, so the Custom key goes nowhere.
            let err = stream_provider_response(
                &reqwest::Client::new(),
                LlmProviderId::Custom,
                "m",
                base,
                Some("custom-key"),
                &sample_request(),
                |_| panic!("no text expected"),
            )
            .await
            .expect_err("a Custom route without a real Base URL must not run");
            assert!(err.contains("Base URL"), "{err}");
        }
        assert_eq!(
            endpoint_for_provider(LlmProviderId::Custom, Some("https://llm.internal/v1/"), "m"),
            "https://llm.internal/v1/chat/completions"
        );
    }

    #[test]
    fn finds_error_frames_inside_a_200_stream() {
        let anthropic =
            r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
        assert_eq!(
            extract_sse_error("error", anthropic).as_deref(),
            Some("overloaded_error: Overloaded")
        );

        let openrouter = r#"{"id":"gen-1","error":{"code":502,"message":"Provider returned error"},"choices":[{"index":0,"delta":{"content":""},"finish_reason":"error"}]}"#;
        assert_eq!(
            extract_sse_error("", openrouter).as_deref(),
            Some("502: Provider returned error")
        );

        let gemini =
            r#"{"error":{"code":503,"message":"The model is overloaded.","status":"UNAVAILABLE"}}"#;
        assert_eq!(
            extract_sse_error("", gemini).as_deref(),
            Some("UNAVAILABLE: The model is overloaded.")
        );

        let gemini_blocked = r#"{"promptFeedback":{"blockReason":"SAFETY"}}"#;
        assert_eq!(
            extract_sse_error("", gemini_blocked).as_deref(),
            Some("prompt blocked by the provider (SAFETY)")
        );
    }

    #[test]
    fn content_frames_are_not_errors() {
        let frames = [
            ("", r#"{"choices":[{"delta":{"content":"Hello"}}]}"#),
            (
                "",
                r#"{"choices":[{"delta":{"content":"Hi"}}],"error":null}"#,
            ),
            (
                "",
                r#"{"candidates":[{"content":{"parts":[{"text":"Hi"}]}}],"modelVersion":"gemini-2.5-flash"}"#,
            ),
            (
                "content_block_delta",
                r#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hi"}}"#,
            ),
            ("ping", r#"{"type":"ping"}"#),
        ];
        for (event, frame) in frames {
            assert_eq!(extract_sse_error(event, frame), None, "{frame}");
        }
    }

    /// Serves one canned event-stream response on a local port and returns its base URL.
    async fn serve_once(body: &'static str) -> String {
        serve_once_as("text/event-stream", body).await
    }

    /// Serves one canned HTTP 200 response with this content type and returns its base URL.
    async fn serve_once_as(content_type: &'static str, body: &'static str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 4096];
            // Read the headers and the JSON body, then answer once.
            loop {
                let n = socket.read(&mut buf).await.unwrap();
                request.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&request);
                if let Some(end) = text.find("\r\n\r\n") {
                    let length = text[..end]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if request.len() >= end + 4 + length {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            let _ = socket.shutdown().await;
        });
        format!("http://{addr}/v1")
    }

    fn sample_request() -> InferenceRequest {
        InferenceRequest {
            system_prompt: "You are helpful.".into(),
            history: Vec::new(),
            user_prompt: "Explain sharding".into(),
            image_jpeg: None,
        }
    }

    #[tokio::test]
    async fn a_mid_stream_error_frame_fails_the_stream() {
        let base = serve_once(concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Shard by \"}}]}\n\n",
            "data: {\"error\":{\"code\":502,\"message\":\"Provider returned error\"},\"choices\":[{\"delta\":{\"content\":\"\"},\"finish_reason\":\"error\"}]}\n\n",
            "data: [DONE]\n\n",
        ))
        .await;
        let client = reqwest::Client::new();
        let mut text = String::new();
        let result = stream_provider_response(
            &client,
            LlmProviderId::Custom,
            "test-model",
            Some(&base),
            None,
            &sample_request(),
            |chunk| text.push_str(chunk),
        )
        .await;
        assert_eq!(text, "Shard by ");
        let err = result.expect_err("the error frame must fail the stream");
        assert!(err.contains("502: Provider returned error"), "{err}");
    }

    #[tokio::test]
    async fn a_clean_stream_still_succeeds() {
        let base = serve_once(concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Shard by key.\"}}]}\n\n",
            "data: [DONE]\n\n",
        ))
        .await;
        let client = reqwest::Client::new();
        let mut text = String::new();
        stream_provider_response(
            &client,
            LlmProviderId::Custom,
            "test-model",
            Some(&base),
            None,
            &sample_request(),
            |chunk| text.push_str(chunk),
        )
        .await
        .expect("clean stream");
        assert_eq!(text, "Shard by key.");
    }

    async fn serve_path_check(
        expected_path: &'static str,
    ) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let n = socket.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            let first_line = req.lines().next().unwrap_or_default().to_string();
            let status = if first_line.contains(expected_path) {
                "200 OK"
            } else {
                "404 Not Found"
            };
            let body = "{}";
            let res = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(res.as_bytes()).await.unwrap();
            first_line
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn verify_normalizes_ollama_and_custom_urls() {
        let client = reqwest::Client::new();

        let (ollama_base, ollama_srv) = serve_path_check("GET /api/tags ").await;
        let ok_ollama = verify_provider_api_key(
            &client,
            LlmProviderId::Ollama,
            Some(&format!("{ollama_base}/v1/")),
            "",
        )
        .await
        .expect("ollama /v1 must normalize to /api/tags");
        assert!(ok_ollama.contains("200 OK"), "{ok_ollama}");
        assert!(ollama_srv.await.unwrap().starts_with("GET /api/tags "));

        let (custom_base, custom_srv) = serve_path_check("GET /v1/models ").await;
        let ok_custom = verify_provider_api_key(
            &client,
            LlmProviderId::Custom,
            Some(&format!("{custom_base}/v1/chat/completions")),
            "",
        )
        .await
        .expect("custom /chat/completions must normalize to /models");
        assert!(ok_custom.contains("200 OK"), "{ok_custom}");
        assert!(custom_srv.await.unwrap().starts_with("GET /v1/models "));
    }

    async fn run_custom(base: &str) -> (String, Result<(), String>) {
        let mut text = String::new();
        let result = stream_provider_response(
            &reqwest::Client::new(),
            LlmProviderId::Custom,
            "test-model",
            Some(base),
            None,
            &sample_request(),
            |chunk| text.push_str(chunk),
        )
        .await;
        (text, result)
    }

    #[tokio::test]
    async fn a_web_page_is_an_error_not_an_empty_answer() {
        // Some API hosts answer 200 with their website for /chat/completions; the API is
        // under /v1.
        let base = serve_once_as(
            "text/html; charset=utf-8",
            "<!doctype html><html><body>site</body></html>",
        )
        .await;
        let (text, result) = run_custom(base.trim_end_matches("/v1")).await;
        assert_eq!(text, "");
        let err = result.expect_err("a web page must fail");
        assert!(err.contains("sent a web page"), "{err}");
        assert!(err.contains("/chat/completions"), "{err}");
        assert!(err.contains("/v1 at the end"), "{err}");
    }

    #[tokio::test]
    async fn a_stream_without_text_is_an_error() {
        let base = serve_once("data: [DONE]\n\n").await;
        let (_, result) = run_custom(&base).await;
        let err = result.expect_err("an empty stream must fail");
        assert!(err.contains("sent no answer text"), "{err}");
    }

    #[tokio::test]
    async fn a_whole_json_reply_still_gives_the_answer() {
        let base = serve_once_as(
            "application/json",
            r#"{"choices":[{"index":0,"message":{"role":"assistant","content":"Shard by key."}}]}"#,
        )
        .await;
        let (text, result) = run_custom(&base).await;
        result.expect("a JSON reply with text is an answer");
        assert_eq!(text, "Shard by key.");
    }

    #[tokio::test]
    async fn a_json_error_with_status_200_is_shown() {
        let base = serve_once_as(
            "application/json; charset=utf-8",
            r#"{"error":{"message":"unauthorized client detected"},"type":"unauthorized_client_error"}"#,
        )
        .await;
        let (_, result) = run_custom(&base).await;
        let err = result.expect_err("a JSON error must fail");
        assert!(err.contains("unauthorized client detected"), "{err}");
    }

    #[tokio::test]
    async fn an_event_stream_labeled_as_json_is_still_read() {
        let base = serve_once_as(
            "application/json",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Shard \"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"by key.\"}}]}\n\ndata: [DONE]\n\n",
        )
        .await;
        let (text, result) = run_custom(&base).await;
        result.expect("stream text");
        assert_eq!(text, "Shard by key.");
    }

    #[tokio::test]
    async fn a_web_page_does_not_verify_a_key() {
        let base = serve_once_as("text/html", "<html><body>site</body></html>").await;
        let err = verify_provider_api_key(
            &reqwest::Client::new(),
            LlmProviderId::Custom,
            Some(&base),
            "custom-key",
        )
        .await
        .expect_err("a web page is not a key check");
        assert!(err.contains("sent a web page"), "{err}");
        assert!(err.contains("/v1/models"), "{err}");
    }

    #[test]
    fn failure_reasons_name_the_real_problem() {
        // Bodies that AgentRouter (401) and Gemini (402) sent on 2026-12-06.
        let client = r#"{"error":{"message":"unauthorized client detected, contact support"},"message":"UNAUTHENTICATED","type":"unauthorized_client_error"}"#;
        assert!(failure_reason(401, client).contains("does not accept requests from this app"));
        assert!(failure_reason(401, "invalid key").contains("Invalid or rejected API key"));
        let credits = r#"{"error":{"code":402,"message":"Your prepayment credits are depleted."}}"#;
        assert!(failure_reason(402, credits).contains("No credits left"));
        assert!(failure_reason(429, "").contains("Rate limit"));
        assert_eq!(failure_reason(500, "boom"), "Request failed");
    }

    #[test]
    fn whole_json_answers_from_each_provider_style() {
        assert_eq!(
            answer_from_json(r#"{"content":[{"type":"thinking","thinking":"x"},{"type":"text","text":"Claude says hi"}]}"#)
                .as_deref(),
            Some("Claude says hi")
        );
        assert_eq!(
            answer_from_json(r#"[{"candidates":[{"content":{"parts":[{"text":"Gem"}]}}]},{"candidates":[{"content":{"parts":[{"text":"ini"}]}}]}]"#)
                .as_deref(),
            Some("Gemini")
        );
        assert_eq!(
            answer_from_json(r#"{"choices":[{"message":{"content":""}}]}"#),
            None
        );
        assert_eq!(answer_from_json("not json"), None);
    }
}
