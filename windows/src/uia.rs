//! UI Automation provider tree for the custom-drawn controls: the window is the fragment root,
//! its children are the buttons and sliders of the control bar and, while open, the settings
//! overlay with its controls. Providers are thin: they hold an element id and ask the
//! application for a snapshot on every call. They are created with COM threading, so UI
//! Automation calls them on the UI thread, between messages.

use std::ffi::c_void;

use lanterna_kit::uia::{null, options, unavailable};

use windows::Win32::Foundation::{E_ACCESSDENIED, E_FAIL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayAccessData, SafeArrayCreateVector, SafeArrayUnaccessData};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::{
    IInvokeProvider, IInvokeProvider_Impl, IRangeValueProvider, IRangeValueProvider_Impl, IRawElementProviderFragment,
    IRawElementProviderFragmentRoot, IRawElementProviderFragmentRoot_Impl, IRawElementProviderFragment_Impl,
    IRawElementProviderSimple, IRawElementProviderSimple_Impl, ISelectionItemProvider, ISelectionItemProvider_Impl,
    IToggleProvider, IToggleProvider_Impl, IValueProvider, IValueProvider_Impl, NavigateDirection, NavigateDirection_FirstChild,
    NavigateDirection_LastChild, NavigateDirection_NextSibling, NavigateDirection_Parent, NavigateDirection_PreviousSibling,
    ProviderOptions, ToggleState, ToggleState_Off,
    ToggleState_On, UIA_AutomationFocusChangedEventId, UIA_AutomationIdPropertyId, UIA_ButtonControlTypeId,
    UIA_CheckBoxControlTypeId, UIA_ControlTypePropertyId, UIA_FrameworkIdPropertyId, UIA_GroupControlTypeId,
    UIA_HasKeyboardFocusPropertyId, UIA_InvokePatternId, UIA_IsContentElementPropertyId, UIA_IsControlElementPropertyId,
    UIA_IsEnabledPropertyId, UIA_IsKeyboardFocusablePropertyId, UIA_IsOffscreenPropertyId, UIA_NamePropertyId,
    UIA_PATTERN_ID, UIA_PROPERTY_ID, UIA_PaneControlTypeId, UIA_RadioButtonControlTypeId, UIA_RangeValuePatternId,
    UIA_SelectionItemPatternId, UIA_SliderControlTypeId, UIA_TextControlTypeId, UIA_TogglePatternId, UIA_ValuePatternId,
    UIA_ListControlTypeId, UIA_ListItemControlTypeId, StructureChangeType_ChildrenInvalidated, UiaRaiseStructureChangedEvent,
    UiaClientsAreListening, UiaHostProviderFromHwnd, UiaRaiseAutomationEvent, UiaRaiseAutomationPropertyChangedEvent, UiaRect, UiaReturnRawElementProvider,
    UiaRootObjectId,
};
use windows::core::{BOOL, BSTR, ComObject, Error, IUnknown, IUnknownImpl, PCWSTR, Result, implement};

use crate::app::{App, Unavailable, with_app};
use crate::ui::settings_panel::RowId;
use crate::ui::widgets::WidgetId;

/// An element of the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElemId {
    /// The window itself (the fragment root).
    Root,
    /// A control of the bar (or the empty state's "open file" button).
    Bar(WidgetId),
    /// The 360 compass (a "reset view" button).
    Compass,
    AudioTitle,
    AudioDetails,
    SettingsPane,
    SettingsClose,
    /// The control of settings row `.0`, resolved by stable [`RowId`].
    SettingRow(RowId),
    /// Choice `.1` of the segmented settings row `.0`.
    SettingSegment(RowId, u8),
    AboutPane,
    AboutClose,
    AboutVersion,
    AboutLicences,
    AboutNotices,
    /// Line `.0` of the About panel's list of components.
    AboutItem(usize),
    ShortcutsPane,
    ShortcutsClose,
    /// Line `.0` of the shortcuts panel: a topic title or a shortcut, in reading order.
    ShortcutsItem(usize),
    PlaylistPane,
    PlaylistClose,
    PlaylistList,
    PlaylistItem(usize),
}

impl ElemId {
    /// Unique number inside the window, for the runtime id.
    pub(crate) fn code(self) -> i32 {
        match self {
            ElemId::Root => 0,
            ElemId::Bar(w) => match w {
                WidgetId::Previous => 100,
                WidgetId::PlayPause => 101,
                WidgetId::Next => 102,
                WidgetId::Elapsed => 103,
                WidgetId::Seek => 104,
                WidgetId::Total => 105,
                WidgetId::Mute => 106,
                WidgetId::Volume => 107,
                WidgetId::Subtitles => 108,
                WidgetId::Cast => 109,
                WidgetId::Fullscreen => 110,
                WidgetId::OpenFile => 111,
                WidgetId::Restore => 112,
                WidgetId::Close => 113,
                WidgetId::Recent(i) => 8000 + i32::from(i),
            },
            ElemId::Compass => 150,
            ElemId::AudioTitle => 151,
            ElemId::AudioDetails => 152,
            ElemId::SettingsPane => 200,
            ElemId::SettingsClose => 201,
            ElemId::SettingRow(row) => 300 + row as i32,
            ElemId::SettingSegment(row, j) => 1000 + (row as i32) * 100 + i32::from(j),
            ElemId::AboutPane => 210,
            ElemId::AboutClose => 211,
            ElemId::AboutVersion => 212,
            ElemId::AboutLicences => 213,
            ElemId::AboutNotices => 214,
            ElemId::AboutItem(i) => 5000 + i as i32,
            ElemId::ShortcutsPane => 220,
            ElemId::ShortcutsClose => 221,
            ElemId::ShortcutsItem(i) => 7000 + i as i32,
            ElemId::PlaylistPane => 230,
            ElemId::PlaylistClose => 231,
            ElemId::PlaylistList => 232,
            ElemId::PlaylistItem(i) => i32::MIN + i as i32,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Button,
    Slider,
    Text,
    CheckBox,
    RadioButton,
    Group,
    Pane,
    List,
    ListItem,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub small: f64,
    pub large: f64,
}

/// What the application knows about an element right now.
#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    pub name: String,
    pub role: Role,
    /// Screen rectangle: left, top, width, height.
    pub rect: [f64; 4],
    pub enabled: bool,
    pub focusable: bool,
    pub focused: bool,
    pub offscreen: bool,
    pub automation_id: String,
    pub help: Option<String>,
    pub invoke: bool,
    pub range: Option<Range>,
    pub toggle: Option<bool>,
    pub selected: Option<bool>,
    /// Read-only text value (a stepper's current choice).
    pub value: Option<String>,
}

impl Info {
    pub fn new(name: impl Into<String>, role: Role, automation_id: impl Into<String>) -> Info {
        Info {
            name: name.into(),
            role,
            rect: [0.0; 4],
            enabled: true,
            focusable: false,
            focused: false,
            offscreen: false,
            automation_id: automation_id.into(),
            help: None,
            invoke: false,
            range: None,
            toggle: None,
            selected: None,
            value: None,
        }
    }
}

/// Element reached from `from` in direction `dir`, given the tree as parent and children lookups.
pub fn navigate(
    from: ElemId,
    dir: NavigateDirection,
    parent: &dyn Fn(ElemId) -> Option<ElemId>,
    children: &dyn Fn(ElemId) -> Vec<ElemId>,
) -> Option<ElemId> {
    if dir == NavigateDirection_Parent {
        return parent(from);
    }
    if dir == NavigateDirection_FirstChild {
        return children(from).first().copied();
    }
    if dir == NavigateDirection_LastChild {
        return children(from).last().copied();
    }
    let siblings = children(parent(from)?);
    let at = siblings.iter().position(|e| *e == from)?;
    if dir == NavigateDirection_NextSibling {
        siblings.get(at + 1).copied()
    } else if dir == NavigateDirection_PreviousSibling {
        at.checked_sub(1).and_then(|i| siblings.get(i)).copied()
    } else {
        None
    }
}

/// Runs `f` on the application state, failing the UI Automation call when it is busy or gone.
fn query<R>(f: impl FnOnce(&mut App) -> R) -> Result<R> {
    with_app(f).map_err(|e| match e {
        Unavailable::Busy | Unavailable::NotInstalled => unavailable(),
    })
}

fn info_of(id: ElemId) -> Result<Info> {
    query(|a| a.uia_info(id))?.ok_or_else(unavailable)
}

fn runtime_id(id: ElemId) -> Result<*mut SAFEARRAY> {
    // SAFETY: the vector holds two 32-bit integers; the pointer is locked only while filled.
    unsafe {
        let sa = SafeArrayCreateVector(VT_I4, 0, 2);
        if sa.is_null() {
            return Err(Error::from_hresult(E_FAIL));
        }
        let mut data: *mut c_void = std::ptr::null_mut();
        SafeArrayAccessData(sa, &mut data)?;
        let ids = data.cast::<i32>();
        // UiaAppendRuntimeId (3) asks UI Automation to prefix the window's own runtime id.
        *ids = 3;
        *ids.add(1) = id.code();
        SafeArrayUnaccessData(sa)?;
        Ok(sa)
    }
}

fn element(hwnd: isize, id: ElemId) -> IRawElementProviderSimple {
    ComObject::new(ElementProvider { hwnd, id }).to_interface()
}

fn root(hwnd: isize) -> IRawElementProviderSimple {
    ComObject::new(RootProvider { hwnd }).to_interface()
}

fn fragment(hwnd: isize, id: ElemId) -> Result<IRawElementProviderFragment> {
    use windows::core::Interface;
    let simple = if id == ElemId::Root { root(hwnd) } else { element(hwnd, id) };
    simple.cast()
}

fn navigate_from(hwnd: isize, from: ElemId, dir: NavigateDirection) -> Result<IRawElementProviderFragment> {
    let target = query(|a| navigate(from, dir, &|e| a.uia_parent(e), &|e| a.uia_children(e)))?;
    match target {
        Some(t) => fragment(hwnd, t),
        None => null(),
    }
}

// ---------------------------------------------------------------------------- the root

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot)]
struct RootProvider {
    hwnd: isize,
}

impl IRawElementProviderSimple_Impl for RootProvider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(options())
    }

    fn GetPatternProvider(&self, _pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        null()
    }

    fn GetPropertyValue(&self, _property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        // The window's own properties come from the host provider.
        Ok(VARIANT::default())
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        // SAFETY: plain call with our window handle.
        unsafe { UiaHostProviderFromHwnd(HWND(self.hwnd as *mut c_void)) }
    }
}

impl IRawElementProviderFragment_Impl for RootProvider_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        if direction == NavigateDirection_FirstChild || direction == NavigateDirection_LastChild {
            navigate_from(self.hwnd, ElemId::Root, direction)
        } else {
            null()
        }
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        null()
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(UiaRect::default())
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        null()
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(self.to_interface())
    }
}

impl IRawElementProviderFragmentRoot_Impl for RootProvider_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        match query(|a| a.uia_hit(x, y))? {
            Some(id) => fragment(self.hwnd, id),
            None => null(),
        }
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        match query(|a| a.uia_focus())? {
            Some(id) => fragment(self.hwnd, id),
            None => null(),
        }
    }
}

// ---------------------------------------------------------------------------- the elements

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IInvokeProvider,
    IRangeValueProvider,
    IToggleProvider,
    ISelectionItemProvider,
    IValueProvider
)]
struct ElementProvider {
    hwnd: isize,
    id: ElemId,
}

impl IRawElementProviderSimple_Impl for ElementProvider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(options())
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        let info = info_of(self.id)?;
        if pattern == UIA_InvokePatternId && info.invoke {
            Ok(self.to_interface::<IInvokeProvider>().into())
        } else if pattern == UIA_RangeValuePatternId && info.range.is_some() {
            Ok(self.to_interface::<IRangeValueProvider>().into())
        } else if pattern == UIA_TogglePatternId && info.toggle.is_some() {
            Ok(self.to_interface::<IToggleProvider>().into())
        } else if pattern == UIA_SelectionItemPatternId && info.selected.is_some() {
            Ok(self.to_interface::<ISelectionItemProvider>().into())
        } else if pattern == UIA_ValuePatternId && info.value.is_some() {
            Ok(self.to_interface::<IValueProvider>().into())
        } else {
            null()
        }
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let info = info_of(self.id)?;
        Ok(if property == UIA_NamePropertyId {
            VARIANT::from(info.name.as_str())
        } else if property == UIA_ControlTypePropertyId {
            VARIANT::from(
                match info.role {
                    Role::Button => UIA_ButtonControlTypeId,
                    Role::Slider => UIA_SliderControlTypeId,
                    Role::Text => UIA_TextControlTypeId,
                    Role::CheckBox => UIA_CheckBoxControlTypeId,
                    Role::RadioButton => UIA_RadioButtonControlTypeId,
                    Role::Group => UIA_GroupControlTypeId,
                    Role::Pane => UIA_PaneControlTypeId,
                    Role::List => UIA_ListControlTypeId,
                    Role::ListItem => UIA_ListItemControlTypeId,
                }
                .0,
            )
        } else if property == UIA_AutomationIdPropertyId {
            VARIANT::from(info.automation_id.as_str())
        } else if property == UIA_IsEnabledPropertyId {
            VARIANT::from(info.enabled)
        } else if property == UIA_IsKeyboardFocusablePropertyId {
            VARIANT::from(info.focusable)
        } else if property == UIA_HasKeyboardFocusPropertyId {
            VARIANT::from(info.focused)
        } else if property == UIA_IsOffscreenPropertyId {
            VARIANT::from(info.offscreen)
        } else if property == UIA_IsControlElementPropertyId || property == UIA_IsContentElementPropertyId {
            VARIANT::from(true)
        } else if property == UIA_FrameworkIdPropertyId {
            VARIANT::from("Lanterna")
        } else if property == windows::Win32::UI::Accessibility::UIA_HelpTextPropertyId {
            match &info.help {
                Some(h) => VARIANT::from(h.as_str()),
                None => VARIANT::default(),
            }
        } else {
            VARIANT::default()
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        null()
    }
}

impl IRawElementProviderFragment_Impl for ElementProvider_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        navigate_from(self.hwnd, self.id, direction)
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        runtime_id(self.id)
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let [left, top, width, height] = info_of(self.id)?.rect;
        Ok(UiaRect { left, top, width, height })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        null()
    }

    fn SetFocus(&self) -> Result<()> {
        if matches!(self.id, ElemId::PlaylistClose | ElemId::PlaylistItem(_)) && !query(|a| a.uia_focus_playlist(self.id))? {
            return Err(unavailable());
        }
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        use windows::core::Interface;
        root(self.hwnd).cast()
    }
}

impl IInvokeProvider_Impl for ElementProvider_Impl {
    fn Invoke(&self) -> Result<()> {
        if query(|a| a.uia_invoke(self.id))? { Ok(()) } else { Err(Error::from_hresult(E_FAIL)) }
    }
}

impl IRangeValueProvider_Impl for ElementProvider_Impl {
    fn SetValue(&self, val: f64) -> Result<()> {
        if query(|a| a.uia_set_range(self.id, val))? { Ok(()) } else { Err(Error::from_hresult(E_FAIL)) }
    }

    fn Value(&self) -> Result<f64> {
        info_of(self.id)?.range.map(|r| r.value).ok_or_else(unavailable)
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(false.into())
    }

    fn Maximum(&self) -> Result<f64> {
        info_of(self.id)?.range.map(|r| r.max).ok_or_else(unavailable)
    }

    fn Minimum(&self) -> Result<f64> {
        info_of(self.id)?.range.map(|r| r.min).ok_or_else(unavailable)
    }

    fn LargeChange(&self) -> Result<f64> {
        info_of(self.id)?.range.map(|r| r.large).ok_or_else(unavailable)
    }

    fn SmallChange(&self) -> Result<f64> {
        info_of(self.id)?.range.map(|r| r.small).ok_or_else(unavailable)
    }
}

impl IToggleProvider_Impl for ElementProvider_Impl {
    fn Toggle(&self) -> Result<()> {
        if query(|a| a.uia_toggle(self.id))? { Ok(()) } else { Err(Error::from_hresult(E_FAIL)) }
    }

    fn ToggleState(&self) -> Result<ToggleState> {
        let on = info_of(self.id)?.toggle.ok_or_else(unavailable)?;
        Ok(if on { ToggleState_On } else { ToggleState_Off })
    }
}

impl ISelectionItemProvider_Impl for ElementProvider_Impl {
    fn Select(&self) -> Result<()> {
        if query(|a| a.uia_select(self.id))? { Ok(()) } else { Err(Error::from_hresult(E_FAIL)) }
    }

    fn AddToSelection(&self) -> Result<()> {
        self.Select()
    }

    fn RemoveFromSelection(&self) -> Result<()> {
        // A radio group always has one choice selected.
        Err(Error::from_hresult(E_ACCESSDENIED))
    }

    fn IsSelected(&self) -> Result<BOOL> {
        Ok(info_of(self.id)?.selected.unwrap_or(false).into())
    }

    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        if matches!(self.id, ElemId::PlaylistItem(_)) {
            info_of(self.id)?;
            Ok(element(self.hwnd, ElemId::PlaylistList))
        } else {
            null()
        }
    }
}

impl IValueProvider_Impl for ElementProvider_Impl {
    fn SetValue(&self, _val: &PCWSTR) -> Result<()> {
        Err(Error::from_hresult(E_ACCESSDENIED))
    }

    fn Value(&self) -> Result<BSTR> {
        Ok(BSTR::from(info_of(self.id)?.value.unwrap_or_default().as_str()))
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(true.into())
    }
}

// ---------------------------------------------------------------------------- entry points

/// Answers `WM_GETOBJECT` for the UI Automation root object; `None` for anything else.
pub fn answer(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    if lparam.0 as i32 != UiaRootObjectId {
        return None;
    }
    let provider = root(hwnd.0 as isize);
    // SAFETY: the provider outlives the call; UI Automation takes its own reference.
    Some(unsafe { UiaReturnRawElementProvider(hwnd, wparam, lparam, &provider) })
}

/// Whether any UI Automation client is listening, so callers can skip work that only feeds events.
pub fn clients_are_listening() -> bool {
    // SAFETY: plain query.
    unsafe { UiaClientsAreListening() }.as_bool()
}

pub fn raise_playlist_changed(hwnd: HWND) {
    if clients_are_listening() {
        let provider = element(hwnd.0 as isize, ElemId::PlaylistList);
        // SAFETY: the provider outlives the event; invalidating all children needs no child runtime id.
        if let Err(e) = unsafe {
            UiaRaiseStructureChangedEvent(&provider, StructureChangeType_ChildrenInvalidated, std::ptr::null_mut(), 0)
        } {
            log::debug!("cannot raise the playlist change event: {e}");
        }
    }
}

/// Tells listening clients that the name of `id` changed, so cached names are dropped.
pub fn raise_name_changed(hwnd: HWND, id: ElemId, old: &str, new: &str) {
    let provider= if id == ElemId::Root { root(hwnd.0 as isize) } else { element(hwnd.0 as isize, id) };
    let (old, new) = (VARIANT::from(old), VARIANT::from(new));
    // SAFETY: the provider and both variants outlive the call.
    if let Err(e) = unsafe { UiaRaiseAutomationPropertyChangedEvent(&provider, UIA_NamePropertyId, &old, &new) } {
        log::debug!("cannot raise the name change event: {e}");
    }
}

/// Tells listening clients that the keyboard focus moved to `id`.
pub fn raise_focus_changed(hwnd: HWND, id: ElemId) {
    // SAFETY: plain query.
    if !unsafe { UiaClientsAreListening() }.as_bool() {
        return;
    }
    let provider = if id == ElemId::Root { root(hwnd.0 as isize) } else { element(hwnd.0 as isize, id) };
    // SAFETY: the provider outlives the call.
    if let Err(e) = unsafe { UiaRaiseAutomationEvent(&provider, UIA_AutomationFocusChangedEventId) } {
        log::debug!("cannot raise the focus event: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(e: ElemId) -> Vec<ElemId> {
        match e {
            ElemId::Root => vec![ElemId::Bar(WidgetId::PlayPause), ElemId::Bar(WidgetId::Seek), ElemId::SettingsPane],
            ElemId::SettingsPane => vec![ElemId::SettingsClose, ElemId::SettingRow(RowId::RememberPosition)],
            _ => Vec::new(),
        }
    }

    fn parent(e: ElemId) -> Option<ElemId> {
        match e {
            ElemId::Root => None,
            ElemId::SettingsClose | ElemId::SettingRow(_) => Some(ElemId::SettingsPane),
            _ => Some(ElemId::Root),
        }
    }

    #[test]
    fn navigation_walks_the_tree() {
        let go = |from, dir| navigate(from, dir, &parent, &tree);
        assert_eq!(go(ElemId::Root, NavigateDirection_FirstChild), Some(ElemId::Bar(WidgetId::PlayPause)));
        assert_eq!(go(ElemId::Root, NavigateDirection_LastChild), Some(ElemId::SettingsPane));
        assert_eq!(go(ElemId::Bar(WidgetId::PlayPause), NavigateDirection_NextSibling), Some(ElemId::Bar(WidgetId::Seek)));
        assert_eq!(go(ElemId::Bar(WidgetId::PlayPause), NavigateDirection_PreviousSibling), None);
        assert_eq!(go(ElemId::SettingRow(RowId::RememberPosition), NavigateDirection_Parent), Some(ElemId::SettingsPane));
        assert_eq!(go(ElemId::SettingRow(RowId::RememberPosition), NavigateDirection_NextSibling), None);
        assert_eq!(go(ElemId::Root, NavigateDirection_Parent), None);
        assert_eq!(go(ElemId::Bar(WidgetId::Seek), NavigateDirection_FirstChild), None);
    }

    #[test]
    fn runtime_ids_are_unique() {
        let ids = [
            ElemId::Root,
            ElemId::Bar(WidgetId::PlayPause),
            ElemId::Bar(WidgetId::Close),
            ElemId::SettingsPane,
            ElemId::SettingsClose,
            ElemId::SettingRow(RowId::AudioLanguage),
            ElemId::SettingRow(RowId::SeekStep),
            ElemId::SettingRow(RowId::TranslationModel),
            ElemId::SettingRow(RowId::GraphicsCard),
            ElemId::SettingRow(RowId::ProcessorCheck),
            ElemId::SettingSegment(RowId::SubtitleMode, 1),
            ElemId::SettingSegment(RowId::TranslationModel, 2),
            ElemId::AboutPane,
            ElemId::AboutClose,
            ElemId::AboutVersion,
            ElemId::AboutLicences,
            ElemId::AboutNotices,
            ElemId::AboutItem(0),
            ElemId::AboutItem(40),
            ElemId::ShortcutsPane,
            ElemId::ShortcutsClose,
            ElemId::ShortcutsItem(0),
            ElemId::ShortcutsItem(60),
        ];
        let mut codes: Vec<i32> = ids.iter().map(|i| i.code()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), ids.len());
    }
}
