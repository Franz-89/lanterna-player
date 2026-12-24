use super::*;
use std::io::Cursor;

fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend(kind);
    out.extend(body);
    out
}

/// `trak > mdia > (hdlr, minf > stbl > stsd > entry)`; `entry_size` is the size the entry claims.
fn track(handler: &[u8; 4], entry_kind: &[u8; 4], entry_size: u32, count: u32) -> Vec<u8> {
    let mut hdlr = vec![0u8; 8];
    hdlr.extend(handler);
    hdlr.extend([0u8; 12]);
    let mut entry = entry_size.to_be_bytes().to_vec();
    entry.extend(entry_kind);
    entry.extend([0u8; 40]);
    let mut stsd = vec![0u8; 4];
    stsd.extend(count.to_be_bytes());
    stsd.extend(&entry[..entry.len().min(8 + 40)]);
    let stbl = boxed(b"stbl", &boxed(b"stsd", &stsd));
    let minf = boxed(b"minf", &stbl);
    let mdia = boxed(b"mdia", &[boxed(b"hdlr", &hdlr), minf].concat());
    boxed(b"trak", &mdia)
}

fn walk(bytes: &[u8], walk: Walk) -> Option<TrackEntry> {
    let len = bytes.len() as u64;
    let mut r = Cursor::new(bytes);
    let trak = box_header(&mut r, 0, len, len)?;
    track_entry(&mut r, &trak, len, &mut 0, walk)
}

#[test]
fn a_track_gives_its_handler_and_first_sample_entry() {
    let file = track(b"vide", b"avc1", 48, 1);
    let found = walk(&file, Walk::Lenient).unwrap();
    assert_eq!(found.handler, Some(*b"vide"));
    assert_eq!(found.entry.unwrap().kind, *b"avc1");
    assert!(!found.stbl.is_empty());
    assert!(walk(&file, Walk::Complete).unwrap().entry.is_some());
}

#[test]
fn a_sample_entry_that_runs_past_its_stsd_is_not_an_entry() {
    // The entry claims 4000 bytes inside an `stsd` that holds 48.
    let file = track(b"vide", b"avc1", 4000, 1);
    let found = walk(&file, Walk::Lenient).unwrap();
    assert_eq!(found.handler, Some(*b"vide"));
    assert!(found.entry.is_none());
}

#[test]
fn a_track_without_sample_entries_has_none() {
    let file = track(b"vide", b"avc1", 48, 0);
    assert!(walk(&file, Walk::Lenient).unwrap().entry.is_none());
}

#[test]
fn a_track_without_mdia_is_nothing() {
    let file = boxed(b"trak", &boxed(b"tkhd", &[0; 84]));
    assert!(walk(&file, Walk::Lenient).is_none());
}

#[test]
fn a_damaged_box_ends_a_complete_walk_and_only_shortens_a_lenient_one() {
    let mut file = track(b"vide", b"avc1", 48, 1);
    // A last box of the `mdia` that claims 100 bytes and has 8: the lists before it are intact.
    file.extend([0, 0, 0, 100]);
    file.extend(b"free");
    for at in [0, 8] {
        let size = u32::from_be_bytes(file[at..at + 4].try_into().unwrap()) + 8;
        file[at..at + 4].copy_from_slice(&size.to_be_bytes());
    }
    assert!(walk(&file, Walk::Complete).is_none());
    assert!(walk(&file, Walk::Lenient).unwrap().entry.is_some());
}

#[test]
fn headers_with_impossible_sizes_are_refused() {
    let len = 64u64;
    let mut r = Cursor::new(vec![0u8; 64]);
    // A 64-bit size that overflows the position.
    let mut big = vec![0, 0, 0, 1];
    big.extend(b"free");
    big.extend(u64::MAX.to_be_bytes());
    big.resize(64, 0);
    let mut r2 = Cursor::new(big);
    // At a position where the size added to it overflows.
    assert!(box_header(&mut r2, 0, len, len).is_some_and(|h| h.end() > len));
    let mut at8 = vec![0u8; 8];
    at8.extend([0, 0, 0, 1]);
    at8.extend(b"free");
    at8.extend(u64::MAX.to_be_bytes());
    at8.resize(64, 0);
    assert!(box_header(&mut Cursor::new(at8), 8, len, len).is_none());
    // Size 0 runs to the end of the parent.
    let mut zero = vec![0, 0, 0, 0];
    zero.extend(b"mdat");
    zero.resize(64, 0);
    let mut r3 = Cursor::new(zero);
    assert_eq!(box_header(&mut r3, 0, len, len).unwrap().size, 64);
    // A size smaller than the header, and a header past the end.
    let mut small = vec![0, 0, 0, 4];
    small.extend(b"free");
    small.resize(64, 0);
    let mut r4 = Cursor::new(small);
    assert!(box_header(&mut r4, 0, len, len).is_none());
    assert!(box_header(&mut r, 60, len, len).is_none());
}

#[test]
fn the_box_lists_are_cut_at_the_limit_of_the_caller() {
    let list: Vec<u8> = (0..100).flat_map(|_| boxed(b"free", &[0; 4])).collect();
    assert_eq!(mem_boxes(&list, 64).len(), 64);
    assert_eq!(mem_boxes(&list, 4096).len(), 100);
    let len = list.len() as u64;
    let mut r = Cursor::new(list);
    assert_eq!(children(&mut r, 0, len, len, &mut 0, 10).len(), 10);
    // The step budget is shared by every list of one walk.
    assert_eq!(
        children(&mut r, 0, len, len, &mut (MAX_STEPS - 3), 50).len(),
        3
    );
    assert!(
        all_children(
            &mut r,
            &BoxHdr {
                pos: 0,
                size: len,
                kind: *b"moov",
                hdr: 0
            },
            len,
            &mut 0,
            10
        )
        .is_none()
    );
}

#[test]
fn a_moov_after_the_media_data_is_found_and_a_cut_one_is_not() {
    let mut file = boxed(b"ftyp", &[0; 8]);
    file.extend(boxed(b"mdat", &[0; 1000]));
    file.extend(boxed(b"moov", &boxed(b"mvhd", &[0; 100])));
    let len = file.len() as u64;
    assert!(find_moov(&mut Cursor::new(&file), len, &mut 0).is_some());
    let cut = file.len() as u64 - 10;
    assert!(find_moov(&mut Cursor::new(&file[..cut as usize]), cut, &mut 0).is_none());
}
