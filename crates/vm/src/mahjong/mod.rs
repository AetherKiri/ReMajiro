//! Majiro ships an edition-specific integer rules module for its mahjong minigame.
//! Script state is marshalled into an isolated image. The module can access only
//! its own data, a scratch stack and the Majiro services listed for its revision.
mod cpu;
mod editions;
mod image;

use crate::{
    exec::Vm,
    value::{Scope, Value, ValueData},
};
use cpu::Cpu;
pub(crate) use editions::CALLS;
use iced_x86::{Decoder, DecoderOptions, Instruction};
use image::{Edition, Memory, Result, Service, SCRATCH};
use std::{collections::HashMap, path::PathBuf, rc::Rc};
use web_time::Instant;

#[derive(Default)]
pub(crate) struct Rules {
    path: Option<PathBuf>,
    program: Option<Program>,
    active: Option<Turn>,
}

struct Program {
    memory: Memory,
    edition: &'static Edition,
    instructions: HashMap<u32, Instruction>,
}

struct Variable {
    scope: Scope,
    key: u32,
    slot: u32,
    cells: Option<(u32, usize)>,
}

struct Turn {
    owner: u32,
    script: Option<usize>,
    opcode_ip: usize,
    hash: u32,
    cpu: Cpu,
    variables: Vec<Variable>,
    next_slot: u32,
    result: Option<i32>,
    steps: usize,
    rng: u32,
}

pub(crate) enum Status {
    Done(i32),
    Yield,
    NoEdition,
}

const ARGUMENTS: u32 = SCRATCH + 256;
const ARENA: u32 = SCRATCH + 1024;

impl Rules {
    pub fn cancel_turn(&mut self) {
        self.active = None;
        if let Some(program) = &mut self.program {
            program.memory.finish_turn(false);
        }
    }

    pub fn install(&mut self, path: PathBuf) {
        *self = Self {
            path: Some(path),
            ..Default::default()
        };
    }

    pub fn invoke(
        &mut self,
        vm: &mut Vm,
        hash: u32,
        values: &[Value],
        difficulty: i32,
        opcode_ip: usize,
    ) -> Result<Status> {
        if self.program.is_none() {
            let Some(path) = self.path.as_deref() else {
                return Ok(Status::NoEdition);
            };
            let (memory, edition) = match Memory::open(path) {
                Ok(v) => v,
                Err(e) if e == "unrecognized Majiro tile-rule revision" => {
                    self.path = None;
                    return Ok(Status::NoEdition);
                }
                Err(e) => return Err(e),
            };
            self.program = Some(Program {
                memory,
                edition,
                instructions: HashMap::new(),
            });
        }
        let owner = vm.active_function_id;
        let script = vm.current_script_idx();
        if let Some(turn) = &self.active {
            if turn.owner != owner {
                // Other script threads wait only while the caller is still suspended
                // at this syscall. A scene change can retire it or enter its finalizer.
                let frame = vm
                    .find_ctx_by_function_id(turn.owner)
                    .and_then(|idx| vm.suspended_ctxs[idx].as_ref())
                    .and_then(|ctx| ctx.frames.last());
                if frame.is_some_and(|f| {
                    Some(f.script_idx) == turn.script && f.cursor.ip == turn.opcode_ip
                }) {
                    return Ok(Status::Yield);
                }
                self.cancel_turn();
            } else if (turn.script, turn.opcode_ip, turn.hash) != (script, opcode_ip, hash) {
                self.cancel_turn();
            }
        }
        let program = self.program.as_mut().unwrap();
        if self.active.is_none() {
            let index = CALLS
                .binary_search(&hash)
                .map_err(|_| "unknown tile rule")?;
            if values.len() > 16 {
                return Err("too many tile rule arguments".into());
            }
            program.memory.write(SCRATCH, &[0; 512])?;
            for (n, value) in values.iter().rev().enumerate() {
                program
                    .memory
                    .put(ARGUMENTS + 12 - 16 * n as u32, value.bits)?;
            }
            let cpu = Cpu::start(program.edition.entries[index], &mut program.memory)?;
            self.active = Some(Turn {
                owner,
                script,
                opcode_ip,
                hash,
                cpu,
                variables: Vec::new(),
                next_slot: ARENA,
                result: None,
                steps: 0,
                rng: vm.rng_state,
            });
        }
        let turn = self.active.as_mut().unwrap();
        let started = Instant::now();
        loop {
            if turn.cpu.pc == u32::MAX {
                let result = turn.result.ok_or("tile rule returned without a result")?;
                turn.commit(vm, &program.memory)?;
                vm.rng_state = turn.rng;
                program.memory.finish_turn(true);
                self.active = None;
                return Ok(Status::Done(result));
            }
            if turn.steps >= 64_000_000 {
                return Err("tile rule exceeded its instruction budget".into());
            }
            if turn.steps % 256 == 0 && started.elapsed().as_micros() >= 1800 {
                return Ok(Status::Yield);
            }
            turn.steps += 1;
            if let Ok(index) = program
                .edition
                .services
                .binary_search_by_key(&turn.cpu.pc, |&(p, _)| p)
            {
                turn.service(program.edition.services[index].1, vm, program, difficulty)?;
            } else {
                let pc = turn.cpu.pc;
                let instruction = if let Some(i) = program.instructions.get(&pc) {
                    *i
                } else {
                    let spans = program.edition.spans;
                    let n = spans.partition_point(|&(lo, _)| lo <= pc);
                    let &(_, end) = n
                        .checked_sub(1)
                        .and_then(|n| spans.get(n))
                        .filter(|&&(_, hi)| pc < hi)
                        .ok_or_else(|| format!("unrecognized tile rule branch at {pc:#x}"))?;
                    let data = program.memory.read(pc, (end - pc).min(15) as usize)?;
                    let i =
                        Decoder::with_ip(32, data, u64::from(pc), DecoderOptions::NONE).decode();
                    if i.is_invalid() {
                        return Err(format!("invalid tile rule at {pc:#x}"));
                    }
                    program.instructions.insert(pc, i);
                    i
                };
                turn.cpu.step(&instruction, &mut program.memory)?;
            }
        }
    }
}

impl Turn {
    fn variable(&mut self, vm: &Vm, mem: &mut Memory, descriptor: u32) -> Result<u32> {
        let key = mem.word(descriptor)?;
        let scope = if mem.word(descriptor + 8)? != 0 {
            Scope::Local
        } else {
            Scope::Global
        };
        if let Some(binding) = self
            .variables
            .iter()
            .find(|v| v.scope == scope && v.key == key)
        {
            return Ok(binding.slot);
        }
        let Some(value) = vm.read_var(scope, key, usize::MAX) else {
            return Ok(0);
        };
        let slot = self.next_slot;
        let mut cells = None;
        let mut length = 16;
        if let Some(ValueData::IntArray { cells: items, .. }) = value.data.as_deref() {
            if items.len() > 1024 {
                return Err("invalid Majiro tile array dimension".into());
            }
            let data = slot + 16;
            length += 20 + 4 * items.len() as u32;
            mem.put(slot + 12, data)?;
            mem.put(data + 12, items.len() as u32)?;
            mem.put(data + 16, 1)?;
            for (i, item) in items.iter().enumerate() {
                mem.put(data + 20 + i as u32 * 4, item.bits)?;
            }
            cells = Some((data + 20, items.len()));
        } else if value.as_int().is_some() {
            mem.put(slot + 12, value.bits)?;
        } else {
            return Ok(0);
        }
        self.next_slot = slot
            .checked_add(length)
            .filter(|n| *n < SCRATCH + image::SCRATCH_SIZE as u32 / 2)
            .ok_or("tile variable space full")?;
        self.variables.push(Variable {
            scope,
            key,
            slot,
            cells,
        });
        Ok(slot)
    }
    fn commit(&self, vm: &mut Vm, mem: &Memory) -> Result<()> {
        for b in &self.variables {
            let Some(mut value) = vm.read_var(b.scope, b.key, usize::MAX) else {
                continue;
            };
            if let Some((addr, len)) = b.cells {
                let Some(rc) = value.data.as_mut() else {
                    continue;
                };
                let Some(ValueData::IntArray { cells, .. }) = Some(rc.as_ref()) else {
                    continue;
                };
                let raw = mem.read(addr, len * 4)?;
                if cells.len() != len
                    || cells
                        .iter()
                        .zip(raw.chunks_exact(4))
                        .all(|(v, b)| v.bits.to_le_bytes() == b)
                {
                    continue;
                }
                let ValueData::IntArray { cells, .. } = Rc::make_mut(rc) else {
                    continue;
                };
                for (cell, word) in cells.iter_mut().zip(raw.chunks_exact(4)) {
                    *cell = Value::int(i32::from_le_bytes(word.try_into().unwrap()));
                }
            } else {
                let next = mem.word(b.slot + 12)?;
                if next == value.bits {
                    continue;
                }
                value = Value::int(next as i32);
            }
            vm.write_var(b.scope, b.key, usize::MAX, value);
        }
        Ok(())
    }
    fn service(&mut self, s: Service, vm: &Vm, p: &mut Program, difficulty: i32) -> Result<()> {
        let m = &mut p.memory;
        let value = match s {
            Service::Arguments => ARGUMENTS,
            Service::Result => {
                let r = self.cpu.arg(m, 0)?;
                self.result = Some(r as i32);
                r
            }
            Service::Hash => {
                let addr = self.cpu.arg(m, 0)?;
                let bytes = m.read(addr, 128)?;
                let end = bytes
                    .iter()
                    .position(|&b| b == 0)
                    .ok_or("unterminated tile variable name")?;
                crate::formats_crc32(&bytes[..end])
            }
            Service::Variable => self.variable(vm, m, self.cpu.arg(m, 0)?)?,
            Service::Copy | Service::Fill => {
                let dst = self.cpu.arg(m, 0)?;
                let src = self.cpu.arg(m, 1)?;
                let len = self.cpu.arg(m, 2)? as usize;
                if len > 0x20000 {
                    return Err("invalid tile buffer size".into());
                }
                let bytes = if matches!(s, Service::Fill) {
                    vec![src as u8; len]
                } else {
                    m.read(src, len)?.to_vec()
                };
                m.write(dst, &bytes)?;
                dst
            }
            Service::Difficulty => difficulty.clamp(0, 4) as u32,
            Service::Random => {
                super::exec::handlers::inner_strmath::msvc_rand(&mut self.rng) as u32
            }
            Service::Cookie => {
                if self.cpu.ecx() != m.word(p.edition.cookie)? {
                    return Err("invalid tile stack cookie".into());
                }
                self.cpu.ret(m)?;
                return Ok(());
            }
            Service::MissingVariable => 0,
            Service::InvalidRule => return Err("Majiro rejected the supplied tile hand".into()),
        };
        self.cpu.eax(value);
        self.cpu.ret(m)
    }
}

#[cfg(test)]
mod tests;
