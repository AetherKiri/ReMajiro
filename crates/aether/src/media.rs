use engine::render_model::{RenderMovieFrame, RenderMoviePixels};
use engine::video::{MoviePlayback, MovieTarget};
use std::{
    ffi::{c_char, c_void, CString},
    path::Path,
    ptr,
    sync::Arc,
};

#[repr(C)]
#[derive(Default)]
pub struct MediaState {
    status: u32,
    width: u32,
    height: u32,
    ready: u32,
    position_ms: i64,
    serial: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MediaApi {
    user: *mut c_void,
    open: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    close: extern "C" fn(*mut c_void, *mut c_void),
    play: extern "C" fn(*mut c_void, *mut c_void, bool) -> bool,
    seek: extern "C" fn(*mut c_void, *mut c_void, i64) -> bool,
    volume: extern "C" fn(*mut c_void, *mut c_void, f64),
    state: extern "C" fn(*mut c_void, *mut c_void, *mut MediaState) -> bool,
    read: extern "C" fn(*mut c_void, *mut c_void, *mut u8, usize, u32, u32) -> bool,
}

pub struct Player {
    api: MediaApi,
    player: *mut c_void,
    target: MovieTarget,
    start: u32,
    end: Option<i64>,
    repeat: bool,
    active: bool,
    startup: Option<Startup>,
    volume: i32,
    paused: bool,
    serial: Option<u64>,
    revision: u64,
    frame: Option<RenderMovieFrame>,
}

enum Startup {
    Open(CString),
    Start,
}

impl Player {
    pub fn new(api: MediaApi) -> Self {
        Self {
            api,
            player: ptr::null_mut(),
            target: MovieTarget {
                visible: false,
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            start: 0,
            end: None,
            repeat: false,
            active: false,
            startup: None,
            volume: 1000,
            paused: false,
            serial: None,
            revision: 0,
            frame: None,
        }
    }
}
impl MoviePlayback for Player {
    fn open(
        &mut self,
        path: &Path,
        target: MovieTarget,
        volume: i32,
        start_ms: u32,
        duration_ms: i32,
        repeat: bool,
    ) -> bool {
        self.close();
        let Some(path) = path.to_str().and_then(|s| CString::new(s).ok()) else {
            return false;
        };
        self.startup = Some(Startup::Open(path));
        self.target = target;
        self.start = start_ms;
        self.end = (duration_ms >= 0).then_some(i64::from(start_ms) + i64::from(duration_ms));
        self.repeat = repeat;
        self.volume = volume;
        self.paused = false;
        self.active = true;
        true
    }
    fn prepare(&mut self) -> bool {
        let Some(step) = self.startup.take() else {
            return false;
        };
        // Both calls enter the host's synchronous media API. Give each its own
        // presentation tick so demux probing and VM/render work cannot stack up.
        match step {
            Startup::Open(path) => {
                self.player = (self.api.open)(self.api.user, path.as_ptr());
                if self.player.is_null() {
                    self.close();
                } else {
                    self.startup = Some(Startup::Start);
                }
            }
            Startup::Start => {
                self.set_volume(self.volume);
                if (self.start != 0
                    && !(self.api.seek)(self.api.user, self.player, i64::from(self.start)))
                    || (!self.paused && !(self.api.play)(self.api.user, self.player, true))
                {
                    self.close();
                }
            }
        }
        true
    }
    fn set_volume(&mut self, volume: i32) {
        self.volume = volume;
        if !self.player.is_null() && self.startup.is_none() {
            (self.api.volume)(
                self.api.user,
                self.player,
                f64::from(volume.clamp(0, 1000)) / 1000.0,
            );
        }
    }
    fn pause(&mut self, paused: bool) {
        self.paused = paused;
        if self.active && self.startup.is_none() {
            (self.api.play)(self.api.user, self.player, !paused);
        }
    }
    fn poll(&mut self) -> bool {
        if !self.active || self.startup.is_some() {
            return false;
        }
        let mut state = MediaState::default();
        if !(self.api.state)(self.api.user, self.player, &mut state) || state.status == 4 {
            self.close();
            return true;
        }
        if state.status == 3 || self.end.is_some_and(|t| state.position_ms >= t) {
            if self.repeat
                && (self.api.seek)(self.api.user, self.player, i64::from(self.start))
                && (self.api.play)(self.api.user, self.player, true)
            {
                self.serial = None;
            } else {
                (self.api.play)(self.api.user, self.player, false);
                self.active = false;
            }
        }
        if !self.target.visible || state.ready == 0 || self.serial == Some(state.serial) {
            return false;
        }
        let (w, h) = (state.width, state.height);
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 64 * 1024 * 1024 {
            return false;
        }
        let mut pixels = vec![0u8; w as usize * h as usize * 4];
        if !(self.api.read)(
            self.api.user,
            self.player,
            pixels.as_mut_ptr(),
            pixels.len(),
            w,
            h,
        ) {
            return false;
        }
        for rgb in pixels.chunks_exact_mut(4) {
            rgb.swap(0, 2);
        }
        self.serial = Some(state.serial);
        self.revision = self.revision.wrapping_add(1).max(1);
        self.frame = Some(RenderMovieFrame {
            width: w,
            height: h,
            revision: self.revision,
            x: self.target.x as f32,
            y: self.target.y as f32,
            output_width: if self.target.width > 0 {
                self.target.width as f32
            } else {
                w as f32
            },
            output_height: if self.target.height > 0 {
                self.target.height as f32
            } else {
                h as f32
            },
            pixels: RenderMoviePixels::Bgra8(Arc::new(pixels)),
        });
        true
    }
    fn playing(&self) -> bool {
        self.active
    }
    fn frame(&self) -> Option<RenderMovieFrame> {
        self.frame.clone()
    }
    fn close(&mut self) {
        self.startup = None;
        if !self.player.is_null() {
            (self.api.close)(self.api.user, self.player);
            self.player = ptr::null_mut();
        }
        self.frame = None;
        self.serial = None;
        self.active = false;
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.close();
    }
}

#[no_mangle]
pub extern "C" fn mj_install_media(game: &mut super::EmbeddedGame, api: &MediaApi) {
    game.session
        .install_movie_players(Box::new(Player::new(*api)), Box::new(Player::new(*api)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_startup_can_be_skipped_paused_and_closed_between_ticks() {
        struct Calls(Vec<&'static str>);
        unsafe fn record(user: *mut c_void, op: &'static str) {
            (*user.cast::<Calls>()).0.push(op);
        }
        extern "C" fn open(user: *mut c_void, _: *const c_char) -> *mut c_void {
            unsafe {
                record(user, "open");
            }
            user
        }
        extern "C" fn close(u: *mut c_void, _: *mut c_void) {
            unsafe {
                record(u, "close");
            }
        }
        extern "C" fn play(u: *mut c_void, _: *mut c_void, on: bool) -> bool {
            unsafe {
                record(u, if on { "play" } else { "pause" });
            }
            true
        }
        extern "C" fn seek(u: *mut c_void, _: *mut c_void, _: i64) -> bool {
            unsafe {
                record(u, "seek");
            }
            true
        }
        extern "C" fn volume(u: *mut c_void, _: *mut c_void, _: f64) {
            unsafe {
                record(u, "volume");
            }
        }
        extern "C" fn state(_: *mut c_void, _: *mut c_void, _: *mut MediaState) -> bool {
            false
        }
        extern "C" fn read(
            _: *mut c_void,
            _: *mut c_void,
            _: *mut u8,
            _: usize,
            _: u32,
            _: u32,
        ) -> bool {
            false
        }
        let mut calls = Calls(Vec::new());
        let api = MediaApi {
            user: (&mut calls as *mut Calls).cast(),
            open,
            close,
            play,
            seek,
            volume,
            state,
            read,
        };
        let mut player = Player::new(api);
        let start = |p: &mut Player| {
            p.open(
                Path::new("opening.mpg"),
                MovieTarget {
                    visible: true,
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 1,
                },
                800,
                200,
                -1,
                false,
            )
        };
        assert!(start(&mut player));
        player.close();
        assert!(!player.prepare());
        assert!(calls.0.is_empty());
        assert!(start(&mut player));
        assert!(player.playing());
        assert!(player.prepare());
        player.pause(true);
        assert!(!player.poll());
        assert!(player.prepare());
        assert_eq!(calls.0, ["open", "volume", "seek"]);
        player.pause(false);
        assert!(start(&mut player));
        assert!(player.prepare());
        player.close();
        assert!(!player.playing());
        assert_eq!(
            calls.0,
            ["open", "volume", "seek", "play", "close", "open", "close"]
        );
    }
}
