//! Whether the monitor a window is on shows HDR, and how bright it is: what the player needs to
//! show a photo with a gain map in HDR. The decision is a pure function over what the system said;
//! the system calls are in [`read`].

#![allow(unsafe_code)]

use lanterna_core::HdrScreen;
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SDR_WHITE_LEVEL,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
    QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput6};
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::core::Interface;

/// The SDR white level the system reports is in thousandths of 80 nits: 1000 is 80 nits.
const WHITE_LEVEL_UNIT_NITS: f64 = 80.0 / 1000.0;
/// What Windows uses for SDR white when it gives no level.
const DEFAULT_WHITE_NITS: f64 = 80.0;

/// What the system says about one monitor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    /// Windows shows this monitor in HDR now (its colour space is BT.2020 PQ).
    pub hdr_on: bool,
    /// The luminance the monitor reaches for a small bright area, in nits.
    pub max_luminance: f32,
    /// The "SDR content brightness" setting, when the system gave it.
    pub sdr_white_level: Option<u32>,
}

/// The screen to tell the player: `None` when HDR is off or the numbers are no luminance. The
/// player rounds the values and finds out whether there is room above white.
pub fn decide(reading: &Reading) -> Option<HdrScreen> {
    if !reading.hdr_on || !reading.max_luminance.is_finite() || reading.max_luminance <= 0.0 {
        return None;
    }
    let white_nits = reading
        .sdr_white_level
        .filter(|level| *level > 0)
        .map_or(DEFAULT_WHITE_NITS, |level| {
            f64::from(level) * WHITE_LEVEL_UNIT_NITS
        });
    Some(HdrScreen {
        white_nits,
        peak_nits: f64::from(reading.max_luminance),
    })
}

/// The screen of `monitor` as the system describes it now. The factory is made anew each time: an
/// old one does not see a monitor that switched HDR on or off.
pub fn measure(monitor: HMONITOR) -> Option<HdrScreen> {
    // SAFETY: plain system calls over structures this function owns.
    unsafe { read(monitor) }.and_then(|reading| decide(&reading))
}

unsafe fn read(monitor: HMONITOR) -> Option<Reading> {
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    let mut adapter = 0;
    while let Ok(a) = unsafe { factory.EnumAdapters1(adapter) } {
        let mut output = 0;
        while let Ok(o) = unsafe { a.EnumOutputs(output) } {
            if let Ok(desc) = unsafe { o.GetDesc() }
                && desc.Monitor == monitor
            {
                let described = unsafe { o.cast::<IDXGIOutput6>().ok()?.GetDesc1() }.ok()?;
                return Some(Reading {
                    hdr_on: described.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020,
                    max_luminance: described.MaxLuminance,
                    sdr_white_level: unsafe { sdr_white_level(&desc.DeviceName) },
                });
            }
            output += 1;
        }
        adapter += 1;
    }
    None
}

/// The SDR white level of the display whose GDI name (`\\.\DISPLAY1`) is `device`.
unsafe fn sdr_white_level(device: &[u16]) -> Option<u32> {
    let (mut paths, mut modes) = (0u32, 0u32);
    unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) }
        .ok()
        .ok()?;
    let mut path_info = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
    let mut mode_info = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
    unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut paths,
            path_info.as_mut_ptr(),
            &mut modes,
            mode_info.as_mut_ptr(),
            None,
        )
    }
    .ok()
    .ok()?;
    let name = |text: &[u16]| {
        text.iter()
            .take_while(|c| **c != 0)
            .copied()
            .collect::<Vec<_>>()
    };
    let wanted = name(device);
    path_info.iter().take(paths as usize).find_map(|path| {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
        source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
        source.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
        source.header.adapterId = path.sourceInfo.adapterId;
        source.header.id = path.sourceInfo.id;
        if unsafe { DisplayConfigGetDeviceInfo(&mut source.header) } != 0
            || name(&source.viewGdiDeviceName) != wanted
        {
            return None;
        }
        let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL::default();
        white.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL;
        white.header.size = size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32;
        white.header.adapterId = path.targetInfo.adapterId;
        white.header.id = path.targetInfo.id;
        (unsafe { DisplayConfigGetDeviceInfo(&mut white.header) } == 0)
            .then_some(white.SDRWhiteLevel)
    })
}

#[cfg(test)]
mod tests;
