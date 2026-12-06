use crate::config::settings::WhisperModelId;
use crate::stt::vad::is_whisper_hallucination;
use futures_util::StreamExt;
use serde::Serialize;
use std::fs;
use std::io::Read;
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
    pub filename: String,
    /// Download link of a built-in model. Empty for an added model.
    pub url: String,
    pub approx_mb: u32,
    pub installed: bool,
    /// True for a model that the user added to the models folder.
    pub custom: bool,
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

/// File name, download link and size in MB of a built-in model. `None` for an added model.
pub fn builtin_model_metadata(id: &WhisperModelId) -> Option<(&'static str, &'static str, u32)> {
    match id {
        WhisperModelId::BaseEnQ5 => Some((
            "ggml-base.en-q5_1.bin",
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en-q5_1.bin",
            60,
        )),
        WhisperModelId::SmallQ5 => Some((
            "ggml-small-q5_1.bin",
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin",
            190,
        )),
        WhisperModelId::LargeV3TurboQ5 => Some((
            "ggml-large-v3-turbo-q5_0.bin",
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin",
            574,
        )),
        WhisperModelId::Custom(_) => None,
    }
}

/// File name of a model in the models folder.
pub fn model_file_name(id: &WhisperModelId) -> &str {
    match id {
        WhisperModelId::Custom(name) => name,
        builtin => builtin_model_metadata(builtin)
            .map(|(file, _, _)| file)
            .unwrap_or_default(),
    }
}

/// Longest file name that an added model can have.
const MAX_CUSTOM_MODEL_NAME_LEN: usize = 120;
/// whisper.cpp model files start with the GGML magic number 0x67676d6c, stored little-endian.
const GGML_FILE_MAGIC: [u8; 4] = *b"lmgg";
/// The Silero voice-activity model is in the same folder, but it is not a speech model.
const VAD_MODEL_PREFIX: &str = "ggml-silero";

fn is_builtin_file_name(name: &str) -> bool {
    WhisperModelId::BUILT_IN
        .iter()
        .any(|id| model_file_name(id).eq_ignore_ascii_case(name))
}

fn is_allowed_model_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ' | '(' | ')' | '+')
}

/// True for a plain `.bin` file name that can hold an added model: no folder parts, and not a
/// built-in model or the voice-activity model.
pub fn is_custom_model_file_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    name.len() > ".bin".len()
        && name.len() <= MAX_CUSTOM_MODEL_NAME_LEN
        && lower.ends_with(".bin")
        && !name.starts_with(['.', ' '])
        && name.chars().all(is_allowed_model_name_char)
        && !lower.starts_with(VAD_MODEL_PREFIX)
        && !is_builtin_file_name(name)
}

/// Makes a model file name from a picked file or a link. Other characters become `_`. Says why
/// when the name cannot hold an added model.
pub fn custom_model_file_name(raw: &str) -> Result<String, String> {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw).trim();
    let cleaned: String = base
        .chars()
        .map(|c| {
            if is_allowed_model_name_char(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let cleaned = cleaned.trim_start_matches(['.', ' ']).to_string();
    let lower = cleaned.to_ascii_lowercase();
    if !lower.ends_with(".bin") || cleaned.len() <= ".bin".len() {
        return Err(format!(
            "`{base}` is not a .bin file. Use a whisper.cpp GGML model file, for example ggml-medium.en.bin."
        ));
    }
    if lower.starts_with(VAD_MODEL_PREFIX) {
        return Err("This is the voice-activity file, not a speech model.".to_string());
    }
    if is_builtin_file_name(&cleaned) {
        return Err(format!(
            "`{cleaned}` is a built-in model. Use its Download button in the list."
        ));
    }
    if cleaned.len() > MAX_CUSTOM_MODEL_NAME_LEN {
        return Err(format!(
            "The file name is too long. Use {MAX_CUSTOM_MODEL_NAME_LEN} characters or fewer."
        ));
    }
    debug_assert!(is_custom_model_file_name(&cleaned));
    Ok(cleaned)
}

/// True when a file starts like a whisper.cpp model: the GGML magic, then the vocabulary size.
/// The Silero voice-activity file has the same magic, but a small first field.
pub fn is_whisper_ggml_file(path: &Path) -> bool {
    let mut head = [0u8; 8];
    fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut head))
        .is_ok()
        && head[..4] == GGML_FILE_MAGIC
        && i32::from_le_bytes([head[4], head[5], head[6], head[7]]) > 1_000
}

/// The whisper.cpp models that the user added to the models folder, sorted by name.
pub fn added_models(models_dir: &Path) -> Vec<WhisperModelSpec> {
    let Ok(entries) = fs::read_dir(models_dir) else {
        return Vec::new();
    };
    let mut models: Vec<WhisperModelSpec> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if !is_custom_model_file_name(&name) {
                return None;
            }
            let path = entry.path();
            let size = fs::metadata(&path).ok().filter(|m| m.is_file())?.len();
            if !is_whisper_ggml_file(&path) {
                return None;
            }
            Some(WhisperModelSpec {
                id: WhisperModelId::Custom(name.clone()),
                filename: name,
                url: String::new(),
                approx_mb: u32::try_from(size.div_ceil(1024 * 1024)).unwrap_or(u32::MAX),
                installed: true,
                custom: true,
            })
        })
        .collect();
    models.sort_by_key(|m| m.filename.to_ascii_lowercase());
    models
}

/// Puts a whisper.cpp model file into the models folder and returns its file name. It makes a
/// hard link when the file is on the same drive (no extra disk space), else a copy.
pub fn import_custom_model(source: &Path, models_dir: &Path) -> Result<String, String> {
    let meta = fs::metadata(source).map_err(|_| format!("File not found: {}", source.display()))?;
    if !meta.is_file() {
        return Err("Pick a model file, not a folder.".to_string());
    }
    let raw_name = source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = custom_model_file_name(&raw_name)?;
    if !is_whisper_ggml_file(source) {
        return Err(format!(
            "`{raw_name}` is not a whisper.cpp GGML model. Use a ggml-*.bin file (see docs/LOCAL_STT_MODELS.md)."
        ));
    }
    fs::create_dir_all(models_dir).map_err(|e| format!("failed creating models folder: {e}"))?;
    let dest = models_dir.join(&name);
    if dest.exists() {
        let same_file = matches!(
            (fs::canonicalize(source), fs::canonicalize(&dest)),
            (Ok(a), Ok(b)) if a == b
        );
        if same_file {
            return Ok(name);
        }
        return Err(format!(
            "A model named `{name}` is already in the models folder."
        ));
    }
    if fs::hard_link(source, &dest).is_err() {
        let tmp = dest.with_extension("part");
        fs::copy(source, &tmp).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("failed copying the model: {e}")
        })?;
        fs::rename(&tmp, &dest).map_err(|e| format!("failed finishing the copy: {e}"))?;
    }
    Ok(name)
}

/// Checks a model download link and returns the link to fetch and the model file name. A
/// Hugging Face page link (`/blob/`) becomes its file link (`/resolve/`).
pub fn custom_model_link(raw: &str) -> Result<(String, String), String> {
    let mut url = reqwest::Url::parse(raw.trim())
        .map_err(|_| "Enter a full link that starts with https://".to_string())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("Enter a full link that starts with https://".to_string());
    }
    let is_hugging_face = matches!(url.host_str(), Some("huggingface.co" | "hf.co"));
    if is_hugging_face && url.path().contains("/blob/") {
        let fixed = url.path().replacen("/blob/", "/resolve/", 1);
        url.set_path(&fixed);
    }
    let last = url
        .path_segments()
        .and_then(|mut segments| segments.next_back())
        .unwrap_or_default()
        .to_string();
    let name = custom_model_file_name(&last)?;
    Ok((url.to_string(), name))
}

/// Whisper language code for a setting such as `en`, `ta`, `Tamil` or `pt-BR`. `None` means
/// that Whisper detects the language. An unknown value uses English.
pub fn whisper_language_code(setting: &str) -> Option<&'static str> {
    let lang = setting.trim().to_ascii_lowercase();
    if lang.is_empty() || lang == "auto" {
        return None;
    }
    let base = lang.split(['-', '_']).next().unwrap_or_default();
    if base.is_empty() || base.contains('\0') {
        return Some("en");
    }
    whisper_rs::get_lang_id(base)
        .and_then(whisper_rs::get_lang_str)
        .or(Some("en"))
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

    pub fn model_path(&self, id: &WhisperModelId) -> PathBuf {
        self.models_dir.join(model_file_name(id))
    }

    pub fn models_dir(&self) -> &Path {
        &self.models_dir
    }

    /// The built-in models, then the models that the user added.
    pub fn list_models(&self) -> Vec<WhisperModelSpec> {
        let mut models: Vec<WhisperModelSpec> = WhisperModelId::BUILT_IN
            .into_iter()
            .filter_map(|id| {
                let (filename, url, approx_mb) = builtin_model_metadata(&id)?;
                Some(WhisperModelSpec {
                    installed: self.model_path(&id).is_file(),
                    id,
                    filename: filename.to_string(),
                    url: url.to_string(),
                    approx_mb,
                    custom: false,
                })
            })
            .collect();
        models.extend(added_models(&self.models_dir));
        models
    }

    pub fn unload_if_idle(&self) {
        if let Ok(mut guard) = self.loaded.lock()
            && let Some(active) = guard.as_ref()
            && active.last_used.elapsed() >= self.idle_unload_after
        {
            *guard = None;
        }
    }

    pub fn unload(&self) {
        if let Ok(mut guard) = self.loaded.lock() {
            *guard = None;
        }
    }

    pub fn transcribe_pcm(
        &self,
        model_id: &WhisperModelId,
        language: &str,
        samples_16khz: &[f32],
    ) -> Result<String, String> {
        if samples_16khz.is_empty() {
            return Ok(String::new());
        }

        let path = self.model_path(model_id);
        if !path.is_file() {
            return Err(format!(
                "Whisper model `{}` is not in the models folder ({})",
                model_file_name(model_id),
                path.display()
            ));
        }

        let mut guard = self
            .loaded
            .lock()
            .map_err(|_| "whisper context lock poisoned".to_string())?;

        let needs_reload = guard.as_ref().is_none_or(|m| m.model_id != *model_id);
        if needs_reload {
            let params = WhisperContextParameters::default();
            let ctx = WhisperContext::new_with_params(&path, params)
                .map_err(|e| format!("failed loading whisper GGML model: {e}"))?;
            *guard = Some(LoadedWhisper {
                model_id: model_id.clone(),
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

        // `detect_language` makes whisper.cpp stop after it finds the language, with no text.
        // A null language detects the language and then transcribes.
        params.set_detect_language(false);
        params.set_language(whisper_language_code(language));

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

        if is_whisper_hallucination(&out) {
            return Ok(String::new());
        }
        Ok(out.trim().to_string())
    }

    /// Downloads a built-in model, or an added model from `url` (the link of a built-in model
    /// is fixed). The file must be a whisper.cpp GGML model, else it is deleted.
    pub async fn download_model<F>(
        &self,
        client: &reqwest::Client,
        model_id: WhisperModelId,
        url: &str,
        control: &DownloadControl,
        mut on_progress: F,
    ) -> Result<PathBuf, String>
    where
        F: FnMut(ModelDownloadProgress),
    {
        let url = builtin_model_metadata(&model_id).map_or(url, |(_, builtin_url, _)| builtin_url);
        let dest = self.model_path(&model_id);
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
                    model_id: model_id.clone(),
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

        let res = res.and_then(|()| {
            if is_whisper_ggml_file(&dest) {
                Ok(())
            } else {
                let _ = fs::remove_file(&dest);
                Err(
                    "The downloaded file is not a whisper.cpp GGML model. Check the link."
                        .to_string(),
                )
            }
        });
        if let Err(err) = res {
            let status = if control.is_cancelled() {
                "cancelled"
            } else {
                "error"
            };
            on_progress(ModelDownloadProgress {
                model_id: model_id.clone(),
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
    use std::sync::atomic::AtomicUsize;

    fn temp_dir(tag: &str) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "opencluely-test-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    /// A file with a whisper.cpp header: GGML magic, then the vocabulary size.
    fn write_model(path: &Path, vocab: i32) {
        let mut bytes = GGML_FILE_MAGIC.to_vec();
        bytes.extend_from_slice(&vocab.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 64]);
        fs::write(path, bytes).expect("write model file");
    }

    #[test]
    fn added_model_names_are_plain_bin_files() {
        for good in [
            "ggml-medium.en-q5_0.bin",
            "my model (v2).bin",
            "GGML-TAMIL+SMALL.BIN",
        ] {
            assert!(is_custom_model_file_name(good), "{good}");
        }
        for bad in [
            "",
            ".bin",
            "ggml-medium.gguf",
            "../ggml.bin",
            "dir/ggml.bin",
            "dir\\ggml.bin",
            "C:ggml.bin",
            ".hidden.bin",
            "ggml-silero-v5.1.2.bin",
            "ggml-base.en-q5_1.bin",
            "GGML-SMALL-Q5_1.BIN",
            "na\u{ef}ve.bin",
        ] {
            assert!(!is_custom_model_file_name(bad), "{bad}");
        }
        assert_eq!(
            custom_model_file_name(r"C:\models\ggml model #2.bin").as_deref(),
            Ok("ggml model _2.bin")
        );
        assert_eq!(
            custom_model_file_name("..ggml.bin").as_deref(),
            Ok("ggml.bin")
        );
        assert!(custom_model_file_name("model.gguf").is_err());
        assert!(custom_model_file_name("ggml-silero-v6.bin").is_err());
        assert!(custom_model_file_name("ggml-small-q5_1.bin").is_err());
    }

    #[test]
    fn only_whisper_ggml_files_show_as_added_models() {
        let dir = temp_dir("list");
        write_model(&dir.join("ggml-medium.en.bin"), 51_864);
        write_model(&dir.join("Zeta model.bin"), 51_866);
        write_model(&dir.join("ggml-silero-v5.1.2.bin"), 10);
        write_model(&dir.join("vad-renamed.bin"), 10);
        write_model(&dir.join("ggml-small-q5_1.bin"), 51_865);
        write_model(&dir.join("ggml-large.part"), 51_866);
        fs::write(dir.join("notes.bin"), b"not a model").expect("write text file");
        fs::create_dir(dir.join("folder.bin")).expect("create folder");

        let added: Vec<String> = added_models(&dir)
            .into_iter()
            .map(|m| {
                assert!(m.custom && m.installed && m.url.is_empty());
                assert_eq!(m.id, WhisperModelId::Custom(m.filename.clone()));
                m.filename
            })
            .collect();
        assert_eq!(added, ["ggml-medium.en.bin", "Zeta model.bin"]);

        let all = WhisperEngine::new(dir.clone()).list_models();
        let ids: Vec<String> = all.iter().map(|m| m.id.as_id()).collect();
        assert_eq!(
            ids,
            [
                "base.en.q5_1",
                "small.q5_0",
                "large-v3-turbo-q5_0",
                "custom:ggml-medium.en.bin",
                "custom:Zeta model.bin"
            ]
        );
        assert!(!all[0].installed && all[1].installed && !all[1].custom);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn importing_a_model_puts_it_in_the_models_folder_once() {
        let src_dir = temp_dir("import-src");
        let models = temp_dir("import-models");
        let source = src_dir.join("ggml-tamil small.bin");
        write_model(&source, 51_865);

        assert_eq!(
            import_custom_model(&source, &models).as_deref(),
            Ok("ggml-tamil small.bin")
        );
        let added = models.join("ggml-tamil small.bin");
        assert!(is_whisper_ggml_file(&added));
        assert!(
            import_custom_model(&source, &models)
                .unwrap_err()
                .contains("already in the models folder")
        );
        assert_eq!(
            import_custom_model(&added, &models).as_deref(),
            Ok("ggml-tamil small.bin")
        );

        let text = src_dir.join("not-a-model.bin");
        fs::write(&text, b"plain text").expect("write text file");
        assert!(
            import_custom_model(&text, &models)
                .unwrap_err()
                .contains("not a whisper.cpp GGML model")
        );
        assert!(
            import_custom_model(&src_dir.join("missing.bin"), &models)
                .unwrap_err()
                .contains("not found")
        );
        assert!(import_custom_model(&src_dir, &models).is_err());
        assert!(!models.join("not-a-model.bin").exists());
        let _ = fs::remove_dir_all(&src_dir);
        let _ = fs::remove_dir_all(&models);
    }

    #[test]
    fn model_links_must_name_a_bin_file() {
        let (url, name) = custom_model_link(
            "https://huggingface.co/ggerganov/whisper.cpp/blob/main/ggml-medium.en-q5_0.bin",
        )
        .expect("hugging face page link");
        assert_eq!(
            url,
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-medium.en-q5_0.bin"
        );
        assert_eq!(name, "ggml-medium.en-q5_0.bin");
        let (url, _) = custom_model_link(
            " https://huggingface.co/x/y/resolve/main/ggml-tiny.bin?download=true ",
        )
        .expect("file link with a query");
        assert_eq!(
            url,
            "https://huggingface.co/x/y/resolve/main/ggml-tiny.bin?download=true"
        );
        let (url, _) =
            custom_model_link("https://example.com/blob/ggml-x.bin").expect("other host");
        assert_eq!(url, "https://example.com/blob/ggml-x.bin");
        for bad in [
            "ftp://example.com/ggml-tiny.bin",
            "huggingface.co/x/ggml-tiny.bin",
            "https://example.com/models/",
            "https://example.com/model.gguf",
            "https://example.com/ggml-small-q5_1.bin",
        ] {
            assert!(custom_model_link(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn whisper_language_codes_accept_codes_names_and_locales() {
        assert_eq!(whisper_language_code("en"), Some("en"));
        assert_eq!(whisper_language_code(" TA "), Some("ta"));
        assert_eq!(whisper_language_code("tamil"), Some("ta"));
        assert_eq!(whisper_language_code("pt-BR"), Some("pt"));
        assert_eq!(whisper_language_code("zh_CN"), Some("zh"));
        assert_eq!(whisper_language_code("auto"), None);
        assert_eq!(whisper_language_code(""), None);
        assert_eq!(whisper_language_code("xx"), Some("en"));
    }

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
}
