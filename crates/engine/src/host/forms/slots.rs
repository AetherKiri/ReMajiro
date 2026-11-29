use super::{form, item, EngineHost};
use formats::save::{read_sav_meta_with_layout, Thumbnail};
use serde_json::json;
use std::fmt::Write;

const PAGE_KEY: &[u8] = b"LOADSAVEDLG_NumBase";
const AUTO_PAGE: usize = 10;

fn slot_number(page: usize, row: usize) -> Option<i64> {
    match (page, row) {
        (0..=9, 0..=9) => Some((page as i64 + 1) * 100 + 1 + row as i64),
        (AUTO_PAGE, 0) => Some(10001),
        (AUTO_PAGE, 2..=9) => Some(10001 + row as i64),
        _ => None,
    }
}

fn selected_page(value: i64, loading: bool) -> usize {
    usize::try_from(value)
        .ok()
        .filter(|&page| page < 10 || (loading && page == AUTO_PAGE))
        .unwrap_or(0)
}

impl EngineHost {
    pub(in crate::host) fn show_slot_dialog(&mut self, loading: bool, last: i32) -> Option<i32> {
        if let Some(reply) = self.forms.response.take() {
            self.forms.slot_dialog = None;
            let page = selected_page(reply["values"]["1048"].as_i64().unwrap_or(0), loading);
            self.config_store_impl(PAGE_KEY, 101 + page as i32 * 100);
            if reply["result"] != "1" {
                return Some(-1);
            }
            let row = reply["values"]["1010"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok());
            let Some(slot) = row.and_then(|row| slot_number(page, row)) else {
                return Some(-1);
            };
            return Some(
                if loading
                    && self
                        .storage
                        .read_prefix(&self.save_slot_name(slot), self.sav_layout.header_size)
                        .ok()
                        .flatten()
                        .and_then(|data| formats::save::read_header(&data, &self.sav_layout).ok())
                        .is_none()
                {
                    -1
                } else {
                    slot as i32
                },
            );
        }
        if self.forms.waiting {
            return None;
        }
        let Some(dialog) = self.forms.templates.get("LOADSAVE") else {
            return Some(-1);
        };
        let page = selected_page(
            i64::from(self.config_load_impl(PAGE_KEY, 101)) / 100 - 1,
            loading,
        );
        let mut pages = Vec::new();
        let mut titles: Vec<_> = (1..=10).map(|n| format!("Page {n}")).collect();
        if loading {
            titles.push("Auto / Quick".into());
        }
        for page in 0..titles.len() {
            let mut rows = Vec::with_capacity(10);
            for row in 0..10 {
                let Some(slot) = slot_number(page, row) else {
                    rows.push(json!({"cells":["","","","",""],"selectable":false}));
                    continue;
                };
                let filename = self.save_slot_name(slot);
                let modified = self.storage.last_modified(&filename);
                let header = modified
                    .and_then(|_| {
                        self.storage
                            .read_prefix(&filename, self.sav_layout.header_size)
                            .ok()
                            .flatten()
                    })
                    .and_then(|bytes| formats::save::read_header(&bytes, &self.sav_layout).ok());
                let stamp = header
                    .as_ref()
                    .and(modified)
                    .and_then(crate::platform_services::format_save_last_write_time)
                    .unwrap_or_default();
                let raw = header.as_ref().map_or(&[][..], |h| {
                    h.description.split(|&b| b == 0).next().unwrap_or_default()
                });
                let separator = raw.windows(2).position(|s| s == [0x81, 0xe6]);
                let (chapter, comment) =
                    separator.map_or((&[][..], raw), |n| (&raw[..n], &raw[n + 2..]));
                let chapter = self.description_text(chapter);
                let comment = self.description_text(comment);
                let number = match (page, row) {
                    (AUTO_PAGE, 0) => "Auto".into(),
                    (AUTO_PAGE, _) => format!("Q {:02}", row - 1),
                    _ => format!("{:3}", page * 10 + row + 1),
                };
                let new = match (page, row) {
                    (AUTO_PAGE, 0) => !raw.is_empty(),
                    (AUTO_PAGE, 2) => !stamp.is_empty(),
                    _ => last == slot as i32,
                };
                rows.push(
                    json!({"slot":slot,"selectable":!loading || header.is_some(),
                    "cells":[number,chapter,comment,stamp,if new {"NEW"} else {""}]}),
                );
            }
            pages.push(rows);
        }
        let mut items = Vec::new();
        for ctl in &dialog.controls {
            let id = ctl.id.to_string();
            let mut entry = match ctl.id {
                1048 => {
                    let mut tab = item(ctl, &id, "tabs");
                    tab["options"] = json!(titles);
                    tab["selected"] = page.into();
                    tab["rect"][3] = 14.into();
                    items.push(tab);
                    let mut list = item(ctl, "1010", "slot_list");
                    list["rect"] = json!([
                        ctl.rect[0] + 2,
                        ctl.rect[1] + 14,
                        ctl.rect[2] - 4,
                        ctl.rect[3] - 16
                    ]);
                    list["columns"] = json!(["No", "章題", "コメント", "日時", "NEW"]);
                    list["widths"] = json!([40, 160, 240, 120, 40]);
                    list["rows"] = json!(pages);
                    list
                }
                1 | 2 => item(ctl, &id, "button"),
                1051 => item(ctl, &id, "preview"),
                _ => item(ctl, &id, "label"),
            };
            match ctl.id {
                1 => entry["text"] = (if loading { "ロード" } else { "セーブ" }).into(),
                1049 | 1050 | 1057 => entry["text"] = "".into(),
                1052 => {
                    entry["text"] = (if loading {
                        "ロードするデータを選択してください"
                    } else {
                        "セーブする場所を選択してください"
                    })
                    .into()
                }
                _ => {}
            }
            items.push(entry);
        }
        let mut spec = form(dialog, items);
        spec["title"] = (if loading {
            "データのロード"
        } else {
            "データのセーブ"
        })
        .into();
        self.forms.slot_dialog = Some(loading);
        self.forms.waiting = true;
        self.forms.request = Some(spec.to_string());
        None
    }

    pub(super) fn request_slot_preview(&mut self, slot: i64) {
        let valid =
            (0..=AUTO_PAGE).any(|page| (0..10).any(|row| slot_number(page, row) == Some(slot)));
        if !valid {
            return;
        }
        let image = self
            .storage
            .read(&self.save_slot_name(slot))
            .ok()
            .flatten()
            .and_then(|bytes| read_sav_meta_with_layout(&bytes, &self.sav_layout).ok())
            .and_then(|(_, thumb)| thumb)
            .and_then(encode_preview);
        self.document_requests.push_back((
            "majiro_save_preview",
            json!({"slot":slot,"png":image}).to_string(),
        ));
    }
}

fn encode_preview(mut image: Thumbnail) -> Option<String> {
    for pixel in image.pixels_bgr.chunks_exact_mut(3) {
        pixel.swap(0, 2);
    }
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, image.width, image.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_compression(png::Compression::Fast);
        encoder
            .write_header()
            .ok()?
            .write_image_data(&image.pixels_bgr)
            .ok()?;
    }
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(hex, "{byte:02x}").ok()?;
    }
    Some(hex)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        storage::{MemoryStore, SaveStore},
        Vfs,
    };
    use formats::dialog::{Control, Dialog, Field};
    use std::sync::Arc;

    #[test]
    fn load_pages_preview_and_return_use_native_slot_numbers() {
        let mut host = EngineHost::new(Vfs::from_memory(Vec::new()).unwrap());
        let store = Arc::new(MemoryStore::new());
        host.set_save_store(store.clone());
        let mut bytes = vec![0; host.sav_layout.header_size];
        bytes[..15].copy_from_slice(host.sav_layout.magic);
        bytes[16..24].copy_from_slice(b"A\x81\xe6hello");
        store.write("majiro_0203.sav", &bytes).unwrap();
        store.write("majiro_0204.sav", b"broken").unwrap();
        store.write("majiro_last.sav", &bytes).unwrap();
        store.write("majiro_quick0.sav", &bytes).unwrap();
        host.forms.templates.insert(
            "LOADSAVE".into(),
            Dialog {
                title: String::new(),
                size: [320, 200],
                font: None,
                controls: vec![Control {
                    id: 1048,
                    style: 0,
                    rect: [0, 0, 300, 180],
                    class: Field::Text("SysTabControl32".into()),
                    title: Field::Text(String::new()),
                }],
            },
        );
        assert_eq!(host.show_slot_dialog(true, 203), None);
        let spec: serde_json::Value =
            serde_json::from_str(&host.take_native_form().unwrap()).unwrap();
        assert_eq!(spec["items"][0]["options"].as_array().unwrap().len(), 11);
        let pages = &spec["items"][1]["rows"];
        assert_eq!(
            pages[1][2]["cells"],
            json!([" 13", "A", "hello", "", "NEW"])
        );
        assert_eq!(pages[1][3]["selectable"], false);
        assert_eq!(pages[10][0]["slot"], 10001);
        assert_eq!(pages[10][1]["selectable"], false);
        assert_eq!(pages[10][2]["selectable"], true);
        host.answer_native_form(r#"{"preview":203}"#);
        assert!(host.forms.waiting);
        host.answer_native_form(r#"{"result":"1","values":{"1048":1,"1010":2}}"#);
        assert_eq!(host.show_slot_dialog(true, 203), Some(203));
        assert_eq!(host.show_slot_dialog(false, -1), None);
        let spec: serde_json::Value =
            serde_json::from_str(&host.take_native_form().unwrap()).unwrap();
        assert_eq!(spec["items"][0]["options"].as_array().unwrap().len(), 10);
        assert_eq!(spec["items"][0]["selected"], 1);
        host.answer_native_form(r#"{"result":"2","values":{"1048":1,"1010":2}}"#);
        assert_eq!(host.show_slot_dialog(false, -1), Some(-1));
    }
}
