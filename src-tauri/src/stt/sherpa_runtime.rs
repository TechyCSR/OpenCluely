//! The sherpa-onnx C API, loaded at run time.
//!
//! The exe does not import `sherpa-onnx-c-api.dll` or `onnxruntime.dll`, so OpenCluely starts
//! without them; only a sherpa-onnx speech model needs them. The first use loads both by full
//! path from the folder that `runtime_dir` gives. `onnxruntime.dll` comes first, so that
//! `sherpa-onnx-c-api.dll` binds to this copy and never to an older one of Windows (System32 can
//! have one). The libraries stay loaded until the app exits.
//!
//! The C types in [`ffi`] are those of sherpa-onnx v2.0.4. Another version can have other struct
//! layouts, so the loader accepts only a DLL that reports this version.

use serde::Deserialize;
use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const ONNXRUNTIME_DLL: &str = "onnxruntime.dll";
pub const SHERPA_DLL: &str = "sherpa-onnx-c-api.dll";
/// The sherpa-onnx version of the declarations in [`ffi`].
pub const SHERPA_VERSION: &str = "2.0.4";
/// Error when the runtime files are not in the exe folder.
pub const RUNTIME_MISSING: &str = "sherpa-onnx runtime files are missing. Reinstall OpenCluely.";

const SAMPLE_RATE: i32 = 16_000;
/// Largest piece of audio for one call (1 minute), so the sample count always fits in an i32.
const MAX_SAMPLES_PER_CALL: usize = 16_000 * 60;

/// The part of the sherpa-onnx C API that streaming recognition uses, declared as in `c-api.h`
/// of sherpa-onnx v2.0.4:
/// <https://github.com/k2-fsa/sherpa-onnx/blob/v2.0.4/sherpa-onnx/c-api/c-api.h>
///
/// sherpa-onnx (copyright 2023 Xiaomi Corporation) is licensed under the Apache License 2.0.
///
/// Each struct is `SherpaOnnx<name>` in the header, with the same fields in the same order:
/// `const char *` is `*const c_char`, `int32_t` is `i32` and `float` is `f32`. Each function
/// type has the name of its C function. The tests in `layout_tests` check the struct layouts.
pub mod ffi {
    use std::ffi::c_char;

    #[repr(C)]
    pub struct OnlineTransducerModelConfig {
        pub encoder: *const c_char,
        pub decoder: *const c_char,
        pub joiner: *const c_char,
    }

    #[repr(C)]
    pub struct OnlineParaformerModelConfig {
        pub encoder: *const c_char,
        pub decoder: *const c_char,
    }

    #[repr(C)]
    pub struct OnlineZipformer2CtcModelConfig {
        pub model: *const c_char,
    }

    #[repr(C)]
    pub struct OnlineNemoCtcModelConfig {
        pub model: *const c_char,
    }

    #[repr(C)]
    pub struct OnlineToneCtcModelConfig {
        pub model: *const c_char,
    }

    #[repr(C)]
    pub struct KaldiModelConfig {
        pub model_dir: *const c_char,
    }

    #[repr(C)]
    pub struct OnlineModelConfig {
        pub transducer: OnlineTransducerModelConfig,
        pub paraformer: OnlineParaformerModelConfig,
        pub zipformer2_ctc: OnlineZipformer2CtcModelConfig,
        pub tokens: *const c_char,
        pub num_threads: i32,
        pub provider: *const c_char,
        pub debug: i32,
        pub model_type: *const c_char,
        pub modeling_unit: *const c_char,
        pub bpe_vocab: *const c_char,
        pub tokens_buf: *const c_char,
        pub tokens_buf_size: i32,
        pub nemo_ctc: OnlineNemoCtcModelConfig,
        pub t_one_ctc: OnlineToneCtcModelConfig,
        pub kaldi: KaldiModelConfig,
    }

    #[repr(C)]
    pub struct FeatureConfig {
        pub sample_rate: i32,
        pub feature_dim: i32,
    }

    #[repr(C)]
    pub struct OnlineCtcFstDecoderConfig {
        pub graph: *const c_char,
        pub max_active: i32,
    }

    #[repr(C)]
    pub struct HomophoneReplacerConfig {
        pub dict_dir: *const c_char,
        pub lexicon: *const c_char,
        pub rule_fsts: *const c_char,
    }

    #[repr(C)]
    pub struct OnlineRecognizerConfig {
        pub feat_config: FeatureConfig,
        pub model_config: OnlineModelConfig,
        pub decoding_method: *const c_char,
        pub max_active_paths: i32,
        pub enable_endpoint: i32,
        pub rule1_min_trailing_silence: f32,
        pub rule2_min_trailing_silence: f32,
        pub rule3_min_utterance_length: f32,
        pub hotwords_file: *const c_char,
        pub hotwords_score: f32,
        pub ctc_fst_decoder_config: OnlineCtcFstDecoderConfig,
        pub rule_fsts: *const c_char,
        pub rule_fars: *const c_char,
        pub blank_penalty: f32,
        pub hotwords_buf: *const c_char,
        pub hotwords_buf_size: i32,
        pub hr: HomophoneReplacerConfig,
    }

    /// Opaque; only pointers to it are used.
    #[repr(C)]
    pub struct OnlineRecognizer {
        _private: [u8; 0],
    }

    /// Opaque; only pointers to it are used.
    #[repr(C)]
    pub struct OnlineStream {
        _private: [u8; 0],
    }

    pub type SherpaOnnxGetVersionStr = unsafe extern "C" fn() -> *const c_char;
    pub type SherpaOnnxCreateOnlineRecognizer =
        unsafe extern "C" fn(config: *const OnlineRecognizerConfig) -> *const OnlineRecognizer;
    pub type SherpaOnnxDestroyOnlineRecognizer =
        unsafe extern "C" fn(recognizer: *const OnlineRecognizer);
    pub type SherpaOnnxCreateOnlineStream =
        unsafe extern "C" fn(recognizer: *const OnlineRecognizer) -> *const OnlineStream;
    pub type SherpaOnnxDestroyOnlineStream = unsafe extern "C" fn(stream: *const OnlineStream);
    pub type SherpaOnnxOnlineStreamAcceptWaveform = unsafe extern "C" fn(
        stream: *const OnlineStream,
        sample_rate: i32,
        samples: *const f32,
        n: i32,
    );
    pub type SherpaOnnxIsOnlineStreamReady = unsafe extern "C" fn(
        recognizer: *const OnlineRecognizer,
        stream: *const OnlineStream,
    ) -> i32;
    pub type SherpaOnnxDecodeOnlineStream =
        unsafe extern "C" fn(recognizer: *const OnlineRecognizer, stream: *const OnlineStream);
    pub type SherpaOnnxGetOnlineStreamResultAsJson = unsafe extern "C" fn(
        recognizer: *const OnlineRecognizer,
        stream: *const OnlineStream,
    ) -> *const c_char;
    pub type SherpaOnnxDestroyOnlineStreamResultJson = unsafe extern "C" fn(s: *const c_char);
    pub type SherpaOnnxOnlineStreamInputFinished =
        unsafe extern "C" fn(stream: *const OnlineStream);
}

/// The functions of `sherpa-onnx-c-api.dll` for streaming recognition.
pub struct SherpaApi {
    create_recognizer: ffi::SherpaOnnxCreateOnlineRecognizer,
    destroy_recognizer: ffi::SherpaOnnxDestroyOnlineRecognizer,
    create_stream: ffi::SherpaOnnxCreateOnlineStream,
    destroy_stream: ffi::SherpaOnnxDestroyOnlineStream,
    accept_waveform: ffi::SherpaOnnxOnlineStreamAcceptWaveform,
    input_finished: ffi::SherpaOnnxOnlineStreamInputFinished,
    is_ready: ffi::SherpaOnnxIsOnlineStreamReady,
    decode: ffi::SherpaOnnxDecodeOnlineStream,
    result_json: ffi::SherpaOnnxGetOnlineStreamResultAsJson,
    free_json: ffi::SherpaOnnxDestroyOnlineStreamResultJson,
}

static RUNTIME: OnceLock<SherpaApi> = OnceLock::new();
static LOADING: Mutex<()> = Mutex::new(());

/// Loads the runtime on the first call; later calls get the same API.
pub fn runtime() -> Result<&'static SherpaApi, String> {
    if let Some(api) = RUNTIME.get() {
        return Ok(api);
    }
    let _loading = LOADING
        .lock()
        .map_err(|_| "sherpa-onnx runtime lock poisoned".to_string())?;
    if let Some(api) = RUNTIME.get() {
        return Ok(api);
    }
    let api = SherpaApi::load(&runtime_dir()?)?;
    Ok(RUNTIME.get_or_init(|| api))
}

/// The folder with the runtime files: the exe folder, where the installer puts them. When that
/// folder has none, a debug build uses `src-tauri/sherpa-onnx`, which
/// `npm run fetch:sherpa-onnx` fills, so `tauri dev` and `cargo test` need no copy next to the
/// exe. A release build never looks there.
pub(crate) fn runtime_dir() -> Result<PathBuf, String> {
    let dir = exe_dir()?;
    #[cfg(debug_assertions)]
    {
        let has_runtime =
            |dir: &Path| dir.join(ONNXRUNTIME_DLL).is_file() && dir.join(SHERPA_DLL).is_file();
        let fetched = Path::new(env!("CARGO_MANIFEST_DIR")).join("sherpa-onnx");
        if !has_runtime(&dir) && has_runtime(&fetched) {
            return Ok(fetched);
        }
    }
    Ok(dir)
}

fn exe_dir() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find the app folder: {e}"))?;
    exe.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "cannot find the app folder".to_string())
}

#[cfg(windows)]
fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// Full path of a loaded module, found by its file name or full path, or `None` when no such
/// module is loaded in this process.
#[cfg(windows)]
pub(crate) fn loaded_module_path(name: &Path) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
    let name = wide(name);
    let module = unsafe { GetModuleHandleW(windows::core::PCWSTR(name.as_ptr())) }.ok()?;
    let mut buf = vec![0u16; 32_768];
    let len = unsafe { GetModuleFileNameW(Some(module), &mut buf) } as usize;
    (len > 0).then(|| PathBuf::from(std::ffi::OsString::from_wide(&buf[..len])))
}

/// Finds the C function `$name` in the sherpa-onnx DLL, with its type `ffi::$name`.
#[cfg(windows)]
macro_rules! sherpa_function {
    ($module:expr, $name:ident) => {
        match unsafe {
            windows::Win32::System::LibraryLoader::GetProcAddress(
                $module,
                windows::core::PCSTR(concat!(stringify!($name), "\0").as_ptr()),
            )
        } {
            // SAFETY: `ffi::$name` is the C declaration of this function in sherpa-onnx v2.0.4.
            // Before the version check, `load` calls only `SherpaOnnxGetVersionStr`, which
            // takes no argument.
            Some(f) => Ok(unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, ffi::$name>(f)
            }),
            None => Err(format!(
                "sherpa-onnx runtime file `{SHERPA_DLL}` has no function `{}`. Reinstall OpenCluely.",
                stringify!($name)
            )),
        }
    };
}

/// Accepts only the version that the declarations in [`ffi`] are for. `found` is `None` when
/// the DLL gives no version.
#[cfg(windows)]
fn check_version(found: Option<&str>) -> Result<(), String> {
    match found {
        Some(SHERPA_VERSION) => Ok(()),
        found => Err(format!(
            "sherpa-onnx runtime file `{SHERPA_DLL}` has version {}, but OpenCluely needs \
             {SHERPA_VERSION}. Reinstall OpenCluely.",
            found.filter(|v| !v.is_empty()).unwrap_or("unknown")
        )),
    }
}

impl SherpaApi {
    /// Loads `onnxruntime.dll` and then `sherpa-onnx-c-api.dll` by full path from `dir`, and
    /// checks the sherpa-onnx version. On an error both libraries are freed again.
    #[cfg(windows)]
    pub fn load(dir: &Path) -> Result<Self, String> {
        use windows::Win32::Foundation::{FreeLibrary, HMODULE};
        use windows::Win32::System::LibraryLoader::{
            LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
        };
        use windows::core::PCWSTR;

        let ort_path = dir.join(ONNXRUNTIME_DLL);
        let sherpa_path = dir.join(SHERPA_DLL);
        if !ort_path.is_file() || !sherpa_path.is_file() {
            return Err(RUNTIME_MISSING.to_string());
        }
        // Windows binds an import to a loaded module of the same name, from any folder. A
        // foreign onnxruntime.dll that is loaded already (for example the older one in
        // System32) would thus take the place of ours.
        if let Some(loaded) = loaded_module_path(Path::new(ONNXRUNTIME_DLL))
            && !loaded
                .as_os_str()
                .eq_ignore_ascii_case(ort_path.as_os_str())
        {
            return Err(format!(
                "Another onnxruntime.dll ({}) is already loaded, so sherpa-onnx cannot start. \
                 Restart OpenCluely.",
                loaded.display()
            ));
        }

        let load = |path: &Path| {
            let name = wide(path);
            unsafe { LoadLibraryExW(PCWSTR(name.as_ptr()), None, LOAD_WITH_ALTERED_SEARCH_PATH) }
                .map_err(|e| {
                    format!(
                        "sherpa-onnx runtime file `{}` could not be loaded ({e}). Reinstall OpenCluely.",
                        path.display()
                    )
                })
        };
        let free = |module: HMODULE| {
            let _ = unsafe { FreeLibrary(module) };
        };

        let ort = load(&ort_path)?;
        let sherpa = load(&sherpa_path).inspect_err(|_| free(ort))?;
        let checked_api = || -> Result<Self, String> {
            let version = sherpa_function!(sherpa, SherpaOnnxGetVersionStr)?;
            // SAFETY: the function takes no argument and returns a static string or null.
            let found = unsafe { version() };
            let found = (!found.is_null()).then(|| {
                unsafe { CStr::from_ptr(found) }
                    .to_string_lossy()
                    .into_owned()
            });
            check_version(found.as_deref())?;
            Ok(Self {
                create_recognizer: sherpa_function!(sherpa, SherpaOnnxCreateOnlineRecognizer)?,
                destroy_recognizer: sherpa_function!(sherpa, SherpaOnnxDestroyOnlineRecognizer)?,
                create_stream: sherpa_function!(sherpa, SherpaOnnxCreateOnlineStream)?,
                destroy_stream: sherpa_function!(sherpa, SherpaOnnxDestroyOnlineStream)?,
                accept_waveform: sherpa_function!(sherpa, SherpaOnnxOnlineStreamAcceptWaveform)?,
                input_finished: sherpa_function!(sherpa, SherpaOnnxOnlineStreamInputFinished)?,
                is_ready: sherpa_function!(sherpa, SherpaOnnxIsOnlineStreamReady)?,
                decode: sherpa_function!(sherpa, SherpaOnnxDecodeOnlineStream)?,
                result_json: sherpa_function!(sherpa, SherpaOnnxGetOnlineStreamResultAsJson)?,
                free_json: sherpa_function!(sherpa, SherpaOnnxDestroyOnlineStreamResultJson)?,
            })
        };
        checked_api().inspect_err(|_| {
            free(sherpa);
            free(ort);
        })
    }

    #[cfg(not(windows))]
    pub fn load(_dir: &Path) -> Result<Self, String> {
        Err("The sherpa-onnx runtime is available on Windows only.".to_string())
    }
}

#[derive(Deserialize)]
struct ResultJson {
    text: String,
}

/// A streaming transducer recognizer of sherpa-onnx.
pub struct Recognizer {
    api: &'static SherpaApi,
    ptr: *const ffi::OnlineRecognizer,
}

// SAFETY: sherpa-onnx lets a recognizer move between threads. The type is not `Sync`, so one
// thread at a time uses it.
unsafe impl Send for Recognizer {}

impl Recognizer {
    /// Loads a transducer model (encoder, decoder, joiner and tokens) for 16 kHz audio with
    /// greedy search on the CPU.
    pub fn new_transducer(
        api: &'static SherpaApi,
        files: [&Path; 4],
        threads: i32,
    ) -> Result<Self, String> {
        let [encoder, decoder, joiner, tokens] = files.map(|path| {
            CString::new(path.to_string_lossy().into_owned())
                .map_err(|_| format!("bad model path {}", path.display()))
        });
        let (encoder, decoder, joiner, tokens) = (encoder?, decoder?, joiner?, tokens?);

        // SAFETY: each field is a pointer, an i32 or an f32, and zero is valid for all of them;
        // sherpa-onnx uses its default value for each field that is zero.
        let mut config: ffi::OnlineRecognizerConfig = unsafe { std::mem::zeroed() };
        config.feat_config.sample_rate = SAMPLE_RATE;
        config.feat_config.feature_dim = 80;
        config.model_config.transducer.encoder = encoder.as_ptr();
        config.model_config.transducer.decoder = decoder.as_ptr();
        config.model_config.transducer.joiner = joiner.as_ptr();
        config.model_config.tokens = tokens.as_ptr();
        config.model_config.num_threads = threads;
        config.model_config.provider = c"cpu".as_ptr();
        config.decoding_method = c"greedy_search".as_ptr();

        // SAFETY: `config` and the strings it points to live until the call returns.
        let ptr = unsafe { (api.create_recognizer)(&config) };
        if ptr.is_null() {
            return Err("failed loading the speech model".to_string());
        }
        Ok(Self { api, ptr })
    }

    pub fn create_stream(&self) -> Result<Stream, String> {
        // SAFETY: `self.ptr` is a live recognizer.
        let ptr = unsafe { (self.api.create_stream)(self.ptr) };
        if ptr.is_null() {
            return Err("failed creating a speech stream".to_string());
        }
        Ok(Stream { api: self.api, ptr })
    }

    /// Decodes all the audio of `stream` that is ready.
    pub fn decode_ready(&self, stream: &Stream) {
        // SAFETY: both pointers are live.
        while unsafe { (self.api.is_ready)(self.ptr, stream.ptr) } != 0 {
            unsafe { (self.api.decode)(self.ptr, stream.ptr) };
        }
    }

    /// The text of `stream` so far.
    pub fn text(&self, stream: &Stream) -> String {
        // SAFETY: both pointers are live; the JSON string is freed once, after the copy.
        let json = unsafe { (self.api.result_json)(self.ptr, stream.ptr) };
        if json.is_null() {
            return String::new();
        }
        let copy = unsafe { CStr::from_ptr(json) }
            .to_string_lossy()
            .into_owned();
        unsafe { (self.api.free_json)(json) };
        serde_json::from_str::<ResultJson>(&copy)
            .map(|r| r.text)
            .unwrap_or_default()
    }
}

impl Drop for Recognizer {
    fn drop(&mut self) {
        // SAFETY: the recognizer is live, and its owner drops every stream of it first.
        unsafe { (self.api.destroy_recognizer)(self.ptr) };
    }
}

/// The audio input of one turn.
pub struct Stream {
    api: &'static SherpaApi,
    ptr: *const ffi::OnlineStream,
}

// SAFETY: as for `Recognizer`.
unsafe impl Send for Stream {}

impl Stream {
    /// Adds 16 kHz mono samples.
    pub fn accept(&self, samples: &[f32]) {
        for piece in samples.chunks(MAX_SAMPLES_PER_CALL) {
            // SAFETY: the stream is live and `piece` stays valid during the call.
            unsafe {
                (self.api.accept_waveform)(
                    self.ptr,
                    SAMPLE_RATE,
                    piece.as_ptr(),
                    piece.len() as i32,
                )
            };
        }
    }

    /// Tells the recognizer that no more audio comes, so it decodes the last chunks.
    pub fn finish(&self) {
        // SAFETY: the stream is live.
        unsafe { (self.api.input_finished)(self.ptr) };
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: the stream is live.
        unsafe { (self.api.destroy_stream)(self.ptr) };
    }
}

/// The expected values were measured with `size_of`, `align_of` and `offset_of!` on the
/// types of the same names in the `sherpa-onnx-sys` 2.0.4 crate, on x86_64 Windows. They are
/// the same on every 64-bit target.
#[cfg(all(test, target_pointer_width = "64"))]
mod layout_tests {
    use super::ffi::*;
    use std::mem::{align_of, offset_of, size_of};

    macro_rules! assert_layout {
        (
            $t:ident: size $size:literal, align $align:literal
            $(, $field:ident @ $offset:literal)* $(,)?
        ) => {
            assert_eq!(size_of::<$t>(), $size, "size of {}", stringify!($t));
            assert_eq!(align_of::<$t>(), $align, "align of {}", stringify!($t));
            $(assert_eq!(
                offset_of!($t, $field),
                $offset,
                "offset of {}.{}",
                stringify!($t),
                stringify!($field)
            );)*
        };
    }

    #[test]
    fn model_config_structs_have_the_layout_of_sherpa_onnx_2_0_4() {
        assert_layout!(OnlineTransducerModelConfig: size 24, align 8,
            encoder @ 0, decoder @ 8, joiner @ 16);
        assert_layout!(OnlineParaformerModelConfig: size 16, align 8, encoder @ 0, decoder @ 8);
        assert_layout!(OnlineZipformer2CtcModelConfig: size 8, align 8, model @ 0);
        assert_layout!(OnlineNemoCtcModelConfig: size 8, align 8, model @ 0);
        assert_layout!(OnlineToneCtcModelConfig: size 8, align 8, model @ 0);
        assert_layout!(KaldiModelConfig: size 8, align 8, model_dir @ 0);
        assert_layout!(OnlineModelConfig: size 144, align 8,
            transducer @ 0, paraformer @ 24, zipformer2_ctc @ 40, tokens @ 48,
            num_threads @ 56, provider @ 64, debug @ 72, model_type @ 80, modeling_unit @ 88,
            bpe_vocab @ 96, tokens_buf @ 104, tokens_buf_size @ 112, nemo_ctc @ 120,
            t_one_ctc @ 128, kaldi @ 136);
    }

    #[test]
    fn recognizer_config_structs_have_the_layout_of_sherpa_onnx_2_0_4() {
        assert_layout!(FeatureConfig: size 8, align 4, sample_rate @ 0, feature_dim @ 4);
        assert_layout!(OnlineCtcFstDecoderConfig: size 16, align 8, graph @ 0, max_active @ 8);
        assert_layout!(HomophoneReplacerConfig: size 24, align 8,
            dict_dir @ 0, lexicon @ 8, rule_fsts @ 16);
        assert_layout!(OnlineRecognizerConfig: size 280, align 8,
            feat_config @ 0, model_config @ 8, decoding_method @ 152, max_active_paths @ 160,
            enable_endpoint @ 164, rule1_min_trailing_silence @ 168,
            rule2_min_trailing_silence @ 172, rule3_min_utterance_length @ 176,
            hotwords_file @ 184, hotwords_score @ 192, ctc_fst_decoder_config @ 200,
            rule_fsts @ 216, rule_fars @ 224, blank_penalty @ 232, hotwords_buf @ 240,
            hotwords_buf_size @ 248, hr @ 256);
        assert_layout!(OnlineRecognizer: size 0, align 1);
        assert_layout!(OnlineStream: size 0, align 1);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("opencluely-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn load_from_a_folder_without_the_dlls_gives_the_clear_error() {
        let dir = temp_dir("no-runtime");
        let err = SherpaApi::load(&dir)
            .err()
            .expect("an empty folder must not load");
        assert_eq!(err, RUNTIME_MISSING);
        fs::write(dir.join(SHERPA_DLL), b"").unwrap();
        let err = SherpaApi::load(&dir).err().expect("one DLL is not enough");
        assert_eq!(err, RUNTIME_MISSING);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_of_broken_dlls_gives_an_error_and_no_panic() {
        let dir = temp_dir("broken-runtime");
        fs::write(dir.join(ONNXRUNTIME_DLL), b"").unwrap();
        fs::write(dir.join(SHERPA_DLL), b"").unwrap();
        let err = SherpaApi::load(&dir)
            .err()
            .expect("empty files must not load");
        // "already loaded" only when another test of this process loaded the real runtime.
        assert!(
            err.contains("could not be loaded") || err.contains("already loaded"),
            "{err}"
        );
        assert!(err.ends_with("OpenCluely."), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn version_check_accepts_only_the_declared_version() {
        assert_eq!(check_version(Some("2.0.4")), Ok(()));
        for (found, shown) in [
            (Some("2.0.5"), "2.0.5"),
            (Some(""), "unknown"),
            (None, "unknown"),
        ] {
            let err = check_version(found).unwrap_err();
            assert!(
                err.contains(&format!("has version {shown}, but OpenCluely needs 2.0.4")),
                "{err}"
            );
            assert!(err.ends_with("Reinstall OpenCluely."), "{err}");
        }
    }
}
