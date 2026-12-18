//! The dialog of the online translation service: service, address, model and API key, a Test button
//! and Save/Cancel. Dark like the other dialogs, but made of real system controls (edit boxes, a
//! drop-down list, buttons) so that the keyboard, the clipboard and screen readers work as they do
//! everywhere. The buttons are drawn as in `confirm.rs` (the composition layer paints them above the
//! system buttons, which keep the focus and the clicks). It runs its own message loop on the calling
//! thread, which must not be the window thread.

use std::cell::RefCell;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use lanterna_core::speech::service::{self, SERVICES};
use lanterna_core::speech::{ChatClient, HttpTransport};
use lanterna_kit::controls::{draw_control_frame, draw_honey_face};
use lanterna_kit::gfx::{Canvas, Gfx, Panel};
use lanterna_kit::theme::{self as kit_theme, Color};
use lanterna_kit::util::{Rect, wide};
use lanterna_kit::window::{client_size, dpi_of, load_icon, style_frame};
use windows::Win32::Foundation::{COLORREF, E_FAIL, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, CreateSolidBrush, DeleteObject, HBRUSH, HDC, HFONT, HGDIOBJ, SetBkColor, SetTextColor,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::SetWindowTheme;
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, IsWindowEnabled, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error, PCWSTR, w};

use crate::download::WinHttpTransport;
use crate::speech::logic::{TranslateFail, translate_failure};
use crate::strings::{self, Key};

const CLASS: PCWSTR = w!("LanternaTranslationDialog");
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0);
/// Posted by the thread of the test when it has an answer.
const TEST_DONE: u32 = WM_APP + 2;
const ID_SERVICE: i32 = 101;
const ID_ADDRESS: i32 = 102;
const ID_MODEL: i32 = 103;
const ID_KEY: i32 = 104;
const ID_STATUS: i32 = 105;
const ID_TEST: i32 = 106;
const ID_SAVE: i32 = 1;
const ID_CANCEL: i32 = 2;
/// The background of the confirmation dialogs (0.032, 0.036, 0.049), so that the family matches.
const BACKGROUND: COLORREF = COLORREF(0x08 | (0x09 << 8) | (0x0c << 16));
const BACKGROUND_DRAW: Color = Color::rgba(0.032, 0.036, 0.049, 1.0);
/// Sent by the button subclass to repaint after a mouse or focus change.
const CONTROL_EVENT: u32 = WM_APP + 1;
/// `WM_MOUSELEAVE`, which lives in the common controls headers.
const MOUSE_LEAVE: u32 = 0x02A3;
/// `BST_PUSHED` of `BM_GETSTATE`.
const BUTTON_PUSHED: u32 = 0x0004;
const EDIT_BG: COLORREF = COLORREF(0x24 | (0x20 << 8) | (0x1d << 16));
const TEXT: COLORREF = COLORREF(0xf2 | (0xf2 << 8) | (0xf2 << 16));
const GOOD: COLORREF = COLORREF(0x7d | (0xd8 << 8) | (0x8a << 16));
const BAD: COLORREF = COLORREF(0xff | (0x8f << 8) | (0x8a << 16));
const CBN_SELCHANGE: u32 = 1;
const EN_CHANGE: u32 = 0x0300;
const CB_ADDSTRING: u32 = 0x0143;
const CB_SETCURSEL: u32 = 0x014E;
const CB_GETCURSEL: u32 = 0x0147;
const CBS_DROPDOWNLIST: u32 = 0x0003;
const ES_AUTOHSCROLL: u32 = 0x0080;
const ES_PASSWORD: u32 = 0x0020;
const SS_NOPREFIX: u32 = 0x0080;
const BM_SETSTYLE: u32 = 0x00F4;
const BS_DEFPUSHBUTTON: u32 = 0x0001;
const BS_PUSHBUTTON: u32 = 0x0000;

/// What the dialog edits. The key is empty when there is none.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Form {
    pub service: String,
    pub address: String,
    pub model: String,
    pub key: String,
}

/// The key never shows up in a log or a panic message.
impl std::fmt::Debug for Form {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Form")
            .field("service", &self.service)
            .field("address", &self.address)
            .field("model", &self.model)
            .field("key", &if self.key.is_empty() { "" } else { "<hidden>" })
            .finish()
    }
}

impl Form {
    /// The form is complete enough to save: a service, a valid address and a model.
    pub fn is_complete(&self) -> bool {
        service::find(&self.service).is_some() && service::valid_address(self.address.trim()) && !self.model.trim().is_empty()
    }

    /// A key would go in clear text to another computer: refused, whatever else the form says.
    pub fn sends_key_in_clear(&self) -> bool {
        !self.key.trim().is_empty() && service::would_send_key_in_clear(self.address.trim())
    }

    /// The form can be saved and used.
    pub fn is_usable(&self) -> bool {
        self.is_complete() && !self.sends_key_in_clear()
    }

    /// The service and address a saved key belongs to: a key is only ever used with this pair.
    pub fn pair(&self) -> (String, String) {
        (self.service.trim().to_ascii_lowercase(), normalized_address(&self.address))
    }
}

/// An address without the spelling differences that do not change where it goes.
fn normalized_address(address: &str) -> String {
    address.trim().trim_end_matches('/').to_ascii_lowercase()
}

/// What the notice that the text goes online is remembered under: the service and its address, so that
/// another address of the same service asks again.
pub fn notice_id(form: &Form) -> String {
    let (service, address) = form.pair();
    format!("{service}@{address}")
}

/// The service name in the user's language.
pub fn service_name(id: &str) -> String {
    match id {
        "ollama" => strings::text(Key::TranslationServiceOllama).to_string(),
        "lmstudio" => strings::text(Key::TranslationServiceLmstudio).to_string(),
        "other" => strings::text(Key::TranslationServiceOther).to_string(),
        _ => service::find(id).and_then(|s| s.name).unwrap_or("?").to_string(),
    }
}

/// The value shown in the settings row of the online service.
pub fn service_summary(s: &lanterna_core::Settings) -> String {
    match s.translation_service.as_deref().and_then(service::find) {
        Some(preset) => {
            let model = s.translation_model.as_deref().unwrap_or(preset.model);
            format!("{} · {model}", service_name(preset.id))
        }
        None => strings::text(Key::TranslationServiceNone).to_string(),
    }
}

/// The text a failed test or translation shows: the reason, in the user's language.
pub fn failure_text(fail: TranslateFail) -> String {
    let key = match fail {
        TranslateFail::KeyRefused => Key::TranslationReasonKey,
        TranslateFail::Forbidden => Key::TranslationReasonForbidden,
        TranslateFail::NoModel => Key::TranslationReasonModel,
        TranslateFail::Limit => Key::TranslationReasonLimit,
        TranslateFail::Network => Key::TranslationReasonNetwork,
        TranslateFail::Timeout => Key::TranslationReasonTimeout,
        TranslateFail::Address => Key::TranslationReasonAddress,
        TranslateFail::Server(code) => return strings::text_with(Key::TranslationReasonServer, &[("code", &code.to_string())]),
        TranslateFail::Other => Key::TranslationReasonOther,
    };
    strings::text(key).to_string()
}

/// One short line to the service, as the Test button and the first translation do. `Ok` when it answers.
pub fn test_service(form: &Form) -> Result<(), String> {
    let transport: Arc<dyn HttpTransport> = Arc::new(WinHttpTransport::default());
    let client = client_for(transport, form);
    match client.complete("Reply with the single word: OK", 16) {
        Ok(_) => Ok(()),
        Err(e) => {
            log::warn!("translation test failed: {}", crate::speech::logic::describe_failure(&e));
            Err(failure_text(translate_failure(&e)))
        }
    }
}

/// The chat client for a form: a cloud service gets no token limit and no temperature, a local one both.
pub fn client_for(transport: Arc<dyn HttpTransport>, form: &Form) -> ChatClient {
    let address = form.address.trim();
    let mut client = ChatClient::new(transport, address, form.model.trim());
    client.api_key = Some(form.key.trim().to_string()).filter(|k| !k.is_empty());
    client.tuned = service::is_local_address(address);
    client.timeout = Duration::from_secs(60);
    client
}

/// How one button is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Look {
    hot: bool,
    pressed: bool,
    focused: bool,
    enabled: bool,
}

/// The drawing layer over the system buttons.
struct Overlay {
    gfx: Gfx,
    panel: Panel,
    labels: [String; 3],
    looks: [Look; 3],
    painted: bool,
}

struct Dialog {
    hwnd: HWND,
    owner: HWND,
    dpi: u32,
    overlay: Option<Overlay>,
    /// The focus ring shows only after the keyboard was used.
    keyboard_focus: bool,
    /// Test, Save and Cancel, in that order.
    buttons: [HWND; 3],
    /// What the key field was filled for: a saved key is only for this service and address.
    key_pair: (String, String),
    /// The pair the saved key belongs to, and the key.
    saved_pair: (String, String),
    initial_key: String,
    /// The status line shows the note about the saved key.
    hint_shown: bool,
    /// The status line says that a key is not sent in clear text.
    http_warning: bool,
    font: HFONT,
    background: HBRUSH,
    edit_background: HBRUSH,
    service: HWND,
    address: HWND,
    model: HWND,
    key: HWND,
    status: HWND,
    /// The text of the last test and whether it passed.
    verdict: Option<bool>,
    result: Option<Form>,
    owner_was_enabled: bool,
    /// Where the answer of the test thread is left.
    answer: Arc<Mutex<Option<Result<(), String>>>>,
    testing: bool,
}

thread_local! {
    static DIALOG: RefCell<Option<Dialog>> = const { RefCell::new(None) };
}

fn with_dialog<T>(f: impl FnOnce(&mut Dialog) -> T) -> Option<T> {
    DIALOG.with(|cell| cell.try_borrow_mut().ok().and_then(|mut slot| slot.as_mut().map(f)))
}

fn text_of(hwnd: HWND) -> String {
    // SAFETY: plain queries on a live control, into a buffer of the length it reports.
    unsafe {
        let len = GetWindowTextLengthW(hwnd).max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let n = GetWindowTextW(hwnd, &mut buf).max(0) as usize;
        String::from_utf16_lossy(&buf[..n])
    }
}

fn set_text(hwnd: HWND, text: &str) {
    let text = wide(text);
    // SAFETY: NUL-terminated text that outlives the call.
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(text.as_ptr()));
    }
}

/// Layout of the buttons, in dip, as in `confirm.rs`: the primary one left of the secondary one at the
/// bottom right, 40 high; Test at the left edge.
const BUTTON_H: f32 = kit_theme::SETTINGS_CONTROL_H;
const BUTTON_W: f32 = 104.0;
const BUTTON_GAP: f32 = 8.0;
const BUTTON_Y: f32 = 296.0;

fn button_rects() -> [Rect; 3] {
    let cancel = Rect::new(WIDTH as f32 - MARGIN as f32 - BUTTON_W, BUTTON_Y, BUTTON_W, BUTTON_H);
    let save = Rect::new(cancel.x - BUTTON_GAP - BUTTON_W, BUTTON_Y, BUTTON_W, BUTTON_H);
    [Rect::new(MARGIN as f32, BUTTON_Y, BUTTON_W, BUTTON_H), save, cancel]
}

/// Index of the primary button (Save) among Test, Save, Cancel.
const SAVE: usize = 1;

fn draw_buttons(c: &Canvas, labels: &[String; 3], looks: [Look; 3]) -> windows::core::Result<()> {
    for r in button_rects() {
        // The system button under it is hidden by an opaque patch of the dialog's own colour.
        c.fill_rrect(r.inflate(2.0, 2.0), 0.0, BACKGROUND_DRAW);
    }
    for (i, ((r, label), look)) in button_rects().into_iter().zip(labels).zip(looks).enumerate() {
        if i == SAVE {
            draw_honey_face(c, r, look.hot && look.enabled, look.pressed)?;
            c.text(label, r, &c.fonts.button, kit_theme::INK);
            if look.focused {
                c.focus(r, r.h / 2.0);
            }
        } else {
            draw_control_frame(c, r, false);
            if look.pressed {
                c.fill_rrect(r, kit_theme::CONTROL_RADIUS, kit_theme::PRESSED_BG);
            } else if look.hot && look.enabled {
                c.fill_rrect(r, kit_theme::CONTROL_RADIUS, kit_theme::HOVER_BG);
            }
            c.text(label, r, &c.fonts.button, kit_theme::TEXT);
            if look.focused {
                c.focus(r, kit_theme::CONTROL_RADIUS);
            }
        }
        if !look.enabled {
            // A button that cannot be pressed now is dimmed towards the background.
            c.fill_rrect(r.inflate(1.0, 1.0), if i == SAVE { r.h / 2.0 } else { kit_theme::CONTROL_RADIUS }, Color::rgba(0.032, 0.036, 0.049, 0.62));
        }
    }
    Ok(())
}

impl Dialog {
    fn form(&self) -> Form {
        // SAFETY: plain query.
        let index = unsafe { SendMessageW(self.service, CB_GETCURSEL, None, None) }.0;
        Form {
            service: usize::try_from(index).ok().and_then(|i| SERVICES.get(i)).map(|s| s.id.to_string()).unwrap_or_default(),
            address: text_of(self.address),
            model: text_of(self.model),
            key: text_of(self.key),
        }
    }

    fn refresh_buttons(&mut self) {
        let form = self.form();
        let ok = form.is_usable() && !self.testing;
        // SAFETY: plain calls on live controls.
        unsafe {
            let _ = EnableWindow(self.buttons[SAVE], ok);
            let _ = EnableWindow(self.buttons[0], ok);
        }
        let warn = form.sends_key_in_clear();
        if warn != self.http_warning {
            self.http_warning = warn;
            if warn {
                self.show_status(strings::text(Key::TranslationErrorHttpKey), Some(false));
            } else {
                self.show_status("", None);
            }
        }
        self.paint();
    }

    fn show_status(&mut self, text: &str, verdict: Option<bool>) {
        self.verdict = verdict;
        self.hint_shown = false;
        set_text(self.status, text);
        // SAFETY: repaints the owner of the colour.
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(self.status), None, true);
        }
    }

    /// The service changed: its address and model replace the ones shown.
    fn choose_service(&mut self) {
        let form = self.form();
        if let Some(s) = service::find(&form.service) {
            set_text(self.address, s.address);
            set_text(self.model, s.model);
        }
        self.show_status("", None);
        self.pair_changed();
        self.refresh_buttons();
    }

    /// A key belongs to one service and address: when either changes, the field is emptied (it comes back
    /// when the pair is the saved one again) and the status says why.
    fn pair_changed(&mut self) {
        let pair = self.form().pair();
        if pair == self.key_pair {
            return;
        }
        let back = pair == self.initial_pair();
        self.key_pair = pair;
        let key = if back { self.initial_key.clone() } else { String::new() };
        if text_of(self.key) != key {
            set_text(self.key, &key);
        }
        if !back && !self.initial_key.is_empty() && !self.testing {
            self.show_status(strings::text(Key::TranslationKeyElsewhere), None);
            self.hint_shown = true;
        } else if back && self.hint_shown {
            self.show_status("", None);
        }
    }

    fn initial_pair(&self) -> (String, String) {
        self.saved_pair.clone()
    }

    fn start_test(&mut self) {
        let form = self.form();
        if !form.is_usable() || self.testing {
            return;
        }
        self.testing = true;
        self.show_status(strings::text(Key::TranslationTestRunning), None);
        self.refresh_buttons();
        let (answer, hwnd) = (Arc::clone(&self.answer), self.hwnd.0 as isize);
        let spawned = std::thread::Builder::new().name("lanterna-translation-test".into()).spawn(move || {
            let result = test_service(&form);
            *answer.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
            // SAFETY: posting to the dialog; a destroyed window only makes the call fail.
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as *mut _)), TEST_DONE, WPARAM(0), LPARAM(0));
            }
        });
        if spawned.is_err() {
            self.testing = false;
            self.refresh_buttons();
        }
    }

    fn test_done(&mut self) {
        self.testing = false;
        let answer = self.answer.lock().unwrap_or_else(|e| e.into_inner()).take();
        match answer {
            Some(Ok(())) => self.show_status(strings::text(Key::TranslationTestOk), Some(true)),
            Some(Err(why)) => {
                let text = strings::text_with(Key::TranslationTestFailed, &[("reason", &why)]);
                self.show_status(&text, Some(false));
            }
            None => {}
        }
        self.refresh_buttons();
    }

    /// The looks of the three buttons now.
    fn looks(&self) -> [Look; 3] {
        // SAFETY: plain queries.
        let (focus, hover) = unsafe {
            let mut point = POINT { x: -32000, y: -32000 };
            let _ = GetCursorPos(&mut point);
            (GetFocus(), WindowFromPoint(point))
        };
        std::array::from_fn(|i| {
            let button = self.buttons[i];
            // SAFETY: plain queries of live child windows.
            let (state, enabled) = unsafe { (SendMessageW(button, BM_GETSTATE, None, None).0 as u32, IsWindowEnabled(button).as_bool()) };
            Look { hot: hover == button, pressed: state & BUTTON_PUSHED != 0, focused: self.keyboard_focus && focus == button, enabled }
        })
    }

    /// Draws the buttons when their look changed (or `force`).
    fn paint(&mut self) {
        self.draw(false);
    }

    fn draw(&mut self, force: bool) {
        let looks = self.looks();
        let scale = self.dpi as f32 / 96.0;
        let (w, h) = client_size(self.hwnd);
        let Some(overlay) = self.overlay.as_mut() else { return };
        if w <= 0 || h <= 0 || (!force && overlay.looks == looks && overlay.panel_painted()) {
            return;
        }
        overlay.looks = looks;
        let size = (w as f32 / scale, h as f32 / scale);
        let result = overlay.panel.paint(&overlay.gfx, size, scale, true, |c| draw_buttons(c, &overlay.labels, looks)).and_then(|()| overlay.gfx.commit());
        match result {
            Ok(()) => overlay.painted = true,
            Err(e) => log::warn!("translation dialog: {e}"),
        }
    }
}

impl Overlay {
    fn panel_painted(&self) -> bool {
        self.painted
    }
}

/// Subclass of the buttons: tells the dialog when their look may have changed.
unsafe extern "system" fn button_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, id: usize, parent: usize) -> LRESULT {
    if msg == WM_MOUSEMOVE {
        let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
        // SAFETY: valid structure.
        let _ = unsafe { TrackMouseEvent(&mut track) };
    } else if msg == WM_NCDESTROY {
        // SAFETY: removes the subclass installed at creation.
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(button_proc), id) };
    }
    // SAFETY: forwards the message that was received.
    let value = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    if matches!(msg, WM_MOUSEMOVE | MOUSE_LEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_CAPTURECHANGED | WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE) {
        // SAFETY: posting to the dialog; a destroyed window only makes the call fail.
        let _ = unsafe { PostMessageW(Some(HWND(parent as *mut _)), CONTROL_EVENT, WPARAM(msg as usize), LPARAM(0)) };
    }
    value
}

fn close_with(hwnd: HWND, save: bool) {
    let Some((owner, enable)) = with_dialog(|d| {
        d.result = save.then(|| d.form());
        (d.owner, d.owner_was_enabled)
    }) else {
        return;
    };
    // SAFETY: the owner is enabled again first so that it takes the activation back.
    unsafe {
        if enable {
            let _ = EnableWindow(owner, true);
        }
        let _ = DestroyWindow(hwnd);
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
            let dc = HDC(wp.0 as *mut _);
            let control = HWND(lp.0 as *mut _);
            let edit = msg != WM_CTLCOLORSTATIC && msg != WM_CTLCOLORBTN;
            let verdict = with_dialog(|d| (control == d.status).then_some(d.verdict).flatten()).flatten();
            let colour = match verdict {
                Some(true) => GOOD,
                Some(false) => BAD,
                None => TEXT,
            };
            let brushes = with_dialog(|d| (d.background, d.edit_background));
            // SAFETY: sets the colours of the device context Windows passed in.
            unsafe {
                SetTextColor(dc, colour);
                SetBkColor(dc, if edit { EDIT_BG } else { BACKGROUND });
            }
            return LRESULT(brushes.map_or(0, |(plain, edit_brush)| if edit { edit_brush.0 as isize } else { plain.0 as isize }));
        }
        WM_COMMAND => {
            let id = (wp.0 & 0xffff) as i32;
            let code = (wp.0 >> 16) as u32;
            match id {
                ID_SAVE if code == 0 || code == 1 => {
                    if with_dialog(|d| d.form().is_usable()).unwrap_or(false) {
                        close_with(hwnd, true);
                    }
                }
                ID_CANCEL => close_with(hwnd, false),
                ID_TEST => {
                    with_dialog(Dialog::start_test);
                }
                ID_SERVICE if code == CBN_SELCHANGE => {
                    with_dialog(Dialog::choose_service);
                }
                ID_ADDRESS if code == EN_CHANGE => {
                    with_dialog(|d| {
                        d.pair_changed();
                        d.refresh_buttons();
                    });
                }
                ID_MODEL | ID_KEY if code == EN_CHANGE => {
                    with_dialog(|d| d.refresh_buttons());
                }
                _ => {}
            }
        }
        TEST_DONE => {
            with_dialog(Dialog::test_done);
        }
        CONTROL_EVENT => {
            with_dialog(|d| {
                if wp.0 == WM_LBUTTONDOWN as usize {
                    d.keyboard_focus = false;
                }
                d.paint();
            });
        }
        WM_ACTIVATE | WM_SETFOCUS | WM_ENABLE => {
            // SAFETY: default handling first; the buttons are redrawn after it.
            let value = unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
            with_dialog(Dialog::paint);
            return value;
        }
        WM_CLOSE => close_with(hwnd, false),
        WM_DESTROY => {
            // SAFETY: ends the message loop of this thread.
            unsafe { PostQuitMessage(0) }
        }
        // SAFETY: default handling of a message received by this window procedure.
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

fn register_class(instance: HINSTANCE) -> windows::core::Result<()> {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    let registered = *REGISTERED.get_or_init(|| {
        // SAFETY: loads resources of this module and registers a class whose procedure is in it.
        unsafe {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: CLASS,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hIcon: load_icon(instance, GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON)),
                hIconSm: load_icon(instance, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)),
                // One brush for the life of the class, which lasts as long as the process.
                hbrBackground: CreateSolidBrush(BACKGROUND),
                ..Default::default()
            };
            RegisterClassExW(&class) != 0
        }
    });
    if registered { Ok(()) } else { Err(Error::from(E_FAIL)) }
}

// Layout, in dip.
const WIDTH: i32 = 460;
const MARGIN: i32 = 22;
const HEIGHT: i32 = 358;

fn scaled(v: i32, dpi: u32) -> i32 {
    (v as i64 * dpi as i64 / 96) as i32
}

#[allow(clippy::too_many_arguments, reason = "one-shot construction of a control")]
fn control(
    parent: HWND,
    instance: HINSTANCE,
    class: PCWSTR,
    text: &str,
    style: u32,
    id: i32,
    rect: (i32, i32, i32, i32),
    dpi: u32,
    font: HFONT,
) -> windows::core::Result<HWND> {
    let text = wide(text);
    // SAFETY: the text is NUL terminated and outlives the call; the id travels as the menu handle.
    unsafe {
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            PCWSTR(text.as_ptr()),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
            scaled(rect.0, dpi),
            scaled(rect.1, dpi),
            scaled(rect.2, dpi),
            scaled(rect.3, dpi),
            Some(parent),
            Some(HMENU(id as isize as *mut _)),
            Some(instance),
            None,
        )?;
        SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
        Ok(hwnd)
    }
}

fn dark(hwnd: HWND, theme: PCWSTR) {
    // SAFETY: plain call on a live control.
    unsafe {
        let _ = SetWindowTheme(hwnd, theme, PCWSTR::null());
    }
}

fn show_dialog(owner: HWND, initial: &Form) -> windows::core::Result<Option<Form>> {
    // SAFETY: plain query.
    if !unsafe { IsWindow(Some(owner)) }.as_bool() {
        return Ok(None);
    }
    // SAFETY: loads this module's handle.
    let instance = HINSTANCE(unsafe { GetModuleHandleW(None)? }.0);
    register_class(instance)?;
    // SAFETY: monitor query for the density of the owner's screen.
    let dpi = {
        let monitor = unsafe { windows::Win32::Graphics::Gdi::MonitorFromWindow(owner, windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST) };
        let (mut x, mut y) = (96, 96);
        // SAFETY: valid out parameters.
        let _ = unsafe { windows::Win32::UI::HiDpi::GetDpiForMonitor(monitor, windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI, &mut x, &mut y) };
        x
    };
    let mut frame = RECT { left: 0, top: 0, right: scaled(WIDTH, dpi), bottom: scaled(HEIGHT, dpi) };
    // SAFETY: valid rectangle.
    unsafe { AdjustWindowRectExForDpi(&mut frame, STYLE, false, WINDOW_EX_STYLE(0), dpi)? };
    let (w, h) = (frame.right - frame.left, frame.bottom - frame.top);
    let mut anchor = RECT::default();
    // SAFETY: valid out pointer.
    let (x, y) = if unsafe { GetWindowRect(owner, &mut anchor) }.is_ok() {
        (anchor.left + (anchor.right - anchor.left - w) / 2, anchor.top + (anchor.bottom - anchor.top - h) / 2)
    } else {
        (100, 100)
    };
    let topmost = unsafe { GetWindowLongPtrW(owner, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0;
    let ex_style = if topmost { WS_EX_TOPMOST } else { WINDOW_EX_STYLE(0) };
    let title = wide(strings::text(Key::TranslationDialogTitle));
    // SAFETY: the title is NUL terminated and outlives the call.
    let hwnd = unsafe { CreateWindowExW(ex_style, CLASS, PCWSTR(title.as_ptr()), STYLE, x.max(0), y.max(0), w, h, Some(owner), None, Some(instance), None)? };
    style_frame(hwnd);
    let dpi = dpi_of(hwnd);
    // SAFETY: creates a font and brushes that the dialog deletes when it ends.
    let (font, background, edit_background) = unsafe {
        (
            CreateFontW(-scaled(14, dpi), 0, 0, 0, 400, 0, 0, 0, Default::default(), Default::default(), Default::default(), Default::default(), 0, w!("Segoe UI")),
            CreateSolidBrush(BACKGROUND),
            CreateSolidBrush(EDIT_BG),
        )
    };
    let label = |text: Key, y: i32| control(hwnd, instance, w!("STATIC"), strings::text(text), SS_NOPREFIX, 0, (MARGIN, y, WIDTH - 2 * MARGIN, 18), dpi, font);
    let inner = WIDTH - 2 * MARGIN;
    let built = (|| -> windows::core::Result<Dialog> {
        label(Key::TranslationServiceLabel, 16)?;
        let service = control(hwnd, instance, w!("COMBOBOX"), "", WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWNLIST, ID_SERVICE, (MARGIN, 36, inner, 240), dpi, font)?;
        label(Key::TranslationAddressLabel, 74)?;
        let address = control(hwnd, instance, w!("EDIT"), &initial.address, WS_TABSTOP.0 | WS_BORDER.0 | ES_AUTOHSCROLL, ID_ADDRESS, (MARGIN, 94, inner, 26), dpi, font)?;
        label(Key::TranslationModelLabel, 128)?;
        let model = control(hwnd, instance, w!("EDIT"), &initial.model, WS_TABSTOP.0 | WS_BORDER.0 | ES_AUTOHSCROLL, ID_MODEL, (MARGIN, 148, inner, 26), dpi, font)?;
        label(Key::TranslationKeyLabel, 182)?;
        let key = control(hwnd, instance, w!("EDIT"), &initial.key, WS_TABSTOP.0 | WS_BORDER.0 | ES_AUTOHSCROLL | ES_PASSWORD, ID_KEY, (MARGIN, 202, inner, 26), dpi, font)?;
        let status = control(hwnd, instance, w!("STATIC"), "", SS_NOPREFIX, ID_STATUS, (MARGIN, 240, inner, 40), dpi, font)?;
        let labels = [Key::TranslationTest, Key::TranslationSave, Key::SetupCancel].map(|k| strings::text(k).to_string());
        let ids = [ID_TEST, ID_SAVE, ID_CANCEL];
        let mut buttons = [HWND::default(); 3];
        for (i, (rect, label)) in button_rects().into_iter().zip(&labels).enumerate() {
            let style = WS_TABSTOP.0 | if i == SAVE { BS_DEFPUSHBUTTON } else { BS_PUSHBUTTON };
            let at = (rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32);
            buttons[i] = control(hwnd, instance, w!("BUTTON"), label, style, ids[i], at, dpi, font)?;
            // SAFETY: the subclass procedure lives as long as the process.
            if !unsafe { SetWindowSubclass(buttons[i], Some(button_proc), 1, hwnd.0 as usize) }.as_bool() {
                return Err(Error::from_thread());
            }
        }
        let overlay = match Gfx::new(hwnd).and_then(|gfx| Panel::new(&gfx, &gfx.root).map(|panel| (gfx, panel))) {
            Ok((gfx, panel)) => Some(Overlay { gfx, panel, labels, looks: [Look::default(); 3], painted: false }),
            Err(e) => {
                log::warn!("translation dialog: no drawing layer for the buttons: {e}");
                None
            }
        };
        let initial_pair = initial.pair();
        for s in SERVICES {
            let name = wide(&service_name(s.id));
            // SAFETY: NUL-terminated text that outlives the call.
            unsafe { SendMessageW(service, CB_ADDSTRING, None, Some(LPARAM(name.as_ptr() as isize))) };
        }
        let at = SERVICES.iter().position(|s| s.id == initial.service).unwrap_or(0);
        // SAFETY: plain message to the combo box.
        unsafe { SendMessageW(service, CB_SETCURSEL, Some(WPARAM(at)), None) };
        for edit in [address, model, key, service] {
            dark(edit, w!("DarkMode_CFD"));
        }
        for button in buttons {
            dark(button, w!("DarkMode_Explorer"));
        }
        Ok(Dialog {
            hwnd,
            owner,
            dpi,
            overlay,
            keyboard_focus: false,
            buttons,
            key_pair: initial_pair.clone(),
            saved_pair: initial_pair,
            initial_key: initial.key.clone(),
            hint_shown: false,
            http_warning: false,
            font,
            background,
            edit_background,
            service,
            address,
            model,
            key,
            status,
            verdict: None,
            result: None,
            owner_was_enabled: true,
            answer: Arc::new(Mutex::new(None)),
            testing: false,
        })
    })();
    let mut dialog = match built {
        Ok(d) => d,
        Err(e) => {
            // SAFETY: tears down what was created; a stale quit message must not end a later loop.
            unsafe {
                let _ = DestroyWindow(hwnd);
                let _ = DeleteObject(HGDIOBJ(font.0));
                let _ = DeleteObject(HGDIOBJ(background.0));
                let _ = DeleteObject(HGDIOBJ(edit_background.0));
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, WM_QUIT, WM_QUIT, PM_REMOVE).as_bool() {}
            }
            return Err(e);
        }
    };
    // SAFETY: plain message.
    unsafe { SendMessageW(dialog.buttons[SAVE], BM_SETSTYLE, Some(WPARAM(BS_DEFPUSHBUTTON as usize)), Some(LPARAM(1))) };
    dialog.refresh_buttons();
    dialog.draw(true);
    // SAFETY: the owner is disabled while the dialog is open and enabled again before it closes.
    dialog.owner_was_enabled = unsafe { IsWindowEnabled(owner) }.as_bool();
    let (first_edit, owner_was_enabled) = (dialog.address, dialog.owner_was_enabled);
    DIALOG.with(|slot| *slot.borrow_mut() = Some(dialog));
    // SAFETY: shows and activates the window, then runs its loop.
    unsafe {
        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(hwnd, SW_SHOW);
        if !SetForegroundWindow(hwnd).as_bool() {
            let _ = FlashWindow(hwnd, true);
        }
        let _ = SetFocus(Some(first_edit));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.message == WM_KEYDOWN {
                with_dialog(|d| d.keyboard_focus = true);
            } else if msg.message == WM_LBUTTONDOWN {
                with_dialog(|d| d.keyboard_focus = false);
            }
            if !IsDialogMessageW(hwnd, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            with_dialog(Dialog::paint);
        }
        if owner_was_enabled {
            let _ = EnableWindow(owner, true);
        }
        if IsWindow(Some(owner)).as_bool() {
            let _ = SetForegroundWindow(owner);
        }
    }
    let finished = DIALOG.with(|slot| slot.borrow_mut().take());
    let Some(finished) = finished else { return Ok(None) };
    // SAFETY: deletes the objects created above; no control uses them any more.
    unsafe {
        let _ = DeleteObject(HGDIOBJ(finished.font.0));
        let _ = DeleteObject(HGDIOBJ(finished.background.0));
        let _ = DeleteObject(HGDIOBJ(finished.edit_background.0));
    }
    Ok(finished.result)
}

/// Shows the dialog over `owner` with `initial` and returns the saved form, or `None` when cancelled
/// (or when the dialog could not be shown). Blocks the calling thread.
pub fn show(owner: HWND, initial: &Form) -> Option<Form> {
    // SAFETY: COM is not needed by the controls used here.
    match show_dialog(owner, initial) {
        Ok(result) => result,
        Err(e) => {
            log::warn!("translation dialog: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_needs_a_known_service_a_valid_address_and_a_model() {
        let ok = Form { service: "openai".into(), address: "https://api.openai.com/v1".into(), model: "gpt-6-luna".into(), key: String::new() };
        assert!(ok.is_complete());
        assert!(!Form { model: "  ".into(), ..ok.clone() }.is_complete());
        assert!(!Form { address: "api.openai.com".into(), ..ok.clone() }.is_complete());
        assert!(!Form { service: "nope".into(), ..ok }.is_complete());
    }

    #[test]
    fn the_client_of_a_cloud_service_sends_the_key_without_limits_and_a_local_one_the_opposite() {
        let transport: Arc<dyn HttpTransport> = Arc::new(WinHttpTransport::default());
        let cloud = Form { service: "openai".into(), address: " https://api.openai.com/v1 ".into(), model: "m".into(), key: " sk-x ".into() };
        let client = client_for(Arc::clone(&transport), &cloud);
        assert_eq!((client.base_url.as_str(), client.api_key.as_deref(), client.tuned), ("https://api.openai.com/v1", Some("sk-x"), false));
        let local = Form { service: "ollama".into(), address: "http://127.0.0.1:11434/v1".into(), model: "m".into(), key: String::new() };
        let client = client_for(transport, &local);
        assert_eq!((client.api_key, client.tuned), (None, true));
    }

    #[test]
    fn a_key_is_for_one_service_and_address_and_never_for_plain_http_elsewhere() {
        let openai = Form { service: "openai".into(), address: "https://api.openai.com/v1".into(), model: "m".into(), key: "sk-x".into() };
        assert!(openai.is_usable() && !openai.sends_key_in_clear());
        let lan = Form { service: "other".into(), address: "http://192.168.1.5:8080/v1".into(), ..openai.clone() };
        assert!(lan.is_complete() && lan.sends_key_in_clear() && !lan.is_usable());
        assert!(Form { key: String::new(), ..lan.clone() }.is_usable(), "no key, nothing to protect");
        let loopback = Form { address: "http://127.0.0.1:1234/v1".into(), ..lan };
        assert!(loopback.is_usable());
        // The pair ignores case and a trailing slash; another address or service is another pair.
        let same = Form { address: " HTTPS://API.OPENAI.COM/v1/ ".into(), service: "OpenAI".into(), ..openai.clone() };
        assert_eq!(openai.pair(), same.pair());
        assert_ne!(openai.pair(), Form { address: "https://example.com/v1".into(), ..openai.clone() }.pair());
        assert_ne!(openai.pair(), Form { service: "other".into(), ..openai.clone() }.pair());
        // The remembered notice follows the pair too.
        assert_eq!(notice_id(&openai), notice_id(&same));
        assert_ne!(notice_id(&openai), notice_id(&Form { address: "https://example.com/v1".into(), ..openai }));
    }

    #[test]
    fn the_buttons_sit_like_those_of_the_confirmation_dialog() {
        let [test, save, cancel] = button_rects();
        assert!(test.x < save.x && save.x < cancel.x, "primary left of the secondary one at the bottom right");
        assert_eq!((save.h, cancel.h, test.h), (kit_theme::SETTINGS_CONTROL_H, kit_theme::SETTINGS_CONTROL_H, kit_theme::SETTINGS_CONTROL_H));
        assert_eq!(cancel.x + cancel.w, WIDTH as f32 - MARGIN as f32);
        assert!(save.x + save.w < cancel.x && save.y == cancel.y && test.y == save.y);
        assert!(cancel.y + cancel.h + MARGIN as f32 <= HEIGHT as f32);
    }

    #[test]
    fn the_service_row_names_the_service_and_the_model() {
        strings::set_language(strings::Lang::En);
        let mut s = lanterna_core::Settings::default();
        assert_eq!(service_summary(&s), "Not set up");
        s.translation_service = Some("openai".into());
        assert_eq!(service_summary(&s), "OpenAI · gpt-6-luna");
        s.translation_model = Some("gpt-x".into());
        assert_eq!(service_summary(&s), "OpenAI · gpt-x");
    }

    #[test]
    fn the_key_stays_out_of_the_debug_text() {
        let form = Form { service: "openai".into(), address: "a".into(), model: "m".into(), key: "sk-secret".into() };
        assert!(!format!("{form:?}").contains("sk-secret"));
    }

    #[test]
    fn every_failure_has_a_text() {
        strings::set_language(strings::Lang::En);
        assert!(failure_text(TranslateFail::KeyRefused).contains("401"));
        assert!(failure_text(TranslateFail::Server(502)).contains("502"));
        assert_ne!(failure_text(TranslateFail::Network), failure_text(TranslateFail::Timeout));
    }
}
