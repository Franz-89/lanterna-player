//! Compressed audio sent untouched to a receiver (passthrough): what happens when no output
//! device really takes it.
//!
//! With the option on, mpv picks a pass-through decoder and asks the output for a bitstream
//! format. A device that refuses it makes mpv stall without sound; a device that is gone leaves
//! the null output, which accepts any format. Both look like a working bitstream. For that load
//! the audio is then decoded instead (the saved setting is untouched): the volume works again and
//! sound comes back from the same position. The next file tries the bitstream again.

use std::time::{Duration, Instant};

use super::*;

/// How long an output may take to appear after the pass-through decoder started: an HDMI sink
/// needs a moment to wake up.
const OUTPUT_GRACE: Duration = Duration::from_secs(3);

/// Per-file bookkeeping of the check.
#[derive(Default)]
pub(super) struct BitstreamWatch {
    /// The pass-through decoder runs and no output is open yet, since when.
    waiting_since: Option<Instant>,
    /// When the next read of mpv is due: the reads are paced, not stopped, because the output can
    /// turn into the null one at any time (a receiver switched off, a cable pulled, a sleep) and
    /// audio can start late in a file.
    next_check: Option<Instant>,
}

/// How often the audio chain is looked at.
const CHECK_EVERY: Duration = Duration::from_secs(1);

impl BitstreamWatch {
    /// Judge again at once: the file, the audio track or the device changed.
    pub(super) fn rearm(&mut self) {
        *self = Self::default();
    }

    /// True when mpv should be read now; the next read is then `CHECK_EVERY` away.
    fn due(&mut self, now: Instant) -> bool {
        if self.next_check.is_some_and(|at| now < at) {
            return false;
        }
        self.next_check = Some(now + CHECK_EVERY);
        true
    }
}

/// What mpv reports about the audio chain.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Probe {
    /// The setting is on and this load has not fallen back yet.
    pub(super) wanted: bool,
    /// The audio decoder is the pass-through one (`audio-params/format` is `spdif-*`).
    pub(super) bitstream_decoder: bool,
    /// An output is open (`current-ao`), and which one.
    pub(super) output: Option<Output>,
    /// How long the decoder has run without an output.
    pub(super) waited: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Output {
    /// A device that takes the bitstream format.
    Device,
    /// The null output, which accepts every format and plays nothing.
    Null,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    /// Nothing to do.
    Keep,
    /// The output may still come: ask again.
    Wait,
    /// No device takes the bitstream: decode the audio.
    Decode,
}

/// The audio chain is kept free of filters for a bitstream: the option is on and the load has
/// not fallen back to decoded audio.
pub(super) fn holds_bitstream(option: bool, declined: bool) -> bool {
    option && !declined
}

pub(super) fn decide(p: Probe) -> Verdict {
    if !p.wanted || !p.bitstream_decoder {
        return Verdict::Keep;
    }
    match p.output {
        Some(Output::Device) => Verdict::Keep,
        Some(Output::Null) => Verdict::Decode,
        None if p.waited >= OUTPUT_GRACE => Verdict::Decode,
        None => Verdict::Wait,
    }
}

impl Shared {
    /// Called on every turn of the event loop; reads mpv once a second, and only while the option is on, a file with
    /// audio is loaded and this load has not fallen back.
    pub(super) fn check_bitstream(&self) {
        let due = {
            let mut f = lock(&self.file);
            f.loaded && f.bitstream.due(Instant::now())
        };
        if !due
            || self.bitstream_declined.load(Ordering::SeqCst)
            || !lock(&self.settings).audio_passthrough
        {
            return;
        }
        let bitstream_decoder = self
            .mpv
            .get_property_string("audio-params/format")
            .ok()
            .is_some_and(|f| bitstream_output(Some(&f)));
        let output = self
            .mpv
            .get_property_string("current-ao")
            .ok()
            .filter(|ao| !ao.is_empty())
            .map(|ao| {
                if ao == "null" {
                    Output::Null
                } else {
                    Output::Device
                }
            });
        let waited = {
            let mut f = lock(&self.file);
            if bitstream_decoder && output.is_none() {
                f.bitstream
                    .waiting_since
                    .get_or_insert_with(Instant::now)
                    .elapsed()
            } else {
                f.bitstream.waiting_since = None;
                Duration::ZERO
            }
        };
        let verdict = decide(Probe {
            wanted: true,
            bitstream_decoder,
            output,
            waited,
        });
        if verdict == Verdict::Decode {
            self.decode_instead_of_bitstream();
        }
    }

    /// Plays this load's audio decoded: the option is switched off for the load only and the audio
    /// track is selected again so mpv builds the chain anew, at the same position.
    fn decode_instead_of_bitstream(&self) {
        self.bitstream_declined.store(true, Ordering::SeqCst);
        lock(&self.file).bitstream.waiting_since = None;
        log::warn!("no output device takes the audio bitstream: playing decoded audio");
        let _ = self.mpv.set_property_string("audio-spdif", "");
        // Builds the audio chain anew, at the same position; the track selection is not touched.
        let _ = self.mpv.command(&["ao-reload"]);
        // The dialogue filter was held off for the bitstream: decoded audio takes it again.
        let loaded = lock(&self.file).loaded;
        let _ = self.update_dialogue_filter(loaded);
    }

    /// The user asked again (another output device, the option switched off and on): the bitstream
    /// is tried once more, and the watch decides once more. Does nothing for a load that plays the
    /// bitstream or decodes by itself.
    ///
    /// The caller holds the file lock (`update_settings`) and passes the guarded context: this
    /// must not lock `file` again. Lock order everywhere: `file`, then `dialogue_filter`, then
    /// `settings`; `check_bitstream` and `decode_instead_of_bitstream` take them one at a time.
    pub(super) fn retry_bitstream(&self, file: &mut FileCtx) {
        file.bitstream.rearm();
        if !self.bitstream_declined.swap(false, Ordering::SeqCst) {
            return;
        }
        log::debug!("trying the audio bitstream again on the user's request");
        let codecs = spdif_codecs(lock(&self.settings).audio_passthrough);
        let _ = self.mpv.set_property_string("audio-spdif", codecs);
        // An unfiltered chain, so mpv can negotiate the bitstream.
        let _ = self.update_dialogue_filter(false);
        let _ = self.mpv.command(&["ao-reload"]);
    }

    /// The open output is the null one: a bitstream "accepted" by it reaches no receiver.
    pub(super) fn output_is_null(&self) -> bool {
        self.mpv
            .get_property_string("current-ao")
            .is_ok_and(|ao| ao == "null")
    }

    /// A new file starts: it tries the bitstream again.
    pub(super) fn reset_bitstream(&self) {
        lock(&self.file).bitstream.rearm();
        if self.bitstream_declined.swap(false, Ordering::SeqCst) {
            let codecs = spdif_codecs(lock(&self.settings).audio_passthrough);
            let _ = self.mpv.set_property_string("audio-spdif", codecs);
            let _ = self.update_dialogue_filter(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(output: Option<Output>, waited: u64) -> Probe {
        Probe {
            wanted: true,
            bitstream_decoder: true,
            output,
            waited: Duration::from_secs(waited),
        }
    }

    #[test]
    fn the_watch_reads_mpv_once_a_second_and_a_rearm_reads_at_once() {
        let t0 = Instant::now();
        let mut w = BitstreamWatch::default();
        assert!(w.due(t0));
        assert!(!w.due(t0 + Duration::from_millis(900)));
        assert!(w.due(t0 + CHECK_EVERY));
        w.rearm();
        assert!(w.due(t0 + CHECK_EVERY));
    }

    #[test]
    fn a_device_that_went_away_after_it_took_the_bitstream_is_noticed() {
        // The check goes on after a device took the bitstream: the null output then decodes.
        assert_eq!(decide(probe(Some(Output::Device), 0)), Verdict::Keep);
        assert_eq!(decide(probe(Some(Output::Null), 0)), Verdict::Decode);
        assert_eq!(decide(probe(None, 4)), Verdict::Decode);
    }

    #[test]
    fn audio_that_starts_late_is_still_judged() {
        // No bitstream decoder yet at 10 s: nothing to decide; once it runs without an output
        // for the grace time it is.
        let plain = Probe {
            bitstream_decoder: false,
            ..probe(None, 0)
        };
        assert_eq!(decide(plain), Verdict::Keep);
        assert_eq!(decide(probe(None, 3)), Verdict::Decode);
    }

    #[test]
    fn a_device_that_took_the_bitstream_keeps_it() {
        assert_eq!(decide(probe(Some(Output::Device), 0)), Verdict::Keep);
    }

    #[test]
    fn the_null_output_is_not_a_receiver() {
        assert_eq!(decide(probe(Some(Output::Null), 0)), Verdict::Decode);
    }

    #[test]
    fn an_output_that_does_not_come_is_waited_for_then_given_up() {
        assert_eq!(decide(probe(None, 0)), Verdict::Wait);
        assert_eq!(decide(probe(None, 2)), Verdict::Wait);
        assert_eq!(decide(probe(None, 3)), Verdict::Decode);
    }

    #[test]
    fn the_dialogue_filter_comes_back_with_decoded_audio_and_goes_for_a_retry() {
        // Option on, bitstream tried: no filter. After the fallback: filter allowed again.
        assert!(holds_bitstream(true, false));
        assert!(!holds_bitstream(true, true));
        // Option off: never held.
        assert!(!holds_bitstream(false, false));
        assert!(!holds_bitstream(false, true));
    }

    #[test]
    fn a_load_that_fell_back_is_not_judged_again_until_the_user_asks_again() {
        // `wanted` is the option on and the load not declined: after a fallback it is false, so
        // the watch cannot loop; a retry makes it true once, and the verdict is one decision.
        let declined = Probe {
            wanted: holds_bitstream(true, true),
            ..probe(Some(Output::Null), 9)
        };
        assert_eq!(decide(declined), Verdict::Keep);
        let retried = Probe {
            wanted: holds_bitstream(true, false),
            ..probe(Some(Output::Null), 0)
        };
        assert_eq!(decide(retried), Verdict::Decode);
        // A device that takes the retried bitstream is kept.
        let accepted = Probe {
            wanted: true,
            ..probe(Some(Output::Device), 0)
        };
        assert_eq!(decide(accepted), Verdict::Keep);
    }

    #[test]
    fn nothing_is_decided_without_the_option_or_for_audio_that_is_decoded_anyway() {
        let off = Probe {
            wanted: false,
            ..probe(Some(Output::Null), 9)
        };
        assert_eq!(decide(off), Verdict::Keep);
        // A file whose codec cannot be a bitstream (AAC) or has no audio.
        let plain = Probe {
            bitstream_decoder: false,
            ..probe(None, 9)
        };
        assert_eq!(decide(plain), Verdict::Keep);
    }
}
