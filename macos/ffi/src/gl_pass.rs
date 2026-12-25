//! The passes of core (`lanterna_core::gl_pass`) for Swift, with the views and edits the checks draw them on. The app's
//! `SpherePass` and `EditPassDrawer` wrap them; `GLPassTests` draws the checks through them. Every method needs the
//! OpenGL context of the target current on the calling thread.

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use lanterna_core as lc;
use lc::gl_pass::{EditPreviewPass, Format, Rows, SpherePass, sphere_source_size};
use lc::video360::projection::IDENTITY;
use lc::video360::shader::SphereUniforms;

use crate::error::LanternaError;
use crate::listener::RenderHost;
use crate::player::Player;
use crate::sync::lock_unpoisoned;
use crate::view360::{Projection, ViewState};

/// The framebuffer a pass has mpv draw into, and its size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct GlOffscreen {
    pub fbo: u32,
    pub width: i32,
    pub height: i32,
}

impl From<lc::gl_pass::Offscreen> for GlOffscreen {
    fn from(o: lc::gl_pass::Offscreen) -> Self {
        GlOffscreen {
            fbo: o.fbo,
            width: o.size.0,
            height: o.size.1,
        }
    }
}

fn unsupported(message: String) -> LanternaError {
    LanternaError::Unsupported { message }
}

fn format_of(half_float: bool) -> Format {
    if half_float {
        Format::Rgba16f
    } else {
        Format::Rgba8
    }
}

/// A pass holds raw GL function pointers and object names that are only good on the thread that has the context
/// current. Every method is called with that context current on that one thread; the mutex is for Swift's `Sendable`
/// checks, as in `ModelRenderer`.
struct OnGlThread<T>(T);

// SAFETY: see `OnGlThread`: the value is used only under the mutex with the context current.
unsafe impl<T> Send for OnGlThread<T> {}

/// The sphere pass of 360 video on the context that is current.
#[derive(uniffi::Object)]
pub struct SphereGlPass {
    pass: Mutex<Option<OnGlThread<SpherePass>>>,
}

#[uniffi::export]
impl SphereGlPass {
    /// Builds the pass on the current context, resolving GL functions through `host`, which is not kept. Targets have
    /// their first row at the bottom, as the layer's have. The offscreen picture is capped only by the context's
    /// texture limit.
    #[uniffi::constructor]
    pub fn new(host: Arc<dyn RenderHost>) -> Result<Arc<SphereGlPass>, LanternaError> {
        // SAFETY: the app calls this with its context current on this thread, and `get_proc_address` returns the
        // addresses of that context's functions (0 for an unknown name).
        let pass = unsafe {
            SpherePass::new(
                |name| host.get_proc_address(name.to_string()) as usize as *const c_void,
                Rows::BottomUp,
            )
        }
        .map_err(unsupported)?
        .with_max_side(i32::MAX);
        Ok(Arc::new(SphereGlPass {
            pass: Mutex::new(Some(OnGlThread(pass))),
        }))
    }

    /// The framebuffer mpv draws the flat picture into for a video of `video_width` x `video_height` pixels shown on
    /// a target of `target_width` x `target_height`, half-float when `half_float`.
    pub fn prepare(
        &self,
        projection: Projection,
        video_width: u32,
        video_height: u32,
        target_width: i32,
        target_height: i32,
        half_float: bool,
    ) -> Result<GlOffscreen, LanternaError> {
        let projection = lc::Projection::from(projection);
        let size = sphere_source_size(
            &projection,
            (video_width, video_height),
            (target_width, target_height),
        );
        let mut guard = lock_unpoisoned(&self.pass);
        let Some(OnGlThread(pass)) = guard.as_mut() else {
            return Err(unsupported("the pass was released".into()));
        };
        // SAFETY: the app has the context current.
        unsafe { pass.prepare(size, format_of(half_float)) }
            .map(GlOffscreen::from)
            .map_err(unsupported)
    }

    /// Draws the picture mpv put into the offscreen framebuffer as `view` of `projection`, levelled when `level`, into
    /// framebuffer `target` of `width` x `height` pixels.
    pub fn draw(
        &self,
        view: ViewState,
        projection: Projection,
        level: bool,
        target: u32,
        width: i32,
        height: i32,
    ) -> Result<(), LanternaError> {
        let projection = lc::Projection::from(projection);
        let view = lc::ViewState {
            yaw: view.yaw,
            pitch: view.pitch,
            roll: view.roll,
            fov: view.fov,
        };
        let rotation =
            lc::video360::view360::level_rotation(&projection, level).unwrap_or(IDENTITY);
        // The shader crops a stereo picture itself: mpv does not.
        let values = SphereUniforms::new(&view, &projection, rotation, false);
        let mut guard = lock_unpoisoned(&self.pass);
        let Some(OnGlThread(pass)) = guard.as_mut() else {
            return Err(unsupported("the pass was released".into()));
        };
        // SAFETY: the app has the context current.
        unsafe { pass.draw(&values, target, (width, height), false) }.map_err(unsupported)
    }

    /// Frees every GL object. Call it with the context current.
    pub fn release(&self) {
        if let Some(OnGlThread(mut pass)) = lock_unpoisoned(&self.pass).take() {
            // SAFETY: the app has the context current.
            unsafe { pass.free() };
        }
    }
}

/// What `EditGlPass` holds while a picture is edited.
struct EditState {
    pass: EditPreviewPass,
    /// The pass of the frame `prepare` was given, which `draw` draws again.
    data: lc::image::edit::EditPass,
}

/// The edit preview pass on the context that is current. It holds nothing until a picture is edited: resolving the
/// context's GL functions takes hundreds of calls into the app, too many for every frame of a video.
#[derive(Default, uniffi::Object)]
pub struct EditGlPass {
    state: Mutex<Option<OnGlThread<EditState>>>,
}

impl EditGlPass {
    /// Makes the pass (the first time) and its textures for `data`, and keeps it for `draw`.
    fn make(
        &self,
        host: &dyn RenderHost,
        data: lc::image::edit::EditPass,
        half_float: bool,
    ) -> Result<GlOffscreen, LanternaError> {
        let mut guard = lock_unpoisoned(&self.state);
        let state = match guard.take() {
            Some(OnGlThread(EditState { pass, .. })) => EditState { pass, data },
            None => {
                // SAFETY: as `SphereGlPass::new`.
                let pass = unsafe {
                    EditPreviewPass::new(|name| {
                        host.get_proc_address(name.to_string()) as usize as *const c_void
                    })
                }
                .map_err(unsupported)?;
                EditState { pass, data }
            }
        };
        let OnGlThread(state) = guard.insert(OnGlThread(state));
        // SAFETY: the app has the context current.
        unsafe { state.pass.prepare(&state.data, format_of(half_float)) }
            .map(GlOffscreen::from)
            .map_err(unsupported)
    }
}

#[uniffi::export]
impl EditGlPass {
    /// Needs no context and makes no GL object.
    #[uniffi::constructor]
    pub fn new() -> Arc<EditGlPass> {
        Arc::default()
    }

    /// The framebuffer mpv draws the picture into, for the edit `player` has open on a surface of `surface_width` x
    /// `surface_height` pixels, half-float when `half_float`. GL functions are resolved through `host`, which is not
    /// kept. `None`, with everything the pass held freed, while no picture is edited: the caller draws the picture as
    /// always.
    pub fn prepare(
        &self,
        host: Arc<dyn RenderHost>,
        player: Arc<Player>,
        surface_width: u32,
        surface_height: u32,
        half_float: bool,
    ) -> Result<Option<GlOffscreen>, LanternaError> {
        let Some(data) = player.inner.edit_pass(surface_width, surface_height) else {
            self.release();
            return Ok(None);
        };
        self.make(host.as_ref(), data, half_float).map(Some)
    }

    /// Like `prepare`, for the edit check `name` (see `glCheckEdits`) of a picture of `picture_width` x
    /// `picture_height` pixels, with no player: only the checks use it.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_check(
        &self,
        host: Arc<dyn RenderHost>,
        name: String,
        picture_width: u32,
        picture_height: u32,
        surface_width: u32,
        surface_height: u32,
        half_float: bool,
    ) -> Result<GlOffscreen, LanternaError> {
        let data = check_pass(
            &name,
            (picture_width, picture_height),
            (surface_width, surface_height),
        )?;
        self.make(host.as_ref(), data, half_float)
    }

    /// Draws the picture mpv put into the offscreen framebuffer, edited as `prepare` said, into framebuffer `target`
    /// of `width` x `height` pixels.
    pub fn draw(&self, target: u32, width: i32, height: i32) -> Result<(), LanternaError> {
        let mut guard = lock_unpoisoned(&self.state);
        let Some(OnGlThread(state)) = guard.as_mut() else {
            return Err(unsupported("the pass was not prepared".into()));
        };
        // SAFETY: the app has the context current.
        unsafe { state.pass.draw(&state.data, target, (width, height), false) }.map_err(unsupported)
    }

    /// Frees every GL object; `prepare` makes them again. Call it with the context current.
    pub fn release(&self) {
        if let Some(OnGlThread(mut state)) = lock_unpoisoned(&self.state).take() {
            // SAFETY: the app has the context current.
            unsafe { state.pass.free() };
        }
    }
}

fn check_pass(
    name: &str,
    picture: (u32, u32),
    surface: (u32, u32),
) -> Result<lc::image::edit::EditPass, LanternaError> {
    lc::gl_pass::edit_checks()
        .into_iter()
        .find(|(known, _)| *known == name)
        .map(|(_, adjustments)| lc::gl_pass::edit_pass_for_checks(picture, &adjustments, surface))
        .ok_or_else(|| LanternaError::InvalidArgument {
            message: format!("no edit check named {name}"),
        })
}

/// One view of one projection the sphere pass is checked on.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct GlSphereCheck {
    pub name: String,
    pub projection: Projection,
    pub view: ViewState,
}

/// The views the sphere pass is checked on (`lanterna_core::gl_pass::sphere_checks`).
#[uniffi::export]
pub fn gl_check_spheres() -> Vec<GlSphereCheck> {
    lc::gl_pass::sphere_checks()
        .into_iter()
        .map(|c| GlSphereCheck {
            name: c.name.to_owned(),
            projection: c.projection.into(),
            view: c.view.into(),
        })
        .collect()
}

/// The names of the edits the edit pass is checked on.
#[uniffi::export]
pub fn gl_check_edits() -> Vec<String> {
    lc::gl_pass::edit_checks()
        .into_iter()
        .map(|(name, _)| name.to_owned())
        .collect()
}

/// The colours of the synthetic picture the checks draw: four columns, two rows, red green blue and so on, as
/// 24-bit numbers 0xRRGGBB, the top row first.
#[uniffi::export]
pub fn gl_check_cells() -> Vec<u32> {
    lc::gl_pass::CHECK_CELLS
        .iter()
        .flatten()
        .map(|[r, g, b]| (u32::from(*r) << 16) | (u32::from(*g) << 8) | u32::from(*b))
        .collect()
}
