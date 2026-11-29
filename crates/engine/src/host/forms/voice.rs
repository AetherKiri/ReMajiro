use super::{form, item, EngineHost, Field, Value};

const CHANNELS: [u32; 30] = [
    1004, 1005, 1006, 1008, 1013, 1014, 1015, 1016, 1017, 1018, 1019, 1020, 1021, 1022, 1023, 1024,
    1025, 1026, 1027, 1028, 1029, 1030, 1031, 1032, 1033, 1034, 1035, 1036, 1037, 1038,
];
const HEADINGS: [u32; 15] = [
    1049, 1050, 1057, 1063, 1064, 1065, 1066, 1067, 1068, 1069, 1070, 1071, 1072, 1073, 1074,
];

impl EngineHost {
    pub(in crate::host) fn set_voice_labels(&mut self, headings: bool, labels: &[&[u8]]) {
        let values = if headings {
            &mut self.forms.voice_headings
        } else {
            &mut self.forms.voice_names
        };
        values.clear();
        for bytes in labels {
            values.push(self.text_renderer.encoding.decode(bytes).0.into_owned());
        }
    }

    pub(crate) fn show_voice_dialog(&mut self) {
        if self.awaiting_input_dialog() {
            return;
        }
        let Some(dialog) = self.forms.templates.get("VOICE_SETUP") else {
            return;
        };
        let mut items = Vec::new();
        for ctl in &dialog.controls {
            let id = ctl.id.to_string();
            let mut entry = if let Some(index) = CHANNELS.iter().position(|&n| n == ctl.id) {
                let Some(name) = self.forms.voice_names.get(index).filter(|s| !s.is_empty()) else {
                    continue;
                };
                let mut entry = item(ctl, &id, "check");
                entry["text"] = name.as_str().into();
                entry["value"] =
                    (self.config_load_impl(format!("VoiceSetupLvl{index}").as_bytes(), 1000) == 0)
                        .into();
                entry["default"] = false.into();
                entry
            } else if ctl.id == 1039 {
                let mut entry = item(ctl, &id, "check");
                entry["value"] = (self
                    .config_load_impl(b"TalkFemale", self.forms.number("ISTALKFEMALE", 1))
                    == 0)
                    .into();
                entry["default"] = false.into();
                entry
            } else if let Some(index) = HEADINGS.iter().position(|&n| n == ctl.id) {
                let label = self
                    .forms
                    .voice_headings
                    .get(index)
                    .filter(|s| !s.is_empty());
                if label.is_none() && ctl.style & 0x1000_0000 == 0 {
                    continue;
                }
                let mut entry = item(ctl, &id, "label");
                if let Some(text) = label {
                    entry["text"] = text.as_str().into();
                }
                entry
            } else if matches!(ctl.id, 1 | 2 | 1000) {
                item(ctl, &id, "button")
            } else if ctl.class == Field::Ordinal(0x82) || ctl.style & 15 == 7 {
                item(ctl, &id, "label")
            } else {
                continue;
            };
            if ctl.id == 1000 {
                entry["action"] = "defaults".into();
            }
            items.push(entry);
        }
        self.forms.request = Some(form(dialog, items).to_string());
        self.forms.waiting = true;
        self.forms.voice_dialog = true;
    }

    pub(super) fn finish_voice_dialog(&mut self, reply: &Value) {
        self.forms.voice_dialog = false;
        if reply["result"] != "1" {
            return;
        }
        let values = &reply["values"];
        let enabled = i32::from(values["1039"].as_bool() != Some(true));
        let mut changed = self.update_config_value(b"IsTalkFemale", enabled);
        changed |= self.update_config_value(b"TalkFemale", enabled);
        for (index, id) in CHANNELS.iter().enumerate() {
            let muted = values[id.to_string()].as_bool() == Some(true);
            changed |= self.update_config_value(
                format!("VoiceSetupLvl{index}").as_bytes(),
                if muted { 0 } else { 1000 },
            );
        }
        if changed {
            self.flush_config_file_impl();
        }
        self.sync_dialog_audio();
    }
}
