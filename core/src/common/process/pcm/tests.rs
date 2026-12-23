use super::*;

fn line(args: Vec<OsString>) -> String {
    args.iter()
        .map(|a| a.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn a_chunk_for_the_recognition() {
    assert_eq!(
        line(pcm_args(
            OsStr::new("C:/films/a.mkv"),
            90.0,
            30.0,
            "0:a:1",
            PcmUse::Chunk
        )),
        "-nostdin -hide_banner -loglevel error -ss 90.000 -t 30.000 -i C:/films/a.mkv -map 0:a:1? -vn -sn -dn -ac 1 -ar 16000 -c:a pcm_s16le"
    );
    assert!(
        line(pcm_args(OsStr::new("x"), -5.0, 1.5, "0:a:0", PcmUse::Chunk))
            .contains("-ss 0.000 -t 1.500")
    );
}

#[test]
fn a_track_for_the_subtitle_timing() {
    assert_eq!(
        line(pcm_args(
            OsStr::new("a.mkv"),
            5.0,
            600.0,
            "0:3",
            PcmUse::Track
        )),
        "-nostdin -v error -ss 5.000 -i a.mkv -t 600.000 -map 0:3 -ac 1 -ar 16000 -af aresample=async=1:first_pts=0 -c:a pcm_s16le -map_metadata -1"
    );
}
