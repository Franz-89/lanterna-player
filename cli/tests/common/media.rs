//! Small media files written byte by byte: no encoder is needed, and the tracks and the duration
//! are what the test says.

use std::path::Path;

const RATE: u32 = 8000;

/// A WAV of silence.
pub fn wav(path: &Path, seconds: u32) {
    let data = RATE * 2 * seconds;
    let mut bytes = Vec::new();
    bytes.extend(b"RIFF");
    bytes.extend((36 + data).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(RATE.to_le_bytes());
    bytes.extend((RATE * 2).to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(data.to_le_bytes());
    bytes.resize(bytes.len() + data as usize, 0);
    std::fs::write(path, bytes).unwrap();
}

/// An element of a Matroska file.
fn element(id: u32, content: &[u8]) -> Vec<u8> {
    let mut bytes: Vec<u8> = id
        .to_be_bytes()
        .into_iter()
        .skip_while(|&b| b == 0)
        .collect();
    // The size, always in eight bytes.
    let size = content.len() as u64 | 1 << 56;
    bytes.extend(size.to_be_bytes());
    bytes.extend(content);
    bytes
}

fn number(id: u32, value: u64) -> Vec<u8> {
    element(id, &value.to_be_bytes())
}

fn text(id: u32, value: &str) -> Vec<u8> {
    element(id, value.as_bytes())
}

/// A Matroska video of `seconds` with one audio track of silence for each language of `audio`;
/// of no seconds, one that holds no sound and does not say its duration.
pub fn mkv(path: &Path, seconds: u32, audio: &[&str]) {
    let header = element(
        0x1A45_DFA3,
        &[
            number(0x4286, 1),
            number(0x42F7, 1),
            number(0x42F2, 4),
            number(0x42F3, 8),
            text(0x4282, "matroska"),
            number(0x4287, 4),
            number(0x4285, 2),
        ]
        .concat(),
    );
    let mut info = number(0x2A_D7B1, 1_000_000);
    // With nothing in it the header does not say how long it is, and nothing else can.
    if seconds > 0 {
        let millis = f64::from(seconds) * 1000.0;
        info.extend(element(0x4489, &millis.to_be_bytes()));
    }
    let video = element(
        0xAE,
        &[
            number(0xD7, 1),
            number(0x73C5, 1),
            number(0x83, 1),
            text(0x86, "V_UNCOMPRESSED"),
            number(0x23_E383, 1_000_000_000),
            element(
                0xE0,
                &[
                    number(0xB0, 16),
                    number(0xBA, 16),
                    element(0x2E_B524, b"I420"),
                ]
                .concat(),
            ),
        ]
        .concat(),
    );
    let mut tracks = video;
    for (i, language) in audio.iter().enumerate() {
        let n = i as u64 + 2;
        tracks.extend(element(
            0xAE,
            &[
                number(0xD7, n),
                number(0x73C5, n),
                number(0x83, 2),
                // The first is marked as the default one.
                number(0x88, u64::from(i == 0)),
                text(0x22_B59C, language),
                text(0x86, "A_PCM/INT/LIT"),
                element(
                    0xE1,
                    &[
                        element(0xB5, &f64::from(RATE).to_be_bytes()),
                        number(0x9F, 1),
                        number(0x6264, 16),
                    ]
                    .concat(),
                ),
            ]
            .concat(),
        ));
    }
    let mut segment = element(0x1549_A966, &info);
    segment.extend(element(0x1654_AE6B, &tracks));
    for second in 0..seconds {
        let mut cluster = number(0xE7, u64::from(second) * 1000);
        let block = |track: u8, frame: &[u8]| {
            // Track, time within the cluster, the flag of a key frame.
            let mut content = vec![0x80 | track, 0, 0, 0x80];
            content.extend(frame);
            element(0xA3, &content)
        };
        cluster.extend(block(1, &[128; 384]));
        for i in 0..audio.len() {
            cluster.extend(block(i as u8 + 2, &vec![0; RATE as usize * 2]));
        }
        segment.extend(element(0x1F43_B675, &cluster));
    }
    let mut bytes = header;
    bytes.extend(element(0x1853_8067, &segment));
    std::fs::write(path, bytes).unwrap();
}
