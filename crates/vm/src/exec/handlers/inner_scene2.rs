use crate::exec::{CtxPhase, WaitDeadline};
use crate::host::Host;
use crate::value::{Scope, Value};
use super::inner::InnerOutcome;
pub(super) const HASHES: &[u32] = &[
    0x2159EBE0, 0xF63ED9AE, 0xDCC0D033, 0x6E7F7FB7, 0x7547C477, 0xFA34E434,
    0x9AF10167, 0x15D07DF8, 0xB3FFDFFA, 0x3DBD5408, 0x87A631A6, 0xF430015B,
    0x02026AC6, 0x067B44A4, 0x0692314A, 0x140C298E, 0x3D4B9052,
    0xE5DCEF92, 0xC692BE76, 0xBFA74901, 0x1F9F3D5A, 0xB1681699, 0xF9D94E91,
    0x86F0F608, 0xF6416E87,
    0xA2E45C9C, 0xEDB64309, 0x0D141855, 0xE218BA5F, 0x693D9729,
    0x67444F84, 0x1576CCEC, 0xD0F4B51A, 0xEDFD552C, 0x253982F4, 0x8DC0D2CD,
    0xB5551FDF, 0x4020C370, 0x65D3B77C,
    0xFED7BFE9, 0x0D389C2F, 0x8CD709F9, 0x2BD1709D, 0x7E0B8320,
    0x4FAC462C, 0xF4BB403D, 0xE76F8A65, 0x42E41A6B, 0xA30A7D75,
    0xEADD9484, 0x80F94706, 0x86294BFE, 0x160176BE, 0x22C23FA2, 0x3513EE87,
    0x735C88F1, 0xF4F00701, 0xB75C3B5F, 0x9A661709, 0x45ACD4A7, 0x8FE5D6E7, 0x7D8B2C41,
    0x38721A26, 0x32530606, 0x3704C919, 0xCF35F0E3, 0xAB13BE44, 0x4E1EB9D0, 0x461EA516,
    0x29098EC0, 0x8C283F7F, 0xE06200C4, 0xF9A3B675, 0x6E83677A, 0x4B5AC64B, 0x619DE833,
    0xE5C70196, 0xEE154520, 0x6584F13E, 0x62374297, 0x80177286, 0x806261CE, 0x4FFAB7C4,
    0xC5270429, 0x1EC3C6BB, 0xF8D8925B, 0x3EABF498, 0xC1D2B85A, 0x6501CC30, 0x072E738C,
    0x6EAEC2A0, 0x0C7A0E97, 0x86E933D1, 0x0EBC053B, 0x818A4B92, 0xCA30043A, 0xEB5CC468,
    0x99A5DE25, 0xEE6B328D, 0xACCF4004, 0xDF9F7749, 0x6E6C641A, 0x3E11F2C5, 0x0E42730D,
    0x934D927B, 0x97BD691D, 0x13C305DA, 0x0542E1B7, 0xF65AA4C0, 0x5C9761C5, 0x125CFBDB,
    0x6ED38886, 0xD2219A75, 0xCD111B0E, 0xDDD25909, 0xDAA321E8, 0x68BA0964, 0x6FCB7185,
    0xD8279A9B, 0x8D8FB32E, 0xDF644F85, 0x098399F2, 0x44BC7555, 0x5F7FFD3B, 0x60085FA4,
    0x95FF28F2, 0xDD2056F6, 0x221C2CC2, 0x42D7C922, 0x4D849AA6, 0xC438BA98, 0xDACA10AF,
    0xE3605CFA, 0x9A1ACECA, 0xCD290AEF, 0x4D2D4277, 0x4B306C5C, 0x81CE0485, 0x8C7F4C1E,
    0x9EF1DDC3, 0xBC42CA9A, 0xC102BCC3, 0xC68C011A, 0xF3D276F1, 0xFAC4F361,
    0x4EA2D1FC, 0xE90E0A19, 0x978047DB, 0x8EB8F951, 0x5131E234, 0xCC3E0342,
];
impl crate::exec::Vm {
    pub(super) fn handle_inner_scene2<H: Host>(
        &mut self,
        hash: u32,
        count: usize,
        _has_retval: bool,
        host: &mut H,
        args: &[Value],
    ) -> Option<Result<InnerOutcome, crate::exec::VmError>> {
        match hash {
            0x3DBD5408 => {
                let raw = args.last().and_then(Value::as_str_bytes).unwrap_or_default();
                let script = match host.reload_script(cstr_bytes(raw)) {
                    Ok(Some(script)) => script,
                    Ok(None) => return Some(Ok(InnerOutcome::YieldNoPresent)),
                    Err(error) => return Some(Err(crate::VmError::Other(error))),
                };
                let offset = script.main_offset as usize;
                let index = self.load_resolved_script(script);
                self.replacement_entry = Some((index, offset));
                self.request_scene_transition();
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x87A631A6 => {
                let name = args.last().and_then(Value::as_str_bytes).unwrap_or_default();
                self.stack.push(Value::int(host.license_status(cstr_bytes(name))));
                Some(Ok(InnerOutcome::Normal))
            }
            0xF430015B => {
                // The original blocks script execution until its external verifier
                // succeeds. Missing verification must never advance the script.
                match host.native_message_box(0x40015, "ディスク認証エラー") {
                    Some(false) => Some(Err(crate::VmError::HostQuit)),
                    Some(true) | None => Some(Ok(InnerOutcome::Waiting)),
                }
            }
            0x9AF10167 => {
                let args = super::helpers::InnerArgs::new(args, count);
                let Some(slot) = host.choose_save_slot(args.int_or(0, 0) != 0, args.int_or(1, -1)) else {
                    return Some(Ok(InnerOutcome::Waiting));
                };
                self.stack.push(Value::int(slot));
                Some(Ok(InnerOutcome::Normal))
            }
            0x15D07DF8 | 0xB3FFDFFA => {
                let args = super::helpers::InnerArgs::new(args, count);
                let headings = hash == 0x15D07DF8;
                let labels = (0..args.len().min(if headings { 15 } else { 30 }))
                    .map(|index| args.cstr(index)).collect::<Vec<_>>();
                host.register_voice_labels(headings, &labels);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x2159EBE0 | 0xF63ED9AE => {
                let values = super::helpers::InnerArgs::new(args, count);
                let (width, height) = host.fullscreen_size(values.int_or(0, 0), values.int_or(1, 0));
                self.stack.push(Value::int(if hash == 0xF63ED9AE { width } else { height }));
                Some(Ok(InnerOutcome::Normal))
            }
            0xDCC0D033 => {
                let message = format_native_values(args, count);
                if host.message_box(0x10, &message).is_none() {
                    return Some(Ok(InnerOutcome::Waiting));
                }
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x02026AC6 | 0x067B44A4 | 0x0692314A | 0x140C298E | 0x3D4B9052
            | 0xE5DCEF92 | 0xC692BE76 | 0xBFA74901 | 0xB1681699 => {
                let (key, default): (&[u8], i32) = match hash {
                    0x02026AC6 => (b"TalkMale", 1),
                    0x067B44A4 => (b"ReprotNoVoice", 0),
                    0x0692314A => (b"Nanido", 1),
                    0x140C298E => (b"GameSpeed", 1),
                    0x3D4B9052 => (b"LogNoVoice", 1),
                    0xE5DCEF92 => (b"VoiceContinue", 0),
                    0xC692BE76 => (b"VoiceMusicDown", 0),
                    0xBFA74901 => (b"VoiceMusicdownVol", 500),
                    _ => (b"JoyUse", 0),
                };
                let value = host.config_load(key, default);
                let value = match hash {
                    0x0692314A => value.clamp(0, 4),
                    0x140C298E => value.clamp(0, 3),
                    _ => value,
                };
                self.stack.push(Value::int(value));
                Some(Ok(InnerOutcome::Normal))
            }
            0x1F9F3D5A => {
                let channel = top_int(args).clamp(0, 29);
                let value = if host.get_voice_enable_flag() {
                    host.config_load(format!("VoiceSetupLvl{channel}").as_bytes(), 1000)
                } else { 0 };
                self.stack.push(Value::int(value));
                Some(Ok(InnerOutcome::Normal))
            }
            0xF9D94E91 => {
                let value = top_int(args);
                host.config_store(b"JoyUse", value);
                self.stack.push(Value::int(value));
                Some(Ok(InnerOutcome::Normal))
            }
            0x86F0F608 => {
                set_native_mode(self, host, 2);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xF6416E87 => {
                self.stack.push(Value::int(i32::from(self.native_skip_mode)));
                Some(Ok(InnerOutcome::Normal))
            }
            0x806261CE => {
                let scale = args
                    .get(count.min(args.len()).saturating_sub(1))
                    .and_then(Value::as_float)
                    .unwrap_or(1.0);
                host.set_native_time_scale(scale);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x4D2D4277 | 0x0D141855 | 0x693D9729 | 0xE218BA5F
            | 0x67444F84 | 0x1576CCEC | 0x5F7FFD3B | 0x6E7F7FB7
            | 0xD0F4B51A | 0xEDFD552C | 0x8DC0D2CD | 0x253982F4
            | 0xDF644F85 | 0xB5551FDF | 0x65D3B77C | 0x4020C370 => {
                // The native low nibble selects buttons, the next nibble selects the icon.
                let style = match hash {
                    0x4D2D4277 => 0, 0x0D141855 => 1, 0x693D9729 => 4, 0xE218BA5F => 5,
                    0x67444F84 => 0x20, 0x1576CCEC => 0x21, 0x5F7FFD3B => 0x24, 0x6E7F7FB7 => 0x25,
                    0xD0F4B51A => 0x30, 0xEDFD552C => 0x31, 0x8DC0D2CD => 0x34,
                    0x253982F4 => 0x35, 0xDF644F85 => 0x10, 0xB5551FDF => 0x11,
                    0x65D3B77C => 0x14, _ => 0x15,
                };
                set_native_mode(self, host, 0);
                let message = format_native_values(args, count);
                let Some(accepted) = host.message_box(style, &message) else {
                    return Some(Ok(InnerOutcome::Waiting));
                };
                self.stack.push(Value::int(i32::from(style & 0xf != 0 && accepted)));
                Some(Ok(InnerOutcome::Normal))
            }
            0x4B306C5C | 0x9EF1DDC3 | 0xFAC4F361 => {
                let mode = match hash {
                    0x4B306C5C => 4,
                    0x9EF1DDC3 => 1,
                    _ => 3,
                };
                set_native_mode(self, host, mode);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xBC42CA9A => {
                self.native_mode_bits = top_int(args) as u8 & 0b111;
                host.set_native_mode_flags(
                    self.native_mode_bits,
                    self.native_mode_special,
                );
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x81CE0485 => {
                let was_zero = self.native_mode_counter == 0;
                self.native_mode_counter = self.native_mode_counter.wrapping_add(1);
                self.stack.push(Value::int(was_zero as i32));
                Some(Ok(InnerOutcome::Normal))
            }
            0x8C7F4C1E => {
                self.native_mode_counter = 0;
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xF3D276F1 => {
                let was_special = self.native_mode_special;
                if was_special {
                    set_native_mode(self, host, 7);
                }
                self.stack.push(Value::int(was_special as i32));
                Some(Ok(InnerOutcome::Normal))
            }
            0xC102BCC3 => {
                if self.ultra_fast_enabled || host.native_mode_pending() {
                    host.trigger_middle_input_pulse();
                    set_native_mode(self, host, 6);
                }
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xC68C011A => {
                host.refresh_platform_menu();
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xFED7BFE9 | 0x0D389C2F | 0x8CD709F9 => {
                let time = host.local_time().unwrap_or_default();
                let (save_date, clock) = time.split_once(' ').unwrap_or_default();
                let parts: Vec<_> = save_date.split('/').collect();
                let date = if let [year, month, day] = parts.as_slice() { format!("{month}/{day}/{year}") } else { String::new() };
                let mut result = match hash {
                    0xFED7BFE9 => save_date.to_owned(),
                    0x0D389C2F => clock.to_owned(),
                    _ => format!("{date} {clock}"),
                }.into_bytes();
                result.push(0);
                self.stack.push(Value::string(result));
                Some(Ok(InnerOutcome::Normal))
            }
            0x4FAC462C | 0xF4BB403D => {
                let filename = args.last().and_then(Value::as_str_bytes).unwrap_or_default();
                host.change_archive(filename, hash == 0x4FAC462C);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xE76F8A65 | 0x42E41A6B => {
                self.stack.push(Value::float(host.sprite_scale(top_int(args) as u32, hash == 0xE76F8A65)));
                Some(Ok(InnerOutcome::Normal))
            }
            0xA30A7D75 => {
                let mut values = args.iter().rev();
                let sprite = values.next().and_then(Value::as_int).unwrap_or(0) as u32;
                let mut keys = Vec::new();
                let mut period: i32 = 0;
                while let Some(alpha) = values.next() {
                    let duration = values.next().and_then(Value::as_int);
                    if let Some(ms) = duration { period = period.wrapping_add(ms); }
                    keys.push((alpha.bits as i32, duration.unwrap_or(-1)));
                }
                host.sprite_absolute_alpha(sprite, &keys, period);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xEADD9484 => {
                host.movie_texture_stop();
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x80F94706 => {
                host.movie_texture_volume(top_int(args));
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x221C2CC2 => {
                host.movie_cleanup_present();
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x42D7C922 => {
                host.set_file_drop_accept(top_int(args) != 0);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x4D849AA6 => {
                host.save_set_dialog_available(true);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xC438BA98 => {
                host.begin_modal_input(self.active_function_id);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x8EB8F951 => {
                host.open_help();
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xDACA10AF => {
                let suffix = args.last().and_then(Value::as_str_bytes).unwrap_or(&[]);
                host.open_http(suffix);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xE3605CFA => {
                host.movie_apply_config(top_int(args));
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xDD2056F6 => {
                let requested = args
                    .last()
                    .and_then(Value::as_str_bytes)
                    .map(native_mjo_basename)
                    .unwrap_or_default();
                self.stack.push(Value::int(self.has_readmark_script(&requested) as i32));
                Some(Ok(InnerOutcome::Normal))
            }
            0x4EA2D1FC | 0xE90E0A19 | 0x978047DB => {
                use crate::host::SettingsDialog;
                let dialog = match hash {
                    0xE90E0A19 => SettingsDialog::Speed,
                    0x978047DB => SettingsDialog::Volume,
                    _ => SettingsDialog::All,
                };
                if !host.settings_dialog(dialog) {
                    return Some(Ok(InnerOutcome::Waiting));
                }
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x95FF28F2 => {
                let current = args
                    .last()
                    .and_then(Value::as_str_bytes)
                    .map(cstr_bytes)
                    .unwrap_or(&[]);
                let mode = args
                    .get(count.saturating_sub(2))
                    .and_then(Value::as_int)
                    .unwrap_or(0);
                let Some(selected) = host.select_font_face(current, mode) else {
                    return Some(Ok(InnerOutcome::Waiting));
                };
                host.set_selected_font_face(&selected, mode);
                self.stack.push(Value::string(selected));
                Some(Ok(InnerOutcome::Normal))
            }
            0x60085FA4 => {
                let was_suppressed = self.input_suppressed
                    && !host.input_suppression_bypassed();
                let result = if was_suppressed { 0 } else { -1 };
                self.input_suppressed = true;
                self.stack.push(Value::int(result));
                Some(Ok(InnerOutcome::Normal))
            }
            0x44BC7555 => {
                self.input_suppressed = false;
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x4B5AC64B => {
                self.stack.push(Value::int(host.config_load(b"LogNoPic", 1)));
                Some(Ok(InnerOutcome::Normal))
            }
            0x619DE833 => {
                self.stack.push(Value::int(host.config_load(b"ReprotNoVoice", 0)));
                Some(Ok(InnerOutcome::Normal))
            }
            0xE5C70196 => {
                let speed = host.config_load(b"MojiSpeed", 1000);
                crate::text_trace!("[SPEED] get MojiSpeed -> {speed}");
                self.stack.push(Value::int(speed));
                Some(Ok(InnerOutcome::Normal))
            }
            0xEE154520 => {
                self.stack.push(Value::int(host.config_load(b"AutoSpeed", 1000)));
                Some(Ok(InnerOutcome::Normal))
            }
            0x80177286 => {
                let name = args
                    .last()
                    .and_then(Value::as_str_bytes)
                    .map(cstr_bytes)
                    .unwrap_or(&[]);
                let default = if count >= 2 {
                    args.get(count - 2).and_then(Value::as_int).unwrap_or(0)
                } else {
                    0
                };
                let value = host.config_load(name, default);
                self.stack.push(Value::int(value));
                Some(Ok(InnerOutcome::Normal))
            }
            0x62374297 => {
                if count >= 1 {
                    host.set_fullscreen(top_int(args) != 0);
                }
                self.stack.push(Value::int(i32::from(host.is_fullscreen())));
                Some(Ok(InnerOutcome::Normal))
            }
            0x4FFAB7C4 => {
                self.stack.push(Value::int(host.save_dialog_available() as i32));
                Some(Ok(InnerOutcome::Normal))
            }
            0xC5270429 => {
                let mut face = host.selected_font_face();
                if face.is_empty() {
                    let mirrored = self
                        .read_var(crate::value::Scope::Local, 0x296D_AD73, usize::MAX)
                        .and_then(|value| value.as_str_bytes().map(<[u8]>::to_vec))
                        .unwrap_or_default();
                    if !mirrored.is_empty() {
                        let mode = self
                            .read_var(
                                crate::value::Scope::Local,
                                0xBDD6_7FCB,
                                usize::MAX,
                            )
                            .and_then(|value| value.as_int())
                            .unwrap_or(0);
                        host.set_selected_font_face(&mirrored, mode);
                        face = mirrored;
                    }
                }
                crate::text_trace!(
                    "[VM] SELFONT_QUERY face={:?}", String::from_utf8_lossy(& face)
                );
                self.stack.push(Value::string(face));
                Some(Ok(InnerOutcome::Normal))
            }
            0x1EC3C6BB => {
                let face = args
                    .last()
                    .and_then(Value::as_str_bytes)
                    .map(cstr_bytes)
                    .unwrap_or(&[]);
                let mode = args
                    .get(count.saturating_sub(2))
                    .and_then(Value::as_int)
                    .unwrap_or(0);
                host.set_selected_font_face(face, mode);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xF8D8925B => {
                let status = host.music_get_status();
                crate::text_trace!("[AUDIO] MUSIC_GET_STATUS -> {}", status);
                self.stack.push(Value::int(status));
                Some(Ok(InnerOutcome::Normal))
            }
            0x3EABF498 => {
                let value = top_int(args);
                host.config_store(b"FastModeFlg_AR", value);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xC1D2B85A => {
                let value = top_int(args);
                host.config_store(b"FastModeFlg_AR", value);
                self.stack.push(Value::int(value));
                Some(Ok(InnerOutcome::Normal))
            }
            0x6501CC30 => {
                let value = top_int(args);
                let previous = host.config_load(b"MojiSpeed", 1000);
                crate::text_trace!("[SPEED] MojiSpeed {previous} -> {value}");
                host.config_store(b"MojiSpeed", value);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x072E738C => {
                let value = top_int(args);
                host.set_sound_master_volume(value);
                host.config_store(b"SoundVolume", value);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x6EAEC2A0 => {
                let value = top_int(args);
                host.set_voice_master_volume(value);
                host.config_store(b"VoiceVolume", value);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x0C7A0E97 => {
                let value = top_int(args);
                host.set_music_master_volume(value);
                host.config_store(b"MusicVolume", value);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x9A1ACECA => {
                let real = count.min(args.len());
                let name = real
                    .checked_sub(1)
                    .and_then(|index| args.get(index))
                    .and_then(Value::as_str_bytes)
                    .unwrap_or(&[]);
                let value = real
                    .checked_sub(2)
                    .and_then(|index| args.get(index))
                    .and_then(Value::as_int)
                    .unwrap_or(0);
                host.config_store(name, value);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x7547C477 => {
                let args = super::helpers::InnerArgs::new(args, count);
                self.force_read_scripts = args.cstr(0).to_vec();
                crate::exec::uppercase_sjis_ascii(&mut self.force_read_scripts);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xFA34E434 => {
                let args = super::helpers::InnerArgs::new(args, count);
                host.config_store_string(b"WatchList", args.cstr(0));
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xA2E45C9C | 0xEDB64309 => {
                let args = super::helpers::InnerArgs::new(args, count);
                if hash == 0xA2E45C9C {
                    let mut value = host.config_load_string(args.cstr(0), args.cstr(1));
                    value.truncate(2047);
                    value.push(0);
                    self.stack.push(Value::string(value));
                } else {
                    host.config_store_string(args.cstr(0), args.cstr(1));
                    self.stack.push(Value::int(0));
                }
                Some(Ok(InnerOutcome::Normal))
            }
            0xCD290AEF => {
                let args = super::helpers::InnerArgs::new(args, count);
                let name = normalize_global_name(args.cstr(0));
                let scope = match name.first() {
                    Some(b'#') => Some(Scope::Global),
                    Some(b'@') => Some(Scope::Local),
                    Some(b'%') => Some(Scope::Thread),
                    _ => None,
                };
                if let (Some(scope), Some(value)) = (scope, args.top(1)) {
                    if matches!(value.type_tag, crate::value::TAG_INT | crate::value::TAG_STRING) {
                        let mut value = value.clone();
                        value.scope = scope;
                        self.write_var(scope, crate::formats_crc32(&name), 0, value);
                    }
                }
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x86E933D1 => {
                let previous = host.take_display_mode();
                self.stack.push(Value::int(previous));
                Some(Ok(InnerOutcome::Normal))
            }
            0x0EBC053B => {
                host.set_input_dispatch_mode(top_int(args));
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x818A4B92 => {
                set_native_mode(self, host, 0);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xCA30043A => {
                let mode = top_int(args);
                self.stack.push(Value::int(host.display_sync(mode)));
                Some(Ok(InnerOutcome::Normal))
            }
            0xEB5CC468 => {
                let raw = args
                    .last()
                    .and_then(Value::as_str_bytes)
                    .map(cstr_bytes)
                    .unwrap_or(&[]);
                let normalized = normalize_picture_name(raw);
                let inserted = host
                    .register_picture_hash(crate::formats_crc32(&normalized));
                self.stack.push(Value::int(if inserted { 0 } else { -1 }));
                Some(Ok(InnerOutcome::Normal))
            }
            0x99A5DE25 => {
                let raw = args
                    .last()
                    .and_then(Value::as_str_bytes)
                    .map(cstr_bytes)
                    .unwrap_or(&[]);
                let normalized = normalize_picture_name(raw);
                let registered = host
                    .picture_hash_registered(crate::formats_crc32(&normalized));
                self.stack.push(Value::int(registered as i32));
                Some(Ok(InnerOutcome::Normal))
            }
            0x8FE5D6E7 | 0x45ACD4A7 => {
                let previous = self.ultra_fast_enabled;
                self.ultra_fast_enabled = hash == 0x8FE5D6E7;
                host.refresh_platform_menu();
                self.stack.push(Value::int(if hash == 0x45ACD4A7 { i32::from(previous) } else { 0 }));
                Some(Ok(InnerOutcome::Normal))
            }
            0x38721A26 => {
                self.stack.push(Value::int(self.native_mode_special as i32));
                Some(Ok(InnerOutcome::Normal))
            }
            0x32530606 => {
                let name = top_str(args);
                host.scene_transition(&name);
                self.request_scene_transition();
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x3704C919 => {
                if count >= 1 && top_int(args) != 0 {
                    self.scene_cycle_preserve_audio = true;
                }
                self.request_scene_transition();
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xCF35F0E3 => {
                if !host.cooperative_timers() {
                    self.stack.push(Value::int(0));
                    return Some(Ok(InnerOutcome::Normal));
                }
                let duration = if count >= 1 { top_int(args) } else { -1 };
                let now = host.get_timestamp();
                let probe_ctx = self.current_function_id();
                let probe_script = self.current_script_idx();
                let probe_ip = self.current_ip();
                let Some(frame) = self.frames.last_mut() else {
                    return Some(Err(crate::exec::VmError::Exit));
                };
                if self.active_phase != CtxPhase::Initial {
                    frame.wait_deadline = WaitDeadline::None;
                    self.scheduler_no_present = false;
                    if crate::frame_probe_enabled() {
                        crate::text_trace!(
                            "[FRAME-PROBE] CF35_PHASE_BYPASS ctx=0x{probe_ctx:08X} script={probe_script:?} ip={probe_ip:?} duration={duration} now={now}"
                        );
                    }
                    self.stack.push(Value::int(0));
                    return Some(Ok(InnerOutcome::Normal));
                }
                match frame.wait_deadline {
                    WaitDeadline::At(deadline) if now < deadline => {
                        Some(Ok(InnerOutcome::Waiting))
                    }
                    WaitDeadline::At(deadline) => {
                        frame.wait_deadline = WaitDeadline::None;
                        self.scheduler_no_present = false;
                        if crate::frame_probe_enabled() {
                            crate::text_trace!(
                                "[FRAME-PROBE] CF35_DONE ctx=0x{probe_ctx:08X} script={probe_script:?} ip={probe_ip:?} duration={duration} deadline={deadline} now={now} no_present=false"
                            );
                        }
                        self.stack.push(Value::int(0));
                        Some(Ok(InnerOutcome::Normal))
                    }
                    WaitDeadline::Never => Some(Ok(InnerOutcome::Waiting)),
                    WaitDeadline::None => {
                        if duration == -2 {
                            let deadline = now.saturating_sub(10);
                            frame.wait_deadline = WaitDeadline::At(deadline);
                            self.scheduler_no_present = true;
                            if crate::frame_probe_enabled() {
                                crate::text_trace!(
                                    "[FRAME-PROBE] CF35_NO_PRESENT ctx=0x{probe_ctx:08X} script={probe_script:?} ip={probe_ip:?} deadline={deadline} now={now}"
                                );
                            }
                            Some(Ok(InnerOutcome::YieldNoPresent))
                        } else {
                            let deadline = if duration >= 0 {
                                WaitDeadline::At(now.saturating_add(duration))
                            } else {
                                WaitDeadline::Never
                            };
                            frame.wait_deadline = deadline;
                            if crate::frame_probe_enabled() {
                                crate::text_trace!(
                                    "[FRAME-PROBE] CF35_ARM ctx=0x{probe_ctx:08X} script={probe_script:?} ip={probe_ip:?} duration={duration} deadline={deadline:?} now={now}"
                                );
                            }
                            Some(Ok(InnerOutcome::Waiting))
                        }
                    }
                }
            }
            0x8D8FB32E => {
                host.scene_unload_and_exit();
                self.quit_requested = true;
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x4E1EB9D0 => {
                host.script_reset(self.active_function_id, self.frames.len());
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x461EA516 => {
                let entry_hash = top_int(args) as u32;
                let target = self.resolve_entry_global(entry_hash);
                if target.is_none() {
                    return Some(
                        Err(crate::exec::VmError::UnknownEntryHash {
                            hash: entry_hash,
                            from_script: self
                                .frames
                                .last()
                                .map(|frame| frame.script_idx)
                                .unwrap_or(0),
                            ip: self.current_ip().unwrap_or(0),
                        }),
                    );
                }
                self.set_context_finalizer(target);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xAB13BE44 => {
                let mode = top_int(args);
                let was_visible = host.cursor_show_or_hide(mode != 0);
                self.stack.push(Value::int(if was_visible { 1 } else { 0 }));
                Some(Ok(InnerOutcome::Normal))
            }
            0x125CFBDB => {
                let desired = top_int(args) != 0;
                host.set_capslock_state(desired);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x6584F13E => {
                self.stack.push(Value::int(host.get_timestamp()));
                Some(Ok(InnerOutcome::Normal))
            }
            0xEE6B328D => {
                let (start_ts, duration, end) = three_ints(args);
                let now = host.get_timestamp();
                // The timer accepts either endpoint and uses signed 32-bit
                // tick arithmetic, including across a clock wrap.
                let value = if duration > 0 {
                    let elapsed = now.wrapping_sub(start_ts).wrapping_abs().min(duration);
                    elapsed.wrapping_mul(end) / duration
                } else {
                    end
                };
                host.timer_lerp(end, start_ts, duration, value);
                self.stack.push(Value::int(value));
                Some(Ok(InnerOutcome::Normal))
            }
            0xD8279A9B => {
                let now = host.get_timestamp();
                let Some(frame) = self.frames.last_mut() else {
                    return Some(Err(crate::exec::VmError::Exit));
                };
                if let WaitDeadline::At(deadline) = frame.wait_deadline {
                    let wrapped_distance = now.wrapping_sub(deadline).unsigned_abs();
                    if now < deadline && wrapped_distance <= 0x0293_2E00 {
                        return Some(Ok(InnerOutcome::Waiting));
                    }
                }
                let playing = if self.native_effect_skip_active(host) {
                    host.native_music_stop();
                    false
                } else {
                    host.music_get_status() == 1
                };
                let Some(frame) = self.frames.last_mut() else {
                    return Some(Err(crate::exec::VmError::Exit));
                };
                if playing {
                    frame.wait_deadline = WaitDeadline::At(now.wrapping_add(10));
                    Some(Ok(InnerOutcome::Waiting))
                } else {
                    frame.wait_deadline = WaitDeadline::None;
                    self.stack.push(Value::int(0));
                    Some(Ok(InnerOutcome::Normal))
                }
            }
            0x29098EC0 => {
                let w = args
                    .get(count.saturating_sub(1))
                    .and_then(|v| v.as_int())
                    .unwrap_or(0);
                let h = args
                    .get(count.saturating_sub(2))
                    .and_then(|v| v.as_int())
                    .unwrap_or(0);
                let scale_x = if count >= 3 {
                    args.get(count.saturating_sub(3))
                        .and_then(|v| v.as_int())
                        .unwrap_or(1000)
                } else {
                    1000
                };
                let scale_y = if count >= 4 {
                    args.get(count.saturating_sub(4))
                        .and_then(|v| v.as_int())
                        .unwrap_or(1000)
                } else {
                    1000
                };
                host.set_render_mode(w, h, scale_x, scale_y);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x8C283F7F => {
                self.stack.push(Value::int(host.get_render_height()));
                Some(Ok(InnerOutcome::Normal))
            }
            0x2BD1709D | 0x7E0B8320 => {
                let (width, height) = host.client_size();
                self.stack.push(Value::int(if hash == 0x7E0B8320 { width } else { height }));
                Some(Ok(InnerOutcome::Normal))
            }
            0xE06200C4 => {
                self.stack.push(Value::int(host.get_render_width()));
                Some(Ok(InnerOutcome::Normal))
            }
            0x3E11F2C5 => {
                self.stack.push(Value::int(host.get_render_page()));
                Some(Ok(InnerOutcome::Normal))
            }
            0x5131E234 | 0xCC3E0342 => {
                let (x, y) = host.relative_text_cursor();
                self.stack.push(Value::int(if hash == 0x5131E234 { x } else { y }));
                Some(Ok(InnerOutcome::Normal))
            }
            0x0E42730D => {
                let value = host.get_text_pos_x();
                eprintln!("[PAUSE-DIAG] text_pos_x={value}");
                self.stack.push(Value::int(value));
                Some(Ok(InnerOutcome::Normal))
            }
            0x934D927B => {
                let value = host.get_text_pos_y();
                eprintln!("[PAUSE-DIAG] text_pos_y={value}");
                self.stack.push(Value::int(value));
                Some(Ok(InnerOutcome::Normal))
            }
            0x97BD691D => {
                self.stack
                    .push(Value::int(if host.get_voice_enable_flag() { 1 } else { 0 }));
                Some(Ok(InnerOutcome::Normal))
            }
            0xF65AA4C0 => {
                self.stack.push(Value::int(host.get_global_d()));
                Some(Ok(InnerOutcome::Normal))
            }
            0x13C305DA => {
                self.stack.push(Value::int(host.get_global_f()));
                Some(Ok(InnerOutcome::Normal))
            }
            0x0542E1B7 => {
                host.set_text_redraw_flag();
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xACCF4004 => {
                host.set_voice_ts_flag();
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xDF9F7749 => {
                host.set_voice_flag();
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x6E6C641A => {
                self.stack.push(Value::int(if host.get_error_state() { 1 } else { 0 }));
                Some(Ok(InnerOutcome::Normal))
            }
            0x5C9761C5 => {
                self.stack.push(Value::int(if host.check_skip_flag() { 1 } else { 0 }));
                Some(Ok(InnerOutcome::Normal))
            }
            0x7D8B2C41 => {
                host.set_font_quality(top_int(args));
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xB75C3B5F | 0x9A661709 => {
                host.fontout_stack(self.active_function_id, hash == 0xB75C3B5F);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x22C23FA2 | 0x3513EE87 | 0x735C88F1 | 0xF4F00701 => {
                let (key, default): (&[u8], i32) = match hash {
                    0x22C23FA2 => (b"Fuchidori", 1),
                    0x3513EE87 => (b"FontAnti", 1),
                    0x735C88F1 => (b"FontShadow", 1),
                    _ => (b"FontBold", 0),
                };
                self.stack.push(Value::int(host.config_load(key, default)));
                Some(Ok(InnerOutcome::Normal))
            }
            0xF9A3B675 | 0x6E83677A | 0x86294BFE | 0x160176BE => {
                let raw_name = args
                    .last()
                    .and_then(Value::as_str_bytes)
                    .map(cstr_bytes)
                    .unwrap_or(&[]);
                let name = normalize_global_name(raw_name);
                let key = crate::formats_crc32(&name);
                let value = [Scope::Global, Scope::Local, Scope::Thread]
                    .into_iter()
                    .find_map(|scope| self.read_var(scope, key, 0));
                if matches!(hash, 0x86294BFE | 0x160176BE) {
                    let bytes = value.as_ref().and_then(Value::as_str_bytes).unwrap_or(&[0]);
                    self.stack.push(Value::string(bytes.to_vec()));
                } else {
                    self.stack.push(Value::int(value.map_or(0, |v| v.bits as i32)));
                }
                Some(Ok(InnerOutcome::Normal))
            }
            0xCD111B0E => {
                let name = top_str(args);
                host.config_name_stash(&name);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x6ED38886 => {
                let v = top_int(args);
                crate::text_trace!("[SPEED] AutoSpeed -> {v}");
                host.config_set_autospeed(v);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0xD2219A75 => {
                let write = count != 0;
                let new_val = if write { Some(top_int(args)) } else { None };
                let old = host.config_getset_scale(new_val);
                self.stack.push(Value::int(old));
                Some(Ok(InnerOutcome::Normal))
            }
            0xDDD25909 => {
                self.stack.push(Value::int(host.config_get_quicksave_failsafe()));
                Some(Ok(InnerOutcome::Normal))
            }
            0xDAA321E8 => {
                let v = top_int(args);
                host.config_set_quicksave_failsafe(v);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x68BA0964 => {
                self.stack.push(Value::int(host.config_get_quickload_failsafe()));
                Some(Ok(InnerOutcome::Normal))
            }
            0x6FCB7185 => {
                let v = top_int(args);
                host.config_set_quickload_failsafe(v);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            0x098399F2 => {
                let face = args.last().and_then(Value::as_str_bytes).unwrap_or_default();
                let (_, h, w) = three_ints(args);
                host.set_font_cache(face, w, h);
                self.stack.push(Value::int(0));
                Some(Ok(InnerOutcome::Normal))
            }
            _ => None,
        }
    }
}
fn top_int(args: &[Value]) -> i32 {
    args.last().and_then(|v| v.as_int()).unwrap_or(0)
}
fn top_str(args: &[Value]) -> String {
    args.last()
        .and_then(|v| v.as_str_bytes())
        .map(|b| {
            let mut v = b.to_vec();
            while v.last() == Some(&0) {
                v.pop();
            }
            String::from_utf8_lossy(&v).into_owned()
        })
        .unwrap_or_default()
}
fn cstr_bytes(bytes: &[u8]) -> &[u8] {
    bytes.split(|&byte| byte == 0).next().unwrap_or(bytes)
}
fn native_mjo_basename(bytes: &[u8]) -> Vec<u8> {
    let bytes = cstr_bytes(bytes);
    let mut last_separator = None;
    let mut last_dot = None;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if is_sjis_lead(byte) && index + 1 < bytes.len() {
            index += 2;
            continue;
        }
        match byte {
            b'\\' | b'/' => {
                last_separator = Some(index);
                last_dot = None;
            }
            b'.' => last_dot = Some(index),
            _ => {}
        }
        index += 1;
    }
    let start = last_separator.map_or(0, |position| position + 1);
    let end = last_dot.filter(|position| *position >= start).unwrap_or(bytes.len());
    let mut output = Vec::with_capacity(end.saturating_sub(start) + 4);
    let mut index = start;
    while index < end {
        let byte = bytes[index];
        if is_sjis_lead(byte) && index + 1 < end {
            output.extend_from_slice(&bytes[index..index + 2]);
            index += 2;
        } else {
            output.push(byte.to_ascii_uppercase());
            index += 1;
        }
    }
    output.extend_from_slice(b".MJO");
    output
}
fn normalize_picture_name(bytes: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if is_sjis_lead(byte) && index + 1 < bytes.len() {
            output.extend_from_slice(&bytes[index..index + 2]);
            index += 2;
        } else {
            if byte == b'.' {
                break;
            }
            output.push(byte.to_ascii_lowercase());
            index += 1;
        }
    }
    output
}
fn normalize_global_name(bytes: &[u8]) -> Vec<u8> {
    let mut has_scope = false;
    let mut index = usize::from(!bytes.is_empty());
    while index < bytes.len() {
        let byte = bytes[index];
        if is_sjis_lead(byte) && index + 1 < bytes.len() {
            index += 2;
            continue;
        }
        if byte == b'@' {
            has_scope = true;
            break;
        }
        index += 1;
    }
    let mut output = bytes.to_vec();
    if !has_scope {
        output.extend_from_slice(b"@GLOBAL");
    }
    output
}
fn is_sjis_lead(byte: u8) -> bool {
    (0x81..=0x9f).contains(&byte) || (0xe0..=0xfc).contains(&byte)
}
fn three_ints(args: &[Value]) -> (i32, i32, i32) {
    let n = args.len();
    let a = n
        .checked_sub(1)
        .and_then(|i| args.get(i))
        .and_then(|v| v.as_int())
        .unwrap_or(0);
    let b = n
        .checked_sub(2)
        .and_then(|i| args.get(i))
        .and_then(|v| v.as_int())
        .unwrap_or(0);
    let c = n
        .checked_sub(3)
        .and_then(|i| args.get(i))
        .and_then(|v| v.as_int())
        .unwrap_or(0);
    (a, b, c)
}
fn format_native_values(args: &[Value], count: usize) -> Vec<u8> {
    let mut output = Vec::new();
    for value in args[..count.min(args.len())].iter().rev() {
        match value.type_tag {
            crate::value::TAG_INT => {
                output
                    .extend_from_slice(
                        format!("{} ", value.as_int().unwrap_or(0)).as_bytes(),
                    );
            }
            crate::value::TAG_FLOAT => {
                output
                    .extend_from_slice(
                        format!("{:.6} ", value.as_float().unwrap_or(0.0)).as_bytes(),
                    );
            }
            crate::value::TAG_STRING => {
                let bytes = value.as_str_bytes().unwrap_or(&[]);
                output.extend_from_slice(cstr_bytes(bytes));
                output.push(b' ');
            }
            crate::value::TAG_INT_ARRAY => output.extend_from_slice(b"[INT_ARRAY] "),
            crate::value::TAG_FIXED_INT_ARRAY => {
                output.extend_from_slice(b"[FIXED_ARRAY] ")
            }
            crate::value::TAG_STRING_ARRAY => {
                output.extend_from_slice(b"[STRING_ARRAY] ")
            }
            _ => {}
        }
    }
    output
}
fn set_native_mode<H: Host>(vm: &mut crate::exec::Vm, host: &mut H, mode: i32) {
    vm.native_mode_special = false;
    vm.native_mode_bits = match mode {
        0 | 7 => 0,
        1 => if host.config_load(b"FastModeFlg_AR", 0) != 0 { 0b010 } else { 0b001 }
        2 => 0b010,
        3 => 0b100,
        4 => 0b001,
        6 => {
            vm.native_mode_special = true;
            0b001
        }
        _ => vm.native_mode_bits,
    };
    host.set_native_mode_flags(vm.native_mode_bits, vm.native_mode_special);
}


impl crate::exec::Vm {
    /// Dispatch menu commands through the same registered script callbacks and
    /// save snapshots used by the original window procedure.
    pub fn window_command<H: Host>(&mut self, host: &mut H, id: u32) -> Result<bool,crate::VmError> {
        let callback = match id {
            40009 => Some(2_095_538_537u32),
            40010 => Some((-1_427_103_200i32) as u32),
            40042 => Some((-896_499_179i32) as u32),
            40047 => Some(737_241_047),
            40048 => Some(1_559_648_065),
            40030 => Some(615_538_521),
            _ => None,
        };
        if let Some(key) = callback {
            self.invoke_host_func(key,&[],false)?;
            return Ok(true);
        }
        match id {
            40002 | 40003 => host.set_fullscreen(id == 40002),
            40008 | 40013 | 40014 => {
                let (mode, mask) = match id {40008 => (4,1), 40013 => (2,2), _ => (3,4)};
                set_native_mode(self,host,if self.native_mode_bits & mask == 0 {mode}else{0});
            }
            40011 => return Ok(host.save_write_external(self.pending_save_snapshot.as_ref()).is_some()),
            40012 => match host.save_read_external() {
                None => return Ok(false),
                Some(Some(save)) => self.queue_save_restore(save),
                Some(None) => {}
            },
            40045 => {
                if let Some(save)=self.pending_save_snapshot.as_ref() {
                    let next=(host.config_load(b"QuickNum",0)+1).rem_euclid(8);
                    if host.save_write_slot(10010,save,&self.snapshot_system_file()) {
                        host.config_store(b"QuickNum",next);
                        host.menu_notice("クイックセーブしました");
                    }
                }
            }
            40046 => if let Some(save)=host.save_read_slot(10003) {
                self.queue_save_restore(save);
            } else {
                host.menu_notice("クイックセーブされていません");
            },
            40015 => {
                for pressed in [true,false] {self.resume_with_input(crate::host::Input::Key{virtual_key:0x21,pressed},host);}
            }
            40017 => self.request_scene_transition(),
            _=>{}
        }
        Ok(true)
    }
}

#[cfg(test)]
mod native_mode_tests {
    use super::*;

    #[test]
    fn timer_measures_distance_in_both_directions() {
        let mut vm = crate::Vm::new();
        let mut host = crate::TraceHost;
        for (start, duration, expected) in [(40, 100, 20), (-40, 100, 20), (200, 100, 50), (1, 0, 50)] {
            let args = [Value::int(50), Value::int(duration), Value::int(start)];
            vm.handle_inner_scene2(0xEE6B328D, 3, true, &mut host, &args).unwrap().unwrap();
            assert_eq!(vm.stack.pop().unwrap().as_int(), Some(expected));
        }
    }

    #[test]
    fn special_skip_obeys_the_script_enable_and_disable_calls() {
        let mut vm = crate::Vm::new();
        let mut host = crate::TraceHost;
        for (op, active) in [
            (0xC102BCC3, false), (0x8FE5D6E7, false), (0xC102BCC3, true),
            (0x45ACD4A7, true), (0xC102BCC3, false),
        ] {
            vm.handle_inner_scene2(op, 0, true, &mut host, &[]).unwrap().unwrap();
            assert_eq!(vm.native_mode_special, active);
            if op == 0x45ACD4A7 {
                assert_eq!(vm.stack.pop().unwrap().as_int(), Some(1));
                set_native_mode(&mut vm, &mut host, 0);
            }
        }
    }
}
