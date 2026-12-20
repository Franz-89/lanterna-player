use super::*;

#[test]
fn streamed_wave_data_sizes_do_not_limit_the_reader() {
    for (size, expected) in [(0u32, u64::MAX), (u32::MAX, u64::MAX), (32, 32)] {
        let mut header = b"RIFF\xff\xff\xff\xffWAVELIST\x01\0\0\0\0\0data".to_vec();
        header.extend_from_slice(&size.to_le_bytes());
        header.extend_from_slice(b"pcm");
        let mut reader = header.as_slice();
        assert_eq!(wave_pcm_length(&mut reader).unwrap(), expected);
        assert_eq!(reader, b"pcm");
    }
}

#[test]
fn the_stream_selector_prefers_the_ffmpeg_index() {
    assert_eq!(stream_selector(1, None), "0:a:1");
    assert_eq!(stream_selector(1, Some(3)), "0:3");
}
