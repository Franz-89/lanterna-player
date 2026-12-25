//! UI Automation provider tree for the custom-drawn controls: the window is the fragment root,
//! its children are the buttons and sliders of the control bar and, while open, the settings
//! overlay with its controls. Providers are thin: they hold an element id and ask the
//! application for a snapshot on every call. They are created with COM threading, so UI
//! Automation calls them on the UI thread, between messages.

use std::ffi::c_void;

use lanterna_core::panels::photo_edit::PartId;
use lanterna_kit::uia::{null, options, unavailable};

use windows::Win32::Foundation::{E_ACCESSDENIED, E_FAIL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayCreateVector, SafeArrayUnaccessData,
};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::{
    ExpandCollapseState, ExpandCollapseState_Collapsed, ExpandCollapseState_Expanded,
    IExpandCollapseProvider, IExpandCollapseProvider_Impl, IInvokeProvider, IInvokeProvider_Impl,
    IRangeValueProvider, IRangeValueProvider_Impl, IRawElementProviderFragment,
    IRawElementProviderFragment_Impl, IRawElementProviderFragmentRoot,
    IRawElementProviderFragmentRoot_Impl, IRawElementProviderSimple,
    IRawElementProviderSimple_Impl, ISelectionItemProvider, ISelectionItemProvider_Impl,
    IToggleProvider, IToggleProvider_Impl, IValueProvider, IValueProvider_Impl, NavigateDirection,
    NavigateDirection_FirstChild, NavigateDirection_LastChild, NavigateDirection_NextSibling,
    NavigateDirection_Parent, NavigateDirection_PreviousSibling, NotificationKind_ActionCompleted,
    NotificationProcessing_All, ProviderOptions, StructureChangeType_ChildrenInvalidated,
    ToggleState, ToggleState_Off, ToggleState_On, UIA_AutomationFocusChangedEventId,
    UIA_AutomationIdPropertyId, UIA_ButtonControlTypeId, UIA_CheckBoxControlTypeId,
    UIA_ControlTypePropertyId, UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_ExpandCollapsePatternId, UIA_FrameworkIdPropertyId, UIA_GroupControlTypeId,
    UIA_HasKeyboardFocusPropertyId, UIA_InvokePatternId, UIA_IsContentElementPropertyId,
    UIA_IsControlElementPropertyId, UIA_IsEnabledPropertyId, UIA_IsKeyboardFocusablePropertyId,
    UIA_IsOffscreenPropertyId, UIA_ListControlTypeId, UIA_ListItemControlTypeId,
    UIA_MenuControlTypeId, UIA_MenuItemControlTypeId, UIA_NamePropertyId, UIA_PATTERN_ID,
    UIA_PROPERTY_ID, UIA_PaneControlTypeId, UIA_ProgressBarControlTypeId,
    UIA_RadioButtonControlTypeId, UIA_RangeValuePatternId, UIA_RangeValueValuePropertyId,
    UIA_SelectionItemIsSelectedPropertyId, UIA_SelectionItemPatternId, UIA_SliderControlTypeId,
    UIA_TabItemControlTypeId, UIA_TextControlTypeId, UIA_TogglePatternId,
    UIA_ToggleToggleStatePropertyId, UIA_ValuePatternId, UIA_ValueValuePropertyId,
    UiaDisconnectAllProviders, UiaHostProviderFromHwnd, UiaRaiseAutomationEvent,
    UiaRaiseAutomationPropertyChangedEvent, UiaRaiseNotificationEvent,
    UiaRaiseStructureChangedEvent, UiaRect, UiaReturnRawElementProvider,
};
use windows::core::{
    BOOL, BSTR, ComObject, Error, IUnknown, IUnknownImpl, PCWSTR, Result, implement,
};

use crate::a11y::events::{Notification, Processing};
use crate::app::{App, Unavailable, with_app};
use crate::draw::widgets::WidgetId;
use crate::panels::convert::{BlockId as ConvertBlockId, Part as ConvertPart};
use crate::panels::settings::settings_panel::RowId;
use lanterna_core::panels::transcript::Part;

/// An element of the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ElemId {
    /// The window itself (the fragment root).
    Root,
    /// A control of the bar (or the empty state's "open file" button).
    Bar(WidgetId),
    /// The 360 orient (a "reset view" button).
    Orient,
    AudioTitle,
    AudioDetails,
    /// The transcript panel under the compact player.
    TranscriptPane,
    TranscriptList,
    TranscriptMessage,
    /// A button of the panel.
    TranscriptButton(Part),
    /// Line `.0` of the transcript.
    TranscriptLine(usize),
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
    GearPane,
    GearBack(i32),
    GearRow(i32),
    ConvertPane,
    /// A part of the conversion panel.
    ConvertPart(ConvertPart),
    /// Something the conversion panel only shows.
    ConvertBlock(ConvertBlockId),
    /// The files that were not converted.
    ConvertList,
    EditPane,
    /// A part of the photo editor, or its crop frame over the picture.
    EditPart(PartId),
}

impl ElemId {
    /// The element of a part of the transcript panel.
    pub(crate) fn of_part(part: Part) -> ElemId {
        match part {
            Part::Line(index) => ElemId::TranscriptLine(index),
            part => ElemId::TranscriptButton(part),
        }
    }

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
                WidgetId::Convert => 129,
                WidgetId::Restore => 112,
                WidgetId::Close => 113,
                WidgetId::Skip => 114,
                WidgetId::NextPlay => 115,
                WidgetId::Settings => 117,
                WidgetId::Pip => 118,
                WidgetId::Zoom => 119,
                WidgetId::Rotate => 120,
                WidgetId::Slideshow => 121,
                WidgetId::Info => 122,
                WidgetId::Motion => 123,
                WidgetId::ResetView => 124,
                WidgetId::Turntable => 125,
                WidgetId::Wireframe => 126,
                WidgetId::Edit => 127,
                WidgetId::Transcript => 128,
                WidgetId::Recent(i) => 8000 + i32::from(i),
            },
            ElemId::Orient => 150,
            ElemId::AudioTitle => 151,
            ElemId::AudioDetails => 152,
            ElemId::TranscriptPane => 160,
            ElemId::TranscriptList => 161,
            ElemId::TranscriptMessage => 162,
            ElemId::TranscriptButton(part) => {
                170 + match part {
                    Part::Language => 0,
                    Part::Start => 1,
                    Part::Stop => 2,
                    Part::Translate => 3,
                    Part::StopTranslation => 4,
                    Part::ShowTranslations => 5,
                    Part::Copy => 6,
                    Part::Save => 7,
                    Part::Line(_) => 8,
                }
            }
            ElemId::TranscriptLine(i) => i32::MIN / 2 + i as i32,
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
            ElemId::GearPane => 240,
            ElemId::ConvertPane => 260,
            ElemId::ConvertList => 261,
            ElemId::ConvertPart(part) => 20_000 + crate::a11y::bridge::convert_code(part),
            ElemId::ConvertBlock(id) => 30_000 + crate::a11y::bridge::convert_block_code(id),
            ElemId::EditPane => 250,
            ElemId::EditPart(part) => 10_000 + part.code(),
            ElemId::GearBack(id) | ElemId::GearRow(id) => id,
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
    TabItem,
    Group,
    Pane,
    List,
    ListItem,
    Menu,
    MenuItem,
    ProgressBar,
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
    /// Expand/collapse state (`Some(false)` collapsed, `Some(true)` expanded).
    pub expand_collapse: Option<bool>,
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
            expand_collapse: None,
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
    let simple = if id == ElemId::Root {
        root(hwnd)
    } else {
        element(hwnd, id)
    };
    simple.cast()
}

fn navigate_from(
    hwnd: isize,
    from: ElemId,
    dir: NavigateDirection,
) -> Result<IRawElementProviderFragment> {
    let target = query(|a| navigate(from, dir, &|e| a.uia_parent(e), &|e| a.uia_children(e)))?;
    match target {
        Some(t) => fragment(hwnd, t),
        None => null(),
    }
}

// ---------------------------------------------------------------------------- the root

// The providers read state that lives on the UI thread, so they are not agile: COM then calls them
// through the single-threaded apartment of the window, which `options()` asks for.

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot,
    Agile = false
)]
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
    IValueProvider,
    IExpandCollapseProvider,
    Agile = false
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
        } else if pattern == UIA_ExpandCollapsePatternId && info.expand_collapse.is_some() {
            Ok(self.to_interface::<IExpandCollapseProvider>().into())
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
                    Role::TabItem => UIA_TabItemControlTypeId,
                    Role::Group => UIA_GroupControlTypeId,
                    Role::Pane => UIA_PaneControlTypeId,
                    Role::List => UIA_ListControlTypeId,
                    Role::ListItem => UIA_ListItemControlTypeId,
                    Role::Menu => UIA_MenuControlTypeId,
                    Role::MenuItem => UIA_MenuItemControlTypeId,
                    Role::ProgressBar => UIA_ProgressBarControlTypeId,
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
        } else if property == UIA_IsControlElementPropertyId
            || property == UIA_IsContentElementPropertyId
        {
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
        Ok(UiaRect {
            left,
            top,
            width,
            height,
        })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        null()
    }

    fn SetFocus(&self) -> Result<()> {
        match self.id {
            ElemId::ConvertPart(_) => {
                if !query(|a| a.uia_focus_convert(self.id))? {
                    return Err(unavailable());
                }
                Ok(())
            }
            ElemId::TranscriptButton(part) => {
                query(|a| a.transcript_focus(part))?;
                Ok(())
            }
            ElemId::TranscriptLine(index) => {
                query(|a| a.transcript_focus(Part::Line(index)))?;
                Ok(())
            }
            ElemId::PlaylistClose | ElemId::PlaylistItem(_) => {
                if !query(|a| a.uia_focus_playlist(self.id))? {
                    return Err(unavailable());
                }
                Ok(())
            }
            ElemId::GearBack(_) | ElemId::GearRow(_) => {
                if !query(|a| a.uia_focus_gear(self.id))? {
                    return Err(unavailable());
                }
                Ok(())
            }
            ElemId::EditPart(part) => {
                if !query(|a| a.uia_focus_edit(part))? {
                    return Err(unavailable());
                }
                Ok(())
            }
            ElemId::Bar(widget_id) => {
                if !query(|a| a.uia_focus_bar(widget_id))? {
                    return Err(unavailable());
                }
                Ok(())
            }
            _ => Err(Error::from_hresult(E_FAIL)),
        }
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        use windows::core::Interface;
        root(self.hwnd).cast()
    }
}

impl IInvokeProvider_Impl for ElementProvider_Impl {
    fn Invoke(&self) -> Result<()> {
        if query(|a| a.uia_invoke(self.id))? {
            Ok(())
        } else {
            Err(Error::from_hresult(E_FAIL))
        }
    }
}

impl IRangeValueProvider_Impl for ElementProvider_Impl {
    fn SetValue(&self, val: f64) -> Result<()> {
        if query(|a| a.uia_set_range(self.id, val))? {
            Ok(())
        } else {
            Err(Error::from_hresult(E_FAIL))
        }
    }

    fn Value(&self) -> Result<f64> {
        info_of(self.id)?
            .range
            .map(|r| r.value)
            .ok_or_else(unavailable)
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(matches!(self.id, ElemId::ConvertBlock(_)).into())
    }

    fn Maximum(&self) -> Result<f64> {
        info_of(self.id)?
            .range
            .map(|r| r.max)
            .ok_or_else(unavailable)
    }

    fn Minimum(&self) -> Result<f64> {
        info_of(self.id)?
            .range
            .map(|r| r.min)
            .ok_or_else(unavailable)
    }

    fn LargeChange(&self) -> Result<f64> {
        info_of(self.id)?
            .range
            .map(|r| r.large)
            .ok_or_else(unavailable)
    }

    fn SmallChange(&self) -> Result<f64> {
        info_of(self.id)?
            .range
            .map(|r| r.small)
            .ok_or_else(unavailable)
    }
}

impl IToggleProvider_Impl for ElementProvider_Impl {
    fn Toggle(&self) -> Result<()> {
        if query(|a| a.uia_toggle(self.id))? {
            Ok(())
        } else {
            Err(Error::from_hresult(E_FAIL))
        }
    }

    fn ToggleState(&self) -> Result<ToggleState> {
        let on = info_of(self.id)?.toggle.ok_or_else(unavailable)?;
        Ok(if on { ToggleState_On } else { ToggleState_Off })
    }
}

impl ISelectionItemProvider_Impl for ElementProvider_Impl {
    fn Select(&self) -> Result<()> {
        if query(|a| a.uia_select(self.id))? {
            Ok(())
        } else {
            Err(Error::from_hresult(E_FAIL))
        }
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
        if matches!(self.id, ElemId::TranscriptLine(_)) {
            info_of(self.id)?;
            Ok(element(self.hwnd, ElemId::TranscriptList))
        } else if matches!(self.id, ElemId::PlaylistItem(_)) {
            info_of(self.id)?;
            Ok(element(self.hwnd, ElemId::PlaylistList))
        } else if matches!(self.id, ElemId::GearRow(_) | ElemId::EditPart(_)) {
            info_of(self.id)?;
            let parent = query(|app| app.uia_parent(self.id))?.ok_or_else(unavailable)?;
            Ok(element(self.hwnd, parent))
        } else {
            null()
        }
    }
}

impl IExpandCollapseProvider_Impl for ElementProvider_Impl {
    fn Expand(&self) -> Result<()> {
        if query(|a| a.uia_expand(self.id))? {
            Ok(())
        } else {
            Err(Error::from_hresult(E_FAIL))
        }
    }

    fn Collapse(&self) -> Result<()> {
        if query(|a| a.uia_collapse(self.id))? {
            Ok(())
        } else {
            Err(Error::from_hresult(E_FAIL))
        }
    }

    fn ExpandCollapseState(&self) -> Result<ExpandCollapseState> {
        let expanded = info_of(self.id)?.expand_collapse.ok_or_else(unavailable)?;
        Ok(if expanded {
            ExpandCollapseState_Expanded
        } else {
            ExpandCollapseState_Collapsed
        })
    }
}

impl IValueProvider_Impl for ElementProvider_Impl {
    fn SetValue(&self, _val: &PCWSTR) -> Result<()> {
        Err(Error::from_hresult(E_ACCESSDENIED))
    }

    fn Value(&self) -> Result<BSTR> {
        Ok(BSTR::from(
            info_of(self.id)?.value.unwrap_or_default().as_str(),
        ))
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(true.into())
    }
}

// ---------------------------------------------------------------------------- entry points

/// Answers `WM_GETOBJECT` for the UI Automation root object; `None` for anything else.
pub fn answer(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    lanterna_kit::a11y::uia::answer_root(hwnd, wparam, lparam, || root(hwnd.0 as isize))
}

pub use lanterna_kit::a11y::uia::clients_are_listening;

/// Tells automation clients the window is gone: they drop the providers they hold now, instead of
/// getting "element not available" errors once the application state has been freed.
pub fn disconnect(hwnd: HWND) {
    // SAFETY: plain calls; a null provider with zero parameters releases the window's provider.
    unsafe {
        UiaReturnRawElementProvider(
            hwnd,
            WPARAM(0),
            LPARAM(0),
            None::<&IRawElementProviderSimple>,
        );
        if let Err(e) = UiaDisconnectAllProviders() {
            log::debug!("cannot disconnect the automation providers: {e}");
        }
    }
}

/// Tells listening clients that the children of the window changed: an overlay opened or closed, so the
/// controls behind it appeared or went away. Without it a screen reader keeps the old tree.
pub fn raise_root_structure_changed(hwnd: HWND) {
    if clients_are_listening() {
        let provider = root(hwnd.0 as isize);
        // SAFETY: the provider outlives the event; invalidating all children needs no child runtime id.
        if let Err(e) = unsafe {
            UiaRaiseStructureChangedEvent(
                &provider,
                StructureChangeType_ChildrenInvalidated,
                std::ptr::null_mut(),
                0,
            )
        } {
            log::debug!("cannot raise the window structure event: {e}");
        }
    }
}

/// The lines in sight, the buttons or the message of the transcript panel came or went.
pub fn raise_transcript_changed(hwnd: HWND) {
    if clients_are_listening() {
        for id in [ElemId::TranscriptPane, ElemId::TranscriptList] {
            let provider = element(hwnd.0 as isize, id);
            // SAFETY: the provider outlives the event; invalidating all children needs no child
            // runtime id.
            if let Err(e) = unsafe {
                UiaRaiseStructureChangedEvent(
                    &provider,
                    StructureChangeType_ChildrenInvalidated,
                    std::ptr::null_mut(),
                    0,
                )
            } {
                log::debug!("cannot raise the transcript change event: {e}");
            }
        }
    }
}

pub fn raise_playlist_changed(hwnd: HWND) {
    if clients_are_listening() {
        let provider = element(hwnd.0 as isize, ElemId::PlaylistList);
        // SAFETY: the provider outlives the event; invalidating all children needs no child runtime id.
        if let Err(e) = unsafe {
            UiaRaiseStructureChangedEvent(
                &provider,
                StructureChangeType_ChildrenInvalidated,
                std::ptr::null_mut(),
                0,
            )
        } {
            log::debug!("cannot raise the playlist change event: {e}");
        }
    }
}

pub fn raise_convert_changed(hwnd: HWND) {
    if clients_are_listening() {
        let provider = element(hwnd.0 as isize, ElemId::ConvertPane);
        // SAFETY: the provider outlives the event; invalidating all children needs no child runtime id.
        if let Err(e) = unsafe {
            UiaRaiseStructureChangedEvent(
                &provider,
                StructureChangeType_ChildrenInvalidated,
                std::ptr::null_mut(),
                0,
            )
        } {
            log::debug!("cannot raise the conversion change event: {e}");
        }
    }
}

pub fn raise_gear_changed(hwnd: HWND) {
    if clients_are_listening() {
        let provider = element(hwnd.0 as isize, ElemId::GearPane);
        // SAFETY: the provider outlives the event; invalidating all children needs no child runtime id.
        if let Err(e) = unsafe {
            UiaRaiseStructureChangedEvent(
                &provider,
                StructureChangeType_ChildrenInvalidated,
                std::ptr::null_mut(),
                0,
            )
        } {
            log::debug!("cannot raise the gear change event: {e}");
        }
    }
}

/// Tells listening clients that the parts of the photo editor are other ones now.
pub fn raise_edit_changed(hwnd: HWND) {
    let provider = element(hwnd.0 as isize, ElemId::EditPane);
    // SAFETY: the provider outlives the event; invalidating all children needs no child runtime id.
    if let Err(e) = unsafe {
        UiaRaiseStructureChangedEvent(
            &provider,
            StructureChangeType_ChildrenInvalidated,
            std::ptr::null_mut(),
            0,
        )
    } {
        log::debug!("cannot raise the photo editor change event: {e}");
    }
}

/// Tells listening clients that the name of `id` changed, so cached names are dropped.
pub fn raise_name_changed(hwnd: HWND, id: ElemId, old: &str, new: &str) {
    let provider = if id == ElemId::Root {
        root(hwnd.0 as isize)
    } else {
        element(hwnd.0 as isize, id)
    };
    let (old, new) = (VARIANT::from(old), VARIANT::from(new));
    // SAFETY: the provider and both variants outlive the call.
    if let Err(e) =
        unsafe { UiaRaiseAutomationPropertyChangedEvent(&provider, UIA_NamePropertyId, &old, &new) }
    {
        log::debug!("cannot raise the name change event: {e}");
    }
}

fn provider_of(hwnd: HWND, id: ElemId) -> IRawElementProviderSimple {
    if id == ElemId::Root {
        root(hwnd.0 as isize)
    } else {
        element(hwnd.0 as isize, id)
    }
}

/// Tells listening clients that the range value of `id` changed.
pub fn raise_value_changed(hwnd: HWND, id: ElemId, old: f64, new: f64) {
    let provider = provider_of(hwnd, id);
    let (old, new) = (VARIANT::from(old), VARIANT::from(new));
    // SAFETY: the provider and both variants outlive the call.
    if let Err(e) = unsafe {
        UiaRaiseAutomationPropertyChangedEvent(&provider, UIA_RangeValueValuePropertyId, &old, &new)
    } {
        log::debug!("cannot raise the value change event: {e}");
    }
}

fn raise_property(hwnd: HWND, id: ElemId, property: UIA_PROPERTY_ID, old: VARIANT, new: VARIANT) {
    let provider = provider_of(hwnd, id);
    // SAFETY: the provider and both variants outlive the call.
    if let Err(e) =
        unsafe { UiaRaiseAutomationPropertyChangedEvent(&provider, property, &old, &new) }
    {
        log::debug!("cannot raise the property change event: {e}");
    }
}

pub fn raise_text_value_changed(hwnd: HWND, id: ElemId, old: Option<&str>, new: Option<&str>) {
    let variant = |value: Option<&str>| value.map(VARIANT::from).unwrap_or_default();
    raise_property(
        hwnd,
        id,
        UIA_ValueValuePropertyId,
        variant(old),
        variant(new),
    );
}

pub fn raise_selected_changed(hwnd: HWND, id: ElemId, old: bool, new: bool) {
    raise_property(
        hwnd,
        id,
        UIA_SelectionItemIsSelectedPropertyId,
        VARIANT::from(old),
        VARIANT::from(new),
    );
}

pub fn raise_expanded_changed(hwnd: HWND, id: ElemId, old: bool, new: bool) {
    let state = |expanded| {
        VARIANT::from(if expanded {
            ExpandCollapseState_Expanded.0
        } else {
            ExpandCollapseState_Collapsed.0
        })
    };
    raise_property(
        hwnd,
        id,
        UIA_ExpandCollapseExpandCollapseStatePropertyId,
        state(old),
        state(new),
    );
}

/// Tells listening clients that the toggle state of `id` changed.
pub fn raise_toggle_changed(hwnd: HWND, id: ElemId, old: bool, new: bool) {
    let provider = provider_of(hwnd, id);
    let state = |on: bool| {
        VARIANT::from(if on {
            ToggleState_On.0
        } else {
            ToggleState_Off.0
        })
    };
    let (old, new) = (state(old), state(new));
    // SAFETY: the provider and both variants outlive the call.
    if let Err(e) = unsafe {
        UiaRaiseAutomationPropertyChangedEvent(
            &provider,
            UIA_ToggleToggleStatePropertyId,
            &old,
            &new,
        )
    } {
        log::debug!("cannot raise the toggle change event: {e}");
    }
}

/// Tells listening clients that the enabled state of `id` changed.
pub fn raise_enabled_changed(hwnd: HWND, id: ElemId, old: bool, new: bool) {
    let provider = provider_of(hwnd, id);
    let (old, new) = (VARIANT::from(old), VARIANT::from(new));
    // SAFETY: the provider and both variants outlive the call.
    if let Err(e) = unsafe {
        UiaRaiseAutomationPropertyChangedEvent(&provider, UIA_IsEnabledPropertyId, &old, &new)
    } {
        log::debug!("cannot raise the enabled change event: {e}");
    }
}

/// Tells listening clients that the offscreen state of `id` changed.
pub fn raise_offscreen_changed(hwnd: HWND, id: ElemId, old: bool, new: bool) {
    let provider = provider_of(hwnd, id);
    let (old, new) = (VARIANT::from(old), VARIANT::from(new));
    // SAFETY: the provider and both variants outlive the call.
    if let Err(e) = unsafe {
        UiaRaiseAutomationPropertyChangedEvent(&provider, UIA_IsOffscreenPropertyId, &old, &new)
    } {
        log::debug!("cannot raise the offscreen change event: {e}");
    }
}

/// Sends a message to the screen reader's live region (what Narrator and NVDA read aloud).
pub fn raise_notification(hwnd: HWND, notification: &Notification) {
    let provider = root(hwnd.0 as isize);
    let processing = match notification.processing {
        Processing::Queued => NotificationProcessing_All,
    };
    let text = BSTR::from(notification.text.as_str());
    let activity = BSTR::from("lanterna.osd");
    // SAFETY: the provider and both strings outlive the call.
    if let Err(e) = unsafe {
        UiaRaiseNotificationEvent(
            &provider,
            NotificationKind_ActionCompleted,
            processing,
            &text,
            &activity,
        )
    } {
        log::debug!("cannot raise the notification event: {e}");
    }
}

/// Tells listening clients that the keyboard focus moved to `id`.
pub fn raise_focus_changed(hwnd: HWND, id: ElemId) {
    if !clients_are_listening() {
        return;
    }
    let provider = if id == ElemId::Root {
        root(hwnd.0 as isize)
    } else {
        element(hwnd.0 as isize, id)
    };
    // SAFETY: the provider outlives the call.
    if let Err(e) = unsafe { UiaRaiseAutomationEvent(&provider, UIA_AutomationFocusChangedEventId) }
    {
        log::debug!("cannot raise the focus event: {e}");
    }
}

#[cfg(test)]
mod tests;
