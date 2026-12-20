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

/// Maps a bare ISO 639-1 code (what whisper.cpp and the rest of OpenCluely use, e.g. "hi", "ja")
/// to the BCP-47 locale Azure Speech-to-Text's REST API requires. Before, every non-English
/// code (every value `whisper_language` can hold besides "en"/"auto") went to Azure unchanged,
/// so Azure rejected it as an unsupported locale. A code that already has a region (e.g.
/// "en-GB" from a hand-edited settings.json) passes through unchanged, same as before.
fn azure_stt_locale(language: &str) -> &str {
    match language {
        "en" => "en-US",
        "hi" => "hi-IN",
        "ta" => "ta-IN",
        "te" => "te-IN",
        "kn" => "kn-IN",
        "ml" => "ml-IN",
        "mr" => "mr-IN",
        "bn" => "bn-IN",
        "gu" => "gu-IN",
        "pa" => "pa-IN",
        "es" => "es-ES",
        "fr" => "fr-FR",
        "de" => "de-DE",
        "it" => "it-IT",
        "pt" => "pt-BR",
        "nl" => "nl-NL",
        "pl" => "pl-PL",
        "ru" => "ru-RU",
        "uk" => "uk-UA",
        "tr" => "tr-TR",
        "ja" => "ja-JP",
        "ko" => "ko-KR",
        "zh" => "zh-CN",
        "vi" => "vi-VN",
        "th" => "th-TH",
        "id" => "id-ID",
        "ar" => "ar-EG",
        "he" => "he-IL",
        "sv" => "sv-SE",
        "fi" => "fi-FI",
        "da" => "da-DK",
        "no" | "nb" => "nb-NO",
        other => other,
    }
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
            let lang = if language.is_empty() || language == "auto" {
                "en-US"
            } else {
                azure_stt_locale(language)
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
        SttEngineMode::GeminiLive => {
            Err("Gemini Live streams audio and does not upload turns".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_pcm16_wav_writes_valid_riff_header_and_length() {
        let wav = encode_pcm16_wav(&[0.0, 0.5, -0.5, 1.0], 16_000);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), 44 + 8);
    }

    #[test]
    fn azure_locale_maps_bare_whisper_codes_to_required_region_tags() {
        // Before, only "en" was mapped; every other bare code (what whisper_language
        // actually holds, e.g. "hi" per the settings test fixtures) went to Azure as-is
        // and Azure rejects a locale without a region.
        assert_eq!(azure_stt_locale("en"), "en-US");
        assert_eq!(azure_stt_locale("hi"), "hi-IN");
        assert_eq!(azure_stt_locale("ja"), "ja-JP");
        assert_eq!(azure_stt_locale("zh"), "zh-CN");
        // A code that already carries a region passes through unchanged.
        assert_eq!(azure_stt_locale("en-GB"), "en-GB");
        // An unmapped code is passed through rather than guessed at.
        assert_eq!(azure_stt_locale("xx"), "xx");
    }
}
