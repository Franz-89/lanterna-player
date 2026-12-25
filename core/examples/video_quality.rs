//! Measures the video encoders of the converter: quality (SSIM, PSNR, PSNR of the dark parts), size and time.
//!
//! `cargo run --release -p lanterna-core --example video_quality -- <ffmpeg> <work dir> [options]`
//!
//! `<ffmpeg>` is the one that is measured. The four clips (film, grain, screen, sport: 10 s, 1080p, H.264)
//! are synthetic: camera moves, noise and moving text over the pictures of `video/public/stills`. They are
//! made once in the work directory by another `ffmpeg` with libx264 and drawtext (`--gen`, default `ffmpeg`
//! on the path), and each is both the source and the reference. Figures from real footage will differ.
//!
//! Options:
//! - `--encoders amf,nvenc,vaapi,mf,vt,svt` (default: amf,mf,svt on Windows)
//! - `--codecs h264,hevc,hevc10,av1` (`av1` is what `svt` makes)
//! - `--levels high,medium,small`
//! - `--clips film,grain,screen,sport`
//! - `--runs <n>`: encodes each candidate n times, alternating them, and prints the median time
//! - `--try "<label>=<arguments>"` (repeatable): measures these instead of the pinned arguments; `{cap}` is
//!   replaced by 1.5 times the bitrate of the clip
//! - `--hdr4k`: the clips are 3840x2160 HEVC 10-bit HDR10 (needs libx265 and zscale in `--gen`)
//! - `--font <file>`: the font of the screen clip
//!
//! The table has one line for each candidate, codec, level and clip: `x` is the size against the source,
//! `cpu` the processor seconds of `ffmpeg`, `cores` how many it kept busy.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

// The module under measure is private to the library: it is compiled here a second time, with the two
// names it takes from the crate.
mod media {
    pub mod encoders {
        pub use lanterna_core::media::encoders::{HwEncoder, OutVideo};
    }
}
mod convert {
    pub use lanterna_core::convert::Quality;
}
#[path = "../src/convert/video/quality.rs"]
mod quality;

use convert::Quality;
use media::encoders::{HwEncoder, OutVideo};
use quality::{Encoder, quality_args};

const CLIPS: [&str; 4] = ["film", "grain", "screen", "sport"];
const SECONDS: u32 = 10;

struct Options {
    ffmpeg: PathBuf,
    work: PathBuf,
    generator: String,
    encoders: Vec<String>,
    codecs: Vec<String>,
    levels: Vec<Quality>,
    clips: Vec<String>,
    runs: usize,
    tries: Vec<(String, String)>,
    hdr4k: bool,
    font: String,
}

fn options() -> Options {
    let mut args = std::env::args().skip(1);
    let usage = "usage: video_quality <ffmpeg> <work dir> [options]; see the header of the example";
    let ffmpeg = PathBuf::from(args.next().expect(usage));
    let work = PathBuf::from(args.next().expect(usage));
    let list = |s: &str| s.split(',').map(str::to_string).collect::<Vec<_>>();
    let defaults = if cfg!(windows) {
        "amf,mf,svt"
    } else if cfg!(target_os = "macos") {
        "vt,svt"
    } else {
        "vaapi,svt"
    };
    let font = if cfg!(windows) {
        "C:/Windows/Fonts/consola.ttf"
    } else if cfg!(target_os = "macos") {
        "/System/Library/Fonts/Menlo.ttc"
    } else {
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"
    };
    let mut o = Options {
        ffmpeg,
        work,
        generator: "ffmpeg".into(),
        encoders: list(defaults),
        codecs: list("h264,hevc,av1"),
        levels: vec![Quality::High, Quality::Medium, Quality::Small],
        clips: CLIPS.map(str::to_string).to_vec(),
        runs: 1,
        tries: Vec::new(),
        hdr4k: false,
        font: font.into(),
    };
    while let Some(name) = args.next() {
        if name == "--hdr4k" {
            o.hdr4k = true;
            continue;
        }
        let value = args.next().expect(usage);
        match name.as_str() {
            "--gen" => o.generator = value,
            "--encoders" => o.encoders = list(&value),
            "--codecs" => o.codecs = list(&value),
            "--levels" => {
                o.levels = list(&value)
                    .iter()
                    .map(|id| Quality::from_id(id).expect(usage))
                    .collect()
            }
            "--clips" => o.clips = list(&value),
            "--runs" => o.runs = value.parse().expect(usage),
            "--try" => {
                let (label, rest) = value.split_once('=').expect(usage);
                o.tries.push((label.into(), rest.into()));
            }
            "--font" => o.font = value,
            _ => panic!("{usage}"),
        }
    }
    o
}

fn encoder_of(name: &str) -> Encoder {
    match name {
        "amf" => Encoder::Hardware(HwEncoder::Amf),
        "nvenc" => Encoder::Hardware(HwEncoder::Nvenc),
        "vaapi" => Encoder::Hardware(HwEncoder::Vaapi),
        "mf" => Encoder::Hardware(HwEncoder::MediaFoundation),
        "vt" => Encoder::Hardware(HwEncoder::VideoToolbox),
        "svt" => Encoder::SvtAv1,
        _ => panic!("unknown encoder {name}"),
    }
}

/// Runs `ffmpeg` and gives back what it printed, or the last lines of it when it failed.
fn run(ffmpeg: &Path, args: &[String]) -> Result<String, String> {
    let out = Command::new(ffmpeg)
        .args(["-hide_banner", "-nostdin", "-y"])
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    if out.status.success() {
        Ok(text)
    } else {
        let mut last: Vec<&str> = text.lines().rev().take(6).collect();
        last.reverse();
        Err(last.join("\n"))
    }
}

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_string).collect()
}

/// The filter graph and inputs that draw one clip at 1920x1080.
fn scene(name: &str, font: &str, work: &Path) -> (Vec<String>, String, u32) {
    // A picture repeated at the frame rate of its clip.
    let still = |file: &str, fps: &str| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../video/public/stills")
            .join(file);
        ["-framerate", fps, "-loop", "1", "-i"]
            .map(str::to_string)
            .into_iter()
            .chain([path.to_string_lossy().into_owned()])
            .collect::<Vec<_>>()
    };
    match name {
        // A slow camera move over a dark scene with something crossing it, and a little sensor noise.
        "film" => (
            [still("02-train.jpg", "24"), still("05-ocean.jpg", "24")].concat(),
            "[0]scale=2304:1296,format=yuv444p,crop=1920:1080:x='t*36':y='t*18'[bg];\
             [1]scale=960:540,format=yuv444p,crop=420:300:x='100+t*30':y=120[fg];\
             [bg][fg]overlay=x='200+t*90':y=640,noise=alls=4:allf=t+u"
                .into(),
            24,
        ),
        // Darker than the picture and strongly grainy.
        "grain" => (
            still("03-lighthouse.jpg", "24"),
            "[0]scale=2112:1188,format=yuv444p,crop=1920:1080:x='t*19':y='54+40*sin(t/2)',\
             eq=brightness=-0.08,noise=alls=9:allf=t+u"
                .into(),
            24,
        ),
        // A page of text that scrolls in jumps, a ticker and a moving pointer.
        "screen" => {
            let page: String = (1..400)
                .map(|n| {
                    format!(
                        "{n:4}  fn step_{n}(queue: &mut Queue, limit: usize) -> Option<Entry> {{ \
                         queue.take(limit % {}) }}\n",
                        n * 7 % 97 + 1
                    )
                })
                .collect();
            std::fs::write(work.join("page.txt"), page).expect("cannot write the page");
            let font = font.replace(':', "\\:");
            let page = work
                .join("page.txt")
                .to_string_lossy()
                .replace('\\', "/")
                .replace(':', "\\:");
            (
                words("-f lavfi -i color=c=0x1e1e1e:s=1920x1080:r=30"),
                format!(
                    "[0]drawtext=fontfile='{font}':textfile='{page}':expansion=none:fontsize=22:fontcolor=0xd4d4d4:\
                     line_spacing=8:x=300:y='80-floor(max(0,t-2)*4)*90-min(t,2)*30',\
                     drawbox=x=0:y=0:w=270:h=1080:color=0x252526:t=fill,\
                     drawbox=x=0:y=0:w=1920:h=60:color=0x3c3c3c:t=fill,\
                     drawtext=fontfile='{font}':text='Explorer   src   core   media   convert':\
                     fontsize=20:fontcolor=white:x=24:y=20,\
                     drawtext=fontfile='{font}':text='Build finished, 214 tests passed, 0 failed':\
                     fontsize=26:fontcolor=0x4ec9b0:x='1920-t*240':y=1030,\
                     drawbox=x='600+500*sin(t)':y='500+300*cos(t*1.7)':w=14:h=22:color=white:t=fill"
                ),
                30,
            )
        }
        // Fast pans, roll, and a second layer crossing the picture.
        "sport" => (
            [still("05-ocean.jpg", "30"), still("04-desert.jpg", "30")].concat(),
            "[0]scale=2880:1620,format=yuv444p,rotate='0.08*sin(2*PI*t*0.9)',\
             crop=1920:1080:x='480+420*sin(2*PI*t*0.7)':y='270+200*sin(2*PI*t*1.1)'[bg];\
             [1]scale=960:540,format=yuv444p,crop=360:360:x=300:y=150[fg];\
             [bg][fg]overlay=x='mod(t*1100,2300)-360':y='360+260*sin(2*PI*t)',noise=alls=5:allf=t+u"
                .into(),
            30,
        ),
        _ => panic!("unknown clip {name}"),
    }
}

/// The clip of that name, made when it is not there yet.
fn clip(o: &Options, name: &str) -> PathBuf {
    let suffix = if o.hdr4k { "-hdr4k" } else { "" };
    let path = o.work.join(format!("{name}{suffix}.mp4"));
    if path.exists() {
        return path;
    }
    let (inputs, mut graph, fps) = scene(name, &o.font, &o.work);
    let mut args: Vec<String> = words("-v error");
    args.extend(inputs);
    // The pictures are JPEG, in full range; videos are mostly limited range BT.709.
    graph.push_str(",scale=out_range=tv:out_color_matrix=bt709,format=yuv444p");
    let codec = if o.hdr4k {
        graph.push_str(
            ",zscale=w=3840:h=2160:min=bt709:tin=bt709:pin=bt709:\
             m=2020_ncl:t=smpte2084:p=2020:npl=203,format=yuv420p10le",
        );
        "-c:v libx265 -preset fast -crf 18 -x265-params log-level=error:colorprim=bt2020:\
         transfer=smpte2084:colormatrix=bt2020nc -tag:v hvc1"
    } else {
        graph.push_str(",format=yuv420p");
        "-c:v libx264 -preset medium -crf 18 -color_range tv -colorspace bt709 \
         -color_primaries bt709 -color_trc bt709"
    };
    args.extend(["-filter_complex".into(), graph]);
    args.extend([
        "-t".into(),
        SECONDS.to_string(),
        "-r".into(),
        fps.to_string(),
    ]);
    args.extend(words(codec));
    let part = o.work.join(format!("{name}{suffix}.part.mp4"));
    args.push(part.to_string_lossy().into_owned());
    run(Path::new(&o.generator), &args).unwrap_or_else(|e| panic!("cannot make {name}: {e}"));
    std::fs::rename(part, &path).expect("cannot name the clip");
    path
}

struct Timing {
    wall: f64,
    cpu: f64,
}

/// One encode, timed by `ffmpeg` itself.
fn encode(
    o: &Options,
    source: &Path,
    name: &str,
    pixels: &str,
    args: &[String],
    out: &Path,
) -> Result<Timing, String> {
    let mut all = words("-v info -benchmark");
    // VA-API encodes frames that are on the GPU, of the default device.
    let upload = if name.ends_with("_vaapi") {
        all.extend(words("-init_hw_device vaapi=va -filter_hw_device va"));
        ",hwupload"
    } else {
        ""
    };
    all.push("-i".into());
    all.push(source.to_string_lossy().into_owned());
    all.extend([
        "-an".into(),
        "-vf".into(),
        format!("format={pixels}{upload}"),
    ]);
    all.extend(["-c:v".into(), name.to_string()]);
    all.extend(args.iter().cloned());
    all.push(out.to_string_lossy().into_owned());
    let log = run(&o.ffmpeg, &all)?;
    let value = |key: &str| -> f64 {
        log.lines()
            .filter(|l| l.starts_with("bench:"))
            .flat_map(str::split_whitespace)
            .find_map(|w| w.strip_prefix(key))
            .and_then(|v| v.trim_end_matches('s').parse().ok())
            .unwrap_or(0.0)
    };
    Ok(Timing {
        wall: value("rtime="),
        cpu: value("utime=") + value("stime="),
    })
}

struct Score {
    ssim: f64,
    psnr: f64,
    dark: f64,
}

/// Compares a converted file with its source.
fn score(o: &Options, out: &Path, source: &Path, ten_bit: bool) -> Result<Score, String> {
    let (format, dark) = if ten_bit {
        ("yuv420p10le", 256)
    } else {
        ("yuv420p", 64)
    };
    let graph = format!(
        "[0:v]settb=AVTB,setpts=N,format={format},split=3[a][b][c];\
         [1:v]settb=AVTB,setpts=N,format={format},split=3[d][e][f];\
         [a][d]ssim@all,scale=64:36[x];[b][e]psnr@all,scale=64:36[y];\
         [c]lutyuv=y='min(val,{dark})'[g];[f]lutyuv=y='min(val,{dark})'[h];\
         [g][h]psnr@dark,scale=64:36[z]"
    );
    let mut args = words("-v info -i");
    args.push(out.to_string_lossy().into_owned());
    args.push("-i".into());
    args.push(source.to_string_lossy().into_owned());
    args.extend(["-filter_complex".into(), graph]);
    args.extend(words("-map [x] -map [y] -map [z] -c:v mjpeg -f matroska"));
    args.push(o.work.join("metrics.mkv").to_string_lossy().into_owned());
    let log = run(&o.ffmpeg, &args)?;
    let value = |filter: &str, key: &str| -> f64 {
        log.lines()
            .filter(|l| l.contains(filter))
            .flat_map(str::split_whitespace)
            .find_map(|w| w.strip_prefix(key))
            .and_then(|v| v.parse().ok())
            .unwrap_or(f64::NAN)
    };
    Ok(Score {
        ssim: value("[ssim@all", "All:"),
        psnr: value("[psnr@all", "average:"),
        dark: value("[psnr@dark", "average:"),
    })
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

/// One candidate of the table.
struct Candidate {
    label: String,
    encoder: &'static str,
    args: Vec<String>,
}

fn main() {
    let o = options();
    std::fs::create_dir_all(&o.work).expect("cannot make the work directory");
    let clips: BTreeMap<&str, PathBuf> =
        o.clips.iter().map(|c| (c.as_str(), clip(&o, c))).collect();
    println!(
        "{:<26} {:<6} {:<6} {:<6} {:>7} {:>6} {:>6} {:>7} {:>5} {:>6} {:>6} {:>5}",
        "candidate",
        "codec",
        "level",
        "clip",
        "SSIM",
        "PSNR",
        "dark",
        "MB",
        "x",
        "fps",
        "cpu",
        "cores"
    );
    for codec in &o.codecs {
        // H.264 is not made in 10-bit, so it cannot keep the HDR of these clips.
        if o.hdr4k && codec == "h264" {
            continue;
        }
        let ten_bit = codec == "hevc10" || o.hdr4k;
        let out_video = if codec == "h264" {
            OutVideo::H264
        } else {
            OutVideo::Hevc
        };
        for &level in &o.levels {
            for (clip_name, source) in &clips {
                let source_bytes = std::fs::metadata(source).expect("no clip").len();
                let bitrate = source_bytes * 8 / u64::from(SECONDS);
                let mut candidates = Vec::new();
                for id in &o.encoders {
                    let encoder = encoder_of(id);
                    if (encoder == Encoder::SvtAv1) != (codec == "av1") {
                        continue;
                    }
                    let name = match encoder {
                        Encoder::Hardware(hw) => hw.ffmpeg_name(out_video),
                        Encoder::SvtAv1 => "libsvtav1",
                    };
                    if o.tries.is_empty() {
                        let args: Vec<OsString> =
                            quality_args(encoder, out_video, ten_bit, level, Some(bitrate));
                        candidates.push(Candidate {
                            label: id.clone(),
                            encoder: name,
                            args: args
                                .iter()
                                .map(|a| a.to_string_lossy().into_owned())
                                .collect(),
                        });
                    }
                    for (label, line) in &o.tries {
                        candidates.push(Candidate {
                            label: label.clone(),
                            encoder: name,
                            args: words(&line.replace("{cap}", &(bitrate * 3 / 2).to_string())),
                        });
                    }
                }
                let pixels = match (codec.as_str(), ten_bit) {
                    ("av1", true) => "yuv420p10le",
                    ("av1", false) => "yuv420p",
                    (_, true) => "p010le",
                    (_, false) => "nv12",
                };
                let mut timings: Vec<Result<Vec<Timing>, String>> =
                    candidates.iter().map(|_| Ok(Vec::new())).collect();
                for _ in 0..o.runs.max(1) {
                    for (i, candidate) in candidates.iter().enumerate() {
                        let out = o.work.join(format!("out-{i}.mp4"));
                        let result =
                            encode(&o, source, candidate.encoder, pixels, &candidate.args, &out);
                        match (result, &mut timings[i]) {
                            (Ok(t), Ok(list)) => list.push(t),
                            (Err(e), slot) => *slot = Err(e),
                            _ => {}
                        }
                    }
                }
                for (i, (candidate, timing)) in candidates.iter().zip(timings).enumerate() {
                    let head = format!(
                        "{:<26} {:<6} {:<6} {:<6}",
                        candidate.label,
                        codec,
                        level.id(),
                        clip_name
                    );
                    let out = o.work.join(format!("out-{i}.mp4"));
                    let measured = timing.and_then(|t| Ok((score(&o, &out, source, ten_bit)?, t)));
                    match measured {
                        Ok((s, t)) => {
                            let bytes = std::fs::metadata(&out).expect("no output").len();
                            let frames = if matches!(*clip_name, "film" | "grain") {
                                24.0
                            } else {
                                30.0
                            } * f64::from(SECONDS);
                            let wall = median(t.iter().map(|t| t.wall).collect());
                            let cpu = median(t.iter().map(|t| t.cpu).collect());
                            println!(
                                "{head} {:>7.4} {:>6.2} {:>6.2} {:>7.2} {:>5.2} {:>6.0} {:>6.1} {:>5.1}",
                                s.ssim,
                                s.psnr,
                                s.dark,
                                bytes as f64 / 1e6,
                                bytes as f64 / source_bytes as f64,
                                frames / wall,
                                cpu,
                                cpu / wall
                            );
                        }
                        Err(e) => println!("{head} failed: {}", e.replace('\n', " | ")),
                    }
                }
            }
        }
    }
}
