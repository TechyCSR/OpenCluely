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

pub(crate) fn provider_name(id: LlmProviderId) -> &'static str {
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

fn provider_label(id: LlmProviderId) -> &'static str {
    match id {
        LlmProviderId::Gemini => "Gemini",
        LlmProviderId::Groq => "Groq",
        LlmProviderId::Openrouter => "OpenRouter",
        LlmProviderId::Openai => "OpenAI",
        LlmProviderId::Anthropic => "Anthropic",
        LlmProviderId::Ollama => "Ollama",
        LlmProviderId::Custom => "Custom",
    }
}

pub fn select_candidate_routes(routes: &[ProviderRoute]) -> Vec<ProviderRoute> {
    let mut enabled: Vec<ProviderRoute> = routes.iter().filter(|r| r.enabled).cloned().collect();
    if enabled.is_empty() {
        enabled = routes.to_vec();
    }
    enabled
}

pub fn select_candidate_routes_with<F>(routes: &[ProviderRoute], has_key: F) -> Vec<ProviderRoute>
where
    F: Fn(LlmProviderId) -> bool,
{
    let mut ordered = select_candidate_routes(routes);
    // Keep non-enabled cloud routes with a stored key as silent fallback so having any key never fails unnecessarily.
    for route in routes {
        if !route.enabled
            && !matches!(
                route.provider,
                LlmProviderId::Ollama | LlmProviderId::Custom
            )
            && has_key(route.provider)
            && !ordered.iter().any(|o| o.provider == route.provider)
        {
            ordered.push(route.clone());
        }
    }
    ordered
}

fn route_has_credentials_with<F>(route: &ProviderRoute, has_key: &F) -> bool
where
    F: Fn(LlmProviderId) -> bool,
{
    match route.provider {
        LlmProviderId::Ollama => route.enabled,
        LlmProviderId::Custom => {
            let has_custom_base = route
                .base_url
                .as_deref()
                .map(str::trim)
                .is_some_and(|u| !u.is_empty() && u != "https://api.example.com/v1");
            route.enabled && has_custom_base
        }
        other => has_key(other),
    }
}

pub fn ai_routes_readiness_error_with<F>(routes: &[ProviderRoute], has_key: F) -> Option<String>
where
    F: Fn(LlmProviderId) -> bool,
{
    if routes.is_empty() {
        return Some(
            "No AI provider enabled. Enable a model in Settings -> AI Models.".to_string(),
        );
    }
    if routes
        .iter()
        .any(|route| route_has_credentials_with(route, &has_key))
    {
        return None;
    }
    let primary_route = routes.iter().find(|r| r.enabled).unwrap_or(&routes[0]);
    let primary = provider_label(primary_route.provider);
    Some(format!(
        "AI API key not set ({primary}). Open Settings -> AI Models to add a key or enable Ollama."
    ))
}

/// Returns an actionable setup error only when NO configured provider key or active local endpoint exists.
pub fn ai_routes_readiness_error(routes: &[ProviderRoute]) -> Option<String> {
    ai_routes_readiness_error_with(routes, |p| load_api_key(provider_name(p)).is_some())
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
    let candidates =
        select_candidate_routes_with(routes, |p| load_api_key(provider_name(p)).is_some());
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

    #[test]
    fn select_candidate_routes_with_falls_back_to_stored_key_route() {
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
        let picked = select_candidate_routes_with(&routes, |p| p == LlmProviderId::Gemini);
        assert_eq!(picked.len(), 2);
        assert_eq!(picked[0].provider, LlmProviderId::Groq);
        assert_eq!(picked[1].provider, LlmProviderId::Gemini);
    }

    #[test]
    fn readiness_error_allows_ollama_without_key() {
        let routes = vec![ProviderRoute {
            provider: LlmProviderId::Ollama,
            model: "qwen2.5-coder:7b".to_string(),
            base_url: Some("http://127.0.0.1:11434".to_string()),
            enabled: true,
        }];
        assert_eq!(ai_routes_readiness_error_with(&routes, |_| false), None);
    }

    #[test]
    fn readiness_error_allows_any_stored_key_even_if_another_route_enabled() {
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
        assert_eq!(
            ai_routes_readiness_error_with(&routes, |p| p == LlmProviderId::Gemini),
            None
        );
    }

    #[test]
    fn readiness_error_flags_placeholder_custom_route() {
        let routes = vec![ProviderRoute {
            provider: LlmProviderId::Custom,
            model: "llama-3.3-70b-instruct".to_string(),
            base_url: Some("https://api.example.com/v1".to_string()),
            enabled: true,
        }];
        let err = ai_routes_readiness_error_with(&routes, |_| false)
            .expect("missing endpoint/key should fail");
        assert!(err.contains("Custom"));

        // Storing a custom key while leaving placeholder URL should still be flagged.
        let err_with_key = ai_routes_readiness_error_with(&routes, |p| p == LlmProviderId::Custom)
            .expect("placeholder custom URL should fail even with key");
        assert!(err_with_key.contains("Custom"));
    }

    #[test]
    fn select_candidate_routes_with_does_not_duplicate_when_all_disabled() {
        let routes = vec![ProviderRoute {
            provider: LlmProviderId::Gemini,
            model: "gemini-2.5-flash".to_string(),
            base_url: None,
            enabled: false,
        }];
        let picked = select_candidate_routes_with(&routes, |p| p == LlmProviderId::Gemini);
        assert_eq!(picked.len(), 1);
    }
}
