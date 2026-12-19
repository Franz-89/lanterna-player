use super::types::accept_calibration;
use super::types::failure_message;
use super::*;
use crate::strings::Lang;
use lanterna_core::speech::catalog::CpuCheck;

#[test]
fn the_track_title_names_the_target_language() {
    strings::set_language(Lang::En);
    assert_eq!(track_title("it"), "Italian (translated)");
    assert_eq!(track_title("xx"), "XX (translated)");
}

#[test]
fn the_failure_messages_name_the_reason() {
    strings::set_language(Lang::En);
    let server = failure_message(TFail::Service(logic::TranslateFail::Server(502)));
    assert!(server.contains("502"), "{server}");
    assert_ne!(
        failure_message(TFail::Engine),
        failure_message(TFail::Source)
    );
}

#[test]
fn a_pending_manual_request_is_reevaluated_when_the_hardware_arrives() {
    use crate::speech::gpu::{CpuInfo, GIB, GpuInfo};
    use crate::speech::models::{self, Placement, Plan};
    use lanterna_core::speech::{TranslationChoice, TranslationModel};

    let mut ui = TranslateUi::new();
    let req = PendingRequest {
        path: "C:/films/a.mkv".into(),
        target: "it".into(),
        source: SubtitleSource::Track(3),
        silent: false,
        announce: true,
        force_calibration: false,
        file: 3,
    };
    ui.queue_for_hardware(req.clone());
    assert_eq!(ui.pending.as_ref(), Some(&req));

    // Once hardware arrives while the same file is loaded, the queued request is returned and
    // re-evaluated against the real hardware.
    let taken = ui.take_pending_for_hardware(Some("C:/films/a.mkv"), 3, false, false);
    assert_eq!(taken, Some(req.clone()));
    assert!(ui.pending.is_none());

    let hw = Hardware {
        gpu: GpuInfo {
            kind: logic::Gpu::Discrete,
            name: "RX 6700 XT".into(),
            vram: 12 * GIB,
            index: 0,
        },
        cpu: CpuInfo {
            name: "Ryzen".into(),
            logical: 12,
            avx2: true,
            ram_total: 16 * GIB,
        },
    };
    let cap = models::capacity(&hw, 8 * GIB, None);
    assert_eq!(
        models::choose(TranslationChoice::Auto, &cap),
        Some(Plan {
            model: TranslationModel::Accurate,
            placement: Placement::Gpu
        })
    );

    // If another file was loaded before hardware arrived, the stale request is dropped.
    ui.queue_for_hardware(req.clone());
    assert_eq!(
        ui.take_pending_for_hardware(Some("C:/films/b.mkv"), 3, false, false),
        None
    );

    // A newer file load makes it stale even while `info` still names the file it was made for.
    ui.queue_for_hardware(req.clone());
    assert_eq!(
        ui.take_pending_for_hardware(Some("C:/films/a.mkv"), 4, false, false),
        None
    );

    // A setup/calibration request needs no loaded file and still runs when hardware arrives.
    let setup = PendingRequest {
        path: String::new(),
        target: "it".into(),
        source: SubtitleSource::Setup,
        silent: false,
        announce: false,
        force_calibration: true,
        file: 1,
    };
    ui.queue_for_hardware(setup.clone());
    assert_eq!(
        ui.take_pending_for_hardware(None, 9, false, false),
        Some(setup)
    );
}

#[test]
fn calibrated_from_an_old_session_is_ignored() {
    let old = CpuCheck {
        cpu: "Ryzen".into(),
        model: "hy-mt3-1.8b-q4_k_m".into(),
        secs: 25.0,
        limit: 20.0,
    };
    let fresh = CpuCheck {
        secs: 11.2,
        ..old.clone()
    };
    let mut saved: Option<CpuCheck> = None;
    let mut session_only: Option<CpuCheck> = None;

    // No active session -> ignored.
    assert!(!accept_calibration(
        None,
        1,
        Some(old.clone()),
        true,
        &mut saved,
        &mut session_only
    ));
    assert_eq!((&saved, &session_only), (&None, &None));

    // Active session is 2, event is from old session 1 -> ignored.
    assert!(!accept_calibration(
        Some(2),
        1,
        Some(old.clone()),
        true,
        &mut saved,
        &mut session_only
    ));
    assert_eq!((&saved, &session_only), (&None, &None));

    // Active session with `None` (aborted) -> does not overwrite.
    assert!(!accept_calibration(
        Some(2),
        2,
        None,
        true,
        &mut saved,
        &mut session_only
    ));
    assert_eq!((&saved, &session_only), (&None, &None));

    // A debug-overridden verdict stays in the session and never reaches the saved settings.
    assert!(!accept_calibration(
        Some(2),
        2,
        Some(old.clone()),
        false,
        &mut saved,
        &mut session_only
    ));
    assert_eq!((&saved, &session_only), (&None, &Some(old.clone())));

    // Active session with `Some(fresh)` -> saved.
    assert!(accept_calibration(
        Some(2),
        2,
        Some(fresh.clone()),
        true,
        &mut saved,
        &mut session_only
    ));
    assert_eq!(saved, Some(fresh.clone()));

    // A late event from session 1 does not clobber the saved verdict either.
    assert!(!accept_calibration(
        Some(2),
        1,
        Some(old),
        true,
        &mut saved,
        &mut session_only
    ));
    assert_eq!(saved, Some(fresh));
}
