//! Model ids that a provider lists for the user's key, for the model picker of each route in
//! Settings -> AI Models. The calls are the same model-list endpoints that "Test" reads.

use crate::config::secrets::redact_sensitive_tokens;
use crate::config::settings::LlmProviderId;
use serde_json::Value;

const GEMINI_MODELS_URL: &str =
    "https://generativelanguage.googleapis.com/v1beta/models?pageSize=1000";
const ANTHROPIC_MODELS_URL: &str = "https://api.anthropic.com/v1/models?limit=1000";

/// Ids that never answer a chat request (speech, embeddings, images, moderation).
const NOT_CHAT_MODEL_PARTS: &[&str] = &[
    "whisper",
    "tts",
    "embed",
    "moderation",
    "dall-e",
    "transcribe",
    "realtime",
    "guard",
];

/// Address of the model list for one provider. `base_url` is used for Ollama and Custom only.
pub fn models_url(provider: LlmProviderId, base_url: Option<&str>) -> Result<String, String> {
    let base = base_url.map(str::trim).filter(|s| !s.is_empty());
    Ok(match provider {
        LlmProviderId::Gemini => GEMINI_MODELS_URL.to_string(),
        LlmProviderId::Groq => "https://api.groq.com/openai/v1/models".to_string(),
        LlmProviderId::Openrouter => "https://openrouter.ai/api/v1/models".to_string(),
        LlmProviderId::Openai => "https://api.openai.com/v1/models".to_string(),
        LlmProviderId::Anthropic => ANTHROPIC_MODELS_URL.to_string(),
        LlmProviderId::Ollama => {
            let base = base
                .unwrap_or("http://127.0.0.1:11434")
                .trim_end_matches('/');
            let base = base.strip_suffix("/v1").unwrap_or(base);
            format!("{base}/api/tags")
        }
        LlmProviderId::Custom => {
            let base = base
                .filter(|s| *s != "https://api.example.com/v1")
                .ok_or_else(|| "Set the Custom Base URL first".to_string())?
                .trim_end_matches('/');
            let base = base.strip_suffix("/chat/completions").unwrap_or(base);
            format!("{base}/models")
        }
    })
}

/// Loads the chat model ids that the provider lists, sorted.
pub async fn list_provider_models(
    client: &reqwest::Client,
    provider: LlmProviderId,
    base_url: Option<&str>,
    api_key: Option<&str>,
) -> Result<Vec<String>, String> {
    let key = api_key.map(str::trim).filter(|k| !k.is_empty());
    let needs_key = !matches!(
        provider,
        LlmProviderId::Openrouter | LlmProviderId::Ollama | LlmProviderId::Custom
    );
    if needs_key && key.is_none() {
        return Err("No API key: paste a key or save one first".to_string());
    }
    let url = models_url(provider, base_url)?;
    let mut req = client.get(&url);
    if let Some(key) = key {
        req = match provider {
            LlmProviderId::Gemini => req.header("x-goog-api-key", key),
            LlmProviderId::Anthropic => req
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01"),
            LlmProviderId::Ollama => req,
            _ => req.bearer_auth(key),
        };
    }
    let res = req
        .send()
        .await
        .map_err(|e| redact_sensitive_tokens(&format!("Could not reach {url}: {e}")))?;
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    if !status.is_success() {
        let snippet: String = body.chars().take(160).collect();
        return Err(redact_sensitive_tokens(&format!(
            "HTTP {status}: {snippet}"
        )));
    }
    parse_model_ids(provider, &body)
}

/// Loads Gemini Live speech-transcription models (`bidiGenerateContent`) from `/v1beta/models`.
pub async fn list_gemini_live_models(
    client: &reqwest::Client,
    api_key: Option<&str>,
) -> Result<Vec<String>, String> {
    let key = api_key
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .ok_or_else(|| "No API key: paste a Gemini key or save one first".to_string())?;
    let res = client
        .get(GEMINI_MODELS_URL)
        .header("x-goog-api-key", key)
        .send()
        .await
        .map_err(|e| {
            redact_sensitive_tokens(&format!("Could not reach {GEMINI_MODELS_URL}: {e}"))
        })?;
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    if !status.is_success() {
        let snippet: String = body.chars().take(160).collect();
        return Err(redact_sensitive_tokens(&format!(
            "HTTP {status}: {snippet}"
        )));
    }
    parse_gemini_live_model_ids(&body)
}

fn modalities_allow(field: Option<&Value>, required: &str) -> bool {
    match field.and_then(Value::as_array) {
        Some(list) if !list.is_empty() => list
            .iter()
            .any(|v| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case(required))),
        _ => true,
    }
}

/// Filters Gemini `/v1beta/models` entries to models usable directly for Live speech transcription.
pub fn parse_gemini_live_model_ids(body: &str) -> Result<Vec<String>, String> {
    let json: Value = serde_json::from_str(body)
        .map_err(|_| "The server answered, but not with a Gemini model list.".to_string())?;
    let mut ids: Vec<String> = array(&json, "models")
        .filter(|m| {
            m["supportedGenerationMethods"]
                .as_array()
                .is_some_and(|ms| ms.iter().any(|x| x == "bidiGenerateContent"))
        })
        .filter(|m| {
            modalities_allow(m.get("inputModalities"), "AUDIO")
                && modalities_allow(m.get("outputModalities"), "TEXT")
        })
        .filter_map(|m| m["name"].as_str())
        .map(|name| name.strip_prefix("models/").unwrap_or(name).to_string())
        .filter(|id| {
            let clean = id.trim();
            if clean.is_empty() {
                return false;
            }
            let lower = clean.to_ascii_lowercase();
            lower.contains("transcribe")
                && !lower.contains("tts")
                && !lower.contains("embed")
                && !lower.contains("audio-only")
        })
        .collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

/// Reads the model ids from a model-list reply: Gemini `models[].name` (only models that can
/// generate content), Ollama `models[].name`, and the OpenAI-style `data[].id` for the others.
pub fn parse_model_ids(provider: LlmProviderId, body: &str) -> Result<Vec<String>, String> {
    let json: Value = serde_json::from_str(body).map_err(|_| {
        "The server answered, but not with a model list. Check the Base URL.".to_string()
    })?;
    let mut ids: Vec<String> = match provider {
        LlmProviderId::Gemini => array(&json, "models")
            .filter(|m| {
                m["supportedGenerationMethods"]
                    .as_array()
                    .is_some_and(|ms| ms.iter().any(|x| x == "generateContent"))
            })
            .filter_map(|m| m["name"].as_str())
            .map(|name| name.strip_prefix("models/").unwrap_or(name).to_string())
            .collect(),
        LlmProviderId::Ollama => array(&json, "models")
            .filter_map(|m| m["name"].as_str().or_else(|| m["model"].as_str()))
            .map(str::to_string)
            .collect(),
        _ => {
            let items: Vec<&Value> = if let Some(top) = json.as_array() {
                top.iter().collect()
            } else if json.get("data").is_some() {
                array(&json, "data").collect()
            } else {
                array(&json, "models").collect()
            };
            items
                .into_iter()
                .filter_map(|m| m["id"].as_str().or_else(|| m["name"].as_str()))
                .filter(|id| is_chat_model(id))
                .map(str::to_string)
                .collect()
        }
    };
    ids.retain(|id| !id.trim().is_empty());
    ids.sort();
    ids.dedup();
    Ok(ids)
}

fn array<'a>(json: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    json[key].as_array().into_iter().flatten()
}

fn is_chat_model(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    !NOT_CHAT_MODEL_PARTS.iter().any(|part| lower.contains(part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gemini_list_keeps_only_models_that_generate_content() {
        let body = r#"{"models":[
            {"name":"models/gemini-2.5-flash","supportedGenerationMethods":["generateContent","countTokens"]},
            {"name":"models/text-embedding-004","supportedGenerationMethods":["embedContent"]},
            {"name":"models/gemini-2.5-pro","supportedGenerationMethods":["generateContent"]}
        ]}"#;
        assert_eq!(
            parse_model_ids(LlmProviderId::Gemini, body).unwrap(),
            vec!["gemini-2.5-flash", "gemini-2.5-pro"]
        );
    }

    #[test]
    fn openai_style_list_drops_speech_and_embedding_models_and_sorts() {
        let body = r#"{"object":"list","data":[
            {"id":"openai/gpt-oss-120b"},{"id":"whisper-large-v3"},{"id":"llama-3.1-8b-instant"},
            {"id":"meta-llama/llama-guard-4-12b"},{"id":"playai-tts"},{"id":"llama-3.1-8b-instant"}
        ]}"#;
        assert_eq!(
            parse_model_ids(LlmProviderId::Groq, body).unwrap(),
            vec!["llama-3.1-8b-instant", "openai/gpt-oss-120b"]
        );
        let anthropic =
            r#"{"data":[{"id":"claude-sonnet-4-20250514","type":"model"}],"has_more":false}"#;
        assert_eq!(
            parse_model_ids(LlmProviderId::Anthropic, anthropic).unwrap(),
            vec!["claude-sonnet-4-20250514"]
        );
    }

    #[test]
    fn ollama_and_custom_server_lists() {
        let ollama = r#"{"models":[{"name":"qwen2.5-coder:7b","model":"qwen2.5-coder:7b"},{"model":"llama3.2:latest"}]}"#;
        assert_eq!(
            parse_model_ids(LlmProviderId::Ollama, ollama).unwrap(),
            vec!["llama3.2:latest", "qwen2.5-coder:7b"]
        );
        let bare_array = r#"[{"id":"local-model"}]"#;
        assert_eq!(
            parse_model_ids(LlmProviderId::Custom, bare_array).unwrap(),
            vec!["local-model"]
        );
    }

    #[test]
    fn gemini_live_list_keeps_only_live_transcribe_models() {
        let body = r#"{"models":[
            {"name":"models/gemini-2.5-flash","supportedGenerationMethods":["generateContent"]},
            {"name":"models/gemini-3.5-transcribe-live","supportedGenerationMethods":["bidiGenerateContent"],"inputModalities":["AUDIO"],"outputModalities":["TEXT"]},
            {"name":"models/gemini-live-1","supportedGenerationMethods":["bidiGenerateContent"],"inputModalities":["TEXT","AUDIO"],"outputModalities":["TEXT","AUDIO"]},
            {"name":"models/gemini-2.5-flash-native-audio-preview-09-2025","supportedGenerationMethods":["bidiGenerateContent"],"inputModalities":["AUDIO"],"outputModalities":["AUDIO"]}
        ]}"#;
        assert_eq!(
            parse_gemini_live_model_ids(body).unwrap(),
            vec!["gemini-3.5-transcribe-live"]
        );
    }

    #[test]
    fn web_page_is_not_a_model_list() {
        let err =
            parse_model_ids(LlmProviderId::Custom, "<!doctype html><html></html>").unwrap_err();
        assert!(err.contains("not with a model list"), "{err}");
    }

    #[test]
    fn list_addresses_follow_the_base_url() {
        assert_eq!(
            models_url(
                LlmProviderId::Custom,
                Some("https://llm.example.org/v1/chat/completions/")
            )
            .unwrap(),
            "https://llm.example.org/v1/models"
        );
        assert_eq!(
            models_url(LlmProviderId::Ollama, Some("http://127.0.0.1:11434/v1")).unwrap(),
            "http://127.0.0.1:11434/api/tags"
        );
        assert!(models_url(LlmProviderId::Custom, Some("https://api.example.com/v1")).is_err());
        assert!(models_url(LlmProviderId::Custom, None).is_err());
    }
}
