//! The `ffmpeg` arguments of a video plan.

use std::ffi::OsString;
use std::path::Path;

use super::super::Format;
use super::super::read::Colour;
use super::quality::{Encoder, quality_args};
use super::{AudioAction, Deinterlace, Scale, VideoAction, VideoEncode, VideoPlan};
use crate::cast::media::{Container, VideoCodec};
use crate::media::encoders::{Host, HwEncoder, OutVideo, VAAPI_DEVICE, decode_args, pixel_format};

#[cfg(test)]
mod tests;

/// What `ffmpeg` is given before the input and after it; the output follows.
#[derive(Debug, Default, PartialEq, Eq)]
pub(in crate::convert) struct Args {
    pub input: Vec<OsString>,
    pub output: Vec<OsString>,
}

fn add(args: &mut Vec<OsString>, values: &[&str]) {
    args.extend(values.iter().map(OsString::from));
}

/// Whether the decoder of the graphics card is used for this picture: where reading it there was
/// measured to be quicker than on the processor, unless it has hung.
pub(in crate::convert) fn decodes_on_card(plan: &VideoPlan) -> bool {
    match &plan.video {
        // The pictures of an unrolled video come from core.
        Some(VideoAction::Encode(encode)) => {
            plan.unroll.is_none()
                && matches!(encode.encoder, Encoder::Hardware(_))
                && quicker_on_card(encode)
                && !plan.spares_decoder
        }
        _ => false,
    }
}

/// Measured with AMF on a Ryzen 5 3600 and an RX 6700 XT, seconds by processor and card: H.264 was
/// quicker on the processor (1080p 4.1 and 7.0, 4K 10.4 and 13.5), as was HEVC at 1080p (4.9 and
/// 9.5 at 8 bit, 3.2 both at 10 bit). HEVC at 4K was a tie at 15 Mbit/s (6.3 and 6.4) and quicker
/// on the card at 60 Mbit/s (11.5 and 7.0; two at once 17.8 and 15.1).
fn quicker_on_card(encode: &VideoEncode) -> bool {
    encode.source_codec == VideoCodec::Hevc && encode.above_1080p()
}

/// The arguments of `plan`. `on_card` reads the picture with the decoder of the graphics card.
/// `matrix` says that the source turns or mirrors its picture.
/// `attached` are the files of the pictures that Matroska takes as attachments, each with its type,
/// its path written with `/` and its name the one the new file is to say.
pub(in crate::convert) fn args(
    plan: &VideoPlan,
    host: Host,
    on_card: bool,
    matrix: bool,
    attached: &[(&str, &str)],
) -> Args {
    let mut input = Vec::new();
    let mut output = Vec::new();
    let format = plan.format;
    let quicktime = matches!(format, Format::Mp4 | Format::Mov);

    let copied = matches!(plan.video, Some(VideoAction::Copy { .. }));
    // AVI says no times, which a copy needs.
    if copied && plan.source == Container::Avi {
        add(&mut input, &["-fflags", "+genpts"]);
    }
    if let Some(VideoAction::Encode(encode)) = &plan.video
        && let Encoder::Hardware(hardware) = encode.encoder
    {
        if on_card {
            input.extend(
                decode_args(host, Some(hardware), false)
                    .into_iter()
                    .map(OsString::from),
            );
        } else if hardware == HwEncoder::Vaapi {
            // The encoder needs the device whoever decodes.
            add(&mut input, &VAAPI_DEVICE);
        }
    }

    if let Some(VideoAction::Encode(encode)) = &plan.video {
        let unturned = unturned(encode.stream, encode.deinterlace, encode.rotation);
        input.extend(unturned.into_iter().map(OsString::from));
    }

    // The mark of a sphere and the record of Dolby Vision go into MP4 only when asked.
    let dolby = matches!(
        plan.video,
        Some(VideoAction::Copy {
            dolby_vision: Some(_),
            ..
        })
    );
    let unofficial = format == Format::Mp4 && (plan.spherical || dolby);

    let video = plan.video.as_ref().map(|action| match action {
        VideoAction::Copy { stream, .. } | VideoAction::Encode(VideoEncode { stream, .. }) => {
            *stream
        }
    });
    match (&plan.unroll, video) {
        // The pictures of the sphere are a second input.
        (Some(_), _) => add(
            &mut output,
            &["-f", "matroska", "-i", "pipe:0", "-map", "1:0"],
        ),
        (None, Some(stream)) => add(&mut output, &["-map", &format!("0:{stream}")]),
        (None, None) => {}
    }
    // The cover is a picture stream of its own, after the video.
    let cover_at = usize::from(video.is_some());
    let cover = plan.cover.as_ref().filter(|_| format != Format::Mkv);
    if let Some(cover) = cover {
        add(&mut output, &["-map", &cover.stream]);
    }
    for action in &plan.audio {
        let (AudioAction::Copy { stream } | AudioAction::Encode { stream, .. }) = action;
        add(&mut output, &["-map", &format!("0:{stream}")]);
    }
    for subtitle in &plan.subtitles {
        add(&mut output, &["-map", &format!("0:{}", subtitle.stream)]);
    }
    for stream in &plan.data {
        add(&mut output, &["-map", &format!("0:{stream}")]);
    }
    if format == Format::Mkv {
        // The fonts.
        add(&mut output, &["-map", "0:t?", "-c:t", "copy"]);
    }

    match &plan.video {
        Some(VideoAction::Copy { codec, .. }) => {
            add(&mut output, &["-c:v:0", "copy"]);
            // MP4 and MOV want this tag. Matroska writes none, but FFmpeg refuses to copy the `dvh1`
            // of Dolby Vision into it.
            if *codec == VideoCodec::Hevc {
                add(&mut output, &["-tag:v:0", "hvc1"]);
            }
        }
        Some(VideoAction::Encode(encode)) => {
            encoded(&mut output, encode, matrix, plan.spherical, quicktime);
            // A constant rate, in whose time base the times stay exact.
            if let Some(unroll) = &plan.unroll {
                let (pictures, seconds) = unroll.rate;
                let base = format!("{seconds}/{pictures}");
                add(&mut output, &["-enc_time_base:v:0", &base]);
            }
        }
        None => {}
    }
    if cover.is_some() {
        let codec = format!("-c:v:{cover_at}");
        let disposition = format!("-disposition:v:{cover_at}");
        add(&mut output, &[&codec, "copy", &disposition, "attached_pic"]);
    }
    for (n, action) in plan.audio.iter().enumerate() {
        match action {
            AudioAction::Copy { .. } => add(&mut output, &[&format!("-c:a:{n}"), "copy"]),
            // Names and values in turn.
            AudioAction::Encode { args, .. } => {
                for pair in args.as_chunks::<2>().0 {
                    let mut name = pair[0].clone();
                    name.push(format!(":{n}"));
                    output.extend([name, pair[1].clone()]);
                }
            }
        }
    }
    for (n, subtitle) in plan.subtitles.iter().enumerate() {
        add(&mut output, &[&format!("-c:s:{n}"), subtitle.to.codec()]);
    }
    if !plan.data.is_empty() {
        add(&mut output, &["-c:d", "copy"]);
    }
    for (path, mime) in attached {
        add(&mut output, &["-attach", path]);
        let name = Path::new(path).file_name().unwrap_or_default();
        let of_it = format!("-metadata:s:m:filename:{}", name.to_string_lossy());
        add(&mut output, &[&of_it, &format!("mimetype={mime}")]);
    }
    if unofficial {
        add(&mut output, &["-strict", "unofficial"]);
    }
    let muxer = match format {
        Format::Mp4 => "mp4",
        Format::Mov => "mov",
        Format::WebM => "webm",
        _ => "matroska",
    };
    // A pass of its own that moves the index to the front, for playing from a network disk.
    if quicktime {
        add(&mut output, &["-movflags", "+faststart"]);
    }
    add(&mut output, &["-f", muxer]);
    Args { input, output }
}

/// The input arguments that keep `ffmpeg` from turning a picture the filters turn. An interlaced
/// one is turned by the filters, after its fields are joined: `ffmpeg` is told that it is upright,
/// which also takes the turn out of the new header. Any other it turns by itself, mirrored too.
pub(super) fn unturned(stream: i64, deinterlace: Deinterlace, rotation: u16) -> Vec<String> {
    match turning(deinterlace, rotation) {
        Some(_) => vec![format!("-display_rotation:{stream}"), "0".into()],
        None => Vec::new(),
    }
}

/// One picture for each pair of fields: the frame rate does not change.
pub(super) fn deinterlacing(deinterlace: Deinterlace) -> Option<&'static str> {
    match deinterlace {
        Deinterlace::No => None,
        // The others go on as they are, at no cost that could be measured.
        Deinterlace::Marked => Some("bwdif=mode=send_frame:deint=interlaced"),
        Deinterlace::Every => Some("bwdif=mode=send_frame"),
    }
}

/// The filter that turns the picture, where the filters do it and not `ffmpeg` before them.
pub(super) fn turning(deinterlace: Deinterlace, rotation: u16) -> Option<&'static str> {
    let by_filters = deinterlace == Deinterlace::Every;
    match rotation {
        90 if by_filters => Some("transpose=clock"),
        180 if by_filters => Some("hflip,vflip"),
        270 if by_filters => Some("transpose=cclock"),
        _ => None,
    }
}

/// The arguments of the encoded picture, which is to stay a `sphere`.
fn encoded(
    output: &mut Vec<OsString>,
    encode: &VideoEncode,
    matrix: bool,
    sphere: bool,
    quicktime: bool,
) {
    let name = match encode.encoder {
        Encoder::Hardware(hardware) => hardware.ffmpeg_name(encode.codec),
        Encoder::SvtAv1 => "libsvtav1",
    };
    add(output, &["-c:v:0", name]);
    output.extend(quality_args(
        encode.encoder,
        encode.codec,
        encode.ten_bit,
        encode.quality,
        encode.told_bitrate(),
        Some(encode.pixels_per_second),
    ));
    let level = encode.threads.and_then(|threads| threads.level);
    let more: Vec<String> = [
        level.map(|level| format!("lp={level}")),
        encode
            .told
            .map(|told| format!("fps-num={}:fps-denom=1", told.fps)),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !more.is_empty() {
        add(output, &["-svtav1-params", &more.join(":")]);
    }
    let mut filters = Vec::new();
    filters.extend(deinterlacing(encode.deinterlace).map(String::from));
    filters.extend(turning(encode.deinterlace, encode.rotation).map(String::from));
    // A vertical flip, by these filters or by `ffmpeg` itself, hands on pictures with their lines
    // backwards, which SVT-AV1 refuses.
    // Not every mirror shows in the rotation, so any matrix of the source counts.
    if encode.encoder == Encoder::SvtAv1 && matrix {
        filters.push("copy".into());
    }
    // The encoders take even sides only.
    filters.push("crop=trunc(iw/2)*2:trunc(ih/2)*2:0:0".into());
    let mut colour = encode.colour;
    // Media Foundation marks a full range as limited without converting it.
    let limited = encode.encoder == Encoder::Hardware(HwEncoder::MediaFoundation);
    if limited && colour.unscaled {
        colour.range = Some("tv");
    }
    // The encoders write what the frames say, and AMF makes it up when they say nothing. Before any
    // scaler, which refuses the names it does not know, and marks by itself what it changes.
    filters.extend(set_colours(colour));
    if let Some(scale) = encode.scale.filter(|_| !sphere) {
        filters.push(scaling(scale));
        // The scaler writes a shape of the pixels that makes up for the rounding: square ones are
        // left square.
        filters.push("setsar=r='if(lt(abs(sar-1),0.01),1,sar)':max=65535".into());
    }
    // Red, green and blue become luma and chroma by the matrix a player takes for this size.
    if colour.rgb {
        let small = encode.width < 1280 && encode.height <= 576;
        colour.matrix = Some(if small { "smpte170m" } else { "bt709" });
        colour.range = Some("tv");
        let matrix = colour.matrix.unwrap_or_default();
        filters.push(format!("scale=out_color_matrix={matrix}:out_range=tv"));
    }
    // The scaler drops the mark of a sphere. The crop and the overlay keep it: the small picture
    // is laid over all of a piece of its own size cut from the large one. The piece is sized as the
    // scaler sizes it, from the frames, which may be turned by now.
    if let Some(scale) = encode.scale.filter(|_| sphere) {
        let (pixels, format) = match encode.ten_bit {
            true => ("yuv420p10le", "yuv420p10"),
            false => ("yuv420p", "yuv420"),
        };
        let small = scaling(scale);
        let (width, height) = (scaled(scale, "iw"), scaled(scale, "ih"));
        filters.push(format!(
            "format={pixels},split[large][copy];[copy]{small}[small];\
             [large]crop=w={width}:h={height}:x=0:y=0[under];\
             [under][small]overlay=format={format}"
        ));
    }
    let pixels = match encode.encoder {
        Encoder::Hardware(hardware) => pixel_format(hardware, encode.ten_bit),
        Encoder::SvtAv1 if encode.ten_bit => "yuv420p10le",
        Encoder::SvtAv1 => "yuv420p",
    };
    if limited && !colour.unscaled {
        filters.push("scale=out_range=limited".into());
        colour.range = Some("tv");
    }
    if !colour.unscaled {
        filters.push(format!("format={pixels}"));
    }
    if encode.encoder == Encoder::Hardware(HwEncoder::Vaapi) {
        filters.push("hwupload".into());
    }
    add(output, &["-filter:v:0", &filters.join(",")]);
    // The times of the source as they are: with the time base of the frame rate, which the encoder
    // would take, pictures that come closer together than that are dropped.
    add(
        output,
        &["-fps_mode:v:0", "vfr", "-enc_time_base:v:0", "demux"],
    );
    // AMF writes no matrix into H.264 whatever the frames say, and VideoToolbox no colour into HEVC
    // that it has no name for. The filter fails on HEVC of AMF, which writes them all.
    let filter = match (encode.encoder, encode.codec) {
        (Encoder::SvtAv1, _) => None,
        (_, OutVideo::H264) => Some("h264_metadata"),
        (Encoder::Hardware(HwEncoder::VideoToolbox), OutVideo::Hevc) => Some("hevc_metadata"),
        (_, OutVideo::Hevc) => None,
    };
    if let (Some(filter), Some(said)) = (filter, by_number(colour)) {
        add(output, &["-bsf:v:0", &format!("{filter}={said}")]);
    }
    // The Dolby Vision data is not carried over to AV1.
    if encode.encoder == Encoder::SvtAv1 {
        add(output, &["-dolbyvision:v:0", "0"]);
    }
    if quicktime && encode.encoder != Encoder::SvtAv1 && encode.codec == OutVideo::Hevc {
        add(output, &["-tag:v:0", "hvc1"]);
    }
}

/// The filter that makes the picture smaller. Both sides by the same factor, so that it is the same
/// whichever way the picture is turned by then. It keeps the matrix, the range and the place of the
/// chroma.
fn scaling(scale: Scale) -> String {
    format!(
        "scale=w={}:h={}:flags=lanczos+accurate_rnd+full_chroma_int",
        scaled(scale, "iw"),
        scaled(scale, "ih")
    )
}

/// A side of the new picture as a filter works it out from `side` of the frames it is given.
fn scaled(Scale { limit, longest }: Scale, side: &str) -> String {
    let by = 2 * u64::from(longest);
    format!("'max(2,round({side}*{limit}/{by})*2)'")
}

/// The filter that says `colour` of the frames; `None` when nothing is known.
pub(super) fn set_colours(colour: Colour) -> Option<String> {
    let said: Vec<String> = [
        ("range", colour.range),
        ("colorspace", colour.matrix),
        ("color_primaries", colour.primaries),
        ("color_trc", colour.transfer),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some(format!("{key}={}", value?)))
    .collect();
    (!said.is_empty()).then(|| format!("setparams={}", said.join(":")))
}

/// `colour` for the bitstream filters that write it into H.264 and HEVC, by the numbers of ITU-T H.273.
fn by_number(colour: Colour) -> Option<String> {
    let primaries = colour.primaries.and_then(|name| match name {
        "bt709" => Some(1),
        "bt470m" => Some(4),
        "bt470bg" => Some(5),
        "smpte170m" => Some(6),
        "film" => Some(8),
        "bt2020" => Some(9),
        "smpte428" => Some(10),
        "smpte431" => Some(11),
        "smpte432" => Some(12),
        "ebu3213" => Some(22),
        _ => None,
    });
    let transfer = colour.transfer.and_then(|name| match name {
        "bt709" => Some(1),
        "bt470m" => Some(4),
        "bt470bg" => Some(5),
        "smpte170m" => Some(6),
        "linear" => Some(8),
        "iec61966-2-1" => Some(13),
        "smpte2084" => Some(16),
        "smpte428" => Some(17),
        "arib-std-b67" => Some(18),
        _ => None,
    });
    let matrix = colour.matrix.and_then(|name| match name {
        "bt709" => Some(1),
        "smpte170m" => Some(6),
        "smpte240m" => Some(7),
        "ycgco" => Some(8),
        "bt2020nc" => Some(9),
        "bt2020c" => Some(10),
        "ictcp" => Some(14),
        _ => None,
    });
    let range = colour.range.map(|name| u8::from(name == "pc"));
    let said: Vec<String> = [
        ("colour_primaries", primaries),
        ("transfer_characteristics", transfer),
        ("matrix_coefficients", matrix),
        ("video_full_range_flag", range),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some(format!("{key}={}", value?)))
    .collect();
    (!said.is_empty()).then(|| said.join(":"))
}
