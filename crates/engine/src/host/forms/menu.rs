use super::{form, item, EngineHost, Field, Value};
use formats::menu::MenuItem;
use serde_json::json;
use vm::host::{Host, SettingsDialog};

pub(super) enum MenuDialog {
    Extra,
    Settings(SettingsDialog),
    Font,
    Information,
}

impl EngineHost {
    pub fn confirm_menu_action(&mut self, id: u32) -> Option<bool> {
        let message = match id {
            40017 => "タイトルに戻ります。よろしいですか？",
            40045
                if self.config_load_impl(
                    b"QuicksaveFailsafe",
                    self.forms.number("QUICKSAVE_FAILSAFE", 0),
                ) != 0 =>
            {
                "クイックセーブします。よろしいですか？"
            }
            40046
                if self.config_load_impl(
                    b"QuickloadFailsafe",
                    self.forms.number("QUICKLOAD_FAILSAFE", 2),
                ) != 0 =>
            {
                "クイックロードします。よろしいですか？"
            }
            _ => return Some(true),
        };
        let bytes = self.text_renderer.encoding.encode(message).0.into_owned();
        self.message_box(0x24, &bytes)
    }

    pub(in crate::host) fn show_menu_notice(&mut self, message: &str) {
        let bytes = self.text_renderer.encoding.encode(message).0.into_owned();
        self.forms.menu_notice = self.message_box(0, &bytes).is_none();
    }

    pub fn install_window_menu(&mut self, items: Vec<MenuItem>) {
        self.forms.menu = items;
        self.refresh_window_menu();
    }

    pub fn refresh_window_menu(&mut self) {
        if self.forms.menu.is_empty() || self.forms.number("CHUABLEMENU", 0) != 0 {
            return;
        }
        let menu = self.menu_entries(&self.forms.menu);
        self.document_requests
            .push_back(("majiro_window_menu", Value::Array(menu).to_string()));
    }

    fn menu_entries(&self, items: &[MenuItem]) -> Vec<Value> {
        let enabled = |key| self.forms.number(key, 0) != 0;
        let mut result = Vec::new();
        for item in items {
            let shown = match item.id {
                40011 | 40012 => !enabled("NOSAVEAS"),
                40035 => enabled("FONTSEL"),
                40038 => enabled("VOICESEL"),
                40039 => enabled("JOYUSE"),
                40047 => enabled("STLMENU") || enabled("RETLASTSEL_ENABLE"),
                40049 => enabled("WIDEMODEMENU"),
                40028 | 40042 => self
                    .forms
                    .environment
                    .get("HELP_FILE")
                    .is_some_and(|v| !v.eq_ignore_ascii_case(b"none")),
                40037 => false, // omitted by the retail engine
                _ => true,
            };
            if !shown {
                continue;
            }
            if !item.children.is_empty() {
                let children = self.menu_entries(&item.children);
                if !children.is_empty() {
                    result.push(json!({"label":item.label,"children":children}));
                }
            } else if item.id == 0 && item.label.is_empty() {
                if result.last().is_some_and(|i| i["label"] != "") {
                    result.push(json!({"label":""}));
                }
            } else {
                let allowed = item.enabled
                    && match item.id {
                        40009..=40012 | 40045 | 40046 => !enabled("LOADSAVEDISABLE"),
                        40007 => !enabled("CAPTUREDISABLE"),
                        _ => true,
                    };
                let mut entry =
                    json!({"label":item.label,"id":item.id.to_string(),"enabled":allowed});
                match item.id {
                    40002 | 40003 => {
                        entry["checked"] = (self.window_fullscreen == (item.id == 40002)).into()
                    }
                    40018..=40022 => {
                        entry["checked"] =
                            (self.config_load_impl(b"Nanido", 1) == item.id as i32 - 40018).into()
                    }
                    40023..=40026 => {
                        entry["checked"] = (self.config_load_impl(b"GameSpeed", 1)
                            == item.id as i32 - 40023)
                            .into()
                    }
                    40029 => entry["checked"] = self.forms.always_on_top.into(),
                    40049 => entry["checked"] = (self.config_load_impl(b"WideMode", 0) != 0).into(),
                    40039 => entry["checked"] = (self.config_load_impl(b"JoyUse", 0) != 0).into(),
                    40040 | 40052 | 40053 => {
                        entry["checked"] = (self.config_load_impl(b"MoviePlayMethod", 0)
                            == match item.id {
                                40052 => 1,
                                40053 => 2,
                                _ => 0,
                            })
                        .into()
                    }
                    _ if item.checked => entry["checked"] = true.into(),
                    _ => {}
                }
                result.push(entry);
            }
        }
        if result.last().is_some_and(|i| i["label"] == "") {
            result.pop();
        }
        result
    }

    pub fn handle_menu_form(&mut self, id: u32) -> bool {
        if self.awaiting_input_dialog() {
            return true;
        }
        match id {
            40005 | 40006 | 40034 | 40035 => {
                if id == 40035 {
                    let face = self.selected_font_face();
                    if self.choose_native_font(&face, 0).is_none() {
                        self.forms.menu_dialog = Some(MenuDialog::Font);
                    }
                } else {
                    let kind = match id {
                        40005 => SettingsDialog::Speed,
                        40006 => SettingsDialog::Volume,
                        _ => SettingsDialog::Screen,
                    };
                    if !self.show_settings(kind) {
                        self.forms.menu_dialog = Some(MenuDialog::Settings(kind));
                    }
                }
            }
            40038 => self.show_voice_dialog(),
            40050 => self.show_extra_setup(),
            40018..=40022 => self.config_store_impl(b"Nanido", id as i32 - 40018),
            40023..=40026 => self.config_store_impl(b"GameSpeed", id as i32 - 40023),
            40029 => {
                self.forms.always_on_top = !self.forms.always_on_top;
                self.forms.pending_topmost = Some(self.forms.always_on_top);
            }
            40028 => self.request_native_help(),
            40004 | 40041 => {
                let name = if id == 40004 {
                    "ABOUTDIALOG"
                } else {
                    "USERSUPPORT"
                };
                if let Some(d) = self.forms.templates.get(name) {
                    let items = d
                        .controls
                        .iter()
                        .map(|c| {
                            let kind = if c.class == Field::Ordinal(0x80) && c.style & 15 != 7 {
                                "button"
                            } else {
                                "label"
                            };
                            item(c, &c.id.to_string(), kind)
                        })
                        .collect();
                    self.forms.request = Some(form(d, items).to_string());
                    self.forms.menu_dialog = Some(MenuDialog::Information);
                    self.forms.waiting = true;
                }
            }
            40039 => self.config_store_impl(
                b"JoyUse",
                i32::from(self.config_load_impl(b"JoyUse", 0) == 0),
            ),
            40040 | 40052 | 40053 => self.config_store_impl(
                b"MoviePlayMethod",
                match id {
                    40052 => 1,
                    40053 => 2,
                    _ => 0,
                },
            ),
            _ => return false,
        }
        true
    }

    pub(super) fn finish_menu_dialog(&mut self, kind: MenuDialog, reply: Value) {
        self.forms.waiting = false;
        match kind {
            MenuDialog::Extra => {
                if reply["result"] == "1" {
                    for &(key, controls) in EXTRA_RADIOS {
                        if let Some(value) = controls
                            .iter()
                            .position(|id| reply["values"][id.to_string()] == true)
                        {
                            self.config_store_impl(key.as_bytes(), value as i32);
                        }
                    }
                    for (id, key) in EXTRA_CHECKS {
                        if let Some(on) = reply["values"][id.to_string()].as_bool() {
                            self.config_store_impl(key.as_bytes(), i32::from(on));
                        }
                    }
                }
            }
            MenuDialog::Settings(settings) => {
                self.forms.response = Some(reply);
                self.show_settings(settings);
            }
            MenuDialog::Font => {
                self.forms.response = Some(reply);
                let face = self.selected_font_face();
                if let Some(chosen) = self.choose_native_font(&face, 0) {
                    self.set_selected_font_face(&chosen, 0);
                }
            }
            MenuDialog::Information => {}
        }
    }

    fn show_extra_setup(&mut self) {
        let Some(dialog) = self.forms.templates.get("EXTRASETUP") else {
            return;
        };
        let items = dialog
            .controls
            .iter()
            .map(|ctl| {
                let id = ctl.id.to_string();
                for &(key, options) in EXTRA_RADIOS {
                    if let Some(n) = options.iter().position(|i| *i == ctl.id) {
                        let mut field = item(ctl, &id, "radio");
                        field["group"] = key.into();
                        field["value"] =
                            (self.config_load_impl(key.as_bytes(), 0) == n as i32).into();
                        return field;
                    }
                }
                for (n, key) in EXTRA_CHECKS {
                    if n == ctl.id {
                        let mut field = item(ctl, &id, "check");
                        field["value"] = (self.config_load_impl(key.as_bytes(), 0) != 0).into();
                        return field;
                    }
                }
                item(
                    ctl,
                    &id,
                    if matches!(ctl.id, 1 | 2) {
                        "button"
                    } else {
                        "label"
                    },
                )
            })
            .collect();
        self.forms.request = Some(form(dialog, items).to_string());
        self.forms.waiting = true;
        self.forms.menu_dialog = Some(MenuDialog::Extra);
    }
}

const EXTRA_RADIOS: &[(&str, &[u32])] = &[
    (
        "WindowColor",
        &[1054, 1055, 1075, 1076, 1077, 1078, 1079, 1089],
    ),
    ("KokkaWait", &[1081, 1082]),
    ("SpkCont", &[1090, 1091]),
    ("HSceneNormal", &[1083, 1084, 1085]),
    ("HSceneYuri", &[1086, 1087, 1088]),
];
const EXTRA_CHECKS: [(u32, &str); 2] = [(1004, "HOnseiMale"), (1005, "HOnseiFemale")];
