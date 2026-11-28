use crate::ai::providers::{InferenceRequest, stream_provider_response};
use crate::ai::sanitizer::StreamSanitizer;
use crate::config::secrets::{load_api_key, redact_sensitive_tokens};
use crate::config::settings::{LlmProviderId, ProviderRoute};
use serde::Serialize;
use std::time::Instant;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamDelta {
    pub request_id: String,
    pub kind: &'static str,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub text: Option<String>,
    pub error: Option<String>,
    pub latency_ms: Option<u64>,
}

fn provider_name(id: LlmProviderId) -> &'static str {
    match id {
        LlmProviderId::Gemini => "gemini",
        LlmProviderId::Groq => "groq",
        LlmProviderId::Openrouter => "openrouter",
        LlmProviderId::Openai => "openai",
        LlmProviderId::Anthropic => "anthropic",
        LlmProviderId::Ollama => "ollama",
        LlmProviderId::Custom => "custom",
    }
}

pub fn select_candidate_routes(routes: &[ProviderRoute]) -> Vec<ProviderRoute> {
    let mut enabled: Vec<ProviderRoute> = routes.iter().filter(|r| r.enabled).cloned().collect();
    if enabled.is_empty() {
        enabled = routes.to_vec();
    }
    enabled
}

/// Runs streaming inference across enabled routes in priority order with pre-token failover.
pub async fn run_with_failover<F>(
    client: &reqwest::Client,
    routes: &[ProviderRoute],
    request_id: &str,
    req: &InferenceRequest,
    mut emit: F,
) -> Result<(), String>
where
    F: FnMut(StreamDelta),
{
    let candidates = select_candidate_routes(routes);
    if candidates.is_empty() {
        return Err("No AI providers configured".to_string());
    }

    let mut errors = Vec::new();

    for route in candidates {
        let p_name = provider_name(route.provider);
        let key = load_api_key(p_name);
        if key.is_none()
            && route.provider != LlmProviderId::Ollama
            && route.provider != LlmProviderId::Custom
        {
            errors.push(format!("{p_name}: no API key stored"));
            continue;
        }

        let started = Instant::now();
        let mut sanitizer = StreamSanitizer::default();
        let mut emitted_any = false;
        let mut first_token_ms: Option<u64> = None;

        emit(StreamDelta {
            request_id: request_id.to_string(),
            kind: "start",
            provider: Some(p_name.to_string()),
            model: Some(route.model.clone()),
            text: None,
            error: None,
            latency_ms: None,
        });

        let result = stream_provider_response(
            client,
            route.provider,
            &route.model,
            route.base_url.as_deref(),
            key.as_deref(),
            req,
            |raw| {
                let clean = sanitizer.push(raw);
                if !clean.is_empty() {
                    emitted_any = true;
                    if first_token_ms.is_none() {
                        first_token_ms = Some(started.elapsed().as_millis() as u64);
                    }
                    emit(StreamDelta {
                        request_id: request_id.to_string(),
                        kind: "chunk",
                        provider: Some(p_name.to_string()),
                        model: Some(route.model.clone()),
                        text: Some(clean),
                        error: None,
                        latency_ms: first_token_ms,
                    });
                }
            },
        )
        .await;

        match result {
            Ok(()) => {
                let tail = sanitizer.flush();
                if !tail.is_empty() {
                    emit(StreamDelta {
                        request_id: request_id.to_string(),
                        kind: "chunk",
                        provider: Some(p_name.to_string()),
                        model: Some(route.model.clone()),
                        text: Some(tail),
                        error: None,
                        latency_ms: first_token_ms,
                    });
                }
                emit(StreamDelta {
                    request_id: request_id.to_string(),
                    kind: "done",
                    provider: Some(p_name.to_string()),
                    model: Some(route.model.clone()),
                    text: None,
                    error: None,
                    latency_ms: Some(
                        first_token_ms.unwrap_or_else(|| started.elapsed().as_millis() as u64),
                    ),
                });
                return Ok(());
            }
            Err(err) => {
                let safe_err = redact_sensitive_tokens(&err);
                if emitted_any {
                    emit(StreamDelta {
                        request_id: request_id.to_string(),
                        kind: "error",
                        provider: Some(p_name.to_string()),
                        model: Some(route.model.clone()),
                        text: None,
                        error: Some(safe_err.clone()),
                        latency_ms: first_token_ms,
                    });
                    return Err(safe_err);
                }
                errors.push(format!("{p_name}: {safe_err}"));
            }
        }
    }

    let combined = format!("All AI routes failed: {}", errors.join(" | "));
    emit(StreamDelta {
        request_id: request_id.to_string(),
        kind: "error",
        provider: None,
        model: None,
        text: None,
        error: Some(combined.clone()),
        latency_ms: None,
    });
    Err(combined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_candidate_routes_prioritizes_enabled_routes() {
        let routes = vec![
            ProviderRoute {
                provider: LlmProviderId::Gemini,
                model: "gemini-2.5-flash".to_string(),
                base_url: None,
                enabled: false,
            },
            ProviderRoute {
                provider: LlmProviderId::Groq,
                model: "llama-3.3-70b-versatile".to_string(),
                base_url: None,
                enabled: true,
            },
        ];
        let picked = select_candidate_routes(&routes);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].provider, LlmProviderId::Groq);
    }
}
