use crate::config::settings::SttEngineMode;
use reqwest::multipart;
use serde::Deserialize;

/// Encodes 16kHz mono float PCM into an in-memory standard RIFF/WAV byte buffer.
pub fn encode_pcm16_wav(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let riff_len = 36 + data_len;
    let byte_rate = sample_rate * 2;
    let mut wav = Vec::with_capacity(44 + data_len as usize);

    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_len.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM linear format
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());

    for &sample in samples {
        let clamped = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        wav.extend_from_slice(&clamped.to_le_bytes());
    }
    wav
}

#[derive(Deserialize)]
struct OpenAiSttResponse {
    text: Option<String>,
}

#[derive(Deserialize)]
struct DeepgramResponse {
    results: Option<DeepgramResults>,
}

#[derive(Deserialize)]
struct DeepgramResults {
    channels: Vec<DeepgramChannel>,
}

#[derive(Deserialize)]
struct DeepgramChannel {
    alternatives: Vec<DeepgramAlternative>,
}

#[derive(Deserialize)]
struct DeepgramAlternative {
    transcript: Option<String>,
}

#[derive(Deserialize)]
struct AzureSttResponse {
    #[serde(rename = "DisplayText")]
    display_text: Option<String>,
}

/// Optional cloud STT fallback when local Whisper is disabled or bypassed.
pub async fn transcribe_cloud(
    client: &reqwest::Client,
    engine: SttEngineMode,
    api_key: &str,
    azure_region: Option<&str>,
    language: &str,
    samples_16khz: &[f32],
) -> Result<String, String> {
    if samples_16khz.is_empty() {
        return Ok(String::new());
    }
    let wav = encode_pcm16_wav(samples_16khz, 16_000);

    match engine {
        SttEngineMode::GroqWhisper => {
            let file_part = multipart::Part::bytes(wav)
                .file_name("turn.wav")
                .mime_str("audio/wav")
                .map_err(|e| e.to_string())?;
            let mut form = multipart::Form::new()
                .text("model", "whisper-large-v3-turbo")
                .part("file", file_part);
            if !language.is_empty() && language != "auto" {
                form = form.text("language", language.to_string());
            }
            let res = client
                .post("https://api.groq.com/openai/v1/audio/transcriptions")
                .bearer_auth(api_key)
                .multipart(form)
                .send()
                .await
                .map_err(|e| format!("Groq Whisper request error: {e}"))?;
            if !res.status().is_success() {
                return Err(format!("Groq Whisper HTTP {}", res.status()));
            }
            let body: OpenAiSttResponse = res.json().await.map_err(|e| e.to_string())?;
            Ok(body.text.unwrap_or_default().trim().to_string())
        }
        SttEngineMode::Deepgram => {
            let lang_param = if language.is_empty() || language == "auto" {
                "en"
            } else {
                language
            };
            let url = format!(
                "https://api.deepgram.com/v1/listen?model=nova-3&smart_format=true&language={lang_param}"
            );
            let res = client
                .post(url)
                .header("Authorization", format!("Token {api_key}"))
                .header("Content-Type", "audio/wav")
                .body(wav)
                .send()
                .await
                .map_err(|e| format!("Deepgram request error: {e}"))?;
            if !res.status().is_success() {
                return Err(format!("Deepgram HTTP {}", res.status()));
            }
            let body: DeepgramResponse = res.json().await.map_err(|e| e.to_string())?;
            Ok(body
                .results
                .and_then(|r| r.channels.into_iter().next())
                .and_then(|c| c.alternatives.into_iter().next())
                .and_then(|a| a.transcript)
                .unwrap_or_default()
                .trim()
                .to_string())
        }
        SttEngineMode::AzureRest => {
            let region = azure_region
                .filter(|r| !r.trim().is_empty())
                .ok_or_else(|| "Azure region is required for Azure Speech REST".to_string())?;
            let lang = if language.is_empty() || language == "auto" || language == "en" {
                "en-US"
            } else {
                language
            };
            let url = format!(
                "https://{region}.stt.speech.microsoft.com/speech/recognition/conversation/cognitiveservices/v1?language={lang}"
            );
            let res = client
                .post(url)
                .header("Ocp-Apim-Subscription-Key", api_key)
                .header(
                    "Content-Type",
                    "audio/wav; codecs=audio/pcm; samplerate=16000",
                )
                .body(wav)
                .send()
                .await
                .map_err(|e| format!("Azure Speech request error: {e}"))?;
            if !res.status().is_success() {
                return Err(format!("Azure Speech HTTP {}", res.status()));
            }
            let body: AzureSttResponse = res.json().await.map_err(|e| e.to_string())?;
            Ok(body.display_text.unwrap_or_default().trim().to_string())
        }
        SttEngineMode::LocalWhisper => Err("local whisper selected".to_string()),
        SttEngineMode::LocalServer => {
            Err("the local server engine uses transcribe_local_server".to_string())
        }
        SttEngineMode::GeminiLive => {
            Err("Gemini Live streams audio and does not upload turns".to_string())
        }
    }
}

/// Checks the local server address: a full http or https link.
pub fn local_stt_endpoint(raw: &str) -> Result<reqwest::Url, String> {
    let raw = raw.trim();
    let bad = || {
        format!(
            "The local STT server address `{raw}` is not a full link, such as http://127.0.0.1:8080/inference."
        )
    };
    let url = reqwest::Url::parse(raw).map_err(|_| bad())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(bad());
    }
    Ok(url)
}

/// Sends one speech turn to a local speech-to-text server: the whisper.cpp server
/// (`/inference`) or an OpenAI-style server (`/v1/audio/transcriptions`).
pub async fn transcribe_local_server(
    client: &reqwest::Client,
    endpoint: &str,
    model: &str,
    api_key: Option<&str>,
    language: Option<&str>,
    samples_16khz: &[f32],
) -> Result<String, String> {
    if samples_16khz.is_empty() {
        return Ok(String::new());
    }
    let url = local_stt_endpoint(endpoint)?;
    let file_part = multipart::Part::bytes(encode_pcm16_wav(samples_16khz, 16_000))
        .file_name("turn.wav")
        .mime_str("audio/wav")
        .map_err(|e| e.to_string())?;
    let mut form = multipart::Form::new()
        .part("file", file_part)
        .text("response_format", "json")
        .text("temperature", "0");
    if !model.trim().is_empty() {
        form = form.text("model", model.trim().to_string());
    }
    if let Some(language) = language {
        form = form.text("language", language.to_string());
    }
    let mut request = client.post(url).multipart(form);
    if let Some(key) = api_key.map(str::trim).filter(|key| !key.is_empty()) {
        request = request.bearer_auth(key);
    }
    let res = request.send().await.map_err(|e| {
        format!("Local STT server did not answer: {e}. Check that the server runs.")
    })?;
    let status = res.status();
    let body = res
        .text()
        .await
        .map_err(|e| format!("Local STT server reply failed: {e}"))?;
    if !status.is_success() {
        return Err(format!(
            "Local STT server HTTP {status}: {}",
            reply_excerpt(&body)
        ));
    }
    parse_local_stt_reply(&body)
}

fn reply_excerpt(body: &str) -> String {
    body.trim().chars().take(200).collect()
}

/// The `text` field of a JSON reply, or the whole reply when the server sends plain text.
fn parse_local_stt_reply(body: &str) -> Result<String, String> {
    let trimmed = body.trim();
    if !trimmed.starts_with('{') {
        return Ok(trimmed.to_string());
    }
    let value: serde_json::Value = serde_json::from_str(trimmed)
        .map_err(|e| format!("Local STT server sent bad JSON: {e}"))?;
    value
        .get("text")
        .and_then(serde_json::Value::as_str)
        .map(|text| text.trim().to_string())
        .ok_or_else(|| {
            format!(
                "Local STT server reply has no text field: {}",
                reply_excerpt(trimmed)
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread::JoinHandle;

    /// Answers one HTTP request on a free local port. The thread returns the raw request.
    fn serve_once(status_line: &'static str, body: &'static str) -> (String, JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        let addr = listener.local_addr().expect("test server address");
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept request");
            let mut raw = Vec::new();
            let mut buf = [0u8; 16 * 1024];
            loop {
                let n = stream.read(&mut buf).expect("read request");
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..n]);
                let Some(head_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
                    continue;
                };
                let head = String::from_utf8_lossy(&raw[..head_end]).to_ascii_lowercase();
                if head.contains("transfer-encoding: chunked") {
                    if raw.ends_with(b"\r\n0\r\n\r\n") {
                        break;
                    }
                    continue;
                }
                let length = head
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length:"))
                    .and_then(|value| value.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if raw.len() >= head_end + 4 + length {
                    break;
                }
            }
            let reply = format!(
                "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).expect("write reply");
            String::from_utf8_lossy(&raw).into_owned()
        });
        (format!("http://{addr}/inference"), handle)
    }

    #[tokio::test]
    async fn local_server_gets_the_wav_model_language_and_key() {
        let (url, server) =
            serve_once("HTTP/1.1 200 OK", r#"{"text":"  hello from the server  "}"#);
        let client = reqwest::Client::new();
        let text = transcribe_local_server(
            &client,
            &url,
            " Systran/faster-whisper-small ",
            Some("test-key"),
            Some("ta"),
            &[0.1; 1600],
        )
        .await
        .expect("transcript");
        assert_eq!(text, "hello from the server");
        let request = server.join().expect("server thread");
        assert!(
            request.starts_with("POST /inference HTTP/1.1"),
            "{request:.80}"
        );
        assert!(
            request
                .to_ascii_lowercase()
                .contains("authorization: bearer test-key")
        );
        for part in [
            "name=\"file\"; filename=\"turn.wav\"",
            "RIFF",
            "name=\"model\"\r\n\r\nSystran/faster-whisper-small\r\n",
            "name=\"language\"\r\n\r\nta\r\n",
            "name=\"response_format\"\r\n\r\njson\r\n",
        ] {
            assert!(request.contains(part), "missing {part:?}");
        }
    }

    #[tokio::test]
    async fn local_server_without_key_model_or_language_and_with_a_plain_text_reply() {
        let (url, server) = serve_once("HTTP/1.1 200 OK", " plain words \n");
        let client = reqwest::Client::new();
        let text = transcribe_local_server(&client, &url, "  ", None, None, &[0.0; 160])
            .await
            .expect("transcript");
        assert_eq!(text, "plain words");
        let request = server.join().expect("server thread").to_ascii_lowercase();
        assert!(!request.contains("authorization:"));
        assert!(!request.contains("name=\"model\""));
        assert!(!request.contains("name=\"language\""));
    }

    #[tokio::test]
    async fn local_server_errors_say_what_went_wrong() {
        let client = reqwest::Client::new();
        let (url, server) = serve_once("HTTP/1.1 500 Internal Server Error", "model not loaded");
        let err = transcribe_local_server(&client, &url, "", None, None, &[0.0; 160])
            .await
            .unwrap_err();
        assert!(
            err.contains("HTTP 500") && err.contains("model not loaded"),
            "{err}"
        );
        server.join().expect("server thread");

        let (url, server) = serve_once("HTTP/1.1 200 OK", r#"{"error":"busy"}"#);
        let err = transcribe_local_server(&client, &url, "", None, None, &[0.0; 160])
            .await
            .unwrap_err();
        assert!(err.contains("no text field"), "{err}");
        server.join().expect("server thread");

        let closed = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = closed.local_addr().expect("address").port();
        drop(closed);
        let err = transcribe_local_server(
            &client,
            &format!("http://127.0.0.1:{port}/inference"),
            "",
            None,
            None,
            &[0.0; 160],
        )
        .await
        .unwrap_err();
        assert!(err.contains("Check that the server runs"), "{err}");

        for bad in ["127.0.0.1:8080/inference", "ftp://127.0.0.1/inference", ""] {
            assert!(local_stt_endpoint(bad).is_err(), "{bad}");
        }
        assert_eq!(
            transcribe_local_server(&client, "http://127.0.0.1:9/x", "", None, None, &[])
                .await
                .as_deref(),
            Ok("")
        );
    }

    #[test]
    fn encode_pcm16_wav_writes_valid_riff_header_and_length() {
        let wav = encode_pcm16_wav(&[0.0, 0.5, -0.5, 1.0], 16_000);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), 44 + 8);
    }
}
