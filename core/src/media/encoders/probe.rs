//! Which encoders this machine's ffmpeg has, and which of them work.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use super::*;
use crate::common::process::{TIMED_OUT, run_capture, run_capture_cancellable};

/// Longest a probe encode may take.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// One probe: a tiny encode with one encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProbeCase {
    pub encoder: HwEncoder,
    pub codec: OutVideo,
    /// HEVC Main10 from `p010le` input.
    pub ten_bit: bool,
}

impl ProbeCase {
    /// Makes the tiny encode, in 10 seconds at most; the error is [`CANCELLED`](crate::common::process::CANCELLED)
    /// when `cancel` ended it.
    pub(crate) fn run(self, ffmpeg: &Path, cancel: &AtomicBool) -> Result<(), String> {
        let args: Vec<OsString> = probe_args(self).into_iter().map(OsString::from).collect();
        run_capture_cancellable(ffmpeg, &args, PROBE_TIMEOUT, cancel).map(|_| ())
    }
}

/// Encoder names from the output of `ffmpeg -encoders`.
pub(crate) fn parse_encoder_list(text: &str) -> HashSet<String> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let flags = words.next()?;
            let name = words.next()?;
            // " V....D h264_amf   description": six flag characters, the first is the media type.
            (flags.len() == 6 && flags.starts_with(['V', 'A', 'S']) && name != "=")
                .then(|| name.to_string())
        })
        .collect()
}

/// The probes to run: every encoder the build has, 8-bit; HEVC also in 10-bit, but for Media Foundation
/// (the software encoders make H.264 only).
pub(crate) fn probe_cases(available: &HashSet<String>) -> Vec<ProbeCase> {
    probe_cases_on(Host::CURRENT, available)
}

/// [`probe_cases`] for `host`. Windows and macOS never use the software encoders, even when its ffmpeg has them:
/// without a GPU encoder a cast there reports [`CastError::NoEncoder`](crate::cast::CastError::NoEncoder) as before.
pub(crate) fn probe_cases_on(host: Host, available: &HashSet<String>) -> Vec<ProbeCase> {
    let mut cases = Vec::new();
    for encoder in HwEncoder::PREFERRED {
        if host != Host::Linux && encoder.is_software() {
            continue;
        }
        for codec in [OutVideo::H264, OutVideo::Hevc] {
            if !encoder.makes(codec) || !available.contains(encoder.ffmpeg_name(codec)) {
                continue;
            }
            cases.push(ProbeCase {
                encoder,
                codec,
                ten_bit: false,
            });
            // `hevc_mf` takes 8-bit pictures only: `ffmpeg` converts what it is given, so that
            // the probe of 10 bit would pass and prove nothing.
            if codec == OutVideo::Hevc && encoder != HwEncoder::MediaFoundation {
                cases.push(ProbeCase {
                    encoder,
                    codec,
                    ten_bit: true,
                });
            }
        }
    }
    cases
}

/// Command line of one probe. The source is a filter (the Windows build has no `lavfi` input) and the output
/// a discarded MPEG-TS on stdout (it has no `null` muxer either). `nv12` is what every hardware encoder
/// takes; 10-bit goes in as `p010le`, and AMF H.264 would refuse it. VA-API takes GPU frames, so the
/// picture is uploaded to the default VA-API device (the first render node); the software encoders take
/// `yuv420p`. A VA-API driver without an encoder for the codec makes the probe fail, as it should.
pub(crate) fn probe_args(case: ProbeCase) -> Vec<String> {
    let format = pixel_format(case.encoder, case.ten_bit);
    let mut a: Vec<String> = ["-hide_banner", "-nostdin", "-v", "error"]
        .map(String::from)
        .to_vec();
    let upload = if case.encoder == HwEncoder::Vaapi {
        a.extend(VAAPI_DEVICE.map(String::from));
        ",hwupload"
    } else {
        ""
    };
    a.push("-filter_complex".into());
    a.push(format!(
        "color=c=black:s=256x144:r=25:d=0.2,format={format}{upload}[v]"
    ));
    a.extend(["-map", "[v]", "-c:v"].map(String::from));
    a.push(case.encoder.ffmpeg_name(case.codec).to_string());
    if case.ten_bit {
        a.extend(["-profile:v", "main10"].map(String::from));
    }
    // As every encode asks: without it the system may answer with its software encoder.
    if case.encoder == HwEncoder::MediaFoundation {
        a.extend(["-hw_encoding", "1"].map(String::from));
    }
    a.extend(["-f", "mpegts", "pipe:1"].map(String::from));
    a
}

/// Combines the probe results into the capabilities.
pub(crate) fn caps_from_results(results: &[(ProbeCase, bool)]) -> EncoderCaps {
    let mut support = [HwSupport::NONE; HwEncoder::PREFERRED.len()];
    for (case, _) in results.iter().filter(|(_, ok)| *ok) {
        let s = &mut support[HwEncoder::PREFERRED
            .iter()
            .position(|e| *e == case.encoder)
            .unwrap_or(0)];
        match (case.codec, case.ten_bit) {
            (OutVideo::H264, _) => s.h264 = true,
            (OutVideo::Hevc, false) => s.hevc = true,
            (OutVideo::Hevc, true) => s.hevc_10bit = true,
        }
    }
    // 10-bit HEVC means nothing without 8-bit HEVC on the same encoder.
    HwEncoder::PREFERRED.into_iter().zip(support).fold(
        EncoderCaps::default(),
        |caps, (encoder, mut s)| {
            s.hevc_10bit &= s.hevc;
            caps.with(encoder, s)
        },
    )
}

/// What the encoders said of themselves.
pub(super) fn answer(found: &[(ProbeCase, Result<(), String>)]) -> Answer {
    let results: Vec<_> = found
        .iter()
        .map(|(case, result)| (*case, result.is_ok()))
        .collect();
    let caps = caps_from_results(&results);
    let late = |result: &Result<(), String>| {
        result
            .as_ref()
            .is_err_and(|error| error.starts_with(TIMED_OUT))
    };
    match found.iter().any(|(_, result)| late(result)) {
        true => Answer::Partly(caps),
        false => Answer::Whole(caps),
    }
}

impl EncoderCaps {
    /// Finds out which hardware encoders work on this PC: each one the build has is tried once with a tiny
    /// encode (timeout 10 s), all at the same time. Takes a fraction of a second, each time it is called: the
    /// answer that is kept is that of [`shared_caps`]. An `ffmpeg` that cannot run gives no encoders at all.
    pub fn probe(ffmpeg: &Path) -> EncoderCaps {
        match EncoderCaps::try_probe(ffmpeg) {
            Answer::Nothing => EncoderCaps::default(),
            Answer::Partly(caps) | Answer::Whole(caps) => caps,
        }
    }

    /// [`EncoderCaps::probe`], saying how much of an answer it is.
    pub(super) fn try_probe(ffmpeg: &Path) -> Answer {
        let list = match run_capture(
            ffmpeg,
            &["-hide_banner", "-encoders"].map(OsString::from),
            PROBE_TIMEOUT,
        ) {
            Ok(out) => String::from_utf8_lossy(&out).into_owned(),
            Err(e) => {
                log::warn!("encoders: cannot list the encoders: {e}");
                return Answer::Nothing;
            }
        };
        let cases = probe_cases(&parse_encoder_list(&list));
        let results: Vec<_> = thread::scope(|scope| {
            let handles: Vec<_> = cases
                .iter()
                .map(|case| {
                    scope.spawn(move || {
                        let result = case.run(ffmpeg, &AtomicBool::new(false));
                        if let Err(e) = &result {
                            log::debug!("encoders: probe {:?} failed: {e}", case);
                        }
                        (*case, result)
                    })
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        let answer = answer(&results);
        log::info!("encoders: {answer:?}");
        answer
    }
}
