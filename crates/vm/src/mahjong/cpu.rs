//! The tile algorithms operate on integers, byte strings and, in later editions, four-lane
//! tile counters. They have no operating-system interface.
use super::image::{Memory, Result, SCRATCH, SCRATCH_SIZE};
use iced_x86::{Instruction, Mnemonic as M, OpKind, Register as R};

#[derive(Default)]
struct Flags {
    z: bool,
    s: bool,
    c: bool,
    o: bool,
}

#[derive(Default)]
pub(super) struct Cpu {
    regs: [u32; 8],
    lanes: [u128; 8],
    flags: Flags,
    pub pc: u32,
}

#[inline]
fn mask(bits: u32) -> u32 {
    u32::MAX >> (32 - bits)
}
fn signed(n: u32, bits: u32) -> i64 {
    ((n << (32 - bits)) as i32 >> (32 - bits)) as i64
}

impl Cpu {
    pub fn start(pc: u32, mem: &mut Memory) -> Result<Self> {
        let mut s = Self {
            pc,
            ..Self::default()
        };
        s.regs[4] = SCRATCH + SCRATCH_SIZE as u32;
        s.push(mem, u32::MAX)?;
        Ok(s)
    }
    pub fn eax(&mut self, n: u32) {
        self.regs[0] = n;
    }
    pub fn ecx(&self) -> u32 {
        self.regs[1]
    }
    pub fn arg(&self, m: &Memory, i: u32) -> Result<u32> {
        m.word(self.regs[4].wrapping_add(4 + i * 4))
    }
    pub fn ret(&mut self, m: &Memory) -> Result<()> {
        self.pc = self.pop(m)?;
        Ok(())
    }
    fn push(&mut self, m: &mut Memory, v: u32) -> Result<()> {
        self.regs[4] = self.regs[4]
            .checked_sub(4)
            .filter(|p| *p >= SCRATCH + SCRATCH_SIZE as u32 / 2)
            .ok_or("tile stack overflow")?;
        m.put(self.regs[4], v)
    }
    fn pop(&mut self, m: &Memory) -> Result<u32> {
        let n = m.word(self.regs[4])?;
        self.regs[4] = self.regs[4].wrapping_add(4);
        Ok(n)
    }
    fn register(&self, r: R) -> Result<u128> {
        if r == R::None {
            return Ok(0);
        }
        if (R::XMM0..=R::XMM7).contains(&r) {
            return Ok(self.lanes[r as usize - R::XMM0 as usize]);
        }
        let (i, shift, bits) = reg_parts(r)?;
        Ok(u128::from((self.regs[i] >> shift) & mask(bits)))
    }
    fn put_register(&mut self, r: R, v: u128) -> Result<()> {
        if (R::XMM0..=R::XMM7).contains(&r) {
            self.lanes[r as usize - R::XMM0 as usize] = v;
            return Ok(());
        }
        let (i, shift, bits) = reg_parts(r)?;
        self.regs[i] =
            (self.regs[i] & !(mask(bits) << shift)) | (((v as u32) & mask(bits)) << shift);
        Ok(())
    }
    fn address(&self, i: &Instruction) -> Result<u32> {
        Ok((self.register(i.memory_base())? as u32)
            .wrapping_add(
                (self.register(i.memory_index())? as u32).wrapping_mul(i.memory_index_scale()),
            )
            .wrapping_add(i.memory_displacement32()))
    }
    fn value(&self, i: &Instruction, op: u32, m: &Memory) -> Result<u128> {
        match i.op_kind(op) {
            OpKind::Register => self.register(i.op_register(op)),
            OpKind::Memory => {
                let n = i.memory_size().size();
                if n == 0 || n > 16 {
                    return Err("unexpected tile operand width".into());
                }
                let mut buf = [0; 16];
                buf[..n].copy_from_slice(m.read(self.address(i)?, n)?);
                Ok(u128::from_le_bytes(buf))
            }
            OpKind::NearBranch32 => Ok(i.near_branch32().into()),
            OpKind::Immediate8
            | OpKind::Immediate16
            | OpKind::Immediate32
            | OpKind::Immediate8to16
            | OpKind::Immediate8to32 => Ok(u128::from(i.immediate(op) as u32)),
            kind => Err(format!("unexpected tile operand {kind:?}")),
        }
    }
    fn store(&mut self, i: &Instruction, op: u32, v: u128, m: &mut Memory) -> Result<()> {
        match i.op_kind(op) {
            OpKind::Register => self.put_register(i.op_register(op), v),
            OpKind::Memory => {
                let n = i.memory_size().size();
                m.write(
                    self.address(i)?,
                    v.to_le_bytes().get(..n).ok_or("invalid tile store width")?,
                )
            }
            _ => Err("invalid tile destination".into()),
        }
    }
    fn zn(&mut self, v: u32, bits: u32) {
        self.flags.z = v & mask(bits) == 0;
        self.flags.s = v & (1 << (bits - 1)) != 0;
    }
    fn arithmetic(&mut self, op: M, a: u32, b: u32, bits: u32) -> u32 {
        let limit = mask(bits);
        let a = a & limit;
        let b = b & limit;
        let borrow = u64::from(op == M::Sbb && self.flags.c);
        let sub = matches!(op, M::Cmp | M::Sub | M::Sbb | M::Neg | M::Dec);
        let wide = if sub {
            u64::from(a).wrapping_sub(u64::from(b) + borrow)
        } else {
            u64::from(a) + u64::from(b)
        };
        let v = wide as u32 & limit;
        self.zn(v, bits);
        if !matches!(op, M::Dec | M::Inc) {
            self.flags.c = if sub {
                u64::from(a) < u64::from(b) + borrow
            } else {
                wide > u64::from(limit)
            };
        }
        let diff = if sub { a ^ b } else { !(a ^ b) };
        self.flags.o = diff & (a ^ v) & (1 << (bits - 1)) != 0;
        v
    }
    fn condition(&self, op: M) -> Option<bool> {
        let f = &self.flags;
        Some(match op {
            M::Je | M::Sete | M::Cmove => f.z,
            M::Jne | M::Setne | M::Cmovne => !f.z,
            M::Jb | M::Setb | M::Cmovb => f.c,
            M::Jae | M::Setae | M::Cmovae => !f.c,
            M::Ja | M::Seta | M::Cmova => !f.c && !f.z,
            M::Jbe | M::Setbe | M::Cmovbe => f.c || f.z,
            M::Jl | M::Setl | M::Cmovl => f.s != f.o,
            M::Jge | M::Setge | M::Cmovge => f.s == f.o,
            M::Jle | M::Setle | M::Cmovle => f.z || f.s != f.o,
            M::Jg | M::Setg | M::Cmovg => !f.z && f.s == f.o,
            M::Js | M::Sets | M::Cmovs => f.s,
            M::Jns | M::Setns | M::Cmovns => !f.s,
            _ => return None,
        })
    }
    pub fn step(&mut self, i: &Instruction, m: &mut Memory) -> Result<()> {
        let op = i.mnemonic();
        self.pc = i.next_ip32();
        if let Some(yes) = self.condition(op) {
            if i.op0_kind() == OpKind::NearBranch32 {
                if yes {
                    self.pc = i.near_branch32();
                }
            } else if i.op_count() == 2 {
                if yes {
                    self.store(i, 0, self.value(i, 1, m)?, m)?;
                }
            } else {
                self.store(i, 0, yes as u128, m)?;
            }
            return Ok(());
        }
        if matches!(op, M::Movsb | M::Stosd | M::Cmpsb | M::Cmpsd | M::Scasb)
            || (op == M::Movsd
                && i.op0_kind() != OpKind::Register
                && i.op0_kind() != OpKind::Memory)
        {
            return self.string_op(i, m);
        }
        let word = |s: &Self, n| s.value(i, n, m).map(|v| v as u32);
        match op {
            M::Nop => {}
            M::Call => {
                let target = word(self, 0)?;
                self.push(m, self.pc)?;
                self.pc = target;
            }
            M::Ret => {
                self.ret(m)?;
                if i.op_count() > 0 {
                    self.regs[4] = self.regs[4].wrapping_add(i.immediate16() as u32);
                }
            }
            M::Jmp => self.pc = word(self, 0)?,
            M::Push => self.push(m, word(self, 0)?)?,
            M::Pop => {
                let v = self.pop(m)?;
                self.store(i, 0, v.into(), m)?;
            }
            M::Lea => self.store(i, 0, self.address(i)?.into(), m)?,
            M::Mov | M::Movdqa | M::Movdqu | M::Movd | M::Movq | M::Movsd | M::Movzx | M::Movsx => {
                let mut v = self.value(i, 1, m)?;
                if op == M::Movsx {
                    v = signed(v as u32, operand_bits(i, 1)?) as u32 as u128;
                }
                if op == M::Movd {
                    v &= u32::MAX as u128;
                }
                if matches!(op, M::Movq | M::Movsd) {
                    v &= u64::MAX as u128;
                    if op == M::Movsd
                        && i.op0_kind() == OpKind::Register
                        && i.op1_kind() == OpKind::Register
                    {
                        v |= self.value(i, 0, m)? & !(u64::MAX as u128);
                    }
                }
                self.store(i, 0, v, m)?;
            }
            M::Xorps | M::Paddd | M::Pmulld => {
                let a = self.value(i, 0, m)?;
                let b = self.value(i, 1, m)?;
                let mut v = a ^ b;
                if op != M::Xorps {
                    v = 0;
                    for n in [0, 32, 64, 96] {
                        let (x, y) = ((a >> n) as u32, (b >> n) as u32);
                        let lane = if op == M::Paddd {
                            x.wrapping_add(y)
                        } else {
                            x.wrapping_mul(y)
                        };
                        v |= u128::from(lane) << n;
                    }
                }
                self.store(i, 0, v, m)?;
            }
            M::Cdq => self.regs[2] = ((self.regs[0] as i32) >> 31) as u32,
            M::Idiv | M::Div => {
                let dividend = (u64::from(self.regs[2]) << 32) | u64::from(self.regs[0]);
                let b = word(self, 0)?;
                let (q, r) = if op == M::Idiv {
                    let b = i64::from(b as i32);
                    let a = dividend as i64;
                    let q = a
                        .checked_div(b)
                        .and_then(|q| i32::try_from(q).ok())
                        .ok_or("tile division overflow")?;
                    (q as u32, (a % b) as u32)
                } else {
                    let b = u64::from(b);
                    let q = dividend
                        .checked_div(b)
                        .and_then(|q| u32::try_from(q).ok())
                        .ok_or("tile division overflow")?;
                    (q, (dividend % b) as u32)
                };
                self.regs[0] = q;
                self.regs[2] = r;
            }
            M::Mul | M::Imul => {
                let count = i.op_count();
                let a = if count == 1 {
                    self.regs[0]
                } else {
                    word(self, count - 2)?
                };
                let b = word(self, count - 1)?;
                let wide = if op == M::Imul {
                    (i64::from(a as i32) * i64::from(b as i32)) as u64
                } else {
                    u64::from(a) * u64::from(b)
                };
                self.flags.c = if op == M::Imul {
                    wide as i64 != i64::from(wide as i32)
                } else {
                    wide >> 32 != 0
                };
                self.flags.o = self.flags.c;
                if count == 1 {
                    self.regs[2] = (wide >> 32) as u32;
                    self.regs[0] = wide as u32;
                } else {
                    self.store(i, 0, wide.into(), m)?;
                }
            }
            M::Not => self.store(i, 0, (!word(self, 0)?).into(), m)?,
            M::Inc | M::Dec | M::Neg | M::Sub | M::Add | M::Sbb | M::Cmp => {
                let bits = operand_bits(i, 0)?;
                let a = word(self, 0)?;
                let (a, b) = match op {
                    M::Neg => (0, a),
                    M::Inc | M::Dec => (a, 1),
                    _ => (a, word(self, 1)?),
                };
                let v = self.arithmetic(op, a, b, bits);
                if op != M::Cmp {
                    self.store(i, 0, v.into(), m)?;
                }
            }
            M::And | M::Or | M::Xor | M::Test => {
                let a = word(self, 0)?;
                let b = word(self, 1)?;
                let v = match op {
                    M::Or => a | b,
                    M::Xor => a ^ b,
                    _ => a & b,
                };
                self.zn(v, operand_bits(i, 0)?);
                self.flags.c = false;
                self.flags.o = false;
                if op != M::Test {
                    self.store(i, 0, v.into(), m)?;
                }
            }
            M::Shl | M::Shr | M::Sar => {
                let bits = operand_bits(i, 0)?;
                let a = word(self, 0)? & mask(bits);
                let n = word(self, 1)? & 31;
                if n != 0 {
                    let v = match op {
                        M::Shl => a << n,
                        M::Shr => a >> n,
                        _ => (signed(a, bits) >> n) as u32,
                    };
                    self.flags.c = if op == M::Shl {
                        n <= bits && a & (1 << (bits - n)) != 0
                    } else {
                        a & (1 << (n - 1)) != 0
                    };
                    self.flags.o = match op {
                        M::Shl => (v & (1 << (bits - 1)) != 0) != self.flags.c,
                        M::Shr => a & (1 << (bits - 1)) != 0,
                        _ => false,
                    };
                    self.zn(v, bits);
                    self.store(i, 0, v.into(), m)?;
                }
            }
            _ => {
                return Err(format!(
                    "unexpected tile instruction {op:?} at {:#x}",
                    i.ip()
                ))
            }
        }
        Ok(())
    }
    fn string_op(&mut self, i: &Instruction, m: &mut Memory) -> Result<()> {
        let op = i.mnemonic();
        let n = if matches!(op, M::Movsb | M::Cmpsb | M::Scasb) {
            1
        } else {
            4
        };
        let repeat = i.has_rep_prefix() || i.has_repne_prefix();
        let count = if repeat { self.regs[1] } else { 1 };
        for iteration in 0..count {
            if iteration == 65536 {
                return Err("tile string operation exceeded its buffer".into());
            }
            let src = self.regs[6];
            let dst = self.regs[7];
            let lhs = if matches!(op, M::Stosd | M::Scasb) {
                self.regs[0]
            } else if n == 1 {
                u32::from(m.read(src, 1)?[0])
            } else {
                m.word(src)?
            };
            match op {
                M::Cmpsb | M::Cmpsd | M::Scasb => {
                    let rhs = if n == 1 {
                        u32::from(m.read(dst, 1)?[0])
                    } else {
                        m.word(dst)?
                    };
                    self.arithmetic(M::Cmp, lhs, rhs, 8 * n);
                }
                _ => m.write(dst, &lhs.to_le_bytes()[..n as usize])?,
            }
            if !matches!(op, M::Stosd | M::Scasb) {
                self.regs[6] = src.wrapping_add(n);
            }
            self.regs[7] = dst.wrapping_add(n);
            if repeat {
                self.regs[1] -= 1;
                if matches!(op, M::Cmpsb | M::Cmpsd | M::Scasb)
                    && self.flags.z == i.has_repne_prefix()
                {
                    break;
                }
            }
        }
        Ok(())
    }
}
fn operand_bits(i: &Instruction, op: u32) -> Result<u32> {
    let bytes = if i.op_kind(op) == OpKind::Register {
        i.op_register(op).size()
    } else {
        i.memory_size().size()
    };
    match bytes {
        1 | 2 | 4 => Ok(8 * bytes as u32),
        _ => Err("invalid tile integer width".into()),
    }
}
fn reg_parts(r: R) -> Result<(usize, u32, u32)> {
    for (lo, hi, shift, bits) in [
        (R::EAX, R::EDI, 0, 32),
        (R::AX, R::DI, 0, 16),
        (R::AL, R::BL, 0, 8),
        (R::AH, R::BH, 8, 8),
    ] {
        if (lo..=hi).contains(&r) {
            return Ok((r as usize - lo as usize, shift, bits));
        }
    }
    Err(format!("unexpected tile register {r:?}"))
}
