use crate::audio::format::loop_range;
use crate::compiler::bytecode::*;
use crate::config::{
    DEFAULT_SFX_SPEED, FONT_CHAR_COUNT, FONT_CHAR_HEIGHT, FONT_CHAR_SIZE, FONT_CHAR_WIDTH,
    FONT_FIRST_CHAR, FONT_REGION_START, MAP_HEIGHT, MAP_REGION_START, MAP_WIDTH, MAX_SONG_COUNT,
    MEMORY_SIZE, PROGRAM_REGION_END, SCREEN_BUTTONS, SCREEN_HEIGHT, SCREEN_PALT,
    SCREEN_PREV_BUTTONS, SCREEN_REGION_SIZE, SCREEN_REGION_START, SCREEN_STRIDE, SCREEN_WIDTH,
    SFX_FRAME_INACTIVE, SFX_FRAME_TABLE_SIZE, SFX_FRAME_TABLE_START, SFX_LOOP_OFF,
    SFX_LOOP_START_TABLE_SIZE, SFX_LOOP_START_TABLE_START, SFX_REGION_START, SFX_SPEED_TABLE_SIZE,
    SFX_SPEED_TABLE_START, SPRITE_COUNT, SPRITE_REGION_START, SPRITE_SIZE,
};
use crate::filesystem;
use crate::render::font::FONT_DATA;

const STACK_LIMIT: usize = 256;
const CALL_STACK_LIMIT: usize = 64;
const CYCLE_LIMIT: u32 = 1_000_000;
const FP_SCALE: f32 = FP_ONE as f32;

#[derive(Debug)]
pub enum VmError {
    StackOverflow,
    StackUnderflow,
    DivisionByZero,
    OutOfBounds(String),
    NoEntryPoint,
    CallStackOverflow,
    CallStackUnderflow,
    FrameOverflow,
    UnknownOpcode(u8),
    CycleLimit,
}

impl std::fmt::Display for VmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::StackOverflow => write!(f, "stack overflow"),
            Self::StackUnderflow => write!(f, "stack underflow"),
            Self::DivisionByZero => write!(f, "division by zero"),
            Self::OutOfBounds(msg) => write!(f, "out of bounds: {msg}"),
            Self::NoEntryPoint => write!(f, "no main() function"),
            Self::CallStackOverflow => write!(f, "call stack overflow"),
            Self::CallStackUnderflow => write!(f, "call stack underflow"),
            Self::FrameOverflow => write!(f, "call frame stack overflow"),
            Self::UnknownOpcode(op) => write!(f, "unknown opcode 0x{op:02X}"),
            Self::CycleLimit => write!(f, "cycle limit exceeded"),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum VmResult {
    Continue,
    Flip,
    Halted,
}

struct CallFrame {
    return_pc: usize,
    frame_base: usize,
    func_idx: usize,
}

struct FuncEntry {
    code_offset: usize,
    n_locals: u16,
    frame_bytes: u16,
}

#[derive(Clone, Copy)]
struct SfxPlayback {
    phase: f64,
    last_time: f64,
    finished: bool,
}

pub struct Vm {
    code: Vec<u8>,
    pc: usize,
    stack: Vec<i16>,
    call_stack: Vec<CallFrame>,
    pub memory: [u8; MEMORY_SIZE],
    string_pool: Vec<String>,
    functions: Vec<FuncEntry>,
    globals_size: usize,
    save_location: Option<filesystem::SaveLocation>,
    frame_base: usize,
    func_idx: usize,
    pub halted: bool,
    pub trace_output: Vec<String>,
    pub sfx_queue: Vec<(i16, i16)>,
    sfx_playbacks: [Option<SfxPlayback>; MAX_SONG_COUNT],
    start_time: f64,
    pub current_time: f64,
    rng_state: u32,
}

impl Vm {
    pub fn new(bc: &Bytecode, time: f64) -> Result<Self, VmError> {
        let entry = bc.entry_point.ok_or(VmError::NoEntryPoint)?;

        let functions: Vec<FuncEntry> = bc
            .functions
            .iter()
            .map(|f| FuncEntry {
                code_offset: f.code_offset,
                n_locals: f.n_locals,
                frame_bytes: f.frame_bytes,
            })
            .collect();

        // Find main's function entry to set up its frame
        let main_idx = bc
            .functions
            .iter()
            .position(|f| f.code_offset == entry)
            .ok_or(VmError::NoEntryPoint)?;

        let frame_base = bc.globals_size as usize;
        let frame_size =
            functions[main_idx].n_locals as usize * 2 + functions[main_idx].frame_bytes as usize;
        if frame_base + frame_size > PROGRAM_REGION_END {
            return Err(VmError::FrameOverflow);
        }

        let mut vm = Self {
            code: bc.code.clone(),
            pc: entry,
            stack: Vec::with_capacity(STACK_LIMIT),
            call_stack: Vec::with_capacity(CALL_STACK_LIMIT),
            memory: [0; MEMORY_SIZE],
            string_pool: bc.string_pool.clone(),
            functions,
            globals_size: bc.globals_size as usize,
            save_location: None,
            frame_base,
            func_idx: main_idx,
            halted: false,
            trace_output: Vec::new(),
            sfx_queue: Vec::new(),
            sfx_playbacks: [None; MAX_SONG_COUNT],
            start_time: time,
            current_time: time,
            rng_state: (time * 1_000_000.0) as u32 | 1,
        };

        vm.memory[SCREEN_PALT] = 1;
        vm.memory[FONT_REGION_START..FONT_REGION_START + FONT_DATA.len()]
            .copy_from_slice(&FONT_DATA);

        // Push initial call frame for main (return_pc = usize::MAX means halt on return)
        vm.call_stack.push(CallFrame {
            return_pc: usize::MAX,
            frame_base,
            func_idx: main_idx,
        });
        let end = frame_base + frame_size;
        vm.memory[frame_base..end].fill(0);
        vm.memory[SFX_FRAME_TABLE_START..SFX_FRAME_TABLE_START + SFX_FRAME_TABLE_SIZE]
            .fill(SFX_FRAME_INACTIVE);
        vm.memory[SFX_SPEED_TABLE_START..SFX_SPEED_TABLE_START + SFX_SPEED_TABLE_SIZE]
            .fill(DEFAULT_SFX_SPEED);
        vm.memory
            [SFX_LOOP_START_TABLE_START..SFX_LOOP_START_TABLE_START + SFX_LOOP_START_TABLE_SIZE]
            .fill(SFX_LOOP_OFF);

        Ok(vm)
    }

    pub fn set_save_location(&mut self, location: Option<filesystem::SaveLocation>) {
        self.save_location = location;
    }

    pub fn save_state(&self) -> bool {
        match self.save_location.as_ref() {
            Some(location) => {
                filesystem::write_save_file(location, &self.memory[..self.globals_size]).is_ok()
            }
            None => false,
        }
    }

    pub fn load_state(&mut self) -> bool {
        let Some(location) = self.save_location.as_ref() else {
            return false;
        };
        match filesystem::read_save_file(location) {
            Ok(data) if data.len() == self.globals_size => {
                self.memory[..self.globals_size].copy_from_slice(&data);
                true
            }
            _ => false,
        }
    }

    fn sfx_play(&mut self, n: i16, frame: i16) {
        if n < 0 {
            self.sfx_playbacks.fill(None);
            self.memory[SFX_FRAME_TABLE_START..SFX_FRAME_TABLE_START + SFX_FRAME_TABLE_SIZE]
                .fill(SFX_FRAME_INACTIVE);
            self.sfx_queue.push((-1, 0));
            return;
        }
        let index = n as usize;
        if index >= MAX_SONG_COUNT {
            return;
        }
        let length = self.memory[SFX_REGION_START + index] as usize;
        if length == 0 {
            return;
        }
        if frame >= 0 {
            let frame = frame as usize % length;
            self.sfx_playbacks[index] = Some(SfxPlayback {
                phase: 0.0,
                last_time: self.current_time,
                finished: false,
            });
            self.memory[SFX_FRAME_TABLE_START + index] = frame as u8;
            self.sfx_queue.push((n, frame as i16));
            return;
        }

        let Some(mut playback) = self.sfx_playbacks[index] else {
            self.sfx_playbacks[index] = Some(SfxPlayback {
                phase: 0.0,
                last_time: self.current_time,
                finished: false,
            });
            self.memory[SFX_FRAME_TABLE_START + index] = 0;
            self.sfx_queue.push((n, 0));
            return;
        };
        if playback.finished {
            return;
        }

        let elapsed = (self.current_time - playback.last_time).max(0.0);
        playback.last_time = self.current_time;
        let speed = self.memory[SFX_SPEED_TABLE_START + index];
        let speed = if speed == 0 { DEFAULT_SFX_SPEED } else { speed };
        playback.phase += elapsed * speed as f64;
        let loop_range = loop_range(self.memory[SFX_LOOP_START_TABLE_START + index], length);
        while playback.phase >= 1.0 {
            playback.phase -= 1.0;
            let current = self.memory[SFX_FRAME_TABLE_START + index] as usize;
            let next = current + 1;
            if let Some((start, end)) = loop_range {
                if current <= end && next > end {
                    self.memory[SFX_FRAME_TABLE_START + index] = start as u8;
                    self.sfx_queue.push((n, start as i16));
                    continue;
                }
            }
            if next >= length {
                playback.finished = true;
                playback.phase = 0.0;
                self.memory[SFX_FRAME_TABLE_START + index] = SFX_FRAME_INACTIVE;
                break;
            }
            self.memory[SFX_FRAME_TABLE_START + index] = next as u8;
            self.sfx_queue.push((n, next as i16));
        }
        self.sfx_playbacks[index] = Some(playback);
    }

    fn push(&mut self, v: i16) -> Result<(), VmError> {
        if self.stack.len() >= STACK_LIMIT {
            return Err(VmError::StackOverflow);
        }
        self.stack.push(v);
        Ok(())
    }

    fn pop(&mut self) -> Result<i16, VmError> {
        self.stack.pop().ok_or(VmError::StackUnderflow)
    }

    fn read_u8(&mut self) -> u8 {
        let v = self.code[self.pc];
        self.pc += 1;
        v
    }

    fn read_i8(&mut self) -> i8 {
        self.read_u8() as i8
    }

    fn read_i16(&mut self) -> i16 {
        let lo = self.code[self.pc];
        let hi = self.code[self.pc + 1];
        self.pc += 2;
        i16::from_le_bytes([lo, hi])
    }

    fn read_u16(&mut self) -> u16 {
        let lo = self.code[self.pc];
        let hi = self.code[self.pc + 1];
        self.pc += 2;
        u16::from_le_bytes([lo, hi])
    }

    /// Number of bytes reserved for value slots in the current frame.
    fn value_area(&self) -> usize {
        self.functions[self.func_idx].n_locals as usize * 2
    }

    /// Total size of the current frame in bytes.
    fn frame_size(&self) -> usize {
        self.value_area() + self.functions[self.func_idx].frame_bytes as usize
    }

    fn slot_addr(&self, slot: u16) -> usize {
        self.frame_base + slot as usize * 2
    }

    fn load_local(&self, slot: u16) -> i16 {
        let addr = self.slot_addr(slot);
        i16::from_le_bytes([self.memory[addr], self.memory[addr + 1]])
    }

    fn store_local(&mut self, slot: u16, val: i16) {
        let addr = self.slot_addr(slot);
        let bytes = val.to_le_bytes();
        self.memory[addr] = bytes[0];
        self.memory[addr + 1] = bytes[1];
    }

    pub fn step(&mut self) -> Result<VmResult, VmError> {
        if self.halted {
            return Ok(VmResult::Halted);
        }

        macro_rules! binop {
            ($op:expr) => {{
                let b = self.pop()?;
                let a = self.pop()?;
                self.push($op(a, b))?;
            }};
        }

        let op = self.read_u8();
        match op {
            OP_PUSH0 => self.push(0)?,
            OP_PUSH1 => self.push(1)?,
            OP_PUSH_I8 => {
                let v = self.read_i8() as i16;
                self.push(v)?;
            }
            OP_PUSH_I16 => {
                let v = self.read_i16();
                self.push(v)?;
            }
            OP_POP => {
                self.pop()?;
            }
            OP_LOAD_LOCAL => {
                let slot = self.read_u16();
                let v = self.load_local(slot);
                self.push(v)?;
            }
            OP_STORE_LOCAL => {
                let slot = self.read_u16();
                let v = self.pop()?;
                self.store_local(slot, v);
            }
            OP_FRAME_ADDR => {
                let offset = self.read_u16() as usize;
                let addr = self.frame_base + self.value_area() + offset;
                self.push(addr as i16)?;
            }
            OP_ADD => binop!(i16::wrapping_add),
            OP_SUB => binop!(i16::wrapping_sub),
            OP_MUL => binop!(i16::wrapping_mul),
            OP_DIV => {
                let b = self.pop()?;
                if b == 0 {
                    return Err(VmError::DivisionByZero);
                }
                let a = self.pop()?;
                self.push(a.wrapping_div(b))?;
            }
            OP_UDIV => {
                let b = self.pop()? as u16;
                if b == 0 {
                    return Err(VmError::DivisionByZero);
                }
                let a = self.pop()? as u16;
                self.push((a / b) as i16)?;
            }
            OP_MOD => {
                let b = self.pop()?;
                if b == 0 {
                    return Err(VmError::DivisionByZero);
                }
                let a = self.pop()?;
                self.push(a.wrapping_rem(b))?;
            }
            OP_UMOD => {
                let b = self.pop()? as u16;
                if b == 0 {
                    return Err(VmError::DivisionByZero);
                }
                let a = self.pop()? as u16;
                self.push((a % b) as i16)?;
            }
            OP_NEG => {
                let a = self.pop()?;
                self.push(a.wrapping_neg())?;
            }
            OP_FMUL => binop!(|a: i16, b| ((a as i32 * b as i32) >> FP_SHIFT) as i16),
            OP_FDIV => {
                let b = self.pop()?;
                if b == 0 {
                    return Err(VmError::DivisionByZero);
                }
                let a = self.pop()?;
                self.push((((a as i32) << FP_SHIFT) / b as i32) as i16)?;
            }
            OP_EQ => binop!(|a: i16, b| if a == b { 1 } else { 0 }),
            OP_NEQ => binop!(|a: i16, b| if a != b { 1 } else { 0 }),
            OP_LT => binop!(|a: i16, b| if a < b { 1 } else { 0 }),
            OP_GT => binop!(|a: i16, b| if a > b { 1 } else { 0 }),
            OP_LEQ => binop!(|a: i16, b| if a <= b { 1 } else { 0 }),
            OP_GEQ => binop!(|a: i16, b| if a >= b { 1 } else { 0 }),
            OP_ULT => binop!(|a: i16, b| if (a as u16) < (b as u16) { 1 } else { 0 }),
            OP_UGT => binop!(|a: i16, b| if (a as u16) > (b as u16) { 1 } else { 0 }),
            OP_ULEQ => binop!(|a: i16, b| if (a as u16) <= (b as u16) { 1 } else { 0 }),
            OP_UGEQ => binop!(|a: i16, b| if (a as u16) >= (b as u16) { 1 } else { 0 }),
            OP_AND => binop!(|a: i16, b| if a != 0 && b != 0 { 1 } else { 0 }),
            OP_OR => binop!(|a: i16, b| if a != 0 || b != 0 { 1 } else { 0 }),
            OP_NOT => {
                let a = self.pop()?;
                self.push(if a == 0 { 1 } else { 0 })?;
            }
            OP_BAND => binop!(|a: i16, b| a & b),
            OP_BOR => binop!(|a: i16, b| a | b),
            OP_BXOR => binop!(|a: i16, b| a ^ b),
            OP_BNOT => {
                let a = self.pop()?;
                self.push(!a)?;
            }
            OP_SHL => binop!(|a: i16, b| a.wrapping_shl(b as u32)),
            OP_SHR => binop!(|a: i16, b| a.wrapping_shr(b as u32)),
            OP_USHR => {
                let b = self.pop()? as u16 as u32;
                let a = self.pop()? as u16;
                self.push(a.wrapping_shr(b) as i16)?;
            }
            OP_LOAD1 => {
                let addr = self.pop()? as u16 as usize;
                if addr >= MEMORY_SIZE {
                    return Err(VmError::OutOfBounds(format!("memory read at {addr}")));
                }
                self.push(self.memory[addr] as i16)?;
            }
            OP_LOAD2 => {
                let addr = self.pop()? as u16 as usize;
                if addr + 1 >= MEMORY_SIZE {
                    return Err(VmError::OutOfBounds(format!("memory read at {addr}")));
                }
                let v = i16::from_le_bytes([self.memory[addr], self.memory[addr + 1]]);
                self.push(v)?;
            }
            OP_STORE1 => {
                let val = self.pop()?;
                let addr = self.pop()? as u16 as usize;
                if addr >= MEMORY_SIZE {
                    return Err(VmError::OutOfBounds(format!("memory write at {addr}")));
                }
                self.memory[addr] = val as u8;
            }
            OP_STORE2 => {
                let val = self.pop()?;
                let addr = self.pop()? as u16 as usize;
                if addr + 1 >= MEMORY_SIZE {
                    return Err(VmError::OutOfBounds(format!("memory write at {addr}")));
                }
                let bytes = val.to_le_bytes();
                self.memory[addr] = bytes[0];
                self.memory[addr + 1] = bytes[1];
            }
            OP_ZERO => {
                let size = self.read_u16() as usize;
                let addr = self.pop()? as u16 as usize;
                let end = addr + size;
                if end > MEMORY_SIZE {
                    return Err(VmError::OutOfBounds(format!("memory write at {addr}")));
                }
                self.memory[addr..end].fill(0);
            }
            OP_JUMP => {
                let target = self.read_u16() as usize;
                self.pc = target;
            }
            OP_JUMP_IF_FALSE => {
                let target = self.read_u16() as usize;
                let cond = self.pop()?;
                if cond == 0 {
                    self.pc = target;
                }
            }
            OP_CALL => {
                let func_idx = self.read_u16() as usize;
                let argc = self.read_u8();
                if func_idx >= self.functions.len() {
                    return Err(VmError::OutOfBounds(format!("function index {func_idx}")));
                }
                if self.call_stack.len() >= CALL_STACK_LIMIT {
                    return Err(VmError::CallStackOverflow);
                }

                let value_area = self.functions[func_idx].n_locals as usize * 2;
                let callee_size = value_area + self.functions[func_idx].frame_bytes as usize;
                let code_offset = self.functions[func_idx].code_offset;
                let new_base = self.frame_base + self.frame_size();

                if new_base + callee_size > PROGRAM_REGION_END {
                    return Err(VmError::FrameOverflow);
                }

                // Zero and allocate the callee frame
                self.memory[new_base..new_base + callee_size].fill(0);

                // Pop args from stack and copy to first N value slots
                for i in (0..argc as usize).rev() {
                    let v = self.pop()?;
                    let addr = new_base + i * 2;
                    let bytes = v.to_le_bytes();
                    self.memory[addr] = bytes[0];
                    self.memory[addr + 1] = bytes[1];
                }

                self.call_stack.push(CallFrame {
                    return_pc: self.pc,
                    frame_base: self.frame_base,
                    func_idx: self.func_idx,
                });

                self.frame_base = new_base;
                self.func_idx = func_idx;
                self.pc = code_offset;
            }
            OP_RET => {
                let frame = self.call_stack.pop().ok_or(VmError::CallStackUnderflow)?;
                if frame.return_pc == usize::MAX {
                    self.halted = true;
                    return Ok(VmResult::Halted);
                }
                self.frame_base = frame.frame_base;
                self.func_idx = frame.func_idx;
                self.pc = frame.return_pc;
            }
            OP_HALT => {
                self.halted = true;
                return Ok(VmResult::Halted);
            }
            // -- Intrinsics --
            OP_PSET => {
                let col = self.pop()?;
                let y = self.pop()?;
                let x = self.pop()?;
                self.fb_pset(x as i32, y as i32, col as u8);
            }
            OP_PGET => {
                let y = self.pop()?;
                let x = self.pop()?;
                let c = self.fb_pget(x as i32, y as i32);
                self.push(c as i16)?;
            }
            OP_CLS => {
                let col = (self.pop()? as u8) & 3;
                let byte = col | (col << 2) | (col << 4) | (col << 6);
                self.memory[SCREEN_REGION_START..SCREEN_REGION_START + SCREEN_REGION_SIZE]
                    .fill(byte);
            }
            OP_LINE => {
                let col = self.pop()?;
                let y1 = self.pop()?;
                let x1 = self.pop()?;
                let y0 = self.pop()?;
                let x0 = self.pop()?;
                self.fb_line(x0 as i32, y0 as i32, x1 as i32, y1 as i32, col as u8);
            }
            OP_RECT => {
                let col = self.pop()?;
                let h = self.pop()?;
                let w = self.pop()?;
                let y = self.pop()?;
                let x = self.pop()?;
                self.fb_rect(x as i32, y as i32, w as i32, h as i32, col as u8);
            }
            OP_CIRC => {
                let col = self.pop()?;
                let r = self.pop()?;
                let y = self.pop()?;
                let x = self.pop()?;
                self.fb_circ(x as i32, y as i32, r as i32, col as u8);
            }
            OP_SPR => {
                let flip_y = self.pop()?;
                let flip_x = self.pop()?;
                let y = self.pop()?;
                let x = self.pop()?;
                let n = self.pop()?;
                self.fb_spr(n as u16, x as i32, y as i32, flip_x != 0, flip_y != 0);
            }
            OP_PALT => {
                let mask = self.pop()?;
                self.memory[SCREEN_PALT] = (mask & 0x0F) as u8;
            }
            OP_PRINTS => {
                let col = self.pop()?;
                let y = self.pop()?;
                let x = self.pop()?;
                let str_idx = self.pop()? as u16 as usize;
                if str_idx < self.string_pool.len() {
                    let s = self.string_pool[str_idx].clone();
                    self.fb_print(&s, x as i32, y as i32, col as u8);
                }
            }
            OP_PRINTI => {
                let col = self.pop()?;
                let y = self.pop()?;
                let x = self.pop()?;
                let val = self.pop()?;
                self.fb_print(&format!("{val}"), x as i32, y as i32, col as u8);
            }
            OP_PRINTU => {
                let col = self.pop()?;
                let y = self.pop()?;
                let x = self.pop()?;
                let val = self.pop()? as u16;
                self.fb_print(&format!("{val}"), x as i32, y as i32, col as u8);
            }
            OP_BTN => {
                let n = self.pop()? as u8;
                let pressed = (self.memory[SCREEN_BUTTONS] >> (n & 7)) & 1;
                self.push(pressed as i16)?;
            }
            OP_BTNP => {
                let n = self.pop()? as u8;
                let bit = n & 7;
                let cur = (self.memory[SCREEN_BUTTONS] >> bit) & 1;
                let prev = (self.memory[SCREEN_PREV_BUTTONS] >> bit) & 1;
                self.push(if cur != 0 && prev == 0 { 1 } else { 0 })?;
            }
            OP_SFX => {
                let frame = self.pop()?;
                let n = self.pop()?;
                self.sfx_play(n, frame);
            }
            OP_PEEK => {
                let addr = self.pop()? as u16 as usize;
                self.push(self.memory[addr] as i16)?;
            }
            OP_POKE => {
                let val = self.pop()?;
                let addr = self.pop()? as u16 as usize;
                self.memory[addr] = val as u8;
            }
            OP_SIN => {
                let x = self.pop()?;
                let rad = (x as f32) / FP_SCALE;
                self.push((rad.sin() * FP_SCALE) as i16)?;
            }
            OP_COS => {
                let x = self.pop()?;
                let rad = (x as f32) / FP_SCALE;
                self.push((rad.cos() * FP_SCALE) as i16)?;
            }
            OP_SQRT => {
                let x = self.pop()?;
                let result = if x <= 0 {
                    0
                } else {
                    ((x as f32 / FP_SCALE).sqrt() * FP_SCALE) as i16
                };
                self.push(result)?;
            }
            OP_ABS => {
                let x = self.pop()?;
                self.push(x.wrapping_abs())?;
            }
            OP_MIN => binop!(i16::min),
            OP_MAX => binop!(i16::max),
            OP_UMIN => binop!(|a: i16, b: i16| if (a as u16) < (b as u16) { a } else { b }),
            OP_UMAX => binop!(|a: i16, b: i16| if (a as u16) > (b as u16) { a } else { b }),
            OP_TRACEI => {
                let val = self.pop()?;
                self.trace_output.push(format!("{val}"));
            }
            OP_TRACEU => {
                let val = self.pop()? as u16;
                self.trace_output.push(format!("{val}"));
            }
            OP_TRACES => {
                let str_idx = self.pop()? as u16 as usize;
                if str_idx < self.string_pool.len() {
                    self.trace_output.push(self.string_pool[str_idx].clone());
                }
            }
            OP_TIME => {
                let secs = (self.current_time - self.start_time) as i16;
                self.push(secs)?;
            }
            OP_RND => {
                let n = self.pop()?;
                if n <= 0 {
                    self.push(0)?;
                } else {
                    // xorshift32
                    self.rng_state ^= self.rng_state << 13;
                    self.rng_state ^= self.rng_state >> 17;
                    self.rng_state ^= self.rng_state << 5;
                    self.push((self.rng_state % n as u32) as i16)?;
                }
            }
            OP_RNDU => {
                let n = self.pop()? as u16;
                if n == 0 {
                    self.push(0)?;
                } else {
                    // xorshift32
                    self.rng_state ^= self.rng_state << 13;
                    self.rng_state ^= self.rng_state >> 17;
                    self.rng_state ^= self.rng_state << 5;
                    self.push((self.rng_state % n as u32) as i16)?;
                }
            }
            OP_EXP => {
                let x = self.pop()?;
                self.push(((x as f32 / FP_SCALE).exp() * FP_SCALE) as i16)?;
            }
            OP_LOG => {
                let x = self.pop()?;
                let result = if x <= 0 {
                    0
                } else {
                    ((x as f32 / FP_SCALE).ln() * FP_SCALE) as i16
                };
                self.push(result)?;
            }
            OP_POW => {
                let exp = self.pop()?;
                let base = self.pop()?;
                self.push(
                    ((base as f32 / FP_SCALE).powf(exp as f32 / FP_SCALE) * FP_SCALE) as i16,
                )?;
            }
            OP_ATAN2 => {
                let x = self.pop()?;
                let y = self.pop()?;
                self.push(((y as f32 / FP_SCALE).atan2(x as f32 / FP_SCALE) * FP_SCALE) as i16)?;
            }
            OP_FTOI => {
                let x = self.pop()?;
                self.push(x >> FP_SHIFT)?;
            }
            OP_ITOF => {
                let x = self.pop()?;
                self.push(x << FP_SHIFT)?;
            }
            OP_ITOU | OP_UTOI => {}
            OP_TRACEF => {
                let val = self.pop()?;
                self.trace_output.push(format_fixed(val));
            }
            OP_PRINTF => {
                let col = self.pop()?;
                let y = self.pop()?;
                let x = self.pop()?;
                let val = self.pop()?;
                let s = format_fixed(val);
                self.fb_print(&s, x as i32, y as i32, col as u8);
            }
            OP_FLIP => {
                self.memory[SCREEN_PREV_BUTTONS] = self.memory[SCREEN_BUTTONS];
                return Ok(VmResult::Flip);
            }
            OP_MGET => {
                let y = self.pop()?;
                let x = self.pop()?;
                let xu = x as u16 as usize;
                let yu = y as u16 as usize;
                if xu < MAP_WIDTH && yu < MAP_HEIGHT {
                    self.push(self.memory[MAP_REGION_START + yu * MAP_WIDTH + xu] as i16)?;
                } else {
                    self.push(0)?;
                }
            }
            OP_MSET => {
                let tile = self.pop()?;
                let y = self.pop()?;
                let x = self.pop()?;
                let xu = x as u16 as usize;
                let yu = y as u16 as usize;
                if xu < MAP_WIDTH && yu < MAP_HEIGHT {
                    self.memory[MAP_REGION_START + yu * MAP_WIDTH + xu] = tile as u8;
                }
            }
            OP_MAP => {
                let h = self.pop()?;
                let w = self.pop()?;
                let dy = self.pop()?;
                let dx = self.pop()?;
                let sy = self.pop()?;
                let sx = self.pop()?;
                self.fb_map(
                    sx as i32, sy as i32, dx as i32, dy as i32, w as i32, h as i32,
                );
            }
            OP_SAVE => {
                let ok = self.save_state();
                self.push(ok as i16)?;
            }
            OP_LOAD => {
                let ok = self.load_state();
                self.push(ok as i16)?;
            }
            _ => return Err(VmError::UnknownOpcode(op)),
        }
        Ok(VmResult::Continue)
    }

    pub fn run_until_flip(&mut self) -> Result<VmResult, VmError> {
        for _ in 0..CYCLE_LIMIT {
            match self.step()? {
                VmResult::Continue => {}
                other => return Ok(other),
            }
        }
        Err(VmError::CycleLimit)
    }

    // -- Framebuffer helpers --

    fn screen_index(x: i32, y: i32) -> usize {
        SCREEN_REGION_START + y as usize * SCREEN_STRIDE + x as usize / 4
    }

    fn fb_pset(&mut self, x: i32, y: i32, col: u8) {
        if x >= 0 && x < SCREEN_WIDTH as i32 && y >= 0 && y < SCREEN_HEIGHT as i32 {
            let index = Self::screen_index(x, y);
            let shift = ((x as usize & 3) * 2) as u32;
            let mask = 0b11 << shift;
            self.memory[index] = (self.memory[index] & !mask) | ((col & 3) << shift);
        }
    }

    fn fb_pget(&self, x: i32, y: i32) -> u8 {
        if x >= 0 && x < SCREEN_WIDTH as i32 && y >= 0 && y < SCREEN_HEIGHT as i32 {
            let index = Self::screen_index(x, y);
            let shift = ((x as usize & 3) * 2) as u32;
            (self.memory[index] >> shift) & 3
        } else {
            0
        }
    }

    pub fn pget(&self, x: i32, y: i32) -> u8 {
        self.fb_pget(x, y)
    }

    fn fb_line(&mut self, mut x0: i32, mut y0: i32, x1: i32, y1: i32, col: u8) {
        // Bresenham's line algorithm
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;

        loop {
            self.fb_pset(x0, y0, col);
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
    }

    fn fb_rect(&mut self, x: i32, y: i32, w: i32, h: i32, col: u8) {
        for py in y..y + h {
            for px in x..x + w {
                self.fb_pset(px, py, col);
            }
        }
    }

    fn fb_circ(&mut self, cx: i32, cy: i32, r: i32, col: u8) {
        // Midpoint circle algorithm (filled)
        let mut x = r;
        let mut y = 0;
        let mut err = 1 - r;

        while x >= y {
            // Fill horizontal spans for all 8 octants
            self.fb_hline(cx - x, cx + x, cy + y, col);
            self.fb_hline(cx - x, cx + x, cy - y, col);
            self.fb_hline(cx - y, cx + y, cy + x, col);
            self.fb_hline(cx - y, cx + y, cy - x, col);

            y += 1;
            if err < 0 {
                err += 2 * y + 1;
            } else {
                x -= 1;
                err += 2 * (y - x) + 1;
            }
        }
    }

    fn fb_hline(&mut self, x0: i32, x1: i32, y: i32, col: u8) {
        for px in x0..=x1 {
            self.fb_pset(px, y, col);
        }
    }

    fn fb_spr(&mut self, n: u16, x: i32, y: i32, flip_x: bool, flip_y: bool) {
        if n as usize >= SPRITE_COUNT {
            return;
        }
        let base = SPRITE_REGION_START + n as usize * SPRITE_SIZE;
        let palt_mask = self.memory[SCREEN_PALT];
        for row in 0..8i32 {
            let b0 = self.memory[base + row as usize * 2];
            let b1 = self.memory[base + row as usize * 2 + 1];
            let py = if flip_y { 7 - row } else { row };
            for col in 0..4i32 {
                let c0 = (b0 >> (6 - col * 2)) & 3;
                if palt_mask & (1 << c0) == 0 {
                    let px = if flip_x { 7 - col } else { col };
                    self.fb_pset(x + px, y + py, c0);
                }
            }
            for col in 0..4i32 {
                let c1 = (b1 >> (6 - col * 2)) & 3;
                if palt_mask & (1 << c1) == 0 {
                    let sx = 4 + col;
                    let px = if flip_x { 7 - sx } else { sx };
                    self.fb_pset(x + px, y + py, c1);
                }
            }
        }
    }

    fn fb_map(&mut self, sx: i32, sy: i32, dx: i32, dy: i32, w: i32, h: i32) {
        for ty in 0..h {
            for tx in 0..w {
                let mx = sx + tx;
                let my = sy + ty;
                if mx >= 0 && mx < MAP_WIDTH as i32 && my >= 0 && my < MAP_HEIGHT as i32 {
                    let tile =
                        self.memory[MAP_REGION_START + my as usize * MAP_WIDTH + mx as usize];
                    self.fb_spr(tile as u16, dx + tx * 8, dy + ty * 8, false, false);
                }
            }
        }
    }

    fn fb_print(&mut self, text: &str, mut x: i32, y: i32, color: u8) {
        let last_char = FONT_FIRST_CHAR + FONT_CHAR_COUNT as u32;
        for ch in text.chars() {
            let code = ch as u32;
            if (FONT_FIRST_CHAR..last_char).contains(&code) {
                let idx = (code - FONT_FIRST_CHAR) as usize;
                for row in 0..FONT_CHAR_HEIGHT {
                    let byte = self.memory[FONT_REGION_START + idx * FONT_CHAR_SIZE + row];
                    for col in 0..FONT_CHAR_WIDTH {
                        if (byte >> (7 - col)) & 1 != 0 {
                            self.fb_pset(x + col as i32, y + row as i32, color);
                        }
                    }
                }
            }
            x += FONT_CHAR_WIDTH as i32;
        }
    }
}

fn format_fixed(val: i16) -> String {
    let abs = (val as i32).abs();
    let int_part = abs >> FP_SHIFT;
    let frac_part = (abs & (FP_ONE as i32 - 1)) * 100 / FP_ONE as i32;
    if val < 0 {
        format!("-{int_part}.{frac_part:02}")
    } else {
        format!("{int_part}.{frac_part:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::compile;
    #[cfg(not(target_arch = "wasm32"))]
    use crate::filesystem::get_working_directory;
    use crate::filesystem::storage::SAVE_TEST_LOCK;
    use crate::filesystem::{clear_save_file, read_save_file, write_save_file, SaveLocation};

    const TEST_SAVE_ID: &str = "machine_test.mkr";

    fn test_location(id: &str) -> SaveLocation {
        #[cfg(target_arch = "wasm32")]
        let directory = std::path::PathBuf::new();
        #[cfg(not(target_arch = "wasm32"))]
        let directory = get_working_directory();
        SaveLocation::new(id, directory)
    }

    /// Build a minimal Bytecode with one function (main) from raw bytes.
    fn make_bc(code: Vec<u8>, n_locals: u16) -> Bytecode {
        Bytecode {
            entry_point: Some(0),
            functions: vec![FuncInfo {
                code_offset: 0,
                n_params: 0,
                n_locals,
                frame_bytes: 0,
            }],
            string_pool: Vec::new(),
            code,
            globals_size: 0,
        }
    }

    /// Read a value slot from the main frame.
    fn local(vm: &Vm, slot: u16) -> i16 {
        let addr = vm.frame_base + slot as usize * 2;
        i16::from_le_bytes([vm.memory[addr], vm.memory[addr + 1]])
    }

    /// Read a value slot from the global segment.
    fn global(vm: &Vm, slot: u16) -> i16 {
        let addr = slot as usize * 2;
        i16::from_le_bytes([vm.memory[addr], vm.memory[addr + 1]])
    }

    fn vm_with_sfx(lengths: &[u8]) -> Vm {
        let bc = make_bc(vec![OP_HALT], 0);
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        for (index, length) in lengths.iter().enumerate() {
            vm.memory[SFX_REGION_START + index] = *length;
        }
        vm
    }

    fn sfx_frame(vm: &Vm, n: usize) -> u8 {
        vm.memory[SFX_FRAME_TABLE_START + n]
    }

    fn set_sfx_speed(vm: &mut Vm, n: usize, speed: u8) {
        vm.memory[SFX_SPEED_TABLE_START + n] = speed;
    }

    fn set_sfx_loop(vm: &mut Vm, n: usize, start: u8) {
        vm.memory[SFX_LOOP_START_TABLE_START + n] = start;
    }

    #[test]
    fn halt_immediately() {
        let bc = make_bc(vec![OP_HALT], 0);
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        assert_eq!(vm.step().unwrap(), VmResult::Halted);
        assert!(vm.halted);
    }

    #[test]
    fn push_and_store() {
        // Push 42, store to slot 0, halt
        let bc = make_bc(vec![OP_PUSH_I8, 42, OP_STORE_LOCAL, 0, 0, OP_HALT], 1);
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(local(&vm, 0), 42);
    }

    #[test]
    fn arithmetic() {
        // Push 10, store 0, push 3, store 1, load 0, load 1, add, store 2, halt
        let bc = make_bc(
            vec![
                OP_PUSH_I8,
                10,
                OP_STORE_LOCAL,
                0,
                0,
                OP_PUSH_I8,
                3,
                OP_STORE_LOCAL,
                1,
                0,
                OP_LOAD_LOCAL,
                0,
                0,
                OP_LOAD_LOCAL,
                1,
                0,
                OP_ADD,
                OP_STORE_LOCAL,
                2,
                0,
                OP_HALT,
            ],
            3,
        );
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(local(&vm, 2), 13);
    }

    #[test]
    fn division_by_zero() {
        let bc = make_bc(vec![OP_PUSH1, OP_PUSH0, OP_DIV], 0);
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        assert!(matches!(vm.run_until_flip(), Err(VmError::DivisionByZero)));
    }

    #[test]
    fn uint_division_and_modulo() {
        let bc = make_bc(
            vec![
                OP_PUSH_I16,
                0xFF,
                0xFF,
                OP_PUSH_I8,
                2,
                OP_UDIV,
                OP_STORE_LOCAL,
                0,
                0,
                OP_PUSH_I16,
                0xFF,
                0xFF,
                OP_PUSH_I8,
                10,
                OP_UMOD,
                OP_STORE_LOCAL,
                1,
                0,
                OP_HALT,
            ],
            2,
        );
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(local(&vm, 0), 32767);
        assert_eq!(local(&vm, 1), 5);
    }

    #[test]
    fn uint_division_by_zero() {
        for op in [OP_UDIV, OP_UMOD] {
            let bc = make_bc(vec![OP_PUSH1, OP_PUSH0, op], 0);
            let mut vm = Vm::new(&bc, 0.0).unwrap();
            assert!(matches!(vm.run_until_flip(), Err(VmError::DivisionByZero)));
        }
    }

    #[test]
    fn uint_comparisons() {
        let bc = make_bc(
            vec![
                OP_PUSH0,
                OP_PUSH_I16,
                0xFF,
                0xFF,
                OP_ULT,
                OP_STORE_LOCAL,
                0,
                0,
                OP_PUSH_I16,
                0xFF,
                0xFF,
                OP_PUSH0,
                OP_UGT,
                OP_STORE_LOCAL,
                1,
                0,
                OP_PUSH_I16,
                0xFF,
                0xFF,
                OP_PUSH_I16,
                0xFF,
                0xFF,
                OP_ULEQ,
                OP_STORE_LOCAL,
                2,
                0,
                OP_PUSH_I16,
                0xFF,
                0xFF,
                OP_PUSH0,
                OP_UGEQ,
                OP_STORE_LOCAL,
                3,
                0,
                OP_HALT,
            ],
            4,
        );
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(local(&vm, 0), 1);
        assert_eq!(local(&vm, 1), 1);
        assert_eq!(local(&vm, 2), 1);
        assert_eq!(local(&vm, 3), 1);
    }

    #[test]
    fn uint_logical_shift_right() {
        let bc = make_bc(
            vec![
                OP_PUSH_I16,
                0xFF,
                0xFF,
                OP_PUSH1,
                OP_USHR,
                OP_STORE_LOCAL,
                0,
                0,
                OP_HALT,
            ],
            1,
        );
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(local(&vm, 0), 32767);
    }

    #[test]
    fn uint_min_and_max() {
        let bc = make_bc(
            vec![
                OP_PUSH_I16,
                0xFF,
                0xFF,
                OP_PUSH1,
                OP_UMIN,
                OP_STORE_LOCAL,
                0,
                0,
                OP_PUSH_I16,
                0xFF,
                0xFF,
                OP_PUSH1,
                OP_UMAX,
                OP_STORE_LOCAL,
                1,
                0,
                OP_HALT,
            ],
            2,
        );
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(local(&vm, 0), 1);
        assert_eq!(local(&vm, 1), -1);
    }

    #[test]
    fn uint_conversions_are_bit_reinterpretations() {
        let bc = make_bc(
            vec![
                OP_PUSH_I16,
                0xFF,
                0xFF,
                OP_ITOU,
                OP_STORE_LOCAL,
                0,
                0,
                OP_PUSH_I8,
                0xFF,
                OP_UTOI,
                OP_STORE_LOCAL,
                1,
                0,
                OP_HALT,
            ],
            2,
        );
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(local(&vm, 0), -1);
        assert_eq!(local(&vm, 1), -1);
    }

    #[test]
    fn traceu_formats_unsigned() {
        let bc = make_bc(vec![OP_PUSH_I16, 0xFF, 0xFF, OP_TRACEU, OP_HALT], 0);
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output, vec!["65535".to_string()]);
    }

    #[test]
    fn fixed_uint_conversions() {
        let src = "fn main()\n  traceu(ftou(1.5))\n  traceu(ftou(-1.0))\n  traceu(ftou(FIXED_MIN))\n  tracef(utof(65535u))\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let result = vm.run_until_flip().unwrap();
        assert_eq!(result, VmResult::Flip);
        assert_eq!(
            vm.trace_output,
            vec![
                "1".to_string(),
                "65535".to_string(),
                "65408".to_string(),
                "-1.00".to_string()
            ]
        );
    }

    #[test]
    fn inclusive_ranges_terminate_at_integer_maximums() {
        let src = "fn main()\n  n = 0\n  for i in 65533u..=UINT_MAX\n    n = n + 1\n  end\n  for j in 32765..=INT_MAX\n    n = n + 1\n  end\n  tracei(n)\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let result = vm.run_until_flip().unwrap();
        assert_eq!(result, VmResult::Flip);
        assert_eq!(vm.trace_output, vec!["6".to_string()]);
    }

    #[test]
    fn inclusive_uint_range_handles_continue_at_max() {
        let src = "fn main()\n  n = 0\n  for i in 65534u..=UINT_MAX\n    n = n + 1\n    continue\n  end\n  tracei(n)\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let result = vm.run_until_flip().unwrap();
        assert_eq!(result, VmResult::Flip);
        assert_eq!(vm.trace_output, vec!["2".to_string()]);
    }

    #[test]
    fn uint_zero_initialization() {
        let src = "fn main()\n  x: uint\n  traceu(x)\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let result = vm.run_until_flip().unwrap();
        assert_eq!(result, VmResult::Flip);
        assert_eq!(vm.trace_output, vec!["0".to_string()]);
    }

    #[test]
    fn rndu_zero_does_not_advance_rng() {
        let bc = make_bc(vec![OP_PUSH0, OP_RNDU, OP_STORE_LOCAL, 0, 0, OP_HALT], 1);
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.rng_state = 12345;
        vm.run_until_flip().unwrap();
        assert_eq!(local(&vm, 0), 0);
        assert_eq!(vm.rng_state, 12345);
    }

    #[test]
    fn rndu_uses_unsigned_max() {
        let bc = make_bc(
            vec![
                OP_PUSH_I16,
                0xFF,
                0xFF,
                OP_RNDU,
                OP_STORE_LOCAL,
                0,
                0,
                OP_HALT,
            ],
            1,
        );
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.rng_state = 1;
        vm.run_until_flip().unwrap();
        assert_eq!(local(&vm, 0), 8229);
    }

    #[test]
    fn rndu_compiled() {
        let src = "fn main()\n  traceu(rndu(0u))\n  traceu(rndu(1u))\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let result = vm.run_until_flip().unwrap();
        assert_eq!(result, VmResult::Flip);
        assert_eq!(vm.trace_output, vec!["0".to_string(), "0".to_string()]);
    }

    #[test]
    fn uint_refs_structs_and_globals() {
        let src = "struct S\n  addr: uint\nend\ng: uint = 65535u\nfn inc(x: ref uint)\n  x = x + 1u\nend\nfn main()\n  a: uint = 65534u\n  inc(ref a)\n  traceu(a)\n  s: S\n  s.addr = 65535u\n  traceu(s.addr)\n  traceu(g)\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let result = vm.run_until_flip().unwrap();
        assert_eq!(result, VmResult::Flip);
        assert_eq!(
            vm.trace_output,
            vec![
                "65535".to_string(),
                "65535".to_string(),
                "65535".to_string()
            ]
        );
    }

    #[test]
    fn uint_array_elements() {
        let src = "a: array[2] of uint\nfn main()\n  a[0] = 65535u\n  traceu(a[0])\n  a[1] = a[0] - 1u\n  traceu(a[1])\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let result = vm.run_until_flip().unwrap();
        assert_eq!(result, VmResult::Flip);
        assert_eq!(
            vm.trace_output,
            vec!["65535".to_string(), "65534".to_string()]
        );
    }

    #[test]
    fn uint_function_params_and_returns() {
        let src =
            "fn id(x: uint): uint\n  return x\nend\nfn main()\n  traceu(id(65535u))\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let result = vm.run_until_flip().unwrap();
        assert_eq!(result, VmResult::Flip);
        assert_eq!(vm.trace_output, vec!["65535".to_string()]);
    }

    #[test]
    fn globals_initialize_in_source_order() {
        let src = "a: int\na = 5\nb = a\nfn main()\n  tracei(b)\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let result = vm.run_until_flip().unwrap();
        assert_eq!(result, VmResult::Flip);
        assert_eq!(vm.trace_output, vec!["5".to_string()]);
    }

    #[test]
    fn struct_globals_copy_after_prior_field_writes() {
        let src = "struct Enemy\n  x: int\nend\na: Enemy\na.x = 10\nb = a\nfn main()\n  tracei(b.x)\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let result = vm.run_until_flip().unwrap();
        assert_eq!(result, VmResult::Flip);
        assert_eq!(vm.trace_output, vec!["10".to_string()]);
    }

    #[test]
    fn cls_fills_framebuffer() {
        // cls(2): push 2, OP_CLS, halt
        let bc = make_bc(vec![OP_PUSH_I8, 2, OP_CLS, OP_HALT], 0);
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert!(
            vm.memory[SCREEN_REGION_START..SCREEN_REGION_START + SCREEN_REGION_SIZE]
                .iter()
                .all(|&p| p == 0xAA)
        );
    }

    #[test]
    fn flip_yields() {
        let bc = make_bc(vec![OP_FLIP, OP_HALT], 0);
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        assert_eq!(vm.step().unwrap(), VmResult::Flip);
        assert!(!vm.halted);
        assert_eq!(vm.step().unwrap(), VmResult::Halted);
    }

    #[test]
    fn pset_pget() {
        // pset(5, 3, 3), pget(5, 3) -> store slot 0, halt
        let bc = make_bc(
            vec![
                OP_PUSH_I8,
                5,
                OP_PUSH_I8,
                3,
                OP_PUSH_I8,
                3,
                OP_PSET,
                OP_PUSH_I8,
                5,
                OP_PUSH_I8,
                3,
                OP_PGET,
                OP_STORE_LOCAL,
                0,
                0,
                OP_HALT,
            ],
            1,
        );
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(local(&vm, 0), 3);
        assert_eq!(vm.pget(5, 3), 3);
    }

    #[test]
    fn jump_if_false() {
        // Push 0 (false), jump_if_false to absolute address 9, push_i8 99 (skipped),
        // store_local 0, halt
        let bc = make_bc(
            vec![
                OP_PUSH0,
                OP_JUMP_IF_FALSE,
                9,
                0, // absolute target 9 (halt)
                OP_PUSH_I8,
                99,
                OP_STORE_LOCAL,
                0,
                0,
                OP_HALT,
            ],
            1,
        );
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        // Slot 0 should still be 0 (the push_i8 99 was skipped)
        assert_eq!(local(&vm, 0), 0);
    }

    #[test]
    fn ret_from_main_halts() {
        let bc = make_bc(vec![OP_RET], 0);
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        assert_eq!(vm.step().unwrap(), VmResult::Halted);
    }

    #[test]
    fn btn_reads_buttons() {
        // btn(4): push 4, OP_BTN, store 0, halt
        let bc = make_bc(
            vec![OP_PUSH_I8, 4, OP_BTN, OP_STORE_LOCAL, 0, 0, OP_HALT],
            1,
        );
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.memory[SCREEN_BUTTONS] = 0b0001_0000; // bit 4 set
        vm.run_until_flip().unwrap();
        assert_eq!(local(&vm, 0), 1);
    }

    #[test]
    fn peek_poke() {
        // poke(100, 42), peek(100) -> store 0, halt
        let bc = make_bc(
            vec![
                OP_PUSH_I8,
                100,
                OP_PUSH_I8,
                42,
                OP_POKE,
                OP_PUSH_I8,
                100,
                OP_PEEK,
                OP_STORE_LOCAL,
                0,
                0,
                OP_HALT,
            ],
            1,
        );
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(local(&vm, 0), 42);
        assert_eq!(vm.memory[100], 42);
    }

    #[test]
    fn peek_poke_full_address_space() {
        let src = "fn main()\n  poke(0x8000u, 42)\n  poke(0xFFFFu, 7)\n  tracei(peek(0x8000u))\n  tracei(peek(0xFFFFu))\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let result = vm.run_until_flip().unwrap();
        assert_eq!(result, VmResult::Flip);
        assert_eq!(vm.trace_output, vec!["42".to_string(), "7".to_string()]);
        assert_eq!(vm.memory[0x8000], 42);
        assert_eq!(vm.memory[0xFFFF], 7);
    }

    #[test]
    fn save_load_only_restores_globals() {
        let _guard = SAVE_TEST_LOCK.lock().unwrap();
        clear_save_file(&test_location(TEST_SAVE_ID)).unwrap();

        let src = r#"g: array[4] of int
h: int

fn main()
  x = 5
  g[0] = 7
  h = 9
  poke(0x8000u, 42)
  if save()
    g[0] = 0
    h = 0
    x = 6
    poke(0x8000u, 99)
    if load()
      tracei(g[0])
      tracei(h)
      tracei(x)
      tracei(peek(0x8000u))
    end
  end
end"#;
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.set_save_location(Some(test_location(TEST_SAVE_ID)));
        vm.run_until_flip().unwrap();
        assert_eq!(
            vm.trace_output,
            vec![
                "7".to_string(),
                "9".to_string(),
                "6".to_string(),
                "99".to_string()
            ]
        );

        clear_save_file(&test_location(TEST_SAVE_ID)).unwrap();
    }

    #[test]
    fn save_file_contains_only_globals() {
        let _guard = SAVE_TEST_LOCK.lock().unwrap();
        clear_save_file(&test_location(TEST_SAVE_ID)).unwrap();

        let bc = compile("g: array[4] of int\nfn main()\n  save()\nend").unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.set_save_location(Some(test_location(TEST_SAVE_ID)));
        vm.run_until_flip().unwrap();

        let data = read_save_file(&test_location(TEST_SAVE_ID)).unwrap();
        assert_eq!(data.len(), 8);
        assert_eq!(data.len(), bc.globals_size as usize);

        clear_save_file(&test_location(TEST_SAVE_ID)).unwrap();
    }

    #[test]
    fn load_missing_file_preserves_globals() {
        let _guard = SAVE_TEST_LOCK.lock().unwrap();
        clear_save_file(&test_location(TEST_SAVE_ID)).unwrap();

        let bc = compile("g: int\nfn main()\n  g = 5\n  load()\nend").unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.set_save_location(Some(test_location(TEST_SAVE_ID)));
        vm.run_until_flip().unwrap();
        assert_eq!(global(&vm, 0), 5);

        clear_save_file(&test_location(TEST_SAVE_ID)).unwrap();
    }

    #[test]
    fn load_wrong_size_preserves_globals() {
        let _guard = SAVE_TEST_LOCK.lock().unwrap();
        clear_save_file(&test_location(TEST_SAVE_ID)).unwrap();
        write_save_file(&test_location(TEST_SAVE_ID), &[1, 2, 3]).unwrap();

        let bc = compile("g: int\nfn main()\n  g = 5\n  load()\nend").unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.set_save_location(Some(test_location(TEST_SAVE_ID)));
        vm.run_until_flip().unwrap();
        assert_eq!(global(&vm, 0), 5);

        clear_save_file(&test_location(TEST_SAVE_ID)).unwrap();
    }

    #[test]
    fn save_load_state_methods() {
        let _guard = SAVE_TEST_LOCK.lock().unwrap();
        clear_save_file(&test_location(TEST_SAVE_ID)).unwrap();

        let bc = compile("g: int\nfn main()\nend").unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.set_save_location(Some(test_location(TEST_SAVE_ID)));
        vm.memory[0] = 42;
        assert!(vm.save_state());
        vm.memory[0] = 0;
        assert!(vm.load_state());
        assert_eq!(vm.memory[0], 42);

        clear_save_file(&test_location(TEST_SAVE_ID)).unwrap();
    }

    #[test]
    fn save_load_without_identity_does_nothing() {
        let _guard = SAVE_TEST_LOCK.lock().unwrap();
        clear_save_file(&test_location(TEST_SAVE_ID)).unwrap();

        let bc = compile("g: int\nfn main()\nend").unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.memory[0] = 42;
        assert!(!vm.save_state());
        assert!(!vm.load_state());
        assert!(read_save_file(&test_location(TEST_SAVE_ID)).is_err());

        clear_save_file(&test_location(TEST_SAVE_ID)).unwrap();
    }

    #[test]
    fn save_load_is_isolated_by_identity() {
        let _guard = SAVE_TEST_LOCK.lock().unwrap();
        let id_a = "machine_a.mkr";
        let id_b = "machine_b.mkr";
        let loc_a = test_location(id_a);
        let loc_b = test_location(id_b);
        clear_save_file(&loc_a).unwrap();
        clear_save_file(&loc_b).unwrap();

        let bc = compile("g: int\nfn main()\nend").unwrap();
        let mut vm_a = Vm::new(&bc, 0.0).unwrap();
        vm_a.set_save_location(Some(loc_a.clone()));
        vm_a.memory[0] = 7;
        assert!(vm_a.save_state());

        let mut vm_b = Vm::new(&bc, 0.0).unwrap();
        vm_b.set_save_location(Some(loc_b.clone()));
        vm_b.memory[0] = 9;
        assert!(!vm_b.load_state());
        assert!(vm_b.save_state());

        vm_a.memory[0] = 0;
        assert!(vm_a.load_state());
        assert_eq!(vm_a.memory[0], 7);
        vm_b.memory[0] = 0;
        assert!(vm_b.load_state());
        assert_eq!(vm_b.memory[0], 9);

        clear_save_file(&loc_a).unwrap();
        clear_save_file(&loc_b).unwrap();
    }

    #[test]
    fn screen_pixels_are_memory_mapped() {
        let bc = make_bc(vec![OP_HALT], 0);
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.memory[SCREEN_REGION_START] = 0b11_10_01_00;
        assert_eq!(vm.pget(0, 0), 0);
        assert_eq!(vm.pget(1, 0), 1);
        assert_eq!(vm.pget(2, 0), 2);
        assert_eq!(vm.pget(3, 0), 3);

        vm.memory[SCREEN_REGION_START + SCREEN_STRIDE + 1] = 0b00_00_00_10;
        assert_eq!(vm.pget(4, 1), 2);
    }

    #[test]
    fn screen_font_is_writable() {
        let src = "fn main()\n  poke(0x4700u, 0xF0)\n  prints(\" \", 0, 0, 1)\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let result = vm.run_until_flip().unwrap();
        assert_eq!(result, VmResult::Flip);
        assert_eq!(vm.pget(0, 0), 1);
        assert_eq!(vm.pget(3, 0), 1);
        assert_eq!(vm.pget(4, 0), 0);
    }

    #[test]
    fn map_uses_new_dimensions() {
        let src = "fn main()\n  mset(239, 95, 7)\n  tracei(mget(239, 95))\n  mset(240, 0, 9)\n  tracei(mget(240, 0))\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let result = vm.run_until_flip().unwrap();
        assert_eq!(result, VmResult::Flip);
        assert_eq!(vm.trace_output, vec!["7".to_string(), "0".to_string()]);
        assert_eq!(vm.memory[MAP_REGION_START + 95 * MAP_WIDTH + 239], 7);
    }

    #[test]
    fn sprite_383_renders() {
        let src = "fn main()\n  poke(0x4A00u + 383u * 16u, 0xFF)\n  spr(383, 0, 0, false, false)\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let result = vm.run_until_flip().unwrap();
        assert_eq!(result, VmResult::Flip);
        assert_eq!(vm.pget(0, 0), 3);
    }

    #[test]
    fn memory_store_load() {
        // Store2 500 at addr 200, Load2 from addr 200 -> slot 0
        // push addr 200, push val 500, OP_STORE2
        // push addr 200, OP_LOAD2, store slot 0, halt
        let bc = make_bc(
            vec![
                OP_PUSH_I16,
                200u8,
                0, // addr=200
                OP_PUSH_I16,
                0xF4u8,
                0x01, // val=500
                OP_STORE2,
                OP_PUSH_I16,
                200u8,
                0,
                OP_LOAD2,
                OP_STORE_LOCAL,
                0,
                0,
                OP_HALT,
            ],
            1,
        );
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(local(&vm, 0), 500);
    }

    #[test]
    fn function_call() {
        // Two functions: add(a, b) at offset 0, main at offset N
        // add: load 0, load 1, OP_ADD, OP_RET  (returns a+b on stack)
        // main: push 10, push 20, OP_CALL #0 (2 args), store 0, OP_HALT
        let add_code = vec![OP_LOAD_LOCAL, 0, 0, OP_LOAD_LOCAL, 1, 0, OP_ADD, OP_RET];
        let add_len = add_code.len();
        let main_offset = add_len;

        let mut code = add_code;
        code.extend_from_slice(&[
            OP_PUSH_I8,
            10,
            OP_PUSH_I8,
            20,
            OP_CALL,
            0,
            0, // func_idx=0
            2, // argc=2
            OP_STORE_LOCAL,
            0,
            0,
            OP_HALT,
        ]);

        let bc = Bytecode {
            entry_point: Some(main_offset),
            functions: vec![
                FuncInfo {
                    code_offset: 0,
                    n_params: 2,
                    n_locals: 2,
                    frame_bytes: 0,
                },
                FuncInfo {
                    code_offset: main_offset,
                    n_params: 0,
                    n_locals: 1,
                    frame_bytes: 0,
                },
            ],
            string_pool: Vec::new(),
            code,
            globals_size: 0,
        };

        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        // main's locals start at index 0, slot 0 should have 30
        assert_eq!(local(&vm, 0), 30);
    }

    #[test]
    fn nested_while_compiled() {
        // Compile and run a nested while loop to verify outer variable increments
        let src = "fn main()\n  x: int = 0\n  while x < 3\n    y: int = 0\n    while y < 3\n      pset(x, y, 3)\n      y = y + 1\n    end\n    x = x + 1\n  end\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let result = vm.run_until_flip().unwrap();
        assert_eq!(result, VmResult::Flip);
        // Should have 9 white pixels: (0,0)..(2,2)
        for x in 0..3 {
            for y in 0..3 {
                assert_eq!(vm.pget(x, y), 3, "expected pixel at ({x},{y})");
            }
        }
        // Pixel at (3,0) should not be set
        assert_eq!(vm.pget(3, 0), 0);
    }

    #[test]
    fn fixed_mul_no_overflow() {
        // cos(0.01) * 1.00 should be ~0.99, not -1.00
        let src = "fn main()\n  x = cos(0.01)\n  y = x * 1.00\n  tracef(y)\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output.len(), 1);
        assert_eq!(vm.trace_output[0], "0.99");
    }

    #[test]
    fn fmul_opcode() {
        // 1.5 * 2.0 = 3.0
        let a = (FP_ONE + FP_ONE / 2).to_le_bytes();
        let b = (FP_ONE * 2).to_le_bytes();
        let bc = make_bc(
            vec![
                OP_PUSH_I16,
                a[0],
                a[1],
                OP_PUSH_I16,
                b[0],
                b[1],
                OP_FMUL,
                OP_STORE_LOCAL,
                0,
                0,
                OP_HALT,
            ],
            1,
        );
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(local(&vm, 0), FP_ONE * 3);
    }

    #[test]
    fn bxor_opcode() {
        let bc = make_bc(
            vec![
                OP_PUSH_I8,
                0b1100,
                OP_PUSH_I8,
                0b1010,
                OP_BXOR,
                OP_STORE_LOCAL,
                0,
                0,
                OP_HALT,
            ],
            1,
        );
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(local(&vm, 0), 0b0110);
    }

    #[test]
    fn fdiv_opcode() {
        // 3.0 / 1.5 = 2.0
        let a = (FP_ONE * 3).to_le_bytes();
        let b = (FP_ONE + FP_ONE / 2).to_le_bytes();
        let bc = make_bc(
            vec![
                OP_PUSH_I16,
                a[0],
                a[1],
                OP_PUSH_I16,
                b[0],
                b[1],
                OP_FDIV,
                OP_STORE_LOCAL,
                0,
                0,
                OP_HALT,
            ],
            1,
        );
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(local(&vm, 0), FP_ONE * 2);
    }

    #[test]
    fn struct_return_field_access() {
        let src = "fn main()\n  printi(g().x, 55, 70, 3)\nend\n\nstruct F\n  x: int\nend\n\nfn g(): F\n  f: F\n  return f\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
    }

    #[test]
    fn compound_return_value_assignment() {
        let src = "fn new_list(): array[10] of int\n  a: array[10] of int\n  a[0] = 12\n  return a\nend\n\nfn main()\n  a = new_list()\n  tracei(a[0])\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "12");
    }

    #[test]
    fn spr_renders_pixels() {
        // Manually poke sprite 0 data and call spr(0, 10, 20)
        let src =
            "fn main()\n  poke(0x4A00u, 0xFF)\n  poke(0x4A01u, 0x00)\n  spr(0, 10, 20, false, false)\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let result = vm.run_until_flip().unwrap();
        assert_eq!(result, VmResult::Flip);
        // First byte 0xFF = four pixels of color 3 (columns 0-3, row 0)
        assert_eq!(vm.pget(10, 20), 3); // (10,20) = color 3
        assert_eq!(vm.pget(11, 20), 3); // (11,20) = color 3
        assert_eq!(vm.pget(12, 20), 3); // (12,20) = color 3
        assert_eq!(vm.pget(13, 20), 3); // (13,20) = color 3
                                        // Second byte 0x00 = four transparent pixels (columns 4-7)
        assert_eq!(vm.pget(14, 20), 0); // (14,20) = transparent
    }

    #[test]
    fn spr_transparency() {
        // Color 0 should not overwrite existing pixels
        let src = "fn main()\n  cls(0)\n  pset(10, 20, 2)\n  poke(0x4A00u, 0x00)\n  spr(0, 10, 20, false, false)\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        // pset drew color 2, sprite has color 0, so should not overwrite
        assert_eq!(vm.pget(10, 20), 2);
    }

    #[test]
    fn palt_opaque_draws_color_0() {
        // palt(0) makes nothing transparent, so color 0 overwrites
        let src = "fn main()\n  cls(0)\n  pset(10, 20, 2)\n  poke(0x4A00u, 0x00)\n  palt(0)\n  spr(0, 10, 20, false, false)\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.pget(10, 20), 0);
    }

    #[test]
    fn palt_custom_index() {
        // palt(8) makes color 3 transparent and leaves color 0 opaque
        let src = "fn main()\n  cls(1)\n  poke(0x4A00u, 0x0F)\n  palt(8)\n  spr(0, 10, 20, false, false)\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        // 0x0F = cols 0,1 color 0 and cols 2,3 color 3
        assert_eq!(vm.pget(10, 20), 0);
        assert_eq!(vm.pget(11, 20), 0);
        assert_eq!(vm.pget(12, 20), 1);
        assert_eq!(vm.pget(13, 20), 1);
    }

    #[test]
    fn palt_applies_to_map() {
        let src = "fn main()\n  cls(2)\n  poke(0x4A00u, 0x00)\n  mset(0, 0, 0)\n  palt(0)\n  map(0, 0, 0, 0, 1, 1)\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.pget(0, 0), 0);
    }

    #[test]
    fn spr_flip_x() {
        // Row 0 cols 0-3 = color 3, cols 4-7 transparent. flip_x mirrors columns.
        let src =
            "fn main()\n  poke(0x4A00u, 0xFF)\n  poke(0x4A01u, 0x00)\n  spr(0, 10, 20, true, false)\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        // Source cols 0-3 land on dest cols 7-4 (x = 17..14)
        assert_eq!(vm.pget(17, 20), 3);
        assert_eq!(vm.pget(14, 20), 3);
        // Source cols 4-7 (transparent) land on dest cols 3-0 (x = 13..10)
        assert_eq!(vm.pget(13, 20), 0);
        assert_eq!(vm.pget(10, 20), 0);
    }

    #[test]
    fn spr_flip_y() {
        // Only row 0 has pixels. flip_y mirrors rows, moving them to row 7.
        let src =
            "fn main()\n  poke(0x4A00u, 0xFF)\n  poke(0x4A01u, 0x00)\n  spr(0, 10, 20, false, true)\n  flip()\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        // Source row 0 lands on dest row 7 (y = 27)
        assert_eq!(vm.pget(10, 27), 3);
        // Original top row stays empty
        assert_eq!(vm.pget(10, 20), 0);
    }

    #[test]
    fn ref_scalar_write_through() {
        // fn inc(x: ref int) writes through to modify caller's local
        let src = "fn inc(x: ref int)\n  x = x + 1\nend\n\nfn main()\n  a = 10\n  inc(ref a)\n  tracei(a)\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "11");
    }

    #[test]
    fn ref_struct_field_mutation() {
        let src = "\
struct Vec2
  x: int
  y: int
end

fn add(a: ref Vec2, b: ref Vec2)
  a.x = a.x + b.x
  a.y = a.y + b.y
end

fn main()
  a: Vec2
  a.x = 3
  a.y = 4
  b: Vec2
  b.x = 10
  b.y = 20
  add(ref a, ref b)
  tracei(a.x)
  tracei(a.y)
end";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "13");
        assert_eq!(vm.trace_output[1], "24");
    }

    #[test]
    fn ref_forwarding() {
        // Forward a ref param to another function
        let src = "\
fn set_val(x: ref int)
  x = 99
end

fn wrapper(x: ref int)
  set_val(x)
end

fn main()
  v = 0
  wrapper(ref v)
  tracei(v)
end";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "99");
    }

    #[test]
    fn ref_local_binding() {
        // p = ref v creates a local ref that can modify v
        let src = "\
struct Vec2
  x: int
  y: int
end

v: Vec2

fn main()
  v.x = 5
  p = ref v
  p.x = 42
  tracei(v.x)
end";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "42");
    }

    #[test]
    fn compound_param_copy_semantics() {
        // Without ref, struct params are copied, so callee can't mutate caller
        let src = "\
struct Vec2
  x: int
  y: int
end

fn try_modify(v: Vec2)
  v.x = 999
end

fn main()
  v: Vec2
  v.x = 5
  try_modify(v)
  tracei(v.x)
end";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "5");
    }

    #[test]
    fn ref_swap() {
        let src = "\
fn swap(a: ref int, b: ref int)
  tmp = a
  a = b
  b = tmp
end

fn main()
  x = 10
  y = 20
  swap(ref x, ref y)
  tracei(x)
  tracei(y)
end";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "20");
        assert_eq!(vm.trace_output[1], "10");
    }

    #[test]
    fn sfx_queues_explicit_frames_and_stop() {
        let bc = make_bc(
            vec![
                OP_PUSH_I8, 0, OP_PUSH_I8, 7, OP_SFX, OP_PUSH_I8, -1i8 as u8, OP_PUSH_I8, 0,
                OP_SFX, OP_HALT,
            ],
            0,
        );
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.memory[SFX_REGION_START] = 8;
        vm.run_until_flip().unwrap();
        assert_eq!(vm.sfx_queue, vec![(0, 7), (-1, 0)]);
    }

    #[test]
    fn sfx_auto_advances_using_elapsed_time() {
        let mut vm = vm_with_sfx(&[4]);
        set_sfx_speed(&mut vm, 0, 2);
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0)]);

        vm.current_time = 0.5;
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0), (0, 1)]);

        vm.current_time = 1.0;
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0), (0, 1), (0, 2)]);
    }

    #[test]
    fn sfx_auto_loops_at_inclusive_end() {
        let mut vm = vm_with_sfx(&[4]);
        set_sfx_speed(&mut vm, 0, 2);
        set_sfx_loop(&mut vm, 0, 1);
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0)]);

        vm.current_time = 0.5;
        vm.sfx_play(0, -1);
        vm.current_time = 1.0;
        vm.sfx_play(0, -1);
        vm.current_time = 1.5;
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0), (0, 1), (0, 2), (0, 3)]);

        vm.current_time = 2.0;
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0), (0, 1), (0, 2), (0, 3), (0, 1)]);
        assert_eq!(sfx_frame(&vm, 0), 1);
    }

    #[test]
    fn sfx_single_frame_loop_repeats_without_finishing() {
        let mut vm = vm_with_sfx(&[3]);
        set_sfx_speed(&mut vm, 0, 2);
        set_sfx_loop(&mut vm, 0, 2);
        vm.sfx_play(0, -1);
        vm.current_time = 0.5;
        vm.sfx_play(0, -1);
        vm.current_time = 1.0;
        vm.sfx_play(0, -1);
        vm.current_time = 1.5;
        vm.sfx_play(0, -1);
        vm.current_time = 2.0;
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0), (0, 1), (0, 2), (0, 2), (0, 2)]);
        assert_eq!(sfx_frame(&vm, 0), 2);
    }

    #[test]
    fn sfx_auto_holds_frames_at_low_speed() {
        let mut vm = vm_with_sfx(&[4]);
        set_sfx_speed(&mut vm, 0, 1);
        vm.sfx_play(0, -1);

        vm.current_time = 0.5;
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0)]);

        vm.current_time = 1.0;
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0), (0, 1)]);

        vm.current_time = 1.5;
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0), (0, 1)]);

        vm.current_time = 2.0;
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0), (0, 1), (0, 2)]);
    }

    #[test]
    fn sfx_auto_queues_multiple_frames_at_high_speed() {
        let mut vm = vm_with_sfx(&[4]);
        set_sfx_speed(&mut vm, 0, 4);
        vm.sfx_play(0, -1);
        vm.current_time = 0.5;
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0), (0, 1), (0, 2)]);
    }

    #[test]
    fn sfx_auto_does_not_duplicate_frames_without_time() {
        let mut vm = vm_with_sfx(&[4]);
        vm.sfx_play(0, -1);
        vm.sfx_play(0, -1);
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0)]);
    }

    #[test]
    fn sfx_frame_table_tracks_current_frame() {
        let mut vm = vm_with_sfx(&[4]);
        set_sfx_speed(&mut vm, 0, 2);
        assert_eq!(sfx_frame(&vm, 0), SFX_FRAME_INACTIVE);

        vm.sfx_play(0, -1);
        assert_eq!(sfx_frame(&vm, 0), 0);

        vm.current_time = 0.5;
        vm.sfx_play(0, -1);
        assert_eq!(sfx_frame(&vm, 0), 1);

        vm.sfx_play(0, 3);
        assert_eq!(sfx_frame(&vm, 0), 3);

        vm.sfx_play(-1, 0);
        assert_eq!(sfx_frame(&vm, 0), SFX_FRAME_INACTIVE);
    }

    #[test]
    fn sfx_frame_table_clears_when_finished() {
        let mut vm = vm_with_sfx(&[2]);
        set_sfx_speed(&mut vm, 0, 2);
        vm.sfx_play(0, -1);
        vm.current_time = 1.0;
        vm.sfx_play(0, -1);
        assert_eq!(sfx_frame(&vm, 0), SFX_FRAME_INACTIVE);

        vm.sfx_play(0, 0);
        assert_eq!(sfx_frame(&vm, 0), 0);
    }

    #[test]
    fn sfx_frame_table_is_authoritative() {
        let mut vm = vm_with_sfx(&[4]);
        set_sfx_speed(&mut vm, 0, 2);
        vm.sfx_play(0, -1);
        vm.current_time = 0.5;
        vm.memory[SFX_FRAME_TABLE_START] = 2;
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0), (0, 3)]);
        assert_eq!(sfx_frame(&vm, 0), 3);
    }

    #[test]
    fn sfx_auto_finishes_without_stopping_other_channels() {
        let mut vm = vm_with_sfx(&[2]);
        set_sfx_speed(&mut vm, 0, 2);
        vm.sfx_play(0, -1);
        vm.current_time = 0.5;
        vm.sfx_play(0, -1);
        vm.current_time = 1.0;
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0), (0, 1)]);

        vm.current_time = 1.5;
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0), (0, 1)]);
    }

    #[test]
    fn sfx_explicit_frame_restarts_finished_playback() {
        let mut vm = vm_with_sfx(&[2]);
        set_sfx_speed(&mut vm, 0, 2);
        vm.sfx_play(0, -1);
        vm.current_time = 1.0;
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0), (0, 1)]);

        vm.sfx_queue.clear();
        vm.sfx_play(0, 0);
        assert_eq!(vm.sfx_queue, vec![(0, 0)]);

        vm.current_time = 1.5;
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0), (0, 1)]);
    }

    #[test]
    fn sfx_ids_advance_independently() {
        let mut vm = vm_with_sfx(&[3, 3]);
        set_sfx_speed(&mut vm, 0, 2);
        set_sfx_speed(&mut vm, 1, 2);
        vm.sfx_play(0, -1);
        vm.sfx_play(1, -1);
        vm.current_time = 0.5;
        vm.sfx_play(0, -1);
        vm.sfx_play(1, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0), (1, 0), (0, 1), (1, 1)]);
    }

    #[test]
    fn sfx_explicit_frame_resets_only_that_id() {
        let mut vm = vm_with_sfx(&[4, 4]);
        set_sfx_speed(&mut vm, 0, 2);
        set_sfx_speed(&mut vm, 1, 2);
        vm.sfx_play(0, -1);
        vm.sfx_play(1, -1);
        vm.current_time = 0.5;
        vm.sfx_play(0, -1);
        vm.sfx_play(1, -1);
        vm.sfx_queue.clear();

        vm.sfx_play(0, 0);
        vm.current_time = 1.0;
        vm.sfx_play(0, -1);
        vm.sfx_play(1, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0), (0, 1), (1, 2)]);
    }

    #[test]
    fn sfx_negative_id_stops_all_playbacks() {
        let mut vm = vm_with_sfx(&[2, 2]);
        vm.sfx_play(0, -1);
        vm.sfx_play(1, -1);
        vm.sfx_queue.clear();

        vm.sfx_play(-1, 0);
        assert_eq!(vm.sfx_queue, vec![(-1, 0)]);

        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(-1, 0), (0, 0)]);
    }

    #[test]
    fn sfx_zero_speed_uses_default() {
        let mut vm = vm_with_sfx(&[2]);
        set_sfx_speed(&mut vm, 0, 0);
        vm.sfx_play(0, -1);
        vm.current_time = 0.5;
        vm.sfx_play(0, -1);
        assert_eq!(vm.sfx_queue, vec![(0, 0), (0, 1)]);
        assert_eq!(sfx_frame(&vm, 0), SFX_FRAME_INACTIVE);
    }

    #[test]
    fn sfx_ignores_invalid_ids_and_empty_songs() {
        let mut vm = vm_with_sfx(&[0]);
        vm.sfx_play(0, -1);
        vm.sfx_play(MAX_SONG_COUNT as i16, -1);
        assert!(vm.sfx_queue.is_empty());
    }

    #[test]
    fn ref_scalar_arg_to_intrinsic() {
        // The intrinsic must receive the pointee, not the address
        let src =
            "fn show(x: ref int)\n  tracei(x)\nend\n\nfn main()\n  a = 42\n  show(ref a)\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "42");
    }

    #[test]
    fn ref_bool_as_condition() {
        let src = "\
fn pick(b: ref bool): int
  if b
    return 1
  end
  return 0
end

fn main()
  flag = true
  tracei(pick(ref flag))
end";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "1");
    }

    #[test]
    fn or_short_circuits_rhs() {
        let src = r#"calls: int

fn mark(result: bool): bool
  calls = calls + 1
  return result
end

fn main()
  a = true or mark(false)
  b = false or mark(true)
  c = false or mark(false)
  tracei(calls)
  if a
    tracei(1)
  end
  if b
    tracei(2)
  end
  if c
    tracei(3)
  end
end"#;
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output, vec!["2", "1", "2"]);
    }

    #[test]
    fn chained_or_short_circuits() {
        let src = r#"calls: int

fn mark(result: bool): bool
  calls = calls + 1
  return result
end

fn main()
  r = mark(false) or mark(true) or mark(false)
  tracei(calls)
  if r
    tracei(1)
  end
end"#;
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output, vec!["2", "1"]);
    }

    #[test]
    fn or_short_circuits_in_conditions() {
        let src = r#"calls: int

fn mark(result: bool): bool
  calls = calls + 1
  return result
end

fn main()
  i = 0
  while i < 2 or mark(false)
    i = i + 1
  end
  tracei(calls)
  tracei(i)
  x = 0
  if x == 0 or 10 / x > 0
    tracei(7)
  end
end"#;
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output, vec!["1", "2", "7"]);
    }

    #[test]
    fn and_short_circuits_rhs() {
        let src = r#"calls: int

fn mark(result: bool): bool
  calls = calls + 1
  return result
end

fn main()
  a = false and mark(true)
  b = true and mark(false)
  c = true and mark(true)
  tracei(calls)
  if a
    tracei(1)
  end
  if b
    tracei(2)
  end
  if c
    tracei(3)
  end
end"#;
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output, vec!["2", "3"]);
    }

    #[test]
    fn chained_and_short_circuits() {
        let src = r#"calls: int

fn mark(result: bool): bool
  calls = calls + 1
  return result
end

fn main()
  r = mark(true) and mark(false) and mark(true)
  tracei(calls)
  if not r
    tracei(0)
  end
end"#;
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output, vec!["2", "0"]);
    }

    #[test]
    fn and_short_circuits_in_conditions() {
        let src = r#"calls: int

fn mark(result: bool): bool
  calls = calls + 1
  return result
end

fn main()
  i = 0
  while i < 2 and mark(true)
    i = i + 1
  end
  tracei(calls)
  tracei(i)
  x = 0
  if x != 0 and 10 / x > 0
    tracei(1)
  else
    tracei(2)
  end
end"#;
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output, vec!["2", "2", "2"]);
    }

    #[test]
    fn for_in_over_ref_array() {
        let src = "\
xs: array[3] of int

fn total(a: ref array[3] of int): int
  n = 0
  for _, v in a
    n = n + v
  end
  return n
end

fn main()
  xs[0] = 1
  xs[1] = 2
  xs[2] = 3
  tracei(total(ref xs))
end";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "6");
    }

    #[test]
    fn ftoi_floors_negatives() {
        // The subpixel accumulator relies on flooring, not truncation
        let src = "fn main()\n  tracei(ftoi(-0.5))\n  tracei(ftoi(-1.5))\nend";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "-1");
        assert_eq!(vm.trace_output[1], "-2");
    }

    #[test]
    fn fixed_subpixel_accumulator() {
        // int position plus fixed remainder, moving half a pixel per step
        let src = "\
x: int
r: fixed
fn step(v: fixed)
  r = r + v
  m = ftoi(r)
  x = x + m
  r = r - itof(m)
end

fn main()
  for i in 0..10
    step(0.5)
  end
  tracei(x)
  tracef(r)
  for i in 0..10
    step(-0.5)
  end
  tracei(x)
  tracef(r)
end";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "5");
        assert_eq!(vm.trace_output[1], "0.00");
        assert_eq!(vm.trace_output[2], "0");
        assert_eq!(vm.trace_output[3], "0.00");
    }

    #[test]
    fn nested_for_in_wildcard_indices() {
        let src = "\
n: int
outer: array[3] of int
inner: array[3] of int
fn main()
  for _, x in outer
    for _, y in inner
      n = n + 1
    end
  end
  tracei(n)
end";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "9");
    }

    #[test]
    fn recursive_compound_local() {
        // Every invocation must get its own copy of the compound local
        let src = "\
struct Box
  value: int
end

fn countdown(n: int): int
  b: Box
  b.value = n
  if n == 0
    return 0
  end
  countdown(n - 1)
  return b.value
end

fn main()
  tracei(countdown(3))
end";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "3");
    }

    #[test]
    fn mutual_recursion_compound_locals() {
        let src = "\
struct Box
  value: int
end

fn even(n: int): int
  b: Box
  b.value = n
  if n == 0
    return 1
  end
  return odd(n - 1)
end

fn odd(n: int): int
  b: Box
  b.value = n
  if n == 0
    return 0
  end
  return even(n - 1)
end

fn main()
  tracei(even(4))
  tracei(odd(5))
end";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "1");
        assert_eq!(vm.trace_output[1], "1");
    }

    #[test]
    fn nested_compound_returns() {
        // Both make() results must be live at the same time
        let src = "\
struct Vec2
  x: int
  y: int
end

fn make(x: int, y: int): Vec2
  v: Vec2
  v.x = x
  v.y = y
  return v
end

fn add(a: Vec2, b: Vec2): Vec2
  r: Vec2
  r.x = a.x + b.x
  r.y = a.y + b.y
  return r
end

fn main()
  p = add(make(1, 2), make(3, 4))
  tracei(p.x)
  tracei(p.y)
end";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "4");
        assert_eq!(vm.trace_output[1], "6");
    }

    #[test]
    fn compound_return_forwarding() {
        let src = "\
struct Vec2
  x: int
  y: int
end

fn make(x: int, y: int): Vec2
  v: Vec2
  v.x = x
  v.y = y
  return v
end

fn forward(x: int, y: int): Vec2
  return make(x, y)
end

fn main()
  v = forward(7, 8)
  tracei(v.x)
  tracei(v.y)
end";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "7");
        assert_eq!(vm.trace_output[1], "8");
    }

    #[test]
    fn compound_locals_zeroed_per_call() {
        // A second call must not observe the previous call's compound local
        let src = "\
struct Box
  value: int
end

fn read_after_write(write: bool): int
  b: Box
  if write
    b.value = 99
  end
  return b.value
end

fn main()
  tracei(read_after_write(true))
  tracei(read_after_write(false))
end";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "99");
        assert_eq!(vm.trace_output[1], "0");
    }

    #[test]
    fn compound_return_through_ref_binding() {
        let src = "\
struct Vec2
  x: int
  y: int
end

fn make(): Vec2
  v: Vec2
  v.x = 3
  v.y = 4
  return v
end

fn main()
  v: Vec2
  p = ref v
  p = make()
  tracei(v.x)
  tracei(v.y)
end";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.run_until_flip().unwrap();
        assert_eq!(vm.trace_output[0], "3");
        assert_eq!(vm.trace_output[1], "4");
    }

    #[test]
    fn frame_overflow_is_runtime_error() {
        // Deep recursion with a frame bigger than the 12KB program area
        let src = "\
fn deep(n: int): int
  big: array[512] of int
  big[0] = n
  return deep(n + 1)
end

fn main()
  tracei(deep(0))
end";
        let bc = compile(src).unwrap();
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        let err = vm.run_until_flip().unwrap_err();
        assert!(matches!(err, VmError::FrameOverflow));
    }

    #[test]
    fn for_in_iterable_evaluated_once() {
        let cases: Vec<(&str, &str, Vec<&str>)> = vec![
            (
                "function call evaluated once",
                r#"calls: int

fn make(): array[3] of int
  xs: array[3] of int
  calls = calls + 1
  xs[0] = 1
  xs[1] = 2
  xs[2] = 3
  return xs
end

fn main()
  n = 0
  for _, v in make()
    n = n + v
  end
  tracei(n)
  tracei(calls)
end"#,
                vec!["6", "1"],
            ),
            (
                "indexed iterable fixed at entry",
                r#"grid: array[2] of array[3] of int

fn main()
  grid[0][0] = 10
  grid[0][1] = 11
  grid[0][2] = 12
  grid[1][0] = 20
  grid[1][1] = 21
  grid[1][2] = 22
  row = 0
  for _, v in grid[row]
    tracei(v)
    row = 1
  end
end"#,
                vec!["10", "11", "12"],
            ),
            (
                "ref rebinding does not switch arrays",
                r#"a: array[2] of int
b: array[2] of int

fn main()
  a[0] = 1
  a[1] = 2
  b[0] = 10
  b[1] = 20
  p = ref a
  n = 0
  for _, v in p
    n = n + v
    p = ref b
  end
  tracei(n)
end"#,
                vec!["3"],
            ),
            (
                "wildcard elements still evaluate iterable",
                r#"calls: int

fn make(): array[2] of int
  xs: array[2] of int
  calls = calls + 1
  return xs
end

fn main()
  for _, _ in make()
  end
  tracei(calls)
end"#,
                vec!["1"],
            ),
        ];

        for (label, src, expected) in cases {
            let bc = compile(src).unwrap_or_else(|errs| panic!("{label}: {errs:?}"));
            let mut vm = Vm::new(&bc, 0.0).unwrap();
            vm.run_until_flip().unwrap();
            let expected: Vec<String> = expected.into_iter().map(str::to_string).collect();
            assert_eq!(vm.trace_output, expected, "{label}");
        }
    }

    #[test]
    fn compound_local_declaration_zeroed_each_iteration() {
        let cases: Vec<(&str, &str, Vec<&str>)> = vec![
            (
                "struct in for loop",
                r#"struct P
  x: int
end

fn main()
  for i in 0..3
    p: P
    tracei(p.x)
    p.x = 7
  end
end"#,
                vec!["0", "0", "0"],
            ),
            (
                "array in for loop",
                r#"fn main()
  for i in 0..2
    a: array[2] of int
    tracei(a[0] + a[1])
    a[0] = 1
  end
end"#,
                vec!["0", "0"],
            ),
            (
                "struct in while loop",
                r#"struct P
  x: int
end

fn main()
  n = 0
  while n < 2
    p: P
    tracei(p.x)
    p.x = n + 1
    n = n + 1
  end
end"#,
                vec!["0", "0"],
            ),
            (
                "shadowed declaration zeroed independently",
                r#"struct P
  x: int
end

fn main()
  p: P
  p.x = 9
  for i in 0..2
    p: P
    tracei(p.x)
    p.x = 1
  end
  tracei(p.x)
end"#,
                vec!["0", "0", "9"],
            ),
        ];

        for (label, src, expected) in cases {
            let bc = compile(src).unwrap_or_else(|errs| panic!("{label}: {errs:?}"));
            let mut vm = Vm::new(&bc, 0.0).unwrap();
            vm.run_until_flip().unwrap();
            let expected: Vec<String> = expected.into_iter().map(str::to_string).collect();
            assert_eq!(vm.trace_output, expected, "{label}");
        }
    }

    #[test]
    fn zero_opcode_clears_range() {
        let bc = Bytecode {
            entry_point: Some(0),
            functions: vec![FuncInfo {
                code_offset: 0,
                n_params: 0,
                n_locals: 0,
                frame_bytes: 8,
            }],
            string_pool: Vec::new(),
            code: vec![OP_FRAME_ADDR, 0, 0, OP_ZERO, 8, 0, OP_HALT],
            globals_size: 0,
        };
        let mut vm = Vm::new(&bc, 0.0).unwrap();
        vm.memory[0..8].fill(0xAA);
        vm.memory[8] = 0xBB;
        vm.run_until_flip().unwrap();
        assert!(vm.memory[0..8].iter().all(|&b| b == 0));
        assert_eq!(vm.memory[8], 0xBB);
    }

    #[test]
    fn global_compound_initializers_copy_whole_value() {
        let cases: Vec<(&str, &str, Vec<&str>)> = vec![
            (
                "struct from call",
                r#"struct V
  x: int
  y: int
end

fn make(x: int, y: int): V
  v: V
  v.x = x
  v.y = y
  return v
end

a: V = make(7, 9)

fn main()
  tracei(a.x)
  tracei(a.y)
end"#,
                vec!["7", "9"],
            ),
            (
                "struct from global",
                r#"struct V
  x: int
  y: int
end

fn make(x: int, y: int): V
  v: V
  v.x = x
  v.y = y
  return v
end

b: V = make(7, 9)
a: V = b

fn main()
  tracei(a.x)
  tracei(a.y)
end"#,
                vec!["7", "9"],
            ),
            (
                "array from call",
                r#"fn make(): array[3] of int
  a: array[3] of int
  a[0] = 1
  a[1] = 2
  a[2] = 3
  return a
end

a: array[3] of int = make()

fn main()
  tracei(a[0] + a[1] + a[2])
end"#,
                vec!["6"],
            ),
        ];

        for (label, src, expected) in cases {
            let bc = compile(src).unwrap_or_else(|errs| panic!("{label}: {errs:?}"));
            let mut vm = Vm::new(&bc, 0.0).unwrap();
            vm.run_until_flip().unwrap();
            let expected: Vec<String> = expected.into_iter().map(str::to_string).collect();
            assert_eq!(vm.trace_output, expected, "{label}");
        }
    }

    #[test]
    fn zero_initialized_strings_are_empty() {
        let cases: Vec<(&str, &str, Vec<&str>)> = vec![
            (
                "local string after literal",
                r#"fn main()
  traces("hello")
  s: str
  traces(s)
end"#,
                vec!["hello", ""],
            ),
            (
                "struct and array fields",
                r#"struct S
  name: str
  tag: str
end

fn main()
  s: S
  a: array[2] of str
  traces(s.name)
  traces(s.tag)
  traces(a[0])
  traces(a[1])
end"#,
                vec!["", "", "", ""],
            ),
            (
                "global string",
                r#"g: str

fn main()
  traces(g)
end"#,
                vec![""],
            ),
            (
                "nested compound",
                r#"struct Inner
  name: str
end

struct Outer
  items: array[2] of Inner
end

fn main()
  o: Outer
  traces(o.items[0].name)
  traces(o.items[1].name)
end"#,
                vec!["", ""],
            ),
        ];

        for (label, src, expected) in cases {
            let bc = compile(src).unwrap_or_else(|errs| panic!("{label}: {errs:?}"));
            let mut vm = Vm::new(&bc, 0.0).unwrap();
            vm.run_until_flip().unwrap();
            let expected: Vec<String> = expected.into_iter().map(str::to_string).collect();
            assert_eq!(vm.trace_output, expected, "{label}");
        }
    }

    #[test]
    fn block_scoping_shadowing() {
        let cases: Vec<(&str, &str, Vec<&str>)> = vec![
            (
                "if shadow scalar",
                r#"fn main()
  x = 1
  if true
    x: int = 2
  end
  tracei(x)
end"#,
                vec!["1"],
            ),
            (
                "param shadow",
                r#"fn f(x: int): int
  if true
    x: int = 2
  end
  return x
end

fn main()
  tracei(f(1))
end"#,
                vec!["1"],
            ),
            (
                "while read before decl",
                r#"fn main()
  x = 1
  n = 0
  while n < 2
    tracei(x)
    x: int = 2
    n = n + 1
  end
  tracei(x)
end"#,
                vec!["1", "1", "1"],
            ),
            (
                "while condition shadow",
                r#"fn main()
  x = 2
  n = 0
  while x > 0
    n = n + 1
    x: int = 0
    if n > 3
      break
    end
  end
  tracei(n)
end"#,
                vec!["4"],
            ),
            (
                "struct shadow",
                r#"struct Box
  v: int
end

fn main()
  b: Box
  b.v = 1
  if true
    b: Box
    b.v = 2
  end
  tracei(b.v)
end"#,
                vec!["1"],
            ),
            (
                "cross type outer scalar inner compound",
                r#"struct Box
  v: int
end

fn main()
  x = 7
  if true
    x: Box
    x.v = 3
  end
  tracei(x)
end"#,
                vec!["7"],
            ),
            (
                "cross type outer compound inner scalar",
                r#"struct Box
  v: int
end

fn main()
  b: Box
  b.v = 1
  if true
    b: int = 2
  end
  tracei(b.v)
end"#,
                vec!["1"],
            ),
            (
                "initializer sees outer",
                r#"fn main()
  x = 1
  if true
    x: int = x + 1
    tracei(x)
  end
  tracei(x)
end"#,
                vec!["2", "1"],
            ),
            (
                "local shadow global",
                r#"g = 1

fn main()
  if true
    g: int = 2
    tracei(g)
  end
  tracei(g)
end"#,
                vec!["2", "1"],
            ),
            (
                "sibling block reuse",
                r#"fn main()
  if true
    x: int = 1
    tracei(x)
  end
  if true
    x: int = 2
    tracei(x)
  end
end"#,
                vec!["1", "2"],
            ),
            (
                "outer assignment in block",
                r#"fn main()
  x = 1
  if true
    x = 2
  end
  tracei(x)
end"#,
                vec!["2"],
            ),
            (
                "for range var leaks",
                r#"fn main()
  i = 99
  for i in 0..3
  end
  tracei(i)
end"#,
                vec!["99"],
            ),
            (
                "for range bounds use outer binding",
                r#"fn main()
  i = 5
  n = 0
  for i in 0..i
    n = n + 1
  end
  tracei(n)
  tracei(i)
end"#,
                vec!["5", "5"],
            ),
            (
                "for-in vars leak",
                r#"fn main()
  a: array[2] of int
  a[0] = 5
  a[1] = 6
  i = 99
  e = 42
  for i, e in a
  end
  tracei(i)
  tracei(e)
end"#,
                vec!["99", "42"],
            ),
            (
                "for range body redecl",
                r#"fn main()
  out = 0
  for i in 0..3
    i: int = 5
    out = out + 1
  end
  tracei(out)
end"#,
                vec!["3"],
            ),
            (
                "for-in index shadow body",
                r#"fn main()
  a: array[3] of int
  a[0] = 5
  a[1] = 6
  a[2] = 7
  n = 0
  for i, e in a
    i: int = 100
    n = n + 1
  end
  tracei(n)
end"#,
                vec!["3"],
            ),
            (
                "nested for range same var",
                r#"fn main()
  n = 0
  for i in 0..2
    for i in 0..2
      n = n + 1
    end
  end
  tracei(n)
end"#,
                vec!["4"],
            ),
            (
                "nested for-in same elem",
                r#"struct Box
  v: int
end

fn main()
  outer: array[2] of Box
  outer[0].v = 7
  outer[1].v = 8
  inner: array[1] of Box
  inner[0].v = 99
  for _, e in outer
    for _, e in inner
    end
    tracei(e.v)
  end
end"#,
                vec!["7", "8"],
            ),
            (
                "for-in iter name collision",
                r#"g: int = 0

fn main()
  arr: array[2] of int
  arr[0] = 5
  arr[1] = 6
  p = ref arr
  for p, e in p
    tracei(e)
  end
end"#,
                vec!["5", "6"],
            ),
        ];

        for (label, src, expected) in cases {
            let bc = compile(src).unwrap_or_else(|errs| panic!("{label}: {errs:?}"));
            let mut vm = Vm::new(&bc, 0.0).unwrap();
            vm.run_until_flip().unwrap();
            let expected: Vec<String> = expected.into_iter().map(str::to_string).collect();
            assert_eq!(vm.trace_output, expected, "{label}");
        }
    }

    #[test]
    fn address_taken_locals() {
        let cases: Vec<(&str, &str, Vec<&str>)> = vec![
            (
                "ref param",
                r#"a: int = 1
b: int = 222

fn set(p: ref int)
  p = 77
end

fn f(x: int)
  set(ref x)
  tracei(x)
end

fn main()
  f(2)
  tracei(b)
end"#,
                vec!["77", "222"],
            ),
            (
                "ref for range var",
                r#"a: int = 1
b: int = 222

fn set(p: ref int)
  p = 77
end

fn main()
  for i in 2..3
    set(ref i)
  end
  tracei(b)
end"#,
                vec!["222"],
            ),
            (
                "ref for range var affects counter",
                r#"fn set(p: ref int)
  p = 77
end

fn main()
  n = 0
  for i in 2..5
    n = n + 1
    set(ref i)
  end
  tracei(n)
end"#,
                vec!["1"],
            ),
            (
                "ref for-in elem",
                r#"arr: array[1] of int
b: int = 222

fn set(p: ref int)
  p = 77
end

fn main()
  arr[0] = 2
  for _, e in arr
    set(ref e)
    tracei(e)
  end
  tracei(b)
end"#,
                vec!["77", "222"],
            ),
            (
                "ref for-in index",
                r#"arr: array[2] of int
b: int = 222

fn set(p: ref int)
  p = 1
end

fn main()
  arr[0] = 5
  arr[1] = 6
  n = 0
  for i, e in arr
    n = n + 1
    if n == 1
      set(ref i)
    end
  end
  tracei(n)
  tracei(b)
end"#,
                vec!["1", "222"],
            ),
            (
                "toplevel block compound",
                r#"g: int = 111

if true
  y: array[2] of int
  y[0] = 3
end

fn main()
  tracei(g)
end"#,
                vec!["111"],
            ),
            (
                "toplevel block compound with init",
                r#"fn make(): array[2] of int
  a: array[2] of int
  a[0] = 3
  return a
end

g: int = 111

if true
  y: array[2] of int = make()
  y[1] = 4
  tracei(y[0])
end

fn main()
  tracei(g)
end"#,
                vec!["3", "111"],
            ),
            (
                "toplevel block address-taken scalar",
                r#"g: int = 111

fn set(p: ref int)
  p = 77
end

if true
  x = 0
  set(ref x)
  tracei(x)
end

fn main()
  tracei(g)
end"#,
                vec!["77", "111"],
            ),
            (
                "inner shadow address taken only",
                r#"fn set(p: ref int)
  p = 77
end

fn main()
  x = 1
  if true
    x: int = 2
    set(ref x)
    tracei(x)
  end
  tracei(x)
end"#,
                vec!["77", "1"],
            ),
            (
                "outer address taken only",
                r#"fn set(p: ref int)
  p = 77
end

fn main()
  x = 1
  set(ref x)
  if true
    x: int = 2
    tracei(x)
  end
  tracei(x)
end"#,
                vec!["2", "77"],
            ),
        ];

        for (label, src, expected) in cases {
            let bc = compile(src).unwrap_or_else(|errs| panic!("{label}: {errs:?}"));
            let mut vm = Vm::new(&bc, 0.0).unwrap();
            vm.run_until_flip().unwrap();
            let expected: Vec<String> = expected.into_iter().map(str::to_string).collect();
            assert_eq!(vm.trace_output, expected, "{label}");
        }
    }
}
