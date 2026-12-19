use crate::config::settings::WhisperModelId;
use crate::stt::vad::is_whisper_hallucination;
use futures_util::StreamExt;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WhisperModelSpec {
    pub id: WhisperModelId,
    pub filename: &'static str,
    pub url: &'static str,
    pub approx_mb: u32,
    pub installed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDownloadProgress {
    pub model_id: WhisperModelId,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: u8,
    pub done: bool,
    pub status: String,
    pub error: Option<String>,
}

/// Shared pause/resume/cancel state for active Whisper GGML downloads.
#[derive(Clone, Default)]
pub struct DownloadControl {
    paused: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    active: Arc<AtomicBool>,
}

impl DownloadControl {
    pub fn reset_for_start(&self) {
        self.paused.store(false, Ordering::SeqCst);
        self.cancelled.store(false, Ordering::SeqCst);
        self.active.store(true, Ordering::SeqCst);
    }

    pub fn pause(&self) {
        if self.active.load(Ordering::Acquire) {
            self.paused.store(true, Ordering::SeqCst);
        }
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.paused.store(false, Ordering::SeqCst);
        self.active.store(false, Ordering::SeqCst);
    }

    pub fn finish(&self) {
        self.paused.store(false, Ordering::SeqCst);
        self.active.store(false, Ordering::SeqCst);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

/// The language to give whisper.cpp: any code or name it knows ("it", "italian"),
/// or None to auto-detect ("auto", empty, or a value whisper.cpp does not know).
fn whisper_language(language: &str) -> Option<String> {
    let lang = language.trim().to_ascii_lowercase();
    (lang != "auto" && !lang.contains('\0') && whisper_rs::get_lang_id(&lang).is_some())
        .then_some(lang)
}

pub fn model_metadata(id: WhisperModelId) -> (&'static str, &'static str, u32) {
    match id {
        WhisperModelId::BaseEnQ5 => (
            "ggml-base.en-q5_1.bin",
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en-q5_1.bin",
            60,
        ),
        WhisperModelId::SmallQ5 => (
            "ggml-small-q5_1.bin",
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin",
            190,
        ),
        WhisperModelId::LargeV3TurboQ5 => (
            "ggml-large-v3-turbo-q5_0.bin",
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin",
            574,
        ),
    }
}

fn should_unload_after_idle(elapsed: Duration, threshold: Duration) -> bool {
    elapsed >= threshold
}

struct LoadedWhisper {
    model_id: WhisperModelId,
    ctx: WhisperContext,
    last_used: Instant,
}

/// Embedded `whisper.cpp` transcription engine with lazy load + idle RAM reclamation.
pub struct WhisperEngine {
    models_dir: PathBuf,
    loaded: Mutex<Option<LoadedWhisper>>,
    idle_unload_after: Duration,
}

impl WhisperEngine {
    pub fn new(models_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&models_dir);
        Self {
            models_dir,
            loaded: Mutex::new(None),
            idle_unload_after: Duration::from_secs(180),
        }
    }

    pub fn model_path(&self, id: WhisperModelId) -> PathBuf {
        let (filename, _, _) = model_metadata(id);
        self.models_dir.join(filename)
    }

    pub fn list_models(&self) -> Vec<WhisperModelSpec> {
        [
            WhisperModelId::BaseEnQ5,
            WhisperModelId::SmallQ5,
            WhisperModelId::LargeV3TurboQ5,
        ]
        .into_iter()
        .map(|id| {
            let (filename, url, approx_mb) = model_metadata(id);
            WhisperModelSpec {
                id,
                filename,
                url,
                approx_mb,
                installed: self.model_path(id).is_file(),
            }
        })
        .collect()
    }

    pub fn unload_if_idle(&self) {
        if let Ok(mut guard) = self.loaded.try_lock()
            && let Some(active) = guard.as_ref()
            && should_unload_after_idle(active.last_used.elapsed(), self.idle_unload_after)
        {
            tracing::info!(model = ?active.model_id, "unloaded idle Whisper GGML model from RAM");
            *guard = None;
        }
    }

    pub fn unload(&self) {
        if let Ok(mut guard) = self.loaded.lock() {
            if let Some(active) = guard.as_ref() {
                tracing::info!(model = ?active.model_id, "unloaded Whisper GGML model from RAM");
            }
            *guard = None;
        }
    }

    pub fn transcribe_pcm(
        &self,
        model_id: WhisperModelId,
        language: &str,
        samples_16khz: &[f32],
    ) -> Result<String, String> {
        if samples_16khz.is_empty() {
            return Ok(String::new());
        }

        let path = self.model_path(model_id);
        if !path.is_file() {
            return Err(format!(
                "Whisper model `{}` is not downloaded yet ({})",
                model_metadata(model_id).0,
                path.display()
            ));
        }

        let mut guard = self
            .loaded
            .lock()
            .map_err(|_| "whisper context lock poisoned".to_string())?;

        let needs_reload = guard.as_ref().is_none_or(|m| m.model_id != model_id);
        if needs_reload {
            let params = WhisperContextParameters::default();
            let ctx = WhisperContext::new_with_params(&path, params)
                .map_err(|e| format!("failed loading whisper GGML model: {e}"))?;
            *guard = Some(LoadedWhisper {
                model_id,
                ctx,
                last_used: Instant::now(),
            });
        }

        let active = guard
            .as_mut()
            .ok_or_else(|| "whisper context missing".to_string())?;
        active.last_used = Instant::now();

        let mut state = active
            .ctx
            .create_state()
            .map_err(|e| format!("failed creating whisper state: {e}"))?;

        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 8) as i32)
            .unwrap_or(4);
        params.set_n_threads(threads);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_no_context(true);
        params.set_suppress_blank(true);

        let language = whisper_language(language);
        // detect_language must stay false: when true, whisper.cpp stops right after
        // detecting the language and returns no text. A None language alone makes
        // whisper.cpp detect the language and then transcribe.
        params.set_detect_language(false);
        params.set_language(language.as_deref());

        state
            .full(params, samples_16khz)
            .map_err(|e| format!("whisper transcription failed: {e}"))?;

        let mut out = String::new();
        for seg in state.as_iter() {
            if let Ok(text) = seg.to_str() {
                let piece = text.trim();
                if !piece.is_empty() {
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    out.push_str(piece);
                }
            }
        }
        drop(state);
        active.last_used = Instant::now();

        if is_whisper_hallucination(&out) {
            return Ok(String::new());
        }
        Ok(out.trim().to_string())
    }

    pub async fn download_model<F>(
        &self,
        client: &reqwest::Client,
        model_id: WhisperModelId,
        control: &DownloadControl,
        mut on_progress: F,
    ) -> Result<PathBuf, String>
    where
        F: FnMut(ModelDownloadProgress),
    {
        let (_, url, _) = model_metadata(model_id);
        let dest = self.model_path(model_id);
        control.reset_for_start();
        let res = download_file_resumable(
            client,
            url,
            &dest,
            control,
            |downloaded_bytes, total_bytes, status| {
                let percent = total_bytes
                    .filter(|t| *t > 0)
                    .map(|t| ((downloaded_bytes.saturating_mul(100)) / t).min(100) as u8)
                    .unwrap_or(0);
                on_progress(ModelDownloadProgress {
                    model_id,
                    downloaded_bytes,
                    total_bytes,
                    percent,
                    done: false,
                    status: status.to_string(),
                    error: None,
                });
            },
        )
        .await;
        control.finish();

        if let Err(err) = res {
            let status = if control.is_cancelled() {
                "cancelled"
            } else {
                "error"
            };
            on_progress(ModelDownloadProgress {
                model_id,
                downloaded_bytes: 0,
                total_bytes: None,
                percent: 0,
                done: true,
                status: status.to_string(),
                error: Some(err.clone()),
            });
            return Err(err);
        }

        let size = fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
        on_progress(ModelDownloadProgress {
            model_id,
            downloaded_bytes: size,
            total_bytes: Some(size),
            percent: 100,
            done: true,
            status: "done".to_string(),
            error: None,
        });
        Ok(dest)
    }
}

pub async fn download_file_atomic<F>(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    mut on_chunk: F,
) -> Result<(), String>
where
    F: FnMut(u64, Option<u64>),
{
    let ctrl = DownloadControl::default();
    ctrl.reset_for_start();
    download_file_resumable(client, url, dest, &ctrl, |d, t, _| on_chunk(d, t)).await
}

/// Resumable download with pause/resume (HTTP Range) and clean cancellation.
pub async fn download_file_resumable<F>(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    control: &DownloadControl,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(u64, Option<u64>, &'static str),
{
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("failed creating model dir: {e}"))?;
    }

    let tmp_path = dest.with_extension("part");
    let mut downloaded: u64 = tokio::fs::metadata(&tmp_path)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    let mut total_bytes: Option<u64> = None;
    let mut transient_retries: u8 = 0;

    loop {
        if control.is_cancelled() {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return Err("Download cancelled by user".to_string());
        }
        if control.is_paused() {
            on_progress(downloaded, total_bytes, "paused");
            while control.is_paused() {
                if control.is_cancelled() {
                    let _ = tokio::fs::remove_file(&tmp_path).await;
                    return Err("Download cancelled by user".to_string());
                }
                tokio::time::sleep(Duration::from_millis(80)).await;
            }
            on_progress(downloaded, total_bytes, "downloading");
        }

        let mut req = client.get(url);
        if downloaded > 0 {
            req = req.header("Range", format!("bytes={downloaded}-"));
        }

        let res = match req.send().await {
            Ok(r) => r,
            Err(_e) if transient_retries < 3 => {
                transient_retries += 1;
                tokio::time::sleep(Duration::from_millis(1200)).await;
                continue;
            }
            Err(e) => return Err(format!("model download request failed: {e}")),
        };
        let status = res.status();
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && downloaded > 0 {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            downloaded = 0;
            continue;
        }
        if !status.is_success() {
            return Err(format!("model download HTTP {status}"));
        }

        let partial = status == reqwest::StatusCode::PARTIAL_CONTENT;
        let mut file = if partial && downloaded > 0 {
            total_bytes = res
                .content_length()
                .map(|len| downloaded.saturating_add(len));
            let mut f = tokio::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&tmp_path)
                .await
                .map_err(|e| format!("failed opening partial model file: {e}"))?;
            f.seek(std::io::SeekFrom::End(0))
                .await
                .map_err(|e| format!("failed seeking partial model file: {e}"))?;
            f
        } else {
            downloaded = 0;
            total_bytes = res.content_length();
            tokio::fs::File::create(&tmp_path)
                .await
                .map_err(|e| format!("failed creating partial model file: {e}"))?
        };

        on_progress(downloaded, total_bytes, "downloading");
        let mut paused_mid_stream = false;
        let mut retry_mid_stream = false;
        let mut stream = res.bytes_stream();
        while let Some(chunk_res) = stream.next().await {
            if control.is_cancelled() {
                drop(file);
                let _ = tokio::fs::remove_file(&tmp_path).await;
                return Err("Download cancelled by user".to_string());
            }
            if control.is_paused() {
                paused_mid_stream = true;
                break;
            }
            let chunk = match chunk_res {
                Ok(c) => c,
                Err(_e) if transient_retries < 3 => {
                    transient_retries += 1;
                    retry_mid_stream = true;
                    break;
                }
                Err(e) => return Err(format!("download stream error: {e}")),
            };
            file.write_all(&chunk)
                .await
                .map_err(|e| format!("failed writing model file: {e}"))?;
            downloaded += chunk.len() as u64;
            on_progress(downloaded, total_bytes, "downloading");
        }

        file.flush()
            .await
            .map_err(|e| format!("failed flushing model file: {e}"))?;
        drop(file);

        if paused_mid_stream {
            continue;
        }
        if retry_mid_stream {
            tokio::time::sleep(Duration::from_millis(1200)).await;
            continue;
        }
        break;
    }

    if dest.exists() {
        let _ = fs::remove_file(dest);
    }
    fs::rename(&tmp_path, dest).map_err(|e| format!("failed finalizing model file: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_control_pause_resume_and_cancel_state_transitions() {
        let ctrl = DownloadControl::default();
        ctrl.reset_for_start();
        assert!(!ctrl.is_paused());
        assert!(!ctrl.is_cancelled());

        ctrl.pause();
        assert!(ctrl.is_paused());

        ctrl.resume();
        assert!(!ctrl.is_paused());

        ctrl.cancel();
        assert!(ctrl.is_cancelled());
        assert!(!ctrl.is_paused());
    }

    #[test]
    fn idle_unload_policy_respects_threshold() {
        let threshold = Duration::from_secs(180);
        assert!(!should_unload_after_idle(
            Duration::from_secs(179),
            threshold
        ));
        assert!(should_unload_after_idle(threshold, threshold));
        assert!(should_unload_after_idle(
            Duration::from_secs(240),
            threshold
        ));
    }

    #[test]
    fn unload_is_safe_and_non_blocking_when_idle_or_locked() {
        let dir = std::env::temp_dir().join("opencluely-whisper-unload-test");
        let engine = WhisperEngine::new(dir.clone());
        engine.unload_if_idle();
        engine.unload();

        // Simulate active transcription holding the mutex: unload_if_idle must not block.
        let guard = engine.loaded.lock().expect("lock loaded mutex");
        engine.unload_if_idle();
        drop(guard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn whisper_language_keeps_known_languages_and_auto_detects_the_rest() {
        assert_eq!(whisper_language(" IT "), Some("it".to_string()));
        assert_eq!(whisper_language("italian"), Some("italian".to_string()));
        assert_eq!(whisper_language("en"), Some("en".to_string()));
        assert_eq!(whisper_language("auto"), None);
        assert_eq!(whisper_language(""), None);
        assert_eq!(whisper_language("klingon"), None);
    }
}
