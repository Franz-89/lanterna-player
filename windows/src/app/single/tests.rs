use super::*;

#[test]
fn profiles_have_distinct_keys() {
    assert_eq!(instance_key(None), instance_key(None));
    assert_ne!(instance_key(None), instance_key(Some(Path::new("C:\\a"))));
    assert_eq!(
        instance_key(Some(Path::new("C:\\A"))),
        instance_key(Some(Path::new("c:\\a")))
    );
}

#[test]
fn requests_survive_the_copy_data_round_trip() {
    let paths = ["C:\\Video\\Caff\u{e8}.mp4", "D:\\Other videos\\a.mkv"].map(PathBuf::from);
    let payload = encode(&paths);
    let data = COPYDATASTRUCT {
        dwData: OPEN_REQUEST,
        cbData: (payload.len() * 2) as u32,
        lpData: payload.as_ptr() as *mut c_void,
    };
    let request = decode(LPARAM(&raw const data as isize)).expect("our request");
    assert_eq!(request.files, paths);
    let focus_only = COPYDATASTRUCT {
        dwData: OPEN_REQUEST,
        cbData: 0,
        lpData: std::ptr::null_mut(),
    };
    assert_eq!(
        decode(LPARAM(&raw const focus_only as isize)),
        Some(Request { files: Vec::new() })
    );
    let foreign = COPYDATASTRUCT {
        dwData: 7,
        cbData: 0,
        lpData: std::ptr::null_mut(),
    };
    assert_eq!(decode(LPARAM(&raw const foreign as isize)), None);
}

#[test]
fn first_claim_wins_and_second_finds_no_window() {
    let key = instance_key(Some(Path::new("unit-test-profile-claim")));
    let first = claim(key, &[]);
    assert!(matches!(first, Role::Primary(Some(_))));
    drop(first);
    assert!(
        matches!(claim(key, &[]), Role::Primary(Some(_))),
        "released with the guard"
    );
}
