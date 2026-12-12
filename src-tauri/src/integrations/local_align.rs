//! On-device word-level lyric timing.
//!
//! Every tier aligns the known lyric with a Spanish wav2vec2 CTC model (int8
//! ONNX through ONNX Runtime): the text is force-aligned, so word boundaries do
//! not depend on what a recognizer happened to hear. Turbo/Studio additionally
//! write the lyric with Whisper large-v3-turbo/large-v3 (multilingual, so
//! English words inside Spanish survive); Whisper token timestamps fill words
//! the Spanish model cannot represent.
//!
//! Turbo/Studio also isolate the vocals first: Whisper and the CTC model hear
//! quiet line openings in a stem that they miss in the full mix.
//!
//! Everything is downloaded once into app data by the app itself (~378 MB for
//! Lite, ~1.1 GB for Turbo): no Python, ffmpeg or user setup.

use std::io::Cursor;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::audio::decoder::SymphoniaDecoder;
use crate::audio::resampler::Resampler;
use crate::integrations::lyrics::fold_ascii;
use crate::models::{LocalAlignStatus, LocalSyncPlan, LyricsLine, Track, WhisperModelOption};

mod separator;
mod wav2vec2;

const WAV2VEC2_MODEL_URL: &str = "https://huggingface.co/XDcobra/wav2vec2-large-xlsr-53-spanish-ONNX/resolve/main/onnx/model_int8.onnx";
const WAV2VEC2_MODEL_SHA256: &str =
    "1eb8a34dd7373b48b57c924db5c5a54c3bbf58f5cc8e9cf2631820e01e393244";
const WAV2VEC2_MODEL_FILE: &str = "model_int8.onnx";
const WAV2VEC2_MODEL_BYTES: u64 = 355_016_210;
const WAV2VEC2_VOCAB_URL: &str =
    "https://huggingface.co/XDcobra/wav2vec2-large-xlsr-53-spanish-ONNX/resolve/main/vocab.json";
const WAV2VEC2_VOCAB_SHA256: &str =
    "f73651195659898d08dbeda085d13b249701b83a6731a96213597457cf6cf53f";
const WAV2VEC2_VOCAB_FILE: &str = "vocab.json";
/// Official Microsoft DirectML wheel; only its ONNX Runtime DLLs are extracted.
/// The DirectML provider keeps the separator and wav2vec2 on the GPU and falls
/// back to CPU on its own when no DX12 GPU is available.
const ORT_WHEEL_URL: &str = "https://files.pythonhosted.org/packages/88/ea/33814eb0ec96775eda4c1d30b0d86e91d7d2cd0d84c66d3915aef0e06fa3/onnxruntime_directml-1.24.4-cp312-cp312-win_amd64.whl";
const ORT_WHEEL_SHA256: &str = "f2ecb68b7b7b259d2ef3112ae760149f9b5a1e7c0fbb73d539da6250a648a614";
const ORT_DLLS: [&str; 3] = [
    "onnxruntime.dll",
    "onnxruntime_providers_shared.dll",
    "DirectML.dll",
];
/// Pinned whisper.cpp build (b5907), Whisper large-v3-turbo q8_0 (Turbo) and
/// large-v3 f16 (Studio). q8/f16 keep the transcript free of quantization
/// artifacts; Studio needs the full-precision model. The official zip is used
/// instead of linking whisper-rs so local MinGW builds need no libclang.
const WHISPER_ZIP_URL: &str =
    "https://github.com/ggerganov/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip";
const WHISPER_ZIP_SHA256: &str = "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b";
/// Same pinned build, CUDA 12.4 x64. Used only when a dedicated NVIDIA GPU is
/// present; it bundles cuBLAS/cuDART so no CUDA Toolkit install is needed.
const WHISPER_CUDA_ZIP_URL: &str = "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-win-cuda-12.4.0-x64.zip";
const WHISPER_CUDA_ZIP_SHA256: &str =
    "34f872ce724ca1ff0a4afca481853e5ee74250f8cb22153e499f953562846039";
const WHISPER_MODEL_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q8_0.bin";
const WHISPER_MODEL_SHA256: &str =
    "317eb69c11673c9de1e1f0d459b253999804ec71ac4c23c17ecf5fbe24e259a1";
const WHISPER_MODEL_FILE: &str = "ggml-large-v3-turbo-q8_0.bin";
const MEDIUM_MODEL_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3.bin";
const MEDIUM_MODEL_SHA256: &str =
    "64d182b440b98d5203c4f9bd541544d84c605196c4f7b845dfa11fb23594d1e2";
const MEDIUM_MODEL_FILE: &str = "ggml-large-v3.bin";
/// Kim_Vocal_2 (MDX-Net) separates the vocals before Whisper and the CTC model
/// run, so quiet line openings survive.
const SEPARATOR_MODEL_URL: &str =
    "https://huggingface.co/aaatmy/uvr-mdx-net-onnx/resolve/main/Kim_Vocal_2.onnx";
const SEPARATOR_MODEL_SHA256: &str =
    "ce74ef3b6a6024ce44211a07be9cf8bc6d87728cc852a68ab34eb8e58cde9c8b";
const SEPARATOR_MODEL_FILE: &str = "Kim_Vocal_2.onnx";
const SEPARATOR_MODEL_BYTES: u64 = 66_759_214;
const WHISPER_PROMPT: &str = "Transcribe literalmente lo que se canta en el idioma original. Conserva las palabras en inglés tal como suenan; no traduzcas.";
/// Files extracted from `Release/` in the pinned whisper.cpp zip.
const WHISPER_RUNTIME_FILES: [&str; 13] = [
    "whisper-cli.exe",
    "whisper.dll",
    "ggml.dll",
    "ggml-base.dll",
    "ggml-cpu-alderlake.dll",
    "ggml-cpu-cannonlake.dll",
    "ggml-cpu-cascadelake.dll",
    "ggml-cpu-haswell.dll",
    "ggml-cpu-icelake.dll",
    "ggml-cpu-sandybridge.dll",
    "ggml-cpu-skylakex.dll",
    "ggml-cpu-sse42.dll",
    "ggml-cpu-x64.dll",
];
/// CUDA zip keeps the CPU ggml DLLs and adds the CUDA backend plus its runtime.
const WHISPER_CUDA_RUNTIME_FILES: [&str; 19] = [
    "whisper-cli.exe",
    "whisper.dll",
    "ggml.dll",
    "ggml-base.dll",
    "ggml-cuda.dll",
    "ggml-cpu-alderlake.dll",
    "ggml-cpu-cannonlake.dll",
    "ggml-cpu-cascadelake.dll",
    "ggml-cpu-haswell.dll",
    "ggml-cpu-icelake.dll",
    "ggml-cpu-sandybridge.dll",
    "ggml-cpu-skylakex.dll",
    "ggml-cpu-sse42.dll",
    "ggml-cpu-x64.dll",
    "cublas64_12.dll",
    "cublasLt64_12.dll",
    "cudart64_12.dll",
    "nvrtc64_120_0.dll",
    "nvrtc-builtins64_124.dll",
];
/// Sung Spanish with English hooks often auto-detects as English with a weak
/// score; below this confidence Basic forces Spanish but keeps the English words.
const WHISPER_LANGUAGE_FLOOR: f32 = 0.60;
const READY_MARKER: &str = ".ready-v1";
const SAMPLE_RATE: u32 = 16_000;
/// Longest audio sent through the recognizer (samples); guards memory on a bad file.
const MAX_SAMPLES: usize = SAMPLE_RATE as usize * 60 * 30;
const GAP_SCORE: f32 = -0.7;
const MISSING_WORD_STEP_MS: u64 = 320;
/// Starts this close cannot be distinct words (66 words/s); LRC only prints centiseconds.
const COLLAPSED_START_TOLERANCE_MS: u64 = 15;
/// Above this many DP cells the lyrics are too long for a responsive alignment.
const MAX_DP_CELLS: usize = 4_000_000;
/// Below this share of anchored reference words the second pass is attempted.
const REPAIR_COVERAGE: f32 = 0.55;
/// Auto escalates to Studio when Turbo anchors less than this share of words.
const AUTO_UPGRADE_COVERAGE: f32 = 0.80;
/// An existing lyric anchored this well (and with no whole line missing) is
/// already timed: vocal separation and Whisper only pay for themselves on the
/// songs the CTC aligner could not follow on the mix.
const REFERENCE_FULL_COVERAGE: f32 = 0.80;
/// A chorus repeats in the audio; Whisper's loops repeat far more. Keep a
/// plausible run of identical lines and drop the rest.
const MAX_WHISPER_LINE_REPEATS: usize = 8;
/// A whole skipped line inside an otherwise good run is worth a second pass too.
const REPAIR_HOLE_MS: u64 = 6_000;
/// Whisper transcript lines break at pauses, sentence punctuation or this cap.
const WHISPER_LINE_GAP_SEC: f32 = 0.8;
const WHISPER_LINE_WORDS: usize = 10;
/// A pause this long between two anchored words marks a new sung phrase.
const LINE_SPLIT_GAP_MS: u64 = 1_200;
const MIN_SPLIT_WORDS: usize = 3;
/// Refuse a first install when fewer bytes than this are free.
const MIN_LITE_FREE_BYTES: u64 = 500 * 1024 * 1024;
const MIN_BASIC_FREE_BYTES: u64 = 1000 * 1024 * 1024;
const MIN_MEDIUM_FREE_BYTES: u64 = 4_500 * 1024 * 1024;
/// Studio needs room for large-v3 f16 plus CUDA buffers on the card.
const MIN_MEDIUM_VRAM_BYTES: u64 = 5 * 1024 * 1024 * 1024;
/// Extracted payload caps; the runtime is a few DLLs.
const MAX_WAV2VEC2_MODEL_BYTES: u64 = 400 * 1024 * 1024;
const MAX_ORT_WHEEL_BYTES: usize = 30 * 1024 * 1024;
const MAX_ORT_EXTRACT_BYTES: u64 = 60 * 1024 * 1024;
const MAX_VOCAB_BYTES: usize = 1024 * 1024;
const MAX_WHISPER_ZIP_BYTES: usize = 15 * 1024 * 1024;
const MAX_WHISPER_CUDA_ZIP_BYTES: usize = 800 * 1024 * 1024;
const MAX_WHISPER_MODEL_BYTES: usize = 1000 * 1024 * 1024;
const MAX_MEDIUM_MODEL_BYTES: usize = 3_400_000_000;
const MAX_SEPARATOR_MODEL_BYTES: u64 = 80 * 1024 * 1024;
const MAX_WHISPER_EXTRACT_BYTES: u64 = 40 * 1024 * 1024;
const MAX_WHISPER_CUDA_EXTRACT_BYTES: u64 = 1_500 * 1024 * 1024;
/// Separation holds three 44.1 kHz stereo buffers; beyond this the mix is used.
const MAX_SEPARATOR_SECONDS: usize = 10 * 60;
const SEPARATOR_RATE: u32 = 44_100;

#[link(name = "kernel32")]
extern "system" {
    fn GetDiskFreeSpaceExW(
        lp_directory_name: *const u16,
        lp_free_bytes_available_to_caller: *mut u64,
        lp_total_number_of_bytes: *mut u64,
        lp_total_number_of_free_bytes: *mut u64,
    ) -> i32;
}

#[derive(Debug, Clone, Deserialize)]
struct TimedWord {
    word: String,
    start: f32,
    end: f32,
}

struct RefLine {
    tokens: Vec<String>,
    /// Line start from the reference LRC, when the caller knows it.
    start_ms: Option<u64>,
}

#[derive(Debug, Clone)]
struct Anchor {
    start_ms: u64,
    end_ms: u64,
}

/// Result of one local run. `quality` is the share of reference words that got
/// a real timing; `created_lyrics` means the model transcribed the text itself.
pub struct AlignOutput {
    pub lrc: String,
    pub quality: Option<f32>,
    pub created_lyrics: bool,
}

/// Auto policy: a finished Turbo run is worth repeating on large-v3 when the
/// lyric had to be created (text quality matters most then) or when too many
/// words ended up interpolated instead of anchored.
pub fn should_try_studio(output: &AlignOutput) -> bool {
    output.created_lyrics
        || output
            .quality
            .is_none_or(|quality| quality < AUTO_UPGRADE_COVERAGE)
}

/// Auto policy: keep the Studio result when it created the lyric or anchored
/// strictly more words than Turbo.
pub fn prefers_studio(basic: &AlignOutput, studio: &AlignOutput) -> bool {
    if studio.created_lyrics {
        return true;
    }
    match (basic.quality, studio.quality) {
        (Some(basic), Some(studio)) => studio > basic,
        (None, Some(_)) => true,
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Downloading,
    Extracting,
    Ready,
    Error,
}

struct Progress {
    phase: Phase,
    downloaded: u64,
    total: u64,
    error: Option<String>,
}

static PROGRESS: Mutex<Progress> = Mutex::new(Progress {
    phase: Phase::Idle,
    downloaded: 0,
    total: 0,
    error: None,
});
static ENSURE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static CANCEL: AtomicBool = AtomicBool::new(false);
static ACTIVE_ALIGNMENTS: AtomicUsize = AtomicUsize::new(0);

/// Old Vosk install; only removed so upgrades do not leave 110 MB behind.
fn legacy_vosk_root(app_data: &Path) -> PathBuf {
    std::env::var_os("CIACCO_VOSK_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| app_data.to_path_buf())
        .join("models")
        .join("vosk")
}

fn wav2vec2_root(app_data: &Path) -> PathBuf {
    std::env::var_os("CIACCO_WAV2VEC2_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| app_data.to_path_buf())
        .join("models")
        .join("wav2vec2")
}

fn whisper_root_for(app_data: &Path, backend: WhisperBackend) -> PathBuf {
    let base = std::env::var_os("CIACCO_WHISPER_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| app_data.to_path_buf());
    base.join("models").join(match backend {
        WhisperBackend::Cpu => "whisper",
        WhisperBackend::Cuda => "whisper-cuda",
    })
}

fn set_progress(phase: Phase, downloaded: u64, total: u64, error: Option<String>) {
    if let Ok(mut progress) = PROGRESS.lock() {
        progress.phase = phase;
        progress.downloaded = downloaded;
        progress.total = total;
        progress.error = error;
    }
}

fn set_downloaded(downloaded: u64) {
    if let Ok(mut progress) = PROGRESS.lock() {
        if progress.phase == Phase::Downloading {
            progress.downloaded = downloaded;
        }
    }
}

fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Idle => "idle",
        Phase::Downloading => "downloading",
        Phase::Extracting => "extracting",
        Phase::Ready => "ready",
        Phase::Error => "error",
    }
}

fn free_disk_bytes(path: &Path) -> u64 {
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free = 0u64;
    let mut _total = 0u64;
    let mut _total_free = 0u64;
    let ok =
        unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut _total, &mut _total_free) };
    if ok == 0 {
        0
    } else {
        free
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WhisperBackend {
    Cpu,
    Cuda,
}

#[derive(Clone, Debug)]
struct GpuInfo {
    name: String,
    vram_bytes: u64,
    /// NVIDIA: the pinned whisper.cpp CUDA build can use it.
    cuda: bool,
}

#[derive(Clone, Debug)]
struct IntegratedGpu {
    name: String,
    shared_bytes: u64,
}

#[derive(Clone, Debug, Default)]
struct HardwareInfo {
    discrete: Option<GpuInfo>,
    integrated: Option<IntegratedGpu>,
    ram_bytes: u64,
}

fn hardware() -> &'static HardwareInfo {
    static HW: OnceLock<HardwareInfo> = OnceLock::new();
    HW.get_or_init(detect_hardware)
}

/// Enumerates adapters once: the dedicated card with the most VRAM decides the
/// Whisper runtime, the integrated adapter is only reported (Whisper never runs
/// on it), and system RAM bounds which models a CPU-only machine can load.
fn detect_hardware() -> HardwareInfo {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
    };
    let mut discrete: Option<GpuInfo> = None;
    let mut integrated: Option<IntegratedGpu> = None;
    unsafe {
        if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
            let mut index = 0;
            while let Ok(adapter) = factory.EnumAdapters1(index) {
                index += 1;
                let Ok(desc) = adapter.GetDesc1() else {
                    continue;
                };
                if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                    continue;
                }
                let name = String::from_utf16_lossy(&desc.Description)
                    .trim_end_matches('\0')
                    .trim()
                    .to_string();
                if name.is_empty() {
                    continue;
                }
                if desc.DedicatedVideoMemory == 0 {
                    // Integrated GPUs (and APUs with a tiny carve-out) share system RAM.
                    if desc.SharedSystemMemory > 0
                        && integrated.as_ref().is_none_or(|current| {
                            desc.SharedSystemMemory as u64 > current.shared_bytes
                        })
                    {
                        integrated = Some(IntegratedGpu {
                            name,
                            shared_bytes: desc.SharedSystemMemory as u64,
                        });
                    }
                    continue;
                }
                let candidate = GpuInfo {
                    cuda: desc.VendorId == 0x10DE,
                    name,
                    vram_bytes: desc.DedicatedVideoMemory as u64,
                };
                if discrete
                    .as_ref()
                    .is_none_or(|current| candidate.vram_bytes > current.vram_bytes)
                {
                    discrete = Some(candidate);
                }
            }
        }
    }
    HardwareInfo {
        discrete,
        integrated,
        ram_bytes: system_ram_bytes(),
    }
}

#[repr(C)]
struct MemoryStatusEx {
    length: u32,
    memory_load: u32,
    total_phys: u64,
    avail_phys: u64,
    total_page_file: u64,
    avail_page_file: u64,
    total_virtual: u64,
    avail_virtual: u64,
    avail_extended_virtual: u64,
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
}

fn system_ram_bytes() -> u64 {
    let mut status = MemoryStatusEx {
        length: std::mem::size_of::<MemoryStatusEx>() as u32,
        memory_load: 0,
        total_phys: 0,
        avail_phys: 0,
        total_page_file: 0,
        avail_page_file: 0,
        total_virtual: 0,
        avail_virtual: 0,
        avail_extended_virtual: 0,
    };
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        0
    } else {
        status.total_phys
    }
}

fn whisper_backend() -> WhisperBackend {
    if hardware().discrete.as_ref().is_some_and(|gpu| gpu.cuda) {
        WhisperBackend::Cuda
    } else {
        WhisperBackend::Cpu
    }
}

fn cuda_whisper_available(hw: &HardwareInfo) -> bool {
    hw.discrete
        .as_ref()
        .is_some_and(|gpu| gpu.cuda && gpu.vram_bytes >= MIN_MEDIUM_VRAM_BYTES)
}

fn medium_supported() -> bool {
    cuda_whisper_available(hardware())
}

/// Catalog entry for a model the app can download itself.
struct WhisperModelSpec {
    id: &'static str,
    url: &'static str,
    sha256: &'static str,
    bytes: u64,
    max_bytes: usize,
}

const WHISPER_MODELS: [WhisperModelSpec; 2] = [
    WhisperModelSpec {
        id: WHISPER_MODEL_FILE,
        url: WHISPER_MODEL_URL,
        sha256: WHISPER_MODEL_SHA256,
        bytes: 874_188_075,
        max_bytes: MAX_WHISPER_MODEL_BYTES,
    },
    WhisperModelSpec {
        id: MEDIUM_MODEL_FILE,
        url: MEDIUM_MODEL_URL,
        sha256: MEDIUM_MODEL_SHA256,
        bytes: 3_095_033_483,
        max_bytes: MAX_MEDIUM_MODEL_BYTES,
    },
];

fn model_spec(id: &str) -> Option<&'static WhisperModelSpec> {
    WHISPER_MODELS.iter().find(|spec| spec.id == id)
}

fn is_quant_part(part: &str) -> bool {
    if matches!(part, "f16" | "f32") {
        return true;
    }
    part.strip_prefix('q').is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .chars()
                .all(|c| c.is_ascii_digit() || c == '_' || c == 'k')
    })
}

/// "ggml-large-v3-turbo-q8_0.bin" -> "Large v3 Turbo · q8_0". A file with no
/// quant suffix is whisper.cpp's f16 model.
fn model_label(id: &str) -> String {
    let stem = id.strip_suffix(".bin").unwrap_or(id);
    let stem = stem.strip_prefix("ggml-").unwrap_or(stem);
    let mut parts: Vec<&str> = stem.split('-').collect();
    let quant = parts
        .last()
        .copied()
        .filter(|part| is_quant_part(part))
        .unwrap_or_default();
    if !quant.is_empty() {
        parts.pop();
    }
    let family = parts
        .iter()
        .map(|part| match *part {
            "large" => "Large".to_string(),
            "medium" => "Medium".to_string(),
            "small" => "Small".to_string(),
            "base" => "Base".to_string(),
            "tiny" => "Tiny".to_string(),
            "turbo" => "Turbo".to_string(),
            version if version.len() > 1 && version.starts_with('v') => version.to_string(),
            other => {
                let mut chars = other.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                }
            }
        })
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let quant = if quant.is_empty() { "f16" } else { quant };
    format!("{family} · {quant}")
}

/// Whether whisper.cpp can realistically run `id` on this machine. f16 and
/// non-turbo large models only fit a dedicated NVIDIA card; on CPU and
/// integrated graphics they either do not fit or crawl. Full-precision large-v3
/// needs the same 5 GB Studio asks for. A model bigger than half the system RAM
/// is refused everywhere.
fn model_block_reason(id: &str, size_bytes: u64, hw: &HardwareInfo) -> Option<String> {
    let stem = id.strip_suffix(".bin").unwrap_or(id);
    let heavy = stem
        .split('-')
        .any(|part| matches!(part, "f16" | "f32") || part.ends_with("_k"));
    let large_non_turbo = stem.contains("-large") && !stem.contains("turbo");
    let full_large = large_non_turbo && !stem.split('-').any(is_quant_part);
    let cuda_ok = cuda_whisper_available(hw);
    if (heavy || large_non_turbo) && !cuda_ok {
        return Some(
            "Necesita una GPU NVIDIA dedicada; en CPU o gráfica integrada no es viable."
                .to_string(),
        );
    }
    if full_large
        && !hw
            .discrete
            .as_ref()
            .is_some_and(|gpu| gpu.cuda && gpu.vram_bytes >= MIN_MEDIUM_VRAM_BYTES)
    {
        return Some("Large v3 f16 necesita una GPU NVIDIA de 5 GB o más.".to_string());
    }
    if !cuda_ok && hw.ram_bytes > 0 && size_bytes > hw.ram_bytes / 2 {
        return Some(format!(
            "Tu equipo tiene {} GB de RAM; este modelo no cabe con holgura.",
            hw.ram_bytes / (1024 * 1024 * 1024)
        ));
    }
    None
}

/// The Whisper model a run will use: Studio is pinned to large-v3 f16; Turbo and
/// Smart use the configured file when it is known (bundled or dropped in the
/// folder) and fall back to the bundled turbo q8_0 otherwise.
fn effective_model_file(plan: LocalSyncPlan, selected: &str, root: &Path) -> String {
    if plan == LocalSyncPlan::Medium {
        return MEDIUM_MODEL_FILE.to_string();
    }
    let selected = selected.trim();
    let known = model_spec(selected).is_some()
        || (selected.starts_with("ggml-")
            && selected.ends_with(".bin")
            && root.join(selected).is_file());
    if !selected.is_empty() && known {
        selected.to_string()
    } else {
        WHISPER_MODEL_FILE.to_string()
    }
}

/// Model file the caller must pass to `align_track`; empty when Whisper is not
/// used for this run.
pub fn effective_model_file_for_plan(
    plan: LocalSyncPlan,
    selected: &str,
    whisper_root: Option<&Path>,
) -> String {
    whisper_root
        .map(|root| effective_model_file(plan, selected, root))
        .unwrap_or_default()
}

fn whisper_model_options(
    root: &Path,
    plan: LocalSyncPlan,
    selected: &str,
    hw: &HardwareInfo,
) -> Vec<WhisperModelOption> {
    let effective = effective_model_file(plan, selected, root);
    let mut entries: Vec<(String, u64)> = WHISPER_MODELS
        .iter()
        .map(|spec| {
            let size = root
                .join(spec.id)
                .metadata()
                .map_or(spec.bytes, |meta| meta.len());
            (spec.id.to_string(), size)
        })
        .collect();
    if let Ok(dir) = std::fs::read_dir(root) {
        let mut extra: Vec<(String, u64)> = dir
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.starts_with("ggml-") || !name.ends_with(".bin") {
                    return None;
                }
                let size = entry.metadata().ok()?.len();
                (size > 0 && !entries.iter().any(|(id, _)| id == &name)).then_some((name, size))
            })
            .collect();
        extra.sort_by(|a, b| a.0.cmp(&b.0));
        entries.extend(extra);
    }
    entries
        .into_iter()
        .map(|(id, size_bytes)| {
            let reason = model_block_reason(&id, size_bytes, hw);
            WhisperModelOption {
                downloaded: root.join(&id).is_file(),
                label: model_label(&id),
                selected: id == effective,
                allowed: reason.is_none(),
                reason,
                size_bytes,
                id,
            }
        })
        .collect()
}

/// Current install state for the active plan. Safe to poll while a download is
/// in progress. Turbo/Studio need Whisper on top of the wav2vec2 aligner.
pub fn status(app_data: &Path, plan: LocalSyncPlan, selected_model: &str) -> LocalAlignStatus {
    let hw = hardware();
    let backend = whisper_backend();
    let whisper = whisper_root_for(app_data, backend);
    let model_file = effective_model_file(plan, selected_model, &whisper);
    let ready = wav2vec2_complete(&wav2vec2_root(app_data))
        && (plan == LocalSyncPlan::Lite
            || (whisper_complete(&whisper, &model_file, backend) && separator_present(&whisper)));
    let progress = PROGRESS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (state, error) = if ready {
        ("ready".to_string(), None)
    } else {
        let state = match progress.phase {
            Phase::Ready => "idle",
            other => phase_name(other),
        };
        (state.to_string(), progress.error.clone())
    };
    LocalAlignStatus {
        supported: true,
        ready,
        state,
        downloaded_bytes: progress.downloaded,
        total_bytes: progress.total,
        free_disk_bytes: free_disk_bytes(app_data),
        error,
        gpu_name: hw.discrete.as_ref().map(|gpu| gpu.name.clone()),
        gpu_vram_bytes: hw.discrete.as_ref().map_or(0, |gpu| gpu.vram_bytes),
        gpu_cuda: hw.discrete.as_ref().is_some_and(|gpu| gpu.cuda),
        medium_supported: medium_supported(),
        whisper_backend: match backend {
            WhisperBackend::Cuda => "cuda",
            WhisperBackend::Cpu => "cpu",
        }
        .to_string(),
        gpu_integrated: hw.integrated.as_ref().map(|gpu| gpu.name.clone()),
        gpu_integrated_shared_bytes: hw.integrated.as_ref().map_or(0, |gpu| gpu.shared_bytes),
        system_ram_bytes: hw.ram_bytes,
        whisper_models: whisper_model_options(&whisper, plan, selected_model, hw),
    }
}

/// Ask the running download or alignment pass to stop at the next chunk.
pub fn request_cancel() {
    CANCEL.store(true, Ordering::SeqCst);
}

pub(crate) fn is_cancelled() -> bool {
    CANCEL.load(Ordering::SeqCst)
}

/// Download the wav2vec2 aligner once and return its directory.
pub async fn ensure_runtime(app_data: &Path) -> Result<PathBuf, String> {
    ensure_wav2vec2(app_data).await
}

async fn ensure_wav2vec2(app_data: &Path) -> Result<PathBuf, String> {
    let _guard = ENSURE.lock().await;
    CANCEL.store(false, Ordering::SeqCst);
    let root = wav2vec2_root(app_data);

    if wav2vec2_complete(&root) {
        if !root.join(READY_MARKER).is_file() {
            let _ = std::fs::write(root.join(READY_MARKER), b"ok");
        }
        set_progress(Phase::Ready, 0, 0, None);
        return Ok(root);
    }

    let _ = std::fs::remove_file(root.join(READY_MARKER));
    set_progress(Phase::Idle, 0, 0, None);
    match install_wav2vec2(&root, app_data).await {
        Ok(()) => {
            if !root.join(READY_MARKER).is_file() {
                std::fs::write(root.join(READY_MARKER), b"ok")
                    .map_err(|error| format!("No se pudo marcar el motor listo: {error}"))?;
            }
            set_progress(Phase::Ready, 0, 0, None);
            Ok(root)
        }
        Err(error) => {
            let cancelled = CANCEL.swap(false, Ordering::SeqCst);
            set_progress(
                if cancelled { Phase::Idle } else { Phase::Error },
                0,
                0,
                Some(error.clone()),
            );
            Err(error)
        }
    }
}

/// Prepare everything the plan needs and report the resulting state.
pub async fn prepare_runtime(
    app_data: &Path,
    plan: LocalSyncPlan,
    selected_model: &str,
) -> Result<LocalAlignStatus, String> {
    ensure_runtime(app_data).await?;
    if plan != LocalSyncPlan::Lite {
        ensure_whisper(app_data, plan, selected_model).await?;
    }
    Ok(status(app_data, plan, selected_model))
}

/// Delete the runtimes and models. Refuses while a song is being analyzed.
pub async fn remove_runtime(app_data: &Path) -> Result<LocalAlignStatus, String> {
    let _guard = ENSURE.lock().await;
    if ACTIVE_ALIGNMENTS.load(Ordering::SeqCst) > 0 {
        return Err("Hay un análisis en curso; espera a que termine.".to_string());
    }
    for root in [
        legacy_vosk_root(app_data),
        wav2vec2_root(app_data),
        whisper_root_for(app_data, WhisperBackend::Cpu),
        whisper_root_for(app_data, WhisperBackend::Cuda),
    ] {
        if root.exists() {
            std::fs::remove_dir_all(&root).map_err(|error| {
                let message = format!(
                    "No se pudo borrar el modelo local (¿antivirus o archivos en uso?): {error}"
                );
                set_progress(Phase::Idle, 0, 0, Some(message.clone()));
                message
            })?;
        }
    }
    set_progress(Phase::Idle, 0, 0, None);
    Ok(status(app_data, LocalSyncPlan::Lite, ""))
}

fn model_file_complete(root: &Path) -> bool {
    root.join(WAV2VEC2_MODEL_FILE)
        .metadata()
        .is_ok_and(|meta| meta.len() == WAV2VEC2_MODEL_BYTES)
}

fn wav2vec2_complete(root: &Path) -> bool {
    model_file_complete(root)
        && root.join(WAV2VEC2_VOCAB_FILE).is_file()
        && ORT_DLLS.iter().all(|dll| root.join(dll).is_file())
}

async fn install_wav2vec2(root: &Path, app_data: &Path) -> Result<(), String> {
    std::fs::create_dir_all(root)
        .map_err(|error| format!("No se pudo crear la carpeta del modelo: {error}"))?;
    let free = free_disk_bytes(app_data);
    if free > 0 && free < MIN_LITE_FREE_BYTES {
        return Err(format!(
            "No hay espacio libre suficiente: se necesitan ~500 MB y quedan {} MB.",
            free / (1024 * 1024)
        ));
    }

    if !root.join(WAV2VEC2_VOCAB_FILE).is_file() {
        let bytes =
            download_verified(WAV2VEC2_VOCAB_URL, WAV2VEC2_VOCAB_SHA256, MAX_VOCAB_BYTES).await?;
        write_atomic(&root.join(WAV2VEC2_VOCAB_FILE), &bytes)?;
    }

    if ORT_DLLS.iter().any(|dll| !root.join(dll).is_file()) {
        let bytes = download_verified(ORT_WHEEL_URL, ORT_WHEEL_SHA256, MAX_ORT_WHEEL_BYTES).await?;
        extract_wheel_files(&bytes, root, &ORT_DLLS, "ONNX Runtime")?;
    }

    if !model_file_complete(root) {
        download_to_file_verified(
            WAV2VEC2_MODEL_URL,
            WAV2VEC2_MODEL_SHA256,
            MAX_WAV2VEC2_MODEL_BYTES,
            &root.join(WAV2VEC2_MODEL_FILE),
        )
        .await?;
    }

    if !wav2vec2_complete(root) {
        return Err("La instalación del motor de alineación quedó incompleta.".to_string());
    }
    Ok(())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)
        .map_err(|error| format!("No se pudo escribir {}: {error}", path.display()))?;
    std::fs::rename(&tmp, path)
        .map_err(|error| format!("No se pudo instalar {}: {error}", path.display()))
}

fn whisper_runtime_files(backend: WhisperBackend) -> &'static [&'static str] {
    match backend {
        WhisperBackend::Cpu => &WHISPER_RUNTIME_FILES,
        WhisperBackend::Cuda => &WHISPER_CUDA_RUNTIME_FILES,
    }
}

fn whisper_complete(root: &Path, model_file: &str, backend: WhisperBackend) -> bool {
    whisper_runtime_files(backend)
        .iter()
        .all(|file| root.join(file).is_file())
        && root.join(model_file).is_file()
}

fn separator_present(root: &Path) -> bool {
    root.join(SEPARATOR_MODEL_FILE)
        .metadata()
        .is_ok_and(|meta| meta.len() == SEPARATOR_MODEL_BYTES)
}

/// True when the plan's full pipeline (Whisper + vocal separation) is already
/// installed. Used to add a timing pass to an existing lyric without a download.
pub fn whisper_available(app_data: &Path, plan: LocalSyncPlan, selected_model: &str) -> bool {
    let backend = whisper_backend();
    let root = whisper_root_for(app_data, backend);
    let model_file = effective_model_file(plan, selected_model, &root);
    whisper_complete(&root, &model_file, backend) && separator_present(&root)
}

/// Download Whisper (CLI + the model the plan will run) once. Kept separate
/// from the aligner so Lite never pays for it. A CUDA build is used whenever a
/// dedicated NVIDIA GPU is present; otherwise the CPU build keeps every machine
/// working.
pub async fn ensure_whisper(
    app_data: &Path,
    plan: LocalSyncPlan,
    selected_model: &str,
) -> Result<PathBuf, String> {
    static ENSURE_WHISPER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = ENSURE_WHISPER.lock().await;
    CANCEL.store(false, Ordering::SeqCst);
    if plan == LocalSyncPlan::Medium && !medium_supported() {
        return Err("El nivel Studio necesita una GPU NVIDIA dedicada de 5 GB o más.".to_string());
    }
    let backend = whisper_backend();
    let root = whisper_root_for(app_data, backend);
    let model_file = effective_model_file(plan, selected_model, &root);
    let model_bytes = model_spec(&model_file)
        .map(|spec| spec.bytes)
        .unwrap_or_else(|| {
            root.join(&model_file)
                .metadata()
                .map_or(0, |meta| meta.len())
        });
    if let Some(reason) = model_block_reason(&model_file, model_bytes, hardware()) {
        return Err(format!(
            "El modelo seleccionado no es viable en este equipo: {reason}"
        ));
    }

    if whisper_complete(&root, &model_file, backend) && separator_present(&root) {
        set_progress(Phase::Ready, 0, 0, None);
        return Ok(root);
    }

    set_progress(Phase::Idle, 0, 0, None);
    match install_whisper(&root, app_data, plan, backend, &model_file).await {
        Ok(()) => {
            set_progress(Phase::Ready, 0, 0, None);
            Ok(root)
        }
        Err(error) => {
            let cancelled = CANCEL.swap(false, Ordering::SeqCst);
            set_progress(
                if cancelled { Phase::Idle } else { Phase::Error },
                0,
                0,
                Some(error.clone()),
            );
            Err(error)
        }
    }
}

async fn install_whisper(
    root: &Path,
    app_data: &Path,
    plan: LocalSyncPlan,
    backend: WhisperBackend,
    model_file: &str,
) -> Result<(), String> {
    std::fs::create_dir_all(root)
        .map_err(|error| format!("No se pudo crear la carpeta de Whisper: {error}"))?;
    let model_bytes = model_spec(model_file)
        .map(|spec| spec.bytes)
        .unwrap_or_else(|| {
            root.join(model_file)
                .metadata()
                .map_or(0, |meta| meta.len())
        });
    let required = match (plan, backend) {
        (LocalSyncPlan::Medium, _) => {
            (model_bytes + 1_500 * 1024 * 1024).max(MIN_MEDIUM_FREE_BYTES)
        }
        (_, WhisperBackend::Cuda) => (model_bytes + 1_500 * 1024 * 1024).max(2_500 * 1024 * 1024),
        _ => (model_bytes + 512 * 1024 * 1024).max(MIN_BASIC_FREE_BYTES),
    };
    let free = free_disk_bytes(app_data);
    if free > 0 && free < required {
        return Err(format!(
            "No hay espacio libre suficiente: este modelo necesita ~{:.1} GB y quedan {} MB.",
            required as f64 / (1024.0 * 1024.0 * 1024.0),
            free / (1024 * 1024)
        ));
    }

    let files = whisper_runtime_files(backend);
    if files.iter().any(|file| !root.join(file).is_file()) {
        let (url, sha, max) = match backend {
            WhisperBackend::Cpu => (WHISPER_ZIP_URL, WHISPER_ZIP_SHA256, MAX_WHISPER_ZIP_BYTES),
            WhisperBackend::Cuda => (
                WHISPER_CUDA_ZIP_URL,
                WHISPER_CUDA_ZIP_SHA256,
                MAX_WHISPER_CUDA_ZIP_BYTES,
            ),
        };
        let bytes = download_verified(url, sha, max).await?;
        extract_whisper_runtime(&bytes, root, backend)?;
        if files.iter().any(|file| !root.join(file).is_file()) {
            return Err("La descarga del motor Whisper quedó incompleta.".to_string());
        }
    }

    let model = root.join(model_file);
    if !model.is_file() {
        // Only the pinned catalog can be fetched; a custom model the user
        // deleted is gone until they drop it in again.
        let Some(spec) = model_spec(model_file) else {
            return Err(
                "El modelo seleccionado ya no está instalado. Elige otro en Letras.".to_string(),
            );
        };
        download_to_file_verified(spec.url, spec.sha256, spec.max_bytes as u64, &model).await?;
    }

    if !whisper_complete(root, model_file, backend) {
        return Err("La instalación del motor Whisper quedó incompleta.".to_string());
    }
    let separator = root.join(SEPARATOR_MODEL_FILE);
    if !separator_present(root) {
        download_to_file_verified(
            SEPARATOR_MODEL_URL,
            SEPARATOR_MODEL_SHA256,
            MAX_SEPARATOR_MODEL_BYTES,
            &separator,
        )
        .await?;
    }
    Ok(())
}

fn extract_whisper_runtime(
    bytes: &[u8],
    root: &Path,
    backend: WhisperBackend,
) -> Result<(), String> {
    set_progress(Phase::Extracting, 0, 0, None);
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| format!("El paquete del motor Whisper no es válido: {error}"))?;
    let files = whisper_runtime_files(backend);
    let max = match backend {
        WhisperBackend::Cpu => MAX_WHISPER_EXTRACT_BYTES,
        WhisperBackend::Cuda => MAX_WHISPER_CUDA_EXTRACT_BYTES,
    };
    let mut written = 0u64;
    for index in 0..archive.len() {
        if CANCEL.load(Ordering::SeqCst) {
            return Err("Descarga cancelada.".to_string());
        }
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("No se pudo leer el motor Whisper: {error}"))?;
        let Some(relative) = entry.enclosed_name() else {
            continue;
        };
        let Some(name) = relative
            .strip_prefix("Release")
            .ok()
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str())
        else {
            continue;
        };
        if !files.contains(&name) {
            continue;
        }
        written = written.saturating_add(entry.size());
        if written > max {
            return Err("El motor Whisper descargado es demasiado grande.".to_string());
        }
        let tmp = root.join(format!(".{name}.tmp"));
        let mut file = std::fs::File::create(&tmp)
            .map_err(|error| format!("No se pudo escribir {name}: {error}"))?;
        std::io::copy(&mut entry, &mut file)
            .map_err(|error| format!("No se pudo extraer {name}: {error}"))?;
        drop(file);
        std::fs::rename(&tmp, root.join(name))
            .map_err(|error| format!("No se pudo instalar {name}: {error}"))?;
    }
    Ok(())
}

fn extract_wheel_files(
    bytes: &[u8],
    root: &Path,
    files: &[&str],
    label: &str,
) -> Result<(), String> {
    set_progress(Phase::Extracting, 0, 0, None);
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|error| format!("El paquete de {label} no es válido: {error}"))?;
    let mut written = 0u64;
    for index in 0..archive.len() {
        if CANCEL.load(Ordering::SeqCst) {
            return Err("Descarga cancelada.".to_string());
        }
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("No se pudo leer el paquete de {label}: {error}"))?;
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let Some(file_name) = name.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !files.contains(&file_name) {
            continue;
        }
        written = written.saturating_add(entry.size());
        if written > MAX_ORT_EXTRACT_BYTES {
            return Err(format!(
                "El paquete de {label} descargado es demasiado grande."
            ));
        }
        let tmp = root.join(format!(".{file_name}.tmp"));
        let mut file = std::fs::File::create(&tmp)
            .map_err(|error| format!("No se pudo escribir {file_name}: {error}"))?;
        std::io::copy(&mut entry, &mut file)
            .map_err(|error| format!("No se pudo extraer {file_name}: {error}"))?;
        drop(file);
        std::fs::rename(&tmp, root.join(file_name))
            .map_err(|error| format!("No se pudo instalar {file_name}: {error}"))?;
    }
    Ok(())
}

async fn download_verified(
    url: &str,
    expected_sha256: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    if CANCEL.load(Ordering::SeqCst) {
        return Err("Descarga cancelada.".to_string());
    }
    set_progress(Phase::Downloading, 0, 0, None);
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(10))
        .timeout(Duration::from_secs(1800))
        .build()
        .map_err(|error| format!("No se pudo iniciar la descarga: {error}"))?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|error| format!("No se pudo descargar el modelo local: {error}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "La descarga del modelo local falló (HTTP {}).",
            response.status()
        ));
    }
    let total = response.content_length().unwrap_or(0);
    if total > max_bytes as u64 {
        return Err("La descarga es más grande de lo esperado.".to_string());
    }
    if let Ok(mut progress) = PROGRESS.lock() {
        progress.total = total;
    }
    let mut body = Vec::with_capacity(total.min(max_bytes as u64) as usize);
    let mut last_report = 0usize;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| format!("La descarga se interrumpió: {error}"))?
    {
        if CANCEL.load(Ordering::SeqCst) {
            return Err("Descarga cancelada.".to_string());
        }
        if body.len() + chunk.len() > max_bytes {
            return Err("La descarga es más grande de lo esperado.".to_string());
        }
        body.extend_from_slice(&chunk);
        if body.len().saturating_sub(last_report) >= 128 * 1024 {
            last_report = body.len();
            set_downloaded(body.len() as u64);
        }
    }
    set_downloaded(body.len() as u64);
    let digest = Sha256::digest(&body);
    let actual = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if actual != expected_sha256 {
        return Err("El archivo descargado está dañado (SHA-256 no coincide).".to_string());
    }
    Ok(body)
}

/// Stream a large file to disk (the wav2vec2 model does not fit comfortably in
/// a Vec), verifying its SHA-256 and only then renaming it into place.
async fn download_to_file_verified(
    url: &str,
    expected_sha256: &str,
    max_bytes: u64,
    dest: &Path,
) -> Result<(), String> {
    if CANCEL.load(Ordering::SeqCst) {
        return Err("Descarga cancelada.".to_string());
    }
    set_progress(Phase::Downloading, 0, 0, None);
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(10))
        .timeout(Duration::from_secs(3600))
        .build()
        .map_err(|error| format!("No se pudo iniciar la descarga: {error}"))?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|error| format!("No se pudo descargar el modelo de alineación: {error}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "La descarga del modelo de alineación falló (HTTP {}).",
            response.status()
        ));
    }
    let total = response.content_length().unwrap_or(0);
    if total > max_bytes {
        return Err("La descarga es más grande de lo esperado.".to_string());
    }
    if let Ok(mut progress) = PROGRESS.lock() {
        progress.total = total;
    }

    let part = dest.with_extension("part");
    let _ = std::fs::remove_file(&part);
    let mut file = tokio::fs::File::create(&part)
        .await
        .map_err(|error| format!("No se pudo crear el archivo del modelo: {error}"))?;
    let mut hasher = Sha256::new();
    let mut downloaded = 0u64;
    let mut last_report = 0u64;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| format!("La descarga se interrumpió: {error}"))?
    {
        if CANCEL.load(Ordering::SeqCst) {
            drop(file);
            let _ = std::fs::remove_file(&part);
            return Err("Descarga cancelada.".to_string());
        }
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if downloaded > max_bytes {
            drop(file);
            let _ = std::fs::remove_file(&part);
            return Err("La descarga es más grande de lo esperado.".to_string());
        }
        hasher.update(&chunk[..]);
        file.write_all(&chunk)
            .await
            .map_err(|error| format!("No se pudo escribir el modelo: {error}"))?;
        if downloaded.saturating_sub(last_report) >= 256 * 1024 {
            last_report = downloaded;
            set_downloaded(downloaded);
        }
    }
    file.flush()
        .await
        .map_err(|error| format!("No se pudo guardar el modelo: {error}"))?;
    drop(file);
    set_downloaded(downloaded);

    let actual = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if actual != expected_sha256 {
        let _ = std::fs::remove_file(&part);
        return Err("El archivo descargado está dañado (SHA-256 no coincide).".to_string());
    }
    std::fs::rename(&part, dest)
        .map_err(|error| format!("No se pudo instalar el modelo de alineación: {error}"))?;
    Ok(())
}

/// Held for the whole command, including the install wait, so deleting the
/// model cannot race with an analysis that has not started yet.
pub struct AnalysisGuard;

impl AnalysisGuard {
    fn new() -> Self {
        ACTIVE_ALIGNMENTS.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for AnalysisGuard {
    fn drop(&mut self) {
        ACTIVE_ALIGNMENTS.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn begin_analysis() -> AnalysisGuard {
    AnalysisGuard::new()
}

/// One model run at a time: playback can trigger a background alignment while
/// the library queue is working, and two alignment passes would only thrash RAM.
pub async fn lock_alignment() -> tokio::sync::MutexGuard<'static, ()> {
    static ALIGN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    ALIGN.lock().await
}

/// Decode, recognize and anchor word timings onto the reference text, returning
/// enhanced LRC. With plan "basic" and no reference, transcribe lyrics instead.
/// Auto is decided by the caller (which has to download each model); here it
/// runs as Turbo.
#[allow(clippy::too_many_arguments)]
pub fn align_track(
    track: &Track,
    reference: &str,
    timed_lines: &[LyricsLine],
    root: &Path,
    whisper_root: Option<&Path>,
    whisper_model: &str,
    plan: LocalSyncPlan,
    repair: bool,
) -> Result<AlignOutput, String> {
    let _active = AnalysisGuard::new();
    // Each alignment starts with a clean flag; a running download resets its own.
    CANCEL.store(false, Ordering::SeqCst);
    let plan = if plan == LocalSyncPlan::Auto {
        LocalSyncPlan::Basic
    } else {
        plan
    };
    let lines = reference_lines(reference, timed_lines);
    let token_count: usize = lines.iter().map(|line| line.tokens.len()).sum();
    if token_count == 0 {
        if plan == LocalSyncPlan::Lite {
            return Err(
                "Este nivel necesita una letra de referencia. Usa Turbo o Studio para crearla desde el audio."
                    .to_string(),
            );
        }
        let whisper_root =
            whisper_root.ok_or("El motor Whisper no está instalado. Descárgalo en Letras.")?;
        let samples = alignment_samples(track, root, Some(whisper_root))?;
        if is_cancelled() {
            return Err("Sincronización cancelada.".to_string());
        }
        let model_file = if whisper_model.is_empty() {
            WHISPER_MODEL_FILE
        } else {
            whisper_model
        };
        let (lines, whisper_words) = transcribe_whisper(
            whisper_root,
            model_file,
            &samples,
            WHISPER_PROMPT,
            (plan == LocalSyncPlan::Medium).then_some(5),
            true,
        )?;
        let tokens: Vec<String> = lines
            .iter()
            .flat_map(|line| line.tokens.iter().cloned())
            .collect();
        // Whisper writes the text; wav2vec2 then gives every word its frames.
        // Whisper hears quiet line openings the CTC model skips, so it may pull
        // a whole line earlier; its token timings also fill missing characters.
        if is_cancelled() {
            return Err("Sincronización cancelada.".to_string());
        }
        let mut anchors = wav2vec2::align(root, &samples, &lines)?;
        let whispered = anchor(&tokens, &whisper_words);
        trust_whisper_line_starts(&lines, &mut anchors, &whispered);
        merge_anchors(&mut anchors, whispered);
        drop_collapsed_anchors(&mut anchors);
        drop_out_of_order(&mut anchors);
        retime_lead_outlier(&lines, &mut anchors);
        if anchors.iter().all(Option::is_none) {
            return Err("Ninguna palabra de la letra coincidió con el audio.".to_string());
        }
        let quality = coverage(&anchors);
        let (lines, anchors) = split_lines_at_anchor_gaps(lines, anchors);
        let lrc = render_anchored_lrc(&lines, &anchors)?;
        return Ok(AlignOutput {
            lrc,
            quality: Some(quality),
            created_lyrics: true,
        });
    }

    // Every level knows the text, so force-align it instead of recognizing and
    // matching: wav2vec2 gives every word its exact frames, including repeated
    // outros where recognizers lose their place. Start on the mix: separation
    // and Whisper only pay for themselves when the CTC pass lost words.
    let started = std::time::Instant::now();
    let mix = decode_16k_mono(&track.path)?;
    log::info!("[align] decode mix {:.2}s", started.elapsed().as_secs_f32());
    if is_cancelled() {
        return Err("Sincronización cancelada.".to_string());
    }
    let started = std::time::Instant::now();
    let mut anchors = wav2vec2::align(root, &mix, &lines)?;
    log::info!(
        "[align] wav2vec2 mix {:.2}s",
        started.elapsed().as_secs_f32()
    );
    let mut quality = coverage(&anchors);
    // A timed LRC already says where every line starts; separation would only
    // spend minutes re-deciding something the reference knows.
    let has_line_times = lines.iter().any(|line| line.start_ms.is_some());
    let full = plan != LocalSyncPlan::Lite
        && whisper_root.is_some()
        && !has_line_times
        && needs_full_reference_pass(quality, has_alignment_hole(&anchors, &lines));
    let samples = if full {
        let started = std::time::Instant::now();
        let samples = alignment_samples(track, root, whisper_root)?;
        log::info!("[align] separator {:.2}s", started.elapsed().as_secs_f32());
        if is_cancelled() {
            return Err("Sincronización cancelada.".to_string());
        }
        let started = std::time::Instant::now();
        anchors = wav2vec2::align(root, &samples, &lines)?;
        log::info!(
            "[align] wav2vec2 stem {:.2}s",
            started.elapsed().as_secs_f32()
        );
        quality = coverage(&anchors);
        Some(samples)
    } else {
        None
    };
    // Repair never runs recognition: it re-aligns the same text without the
    // LRC line times, which rescues songs whose .lrc times are off.
    let mistimed = lines.iter().any(|line| line.start_ms.is_some())
        && (quality < REPAIR_COVERAGE || has_alignment_hole(&anchors, &lines));
    if repair && mistimed {
        let untimed: Vec<RefLine> = lines
            .iter()
            .map(|line| RefLine {
                tokens: line.tokens.clone(),
                start_ms: None,
            })
            .collect();
        if let Ok(mut extra) = wav2vec2::align(root, samples.as_deref().unwrap_or(&mix), &untimed) {
            drop_collapsed_anchors(&mut extra);
            merge_anchors(&mut anchors, extra);
        }
    }
    // The CTC model treats a quiet held syllable as blank and crams its words
    // before the next loud one. When Whisper hears a line starting well before
    // wav2vec2, trust that line; small disagreements keep the CTC timing.
    if let Some(samples) = samples.as_deref() {
        if let Some(whisper_root) = whisper_root {
            let model_file = if whisper_model.is_empty() {
                WHISPER_MODEL_FILE
            } else {
                whisper_model
            };
            let started = std::time::Instant::now();
            let heard = transcribe_whisper(
                whisper_root,
                model_file,
                samples,
                WHISPER_PROMPT,
                None,
                false,
            );
            log::info!("[align] whisper {:.2}s", started.elapsed().as_secs_f32());
            if let Ok((_, heard)) = heard {
                let tokens: Vec<String> = lines
                    .iter()
                    .flat_map(|line| line.tokens.iter().cloned())
                    .collect();
                let whispered = anchor(&tokens, &heard);
                trust_whisper_line_starts(&lines, &mut anchors, &whispered);
            }
        }
    }
    if anchors.iter().all(Option::is_none) {
        return Err("Ninguna palabra de la letra coincidió con el audio.".to_string());
    }
    retime_lead_outlier(&lines, &mut anchors);
    drop_collapsed_anchors(&mut anchors);
    drop_out_of_order(&mut anchors);
    repair_mistimed_lines(&lines, &mut anchors);
    quality = coverage(&anchors);
    let lrc = render_anchored_lrc(&lines, &anchors)?;
    Ok(AlignOutput {
        lrc,
        quality: Some(quality),
        created_lyrics: false,
    })
}

fn decode_16k_mono(path: &str) -> Result<Vec<f32>, String> {
    decode_resampled(path, SAMPLE_RATE, 1, MAX_SAMPLES)
}

fn decode_44k_stereo(path: &str) -> Result<Vec<f32>, String> {
    decode_resampled(
        path,
        SEPARATOR_RATE,
        2,
        SEPARATOR_RATE as usize * MAX_SEPARATOR_SECONDS,
    )
}

fn decode_resampled(
    path: &str,
    rate: u32,
    channels: usize,
    max_frames: usize,
) -> Result<Vec<f32>, String> {
    let mut decoder = SymphoniaDecoder::open(path).map_err(|error| error.to_string())?;
    let mut resampler = Resampler::new(decoder.sample_rate(), decoder.channels(), rate, channels);
    let mut interleaved = Vec::new();
    let mut converted = Vec::new();
    let mut out = Vec::new();
    loop {
        interleaved.clear();
        if !decoder
            .decode_next(&mut interleaved)
            .map_err(|error| error.to_string())?
        {
            break;
        }
        if decoder.sample_rate() != resampler.src_rate()
            || decoder.channels() != resampler.src_channels()
        {
            resampler.reconfigure(decoder.sample_rate(), decoder.channels());
        }
        converted.clear();
        resampler.process(&interleaved, &mut converted);
        out.extend_from_slice(&converted);
        if out.len() > max_frames * channels {
            return Err("La canción es demasiado larga para el análisis local.".to_string());
        }
    }
    Ok(out)
}

/// Whisper and wav2vec2 listen to the isolated vocal stem when the separator is
/// installed; the full mix remains the fallback.
fn alignment_samples(
    track: &Track,
    ort_root: &Path,
    whisper_root: Option<&Path>,
) -> Result<Vec<f32>, String> {
    if let Some(model) = whisper_root
        .map(|root| root.join(SEPARATOR_MODEL_FILE))
        .filter(|path| path.is_file())
    {
        match decode_44k_stereo(&track.path) {
            Ok(stereo) => match separator::separate_vocals(ort_root, &model, &stereo) {
                Ok(vocals) => return Ok(resample_16k_mono(&vocals)),
                Err(error) => log::warn!("No se pudo separar la voz: {error}"),
            },
            Err(error) => log::warn!("No se pudo decodificar para separar la voz: {error}"),
        }
    }
    decode_16k_mono(&track.path)
}

fn resample_16k_mono(stereo: &[f32]) -> Vec<f32> {
    let mut resampler = Resampler::new(SEPARATOR_RATE, 2, SAMPLE_RATE, 1);
    let mut mono = Vec::with_capacity(stereo.len() / 4);
    resampler.process(stereo, &mut mono);
    mono
}

#[derive(Debug, Deserialize)]
struct WhisperJson {
    #[serde(default)]
    transcription: Vec<WhisperSegment>,
}

#[derive(Debug, Deserialize)]
struct WhisperSegment {
    #[serde(default)]
    text: String,
    #[serde(default)]
    tokens: Vec<WhisperToken>,
}

#[derive(Debug, Deserialize)]
struct WhisperToken {
    #[serde(default)]
    text: String,
    #[serde(default)]
    offsets: WhisperOffsets,
}

#[derive(Debug, Default, Clone, Copy, Deserialize)]
struct WhisperOffsets {
    #[serde(default)]
    from: u64,
    #[serde(default)]
    to: u64,
}

/// Run the pinned whisper.cpp CLI on 16 kHz mono samples and turn its JSON into
/// reference lines + word timestamps. The CLI keeps MinGW/MSVC out of the build.
fn transcribe_whisper(
    root: &Path,
    model_file: &str,
    samples: &[f32],
    prompt: &str,
    beam_size: Option<u32>,
    detect_language: bool,
) -> Result<(Vec<RefLine>, Vec<TimedWord>), String> {
    let model = root.join(model_file);
    if !root.join("whisper-cli.exe").is_file() || !model.is_file() {
        return Err("El motor Whisper no está instalado. Descárgalo en Letras.".to_string());
    }
    let work = root.join(".work");
    std::fs::create_dir_all(&work)
        .map_err(|error| format!("No se pudo preparar el análisis de voz: {error}"))?;
    let pid = std::process::id();
    let wav = work.join(format!("audio-{pid}.wav"));
    let prefix = work.join(format!("transcript-{pid}"));
    write_wav_16k_mono(&wav, samples)?;

    let cli = root.join("whisper-cli.exe");
    let threads = analysis_threads().to_string();
    let language = if detect_language {
        let detected = whisper_command(&cli)
            .arg("-m")
            .arg(&model)
            .arg("-f")
            .arg(&wav)
            .arg("-l")
            .arg("auto")
            .arg("-dl")
            .arg("-t")
            .arg(&threads)
            .output();
        match detected {
            Ok(output) if output.status.success() => whisper_language(&format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )),
            // Detection is best effort; Spanish is the app default and the
            // prompt still preserves English words.
            _ => "es".to_string(),
        }
    } else {
        "auto".to_string()
    };

    let json_path = prefix.with_extension("json");
    let run = |max_context: &str| -> Result<WhisperJson, String> {
        let mut command = whisper_command(&cli);
        command
            .arg("-m")
            .arg(&model)
            .arg("-f")
            .arg(&wav)
            .arg("-l")
            .arg(&language)
            .arg("-t")
            .arg(&threads)
            .arg("--prompt")
            .arg(prompt)
            .arg("--suppress-nst")
            // No context at all makes Whisper hallucinate the chorus over the
            // intro; the default (unbounded) context lets it loop a phrase on
            // dense mixes. A small window keeps the opening verse.
            .arg("-mc")
            .arg(max_context);
        if let Some(beam) = beam_size {
            command.arg("-bs").arg(beam.to_string());
        }
        let output = command
            .arg("-ojf")
            .arg("-of")
            .arg(&prefix)
            .arg("-np")
            .output()
            .map_err(|error| format!("No se pudo ejecutar Whisper: {error}"))?;
        if !output.status.success() {
            let stderr_text = String::from_utf8_lossy(&output.stderr);
            let tail = stderr_text
                .lines()
                .rev()
                .take(3)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" ");
            return Err(format!("Whisper no pudo transcribir la canción: {tail}"));
        }
        let json = std::fs::read_to_string(&json_path)
            .map_err(|error| format!("No se pudo leer la transcripción de Whisper: {error}"))?;
        serde_json::from_str(&json)
            .map_err(|error| format!("La transcripción de Whisper no es válida: {error}"))
    };
    let result = (|| {
        let mut parsed = run("16")?;
        // Even the small window can collapse into one repeated phrase on some
        // mixes (Bacalao Beach); without any context the same song transcribes
        // fully, so retry only when the output loops.
        if whisper_transcript_loops(&parsed) {
            parsed = run("0")?;
        }
        let (lines, words) = whisper_lines(parsed);
        if lines.is_empty() {
            return Err(
                "El modelo no reconoció suficiente voz para crear una letra (¿canción instrumental?)."
                    .to_string(),
            );
        }
        Ok((lines, words))
    })();
    let _ = std::fs::remove_file(&wav);
    let _ = std::fs::remove_file(&json_path);
    result
}

fn whisper_transcript_loops(json: &WhisperJson) -> bool {
    let mut counts = std::collections::HashMap::new();
    let mut total = 0;
    for segment in &json.transcription {
        let text = segment.text.trim().to_lowercase();
        if text.is_empty() || is_whisper_noise(&text) {
            continue;
        }
        total += 1;
        *counts.entry(text).or_insert(0usize) += 1;
    }
    total >= 4 && counts.values().copied().max().unwrap_or(0) * 2 > total
}

fn whisper_command(cli: &Path) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut command = std::process::Command::new(cli);
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    command
}

fn analysis_threads() -> usize {
    std::thread::available_parallelism()
        .map(|parallelism| parallelism.get())
        .unwrap_or(4)
        .clamp(2, 8)
}

fn whisper_language(output: &str) -> String {
    let Some(rest) = output.split("auto-detected language: ").nth(1) else {
        return "es".to_string();
    };
    let Some(language) = rest.split_whitespace().next() else {
        return "es".to_string();
    };
    if language.len() < 2
        || language.len() > 3
        || !language
            .chars()
            .all(|character| character.is_ascii_alphabetic())
    {
        return "es".to_string();
    }
    let probability = rest
        .split("(p = ")
        .nth(1)
        .and_then(|value| value.split(')').next())
        .and_then(|value| value.trim().parse::<f32>().ok());
    if language != "es" && probability.is_some_and(|p| p < WHISPER_LANGUAGE_FLOOR) {
        return "es".to_string();
    }
    language.to_string()
}

fn whisper_lines(json: WhisperJson) -> (Vec<RefLine>, Vec<TimedWord>) {
    let mut lines = Vec::new();
    let mut all_words = Vec::new();
    for segment in json.transcription {
        let text = segment.text.trim();
        if text.is_empty() || is_whisper_noise(text) {
            continue;
        }
        let words = whisper_words(&segment);
        if words.is_empty() {
            continue;
        }
        all_words.extend(words.iter().cloned());
        // A real chorus often lands as one long segment with the same line
        // twice, so only cap identical runs (Whisper loops) instead of
        // dropping every repetition.
        let mut run = (String::new(), 0usize);
        let mut current: Vec<TimedWord> = Vec::new();
        for word in words {
            let split = current
                .last()
                .is_some_and(|last| word.start - last.end > WHISPER_LINE_GAP_SEC)
                || current.len() >= WHISPER_LINE_WORDS
                || (current.len() >= 3
                    && current.last().is_some_and(|last| ends_phrase(&last.word)));
            if split {
                push_whisper_line(&mut current, &mut lines, &mut run);
            }
            current.push(word);
        }
        push_whisper_line(&mut current, &mut lines, &mut run);
    }
    (lines, all_words)
}

fn push_whisper_line(
    current: &mut Vec<TimedWord>,
    lines: &mut Vec<RefLine>,
    run: &mut (String, usize),
) {
    if current.is_empty() {
        return;
    }
    let tokens: Vec<String> = current.iter().map(|word| word.word.clone()).collect();
    let key = tokens.join(" ").to_lowercase();
    if key == run.0 {
        if run.1 >= MAX_WHISPER_LINE_REPEATS {
            current.clear();
            return;
        }
        run.1 += 1;
    } else {
        *run = (key, 1);
    }
    lines.push(RefLine {
        tokens,
        start_ms: None,
    });
    current.clear();
}

fn whisper_words(segment: &WhisperSegment) -> Vec<TimedWord> {
    let mut words = Vec::new();
    let mut current: Option<(String, u64, u64)> = None;
    for token in &segment.tokens {
        let text = token.text.as_str();
        if text.trim().is_empty() || text.starts_with("[_") {
            continue;
        }
        let starts_word = current.is_none() || text.chars().next().is_some_and(char::is_whitespace);
        if starts_word {
            if let Some((word, start, end)) = current.take() {
                push_whisper_word(&mut words, word, start, end);
            }
            current = Some((
                text.trim_start().to_string(),
                token.offsets.from,
                token.offsets.to,
            ));
        } else if let Some((word, _, end)) = current.as_mut() {
            word.push_str(text);
            *end = (*end).max(token.offsets.to);
        }
    }
    if let Some((word, start, end)) = current {
        push_whisper_word(&mut words, word, start, end);
    }
    words
}

fn ends_phrase(word: &str) -> bool {
    word.trim_end()
        .chars()
        .last()
        .is_some_and(|character| matches!(character, ',' | '.' | '?' | '!' | ';'))
}

fn push_whisper_word(words: &mut Vec<TimedWord>, word: String, start_ms: u64, end_ms: u64) {
    let word = word.trim().to_string();
    if normalize_word(&word).is_empty() {
        return;
    }
    words.push(TimedWord {
        word,
        start: start_ms as f32 / 1000.0,
        end: end_ms.max(start_ms) as f32 / 1000.0,
    });
}

fn is_whisper_noise(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.starts_with('[') && trimmed.ends_with(']') {
        return true;
    }
    let lower = trimmed.to_lowercase();
    const NOISE: [&str; 7] = [
        "subtítulos creados por",
        "subtítulos realizados por",
        "subtitulado por",
        "gracias por ver",
        "amara.org",
        "suscríbete",
        "¡suscríbete",
    ];
    NOISE.iter().any(|prefix| lower.starts_with(prefix))
}

fn write_wav_16k_mono(path: &Path, samples: &[f32]) -> Result<(), String> {
    use std::io::Write;
    let data_bytes = u32::try_from(samples.len().saturating_mul(2))
        .map_err(|_| "La canción es demasiado larga para el análisis local.".to_string())?;
    let mut file = std::fs::File::create(path)
        .map_err(|error| format!("No se pudo preparar el audio para Whisper: {error}"))?;
    let mut write = |bytes: &[u8]| {
        file.write_all(bytes)
            .map_err(|error| format!("No se pudo preparar el audio para Whisper: {error}"))
    };
    write(b"RIFF")?;
    write(&(36 + data_bytes).to_le_bytes())?;
    write(b"WAVEfmt ")?;
    write(&16u32.to_le_bytes())?;
    write(&1u16.to_le_bytes())?;
    write(&1u16.to_le_bytes())?;
    write(&SAMPLE_RATE.to_le_bytes())?;
    write(&(SAMPLE_RATE * 2).to_le_bytes())?;
    write(&2u16.to_le_bytes())?;
    write(&16u16.to_le_bytes())?;
    write(b"data")?;
    write(&data_bytes.to_le_bytes())?;
    let mut pcm = Vec::with_capacity(8_000);
    for chunk in samples.chunks(4_000) {
        pcm.clear();
        for sample in chunk {
            let value = (sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
            pcm.extend_from_slice(&value.to_le_bytes());
        }
        write(&pcm)?;
    }
    Ok(())
}

/// Split the reference into lines and tokens, keeping the LRC line times when
/// the caller passed lines that correspond one-to-one with the text.
fn reference_lines(reference: &str, timed: &[LyricsLine]) -> Vec<RefLine> {
    // The parsed lines are the authority when they exist: their text and their
    // start times always stay paired. Joining the text and matching by index
    // silently dropped every time whenever the LRC ended in empty lines.
    if !timed.is_empty() {
        let lines: Vec<RefLine> = timed
            .iter()
            .filter_map(|line| {
                let tokens = tokens_of(&line.text);
                (!tokens.is_empty()).then_some(RefLine {
                    tokens,
                    start_ms: Some(line.time_ms),
                })
            })
            .collect();
        if !lines.is_empty() {
            return lines;
        }
    }
    reference
        .lines()
        .filter_map(|line| {
            let tokens = tokens_of(line);
            (!tokens.is_empty()).then_some(RefLine {
                tokens,
                start_ms: None,
            })
        })
        .collect()
}

fn tokens_of(line: &str) -> Vec<String> {
    line.split_whitespace()
        .filter(|token| !normalize_word(token).is_empty())
        .map(str::to_string)
        .collect()
}

fn normalize_word(word: &str) -> String {
    word.chars()
        .flat_map(char::to_lowercase)
        .map(fold_ascii)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn match_score(reference: &str, heard: &str) -> f32 {
    if reference == heard {
        3.0
    } else if reference.len() >= 4
        && heard.len() >= 4
        && (reference.starts_with(heard) || heard.starts_with(reference))
    {
        2.0
    } else if reference.len() >= 5 && heard.len() >= 5 && levenshtein(reference, heard) <= 1 {
        1.2
    } else {
        0.0
    }
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > 1 {
        return 99;
    }
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + usize::from(ca != cb));
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

/// Longest common-ish alignment between reference tokens and recognized words.
/// Returns one optional anchor per reference token.
fn anchor(reference: &[String], heard: &[TimedWord]) -> Vec<Option<Anchor>> {
    let n = reference.len();
    let m = heard.len();
    let mut anchors: Vec<Option<Anchor>> = (0..n).map(|_| None).collect();
    if n == 0 || m == 0 || n.saturating_mul(m) > MAX_DP_CELLS {
        return anchors;
    }
    let reference_norm: Vec<String> = reference.iter().map(|word| normalize_word(word)).collect();
    let heard_norm: Vec<String> = heard
        .iter()
        .map(|word| normalize_word(&word.word))
        .collect();
    let width = m + 1;
    let mut scores = vec![0f32; (n + 1) * width];
    let mut moves = vec![0u8; (n + 1) * width];
    for i in 1..=n {
        scores[i * width] = scores[(i - 1) * width] + GAP_SCORE;
        moves[i * width] = 1;
    }
    for j in 1..=m {
        scores[j] = scores[j - 1] + GAP_SCORE;
        moves[j] = 2;
    }
    for i in 1..=n {
        for j in 1..=m {
            let hinge = match_score(&reference_norm[i - 1], &heard_norm[j - 1]);
            let mut best = if hinge > 0.0 {
                scores[(i - 1) * width + j - 1] + hinge
            } else {
                f32::NEG_INFINITY
            };
            let mut direction = 0u8;
            let skip_reference = scores[(i - 1) * width + j] + GAP_SCORE;
            if skip_reference > best {
                best = skip_reference;
                direction = 1;
            }
            let skip_heard = scores[i * width + j - 1] + GAP_SCORE;
            if skip_heard > best {
                best = skip_heard;
                direction = 2;
            }
            scores[i * width + j] = best;
            moves[i * width + j] = direction;
        }
    }
    let (mut i, mut j) = (n, m);
    while i > 0 && j > 0 {
        match moves[i * width + j] {
            0 => {
                if match_score(&reference_norm[i - 1], &heard_norm[j - 1]) > 0.0 {
                    let word = &heard[j - 1];
                    let start_ms = (word.start.max(0.0) * 1000.0).round() as u64;
                    let end_ms = (word.end.max(word.start) * 1000.0).round() as u64;
                    anchors[i - 1] = Some(Anchor { start_ms, end_ms });
                }
                i -= 1;
                j -= 1;
            }
            1 => i -= 1,
            _ => j -= 1,
        }
    }
    anchors
}

/// Whisper sometimes gives every token in a long segment the same start time,
/// and the CTC path does it on repeated outros and dense mixes. Keep the first
/// anchor of such a run and let the renderer spread the rest between real
/// instead of stacking them all on one instant.
///
/// Unanchored words between two equal timestamps would be interpolated into a
/// zero-length span, so a run continues across skipped words: an anchor after
/// them at the same instant is just as collapsed.
fn drop_collapsed_anchors(anchors: &mut [Option<Anchor>]) {
    let mut index = 0;
    while index < anchors.len() {
        let Some(anchor) = anchors[index].as_ref() else {
            index += 1;
            continue;
        };
        let mut previous = anchor.start_ms;
        let mut last = index;
        let mut count = 1;
        let mut cursor = index + 1;
        while cursor < anchors.len() {
            match anchors[cursor].as_ref() {
                Some(next) if next.start_ms.abs_diff(previous) <= COLLAPSED_START_TOLERANCE_MS => {
                    previous = next.start_ms;
                    last = cursor;
                    count += 1;
                    cursor += 1;
                }
                Some(_) => break,
                None => cursor += 1,
            }
        }
        // Two adjacent words may share a start; with skipped words between,
        // even a second anchor at that instant squashes the whole stretch.
        if count >= 3 || (count >= 2 && last - index + 1 > count) {
            for slot in &mut anchors[index + 1..=last] {
                *slot = None;
            }
        }
        index = last + 1;
    }
}

/// Alignment can match a repeated chorus line to a later occurrence, leaving a
/// block of anchors after the lines that follow it. Drop only those
/// out-of-order anchors; a quarter second is well beyond timing jitter, and
/// keeping a backwards start only makes the renderer clamp and collapse it.
fn drop_out_of_order(anchors: &mut [Option<Anchor>]) {
    const TOLERANCE_MS: u64 = 250;
    let mut next = None;
    for index in (0..anchors.len()).rev() {
        let Some(anchor) = anchors[index].as_ref() else {
            continue;
        };
        if next.is_some_and(|next| anchor.start_ms > next + TOLERANCE_MS) {
            anchors[index] = None;
        } else {
            next = Some(anchor.start_ms);
        }
    }
    let mut previous = None;
    for slot in anchors.iter_mut() {
        let Some(anchor) = slot.as_ref() else {
            continue;
        };
        if previous.is_some_and(|previous| anchor.start_ms + TOLERANCE_MS < previous) {
            *slot = None;
        } else {
            previous = Some(anchor.start_ms);
        }
    }
}

/// Alignment sometimes matches the first word of a line against a stray word at
/// tail of the previous verse, or Whisper anchors it at the start of a long
/// instrumental. When that short first anchor sits seconds before the next word,
/// move it next to the second one so the line does not appear early.
fn retime_lead_outlier(lines: &[RefLine], anchors: &mut [Option<Anchor>]) {
    const MAX_WORD_MS: u64 = 600;
    const MIN_GAP_MS: u64 = 3_000;
    let mut index = 0;
    for line in lines {
        let count = line.tokens.len();
        let range = index..index + count;
        index += count;
        if count < 2 {
            continue;
        }
        let Some(first) = anchors[range.start].clone() else {
            continue;
        };
        let Some(next_start) = anchors[range.start + 1..range.end]
            .iter()
            .flatten()
            .next()
            .map(|anchor| anchor.start_ms)
        else {
            continue;
        };
        if first.end_ms.saturating_sub(first.start_ms) <= MAX_WORD_MS
            && first.end_ms + MIN_GAP_MS < next_start
        {
            let start = next_start.saturating_sub(MISSING_WORD_STEP_MS);
            anchors[range.start] = Some(Anchor {
                start_ms: start,
                end_ms: next_start,
            });
        }
    }
}

/// Whisper large-v3 returns near-continuous word times, so its own line breaks
/// merge phrases into ten-word blocks. wav2vec2 anchors know the real pauses: split
/// those blocks after the last anchored word before a phrase-long silence. The
/// words in between stay with the phrase that starts after the pause.
fn split_lines_at_anchor_gaps(
    lines: Vec<RefLine>,
    anchors: Vec<Option<Anchor>>,
) -> (Vec<RefLine>, Vec<Option<Anchor>>) {
    let mut out_lines = Vec::with_capacity(lines.len());
    let mut out_anchors = Vec::with_capacity(anchors.len());
    let mut start = 0;
    for line in lines {
        let count = line.tokens.len();
        let mut splits = Vec::new();
        let mut previous: Option<(usize, u64)> = None;
        for offset in 0..count {
            let Some(anchor) = anchors[start + offset].as_ref() else {
                continue;
            };
            if let Some((previous_offset, previous_end)) = previous {
                let cut = previous_offset + 1;
                let part_start = splits.last().copied().unwrap_or(0);
                if anchor.start_ms.saturating_sub(previous_end) >= LINE_SPLIT_GAP_MS
                    && cut - part_start >= MIN_SPLIT_WORDS
                {
                    splits.push(cut);
                }
            }
            previous = Some((offset, anchor.end_ms));
        }

        let mut tokens = line.tokens.into_iter();
        let mut next_split = splits.into_iter().peekable();
        let mut current_tokens = Vec::new();
        let mut current_anchors = Vec::new();
        for offset in 0..count {
            if next_split.peek() == Some(&offset) {
                next_split.next();
                out_lines.push(RefLine {
                    tokens: std::mem::take(&mut current_tokens),
                    start_ms: None,
                });
                out_anchors.append(&mut current_anchors);
            }
            current_tokens.push(tokens.next().expect("token count matches"));
            current_anchors.push(anchors[start + offset].clone());
        }
        if !current_tokens.is_empty() {
            out_lines.push(RefLine {
                tokens: current_tokens,
                start_ms: None,
            });
            out_anchors.append(&mut current_anchors);
        }
        start += count;
    }
    (out_lines, out_anchors)
}

fn coverage(anchors: &[Option<Anchor>]) -> f32 {
    if anchors.is_empty() {
        return 0.0;
    }
    anchors.iter().filter(|anchor| anchor.is_some()).count() as f32 / anchors.len() as f32
}

/// A known line start is a stronger signal than a CTC match on the mix. If a
/// line's first word landed seconds away, or a word gap inside it spans most
/// of the song, re-time that line between its LRC start and the next line.
const SYNTH_LINE_START_TOLERANCE_MS: u64 = 2_500;
const SYNTH_LINE_GAP_MS: u64 = 10_000;
const SYNTH_LINE_MAX_SPAN_MS: u64 = 10_000;
const SYNTH_LAST_LINE_MS: u64 = 4_000;

fn repair_mistimed_lines(lines: &[RefLine], anchors: &mut [Option<Anchor>]) {
    let mut at = 0;
    for (index, line) in lines.iter().enumerate() {
        let count = line.tokens.len();
        let range = at..at + count;
        at += count;
        let Some(reference) = line.start_ms else {
            continue;
        };
        let next = lines[index + 1..].iter().find_map(|line| line.start_ms);
        let first = anchors[range.clone()]
            .iter()
            .flatten()
            .next()
            .map(|anchor| anchor.start_ms);
        let last = anchors[range.clone()]
            .iter()
            .flatten()
            .last()
            .map(|anchor| anchor.end_ms);
        let mut gap = 0;
        let mut previous_end = None;
        for anchor in anchors[range.clone()].iter().flatten() {
            if let Some(previous_end) = previous_end {
                gap = gap.max(anchor.start_ms.saturating_sub(previous_end));
            }
            previous_end = Some(anchor.end_ms);
        }
        let bad_start =
            first.is_none_or(|actual| actual.abs_diff(reference) > SYNTH_LINE_START_TOLERANCE_MS);
        let bad_end = last.is_some_and(|end| next.is_some_and(|next| end > next + 1_000));
        if bad_start || bad_end || gap > SYNTH_LINE_GAP_MS {
            synthesize_line(&line.tokens, reference, next, &mut anchors[range]);
        }
    }
}

fn synthesize_line(
    tokens: &[String],
    start_ms: u64,
    next_ms: Option<u64>,
    anchors: &mut [Option<Anchor>],
) {
    if tokens.is_empty() {
        return;
    }
    let end_ms = next_ms
        .filter(|next| *next > start_ms + 300)
        .map(|next| next.min(start_ms + SYNTH_LINE_MAX_SPAN_MS))
        .unwrap_or(start_ms + SYNTH_LAST_LINE_MS);
    let span = end_ms.saturating_sub(start_ms);
    let weights: Vec<u64> = tokens
        .iter()
        .map(|token| token.chars().count() as u64 + 1)
        .collect();
    let total: u64 = weights.iter().sum();
    let mut cumulative = 0;
    for (slot, weight) in anchors.iter_mut().zip(weights) {
        let before = cumulative;
        cumulative += weight;
        let start = start_ms + span * before / total;
        let end = (start_ms + span * cumulative / total).max(start + 1);
        *slot = Some(Anchor {
            start_ms: start,
            end_ms: end,
        });
    }
}

/// Whether an existing lyric still needs the stem + Whisper pass. That pass
/// exists for lines the CTC model lost on the mix; on a clean pass it would
/// re-decode, separate and recognize an already well-timed song.
fn needs_full_reference_pass(quality: f32, hole: bool) -> bool {
    quality < REFERENCE_FULL_COVERAGE || hole
}

/// A gap this long inside one lyric line cannot be sung contiguously; the
/// model jumped to another part of the song. Instrumental breaks between lines
/// are excluded by the line-starts check below.
const INLINE_HOLE_MS: u64 = 10_000;

/// Whether the mix pass needs the stem + Whisper retry: low coverage or a hole
/// — either a skipped whole line or an implausible gap inside one line. A
/// timed reference skips this pass: its line times are trusted and bad lines
/// are re-timed synthetically instead of separating the whole song.
fn has_alignment_hole(anchors: &[Option<Anchor>], lines: &[RefLine]) -> bool {
    let mut line_starts = Vec::with_capacity(lines.len());
    let mut at = 0;
    for line in lines {
        line_starts.push(at);
        at += line.tokens.len();
    }
    let Some(mut previous) = anchors.iter().position(Option::is_some) else {
        return false;
    };
    for index in previous + 1..anchors.len() {
        let Some(anchor) = anchors[index].as_ref() else {
            continue;
        };
        let previous_end = anchors[previous]
            .as_ref()
            .expect("previous points at an anchor")
            .end_ms;
        // A line start at `index` is a boundary too: the gap is between lines,
        // not inside one. The old `< index` turned instrumental breaks into holes.
        let spans_line = line_starts
            .iter()
            .any(|&start| start > previous && start <= index);
        let gap = anchor.start_ms.saturating_sub(previous_end);
        if !spans_line && gap > INLINE_HOLE_MS {
            return true;
        }
        // An instrumental break between two fully anchored lines is not a hole.
        let missing = anchors[previous + 1..index].iter().any(Option::is_none);
        if missing && spans_line && gap > REPAIR_HOLE_MS {
            return true;
        }
        previous = index;
    }
    false
}

/// A line-start disagreement this large means one model lost the line — a
/// quiet opening or a repeated outro — not a small timing difference.
const WHISPER_LINE_GAP_MS: u64 = 2_000;

/// Replace a line's anchors with Whisper's when the models disagree on where
/// it starts (or the CTC aligner missed it), as long as the order holds.
fn trust_whisper_line_starts(
    lines: &[RefLine],
    anchors: &mut [Option<Anchor>],
    whispered: &[Option<Anchor>],
) {
    let mut first = 0;
    let mut previous_start = None;
    for line in lines {
        let end = first + line.tokens.len();
        let ctc_start = anchors[first..end]
            .iter()
            .flatten()
            .map(|anchor| anchor.start_ms)
            .min();
        let whisper_start = whispered[first..end]
            .iter()
            .flatten()
            .map(|anchor| anchor.start_ms)
            .min();
        if let Some(whisper_start) = whisper_start {
            let lost = match ctc_start {
                None => true,
                Some(ctc_start) => ctc_start.abs_diff(whisper_start) >= WHISPER_LINE_GAP_MS,
            };
            let ordered = previous_start.map_or(true, |start| whisper_start > start);
            if lost && ordered {
                for index in first..end {
                    if whispered[index].is_some() {
                        anchors[index] = whispered[index].clone();
                    }
                }
                previous_start = Some(whisper_start);
                first = end;
                continue;
            }
        }
        if let Some(start) = ctc_start {
            previous_start = Some(start);
        }
        first = end;
    }
}

fn merge_anchors(primary: &mut [Option<Anchor>], secondary: Vec<Option<Anchor>>) {
    for (slot, candidate) in primary.iter_mut().zip(secondary) {
        if slot.is_none() {
            *slot = candidate;
        }
    }
}

fn render_anchored_lrc(lines: &[RefLine], anchors: &[Option<Anchor>]) -> Result<String, String> {
    let mut tokens = Vec::new();
    let mut token_counts = Vec::with_capacity(lines.len());
    let mut line_starts = Vec::with_capacity(lines.len());
    for line in lines {
        line_starts.push(tokens.len());
        token_counts.push(line.tokens.len());
        tokens.extend(line.tokens.iter().cloned());
    }
    if tokens.len() != anchors.len() {
        return Err("La alineación no coincide con la letra.".to_string());
    }
    if anchors.iter().all(Option::is_none) {
        return Err("Ninguna palabra de la letra coincidió con el audio.".to_string());
    }

    let n = tokens.len();
    let mut starts = vec![None; n];
    let mut ends = vec![None; n];
    for (index, anchor) in anchors.iter().enumerate() {
        if let Some(anchor) = anchor {
            starts[index] = Some(anchor.start_ms);
            ends[index] = Some(anchor.end_ms);
        }
    }
    let anchored: Vec<usize> = (0..n).filter(|&index| starts[index].is_some()).collect();
    let first = *anchored.first().expect("checked above");
    for index in (0..first).rev() {
        starts[index] = Some(
            starts[first]
                .unwrap()
                .saturating_sub(MISSING_WORD_STEP_MS * (first - index) as u64),
        );
        ends[index] = Some(starts[index].unwrap() + MISSING_WORD_STEP_MS);
    }
    let last = *anchored.last().expect("checked above");
    for index in last + 1..n {
        starts[index] = Some(ends[last].unwrap() + MISSING_WORD_STEP_MS * (index - last) as u64);
        ends[index] = Some(starts[index].unwrap() + MISSING_WORD_STEP_MS);
    }
    for pair in anchored.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let missing = b - a - 1;
        if missing == 0 {
            continue;
        }
        // A zero-length anchor still needs one step of room, or the first
        // interpolated word lands on the very same instant.
        let anchor_end = if ends[a].unwrap() <= starts[a].unwrap() {
            starts[a].unwrap() + MISSING_WORD_STEP_MS
        } else {
            ends[a].unwrap()
        };
        let span = starts[b].unwrap().saturating_sub(anchor_end);
        let needed = MISSING_WORD_STEP_MS * missing as u64;
        // A whole skipped line must not be crammed at 320 ms per word: that
        // stalls on one lyric and then jumps two lines. Let those words use the
        // real gap, leaving a small margin around the neighbouring anchors.
        let spans_line = (a + 1..b).any(|index| line_starts.contains(&index));
        let margin = (span / 8).clamp(150, 600);
        let (from, to) = if spans_line && span > margin * 2 && span - margin * 2 >= needed {
            (anchor_end + margin, starts[b].unwrap() - margin)
        } else if span >= needed {
            (anchor_end, anchor_end + needed)
        } else {
            // Too little room for one step per word (bad anchor pair): borrow
            // the previous word's tail so the next anchor keeps its real time.
            let from = starts[b].unwrap().saturating_sub(needed).max(anchor_end);
            (from, from + needed)
        };
        let available = to.saturating_sub(from);
        let weights: Vec<u64> = (a + 1..b)
            .map(|index| tokens[index].chars().count() as u64 + 1)
            .collect();
        let total: u64 = weights.iter().sum();
        let mut cumulative = 0;
        for (index, weight) in (a + 1..b).zip(weights) {
            let before = cumulative;
            cumulative += weight;
            starts[index] = Some(from + available * before / total);
            ends[index] = Some(from + available * cumulative / total);
        }
    }
    for index in 1..n {
        if starts[index] < starts[index - 1] {
            // Equalizing would stack the words on one instant; step forward
            // instead so a bad anchor only delays its word, not the phrase.
            starts[index] = Some(starts[index - 1].unwrap() + MISSING_WORD_STEP_MS);
        }
    }
    for index in 0..n.saturating_sub(1) {
        if ends[index].unwrap() > starts[index + 1].unwrap() {
            ends[index] = Some(starts[index + 1].unwrap());
        }
        if ends[index].unwrap() <= starts[index].unwrap() {
            ends[index] = Some(
                (starts[index].unwrap() + MISSING_WORD_STEP_MS).min(starts[index + 1].unwrap()),
            );
        }
    }
    if ends[n - 1].unwrap() <= starts[n - 1].unwrap() {
        ends[n - 1] = Some(starts[n - 1].unwrap() + MISSING_WORD_STEP_MS);
    }

    let mut out = Vec::with_capacity(lines.len());
    let mut index = 0;
    for (line, count) in lines.iter().zip(token_counts) {
        if count == 0 {
            continue;
        }
        let mut rendered = format!("[{}]", lrc_time(starts[index].unwrap()));
        for offset in 0..count {
            let current = index + offset;
            if offset > 0 {
                rendered.push(' ');
            }
            rendered.push_str(&format!(
                "<{}>{}<{}>",
                lrc_time(starts[current].unwrap()),
                line.tokens[offset],
                lrc_time(ends[current].unwrap())
            ));
        }
        out.push(rendered);
        index += count;
    }
    Ok(out.join("\n") + "\n")
}

fn lrc_time(ms: u64) -> String {
    let centis = (ms + 5) / 10;
    format!(
        "{:02}:{:02}.{:02}",
        centis / 6000,
        (centis / 100) % 60,
        centis % 100
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn well_anchored_reference_skips_the_full_pass() {
        assert!(!needs_full_reference_pass(1.0, false));
        assert!(!needs_full_reference_pass(REFERENCE_FULL_COVERAGE, false));
        assert!(needs_full_reference_pass(0.79, false));
        assert!(needs_full_reference_pass(1.0, true));
    }

    #[test]
    fn instrumental_gap_is_not_a_missing_line() {
        let lines = reference_lines("uno dos\ntres cuatro\ncinco seis", &[]);
        let at = |start: u64| {
            Some(Anchor {
                start_ms: start,
                end_ms: start + 300,
            })
        };
        let mut anchors = vec![
            at(10_000),
            at(10_300),
            at(12_000),
            at(12_300),
            at(30_000),
            at(30_300),
        ];
        // The 18 s break is an instrumental; every word around it was timed.
        assert!(!has_alignment_hole(&anchors, &lines));
        // The middle line has no anchors at all: that is a real hole.
        anchors[2] = None;
        anchors[3] = None;
        assert!(has_alignment_hole(&anchors, &lines));
    }

    #[test]
    fn long_gap_inside_a_line_needs_the_full_pass() {
        let lines = vec![RefLine {
            tokens: vec![
                "uno".to_string(),
                "dos".to_string(),
                "tres".to_string(),
                "cuatro".to_string(),
            ],
            start_ms: None,
        }];
        let at = |start: u64| {
            Some(Anchor {
                start_ms: start,
                end_ms: start + 300,
            })
        };
        assert!(has_alignment_hole(
            &[at(10_000), at(10_300), at(30_000), at(30_300)],
            &lines
        ));
    }

    #[test]
    fn timed_lines_keep_their_starts_even_with_empty_entries() {
        let timed = vec![
            LyricsLine {
                time_ms: 10_000,
                text: "uno dos".to_string(),
                words: Vec::new(),
            },
            LyricsLine {
                time_ms: 12_000,
                text: String::new(),
                words: Vec::new(),
            },
            LyricsLine {
                time_ms: 15_000,
                text: "tres".to_string(),
                words: Vec::new(),
            },
        ];
        let lines = reference_lines("uno dos\ntres", &timed);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].start_ms, Some(10_000));
        assert_eq!(lines[1].start_ms, Some(15_000));
    }

    #[test]
    fn mistimed_line_is_retimed_from_the_reference() {
        let lines = vec![RefLine {
            tokens: vec!["uno".to_string(), "dos".to_string()],
            start_ms: Some(10_000),
        }];
        let at = |start: u64| {
            Some(Anchor {
                start_ms: start,
                end_ms: start + 300,
            })
        };
        let mut anchors = vec![at(30_000), at(30_300)];
        repair_mistimed_lines(&lines, &mut anchors);
        assert_eq!(anchors[0].as_ref().unwrap().start_ms, 10_000);
        assert!(anchors[1].as_ref().unwrap().end_ms <= 14_000);
    }

    fn heard(words: &[(&str, f32, f32)]) -> Vec<TimedWord> {
        words
            .iter()
            .map(|(word, start, end)| TimedWord {
                word: word.to_string(),
                start: *start,
                end: *end,
            })
            .collect()
    }

    fn render(lines: &[RefLine], heard: &[TimedWord]) -> Result<String, String> {
        let tokens: Vec<String> = lines
            .iter()
            .flat_map(|line| line.tokens.iter().cloned())
            .collect();
        render_anchored_lrc(lines, &anchor(&tokens, heard))
    }

    #[test]
    fn whisper_moves_lines_only_when_the_gap_is_large_and_ordered() {
        let lines = reference_lines("uno dos\ntres cuatro\ncinco seis", &[]);
        let anchored = |start: u64| Anchor {
            start_ms: start,
            end_ms: start + 300,
        };
        let mut anchors = vec![
            Some(anchored(10_000)),
            Some(anchored(10_300)),
            Some(anchored(20_000)),
            Some(anchored(20_300)),
            Some(anchored(30_000)),
            Some(anchored(30_300)),
        ];
        let whispered = vec![
            Some(anchored(12_500)),
            Some(anchored(12_800)),
            Some(anchored(16_000)),
            Some(anchored(16_500)),
            Some(anchored(30_700)),
            Some(anchored(31_000)),
        ];
        trust_whisper_line_starts(&lines, &mut anchors, &whispered);
        // Whisper later: move the line.
        assert_eq!(anchors[0].as_ref().unwrap().start_ms, 12_500);
        // Whisper earlier: move the line.
        assert_eq!(anchors[2].as_ref().unwrap().start_ms, 16_000);
        // Small disagreement: keep the CTC timing.
        assert_eq!(anchors[4].as_ref().unwrap().start_ms, 30_000);
    }

    #[test]
    fn anchors_words_and_interpolates_the_rest() {
        let lines = reference_lines("uno dos tres cuatro", &[]);
        let lrc = render(
            &lines,
            &heard(&[("uno", 1.0, 1.3), ("tres", 2.2, 2.5), ("cuatro", 3.0, 3.4)]),
        )
        .unwrap();
        assert!(lrc.contains("<00:01.00>uno<00:01.30> <00:01.30>dos<00:01.62>"));
        assert!(lrc.contains("<00:02.20>tres<00:02.50>"));
        assert!(lrc.contains("<00:03.00>cuatro<00:03.40>"));
    }

    #[test]
    fn skipped_lines_spread_over_the_gap_instead_of_bunching() {
        let lines = reference_lines("uno dos\ntres cuatro\ncinco seis", &[]);
        let lrc = render(
            &lines,
            &heard(&[
                ("uno", 1.0, 1.3),
                ("cinco", 10.0, 10.3),
                ("seis", 11.0, 11.4),
            ]),
        )
        .unwrap();
        // "dos" keeps the short interpolation (same line), but "tres" and
        // "cuatro" open a skipped line and use the room until the next anchor.
        assert!(lrc.contains("<00:01.90>dos<00:03.78>"));
        assert!(lrc.contains("<00:03.78>tres<00:06.12>"));
        assert!(lrc.contains("<00:06.12>cuatro<00:09.40>"));
        assert!(lrc.contains("[00:10.00]<00:10.00>cinco<00:10.30>"));
    }

    #[test]
    fn detects_a_skipped_line_but_not_a_missing_word() {
        let lines = reference_lines("uno dos\ntres cuatro\ncinco seis", &[]);
        let anchored = |start_ms, end_ms| Some(Anchor { start_ms, end_ms });
        let skipped = vec![
            anchored(1_000, 1_300),
            None,
            None,
            None,
            anchored(10_000, 10_300),
            anchored(11_000, 11_400),
        ];
        assert!(has_alignment_hole(&skipped, &lines));

        let inside_line = vec![
            anchored(1_000, 1_300),
            None,
            anchored(2_000, 2_100),
            anchored(3_000, 3_100),
            anchored(4_000, 4_100),
            anchored(5_000, 5_100),
        ];
        assert!(!has_alignment_hole(&inside_line, &lines));
    }

    #[test]
    fn every_word_carries_its_own_start_and_end() {
        let lines = reference_lines("hola mundo", &[]);
        let lrc = render(&lines, &heard(&[("hola", 1.0, 2.5), ("mundo", 2.6, 3.0)])).unwrap();
        assert!(lrc.contains("<00:01.00>hola<00:02.50>"));
        assert!(lrc.contains("<00:02.60>mundo<00:03.00>"));
    }

    #[test]
    fn rejects_unrelated_words() {
        let lines = reference_lines("uno dos tres", &[]);
        assert!(render(&lines, &heard(&[("zzz", 1.0, 1.2)])).is_err());
    }

    #[test]
    fn whisper_model_labels_name_the_family_and_quantization() {
        assert_eq!(model_label(WHISPER_MODEL_FILE), "Large v3 Turbo · q8_0");
        assert_eq!(model_label(MEDIUM_MODEL_FILE), "Large v3 · f16");
        assert_eq!(model_label("ggml-medium-q5_0.bin"), "Medium · q5_0");
        assert_eq!(model_label("ggml-small.bin"), "Small · f16");
    }

    #[test]
    fn heavy_models_are_refused_without_a_cuda_card() {
        let cpu_only = HardwareInfo {
            ram_bytes: 16 * 1024 * 1024 * 1024,
            ..HardwareInfo::default()
        };
        assert!(
            model_block_reason(WHISPER_MODEL_FILE, WHISPER_MODELS[0].bytes, &cpu_only).is_none(),
            "q8 turbo still runs on CPU"
        );
        assert!(
            model_block_reason(MEDIUM_MODEL_FILE, WHISPER_MODELS[1].bytes, &cpu_only).is_some(),
            "large-v3 without turbo needs the CUDA card"
        );

        let cuda_4g = HardwareInfo {
            discrete: Some(GpuInfo {
                name: "RTX".to_string(),
                vram_bytes: 4 * 1024 * 1024 * 1024,
                cuda: true,
            }),
            ram_bytes: 16 * 1024 * 1024 * 1024,
            ..HardwareInfo::default()
        };
        assert!(
            model_block_reason("ggml-large-v3-turbo-q8_0.bin", 1_200_000_000, &cuda_4g).is_none()
        );
        assert!(
            model_block_reason(MEDIUM_MODEL_FILE, WHISPER_MODELS[1].bytes, &cuda_4g).is_some(),
            "large-v3 f16 needs 5 GB of VRAM"
        );

        let cuda_6g = HardwareInfo {
            discrete: Some(GpuInfo {
                name: "RTX".to_string(),
                vram_bytes: 6 * 1024 * 1024 * 1024,
                cuda: true,
            }),
            ram_bytes: 16 * 1024 * 1024 * 1024,
            ..HardwareInfo::default()
        };
        assert!(model_block_reason(MEDIUM_MODEL_FILE, WHISPER_MODELS[1].bytes, &cuda_6g).is_none());
    }

    #[test]
    fn models_bigger_than_half_the_ram_are_refused() {
        let small_ram = HardwareInfo {
            ram_bytes: 1024 * 1024 * 1024,
            ..HardwareInfo::default()
        };
        let reason = model_block_reason(WHISPER_MODEL_FILE, WHISPER_MODELS[0].bytes, &small_ram);
        assert!(reason.is_some_and(|reason| reason.contains("RAM")));
    }

    #[test]
    fn repair_pass_fills_only_missing_words() {
        let tokens = vec!["uno".to_string(), "dos".to_string(), "tres".to_string()];
        let mut primary = anchor(&tokens, &heard(&[("uno", 1.0, 1.2), ("tres", 3.0, 3.2)]));
        let secondary = anchor(&tokens, &heard(&[("uno", 9.0, 9.2), ("dos", 2.0, 2.2)]));
        merge_anchors(&mut primary, secondary);
        assert_eq!(primary[0].as_ref().unwrap().start_ms, 1000);
        assert_eq!(primary[1].as_ref().unwrap().start_ms, 2000);
        assert_eq!(primary[2].as_ref().unwrap().start_ms, 3000);
        assert!((coverage(&primary) - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn out_of_order_anchors_are_dropped() {
        let mut anchors = vec![
            Some(Anchor {
                start_ms: 149_660,
                end_ms: 150_000,
            }),
            Some(Anchor {
                start_ms: 12_000,
                end_ms: 12_500,
            }),
            None,
        ];
        drop_out_of_order(&mut anchors);
        assert!(anchors[0].is_none());
        assert!(anchors[1].is_some());
    }

    #[test]
    fn ordered_anchors_survive() {
        let mut anchors = vec![
            Some(Anchor {
                start_ms: 10_710,
                end_ms: 11_030,
            }),
            Some(Anchor {
                start_ms: 11_030,
                end_ms: 11_670,
            }),
            Some(Anchor {
                start_ms: 11_670,
                end_ms: 12_360,
            }),
        ];
        drop_out_of_order(&mut anchors);
        assert!(anchors.iter().all(Option::is_some));
    }

    #[test]
    fn short_leading_word_moves_next_to_the_rest_of_its_line() {
        let lines = vec![RefLine {
            tokens: ["Welcome", "to", "this", "fucking", "beach"]
                .map(str::to_string)
                .to_vec(),
            start_ms: None,
        }];
        let mut anchors = vec![
            Some(Anchor {
                start_ms: 151_080,
                end_ms: 151_400,
            }),
            Some(Anchor {
                start_ms: 172_980,
                end_ms: 173_070,
            }),
            Some(Anchor {
                start_ms: 173_070,
                end_ms: 173_250,
            }),
            Some(Anchor {
                start_ms: 173_280,
                end_ms: 173_830,
            }),
            Some(Anchor {
                start_ms: 173_830,
                end_ms: 174_240,
            }),
        ];
        retime_lead_outlier(&lines, &mut anchors);
        let first = anchors[0].as_ref().unwrap();
        assert_eq!(first.start_ms, 172_660);
        assert_eq!(first.end_ms, 172_980);
    }

    #[test]
    fn whisper_language_forces_spanish_only_when_unconfident() {
        assert_eq!(
            whisper_language("auto-detected language: en (p = 0.436699)"),
            "es"
        );
        assert_eq!(
            whisper_language("auto-detected language: en (p = 0.901000)"),
            "en"
        );
        assert_eq!(
            whisper_language("auto-detected language: es (p = 0.905351)"),
            "es"
        );
        assert_eq!(whisper_language("no detection line"), "es");
    }

    #[test]
    fn whisper_words_join_subword_tokens_and_keep_punctuation() {
        let json: WhisperJson = serde_json::from_str(
            r#"{"transcription":[{"text":" Hola mundo, baby","tokens":[
                {"text":"[_BEG_]","offsets":{"from":0,"to":0}},
                {"text":" Hola","offsets":{"from":1000,"to":1200}},
                {"text":" mundo","offsets":{"from":1300,"to":1500}},
                {"text":",","offsets":{"from":1500,"to":1500}},
                {"text":" ba","offsets":{"from":1600,"to":1700}},
                {"text":"by","offsets":{"from":1700,"to":1900}}
            ]}]}"#,
        )
        .unwrap();
        let (lines, words) = whisper_lines(json);
        assert_eq!(
            words
                .iter()
                .map(|word| word.word.as_str())
                .collect::<Vec<_>>(),
            vec!["Hola", "mundo,", "baby"]
        );
        assert!((words[2].start - 1.6).abs() < 1e-4);
        assert!((words[2].end - 1.9).abs() < 1e-4);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].tokens, vec!["Hola", "mundo,", "baby"]);
    }

    #[test]
    fn whisper_keeps_real_repeats_but_caps_loops_inside_one_segment() {
        assert!(is_whisper_noise("[Música]"));
        assert!(is_whisper_noise("Subtítulos creados por la Iglesia"));
        assert!(!is_whisper_noise("Bacalao Beach"));

        let mut lines = Vec::new();
        let mut run = (String::new(), 0usize);
        for second in 1..=MAX_WHISPER_LINE_REPEATS + 4 {
            let start = second as f32;
            let mut current = heard(&[
                ("misma", start, start + 0.2),
                ("frase", start + 0.2, start + 0.4),
            ]);
            push_whisper_line(&mut current, &mut lines, &mut run);
        }
        assert_eq!(lines.len(), MAX_WHISPER_LINE_REPEATS);

        let mut current = heard(&[("otra", 20.0, 20.2), ("frase", 20.2, 20.4)]);
        push_whisper_line(&mut current, &mut lines, &mut run);
        assert_eq!(lines.len(), MAX_WHISPER_LINE_REPEATS + 1);
    }

    #[test]
    fn whisper_wav_header_is_pcm_16k_mono() {
        let path = std::env::temp_dir().join(format!("ciacco-wav-{}.wav", std::process::id()));
        write_wav_16k_mono(&path, &[0.0, 0.5, -0.5]).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(u16::from_le_bytes([bytes[20], bytes[21]]), 1);
        assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), 1);
        assert_eq!(
            u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]),
            SAMPLE_RATE
        );
        assert_eq!(bytes.len(), 44 + 6);
    }

    #[test]
    fn collapsed_whisper_runs_keep_only_their_first_anchor() {
        let mut anchors = vec![
            Some(Anchor {
                start_ms: 1_000,
                end_ms: 1_100,
            }),
            Some(Anchor {
                start_ms: 1_000,
                end_ms: 1_100,
            }),
            Some(Anchor {
                start_ms: 1_000,
                end_ms: 1_100,
            }),
            Some(Anchor {
                start_ms: 2_000,
                end_ms: 2_100,
            }),
            None,
            Some(Anchor {
                start_ms: 3_000,
                end_ms: 3_100,
            }),
            Some(Anchor {
                start_ms: 3_000,
                end_ms: 3_100,
            }),
        ];
        drop_collapsed_anchors(&mut anchors);
        assert!(anchors[0].is_some());
        assert!(anchors[1].is_none());
        assert!(anchors[2].is_none());
        assert!(anchors[3].is_some());
        assert!(anchors[5].is_some());
        assert!(anchors[6].is_some());
    }

    #[test]
    fn collapsed_runs_tolerate_near_identical_starts() {
        let mut anchors = vec![
            Some(Anchor {
                start_ms: 1_000,
                end_ms: 1_100,
            }),
            Some(Anchor {
                start_ms: 1_010,
                end_ms: 1_110,
            }),
            Some(Anchor {
                start_ms: 1_020,
                end_ms: 1_120,
            }),
            Some(Anchor {
                start_ms: 2_000,
                end_ms: 2_100,
            }),
        ];
        drop_collapsed_anchors(&mut anchors);
        assert!(anchors[0].is_some());
        assert!(anchors[1].is_none());
        assert!(anchors[2].is_none());
        assert!(anchors[3].is_some());
    }

    #[test]
    fn backward_anchor_steps_forward_instead_of_stacking() {
        let lines = reference_lines("uno dos tres", &[]);
        let lrc = render(
            &lines,
            &heard(&[("uno", 2.0, 2.2), ("dos", 1.0, 1.2), ("tres", 1.4, 1.6)]),
        )
        .unwrap();
        assert!(lrc.contains("<00:02.00>uno<00:02.20> <00:02.32>dos<00:02.64> <00:02.64>tres"));
    }

    #[test]
    fn collapsed_run_across_skipped_words_keeps_only_its_first_anchor() {
        let mut anchors = vec![
            Some(Anchor {
                start_ms: 1_000,
                end_ms: 1_100,
            }),
            None,
            Some(Anchor {
                start_ms: 1_000,
                end_ms: 1_100,
            }),
            None,
            Some(Anchor {
                start_ms: 1_000,
                end_ms: 1_100,
            }),
            Some(Anchor {
                start_ms: 2_000,
                end_ms: 2_100,
            }),
        ];
        drop_collapsed_anchors(&mut anchors);
        assert!(anchors[0].is_some());
        assert!(anchors[2].is_none());
        assert!(anchors[4].is_none());
        assert!(anchors[5].is_some());
    }

    /// Real model + real audio, opt-in: downloads the runtime and model on first run.
    #[tokio::test]
    #[ignore = "downloads the wav2vec2 model and ONNX Runtime (~378 MB)"]
    async fn aligns_a_real_track_end_to_end() {
        let audio = std::env::var("CIACCO_ALIGN_AUDIO").expect("CIACCO_ALIGN_AUDIO");
        let reference_path = std::env::var("CIACCO_ALIGN_REF").expect("CIACCO_ALIGN_REF");
        let reference = std::fs::read_to_string(reference_path).expect("read reference lyrics");
        let timed = crate::integrations::lyrics::parse_lrc(&reference);
        let root = std::env::temp_dir().join(format!("ciacco-align-e2e-{}", std::process::id()));
        let runtime = ensure_runtime(&root).await.expect("runtime");
        let track = Track {
            path: audio,
            ..Track::default()
        };
        let output = align_track(
            &track,
            &reference,
            &timed,
            &runtime,
            None,
            "",
            LocalSyncPlan::Lite,
            true,
        )
        .expect("alignment");
        assert!(output.lrc.lines().count() > 10 && output.lrc.contains('<'));
        assert!(output.quality.is_some_and(|quality| quality > 0.0));
        println!("coverage: {:.3}", output.quality.unwrap_or_default());
        println!("{}", &output.lrc[..output.lrc.len().min(800)]);
        if std::env::var_os("CIACCO_WAV2VEC2_HOME").is_none() {
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    /// Basic plan creates lyrics with no reference. Uses the same opt-in audio.
    #[tokio::test]
    #[ignore = "downloads the wav2vec2 model, ONNX Runtime and Whisper (~1.3 GB)"]
    async fn creates_lyrics_from_audio_end_to_end() {
        let audio = std::env::var("CIACCO_ALIGN_AUDIO").expect("CIACCO_ALIGN_AUDIO");
        let root = std::env::temp_dir().join(format!("ciacco-align-basic-{}", std::process::id()));
        let runtime = ensure_runtime(&root).await.expect("runtime");
        let whisper = ensure_whisper(&root, LocalSyncPlan::Basic, "")
            .await
            .expect("whisper");
        let track = Track {
            path: audio,
            ..Track::default()
        };
        let output = align_track(
            &track,
            "",
            &[],
            &runtime,
            Some(&whisper),
            WHISPER_MODEL_FILE,
            LocalSyncPlan::Basic,
            true,
        )
        .expect("created lyrics");
        assert!(output.created_lyrics);
        assert!(output.lrc.lines().count() > 5 && output.lrc.contains('<'));
        println!("{}", output.lrc);
        if std::env::var_os("CIACCO_WAV2VEC2_HOME").is_none()
            && std::env::var_os("CIACCO_WHISPER_HOME").is_none()
        {
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn splits_created_lines_at_anchor_pauses() {
        let line = RefLine {
            tokens: ["a", "b", "c", "d", "e", "f"]
                .iter()
                .map(|token| token.to_string())
                .collect(),
            start_ms: None,
        };
        let anchor = |start_ms, end_ms| Some(Anchor { start_ms, end_ms });
        let anchors = vec![
            anchor(0, 300),
            anchor(300, 600),
            anchor(600, 900),
            anchor(2_500, 2_800),
            anchor(2_800, 3_100),
            anchor(3_100, 3_400),
        ];
        let (lines, anchors) = split_lines_at_anchor_gaps(vec![line], anchors);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].tokens.len(), 3);
        assert_eq!(lines[1].tokens.len(), 3);
        assert_eq!(anchors.len(), 6);
    }

    #[test]
    fn splits_before_unanchored_words_after_a_pause() {
        let line = RefLine {
            tokens: ["a", "b", "c", "d", "e", "f", "g"]
                .iter()
                .map(|token| token.to_string())
                .collect(),
            start_ms: None,
        };
        let anchor = |start_ms, end_ms| Some(Anchor { start_ms, end_ms });
        let anchors = vec![
            anchor(0, 300),
            anchor(300, 600),
            anchor(600, 900),
            None,
            None,
            anchor(3_500, 3_800),
            anchor(3_800, 4_100),
        ];
        let (lines, anchors) = split_lines_at_anchor_gaps(vec![line], anchors);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].tokens, vec!["a", "b", "c"]);
        assert_eq!(lines[1].tokens, vec!["d", "e", "f", "g"]);
        assert_eq!(anchors.len(), 7);
    }

    #[test]
    fn splits_before_a_short_phrase_after_a_pause() {
        let line = RefLine {
            tokens: ["a", "b", "c", "d", "e"]
                .iter()
                .map(|token| token.to_string())
                .collect(),
            start_ms: None,
        };
        let anchor = |start_ms, end_ms| Some(Anchor { start_ms, end_ms });
        let anchors = vec![
            anchor(0, 300),
            anchor(300, 600),
            anchor(600, 900),
            anchor(3_000, 3_300),
            anchor(3_300, 3_600),
        ];
        let (lines, anchors) = split_lines_at_anchor_gaps(vec![line], anchors);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].tokens, vec!["a", "b", "c"]);
        assert_eq!(lines[1].tokens, vec!["d", "e"]);
        assert_eq!(anchors.len(), 5);
    }

    #[test]
    fn detects_only_degenerate_repetition_as_a_loop() {
        let transcript = |texts: &[&str]| WhisperJson {
            transcription: texts
                .iter()
                .map(|text| WhisperSegment {
                    text: (*text).to_string(),
                    tokens: Vec::new(),
                })
                .collect(),
        };
        assert!(whisper_transcript_loops(&transcript(&[
            "¡Bienvenido a Surfing Beach!",
            "¡Bienvenido a Surfing Beach!",
            "¡Bienvenido a Surfing Beach!",
            "¡Bienvenido a Surfing Beach!",
        ])));
        assert!(!whisper_transcript_loops(&transcript(&[
            "Como de largas son tus noches",
            "Tu luna no quiere saber nada",
            "Como de largas son tus noches",
            "Las cicatrices que dejaste",
        ])));
    }
}
