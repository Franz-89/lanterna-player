use super::*;

#[test]
fn covers_are_decoded_at_most_1024_on_the_short_side() {
    assert_eq!(cover_decode_size(300, 300, 1024), (300, 300));
    assert_eq!(cover_decode_size(1024, 5000, 1024), (1024, 5000));
    assert_eq!(cover_decode_size(4000, 2000, 1024), (2048, 1024));
    assert_eq!(cover_decode_size(8000, 8000, 1024), (1024, 1024));
    assert_eq!(cover_decode_size(0, 0, 1024), (1, 1));
}

#[test]
fn a_cover_becomes_its_central_square_in_premultiplied_bgra() {
    let dir = std::env::temp_dir().join(format!("lanterna-cover-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // 4 x 2 pixels: column n is (r = 10 n, g = 0, b = 200), no alpha.
    let px =
        gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 4, 2).unwrap();
    for x in 0..4 {
        for y in 0..2 {
            px.put_pixel(x, y, 10 * x as u8, 0, 200, 255);
        }
    }
    let path = dir.join("c.png");
    px.savev(&path, "png", &[]).unwrap();
    let (w, h, bgra) = decode_cover(&path).unwrap();
    assert_eq!((w, h), (2, 2));
    // Columns 1 and 2 remain; BGRA order, opaque.
    assert_eq!(&bgra[0..4], &[200, 0, 10, 255]);
    assert_eq!(&bgra[4..8], &[200, 0, 20, 255]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn newest_request_wins() {
    let mut l = Latest::default();
    l.put(1);
    l.put(2);
    assert_eq!(l.take(), Some((0, 2)));
    assert_eq!(l.take(), None);
}

#[test]
fn cancel_drops_pending_and_obsoletes_running() {
    let mut l = Latest::default();
    l.put("a");
    let (gen_a, _) = l.take().unwrap();
    l.put("b");
    l.cancel();
    assert!(l.take().is_none());
    assert!(!l.is_current(gen_a));
    l.put("c");
    let (gen_c, _) = l.take().unwrap();
    assert!(l.is_current(gen_c));
}

#[test]
fn buckets_are_five_seconds() {
    assert_eq!(bucket_of(0.0), 0);
    assert_eq!(bucket_of(4.99), 0);
    assert_eq!(bucket_of(5.0), 1);
    assert_eq!(bucket_of(-3.0), 0);
    assert_eq!(bucket_of(f64::NAN), 0);
}

#[test]
fn cache_is_bounded_and_least_recently_used() {
    let mut c = ThumbCache::new(3);
    for b in 0..3 {
        c.insert(b, b * 10);
    }
    assert_eq!(c.get(0), Some(0)); // 0 is now the newest
    c.insert(3, 30); // evicts 1
    assert_eq!(c.len(), 3);
    assert_eq!(c.get(1), None);
    assert_eq!(c.get(0), Some(0));
    assert_eq!(c.get(3), Some(30));
    c.insert(3, 31);
    assert_eq!(c.len(), 3);
    assert_eq!(c.get(3), Some(31));
    c.clear();
    assert_eq!(c.len(), 0);
}
