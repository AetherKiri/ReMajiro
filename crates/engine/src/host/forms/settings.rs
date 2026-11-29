use super::{form, item, Control, EngineHost, Field, HashMap, Value};
use serde_json::json;
use vm::host::SettingsDialog;

#[derive(Clone, Copy)]
enum Input {
    Slider { limit: i32, scale: i32 },
    Check { invert: bool },
    Radio(i32),
}

struct Binding {
    key: &'static str,
    input: Input,
}

#[derive(Default)]
pub(super) struct Settings {
    bindings: HashMap<String, Binding>,
    fonts: Vec<String>,
    modes: Vec<(i32, i32, i32)>,
}

impl EngineHost {
    pub(in crate::host) fn native_fullscreen_size(&self, width: i32, height: i32) -> (i32, i32) {
        let game = (self.internal_w as i32, self.internal_h as i32);
        let detect = self.forms.number("DETECTWIDEMONITOR", 1) != 0;
        let Some(os) = crate::platform_services::desktop() else { return (width, height); };
        let aspect = |(w, h): (i32, i32)| match i64::from(w) * 100 / i64::from(h.max(1)) {
            ..=135 => 0, 136..=174 => 1, _ => 2,
        };
        let class = if detect {
            let manual = (self.config_load_impl(b"RegWidth3", 0), self.config_load_impl(b"RegHeight3", 0));
            if manual.0 > 0 && manual.1 > 0 { return manual; }
            let standard = self.forms.number("DEFAULTISWIDE", i32::from(aspect(game) == 0)) != 0;
            self.config_load_impl(b"FullScWide5", if standard { 0 } else { aspect((os.desktop_size)()) })
        } else { 0 };
        let order: &[i32] = match class { 1 => &[1, 2, 0], 2 => &[2, 1, 0], _ => &[0] };
        let modes = (os.display_modes)();
        let select = |minimum: (i32, i32)| {
            order.iter().find_map(|&class| {
                let mut best = None;
                for &(w, h, _) in &modes {
                    let fits = w >= minimum.0 && h >= minimum.1 && w <= 10000 && h <= 10000;
                    if fits && aspect((w, h)) == class && best.is_none_or(|(bw,bh)| w <= bw && h <= bh) {
                        best = Some((w,h));
                    }
                }
                best
            })
        };
        let requested = (width, height);
        select(requested).unwrap_or_else(|| {
            let fallback = match self.config_load_impl(b"RegSyukusyou", 0) {
                1 => (1024, 576), 2 => (800, 450), _ => return requested,
            };
            select(fallback).unwrap_or(fallback)
        })
    }

    pub(in crate::host) fn show_settings(&mut self, kind: SettingsDialog) -> bool {
        if let Some(reply) = self.forms.response.take() {
            if let Some(settings) = self.forms.settings.take() {
                self.apply_settings(settings, &reply);
            }
            return true;
        }
        if self.forms.waiting {
            return false;
        }
        let template = match kind {
            SettingsDialog::All => "CONFIG_ALL",
            SettingsDialog::Speed => "SPEEDCONFIG",
            SettingsDialog::Volume => "VOLUMECONFIG",
            SettingsDialog::Screen => "SCREENOPTION",
        };
        let Some(dialog) = self.forms.templates.get(template).cloned() else {
            return true;
        };
        let mut settings = Settings::default();
        let mut items = Vec::new();
        for ctl in &dialog.controls {
            if ctl.id == 1048 && kind == SettingsDialog::All {
                let mut tabs = item(ctl, "1048", "tabs");
                tabs["options"] = json!(["システム", "サウンド", "スクリーン", "フォント"]);
                tabs["selected"] = self
                    .config_load_impl(b"CONFIG_LASTPAGE", 0)
                    .clamp(0, 3)
                    .into();
                tabs["rect"][3] = 15.into();
                items.push(tabs);
                for (page, name) in [
                    "SUB_SPEEDCONFIG",
                    "SUB_VOLUMECONFIG",
                    "SUB_SCREENOPTION",
                    "SUB_SELFONT",
                ]
                .iter()
                .enumerate()
                {
                    let Some(child) = self.forms.templates.get(*name).cloned() else {
                        continue;
                    };
                    for control in &child.controls {
                        let id = format!("{page}_{}", control.id);
                        if let Some(mut entry) =
                            self.setting_control(&mut settings, page, control, &id, true)
                        {
                            entry["page"] = page.into();
                            entry["rect"][0] =
                                (i32::from(control.rect[0]) + i32::from(ctl.rect[0]) + 2).into();
                            entry["rect"][1] =
                                (i32::from(control.rect[1]) + i32::from(ctl.rect[1]) + 16).into();
                            items.push(entry);
                        }
                    }
                }
            } else {
                let page = match kind { SettingsDialog::Volume => 1, SettingsDialog::Screen => 2, _ => 0 };
                if let Some(entry) =
                    self.setting_control(&mut settings, page, ctl, &ctl.id.to_string(), false)
                {
                    items.push(entry);
                }
            }
        }
        self.forms.settings = Some(settings);
        self.forms.waiting = true;
        self.forms.request = Some(form(&dialog, items).to_string());
        false
    }

    fn setting_control(
        &mut self,
        settings: &mut Settings,
        page: usize,
        ctl: &Control,
        id: &str,
        tabbed: bool,
    ) -> Option<Value> {
        if ctl.class == Field::Ordinal(0x82) {
            return Some(item(ctl, id, "label"));
        }
        if matches!(ctl.id, 1 | 2 | 1000) {
            let mut entry = item(ctl, id, "button");
            if ctl.id == 1000 {
                entry["action"] = "defaults".into();
            }
            return Some(entry);
        }
        if page == 3 && ctl.id == 1009 {
            let face = self
                .text_renderer
                .encoding
                .decode(&self.selected_font_face)
                .0;
            settings.fonts = self.available_font_faces(&face, self.selected_font_mode);
            if settings.fonts.is_empty() {
                return None;
            }
            let selected = settings
                .fonts
                .iter()
                .position(|name| name == &*face)
                .unwrap_or(0);
            let mut entry = item(ctl, id, "select");
            entry["options"] = json!(settings.fonts);
            entry["selected"] = selected.into();
            return Some(entry);
        }
        if page == 2 && ctl.id == 1009 {
            let detect = self.forms.number("DETECTWIDEMONITOR", 1) != 0;
            let mut labels = vec![if detect {
                "標準(4:3優先)"
            } else {
                "標準"
            }
            .to_owned()];
            settings.modes.push((0, 0, 0));
            if let Some(os) = crate::platform_services::desktop() {
                for (w, h, hz) in (os.display_modes)() {
                    let game = (self.internal_w as i32, self.internal_h as i32);
                    if w < game.0 || h < game.1 || (!detect && (w, h) != game) {
                        continue;
                    }
                    settings.modes.push((w, h, hz));
                    labels.push(format!("{w}x{h} 32bit {hz}Hz"));
                }
            }
            let current = (
                self.config_load_impl(b"RegWidth3", 0),
                self.config_load_impl(b"RegHeight3", 0),
                self.config_load_impl(b"Frequency", 0),
            );
            let mut entry = item(ctl, id, "select");
            entry["selected"] = settings
                .modes
                .iter()
                .position(|v| *v == current)
                .unwrap_or(0)
                .into();
            entry["options"] = json!(labels);
            entry["default"] = 0.into();
            return Some(entry);
        }
        let env = |name: &str, default| self.forms.number(name, default);
        let check = Input::Check { invert: false };
        let mute = Input::Check { invert: true };
        let volume = Input::Slider {
            limit: 1000,
            scale: 1000,
        };
        let (key, input, default) = match (page, ctl.id) {
            (0, 1001..=1003) => {
                let key = ["EffectSpeed", "MojiSpeed", "AutoSpeed"][(ctl.id - 1001) as usize];
                let def = env(&key.to_ascii_uppercase(), 1000);
                (
                    key,
                    Input::Slider {
                        limit: 5000,
                        scale: if tabbed { def.max(1) } else { 1000 },
                    },
                    def,
                )
            }
            (0, 1004) if env("CTRLKEYDEF", 0) != 0 => (
                "FastModeFlg_AR",
                check,
                i32::from(env("CTRLKEYDEF", 0) == 1),
            ),
            (0, 1005) => ("KeepFastSkip", check, 0),
            (0, 1006) if env("QUICKLOAD_FAILSAFE", 2) != 2 => {
                ("QuickloadFailsafe", check, env("QUICKLOAD_FAILSAFE", 2))
            }
            (0, 1008) if env("QUICKLOAD_FAILSAFE", 2) != 2 => {
                ("QuicksaveFailsafe", check, env("QUICKSAVE_FAILSAFE", 0))
            }
            (1, 1001) => ("MusicVolume", volume, env("MUSICVOL", 650)),
            (1, 1002) => ("VoiceVolume", volume, env("VOICEVOL", 1000)),
            (1, 1003) => ("SoundVolume", volume, env("SOUNDVOL", 650)),
            (1, 1062) => ("VoiceMusicdownVol", volume, 500),
            (1, 1004)
                if env("GENDERFREE", 0) == 0
                    || self.forms.environment.contains_key("ALTGENDER") =>
            {
                ("TalkMale", mute, env("ISTALKMALE", 1))
            }
            (1, 1005) => ("TalkFemale", mute, env("ISTALKFEMALE", 1)),
            (1, 1006) => ("PlayMusic", mute, env("ISPLAYMUSIC", 1)),
            (1, 1008) => ("PlaySound", mute, env("ISPLAYSOUND", 1)),
            (1, 1015) => ("VoiceContinue", mute, 1),
            (1, 1014) => ("VoicePanning", check, env("ISVOICEPANNING", 0)),
            (1, 1016) => ("VoiceMusicDown", check, 0),
            (2, 1054 | 1055) => ("WinStat", Input::Radio(i32::from(ctl.id == 1055)), 0),
            (2, 1056 | 1057 | 1092) => (
                "RegSyukusyou",
                Input::Radio(match ctl.id {
                    1056 => 0,
                    1057 => 1,
                    _ => 2,
                }),
                0,
            ),
            (2, 1005) => ("AlwaysOnTop", check, 0),
            (2, 1006) => ("SaveScreenPos", check, 1),
            (2, 1008) if env("FITTOSCREEN", 0) != 0 => ("FullscreenFit", check, 0),
            (3, 1004) => ("FontAnti", check, 1),
            (3, 1005) => ("FontShadow", check, 1),
            (3, 1006) => ("Fuchidori", check, 1),
            (3, 1008) => ("FontBold", check, 0),
            _ => return None,
        };
        let current = match key {
            "AlwaysOnTop" => i32::from(self.forms.always_on_top),
            "WinStat" => i32::from(self.window_fullscreen),
            _ => self.config_load_impl(key.as_bytes(), default),
        };
        let mut entry = match input {
            Input::Slider { limit, scale } => {
                let position = |v| {
                    i64::from(v)
                        .saturating_mul(1000)
                        .div_euclid(i64::from(scale))
                        .clamp(0, i64::from(limit))
                };
                let mut entry = item(ctl, id, "slider");
                entry["max"] = limit.into();
                entry["value"] = position(current).into();
                entry["default"] = position(default).into();
                entry
            }
            Input::Check { invert } => {
                let mut entry = item(ctl, id, "check");
                entry["value"] = ((current != 0) ^ invert).into();
                entry["default"] = if key == "KeepFastSkip" {
                    entry["value"].clone()
                } else {
                    ((default != 0) ^ invert).into()
                };
                entry
            }
            Input::Radio(value) => {
                let mut entry = item(ctl, id, "radio");
                entry["group"] = key.into();
                entry["value"] = (current == value).into();
                entry["default"] = (default == value).into();
                entry
            }
        };
        if page == 1 {
            let alternative = self
                .forms
                .environment
                .get("ALTGENDER")
                .filter(|s| !s.is_empty());
            if ctl.id == 1004 {
                if let Some(label) = alternative {
                    entry["text"] = self.text_renderer.encoding.decode(label).0.as_ref().into();
                }
            } else if ctl.id == 1005 && (alternative.is_some() || env("GENDERFREE", 0) != 0) {
                entry["text"] = "音声をＯＦＦ".into();
            }
        }
        settings
            .bindings
            .insert(id.to_owned(), Binding { key, input });
        Some(entry)
    }

    fn apply_settings(&mut self, settings: Settings, reply: &Value) {
        let fields = &reply["values"];
        let mut changed = false;
        if let Some(selected) = fields["1048"].as_i64().filter(|i| (0..4).contains(i)) {
            changed |= self.update_config_value(b"CONFIG_LASTPAGE", selected as i32);
        }
        if reply["result"].as_str() == Some("1") {
            for (id, binding) in settings.bindings {
                let field = &fields[&id];
                let value = match binding.input {
                    Input::Check { invert } => field.as_bool().map(|v| i32::from(v ^ invert)),
                    Input::Radio(value) => field.as_bool().filter(|v| *v).map(|_| value),
                    Input::Slider { limit, scale } => field.as_i64().map(|v| {
                        (v.clamp(0, i64::from(limit)) * i64::from(scale) / 1000)
                            .min(i64::from(i32::MAX)) as i32
                    }),
                };
                if let Some(v) = value {
                    if binding.key == "AlwaysOnTop" {
                        if self.forms.always_on_top != (v != 0) {
                            self.forms.always_on_top = v != 0;
                            self.forms.pending_topmost = Some(v != 0);
                        }
                        continue;
                    }
                    changed |= self.update_config_value(binding.key.as_bytes(), v);
                    if binding.key == "WinStat" && self.window_fullscreen != (v != 0) {
                        self.window_fullscreen = v != 0;
                        self.pending_fullscreen = Some(v != 0);
                    }
                }
            }
            if let Some(face) = fields["3_1009"]
                .as_u64()
                .and_then(|i| settings.fonts.get(i as usize))
            {
                self.load_selected_font(face);
                self.selected_font_face = self.text_renderer.encoding.encode(face).0.into_owned();
            }
            if let Some(&(w, h, hz)) = fields["2_1009"]
                .as_u64()
                .and_then(|i| settings.modes.get(i as usize))
            {
                for (key, value) in [("RegWidth3", w), ("RegHeight3", h), ("Frequency", hz)] {
                    changed |= self.update_config_value(key.as_bytes(), value);
                }
            }
            self.sync_dialog_audio();
        }
        if changed {
            self.flush_config_file_impl();
        }
    }

    pub(in crate::host) fn sync_dialog_audio(&mut self) {
        let mut levels = [0; 3];
        for (level, (key, env, default)) in levels.iter_mut().zip([
            ("MusicVolume", "MUSICVOL", 650),
            ("VoiceVolume", "VOICEVOL", 1000),
            ("SoundVolume", "SOUNDVOL", 650),
        ]) {
            *level = self.config_load_impl(key.as_bytes(), self.forms.number(env, default));
        }
        if self.config_load_impl(b"PlayMusic", self.forms.number("ISPLAYMUSIC", 1)) == 0 {
            levels[0] = 0;
        }
        if self.config_load_impl(b"PlaySound", self.forms.number("ISPLAYSOUND", 1)) == 0 {
            levels[2] = 0;
        }
        self.audio.set_music_master(levels[0]);
        self.audio.set_voice_master(levels[1]);
        self.audio.set_sound_master(levels[2]);
    }
}
