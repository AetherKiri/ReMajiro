use engine::{installation::Installation, EngineHost};
use presentation::Presentation;
use shell::{Flow, GameSession};
use std::{
    collections::VecDeque,
    fs,
    path::Path,
    time::{Duration, Instant},
};
use vm::host::{Host, Input};

mod ffi;
mod media;
mod presentation;

pub struct EmbeddedGame {
    session: GameSession,
    presentation: Presentation,
    pub width: u32,
    pub height: u32,
    pub serial: u64,
    pub exited: bool,
    pub title: String,
    executable_name: String,
    embedded_entries: usize,
    edition_font: bool,
    wake: Option<Instant>,
    paused: bool,
    pending_window_command: Option<u32>,
    requests: VecDeque<(&'static str, String)>,
}

fn prepare_savedata(game: &Path, bank: &Path) -> Result<(), String> {
    if bank.is_dir() {
        return Ok(());
    }
    let parent = bank.parent().ok_or("invalid Majiro save directory")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let stage = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    let original = game.join("savedata");
    if original.is_dir() {
        for entry in fs::read_dir(original).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let source = entry.path();
            if !entry.file_type().map_err(|e| e.to_string())?.is_file() {
                continue;
            }
            if source.extension().is_some_and(|e| {
                ["mss", "sav", "fcd"]
                    .iter()
                    .any(|ext| e.eq_ignore_ascii_case(ext))
            }) {
                fs::copy(source, stage.path().join(entry.file_name()))
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    match fs::rename(stage.path(), bank) {
        Ok(()) => Ok(()),
        Err(_) if bank.is_dir() => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

impl EmbeddedGame {
    pub fn open(
        root: &Path,
        entry: Option<&Path>,
        bank: &Path,
        font: Option<&Path>,
        encoding: &str,
        read_font_archive: impl FnMut(&Path, &mut dyn FnMut(&[u8])),
    ) -> Result<Self, String> {
        if !Installation::probe(root) {
            return Err("Majiro scenario archive or start object is missing".into());
        }
        let mut install = Installation::open(root, entry)?;
        let encoding = if encoding.is_empty() {
            install.text_encoding(root)
        } else {
            encoding
        };
        let title = install.title(encoding);
        let profile = install.profile;
        let (width, height) = (profile.internal_w, profile.internal_h);
        platform_desktop::shell::install();
        platform_desktop::audio::install();
        platform_desktop::movie::install();
        let packaged = font.is_none().then(|| install.edition_font(encoding, read_font_archive)).flatten();
        let edition_font = packaged.is_some();
        // The default Japanese face lacks common simplified Chinese glyphs.
        // A user-selected or packaged face still takes precedence.
        #[cfg(target_os = "macos")]
        let font = font.or_else(|| {
            let face = Path::new("/System/Library/Fonts/Hiragino Sans GB.ttc");
            (matches!(encoding, "GBK" | "GB18030") && face.is_file()).then_some(face)
        });
        let mut host = match packaged {
            Some(face) => EngineHost::with_edition_font(install.vfs, face, &profile),
            None => EngineHost::with_profile(install.vfs, font, None, &profile)?,
        };
        host.enable_background_image_decode();
        host.license_service = install.license_service;
        if std::env::var_os("MAJIRO_RENDER_PROFILE").is_some() {
            host.enable_render_profiling();
        }
        host.forward_message_boxes();
        host.install_dialogs(install.dialogs, &install.environment);
        host.set_text_encoding(encoding)?;
        host.install_font_patch(install.font_patch);
        host.change_cursor(b"cursor.cur");
        prepare_savedata(root, bank)?;
        host.set_save_dir(bank);
        // Imported progress can omit the original installation's font caches.
        host.add_font_cache_directory(&root.join("savedata"));
        host.apply_environment_config(&install.environment);
        host.install_window_menu(install.menu);
        if let Some(name) = install.environment.get("FC_NAME") {
            let integer = |k: &str| {
                install
                    .environment
                    .get(k)
                    .and_then(|s| std::str::from_utf8(s).ok())
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0)
            };
            let face: Vec<_> = name
                .iter()
                .map(|&c| if c == b'|' { b' ' } else { c })
                .collect();
            host.select_native_font_cache(&face, integer("FC_WIDTH"), integer("FC_HEIGHT"));
        }
        let presentation = Presentation::open(width, height)?;
        let mut session = GameSession::embedded(host, &profile, 120_000);
        if let Some(path) = install.executable_path { session.install_tile_rules(path); }
        Ok(Self {
            session,
            presentation,
            width,
            height,
            serial: 0,
            exited: false,
            title,
            executable_name: install.executable_name,
            embedded_entries: install.embedded_entries,
            edition_font,
            wake: Some(Instant::now()),
            paused: false,
            pending_window_command: None,
            requests: VecDeque::new(),
        })
    }
    pub fn tick(&mut self) -> Result<(), String> {
        if !self.presentation.poll(&mut self.serial)?
            || self.paused
            || self.exited
            || self.session.awaiting_input_dialog()
        {
            return Ok(());
        }
        if self.session.prepare_movie() {
            self.wake = Some(Instant::now());
            return Ok(());
        }
        if self.wake.is_none_or(|at| Instant::now() < at) { return Ok(()); }
        // Script delays and animation timestamps are sampled at the beginning of the tick.
        // Rendering and readback consume part of this interval on the host display clock.
        let started = Instant::now();
        if let Some(id) = self.pending_window_command.take() {
            if !self.session.window_command(id)? {
                self.pending_window_command = Some(id);
                return Ok(());
            }
        }
        let state = self.session.on_frame();
        if let Some((frame, timings)) = self.session.take_embedded_frame() {
            self.presentation.submit(frame, timings)?;
        }
        if let Some((x, y)) = state.cursor_warp {
            self.requests.push_back((
                "runtime_cursor_warp",
                format!("x={x}&y={y}&width={}&height={}", self.width, self.height),
            ));
        }
        if let Some(visible) = state.cursor_visible {
            self.requests.push_back((
                "runtime_cursor_visible",
                format!("visible={}", u8::from(visible)),
            ));
        }
        if let Some(fullscreen) = state.fullscreen {
            self.requests.push_back((
                "runtime_window_mode",
                if fullscreen { "fullscreen" } else { "windowed" }.into(),
            ));
        }
        if state.exit {
            self.requests.push_back(("runtime_end", String::new()));
        }
        self.exited = state.exit;
        self.wake = match state.flow {
            Flow::Poll => Some(Instant::now()),
            Flow::Wait => None,
            Flow::WaitUntilMicros(delay) => Some(started + Duration::from_micros(delay)),
            // Aether already drives us on its display clock. A second 60 Hz deadline
            // rounds up on jittery refreshes, cutting smooth animation to 30 Hz.
            Flow::AnimationFrame => Some(started),
        };
        Ok(())
    }
    pub fn read(&self, pixels: &mut [u8]) -> Result<(), String> {
        self.presentation.read(pixels)
    }
    pub fn input(&mut self, input: Input) {
        if self.session.awaiting_input_dialog()
            && !matches!(input, Input::PointerButton { pressed: false, .. }
                | Input::Key { pressed: false, .. } | Input::Focused(false)) {
            return;
        }
        self.session.on_input(input);
        self.wake = Some(Instant::now());
    }
    pub fn pause(&mut self, paused: bool) {
        self.paused = paused;
        self.session.pause_movies(paused);
        self.input(Input::Focused(!paused));
    }
    pub fn close(&mut self) -> bool {
        self.session.persist_and_quit()
    }
    pub fn debug_state(&self) -> String {
        let (vm, host) = self.session.debug_state();
        let scene = self.session.host().provider_diagnostics();
        serde_json::json!({"engine":"majiro","width":self.width,"height":self.height,
            "executable":self.executable_name,"embedded_entries":self.embedded_entries,"edition_font":self.edition_font,
            "frame_serial":self.serial,"exited":self.exited,"input_dialog":self.session.awaiting_input_dialog(),
            "scene":scene,"vm":vm,"host":host}).to_string()
    }
    pub fn take_request(&mut self) -> Option<(&'static str, String)> {
        if let Some(request) = self.requests.pop_front() {
            return Some(request);
        }
        if let Some((style, message)) = self.session.take_message_box() {
            let payload =
                serde_json::json!({"style": style, "title": self.title, "message": message});
            return Some(("majiro_message", payload.to_string()));
        }
        if let Some(form) = self.session.take_native_form() {
            return Some(("runtime_form", form));
        }
        if let Some(document) = self.session.take_document_request() {
            return Some(document);
        }
        if let Some(dialog) = self.session.take_file_dialog() {
            return Some(dialog);
        }
        if let Some(topmost) = self.session.take_window_topmost() {
            return Some(("runtime_window_on_top", u8::from(topmost).to_string()));
        }
        if let Some(cursor) = self.session.take_cursor_request() {
            return Some(cursor);
        }
        let (message, initial) = self.session.take_input_dialog()?;
        Some((
            "text_input",
            format!(
                "{}\t{}\t{}",
                self.title.replace('\t', " "),
                message.replace('\t', " "),
                initial
            ),
        ))
    }
    pub fn window_command(&mut self, id:u32) -> Result<(),String> {
        if self.exited || self.session.awaiting_input_dialog() { return Ok(()); }
        match id {
            40001 => { self.requests.push_back(("runtime_end",String::new())); }
            40007 => { self.requests.push_back(("majiro_capture_picture",String::new())); }
            40049 => {
                if self.session.window_wide_mode()? { self.session.refresh_window_menu(); }
            }
            _ => {
                if !self.session.window_command(id)? { self.pending_window_command=Some(id); }
                self.session.refresh_window_menu();
            }
        }
        self.wake=Some(Instant::now());
        Ok(())
    }
    pub fn answer_form(&mut self, response: &str) {
        self.session.answer_native_form(response);
        self.wake = Some(Instant::now());
    }
    pub fn answer_export(&mut self, value: &str) {
        let path = Path::new(value);
        self.session
            .answer_export(path.is_absolute().then(|| path.to_owned()));
        self.wake = Some(Instant::now());
    }
    pub fn answer_message_box(&mut self, accepted: bool) {
        self.session.answer_message_box(accepted);
        self.wake = Some(Instant::now());
    }
    pub fn answer_dialog(&mut self, value: &str) {
        self.session.answer_input_dialog(value);
        self.wake = Some(Instant::now());
    }
}
