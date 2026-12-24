//! Screenshots the host draws: the 360 view, and the frame with the log colours (see
//! `RenderHost::save_still` in the core). The picture is drawn on the main loop into a framebuffer of its
//! own, between two redraws of the window; the thread that asked waits for its pixels and writes the PNG.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use gtk::gdk;
use gtk::glib::{self, SendWeakRef};
use gtk::prelude::*;
use lanterna_core::video360::offscreen::texture_size;
use lanterna_core::{Player, Still};

use super::VideoFrame;
use super::gl::{FRAMEBUFFER_BINDING, GetIntegerv, GlLoader, VIEWPORT};
use crate::view360::sphere::{self, SpherePass};

const TEXTURE_2D: u32 = 0x0DE1;
const RGBA: u32 = 0x1908;
const RGBA8: i32 = 0x8058;
const UNSIGNED_BYTE: u32 = 0x1401;
const FRAMEBUFFER: u32 = 0x8D40;
const COLOR_ATTACHMENT0: u32 = 0x8CE0;
const FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
const MAX_TEXTURE_SIZE: u32 = 0x0D33;
const TEXTURE_MIN_FILTER: u32 = 0x2801;
const NEAREST: i32 = 0x2600;

/// Longest the asking thread waits for the main loop: it is only that long when the app hangs.
const PATIENCE: Duration = Duration::from_secs(10);

/// The pixels of a still: RGBA, first row at the top.
pub struct Picture {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Picture {
    /// Writes the picture to `path` as a PNG (without alpha: a video has none).
    fn save(self, path: &str) -> Result<(), String> {
        let rgb: Vec<u8> = self
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        drop(self.pixels);
        let texture = gdk::MemoryTexture::new(
            self.width as i32,
            self.height as i32,
            gdk::MemoryFormat::R8g8b8,
            &glib::Bytes::from_owned(rgb),
            self.width as usize * 3,
        );
        texture.save_to_png(path).map_err(|e| e.to_string())
    }
}

/// The asking side, held by the `RenderHost` of a video path.
pub struct Stills {
    frame: SendWeakRef<VideoFrame>,
    /// The renderer is going away: nobody draws the picture any more.
    closed: Arc<AtomicBool>,
}

impl Stills {
    pub fn new(frame: SendWeakRef<VideoFrame>, closed: Arc<AtomicBool>) -> Stills {
        Stills { frame, closed }
    }

    /// Has the main loop draw `still` and writes it to `path`. Never from the main loop itself.
    pub fn save(&self, still: Still, path: &str) -> bool {
        let result = self.ask(still).and_then(|picture| picture.save(path));
        if let Err(e) = &result {
            eprintln!("lanterna: screenshot: {e}");
        }
        result.is_ok()
    }

    fn ask(&self, still: Still) -> Result<Picture, String> {
        let (reply, picture): (SyncSender<Result<Picture, String>>, _) = sync_channel(1);
        let frame = self.frame.clone();
        glib::MainContext::default().invoke(move || {
            if let Some(frame) = frame.upgrade() {
                let _ = reply.send(frame.draw_still(still));
            }
        });
        let began = Instant::now();
        loop {
            match picture.recv_timeout(Duration::from_millis(50)) {
                Ok(result) => return result,
                Err(RecvTimeoutError::Timeout)
                    if !self.closed.load(Ordering::Acquire) && began.elapsed() < PATIENCE => {}
                Err(_) => return Err("the video is not drawn any more".into()),
            }
        }
    }
}

type GenObjects = unsafe extern "system" fn(i32, *mut u32);
type DeleteObjects = unsafe extern "system" fn(i32, *const u32);
type Bind = unsafe extern "system" fn(u32, u32);
type TexImage =
    unsafe extern "system" fn(u32, i32, i32, i32, i32, i32, u32, u32, *const std::ffi::c_void);
type TexParameter = unsafe extern "system" fn(u32, u32, i32);
type Attach = unsafe extern "system" fn(u32, u32, u32, u32, i32);
type CheckStatus = unsafe extern "system" fn(u32) -> u32;
type Viewport = unsafe extern "system" fn(i32, i32, i32, i32);
type ReadPixels = unsafe extern "system" fn(i32, i32, i32, i32, u32, u32, *mut std::ffi::c_void);

/// Draws `still` and reads it back, with the GL context of the player's renderer current. `surface` is
/// what the window shows now in device pixels, `video` the size of the open video. The window's own
/// picture must be drawn again afterwards.
pub fn draw(
    loader: &GlLoader,
    player: &Player,
    pass: Option<&mut SpherePass>,
    still: Still,
    surface: (i32, i32),
    video: (u32, u32),
) -> Result<Picture, String> {
    let get_integerv: GetIntegerv = loader.function("glGetIntegerv").ok_or("no glGetIntegerv")?;
    let mut limit = 4096;
    // SAFETY: the context is current; `limit` is a valid out-parameter.
    unsafe { get_integerv(MAX_TEXTURE_SIZE, &mut limit) };
    let wanted = match still {
        Still::View => (surface.0.max(0) as u32, surface.1.max(0) as u32),
        Still::Frame { width, height } => (width, height),
    };
    if wanted.0 == 0 || wanted.1 == 0 {
        return Err("the video has no size".into());
    }
    let (width, height) = texture_size(wanted, limit.max(1) as u32);
    let size = (width as i32, height as i32);
    let pixels = offscreen(loader, get_integerv, size, |target| {
        // A sphere the pass cannot draw is flat on screen too.
        if still == Still::View
            && let Some(view) = sphere::active(player)
            && let Some(pass) = pass
            && !pass.is_broken()
        {
            return pass
                .render(view, video, target, size, true, |fbo, w, h| {
                    player.render_still(still, fbo, w, h)
                })
                .map(|_| ());
        }
        player
            .render_still(still, target, size.0, size.1)
            .map_err(|e| format!("cannot draw the video: {e}"))
    })?;
    Ok(Picture {
        width,
        height,
        pixels,
    })
}

/// Runs `draw` on a new framebuffer of `size` pixels and returns what it drew. The viewport comes back as
/// it was: GTK sets it when the area is resized, and the area's redraw reads its size from it.
fn offscreen(
    loader: &GlLoader,
    get_integerv: GetIntegerv,
    (w, h): (i32, i32),
    draw: impl FnOnce(i32) -> Result<(), String>,
) -> Result<Vec<u8>, String> {
    fn find<F: Copy>(loader: &GlLoader, name: &str) -> Result<F, String> {
        loader.function(name).ok_or_else(|| format!("no {name}"))
    }
    let gen_textures: GenObjects = find(loader, "glGenTextures")?;
    let delete_textures: DeleteObjects = find(loader, "glDeleteTextures")?;
    let bind_texture: Bind = find(loader, "glBindTexture")?;
    let tex_image: TexImage = find(loader, "glTexImage2D")?;
    let tex_parameter: TexParameter = find(loader, "glTexParameteri")?;
    let gen_framebuffers: GenObjects = find(loader, "glGenFramebuffers")?;
    let delete_framebuffers: DeleteObjects = find(loader, "glDeleteFramebuffers")?;
    let bind_framebuffer: Bind = find(loader, "glBindFramebuffer")?;
    let attach: Attach = find(loader, "glFramebufferTexture2D")?;
    let check: CheckStatus = find(loader, "glCheckFramebufferStatus")?;
    let set_viewport: Viewport = find(loader, "glViewport")?;
    let read_pixels: ReadPixels = find(loader, "glReadPixels")?;
    let (mut texture, mut fbo, mut previous) = (0, 0, 0);
    let mut viewport = [0; 4];
    // SAFETY: the context is current; the objects are made and freed here, every pointer is valid, and the
    // buffer handed to `glReadPixels` holds w*h RGBA pixels.
    unsafe {
        get_integerv(FRAMEBUFFER_BINDING, &mut previous);
        get_integerv(VIEWPORT, viewport.as_mut_ptr());
        gen_textures(1, &mut texture);
        bind_texture(TEXTURE_2D, texture);
        tex_image(
            TEXTURE_2D,
            0,
            RGBA8,
            w,
            h,
            0,
            RGBA,
            UNSIGNED_BYTE,
            std::ptr::null(),
        );
        tex_parameter(TEXTURE_2D, TEXTURE_MIN_FILTER, NEAREST);
        bind_texture(TEXTURE_2D, 0);
        gen_framebuffers(1, &mut fbo);
        bind_framebuffer(FRAMEBUFFER, fbo);
        attach(FRAMEBUFFER, COLOR_ATTACHMENT0, TEXTURE_2D, texture, 0);
        let result = if check(FRAMEBUFFER) == FRAMEBUFFER_COMPLETE {
            draw(fbo as i32).map(|()| {
                let mut pixels = vec![0u8; w as usize * h as usize * 4];
                bind_framebuffer(FRAMEBUFFER, fbo);
                read_pixels(0, 0, w, h, RGBA, UNSIGNED_BYTE, pixels.as_mut_ptr().cast());
                pixels
            })
        } else {
            Err(format!("no framebuffer of {w}x{h}"))
        };
        bind_framebuffer(FRAMEBUFFER, previous as u32);
        let [x, y, width, height] = viewport;
        set_viewport(x, y, width, height);
        delete_framebuffers(1, &fbo);
        delete_textures(1, &texture);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_saved_upright_and_opaque() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        let pixels = vec![
            255, 0, 0, 0, 0, 255, 0, 0, // red, green: the first row
            0, 0, 255, 0, 9, 9, 9, 0, // blue, grey
            1, 2, 3, 0, 4, 5, 6, 0,
        ];
        let picture = Picture {
            width: 2,
            height: 3,
            pixels,
        };
        // As in the app: not on the main thread.
        let target = path.to_str().unwrap().to_owned();
        std::thread::spawn(move || picture.save(&target))
            .join()
            .unwrap()
            .unwrap();
        let texture = gdk::Texture::from_filename(&path).unwrap();
        assert_eq!((texture.width(), texture.height()), (2, 3));
        let mut bgra = vec![0u8; 2 * 3 * 4];
        texture.download(&mut bgra, 8);
        assert_eq!(bgra[..8], [0, 0, 255, 255, 0, 255, 0, 255]);
        assert_eq!(bgra[8..16], [255, 0, 0, 255, 9, 9, 9, 255]);
    }
}
