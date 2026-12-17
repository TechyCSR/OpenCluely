//! Offline English speech to text with NVIDIA Nemotron Speech Streaming EN 0.6B, run by
//! sherpa-onnx (int8 ONNX export, 560 ms chunks). Whisper models stay on whisper.cpp.
//!
//! The model is a streaming transducer. A caption of an open turn feeds only the audio that is
//! new since the previous caption of the same turn, so the cost of a caption does not grow with
//! the length of the turn, and the final text needs only the last chunks.
//!
//! The sherpa-onnx DLLs load only when this model is used (see `sherpa_runtime`).

use crate::stt::sherpa_runtime::{Recognizer, Stream, runtime};
use crate::stt::whisper::whisper_language;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Folder below the models directory that holds the model files.
pub const MODEL_FOLDER: &str = "nemotron-streaming-en-0.6b-560ms-int8";
/// The sherpa-onnx export on Hugging Face, pinned to one revision.
pub const MODEL_BASE_URL: &str = "https://huggingface.co/csukuangfj2/sherpa-onnx-nemotron-speech-streaming-en-0.6b-560ms-int8-2026-04-25/resolve/52056fdc070914a48dcd68b31b44d6a6f5b85902";
/// Download size of all model files in MB (1,000,000 bytes), as shown in the model list.
pub const MODEL_APPROX_MB: u32 = 662;
/// Shown under the model in the offline model list.
pub const MODEL_NOTE: &str = "Nemotron Streaming EN 0.6B, English only, NVIDIA Open Model License";
/// The "Notice" text file that the NVIDIA Open Model License asks for with copies of the model,
/// saved next to the model files, and its text.
pub const NOTICE_FILE: &str = "Notice.txt";
pub const NOTICE_TEXT: &str = concat!(
    "Licensed by NVIDIA Corporation under the NVIDIA Open Model License\n",
    "https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/\n",
);

const ENCODER: &str = "encoder.int8.onnx";
const DECODER: &str = "decoder.int8.onnx";
const JOINER: &str = "joiner.int8.onnx";
const TOKENS: &str = "tokens.txt";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelFile {
    pub name: &'static str,
    pub bytes: u64,
}

/// The model files with their exact sizes at the pinned revision, in download order.
pub const MODEL_FILES: [ModelFile; 4] = [
    ModelFile {
        name: TOKENS,
        bytes: 8_952,
    },
    ModelFile {
        name: JOINER,
        bytes: 1_735_862,
    },
    ModelFile {
        name: DECODER,
        bytes: 7_257_753,
    },
    ModelFile {
        name: ENCODER,
        bytes: 652_916_849,
    },
];

/// Silence fed after the last word of a turn. Without it the model can keep back the last
/// word: a test clip ended in "apprehens" instead of "apprehension".
const TAIL_PADDING_SAMPLES: usize = 16_000 * 6 / 10;
static TAIL_PADDING: [f32; TAIL_PADDING_SAMPLES] = [0.0; TAIL_PADDING_SAMPLES];
/// Open turns kept for captions: one for each audio channel (microphone and system audio).
const MAX_OPEN_TURNS: usize = 2;

/// Tells whether the audio is a caption of a turn that can still grow, or the complete turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnPart {
    Caption,
    Final,
}

pub fn model_dir(models_dir: &Path) -> PathBuf {
    models_dir.join(MODEL_FOLDER)
}

pub fn total_bytes(files: &[ModelFile]) -> u64 {
    files.iter().map(|f| f.bytes).sum()
}

/// Bytes done across all files while the file at `index` has `file_done` bytes.
pub fn overall_bytes(files: &[ModelFile], index: usize, file_done: u64) -> u64 {
    total_bytes(&files[..index.min(files.len())]) + file_done
}

/// True when a file with the expected size is at `path`.
pub fn file_complete(path: &Path, bytes: u64) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == bytes)
}

/// Saves the license notice in the model folder `dir`.
pub fn write_notice(dir: &Path) -> std::io::Result<()> {
    fs::write(dir.join(NOTICE_FILE), NOTICE_TEXT)
}

/// True when all files are in `dir` with their expected sizes.
pub fn files_complete(dir: &Path, files: &[ModelFile]) -> bool {
    files
        .iter()
        .all(|f| file_complete(&dir.join(f.name), f.bytes))
}

/// Inference threads: half of the logical processors, 1 to 4. On a 16-thread laptop CPU,
/// 8 threads made the model 2 times slower than 4 threads.
pub fn thread_count(available: usize) -> i32 {
    (available / 2).clamp(1, 4) as i32
}

/// Puts one space between words and removes spaces at the ends.
fn clean_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The model knows English only. As for Whisper, "auto", an empty language or a language that
/// whisper.cpp does not know means auto-detect, which for this model is English.
fn understands_language(language: &str) -> bool {
    whisper_language(language).is_none_or(|lang| lang == "en" || lang == "english")
}

/// A turn that got a caption and can still grow.
struct OpenTurn<S> {
    /// All audio that went into `stream`.
    fed: Vec<f32>,
    stream: S,
}

/// Open turns, the least recently used first.
struct OpenTurns<S> {
    turns: Vec<OpenTurn<S>>,
}

impl<S> Default for OpenTurns<S> {
    fn default() -> Self {
        Self { turns: Vec::new() }
    }
}

impl<S> OpenTurns<S> {
    /// Removes and returns the open turn whose audio is the start of `samples`.
    fn take(&mut self, samples: &[f32]) -> Option<OpenTurn<S>> {
        let index = self.turns.iter().position(|turn| {
            !turn.fed.is_empty()
                && turn.fed.len() <= samples.len()
                && turn.fed[..] == samples[..turn.fed.len()]
        })?;
        Some(self.turns.remove(index))
    }

    /// Keeps a turn for its next caption. When the list is full, the least recently used turn
    /// goes, for example a turn that never got its final text.
    fn put(&mut self, turn: OpenTurn<S>) {
        if self.turns.len() >= MAX_OPEN_TURNS {
            self.turns.remove(0);
        }
        self.turns.push(turn);
    }
}

struct LoadedNemotron {
    // Fields drop in this order, so no stream outlives the recognizer.
    open_turns: OpenTurns<Stream>,
    recognizer: Recognizer,
    last_used: Instant,
}

/// Nemotron recognizer, loaded on first use (about 0.8 GB of RAM) and freed when it is idle,
/// as the Whisper model is.
pub struct NemotronEngine {
    dir: PathBuf,
    loaded: Mutex<Option<LoadedNemotron>>,
    idle_unload_after: Duration,
}

impl NemotronEngine {
    pub fn new(models_dir: &Path) -> Self {
        Self {
            dir: model_dir(models_dir),
            loaded: Mutex::new(None),
            idle_unload_after: Duration::from_secs(180),
        }
    }

    pub fn is_installed(&self) -> bool {
        files_complete(&self.dir, &MODEL_FILES)
    }

    /// Checks that voice can start with this model, and loads the sherpa-onnx DLLs if they are
    /// not loaded yet. The error tells the user what to do, for example when the voice language
    /// is not English or the DLLs are missing.
    pub fn check_ready(&self, language: &str) -> Result<(), String> {
        if !understands_language(language) {
            return Err(format!(
                "The Nemotron voice model understands English only, but the voice language is `{}`. Pick a Whisper model in Settings -> Audio & Whisper.",
                language.trim()
            ));
        }
        runtime().map(|_| ())
    }

    /// Frees the model when it was not used for `idle_unload_after`. It does not wait while a
    /// turn is being transcribed.
    pub fn unload_if_idle(&self) {
        if let Ok(mut guard) = self.loaded.try_lock()
            && guard
                .as_ref()
                .is_some_and(|loaded| loaded.last_used.elapsed() >= self.idle_unload_after)
        {
            tracing::info!("unloaded idle Nemotron model from RAM");
            *guard = None;
        }
    }

    /// Frees the model memory and the audio of open turns. The next turn loads the model again.
    pub fn unload(&self) {
        if let Ok(mut guard) = self.loaded.lock()
            && guard.take().is_some()
        {
            tracing::info!("unloaded Nemotron model from RAM");
        }
    }

    /// Returns the text of a turn so far (`Caption`) or of the complete turn (`Final`).
    pub fn transcribe(&self, samples_16khz: &[f32], part: TurnPart) -> Result<String, String> {
        if samples_16khz.is_empty() {
            return Ok(String::new());
        }
        if !self.is_installed() {
            return Err(format!(
                "Offline voice model `{MODEL_FOLDER}` is not downloaded yet ({})",
                self.dir.display()
            ));
        }

        let mut guard = self
            .loaded
            .lock()
            .map_err(|_| "nemotron recognizer lock poisoned".to_string())?;
        if guard.is_none() {
            let threads = std::thread::available_parallelism()
                .map(|n| thread_count(n.get()))
                .unwrap_or(2);
            let files = [ENCODER, DECODER, JOINER, TOKENS].map(|name| self.dir.join(name));
            let recognizer = Recognizer::new_transducer(
                runtime()?,
                [&files[0], &files[1], &files[2], &files[3]],
                threads,
            )?;
            *guard = Some(LoadedNemotron {
                open_turns: OpenTurns::default(),
                recognizer,
                last_used: Instant::now(),
            });
        }
        let loaded = guard
            .as_mut()
            .ok_or_else(|| "nemotron recognizer missing".to_string())?;

        let (stream, fed) = match loaded.open_turns.take(samples_16khz) {
            Some(turn) => (turn.stream, turn.fed.len()),
            None => (loaded.recognizer.create_stream()?, 0),
        };
        stream.accept(&samples_16khz[fed..]);
        if part == TurnPart::Final {
            stream.accept(&TAIL_PADDING);
            stream.finish();
        }
        loaded.recognizer.decode_ready(&stream);
        let text = clean_text(&loaded.recognizer.text(&stream));
        loaded.last_used = Instant::now();
        if part == TurnPart::Caption {
            loaded.open_turns.put(OpenTurn {
                fed: samples_16khz.to_vec(),
                stream,
            });
        }
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(fed: &[f32], id: u32) -> OpenTurn<u32> {
        OpenTurn {
            fed: fed.to_vec(),
            stream: id,
        }
    }

    #[test]
    fn model_files_add_up_to_the_listed_size() {
        let total = total_bytes(&MODEL_FILES);
        assert_eq!(total, 661_919_416);
        assert_eq!(total.div_ceil(1_000_000), u64::from(MODEL_APPROX_MB));
        assert!(MODEL_BASE_URL.starts_with("https://huggingface.co/"));
        assert!(!MODEL_BASE_URL.ends_with('/'));
    }

    #[test]
    fn overall_bytes_counts_finished_files_before_the_current_one() {
        let files = [
            ModelFile {
                name: "a",
                bytes: 10,
            },
            ModelFile {
                name: "b",
                bytes: 20,
            },
            ModelFile {
                name: "c",
                bytes: 30,
            },
        ];
        assert_eq!(overall_bytes(&files, 0, 4), 4);
        assert_eq!(overall_bytes(&files, 1, 0), 10);
        assert_eq!(overall_bytes(&files, 2, 30), 60);
        assert_eq!(overall_bytes(&files, 9, 0), 60);
    }

    #[test]
    fn files_complete_needs_every_file_with_its_exact_size() {
        let dir = std::env::temp_dir().join(format!("opencluely-nemotron-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let files = [
            ModelFile {
                name: "one.bin",
                bytes: 3,
            },
            ModelFile {
                name: "two.txt",
                bytes: 2,
            },
        ];
        assert!(!files_complete(&dir, &files));
        fs::write(dir.join("one.bin"), b"abc").unwrap();
        assert!(!files_complete(&dir, &files));
        fs::write(dir.join("two.txt"), b"abc").unwrap();
        assert!(
            !files_complete(&dir, &files),
            "a file with the wrong size is not complete"
        );
        fs::write(dir.join("two.txt"), b"ab").unwrap();
        assert!(files_complete(&dir, &files));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn notice_has_the_nvidia_attribution_and_the_license_link() {
        let dir =
            std::env::temp_dir().join(format!("opencluely-nemotron-notice-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        write_notice(&dir).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("Notice.txt")).unwrap(),
            "Licensed by NVIDIA Corporation under the NVIDIA Open Model License\n\
             https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/\n"
        );
        // A second download writes the same file again.
        write_notice(&dir).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join(NOTICE_FILE)).unwrap(),
            NOTICE_TEXT
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn thread_count_uses_half_the_processors_from_1_to_4() {
        assert_eq!(thread_count(1), 1);
        assert_eq!(thread_count(2), 1);
        assert_eq!(thread_count(4), 2);
        assert_eq!(thread_count(8), 4);
        assert_eq!(thread_count(16), 4);
    }

    #[test]
    fn clean_text_joins_words_with_single_spaces() {
        assert_eq!(
            clean_text("  Ask not  what\tyour country "),
            "Ask not what your country"
        );
        assert_eq!(clean_text("   "), "");
    }

    #[test]
    fn only_english_and_auto_detect_are_understood() {
        for language in ["en", " English ", "auto", "", "klingon"] {
            assert!(understands_language(language), "{language:?}");
        }
        for language in ["it", "hindi", "de"] {
            assert!(!understands_language(language), "{language:?}");
        }
    }

    #[test]
    fn check_ready_refuses_another_language_before_it_loads_the_dlls() {
        let engine = NemotronEngine::new(&std::env::temp_dir());
        let err = engine.check_ready(" it ").unwrap_err();
        assert!(err.contains("English only"), "{err}");
        assert!(err.contains("`it`"), "{err}");
    }

    #[test]
    fn unload_is_safe_and_does_not_wait_for_a_running_turn() {
        let engine = NemotronEngine::new(&std::env::temp_dir());
        engine.unload_if_idle();
        engine.unload();

        // A turn that is being transcribed holds the lock: unload_if_idle must not wait.
        let guard = engine.loaded.lock().unwrap();
        engine.unload_if_idle();
        drop(guard);
    }

    #[test]
    fn open_turn_continues_only_when_its_audio_starts_the_new_samples() {
        let mut turns = OpenTurns::default();
        turns.put(open(&[0.1, 0.2], 1));
        assert!(turns.take(&[0.1, 0.3, 0.4]).is_none(), "different audio");
        assert!(turns.take(&[0.1]).is_none(), "shorter than the fed audio");
        let turn = turns.take(&[0.1, 0.2, 0.5]).expect("same start");
        assert_eq!(turn.stream, 1);
        assert_eq!(turn.fed.len(), 2);
        assert!(turns.turns.is_empty(), "a taken turn leaves the list");
    }

    #[test]
    fn open_turn_with_no_audio_never_matches() {
        let mut turns = OpenTurns::default();
        turns.put(open(&[], 1));
        assert!(turns.take(&[0.1]).is_none());
    }

    #[test]
    fn open_turns_keep_one_turn_per_channel_and_drop_the_least_recently_used() {
        let mut turns = OpenTurns::default();
        turns.put(open(&[0.1], 1));
        turns.put(open(&[0.2], 2));
        // Channel 1 gets a new caption, so channel 2 is now the least recently used.
        let one = turns.take(&[0.1, 0.11]).unwrap();
        turns.put(open(&[0.1, 0.11], one.stream));
        turns.put(open(&[0.3], 3));
        assert!(turns.take(&[0.2, 0.21]).is_none(), "turn 2 was dropped");
        assert_eq!(turns.take(&[0.1, 0.11, 0.12]).unwrap().stream, 1);
        assert_eq!(turns.take(&[0.3, 0.31]).unwrap().stream, 3);
    }

    /// Reads the PCM data of a 16-bit mono WAV file.
    fn read_wav_16bit(path: &Path) -> Vec<f32> {
        let bytes = fs::read(path).expect("read the WAV file");
        let mut pos = 12;
        while pos + 8 <= bytes.len() {
            let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
            if &bytes[pos..pos + 4] == b"data" {
                let (pairs, _) = bytes[pos + 8..pos + 8 + size].as_chunks::<2>();
                return pairs
                    .iter()
                    .map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0)
                    .collect();
            }
            pos += 8 + size + (size & 1);
        }
        panic!("no data chunk in {}", path.display());
    }

    /// Runs the real model. `NEMOTRON_MODEL_DIR` names a folder with the four model files and
    /// `test_wavs/0.wav` from the sherpa-onnx release. The sherpa-onnx and onnxruntime DLLs come
    /// from `npm run fetch:sherpa-onnx` (see `sherpa_runtime::runtime_dir`).
    #[test]
    #[ignore = "needs the 662 MB model and the sherpa-onnx DLLs"]
    fn real_model_gives_the_same_text_with_or_without_captions() {
        let dir =
            PathBuf::from(std::env::var_os("NEMOTRON_MODEL_DIR").expect("set NEMOTRON_MODEL_DIR"));
        let samples = read_wav_16bit(&dir.join("test_wavs").join("0.wav"));
        let engine = NemotronEngine {
            dir,
            loaded: Mutex::new(None),
            idle_unload_after: Duration::ZERO,
        };
        assert!(engine.is_installed());

        let whole = engine.transcribe(&samples, TurnPart::Final).unwrap();
        let mut end = 14_400;
        let mut captions = Vec::new();
        while end < samples.len() {
            captions.push(
                engine
                    .transcribe(&samples[..end], TurnPart::Caption)
                    .unwrap(),
            );
            end += 14_400;
        }
        let streamed = engine.transcribe(&samples, TurnPart::Final).unwrap();

        assert_eq!(streamed, whole);
        assert_eq!(
            whole.to_lowercase().replace(',', ""),
            "after early nightfall the yellow lamps would light up here and there the squalid quarter of the brothels"
        );
        assert!(
            captions.last().is_some_and(|c| !c.is_empty()),
            "captions: {captions:?}"
        );
        let guard = engine.loaded.lock().unwrap();
        assert!(
            guard.as_ref().unwrap().open_turns.turns.is_empty(),
            "the final closes the turn"
        );
        engine.unload_if_idle();
        assert!(guard.is_some(), "a model in use is not freed");
        drop(guard);
        engine.unload_if_idle();
        assert!(
            engine.loaded.lock().unwrap().is_none(),
            "an idle model is freed"
        );

        // The runtime came from the folder of `runtime_dir`, and the older onnxruntime.dll of
        // Windows did not load.
        #[cfg(windows)]
        {
            use crate::stt::sherpa_runtime::{loaded_module_path, runtime_dir};
            let dir = runtime_dir().unwrap();
            let ort = loaded_module_path(Path::new("onnxruntime.dll")).expect("loaded");
            assert_eq!(ort, dir.join("onnxruntime.dll"));
            let sherpa = loaded_module_path(Path::new("sherpa-onnx-c-api.dll")).expect("loaded");
            assert_eq!(sherpa, dir.join("sherpa-onnx-c-api.dll"));
            let windows_dir = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
            let system_ort = windows_dir.join("System32").join("onnxruntime.dll");
            assert!(
                loaded_module_path(&system_ort).is_none(),
                "{} loaded",
                system_ort.display()
            );
        }
    }
}
