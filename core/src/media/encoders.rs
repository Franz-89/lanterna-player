//! The video encoders of `ffmpeg`: which there are, which work on this computer and how frames are decoded
//! for them. Shared by everything that re-encodes video.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

mod probe;
#[cfg(test)]
mod tests;

pub(crate) use probe::{ProbeCase, parse_encoder_list};

/// What `ffmpeg` can encode with on this computer, found out once for each path and kept until Lanterna
/// closes, also when nothing works; for a minute only where an encoder did not answer in time. Slow the first time: call it from a worker. Callers that ask while that
/// probe runs wait for it.
pub fn shared_caps(ffmpeg: &Path) -> &'static EncoderCaps {
    CACHE.get(ffmpeg, EncoderCaps::try_probe)
}

/// Like [`shared_caps`], but `None` as soon as `cancel` is set. A probe under way goes on for whoever asks
/// next.
pub(crate) fn shared_caps_unless(
    ffmpeg: &Path,
    cancel: &AtomicBool,
) -> Option<&'static EncoderCaps> {
    CACHE.get_unless(ffmpeg, cancel, EncoderCaps::try_probe)
}

static CACHE: CapsCache = CapsCache::new();

/// What is said while the encoders of an `ffmpeg` could not be listed.
static NOT_LISTED: EncoderCaps =
    EncoderCaps::new(HwSupport::NONE, HwSupport::NONE, HwSupport::NONE);

/// How long an [`Answer::Partly`] stands: a card that hangs takes ten seconds each time it is asked.
const PARTLY_FOR: Duration = Duration::from_secs(60);

/// What a probe found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    /// The encoders could not even be listed.
    Nothing,
    /// An encoder did not answer in time, as on a computer that is too busy.
    Partly(EncoderCaps),
    Whole(EncoderCaps),
}

impl From<EncoderCaps> for Answer {
    fn from(caps: EncoderCaps) -> Answer {
        Answer::Whole(caps)
    }
}

impl From<Option<EncoderCaps>> for Answer {
    fn from(caps: Option<EncoderCaps>) -> Answer {
        caps.map_or(Answer::Nothing, Answer::Whole)
    }
}

/// The answer for one `ffmpeg`, with when it was given if it stands for a while only. Locked while it is
/// being found out.
type Found = Mutex<Option<(&'static EncoderCaps, Option<Instant>)>>;

/// One result for each `ffmpeg`. The list is locked only to find an entry, never while probing.
struct CapsCache {
    known: Mutex<Vec<(PathBuf, &'static Found)>>,
    /// [`PARTLY_FOR`], but in tests.
    partly_for: Duration,
}

impl CapsCache {
    const fn new() -> CapsCache {
        CapsCache {
            known: Mutex::new(Vec::new()),
            partly_for: PARTLY_FOR,
        }
    }

    /// A probe that gives nothing is not kept: the next call tries again.
    fn get<P: Into<Answer>>(
        &self,
        ffmpeg: &Path,
        probe: impl FnOnce(&Path) -> P,
    ) -> &'static EncoderCaps {
        let entry = {
            let mut known = self.known.lock().unwrap_or_else(|e| e.into_inner());
            match known.iter().find(|(path, _)| path == ffmpeg) {
                Some((_, entry)) => *entry,
                None => {
                    // Lives as long as the program; there are very few ffmpeg paths in one run.
                    let entry: &'static Found = Box::leak(Box::default());
                    known.push((ffmpeg.to_path_buf(), entry));
                    entry
                }
            }
        };
        let mut found = entry.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((caps, given)) = *found
            && given.is_none_or(|given| given.elapsed() < self.partly_for)
        {
            return caps;
        }
        let (caps, given) = match probe(ffmpeg).into() {
            Answer::Nothing => return &NOT_LISTED,
            Answer::Partly(caps) => (caps, Some(Instant::now())),
            Answer::Whole(caps) => (caps, None),
        };
        // Lives like the entry; one that stands for a while leaves a few bytes behind.
        let caps: &'static EncoderCaps = Box::leak(Box::new(caps));
        *found = Some((caps, given));
        caps
    }

    fn get_unless<P: Into<Answer>>(
        &'static self,
        ffmpeg: &Path,
        cancel: &AtomicBool,
        probe: impl FnOnce(&Path) -> P + Send + 'static,
    ) -> Option<&'static EncoderCaps> {
        let (send, found) = mpsc::channel();
        let path = ffmpeg.to_path_buf();
        thread::spawn(move || send.send(self.get(&path, probe)));
        while !cancel.load(Ordering::SeqCst) {
            match found.recv_timeout(Duration::from_millis(20)) {
                Ok(caps) => return Some(caps),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        None
    }
}

/// Codec of re-encoded video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutVideo {
    H264,
    Hevc,
}

/// A video encoder of `ffmpeg`, in the order Lanterna prefers them. Despite the name, the last two are
/// software encoders: the fallback on Linux when the GPU cannot encode (the Windows build has neither).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HwEncoder {
    /// AMD AMF (`h264_amf`, `hevc_amf`).
    Amf,
    /// NVIDIA NVENC (`h264_nvenc`, `hevc_nvenc`).
    Nvenc,
    /// VA-API on Linux: Intel and AMD GPUs through Mesa or Intel's driver (`h264_vaapi`, `hevc_vaapi`).
    Vaapi,
    /// The Windows Media Foundation encoder of the GPU (`h264_mf`, `hevc_mf`).
    MediaFoundation,
    /// Apple VideoToolbox, the encoder of the GPU or media engine of a Mac (`h264_videotoolbox`,
    /// `hevc_videotoolbox`): the only hardware one there.
    VideoToolbox,
    /// x264 on the CPU (`libx264`, H.264 only): in GPL builds of FFmpeg such as RPM Fusion's.
    Libx264,
    /// Cisco's OpenH264 on the CPU (`libopenh264`, H.264 only): in Fedora's own FFmpeg.
    OpenH264,
}

impl HwEncoder {
    /// Order of preference: AMF, NVENC, VA-API, Media Foundation, VideoToolbox, then the software
    /// encoders (each build of `ffmpeg` has the ones of its own platform only).
    pub const PREFERRED: [HwEncoder; 7] = [
        HwEncoder::Amf,
        HwEncoder::Nvenc,
        HwEncoder::Vaapi,
        HwEncoder::MediaFoundation,
        HwEncoder::VideoToolbox,
        HwEncoder::Libx264,
        HwEncoder::OpenH264,
    ];

    /// The FFmpeg encoder name for `codec`. The software encoders only make H.264 ([`HwEncoder::makes`]).
    pub fn ffmpeg_name(self, codec: OutVideo) -> &'static str {
        match (self, codec) {
            (HwEncoder::Amf, OutVideo::H264) => "h264_amf",
            (HwEncoder::Amf, OutVideo::Hevc) => "hevc_amf",
            (HwEncoder::Nvenc, OutVideo::H264) => "h264_nvenc",
            (HwEncoder::Nvenc, OutVideo::Hevc) => "hevc_nvenc",
            (HwEncoder::Vaapi, OutVideo::H264) => "h264_vaapi",
            (HwEncoder::Vaapi, OutVideo::Hevc) => "hevc_vaapi",
            (HwEncoder::MediaFoundation, OutVideo::H264) => "h264_mf",
            (HwEncoder::MediaFoundation, OutVideo::Hevc) => "hevc_mf",
            (HwEncoder::VideoToolbox, OutVideo::H264) => "h264_videotoolbox",
            (HwEncoder::VideoToolbox, OutVideo::Hevc) => "hevc_videotoolbox",
            (HwEncoder::Libx264, _) => "libx264",
            (HwEncoder::OpenH264, _) => "libopenh264",
        }
    }

    /// Whether this encoder is tried for `codec`.
    pub fn makes(self, codec: OutVideo) -> bool {
        codec == OutVideo::H264 || !self.is_software()
    }

    /// Runs on the CPU: slow, so Auto quality stops at 720p with it.
    pub fn is_software(self) -> bool {
        matches!(self, HwEncoder::Libx264 | HwEncoder::OpenH264)
    }
}

/// What one hardware encoder can do on this PC (each tested with a tiny encode).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HwSupport {
    pub h264: bool,
    pub hevc: bool,
    /// HEVC Main10 (10-bit, p010).
    pub hevc_10bit: bool,
}

impl HwSupport {
    pub const NONE: HwSupport = HwSupport {
        h264: false,
        hevc: false,
        hevc_10bit: false,
    };
    pub const FULL: HwSupport = HwSupport {
        h264: true,
        hevc: true,
        hevc_10bit: true,
    };
    pub const H264_ONLY: HwSupport = HwSupport {
        h264: true,
        hevc: false,
        hevc_10bit: false,
    };
}

/// Encoders available on this PC, filled by [`EncoderCaps::probe`]; [`shared_caps`] keeps the result.
///
/// `h264`, `hevc` and `hevc_10bit` are the union over all encoders (what
/// [`decide`](crate::cast::decide) looks at); the per-encoder fields say which encoder does it, for the
/// ffmpeg command line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EncoderCaps {
    pub h264: bool,
    pub hevc: bool,
    pub hevc_10bit: bool,
    pub amf: HwSupport,
    pub nvenc: HwSupport,
    pub mf: HwSupport,
    pub vaapi: HwSupport,
    /// `libx264` (H.264 only).
    pub x264: HwSupport,
    /// `libopenh264` (H.264 only).
    pub openh264: HwSupport,
    /// Apple VideoToolbox.
    pub vt: HwSupport,
}

impl EncoderCaps {
    /// Caps of the Windows encoders; the union fields are worked out here.
    pub const fn new(amf: HwSupport, nvenc: HwSupport, mf: HwSupport) -> EncoderCaps {
        EncoderCaps::from_parts(
            amf,
            nvenc,
            mf,
            HwSupport::NONE,
            HwSupport::NONE,
            HwSupport::NONE,
            HwSupport::NONE,
        )
    }

    /// Caps of the Linux encoders (VA-API and the two software ones).
    pub const fn linux(vaapi: HwSupport, x264: HwSupport, openh264: HwSupport) -> EncoderCaps {
        EncoderCaps::from_parts(
            HwSupport::NONE,
            HwSupport::NONE,
            HwSupport::NONE,
            vaapi,
            x264,
            openh264,
            HwSupport::NONE,
        )
    }

    /// Like [`EncoderCaps::new`] with the VideoToolbox result too (a Mac).
    pub const fn with_videotoolbox(
        amf: HwSupport,
        nvenc: HwSupport,
        mf: HwSupport,
        vt: HwSupport,
    ) -> EncoderCaps {
        EncoderCaps::from_parts(
            amf,
            nvenc,
            mf,
            HwSupport::NONE,
            HwSupport::NONE,
            HwSupport::NONE,
            vt,
        )
    }

    /// The same caps with `encoder` set to `support`.
    pub const fn with(self, encoder: HwEncoder, support: HwSupport) -> EncoderCaps {
        let (mut amf, mut nvenc, mut mf, mut vaapi, mut x264, mut openh264, mut vt) = (
            self.amf,
            self.nvenc,
            self.mf,
            self.vaapi,
            self.x264,
            self.openh264,
            self.vt,
        );
        match encoder {
            HwEncoder::Amf => amf = support,
            HwEncoder::Nvenc => nvenc = support,
            HwEncoder::Vaapi => vaapi = support,
            HwEncoder::MediaFoundation => mf = support,
            HwEncoder::VideoToolbox => vt = support,
            HwEncoder::Libx264 => x264 = support,
            HwEncoder::OpenH264 => openh264 = support,
        }
        EncoderCaps::from_parts(amf, nvenc, mf, vaapi, x264, openh264, vt)
    }

    const fn from_parts(
        amf: HwSupport,
        nvenc: HwSupport,
        mf: HwSupport,
        vaapi: HwSupport,
        x264: HwSupport,
        openh264: HwSupport,
        vt: HwSupport,
    ) -> EncoderCaps {
        let all = [amf, nvenc, mf, vaapi, x264, openh264, vt];
        let (mut h264, mut hevc, mut hevc_10bit) = (false, false, false);
        let mut i = 0;
        while i < all.len() {
            h264 |= all[i].h264;
            hevc |= all[i].hevc;
            hevc_10bit |= all[i].hevc_10bit;
            i += 1;
        }
        EncoderCaps {
            h264,
            hevc,
            hevc_10bit,
            amf,
            nvenc,
            mf,
            vaapi,
            x264,
            openh264,
            vt,
        }
    }

    /// Whether a graphics card, or what stands for one in the system, encodes here.
    pub(crate) fn has_card(&self) -> bool {
        HwEncoder::PREFERRED.into_iter().any(|encoder| {
            let support = self.support(encoder);
            !encoder.is_software() && (support.h264 || support.hevc)
        })
    }

    pub fn support(&self, encoder: HwEncoder) -> HwSupport {
        match encoder {
            HwEncoder::Amf => self.amf,
            HwEncoder::Nvenc => self.nvenc,
            HwEncoder::Vaapi => self.vaapi,
            HwEncoder::MediaFoundation => self.mf,
            HwEncoder::VideoToolbox => self.vt,
            HwEncoder::Libx264 => self.x264,
            HwEncoder::OpenH264 => self.openh264,
        }
    }

    /// The preferred encoder able to produce `codec` (10-bit HEVC when `ten_bit`).
    pub fn best(&self, codec: OutVideo, ten_bit: bool) -> Option<HwEncoder> {
        HwEncoder::PREFERRED.into_iter().find(|e| {
            let s = self.support(*e);
            match codec {
                OutVideo::H264 => s.h264,
                OutVideo::Hevc => s.hevc && (!ten_bit || s.hevc_10bit),
            }
        })
    }
}

/// The system `ffmpeg` runs on: it decides how frames are decoded on the GPU (D3D11VA on Windows;
/// VideoToolbox on a Mac; on Linux VA-API with the VA-API encoder, the first working method with NVENC,
/// the CPU otherwise).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Host {
    Windows,
    Mac,
    Linux,
}

impl Host {
    pub(crate) const CURRENT: Host = if cfg!(windows) {
        Host::Windows
    } else if cfg!(target_os = "macos") {
        Host::Mac
    } else {
        Host::Linux
    };
}

/// The decoder acceleration `ffmpeg` is asked for on Windows: Direct3D 11.
pub(crate) const HWACCEL: &str = "d3d11va";

/// The VA-API device of a probe or a conversion: the default one (the first render node), named `va`, and
/// the device of `hwupload`.
pub(crate) const VAAPI_DEVICE: [&str; 4] =
    ["-init_hw_device", "vaapi=va", "-filter_hw_device", "va"];

/// The pixel format the encoder takes from the CPU filters (VA-API uploads it afterwards).
pub(crate) fn pixel_format(encoder: HwEncoder, ten_bit: bool) -> &'static str {
    match (encoder.is_software(), ten_bit) {
        (true, _) => "yuv420p",
        (false, true) => "p010le",
        (false, false) => "nv12",
    }
}

/// Decoding on the GPU before the encoder; the decoder quietly falls back to the CPU for what it cannot do.
/// With `gpu` the frames stay on the GPU.
pub(crate) fn decode_args(host: Host, encoder: Option<HwEncoder>, gpu: bool) -> Vec<String> {
    let mut a: Vec<&str> = Vec::new();
    match (host, encoder) {
        (Host::Windows, _) => {
            a.extend(["-hwaccel", HWACCEL]);
            if gpu {
                a.extend(["-hwaccel_output_format", "d3d11"]);
            }
        }
        (Host::Mac, _) => a.extend(["-hwaccel", "videotoolbox"]),
        (Host::Linux, Some(HwEncoder::Vaapi)) => {
            a.extend(VAAPI_DEVICE);
            a.extend(["-hwaccel", "vaapi", "-hwaccel_device", "va"]);
            if gpu {
                a.extend(["-hwaccel_output_format", "vaapi"]);
            }
        }
        // NVENC on Linux: CUDA, VA-API or VDPAU, whichever works.
        (Host::Linux, Some(HwEncoder::Nvenc)) => a.extend(["-hwaccel", "auto"]),
        // The software encoders decode on the CPU as well: the GPU may have no driver at all.
        (Host::Linux, _) => {}
    }
    a.into_iter().map(String::from).collect()
}
