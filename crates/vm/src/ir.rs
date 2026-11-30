use crate::opcode::{instruction_size, outer_opcode_name};
use encoding_rs::SHIFT_JIS;
use formats::crypto::x1_crypt;
use formats::script::MjoFile;
use std::fmt::Write as _;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Label(String),
    Absolute(u32),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IrVersion {
    #[default]
    V1,
    V2,
}
#[derive(Debug, Clone, PartialEq)]
pub enum IrItem {
    Label(String),
    Insn { opcode: u16, args: Args },
    RawBytes(Vec<u8>),
    Tr { source: Option<String>, text: String },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StrPayload {
    Text(String),
    Sjis(Vec<u8>),
    Utf8(Vec<u8>),
}
#[derive(Debug, Clone, PartialEq)]
pub enum Args {
    None,
    Int(i32),
    FloatBits(u32),
    Str(StrPayload),
    PushOp { tag: u16, var: u32, idx: i16 },
    Call { target: u32, cached: u32, params: i16 },
    CallT { target: u32, cached: Option<Target>, params: i16 },
    Inner { hash: u32, len: u16 },
    Rel(i32),
    RelT(Target),
    ByteRun(Vec<u8>),
    Sys03 { flags: u16, val: u32, idx: u16 },
    Sys06(u16),
    Text(StrPayload),
    Cases(Vec<i32>),
    CasesT(Vec<Target>),
    Imm { tag: u16, imm: u32, flag: u16 },
    Raw(Vec<u8>),
}
#[derive(Debug, Clone, Default)]
pub struct IrModule {
    pub version: IrVersion,
    pub encrypted: bool,
    pub line_count: u32,
    pub main: Option<Target>,
    pub entries: Vec<(u32, Target)>,
    pub body: Vec<IrItem>,
}
fn rel_i32(opcode: u16) -> bool {
    matches!(
        opcode, 0x82C | 0x82D | 0x82E | 0x830 | 0x831 | 0x832 | 0x833 | 0x838 | 0x839 |
        0x83B | 0x83C | 0x83D | 0x843 | 0x845 | 0x847
    )
}
impl IrModule {
    pub fn text_translations(&self) -> Vec<(u32, Option<String>, String)> {
        let mut out = Vec::new();
        let mut offset = 0usize;
        let mut pending: Option<(u32, u16)> = None;
        for item in &self.body {
            match item {
                IrItem::Label(_) => {}
                IrItem::RawBytes(bytes) => offset += bytes.len(),
                IrItem::Insn { opcode, args } => {
                    pending = Some((offset as u32, *opcode));
                    offset += 2 + encode_args(args).len();
                }
                IrItem::Tr { source, text } => {
                    if let Some((at, 0x841)) = pending.take() {
                        out.push((at, source.clone(), text.clone()));
                    }
                }
            }
        }
        out
    }
    pub fn display_translations(&self) -> Vec<(Option<String>, Option<String>, String)> {
        let mut out = Vec::new();
        let mut pending: Option<(u16, Option<String>)> = None;
        for item in &self.body {
            match item {
                IrItem::Label(_) => {}
                IrItem::RawBytes(_) => {}
                IrItem::Insn { opcode, args } => {
                    let payload = match args {
                        Args::Str(StrPayload::Text(text)) => {
                            Some(text.trim_end_matches('\0').to_owned())
                        }
                        _ => None,
                    };
                    pending = Some((*opcode, payload));
                }
                IrItem::Tr { source, text } => {
                    if let Some((0x801, payload)) = pending.take() {
                        out.push((source.clone(), payload, text.clone()));
                    }
                }
            }
        }
        out
    }
    pub fn from_mjo(mjo: &MjoFile) -> IrModule {
        Self::from_mjo_versioned(mjo, IrVersion::V1)
    }
    pub fn from_mjo_v2(mjo: &MjoFile) -> IrModule {
        Self::from_mjo_versioned(mjo, IrVersion::V2)
    }
    fn from_mjo_versioned(mjo: &MjoFile, version: IrVersion) -> IrModule {
        let mut module = IrModule {
            version,
            encrypted: mjo.encrypted,
            line_count: mjo.line_count,
            main: None,
            entries: Vec::new(),
            body: Vec::new(),
        };
        // Entry points and branches share the same instruction boundaries.
        let mut boundaries = vec![false; mjo.data.len() + 1];
        let mut ip = 0;
        while ip < mjo.data.len() {
            boundaries[ip] = true;
            ip += instruction_size(&mjo.data, ip).unwrap_or(1);
        }
        boundaries[mjo.data.len()] = true;
        let mut boundary_labels: Vec<(usize, String)> = Vec::new();
        let mut offset_labels: std::collections::HashMap<usize, String> = Default::default();
        let mut entry_targets: Vec<Target> = Vec::with_capacity(mjo.entries.len());
        for (index, entry) in mjo.entries.iter().enumerate() {
            let target = if boundaries.get(entry.offset as usize) == Some(&true) {
                let offset = entry.offset as usize;
                let label = offset_labels
                    .entry(offset)
                    .or_insert_with(|| format!("e{index}"))
                    .clone();
                if !boundary_labels.iter().any(|(o, _)| *o == offset) {
                    boundary_labels.push((offset, label.clone()));
                }
                Target::Label(label)
            } else {
                Target::Absolute(entry.offset)
            };
            entry_targets.push(target);
        }
        module.main = Some(
            match mjo.entries.iter().position(|e| e.offset == mjo.main_offset) {
                Some(index) => entry_targets[index].clone(),
                None if boundaries.get(mjo.main_offset as usize) == Some(&true) => {
                    let offset = mjo.main_offset as usize;
                    let label = offset_labels
                        .entry(offset)
                        .or_insert_with(|| "main".to_owned())
                        .clone();
                    if !boundary_labels.iter().any(|(o, _)| *o == offset) {
                        boundary_labels.push((offset, label.clone()));
                    }
                    Target::Label(label)
                }
                None => Target::Absolute(mjo.main_offset),
            },
        );
        module.entries = mjo
            .entries
            .iter()
            .zip(entry_targets)
            .map(|(entry, target)| (entry.name_hash, target))
            .collect();
        let code = &mjo.data;
        if version == IrVersion::V2 {
            collect_control_flow_labels(code, &boundaries, &mut offset_labels, &mut boundary_labels);
        }
        boundary_labels.sort_by_key(|(offset, _)| *offset);
        let mut labels = boundary_labels.into_iter().peekable();
        let mut ip = 0usize;
        while ip < code.len() {
            while let Some((offset, label)) = labels.peek() {
                if *offset == ip {
                    let label = label.clone();
                    labels.next();
                    module.body.push(IrItem::Label(label));
                } else if *offset < ip {
                    labels.next();
                } else {
                    break;
                }
            }
            let Some(size) = instruction_size(code, ip) else {
                module.body.push(IrItem::RawBytes(vec![code[ip]]));
                ip += 1;
                continue;
            };
            let operands = &code[ip + 2..ip + size];
            let mut args = decode_args(code, ip, operands);
            if encode_args(&args) == operands {
                if version == IrVersion::V2 {
                    args = symbolize_args(
                        u16::from_le_bytes([code[ip], code[ip + 1]]),
                        ip,
                        args,
                        &offset_labels,
                    );
                }
                module
                    .body
                    .push(IrItem::Insn {
                        opcode: u16::from_le_bytes([code[ip], code[ip + 1]]),
                        args,
                    });
            } else {
                module
                    .body
                    .push(IrItem::Insn {
                        opcode: u16::from_le_bytes([code[ip], code[ip + 1]]),
                        args: Args::Raw(operands.to_vec()),
                    });
            }
            ip += size;
        }
        module
    }
}
fn collect_control_flow_labels(
    code: &[u8],
    boundaries: &[bool],
    offset_labels: &mut std::collections::HashMap<usize, String>,
    boundary_labels: &mut Vec<(usize, String)>,
) {
    let mut ip = 0usize;
    while ip < code.len() {
        let Some(size) = instruction_size(code, ip) else {
            ip += 1;
            continue;
        };
        let opcode = u16::from_le_bytes([code[ip], code[ip + 1]]);
        let operands = &code[ip + 2..ip + size];
        let rd_i32 = |o: usize| {
            i32::from_le_bytes([
                operands[o],
                operands[o + 1],
                operands[o + 2],
                operands[o + 3],
            ])
        };
        if rel_i32(opcode) {
            let target = (ip as isize + 6 + rd_i32(0) as isize) as usize;
            ensure_control_flow_label(boundaries, target, offset_labels, boundary_labels);
        } else if opcode == 0x850 {
            let count = u16::from_le_bytes([operands[0], operands[1]]) as usize;
            for case in 0..count {
                let target = (ip as isize + 8 + 4 * case as isize
                    + rd_i32(2 + case * 4) as isize) as usize;
                ensure_control_flow_label(boundaries, target, offset_labels, boundary_labels);
            }
        } else if matches!(opcode, 0x80F | 0x810) {
            let cached = u32::from_le_bytes([
                operands[4],
                operands[5],
                operands[6],
                operands[7],
            ]);
            if cached != 0 {
                ensure_control_flow_label(
                    boundaries,
                    cached as usize,
                    offset_labels,
                    boundary_labels,
                );
            }
        }
        ip += size;
    }
}
fn ensure_control_flow_label(
    boundaries: &[bool],
    off: usize,
    offset_labels: &mut std::collections::HashMap<usize, String>,
    boundary_labels: &mut Vec<(usize, String)>,
) {
    if boundaries.get(off) != Some(&true) {
        return;
    }
    if !offset_labels.contains_key(&off) {
        let label = format!("L{off:06X}");
        boundary_labels.push((off, label.clone()));
        offset_labels.insert(off, label);
    }
}
fn symbolize_args(
    opcode: u16,
    ip: usize,
    args: Args,
    labels: &std::collections::HashMap<usize, String>,
) -> Args {
    let target_of = |off: usize| -> Target {
        match labels.get(&off) {
            Some(name) => Target::Label(name.clone()),
            None => Target::Absolute(off as u32),
        }
    };
    match args {
        Args::Rel(v) if rel_i32(opcode) => {
            Args::RelT(target_of((ip as isize + 6 + v as isize) as usize))
        }
        Args::Cases(cases) if opcode == 0x850 => {
            Args::CasesT(
                cases
                    .iter()
                    .enumerate()
                    .map(|(k, v)| {
                        target_of(
                            (ip as isize + 8 + 4 * k as isize + *v as isize) as usize,
                        )
                    })
                    .collect(),
            )
        }
        Args::Call { target, cached, params } if matches!(opcode, 0x80F | 0x810) => {
            if cached == 0 {
                Args::CallT {
                    target,
                    cached: None,
                    params,
                }
            } else {
                Args::CallT {
                    target,
                    cached: Some(target_of(cached as usize)),
                    params,
                }
            }
        }
        other => other,
    }
}
fn decode_args(code: &[u8], ip: usize, operands: &[u8]) -> Args {
    let opcode = u16::from_le_bytes([code[ip], code[ip + 1]]);
    let rd_u16 = |o: usize| u16::from_le_bytes([operands[o], operands[o + 1]]);
    let rd_i32 = |o: usize| {
        i32::from_le_bytes([
            operands[o],
            operands[o + 1],
            operands[o + 2],
            operands[o + 3],
        ])
    };
    match opcode {
        0x800 => Args::Int(rd_i32(0)),
        0x803 => {
            Args::FloatBits(
                u32::from_le_bytes([operands[0], operands[1], operands[2], operands[3]]),
            )
        }
        0x801 => Args::Str(decode_payload(&operands[2..])),
        0x802 => {
            Args::PushOp {
                tag: rd_u16(0),
                var: u32::from_le_bytes([
                    operands[2],
                    operands[3],
                    operands[4],
                    operands[5],
                ]),
                idx: i16::from_le_bytes([operands[6], operands[7]]),
            }
        }
        0x80F | 0x810 => {
            Args::Call {
                target: u32::from_le_bytes([
                    operands[0],
                    operands[1],
                    operands[2],
                    operands[3],
                ]),
                cached: u32::from_le_bytes([
                    operands[4],
                    operands[5],
                    operands[6],
                    operands[7],
                ]),
                params: i16::from_le_bytes([operands[8], operands[9]]),
            }
        }
        0x829 | 0x836 | 0x842 => Args::ByteRun(operands[2..].to_vec()),
        0x834 | 0x835 => {
            Args::Inner {
                hash: u32::from_le_bytes([
                    operands[0],
                    operands[1],
                    operands[2],
                    operands[3],
                ]),
                len: rd_u16(4),
            }
        }
        0x837 => {
            Args::Sys03 {
                flags: rd_u16(0),
                val: u32::from_le_bytes([
                    operands[2],
                    operands[3],
                    operands[4],
                    operands[5],
                ]),
                idx: rd_u16(6),
            }
        }
        0x83A => Args::Sys06(rd_u16(0)),
        0x840 => Args::Text(decode_payload(&operands[2..])),
        0x850 => {
            let count = rd_u16(0) as usize;
            let mut cases = Vec::with_capacity(count);
            for case in 0..count {
                cases.push(rd_i32(2 + case * 4));
            }
            Args::Cases(cases)
        }
        _ if (0x1B0..=0x260).contains(&opcode) || (0x270..=0x320).contains(&opcode) => {
            Args::Imm {
                tag: rd_u16(0),
                imm: u32::from_le_bytes([
                    operands[2],
                    operands[3],
                    operands[4],
                    operands[5],
                ]),
                flag: rd_u16(6),
            }
        }
        _ if rel_i32(opcode) => Args::Rel(rd_i32(0)),
        _ => Args::None,
    }
}
fn decode_payload(bytes: &[u8]) -> StrPayload {
    let (decoded, _, had_errors) = SHIFT_JIS.decode(bytes);
    if !had_errors {
        let (reencoded, _, had_errors) = SHIFT_JIS.encode(&decoded);
        if !had_errors && reencoded.as_ref() == bytes {
            return StrPayload::Text(decoded.into_owned());
        }
    }
    StrPayload::Sjis(bytes.to_vec())
}
fn encode_args(args: &Args) -> Vec<u8> {
    let mut out = Vec::new();
    match args {
        Args::None => {}
        Args::Int(v) => out.extend_from_slice(&v.to_le_bytes()),
        Args::FloatBits(bits) => out.extend_from_slice(&bits.to_le_bytes()),
        Args::Str(payload) | Args::Text(payload) => {
            let bytes = payload_bytes(payload);
            out.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(&bytes);
        }
        Args::PushOp { tag, var, idx } => {
            out.extend_from_slice(&tag.to_le_bytes());
            out.extend_from_slice(&var.to_le_bytes());
            out.extend_from_slice(&idx.to_le_bytes());
        }
        Args::Call { target, cached, params } => {
            out.extend_from_slice(&target.to_le_bytes());
            out.extend_from_slice(&cached.to_le_bytes());
            out.extend_from_slice(&params.to_le_bytes());
        }
        Args::CallT { target, cached: _, params } => {
            out.extend_from_slice(&target.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&params.to_le_bytes());
        }
        Args::Inner { hash, len } => {
            out.extend_from_slice(&hash.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
        }
        Args::Rel(v) => out.extend_from_slice(&v.to_le_bytes()),
        Args::RelT(_) => out.extend_from_slice(&0i32.to_le_bytes()),
        Args::ByteRun(bytes) => {
            out.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(bytes);
        }
        Args::Sys03 { flags, val, idx } => {
            out.extend_from_slice(&flags.to_le_bytes());
            out.extend_from_slice(&val.to_le_bytes());
            out.extend_from_slice(&idx.to_le_bytes());
        }
        Args::Sys06(flag) => out.extend_from_slice(&flag.to_le_bytes()),
        Args::Cases(cases) => {
            out.extend_from_slice(&(cases.len() as u16).to_le_bytes());
            for case in cases {
                out.extend_from_slice(&case.to_le_bytes());
            }
        }
        Args::CasesT(targets) => {
            out.extend_from_slice(&(targets.len() as u16).to_le_bytes());
            for _ in targets {
                out.extend_from_slice(&0i32.to_le_bytes());
            }
        }
        Args::Imm { tag, imm, flag } => {
            out.extend_from_slice(&tag.to_le_bytes());
            out.extend_from_slice(&imm.to_le_bytes());
            out.extend_from_slice(&flag.to_le_bytes());
        }
        Args::Raw(bytes) => out.extend_from_slice(bytes),
    }
    out
}
fn payload_bytes(payload: &StrPayload) -> Vec<u8> {
    match payload {
        StrPayload::Text(text) => {
            let (encoded, _, _) = SHIFT_JIS.encode(text);
            encoded.into_owned()
        }
        StrPayload::Sjis(bytes) => bytes.clone(),
        StrPayload::Utf8(bytes) => bytes.clone(),
    }
}
fn check_payload(payload: &StrPayload) -> Result<(), String> {
    if let StrPayload::Text(text) = payload {
        let (_, _, had_errors) = SHIFT_JIS.encode(text);
        if had_errors {
            return Err(
                format!(
                    "payload {text:?} is not Shift-JIS encodable; use `utf8 \"…\"` (IRv2) or an @tr annotation"
                ),
            );
        }
    }
    Ok(())
}
fn resolve_target(
    target: &Target,
    label_offsets: &std::collections::HashMap<String, u32>,
) -> Result<u32, String> {
    match target {
        Target::Label(name) => {
            label_offsets
                .get(name)
                .copied()
                .ok_or_else(|| format!("unresolved label {name}"))
        }
        Target::Absolute(offset) => Ok(*offset),
    }
}
fn encode_args_at(
    args: &Args,
    at: u32,
    label_offsets: &std::collections::HashMap<String, u32>,
) -> Result<Vec<u8>, String> {
    let mut out = encode_args(args);
    match args {
        Args::Str(payload) | Args::Text(payload) => check_payload(payload)?,
        Args::RelT(target) => {
            let disp = (resolve_target(target, label_offsets)? as isize - at as isize
                - 6) as i32;
            out.copy_from_slice(&disp.to_le_bytes());
        }
        Args::CasesT(targets) => {
            for (k, target) in targets.iter().enumerate() {
                let disp = (resolve_target(target, label_offsets)? as isize - at as isize
                    - 8 - 4 * k as isize) as i32;
                out[2 + 4 * k..2 + 4 * k + 4].copy_from_slice(&disp.to_le_bytes());
            }
        }
        Args::CallT { cached: Some(target), .. } => {
            let offset = resolve_target(target, label_offsets)?;
            out[4..8].copy_from_slice(&offset.to_le_bytes());
        }
        _ => {}
    }
    Ok(out)
}
pub fn args_len(args: &Args) -> usize {
    encode_args(args).len()
}
pub fn to_mjo_bytes(module: &IrModule) -> Result<Vec<u8>, String> {
    let mut label_offsets: std::collections::HashMap<String, u32> = Default::default();
    let mut total = 0u32;
    for item in &module.body {
        match item {
            IrItem::Label(name) => {
                if label_offsets.insert(name.clone(), total).is_some() {
                    return Err(format!("duplicate label {name}"));
                }
            }
            IrItem::RawBytes(bytes) => total += bytes.len() as u32,
            IrItem::Insn { opcode: _, args } => total += 2 + args_len(args) as u32,
            IrItem::Tr { .. } => {}
        }
    }
    let mut code = Vec::new();
    let mut at = 0u32;
    for item in &module.body {
        match item {
            IrItem::Label(_) => {}
            IrItem::RawBytes(bytes) => {
                code.extend_from_slice(bytes);
                at += bytes.len() as u32;
            }
            IrItem::Insn { opcode, args } => {
                code.extend_from_slice(&opcode.to_le_bytes());
                code.extend_from_slice(&encode_args_at(args, at, &label_offsets)?);
                at += 2 + args_len(args) as u32;
            }
            IrItem::Tr { .. } => {}
        }
    }
    let main = module.main.as_ref().ok_or("module has no main target")?;
    let main_offset = resolve_target(main, &label_offsets)?;
    let mut entry_table = Vec::with_capacity(module.entries.len() * 8);
    for (hash, target) in &module.entries {
        entry_table.extend_from_slice(&hash.to_le_bytes());
        entry_table
            .extend_from_slice(&resolve_target(target, &label_offsets)?.to_le_bytes());
    }
    let mut out = Vec::with_capacity(0x1C + entry_table.len() + 4 + code.len());
    let magic: &[u8] = if module.encrypted {
        b"MajiroObjX1.000\0"
    } else {
        b"MajiroObjV1.000\0"
    };
    out.extend_from_slice(magic);
    out.extend_from_slice(&main_offset.to_le_bytes());
    out.extend_from_slice(&module.line_count.to_le_bytes());
    out.extend_from_slice(&(module.entries.len() as u32).to_le_bytes());
    out.extend_from_slice(&entry_table);
    out.extend_from_slice(&(code.len() as u32).to_le_bytes());
    if module.encrypted {
        let mut payload = code;
        x1_crypt(&mut payload);
        out.extend_from_slice(&payload);
    } else {
        out.extend_from_slice(&code);
    }
    Ok(out)
}
pub fn to_text(module: &IrModule) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out, "# majiro-ir {}", match module.version { IrVersion::V1 => 1, IrVersion::V2
        => 2, }
    );
    let _ = writeln!(out, "@magic {}", if module.encrypted { "x1" } else { "v1" });
    let _ = writeln!(out, "@line_count {}", module.line_count);
    match &module.main {
        Some(Target::Label(label)) => {
            let _ = writeln!(out, "@main :{label}");
        }
        Some(Target::Absolute(offset)) => {
            let _ = writeln!(out, "@main @0x{offset:06X}");
        }
        None => {
            let _ = writeln!(out, "@main @0x000000");
        }
    }
    for (hash, target) in &module.entries {
        match target {
            Target::Label(label) => {
                let _ = writeln!(out, "@entry 0x{hash:08X} :{label}");
            }
            Target::Absolute(offset) => {
                let _ = writeln!(out, "@entry 0x{hash:08X} @0x{offset:06X}");
            }
        }
    }
    let mut offset = 0usize;
    for item in &module.body {
        match item {
            IrItem::Label(label) => {
                let _ = writeln!(out, "@label {label}:");
            }
            IrItem::RawBytes(bytes) => {
                let _ = write!(out, "0x{offset:06X}: .bytes");
                for byte in bytes {
                    let _ = write!(out, " {byte:02X}");
                }
                let _ = writeln!(out);
                offset += bytes.len();
            }
            IrItem::Insn { opcode, args } => {
                let _ = write!(out, "0x{offset:06X}: 0x{opcode:04X}");
                write_args(&mut out, args);
                let _ = writeln!(out, " ; {}", outer_opcode_name(* opcode));
                offset += 2 + encode_args(args).len();
            }
            IrItem::Tr { source, text } => {
                match source {
                    Some(source) => {
                        let _ = writeln!(out, "@tr from {:?} -> {:?}", source, text);
                    }
                    None => {
                        let _ = writeln!(out, "@tr {:?}", text);
                    }
                }
            }
        }
    }
    out
}
fn write_args(out: &mut String, args: &Args) {
    match args {
        Args::None => {}
        Args::Int(v) => {
            let _ = write!(out, " {v}");
        }
        Args::FloatBits(bits) => {
            let value = f32::from_bits(*bits);
            if value.is_finite()
                && format!("{value}") == format!("{}", f32::from_bits(* bits))
            {
                let _ = write!(out, " {value}");
            } else {
                let _ = write!(out, " bits 0x{bits:08X}");
            }
        }
        Args::Str(payload) => write_payload(out, payload),
        Args::PushOp { tag, var, idx } => {
            let _ = write!(out, " 0x{tag:04X} 0x{var:08X} {idx}");
        }
        Args::Call { target, cached, params } => {
            let _ = write!(out, " 0x{target:08X} 0x{cached:08X} {params}");
        }
        Args::CallT { target, cached, params } => {
            let _ = write!(out, " 0x{target:08X}");
            match cached {
                Some(target) => write_target(out, target),
                None => {
                    let _ = write!(out, " 0");
                }
            }
            let _ = write!(out, " {params}");
        }
        Args::Inner { hash, len } => {
            let name = crate::opcode::lookup_inner_opcode(*hash).unwrap_or("?");
            let _ = write!(out, " 0x{hash:08X} {len} ; {name}");
        }
        Args::Rel(v) => {
            let _ = write!(out, " {v:+}");
        }
        Args::RelT(target) => write_target(out, target),
        Args::ByteRun(bytes) => write_hex(out, bytes),
        Args::Sys03 { flags, val, idx } => {
            let _ = write!(out, " 0x{flags:04X} 0x{val:08X} {idx}");
        }
        Args::Sys06(flag) => {
            let _ = write!(out, " 0x{flag:04X}");
        }
        Args::Text(payload) => write_payload(out, payload),
        Args::Cases(cases) => {
            let _ = write!(out, " cases");
            for case in cases {
                let _ = write!(out, " {case:+}");
            }
        }
        Args::CasesT(targets) => {
            let _ = write!(out, " cases");
            for target in targets {
                write_target(out, target);
            }
        }
        Args::Imm { tag, imm, flag } => {
            let _ = write!(out, " imm 0x{tag:04X} 0x{imm:08X} 0x{flag:04X}");
        }
        Args::Raw(bytes) => write_raw(out, bytes),
    }
}
fn write_payload(out: &mut String, payload: &StrPayload) {
    match payload {
        StrPayload::Text(text) => {
            let _ = write!(out, " text {:?}", text);
        }
        StrPayload::Sjis(bytes) => {
            let _ = write!(out, " sjis");
            for byte in bytes {
                let _ = write!(out, " {byte:02X}");
            }
        }
        StrPayload::Utf8(bytes) => {
            let _ = write!(out, " utf8 {:?}", String::from_utf8_lossy(bytes));
        }
    }
}
fn write_target(out: &mut String, target: &Target) {
    match target {
        Target::Label(name) => {
            let _ = write!(out, " :{name}");
        }
        Target::Absolute(offset) => {
            let _ = write!(out, " @0x{offset:06X}");
        }
    }
}
fn write_hex(out: &mut String, bytes: &[u8]) {
    let _ = write!(out, " hex");
    for byte in bytes {
        let _ = write!(out, " {byte:02X}");
    }
}
fn write_raw(out: &mut String, bytes: &[u8]) {
    let _ = write!(out, " raw");
    for byte in bytes {
        let _ = write!(out, " {byte:02X}");
    }
}
#[derive(Debug, Clone)]
enum Tok {
    Word(String),
    Quoted(String),
}
fn tokenize(line: &str) -> Result<Vec<Tok>, String> {
    let mut toks = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == ';' || c == '#' {
            break;
        } else if c == '"' {
            chars.next();
            let mut text = String::new();
            loop {
                match chars.next() {
                    None => return Err("unterminated string literal".to_owned()),
                    Some('"') => break,
                    Some('\\') => {
                        match chars.next() {
                            Some('0') => text.push('\0'),
                            Some('n') => text.push('\n'),
                            Some('r') => text.push('\r'),
                            Some('t') => text.push('\t'),
                            Some('\\') => text.push('\\'),
                            Some('"') => text.push('"'),
                            Some('x') => {
                                let mut hex = String::new();
                                for _ in 0..2 {
                                    hex.push(chars.next().ok_or("truncated \\x escape")?);
                                }
                                let byte = u8::from_str_radix(&hex, 16)
                                    .map_err(|e| format!("bad \\x escape: {e}"))?;
                                text.push(byte as char);
                            }
                            Some('u') => {
                                if chars.next() != Some('{') {
                                    return Err("bad \\u escape (expected '{')".to_owned());
                                }
                                let mut hex = String::new();
                                loop {
                                    match chars.next() {
                                        Some('}') => break,
                                        Some(c) => hex.push(c),
                                        None => return Err("truncated \\u escape".to_owned()),
                                    }
                                }
                                let scalar = u32::from_str_radix(&hex, 16)
                                    .ok()
                                    .and_then(char::from_u32)
                                    .ok_or_else(|| format!("bad \\u escape: {hex}"))?;
                                text.push(scalar);
                            }
                            other => {
                                return Err(format!("unknown escape {other:?}"));
                            }
                        }
                    }
                    Some(c) => text.push(c),
                }
            }
            toks.push(Tok::Quoted(text));
        } else {
            let mut word = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() || c == ';' || c == '#' {
                    break;
                }
                word.push(c);
                chars.next();
            }
            toks.push(Tok::Word(word));
        }
    }
    Ok(toks)
}
fn parse_i32(token: &str) -> Result<i32, String> {
    token.parse::<i32>().map_err(|_| format!("expected i32, got {token:?}"))
}
fn parse_u32(token: &str) -> Result<u32, String> {
    let value = token
        .strip_prefix("0x")
        .or_else(|| token.strip_prefix("0X"))
        .map(|hex| u32::from_str_radix(hex, 16))
        .unwrap_or_else(|| token.parse::<u32>());
    value.map_err(|_| format!("expected u32, got {token:?}"))
}
fn parse_u16(token: &str) -> Result<u16, String> {
    let value = token
        .strip_prefix("0x")
        .or_else(|| token.strip_prefix("0X"))
        .map(|hex| u16::from_str_radix(hex, 16))
        .unwrap_or_else(|| token.parse::<u16>());
    value.map_err(|_| format!("expected u16, got {token:?}"))
}
fn parse_i16(token: &str) -> Result<i16, String> {
    token.parse::<i16>().map_err(|_| format!("expected i16, got {token:?}"))
}
fn parse_hex_bytes(tokens: &[Tok]) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::with_capacity(tokens.len());
    for tok in tokens {
        match tok {
            Tok::Word(word) => {
                let byte = u8::from_str_radix(word, 16)
                    .map_err(|_| format!("expected hex byte, got {word:?}"))?;
                bytes.push(byte);
            }
            Tok::Quoted(_) => {
                return Err("hex byte run must not contain strings".to_owned());
            }
        }
    }
    Ok(bytes)
}
fn parse_payload(toks: &[Tok], version: IrVersion) -> Result<StrPayload, String> {
    match toks {
        [Tok::Word(kind), Tok::Quoted(text)] if kind == "text" => {
            Ok(StrPayload::Text(text.clone()))
        }
        [Tok::Word(kind), Tok::Quoted(text)] if kind == "utf8" => {
            if version != IrVersion::V2 {
                return Err("`utf8` payload requires `# majiro-ir 2`".to_owned());
            }
            Ok(StrPayload::Utf8(text.clone().into_bytes()))
        }
        [Tok::Word(kind), rest @ ..] if kind == "sjis" => {
            Ok(StrPayload::Sjis(parse_hex_bytes(rest)?))
        }
        _ => {
            Err(
                "expected `text \"…\"`, `utf8 \"…\"` (v2), or `sjis AA BB …`"
                    .to_owned(),
            )
        }
    }
}
fn expect_word(toks: &[Tok], index: usize, expected: &str) -> Result<(), String> {
    match toks.get(index) {
        Some(Tok::Word(word)) if word == expected => Ok(()),
        other => Err(format!("expected {expected:?}, got {other:?}")),
    }
}
fn parse_args(opcode: u16, toks: &[Tok], version: IrVersion) -> Result<Args, String> {
    let word = |index: usize| -> Result<&String, String> {
        match toks.get(index) {
            Some(Tok::Word(word)) => Ok(word),
            other => Err(format!("expected operand token, got {other:?}")),
        }
    };
    let symbolic = |token: &str| -> bool {
        token.starts_with(':') || token.starts_with('@')
    };
    if matches!(opcode, 0x829 | 0x836 | 0x842)
        && matches!(toks.first(), Some(Tok::Word(w)) if w == "hex")
    {
        return Ok(Args::ByteRun(parse_hex_bytes(&toks[1..])?));
    }
    if matches!(toks.first(), Some(Tok::Word(w)) if w == "raw") {
        return Ok(Args::Raw(parse_hex_bytes(&toks[1..])?));
    }
    Ok(
        match opcode {
            0x800 => Args::Int(parse_i32(word(0)?)?),
            0x803 => {
                if word(0)? == "bits" {
                    Args::FloatBits(parse_u32(word(1)?)?)
                } else {
                    let token = word(0)?.clone();
                    let value: f32 = token
                        .parse::<f32>()
                        .map_err(|_| format!("expected f32, got {token:?}"))?;
                    Args::FloatBits(value.to_bits())
                }
            }
            0x801 => Args::Str(parse_payload(toks, version)?),
            0x802 => {
                Args::PushOp {
                    tag: parse_u16(word(0)?)?,
                    var: parse_u32(word(1)?)?,
                    idx: parse_i16(word(2)?)?,
                }
            }
            0x80F | 0x810 => {
                let target = parse_u32(word(0)?)?;
                let cached_token = word(1)?.clone();
                let params = parse_i16(word(2)?)?;
                if symbolic(&cached_token) {
                    if version != IrVersion::V2 {
                        return Err(
                            "symbolic cached offset requires `# majiro-ir 2`".to_owned(),
                        );
                    }
                    Args::CallT {
                        target,
                        cached: Some(parse_target(&cached_token)?),
                        params,
                    }
                } else if version == IrVersion::V2 {
                    let cached = parse_u32(&cached_token)?;
                    if cached != 0 {
                        return Err(
                            format!(
                                "v2 cached offset must be `:label`/`@0x…` or 0, got {cached_token:?}"
                            ),
                        );
                    }
                    Args::CallT {
                        target,
                        cached: None,
                        params,
                    }
                } else {
                    Args::Call {
                        target,
                        cached: parse_u32(&cached_token)?,
                        params,
                    }
                }
            }
            0x829 | 0x836 | 0x842 => {
                expect_word(toks, 0, "hex")?;
                Args::ByteRun(parse_hex_bytes(&toks[1..])?)
            }
            0x834 | 0x835 => {
                Args::Inner {
                    hash: parse_u32(word(0)?)?,
                    len: parse_u16(word(1)?)?,
                }
            }
            0x837 => {
                Args::Sys03 {
                    flags: parse_u16(word(0)?)?,
                    val: parse_u32(word(1)?)?,
                    idx: parse_u16(word(2)?)?,
                }
            }
            0x83A => Args::Sys06(parse_u16(word(0)?)?),
            0x840 => Args::Text(parse_payload(toks, version)?),
            0x850 => {
                let mut index = 0;
                if word(0)? == "cases" {
                    index = 1;
                }
                let mut symbolic_targets = Vec::new();
                let mut raw_cases = Vec::new();
                while index < toks.len() {
                    let token = word(index)?;
                    if version == IrVersion::V2 {
                        if !symbolic(token) {
                            return Err(
                                format!(
                                    "v2 case target needs `:label`/`@0x…`, got {token:?}"
                                ),
                            );
                        }
                        symbolic_targets.push(parse_target(token)?);
                    } else {
                        if symbolic(token) {
                            return Err(
                                "symbolic case target requires `# majiro-ir 2`".to_owned(),
                            );
                        }
                        raw_cases.push(parse_i32(token)?);
                    }
                    index += 1;
                }
                if version == IrVersion::V2 {
                    Args::CasesT(symbolic_targets)
                } else {
                    Args::Cases(raw_cases)
                }
            }
            _ if (0x1B0..=0x260).contains(&opcode)
                || (0x270..=0x320).contains(&opcode) => {
                expect_word(toks, 0, "imm")?;
                Args::Imm {
                    tag: parse_u16(word(1)?)?,
                    imm: parse_u32(word(2)?)?,
                    flag: parse_u16(word(3)?)?,
                }
            }
            _ if rel_i32(opcode) => {
                let token = word(0)?;
                if symbolic(token) {
                    if version != IrVersion::V2 {
                        return Err(
                            "symbolic jump target requires `# majiro-ir 2`".to_owned(),
                        );
                    }
                    Args::RelT(parse_target(token)?)
                } else if version == IrVersion::V2 {
                    return Err(
                        format!(
                            "v2 jump target needs `:label`/`@0x…` (bare displacements are v1-only), got {token:?}"
                        ),
                    );
                } else {
                    Args::Rel(parse_i32(token)?)
                }
            }
            _ => {
                match toks.first() {
                    None => Args::None,
                    Some(Tok::Word(word)) if word == "raw" => {
                        Args::Raw(parse_hex_bytes(&toks[1..])?)
                    }
                    Some(tok) => return Err(format!("unexpected operand {tok:?}")),
                }
            }
        },
    )
}
pub fn check_module(module: &IrModule) -> (Vec<String>, Vec<String>) {
    let mut errors = Vec::new();
    let mut notes = Vec::new();
    let mut escapes = 0usize;
    let mut utf8_sites = 0usize;
    let mut tr_sites = 0usize;
    let mut boundaries = std::collections::HashSet::new();
    let mut raw_spans: Vec<(u32, u32)> = Vec::new();
    let mut at = 0u32;
    for item in &module.body {
        match item {
            IrItem::Label(_) => {}
            IrItem::RawBytes(bytes) => {
                raw_spans.push((at, at + bytes.len() as u32));
                at += bytes.len() as u32;
            }
            IrItem::Insn { opcode: _, args } => {
                boundaries.insert(at);
                at += 2 + args_len(args) as u32;
                match args {
                    Args::Str(StrPayload::Utf8(_)) | Args::Text(StrPayload::Utf8(_)) => {
                        utf8_sites += 1;
                    }
                    _ => {}
                }
            }
            IrItem::Tr { .. } => tr_sites += 1,
        }
    }
    let total = at;
    let legal_absolute = |offset: u32| -> bool {
        boundaries.contains(&offset)
            || raw_spans.iter().any(|(s, e)| offset >= *s && offset <= *e)
            || offset == total
    };
    let mut at = 0u32;
    for item in &module.body {
        match item {
            IrItem::Label(_) => {}
            IrItem::RawBytes(bytes) => at += bytes.len() as u32,
            IrItem::Insn { opcode, args } => {
                let line = format!("0x{at:06X} (0x{opcode:04X})");
                match args {
                    Args::RelT(Target::Absolute(offset)) => {
                        escapes += 1;
                        if !legal_absolute(*offset) {
                            errors
                                .push(
                                    format!(
                                        "{line}: jump @0x{offset:06X} lands mid-instruction"
                                    ),
                                );
                        }
                    }
                    Args::RelT(_) => {}
                    Args::CasesT(targets) => {
                        for target in targets {
                            if let Target::Absolute(offset) = target {
                                escapes += 1;
                                if !legal_absolute(*offset) {
                                    errors
                                        .push(
                                            format!(
                                                "{line}: case @0x{offset:06X} lands mid-instruction"
                                            ),
                                        );
                                }
                            }
                        }
                    }
                    Args::CallT { cached: Some(Target::Absolute(offset)), .. } => {
                        escapes += 1;
                        if !legal_absolute(*offset) {
                            errors
                                .push(
                                    format!(
                                        "{line}: cached offset @0x{offset:06X} lands mid-instruction"
                                    ),
                                );
                        }
                    }
                    _ => {}
                }
                at += 2 + args_len(args) as u32;
            }
            IrItem::Tr { .. } => {}
        }
    }
    notes
        .push(
            format!(
                "version={}, identity_expected={}, @tr={}, @0x… escapes={}, utf8 payloads={}",
                match module.version { IrVersion::V1 => "1", IrVersion::V2 => "2", },
                module.version == IrVersion::V1, tr_sites, escapes, utf8_sites
            ),
        );
    (errors, notes)
}
pub fn from_text(text: &str) -> Result<IrModule, String> {
    let mut module = IrModule::default();
    let mut saw_magic = false;
    let mut saw_version = false;
    for (lineno, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim_end();
        let trimmed = line.trim_start();
        let fail = |message: &str| format!("line {}: {message}", lineno + 1);
        if trimmed.is_empty() || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('#') {
            if let Some(rest) = trimmed.strip_prefix("# majiro-ir ") {
                if saw_version {
                    return Err(fail("duplicate version header"));
                }
                module.version = match rest.trim() {
                    "1" => IrVersion::V1,
                    "2" => IrVersion::V2,
                    other => {
                        return Err(
                            fail(
                                &format!("unknown IR version {other:?} (expected 1 or 2)"),
                            ),
                        );
                    }
                };
                saw_version = true;
            }
            continue;
        }
        if let Some(rest) = line.trim_start().strip_prefix('@') {
            let mut tokens = rest.split_whitespace();
            let directive = tokens.next().ok_or_else(|| fail("empty directive"))?;
            match directive {
                "magic" => {
                    module.encrypted = match tokens.next() {
                        Some("x1") => true,
                        Some("v1") => false,
                        other => return Err(fail(&format!("bad @magic {other:?}"))),
                    };
                    saw_magic = true;
                }
                "line_count" => {
                    module.line_count = tokens
                        .next()
                        .and_then(|value| value.parse().ok())
                        .ok_or_else(|| fail("bad @line_count"))?;
                }
                "main" => {
                    let target = tokens.next().ok_or_else(|| fail("missing @main"))?;
                    module.main = Some(parse_target(target).map_err(|e| fail(&e))?);
                }
                "entry" => {
                    let hash = tokens
                        .next()
                        .ok_or_else(|| fail("missing @entry hash"))
                        .and_then(parse_u32)
                        .map_err(|e| fail(&e))?;
                    let target = tokens
                        .next()
                        .ok_or_else(|| fail("missing @entry target"))
                        .and_then(parse_target)
                        .map_err(|e| fail(&e))?;
                    module.entries.push((hash, target));
                }
                "label" => {
                    let label = tokens.next().ok_or_else(|| fail("missing label name"))?;
                    let label = label.strip_suffix(':').unwrap_or(label);
                    module.body.push(IrItem::Label(label.to_owned()));
                }
                "tr" => {
                    let toks = tokenize(line).map_err(|e| fail(&e))?;
                    let (source, text) = match (
                        toks.get(1),
                        toks.get(2),
                        toks.get(3),
                        toks.get(4),
                    ) {
                        (
                            Some(Tok::Word(word)),
                            Some(Tok::Quoted(source)),
                            Some(Tok::Word(arrow)),
                            Some(Tok::Quoted(text)),
                        ) if word == "from" && arrow == "->" => {
                            (Some(source.clone()), text.clone())
                        }
                        (Some(Tok::Quoted(text)), None, None, None) => {
                            (None, text.clone())
                        }
                        _ => {
                            return Err(
                                fail(
                                    "expected `@tr \"…\"` or `@tr from \"…\" -> \"…\"`",
                                ),
                            );
                        }
                    };
                    module.body.push(IrItem::Tr { source, text });
                }
                other => return Err(fail(&format!("unknown directive @{other}"))),
            }
            continue;
        }
        let toks = tokenize(line).map_err(|e| fail(&e))?;
        match toks.first() {
            Some(Tok::Word(word)) if word.starts_with("0x") && word.ends_with(':') => {}
            _ => return Err(fail("expected an offset token like `0x000000:`")),
        }
        let opcode = parse_u16(
                match toks.get(1) {
                    Some(Tok::Word(word)) => word,
                    _ => return Err(fail("expected an opcode token")),
                },
            )
            .map_err(|e| fail(&e))?;
        if matches!(toks.get(2), Some(Tok::Word(word)) if word == ".bytes") {
            let bytes = parse_hex_bytes(&toks[3..]).map_err(|e| fail(&e))?;
            module.body.push(IrItem::RawBytes(bytes));
            continue;
        }
        let args = parse_args(opcode, &toks[2..], module.version).map_err(|e| fail(&e))?;
        module.body.push(IrItem::Insn { opcode, args });
    }
    if !saw_magic {
        return Err("missing @magic directive".to_owned());
    }
    if !saw_version {
        return Err("missing `# majiro-ir N` version header".to_owned());
    }
    Ok(module)
}
fn parse_target(token: &str) -> Result<Target, String> {
    if let Some(label) = token.strip_prefix(':') {
        Ok(Target::Label(label.to_owned()))
    } else if let Some(offset) = token.strip_prefix('@') {
        Ok(Target::Absolute(parse_u32(offset)?))
    } else {
        Err(format!("expected `:label` or `@0xOFFSET`, got {token:?}"))
    }
}

