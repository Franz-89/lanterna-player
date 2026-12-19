use super::*;

#[test]
fn only_listed_options_may_be_missing() {
    assert!(missing_optional_option("osc", ERROR_OPTION_NOT_FOUND));
    assert!(!missing_optional_option("osc", -7));
    assert!(!missing_optional_option("hwdec", ERROR_OPTION_NOT_FOUND));
}

#[test]
fn render_api_hides_fence_sync_and_passes_other_names_through() {
    let shared = RenderShared {
        callbacks: GlRenderCallbacks {
            get_proc_address: Box::new(|name| if name == "glClear" { 0x1234 } else { 0x5678 }),
            on_update: Box::new(|| {}),
        },
        active: Mutex::new(true),
    };
    let ctx = (&shared as *const RenderShared).cast_mut().cast::<c_void>();
    // SAFETY: `ctx` points to `shared`, alive for the whole test; names are NUL-terminated.
    let lookup = |name: &CStr| unsafe { gl_proc_trampoline(ctx, name.as_ptr()) } as usize;
    assert_eq!(lookup(c"glClear"), 0x1234);
    assert_eq!(lookup(c"glFenceSync"), no_fence_sync as *const () as usize);
    // SAFETY: the stub takes plain values and touches nothing.
    assert!(unsafe { no_fence_sync(0x9117, 0) }.is_null());
}
