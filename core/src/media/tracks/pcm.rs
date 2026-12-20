//! One audio stream of a media file as 16 kHz mono 16-bit PCM, read from an ffmpeg pipe.

use std::ffi::OsString;
use std::io::{self, BufReader, Read};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::cast::controller::run_pipe_cancellable;

/// Sample rate of the decoded audio.
pub(crate) const SAMPLE_RATE: usize = 16_000;

/// The ffmpeg stream selector of the audio stream `audio_index` (counted among audio streams), or
/// of the ffmpeg stream `ff_index` when the player knows it.
pub(crate) fn stream_selector(audio_index: u32, ff_index: Option<i64>) -> String {
    ff_index.map_or_else(
        || format!("0:a:{audio_index}"),
        |index| format!("0:{index}"),
    )
}

/// Which audio to decode.
pub(crate) struct PcmRequest<'a> {
    pub ffmpeg: &'a Path,
    pub media: &'a Path,
    /// An ffmpeg stream specifier, see [`stream_selector`].
    pub stream: &'a str,
    /// Seconds into the file, and how many seconds to decode.
    pub start: f64,
    pub duration: f64,
    pub timeout: Duration,
}

impl PcmRequest<'_> {
    /// Decodes the audio and hands the PCM (little-endian 16-bit samples, no framing) to `consume`,
    /// which runs on a reader thread. `stop` kills ffmpeg. The error is a short text for the log; it is
    /// `cancelled` when `stop` ended the run.
    pub(crate) fn read<T: Send + 'static>(
        &self,
        stop: &Arc<AtomicBool>,
        consume: impl Fn(&mut dyn Read) -> io::Result<T> + Send + Sync + 'static,
    ) -> Result<T, String> {
        read_pcm(self, stop, consume)
    }
}

fn read_pcm<T: Send + 'static>(
    request: &PcmRequest<'_>,
    stop: &Arc<AtomicBool>,
    consume: impl Fn(&mut dyn Read) -> io::Result<T> + Send + Sync + 'static,
) -> Result<T, String> {
    let PcmRequest {
        ffmpeg,
        media,
        stream,
        start,
        duration,
        timeout,
    } = *request;
    let mut args: Vec<OsString> = vec![
        "-nostdin".into(),
        "-v".into(),
        "error".into(),
        "-ss".into(),
        format!("{start:.3}").into(),
        "-i".into(),
        media.as_os_str().to_owned(),
        "-t".into(),
        format!("{duration:.3}").into(),
        "-map".into(),
        stream.into(),
    ];
    args.extend(
        [
            "-ac",
            "1",
            "-ar",
            "16000",
            "-af",
            "aresample=async=1:first_pts=0",
            "-c:a",
            "pcm_s16le",
            "-map_metadata",
            "-1",
        ]
        .map(OsString::from),
    );
    let consume = Arc::new(consume);
    let run = |wav: bool| {
        let mut args = args.clone();
        args.extend(["-f", if wav { "wav" } else { "s16le" }, "pipe:1"].map(OsString::from));
        let consume = Arc::clone(&consume);
        run_pipe_cancellable(ffmpeg, &args, timeout, stop, move |out| {
            let mut pcm = BufReader::new(out);
            if wav {
                let length = wave_pcm_length(&mut pcm)?;
                consume(&mut pcm.take(length))
            } else {
                consume(&mut pcm)
            }
        })
    };
    match run(false) {
        // Some bundled ffmpeg builds only multiplex PCM in WAVE. Skip the framing on the pipe.
        Err(e) if e.contains("Requested output format 's16le'") => run(true),
        result => result,
    }
}

/// Reads the RIFF headers up to the `data` chunk and returns its length (`u64::MAX` when the
/// stream does not know it).
pub(crate) fn wave_pcm_length(input: &mut impl Read) -> io::Result<u64> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid ffmpeg WAVE header");
    let mut riff = [0; 12];
    input.read_exact(&mut riff)?;
    if &riff[..4] != b"RIFF" || &riff[8..] != b"WAVE" {
        return Err(invalid());
    }
    let mut head = [0; 8];
    let mut headers_left = 64 * 1024u64;
    loop {
        input.read_exact(&mut head)?;
        let length = u64::from(u32::from_le_bytes([head[4], head[5], head[6], head[7]]));
        if &head[..4] == b"data" {
            return Ok(if length == 0 || length == u64::from(u32::MAX) {
                u64::MAX
            } else {
                length
            });
        }
        let padded = length.next_multiple_of(2);
        headers_left = headers_left.checked_sub(padded + 8).ok_or_else(invalid)?;
        io::copy(&mut input.take(padded), &mut io::sink())?;
    }
}

#[cfg(test)]
mod tests;
