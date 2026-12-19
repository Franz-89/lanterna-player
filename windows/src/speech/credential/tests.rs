use windows::Win32::Foundation::FILETIME;
use windows::Win32::Security::Credentials::{
    CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CredReadW, CredWriteW,
};
use windows::core::PWSTR;

use super::*;

fn save_to(target: &str, key: &str) -> Result<(), String> {
    let mut name = wide(target);
    let mut user = wide("Lanterna");
    let mut blob = key.as_bytes().to_vec();
    let credential = CREDENTIALW {
        Flags: CRED_FLAGS(0),
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_mut_ptr()),
        Comment: PWSTR::null(),
        LastWritten: FILETIME::default(),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: std::ptr::null_mut(),
        TargetAlias: PWSTR::null(),
        UserName: PWSTR(user.as_mut_ptr()),
    };
    // SAFETY: the structure points into buffers that outlive the call.
    let written = unsafe { CredWriteW(&credential, 0) };
    blob.fill(0);
    written.map_err(|e| format!("cannot store the key: {e}"))
}

fn load_from(target: &str) -> Option<String> {
    let name = wide(target);
    let mut found = std::ptr::null_mut::<CREDENTIALW>();
    // SAFETY: reads an entry into memory the system allocates and that is freed below.
    unsafe {
        CredReadW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None, &mut found).ok()?;
        let credential = &*found;
        let bytes = std::slice::from_raw_parts(
            credential.CredentialBlob,
            credential.CredentialBlobSize as usize,
        );
        let key = String::from_utf8(bytes.to_vec()).ok();
        CredFree(found.cast());
        key.filter(|k| !k.is_empty())
    }
}

struct CleanupGuard(Vec<String>);

impl Drop for CleanupGuard {
    fn drop(&mut self) {
        for target in &self.0 {
            let _ = delete_generic_one(target);
        }
    }
}

#[test]
fn credentials_cleanup_deletes_only_the_exact_target_and_children() {
    let pid = std::process::id();
    let prefix = format!("Lanterna/test-cleanup-{pid}");
    let child_one = format!("{prefix}/service-a/api.example.com");
    let child_two = format!("{prefix}/service-b/translate.example.org");
    let sibling = format!("{prefix}-other");
    let other_prefix = format!("Lanterna/test-unrelated-{pid}/service-a/api.example.com");

    for target in [&prefix, &child_one, &child_two, &sibling, &other_prefix] {
        assert!(!target.starts_with(LEGACY_TARGET));
    }

    let _guard = CleanupGuard(vec![
        prefix.clone(),
        child_one.clone(),
        child_two.clone(),
        sibling.clone(),
        other_prefix.clone(),
    ]);

    save_to(&prefix, "sk-legacy").unwrap();
    save_to(&child_one, "sk-one").unwrap();
    save_to(&child_two, "sk-two").unwrap();
    save_to(&sibling, "sk-sibling").unwrap();
    save_to(&other_prefix, "sk-other").unwrap();

    assert_eq!(delete_legacy_credentials(&prefix), Ok(3));
    assert_eq!(load_from(&prefix), None);
    assert_eq!(load_from(&child_one), None);
    assert_eq!(load_from(&child_two), None);
    assert_eq!(load_from(&sibling).as_deref(), Some("sk-sibling"));
    assert_eq!(load_from(&other_prefix).as_deref(), Some("sk-other"));

    // Running again when nothing matches returns Ok(0) (ERROR_NOT_FOUND is not an error).
    assert_eq!(delete_legacy_credentials(&prefix), Ok(0));
}

#[test]
fn credentials_cleanup_reports_a_failed_deletion() {
    let prefix = "Lanterna/test-fake";
    let mut seen_filter = String::new();
    let result = delete_legacy_with(
        prefix,
        |filter| {
            seen_filter = filter.to_string();
            Ok(vec![
                format!("{prefix}/service-a/api.example.com"),
                format!("{prefix}/service-b/translate.example.org"),
            ])
        },
        |target| {
            if target.ends_with("api.example.com") {
                Err(5)
            } else {
                Ok(true)
            }
        },
    );
    assert_eq!(seen_filter, "Lanterna/test-fake/*");
    assert_eq!(result, Err(5));

    // Failure on the exact target also returns Err.
    let exact_fail = delete_legacy_with(
        prefix,
        |_| Ok(vec![format!("{prefix}/service-a/api.example.com")]),
        |target| if target == prefix { Err(5) } else { Ok(true) },
    );
    assert_eq!(exact_fail, Err(5));

    // Failure during enumeration also returns Err.
    let enum_fail = delete_legacy_with(prefix, |_| Err(5), |_| Ok(false));
    assert_eq!(enum_fail, Err(5));
}

#[test]
fn the_real_prefix_is_used_in_release() {
    let env = |key: &str| match key {
        "LANTERNA_DEBUG_CREDENTIAL_PREFIX" => Some("Lanterna/test-override".into()),
        _ => None,
    };
    assert_eq!(legacy_prefix_for(false, env), LEGACY_TARGET);
    assert_eq!(legacy_prefix_for(true, env), "Lanterna/test-override");
    assert_eq!(
        legacy_prefix_for(true, |_| None),
        "",
        "a debug build without the override cleans nothing"
    );
    assert_eq!(legacy_prefix_for(true, |_| Some("   ".into())), "");
    assert_eq!(
        legacy_prefix_for(true, |_| Some("Lanterna/translation".into())),
        "",
        "only a test root is accepted"
    );

    let expected = legacy_prefix_for(cfg!(debug_assertions), |key| std::env::var(key).ok());
    assert_eq!(legacy_prefix(), expected);
}
