//! The downloadable components as fixed data: URL, size and SHA-256 are pinned in the code. The app
//! downloads (after the user confirms), verifies the full hash and extracts zips; the core only says
//! where things go and whether they are there.

use std::path::{Path, PathBuf};

use crate::error::Result;
use crate::util::dir_size;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComponentKind {
    /// `whisper-server.exe` and its libraries.
    Engine,
    /// A whisper ggml model.
    Model,
    /// `llama-server.exe` and its libraries.
    TranslationEngine,
    /// A GGUF chat model for the translation.
    TranslationModel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Component {
    pub id: &'static str,
    pub kind: ComponentKind,
    /// Name of the downloaded file.
    pub file_name: &'static str,
    pub url: &'static str,
    /// Size in bytes; [`UNPINNED_SIZE`] until pinned.
    pub size: u64,
    /// Lowercase SHA-256 hex; [`UNPINNED_SHA256`] until pinned.
    pub sha256: &'static str,
    /// The download is a zip to extract into the install folder.
    pub zip: bool,
    /// Folder under the models root.
    pub subdir: &'static str,
    /// For zips: a file of the extracted tree that shows it is installed.
    pub marker: Option<&'static str>,
}

/// Placeholder for the size of an entry that is not pinned yet.
pub const UNPINNED_SIZE: u64 = 0;
/// Placeholder for the hash of an entry that is not pinned yet.
pub const UNPINNED_SHA256: &str = "";

// Hugging Face revisions: ggerganov/whisper.cpp 5359861c...,
// tencent/Hy-MT3-1.8B-GGUF 02969629..., tencent/Hy-MT3-7B-GGUF 4447cb3f... (from the HF API, 2026-12-18).
// llama.cpp is release b13435.

pub const WHISPER_RUNTIME: Component = Component {
    id: "whisper-runtime",
    kind: ComponentKind::Engine,
    file_name: "whisper-runtime-x64.zip",
    url: "https://github.com/Franz-89/lanterna-player/releases/download/whisper-runtime-2/whisper-runtime-x64.zip",
    size: 19_503_782,
    sha256: "87f69051853e551714ad0be337e51771cc9d19aa1fdefe856117f7a505f6e2bd",
    zip: true,
    subdir: "whisper-runtime",
    marker: Some("whisper-server.exe"),
};

pub const WHISPER_TURBO: Component = Component {
    id: "whisper-large-v3-turbo-q5_0",
    kind: ComponentKind::Model,
    file_name: "ggml-large-v3-turbo-q5_0.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin",
    size: 574_041_195,
    sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
    zip: false,
    subdir: "whisper",
    marker: None,
};

pub const WHISPER_SMALL: Component = Component {
    id: "whisper-small-q5_1",
    kind: ComponentKind::Model,
    file_name: "ggml-small-q5_1.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small-q5_1.bin",
    size: 190_085_487,
    sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
    zip: false,
    subdir: "whisper",
    marker: None,
};

pub const LLAMA_SERVER: Component = Component {
    id: "llama-server",
    kind: ComponentKind::TranslationEngine,
    file_name: "llama-b13435-bin-win-vulkan-x64.zip",
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b13435/llama-b13435-bin-win-vulkan-x64.zip",
    size: 30_929_806,
    sha256: "3944d9c22ea564b768eff65086dd701686912b9d4c4f88306dff6fe9c35fffc4",
    zip: true,
    subdir: "llama-server",
    marker: Some("llama-server.exe"),
};

pub const HY_MT3_LIGHT: Component = Component {
    id: "hy-mt3-1.8b-q4_k_m",
    kind: ComponentKind::TranslationModel,
    file_name: "Hy-MT3-1.8B-Q4_K_M.gguf",
    url: "https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF/resolve/02969629feae5b30a9c084179517a5de188f8862/Hy-MT3-1.8B-Q4_K_M.gguf",
    size: 1_348_432_160,
    sha256: "bae6e591103654ff43ef0de7d1492f6e6df1f955505f6bb2cc52e86fc399a942",
    zip: false,
    subdir: "translation",
    marker: None,
};

pub const HY_MT3_ACCURATE: Component = Component {
    id: "hy-mt3-7b-q4_k_m",
    kind: ComponentKind::TranslationModel,
    file_name: "Hy-MT3-7B-Q4_K_M.gguf",
    url: "https://huggingface.co/tencent/Hy-MT3-7B-GGUF/resolve/4447cb3fa166b0a9b7219fe942a7fa979ac46423/Hy-MT3-7B-Q4_K_M.gguf",
    size: 5_145_531_232,
    sha256: "e08a5098918c6615e1a84fbe714637237bfdc832e17761bdde4bb65878eb17c9",
    zip: false,
    subdir: "translation",
    marker: None,
};

/// Legacy translation model files from earlier versions, under `models/translation/`, removed once
/// a replacement model has been verified by SHA-256.
pub const LEGACY_TRANSLATION_FILES: &[&str] = &["gemma-3-4b-it-qat-Q4_0.gguf"];

/// Every component, engines first.
pub const COMPONENTS: [Component; 6] = [
    WHISPER_RUNTIME,
    WHISPER_TURBO,
    WHISPER_SMALL,
    LLAMA_SERVER,
    HY_MT3_LIGHT,
    HY_MT3_ACCURATE,
];

// The macOS engines (Apple Silicon, Metal): `whisper-server` built by the `whisper-runtime` workflow
// from the pinned whisper.cpp sources (`macos/tools/build-speech-runtime.sh`), and `llama-server` taken
// from the official llama.cpp release, which publishes a macOS arm64 build with Metal. Both are
// `.tar.gz`; the llama archive keeps everything in one folder, which the app strips when unpacking.

pub const WHISPER_RUNTIME_MACOS_ARM64: Component = Component {
    id: "whisper-runtime-macos-arm64",
    kind: ComponentKind::Engine,
    file_name: "whisper-runtime-macos-arm64.tar.gz",
    url: "https://github.com/Franz-89/lanterna-player/releases/download/whisper-runtime-4/whisper-runtime-macos-arm64.tar.gz",
    // Built by the `build-macos` job of `whisper-runtime.yml` for the `whisper-runtime-4` service
    // release; size and SHA-256 from its `SHA256SUMS-macos.txt`.
    size: 2_760_078,
    sha256: "5d3a1a4b092779d2b2fb6895efa774ddd478a58b087489648c6aff5179846613",
    zip: true,
    subdir: "whisper-runtime",
    marker: Some("whisper-server"),
};

pub const LLAMA_SERVER_MACOS_ARM64: Component = Component {
    id: "llama-runtime-macos-arm64",
    kind: ComponentKind::TranslationEngine,
    file_name: "llama-b13435-bin-macos-arm64.tar.gz",
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b13435/llama-b13435-bin-macos-arm64.tar.gz",
    size: 17_775_148,
    sha256: "b8fc9481304339d3cc5f65765c15a586ac23685a889e7f1c0d72a2e3218240b4",
    zip: true,
    subdir: "llama-server",
    marker: Some("llama-server"),
};

/// The macOS engines (Apple Silicon only).
pub const MACOS_COMPONENTS: [Component; 2] = [WHISPER_RUNTIME_MACOS_ARM64, LLAMA_SERVER_MACOS_ARM64];

/// The component with this id.
pub fn find(id: &str) -> Option<&'static Component> {
    COMPONENTS.iter().chain(MACOS_COMPONENTS.iter()).find(|c| c.id == id)
}

/// The speech engine to download for this platform and processor, if there is one.
pub fn whisper_runtime() -> Option<&'static Component> {
    if cfg!(all(windows, target_arch = "x86_64")) {
        Some(&COMPONENTS[0])
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(&MACOS_COMPONENTS[0])
    } else {
        None
    }
}

/// The translation engine to download for this platform and processor, if there is one.
pub fn llama_runtime() -> Option<&'static Component> {
    if cfg!(all(windows, target_arch = "x86_64")) {
        Some(&COMPONENTS[3])
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(&MACOS_COMPONENTS[1])
    } else {
        None
    }
}

/// `%LOCALAPPDATA%\Lanterna\models` (the local, non-roaming data folder; large files must not roam);
/// `~/Library/Application Support/Lanterna/models` on macOS.
pub fn default_models_dir() -> PathBuf {
    dirs::data_local_dir().map_or_else(|| PathBuf::from(".lanterna"), |d| d.join("Lanterna")).join("models")
}

impl Component {
    /// True when size and hash are filled in; the app refuses to download anything else.
    pub fn is_pinned(&self) -> bool {
        self.size != UNPINNED_SIZE && self.sha256.len() == 64 && self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
    }

    /// Folder the component lives in (the extraction folder of a zip).
    pub fn install_dir(&self, root: &Path) -> PathBuf {
        root.join(self.subdir)
    }

    /// Where the downloaded file is written.
    pub fn download_path(&self, root: &Path) -> PathBuf {
        self.install_dir(root).join(self.file_name)
    }

    /// The file to start or load once installed: the marker of a zip, the model file otherwise.
    pub fn main_file(&self, root: &Path) -> PathBuf {
        self.install_dir(root).join(self.marker.unwrap_or(self.file_name))
    }

    /// A model file is there with the pinned size, or a zip's marker file is there. The full hash is
    /// checked when downloading.
    pub fn installed(&self, root: &Path) -> bool {
        let file = self.main_file(root);
        match self.marker {
            Some(_) => file.is_file(),
            None => self.is_pinned() && std::fs::metadata(&file).is_ok_and(|m| m.is_file() && m.len() == self.size),
        }
    }
}

/// Bytes used under the models root, recursively.
pub fn space_used(root: &Path) -> u64 {
    dir_size(root)
}

/// Deletes everything under the models root. A missing folder is not an error.
pub fn remove_all(root: &Path) -> Result<()> {
    match std::fs::remove_dir_all(root) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// The two whisper models.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhisperModel {
    /// large-v3-turbo q5_0, for a GPU.
    Turbo,
    /// small q5_1, fast enough on a processor.
    Small,
}

impl WhisperModel {
    pub fn component(self) -> &'static Component {
        match self {
            WhisperModel::Turbo => &COMPONENTS[1],
            WhisperModel::Small => &COMPONENTS[2],
        }
    }
}

/// The setting: Accurate is the turbo, Fast is the small, Auto decides from a measured speed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelChoice {
    #[default]
    Auto,
    Accurate,
    Fast,
}

/// Speed, in times real time, the turbo needs to be used by `Auto`.
pub const TURBO_MIN_RTF: f64 = 2.0;

/// Turbo when its measured speed is at least twice real time, else small (also when not measured).
pub fn auto_model(turbo_rtf: Option<f64>) -> WhisperModel {
    match turbo_rtf {
        Some(rtf) if rtf.is_finite() && rtf >= TURBO_MIN_RTF => WhisperModel::Turbo,
        _ => WhisperModel::Small,
    }
}

impl ModelChoice {
    pub fn resolve(self, turbo_rtf: Option<f64>) -> WhisperModel {
        match self {
            ModelChoice::Accurate => WhisperModel::Turbo,
            ModelChoice::Fast => WhisperModel::Small,
            ModelChoice::Auto => auto_model(turbo_rtf),
        }
    }
}

/// The two local Hy-MT3 translation models.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslationModel {
    /// Hy-MT3 1.8B Q4_K_M, for discrete cards with 2+ GiB or the processor.
    Light,
    /// Hy-MT3 7B Q4_K_M, for discrete cards with 7.5+ GiB.
    Accurate,
}

impl TranslationModel {
    pub fn component(self) -> &'static Component {
        match self {
            TranslationModel::Light => &HY_MT3_LIGHT,
            TranslationModel::Accurate => &HY_MT3_ACCURATE,
        }
    }

    pub fn id(self) -> &'static str {
        self.component().id
    }
}

/// The translation model setting: Light is Hy-MT3 1.8B, Accurate is Hy-MT3 7B, Auto decides from
/// the PC's hardware.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TranslationChoice {
    #[default]
    Auto,
    Light,
    Accurate,
}

/// Saved outcome of a processor calibration run, stored alongside the time limit it was judged
/// against so a later change to the default limit does not invert an old verdict.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CpuCheck {
    pub cpu: String,
    pub model: String,
    pub secs: f64,
    pub limit: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_found() {
        for c in COMPONENTS {
            assert_eq!(find(c.id), Some(&c));
            assert_eq!(COMPONENTS.iter().filter(|o| o.id == c.id).count(), 1);
            assert!(c.url.starts_with("https://"));
        }
        assert!(find("nope").is_none());
    }

    #[test]
    fn every_component_is_pinned() {
        assert!(COMPONENTS.iter().all(Component::is_pinned));
    }

    #[test]
    fn macos_engines_are_archives_named_after_their_url() {
        for c in MACOS_COMPONENTS {
            assert_eq!(find(c.id), Some(&c));
            assert!(c.zip && c.file_name.ends_with(".tar.gz") && c.url.ends_with(c.file_name));
            assert!(c.url.starts_with("https://github.com/"));
            assert!(matches!(c.kind, ComponentKind::Engine | ComponentKind::TranslationEngine));
        }
        // The llama.cpp build is the official one and pinned; the whisper build waits for its release.
        assert!(LLAMA_SERVER_MACOS_ARM64.is_pinned() && LLAMA_SERVER_MACOS_ARM64.url.contains("/ggml-org/llama.cpp/releases/download/b13435/"));
    }

    #[test]
    fn platform_engines() {
        let (whisper, llama) = (whisper_runtime(), llama_runtime());
        if cfg!(windows) {
            assert_eq!((whisper, llama), (Some(&WHISPER_RUNTIME), Some(&LLAMA_SERVER)));
        } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            assert_eq!((whisper, llama), (Some(&WHISPER_RUNTIME_MACOS_ARM64), Some(&LLAMA_SERVER_MACOS_ARM64)));
        } else {
            assert!(whisper.is_none() && llama.is_none());
        }
    }

    #[test]
    fn hf_urls_use_the_pinned_revisions() {
        assert!(WHISPER_TURBO.url.contains("/resolve/5359861c") && WHISPER_SMALL.url.contains("/resolve/5359861c"));
        assert!(HY_MT3_LIGHT.url.contains("/resolve/02969629") && HY_MT3_ACCURATE.url.contains("/resolve/4447cb3f"));
        assert!(WHISPER_TURBO.url.ends_with(WHISPER_TURBO.file_name));
    }

    #[test]
    fn installed_checks_size_and_marker() {
        let root = tempfile::tempdir().unwrap();
        let model = WHISPER_SMALL;
        assert!(!model.installed(root.path()));
        std::fs::create_dir_all(model.install_dir(root.path())).unwrap();
        std::fs::write(model.main_file(root.path()), b"short").unwrap();
        assert!(!model.installed(root.path()));
        let fake = Component { size: 5, ..model };
        assert!(fake.installed(root.path()));

        assert!(!LLAMA_SERVER.installed(root.path()));
        std::fs::create_dir_all(LLAMA_SERVER.install_dir(root.path())).unwrap();
        std::fs::write(LLAMA_SERVER.main_file(root.path()), b"x").unwrap();
        assert!(LLAMA_SERVER.installed(root.path()));
        // An unpinned model is never reported as installed.
        std::fs::write(WHISPER_TURBO.install_dir(root.path()).join(WHISPER_TURBO.file_name), b"x").unwrap();
        assert!(!Component { size: UNPINNED_SIZE, ..WHISPER_TURBO }.installed(root.path()));
    }

    #[test]
    fn space_used_and_remove_all() {
        let root = tempfile::tempdir().unwrap();
        let models = root.path().join("models");
        assert_eq!(space_used(&models), 0);
        std::fs::create_dir_all(models.join("a/b")).unwrap();
        std::fs::write(models.join("a/b/x.bin"), vec![0u8; 100]).unwrap();
        std::fs::write(models.join("y.bin"), vec![0u8; 20]).unwrap();
        assert_eq!(space_used(&models), 120);
        remove_all(&models).unwrap();
        assert!(!models.exists());
        remove_all(&models).unwrap();
    }

    #[test]
    fn model_choice_rules() {
        assert_eq!(auto_model(Some(12.0)), WhisperModel::Turbo);
        assert_eq!(auto_model(Some(2.0)), WhisperModel::Turbo);
        assert_eq!(auto_model(Some(1.9)), WhisperModel::Small);
        assert_eq!(auto_model(None), WhisperModel::Small);
        assert_eq!(auto_model(Some(f64::NAN)), WhisperModel::Small);
        assert_eq!(ModelChoice::Accurate.resolve(Some(0.1)), WhisperModel::Turbo);
        assert_eq!(ModelChoice::Fast.resolve(Some(50.0)), WhisperModel::Small);
        assert_eq!(ModelChoice::Auto.resolve(Some(3.0)), WhisperModel::Turbo);
        assert_eq!(WhisperModel::Turbo.component().id, "whisper-large-v3-turbo-q5_0");
    }

    #[test]
    fn default_models_dir_ends_with_lanterna_models() {
        assert!(default_models_dir().ends_with("Lanterna/models") || default_models_dir().ends_with(".lanterna"));
    }

    #[test]
    fn hy_mt3_models_and_translation_choice() {
        assert_eq!(COMPONENTS.len(), 6);
        assert_eq!(LEGACY_TRANSLATION_FILES, ["gemma-3-4b-it-qat-Q4_0.gguf"]);
        assert_eq!(WhisperModel::Turbo.component().id, WHISPER_TURBO.id);
        assert_eq!(WhisperModel::Small.component().id, WHISPER_SMALL.id);
        assert_eq!(TranslationModel::Light.component(), &HY_MT3_LIGHT);
        assert_eq!(TranslationModel::Accurate.component(), &HY_MT3_ACCURATE);
        assert_eq!(TranslationModel::Light.id(), "hy-mt3-1.8b-q4_k_m");
        assert_eq!(TranslationModel::Accurate.id(), "hy-mt3-7b-q4_k_m");
        assert!(HY_MT3_LIGHT.url.contains("/resolve/02969629feae5b30a9c084179517a5de188f8862/"));
        assert!(HY_MT3_LIGHT.url.ends_with(HY_MT3_LIGHT.file_name));
        assert!(HY_MT3_ACCURATE.url.contains("/resolve/4447cb3fa166b0a9b7219fe942a7fa979ac46423/"));
        assert!(HY_MT3_ACCURATE.url.ends_with(HY_MT3_ACCURATE.file_name));
        assert_eq!(TranslationChoice::default(), TranslationChoice::Auto);
        for (choice, expected) in [
            (TranslationChoice::Auto, "\"auto\""),
            (TranslationChoice::Light, "\"light\""),
            (TranslationChoice::Accurate, "\"accurate\""),
        ] {
            let json = serde_json::to_string(&choice).unwrap();
            assert_eq!(json, expected);
            assert_eq!(serde_json::from_str::<TranslationChoice>(&json).unwrap(), choice);
        }
    }

    #[test]
    fn cpu_check_round_trips_with_its_limit() {
        let check = CpuCheck {
            cpu: "AMD Ryzen 5 3600 6-Core Processor".into(),
            model: TranslationModel::Light.id().into(),
            secs: 11.3,
            limit: 20.0,
        };
        let toml_text = toml::to_string(&check).unwrap();
        let parsed: CpuCheck = toml::from_str(&toml_text).unwrap();
        assert_eq!(parsed, check);
    }
}
