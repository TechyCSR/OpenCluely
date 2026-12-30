//! "Test" in Settings -> AI Models: sends one short prompt through one route, so that a route
//! that loads its model list but cannot answer (no credits, retired model, wrong Base URL) shows
//! its real error before the user asks a question.

use crate::ai::providers::{
    InferenceRequest, custom_base_url, endpoint_for_provider, stream_provider_response,
};
use crate::ai::sanitizer::StreamSanitizer;
use crate::config::secrets::redact_sensitive_tokens;
use crate::config::settings::{LlmProviderId, ProviderRoute};
use serde::Serialize;
use std::time::{Duration, Instant};

const TEST_SYSTEM_PROMPT: &str = "This is a connection test.";
const TEST_PROMPT: &str = "Reply with only the word OK.";
const TEST_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_REPLY_CHARS: usize = 120;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RouteTestReport {
    pub reply: String,
    pub elapsed_ms: u64,
}

fn tested_endpoint(route: &ProviderRoute) -> Option<String> {
    if route.provider == LlmProviderId::Custom
        && custom_base_url(route.base_url.as_deref()).is_none()
    {
        return None;
    }
    Some(endpoint_for_provider(
        route.provider,
        route.base_url.as_deref(),
        &route.model,
    ))
}

/// Sends the test prompt with the route's model and Base URL. On failure the error names the
/// address that was called; it never contains the key.
pub async fn test_route(
    client: &reqwest::Client,
    route: &ProviderRoute,
    api_key: Option<&str>,
) -> Result<RouteTestReport, String> {
    let endpoint = tested_endpoint(route);
    let req = InferenceRequest {
        system_prompt: TEST_SYSTEM_PROMPT.to_string(),
        history: Vec::new(),
        user_prompt: TEST_PROMPT.to_string(),
        image_jpeg: None,
        ..Default::default()
    };
    let started = Instant::now();
    let mut sanitizer = StreamSanitizer::default();
    let mut reply = String::new();
    let result = tokio::time::timeout(
        TEST_TIMEOUT,
        stream_provider_response(
            client,
            route.provider,
            &route.model,
            route.base_url.as_deref(),
            api_key,
            &req,
            |raw| reply.push_str(&sanitizer.push(raw)),
        ),
    )
    .await;
    reply.push_str(&sanitizer.flush());
    let elapsed_ms = started.elapsed().as_millis() as u64;
    let outcome = match result {
        Err(_) => Err(format!("No reply within {} s", TEST_TIMEOUT.as_secs())),
        Ok(Err(err)) => Err(err),
        Ok(Ok(())) => summarize_reply(&reply, elapsed_ms),
    };
    outcome.map_err(|err| failure_text(&err, endpoint.as_deref()))
}

/// Joins the reply into one line and cuts it. An empty reply is an error: the server answered,
/// but not with a chat stream (for example a web page, or a model that gives no text).
pub fn summarize_reply(reply: &str, elapsed_ms: u64) -> Result<RouteTestReport, String> {
    let text = reply.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Err(
            "The server answered, but sent no text. Check the model id and the Base URL."
                .to_string(),
        );
    }
    let reply = if text.chars().count() > MAX_REPLY_CHARS {
        let cut: String = text.chars().take(MAX_REPLY_CHARS).collect();
        format!("{cut}...")
    } else {
        text
    };
    Ok(RouteTestReport { reply, elapsed_ms })
}

pub fn failure_text(err: &str, endpoint: Option<&str>) -> String {
    let safe_err = redact_sensitive_tokens(err.trim());
    match endpoint {
        Some(url) => format!("{safe_err} (address: {url})"),
        None => safe_err,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reply_becomes_one_short_line() {
        let report = summarize_reply("  OK\n\n", 812).unwrap();
        assert_eq!(report.reply, "OK");
        assert_eq!(report.elapsed_ms, 812);

        let long = "word ".repeat(100);
        let cut = summarize_reply(&long, 5).unwrap().reply;
        assert!(cut.ends_with("..."));
        assert_eq!(cut.chars().count(), MAX_REPLY_CHARS + 3);
    }

    #[test]
    fn empty_reply_is_an_error() {
        let err = summarize_reply(" \n ", 300).unwrap_err();
        assert!(err.contains("sent no text"), "{err}");
    }

    #[test]
    fn failure_names_the_address() {
        let text = failure_text(
            "Request failed (HTTP 404 Not Found from Custom): not found\n",
            Some("https://example.com/chat/completions"),
        );
        assert_eq!(
            text,
            "Request failed (HTTP 404 Not Found from Custom): not found (address: https://example.com/chat/completions)"
        );
        assert_eq!(
            failure_text("Custom route has no Base URL.", None),
            "Custom route has no Base URL."
        );
    }

    #[test]
    fn custom_route_without_url_omits_bogus_endpoint() {
        let placeholder_route = ProviderRoute {
            provider: LlmProviderId::Custom,
            enabled: true,
            model: "my-model".to_string(),
            base_url: Some("https://api.example.com/v1".to_string()),
        };
        assert_eq!(tested_endpoint(&placeholder_route), None);
    }
}
