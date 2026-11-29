use super::EngineHost;
use formats::dialog::{Control, Dialog, Field};
use serde_json::{json, Value};
use std::collections::HashMap;
mod settings;
mod slots;
mod menu;
mod voice;

#[derive(Default)]
pub(super) struct Forms {
    menu: Vec<formats::menu::MenuItem>,
    menu_dialog: Option<menu::MenuDialog>,
    pub(super) menu_notice: bool,
    templates: HashMap<String, Dialog>,
    request: Option<String>,
    response: Option<Value>,
    pub(super) waiting: bool,
    pub(super) script_faces: Vec<String>,
    faces: Vec<String>,
    environment: HashMap<String, Vec<u8>>,
    settings: Option<settings::Settings>,
    voice_names: Vec<String>,
    voice_headings: Vec<String>,
    voice_dialog: bool,
    slot_dialog: Option<bool>,
    always_on_top: bool,
    pending_topmost: Option<bool>,
}
impl Forms {
    pub(super) fn has_response(&self) -> bool { self.response.is_some() }
    pub(super) fn number(&self, name: &str, default: i32) -> i32 {
        self.environment
            .get(name)
            .and_then(|s| std::str::from_utf8(s).ok())
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or(default)
    }
}

impl EngineHost {
    pub fn install_dialogs(
        &mut self,
        dialogs: HashMap<String, Dialog>,
        environment: &HashMap<String, Vec<u8>>,
    ) {
        self.forms.templates = dialogs;
        self.forms.environment.clone_from(environment);
    }
    pub fn take_native_form(&mut self) -> Option<String> {
        self.forms.request.take()
    }
    pub fn take_window_topmost(&mut self) -> Option<bool> {
        self.forms.pending_topmost.take()
    }
    pub fn answer_native_form(&mut self, response: &str) {
        if self.forms.waiting {
            let reply: Value = serde_json::from_str(response).unwrap_or(Value::Null);
            if self.forms.slot_dialog.is_some() && reply.get("preview").is_some() {
                if let Some(slot) = reply["preview"].as_i64() {
                    self.request_slot_preview(slot);
                }
                return;
            }
            if let Some(kind) = self.forms.menu_dialog.take() {
                self.finish_menu_dialog(kind,reply);
            } else if self.forms.voice_dialog {
                self.finish_voice_dialog(&reply);
            } else {
                self.forms.response = Some(reply);
            }
            self.forms.waiting = false;
        }
    }
    pub(super) fn request_native_help(&mut self) {
        let Some(raw) = self.forms.environment.get("HELP_FILE") else { return };
        let name = self.text_renderer.encoding.decode(raw).0;
        if name.is_empty() || name.eq_ignore_ascii_case("none") { return; }
        if name.starts_with("https://") || name.starts_with("http://") {
            self.document_requests.push_back(("runtime_open_url", name.into_owned()));
        } else if let Some(path) = self.vfs.installed_document(&name) {
            self.document_requests.push_back(("majiro_open_manual", path.to_string_lossy().into_owned()));
        }
    }
    fn available_font_faces(&self, current: &str, mode: i32) -> Vec<String> {
        let mut faces = self.forms.script_faces.clone();
        if let Some(os) = crate::platform_services::desktop() {
            let sample = if self.text_renderer.encoding == encoding_rs::GBK {
                '中'
            } else {
                'あ'
            };
            for name in (os.font_families)(mode != 0, sample as u16) {
                let (_, _, errors) = self.text_renderer.encoding.encode(&name);
                if !errors && !faces.contains(&name) {
                    faces.push(name);
                }
            }
        }
        if !current.is_empty() && !faces.iter().any(|face| face == current) {
            faces.insert(0, current.to_owned());
        }
        faces
    }
    pub(super) fn choose_native_font(&mut self, current: &[u8], mode: i32) -> Option<Vec<u8>> {
        if let Some(reply) = self.forms.response.take() {
            let options = std::mem::take(&mut self.forms.faces);
            let selection = reply
                .get("values")
                .and_then(|v| v.get("1009"))
                .and_then(Value::as_u64)
                .and_then(|i| options.get(i as usize));
            if reply.get("result").and_then(Value::as_str) == Some("1") {
                if let Some(name) = selection {
                    self.load_selected_font(name);
                    return Some(self.text_renderer.encoding.encode(name).0.into_owned());
                }
            }
            return Some(current.to_vec());
        }
        if self.forms.waiting {
            return None;
        }
        let Some(dialog) = self.forms.templates.get("SELFONT") else {
            return Some(current.to_vec());
        };
        let name = self.text_renderer.encoding.decode(current).0;
        let faces = self.available_font_faces(&name, mode);
        if faces.is_empty() {
            return Some(current.to_vec());
        }
        let selection = faces.iter().position(|face| face == &*name).unwrap_or(0);
        let mut items = Vec::new();
        for ctl in &dialog.controls {
            let id = ctl.id.to_string();
            let item = match ctl.class {
                Field::Ordinal(0x80) => item(ctl, &id, "button"),
                Field::Ordinal(0x82) => item(ctl, &id, "label"),
                Field::Ordinal(0x85) if ctl.id == 1009 => {
                    let mut item = item(ctl, &id, "select");
                    item["options"] = json!(faces);
                    item["selected"] = selection.into();
                    item
                }
                _ => continue,
            };
            items.push(item);
        }
        self.forms.request = Some(form(dialog, items).to_string());
        self.forms.waiting = true;
        self.forms.faces = faces;
        None
    }
    fn load_selected_font(&mut self, name: &str) {
        if self.text_renderer.has_registered_face(name) {
            return;
        }
        let path = crate::platform_services::desktop().and_then(|os| (os.font_path)(name));
        if let Some(bytes) = path.and_then(|path| std::fs::read(path).ok()) {
            self.text_renderer.register_font(&bytes);
        }
    }
}

fn item(ctl: &Control, id: &str, kind: &str) -> Value {
    json!({"id":id,"kind":kind,"text":ctl.title.text(),"rect":ctl.rect})
}
fn form(dialog: &Dialog, items: Vec<Value>) -> Value {
    json!({"title":dialog.title,"width":dialog.size[0],"height":dialog.size[1],"items":items,
           "dialog_units":true,"point_size":dialog.font.as_ref().map_or(9, |(size,_)| *size)})
}
