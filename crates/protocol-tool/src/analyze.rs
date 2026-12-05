//! Reads a compiled `read(input)` method as a list of events: which fields of `this` it touches,
//! which reader methods it calls on `input` (and how it unscrambles the result), and which
//! functions it calls directly.
//!
//! What each register holds is followed along the method's jumps until it settles, keeping only
//! what every path agrees on; the events then come out in address order, which is the order the
//! method reads in (the compiler may move a loop's rare path below, but never a read).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use iced_x86::{FlowControl, Instruction, Mnemonic, OpKind, Register};

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A field of `this`, by its offset in the object.
    Field(u32),
    /// A call to the reader method at this vtable slot of `input`, and the right-rotation that
    /// undoes the number's scrambling, if one follows.
    Read { slot: u32, rotation: Option<u32> },
    /// A direct call, like the parent class's `read`.
    Call(u32),
}

/// What a register or stack slot holds, as far as the protocol goes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Value {
    This,
    Input,
    /// `input`'s class, whose vtable holds the reader methods.
    InputClass,
    /// A reader method, by vtable slot.
    Reader(u32),
}

/// What is known on entry to an instruction: registers and `[ebp+n]` slots. Missing means
/// unknown.
#[derive(Debug, Clone, PartialEq, Default)]
struct State {
    registers: HashMap<Register, Value>,
    stack: HashMap<i64, Value>,
}

impl State {
    /// Keeps what both paths agree on; true if that changed `self`.
    fn meet(&mut self, other: &State) -> bool {
        let before = (self.registers.len(), self.stack.len());
        self.registers
            .retain(|r, v| other.registers.get(r) == Some(v));
        self.stack.retain(|s, v| other.stack.get(s) == Some(v));
        before != (self.registers.len(), self.stack.len())
    }

    fn register(&self, r: Register) -> Option<Value> {
        self.registers.get(&r.full_register32()).copied()
    }

    fn set(&mut self, r: Register, v: Option<Value>) {
        let r = r.full_register32();
        match v {
            Some(v) => self.registers.insert(r, v),
            None => self.registers.remove(&r),
        };
    }
}

/// The events of the method at `entry`, whose reachable instructions are `code` (any order).
/// `this` and `input` arrive as the first two stack arguments, `[ebp+8]` and `[ebp+0Ch]`.
pub fn events(code: &[Instruction], entry: u64) -> Vec<Event> {
    let code: BTreeMap<u64, &Instruction> = code.iter().map(|i| (i.ip(), i)).collect();

    // Blocks start at the entry, at jump targets and after jumps.
    let mut leaders = BTreeSet::from([entry]);
    for ins in code.values() {
        if is_jump(ins) {
            leaders.insert(ins.near_branch_target());
            leaders.insert(ins.next_ip());
        }
    }
    let blocks: Vec<(u64, Vec<&Instruction>)> = leaders
        .iter()
        .filter(|l| code.contains_key(l))
        .map(|&start| {
            let mut block = Vec::new();
            for (&ip, &ins) in code.range(start..) {
                if ip != start && leaders.contains(&ip) {
                    break;
                }
                block.push(ins);
                if is_jump(ins) || ins.flow_control() == FlowControl::Return {
                    break;
                }
            }
            (start, block)
        })
        .collect();

    // Follow the state along the jumps until it settles; it only ever shrinks.
    let mut entries: HashMap<u64, State> = HashMap::from([(
        entry,
        State {
            stack: HashMap::from([(8, Value::This), (12, Value::Input)]),
            ..State::default()
        },
    )]);
    loop {
        let mut changed = false;
        for (start, block) in &blocks {
            let Some(mut state) = entries.get(start).cloned() else {
                continue;
            };
            for ins in block {
                step(&mut state, ins, None);
            }
            let last = block.last().expect("blocks aren't empty");
            let mut next = Vec::new();
            if is_jump(last) {
                next.push(last.near_branch_target());
            }
            if !matches!(
                last.flow_control(),
                FlowControl::UnconditionalBranch | FlowControl::Return
            ) {
                next.push(last.next_ip());
            }
            for target in next.into_iter().filter(|t| code.contains_key(t)) {
                match entries.get_mut(&target) {
                    Some(known) => changed |= known.meet(&state),
                    None => {
                        entries.insert(target, state.clone());
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }

    // Then read the events off in address order.
    let mut events = Vec::new();
    let mut pending = None;
    for (start, block) in &blocks {
        let Some(mut state) = entries.get(start).cloned() else {
            continue;
        };
        for ins in block {
            step(&mut state, ins, Some((&mut events, &mut pending)));
        }
    }
    events
}

fn is_jump(ins: &Instruction) -> bool {
    matches!(
        ins.flow_control(),
        FlowControl::UnconditionalBranch | FlowControl::ConditionalBranch
    ) && matches!(ins.op0_kind(), OpKind::NearBranch32 | OpKind::NearBranch16)
}

/// Applies `ins` to `state`; with `out`, also records its events. `pending` is the read whose
/// result is still being unscrambled.
fn step(state: &mut State, ins: &Instruction, out: Option<(&mut Vec<Event>, &mut Option<usize>)>) {
    let mut out = out;
    let mut emit = |event: Event| {
        if let Some((events, pending)) = out.as_mut() {
            if matches!(event, Event::Read { .. }) {
                **pending = Some(events.len());
            }
            events.push(event);
        }
    };

    // Any use of `[this + n]` touches a field.
    if let Some(offset) = this_offset(ins, state) {
        emit(Event::Field(offset));
    }

    match ins.mnemonic() {
        Mnemonic::Call => {
            let target = match ins.op0_kind() {
                OpKind::Register => state.register(ins.op0_register()),
                OpKind::Memory if ins.memory_base() == Register::EBP => {
                    state.stack.get(&displacement(ins)).copied()
                }
                OpKind::NearBranch32 => {
                    emit(Event::Call(ins.near_branch32()));
                    None
                }
                _ => None,
            };
            if let Some(Value::Reader(slot)) = target {
                emit(Event::Read {
                    slot,
                    rotation: None,
                });
            }
            // The caller-saved registers hold the result or nothing we know.
            for r in [Register::EAX, Register::ECX, Register::EDX] {
                state.set(r, None);
            }
            return;
        }
        Mnemonic::Shr | Mnemonic::Ror | Mnemonic::Rol if ins.op1_kind() == OpKind::Immediate8 => {
            let bits = ins.op0_register().size() as u32 * 8;
            let n = u32::from(ins.immediate8()) % bits.max(1);
            set_rotation(
                &mut out,
                match ins.mnemonic() {
                    Mnemonic::Rol => bits - n,
                    _ => n,
                },
            );
        }
        // A 16-bit rotation by 8 is a byte swap: `mov ch,al` / `mov cl,ah`.
        Mnemonic::Mov | Mnemonic::Xchg
            if ins.op0_kind() == OpKind::Register
                && ins.op1_kind() == OpKind::Register
                && is_high_byte(ins.op0_register()) != is_high_byte(ins.op1_register())
                && ins.op0_register().size() == 1
                && ins.op1_register().size() == 1 =>
        {
            set_rotation(&mut out, 8);
        }
        _ => {}
    }

    // Track what moves where.
    if ins.mnemonic() == Mnemonic::Mov {
        match (ins.op0_kind(), ins.op1_kind()) {
            (OpKind::Register, OpKind::Register) => {
                let v = state.register(ins.op1_register());
                state.set(ins.op0_register(), v);
                return;
            }
            (OpKind::Register, OpKind::Memory) => {
                let base = ins.memory_base();
                let v = if ins.memory_index() != Register::None {
                    None
                } else if base == Register::EBP {
                    state.stack.get(&displacement(ins)).copied()
                } else {
                    match (state.register(base), displacement(ins)) {
                        (Some(Value::Input), 0) => Some(Value::InputClass),
                        (Some(Value::InputClass), slot) => Some(Value::Reader(slot as u32)),
                        _ => None,
                    }
                };
                state.set(ins.op0_register(), v);
                return;
            }
            (OpKind::Memory, OpKind::Register) if ins.memory_base() == Register::EBP => {
                let v = state.register(ins.op1_register());
                match v {
                    Some(v) => state.stack.insert(displacement(ins), v),
                    None => state.stack.remove(&displacement(ins)),
                };
                return;
            }
            (OpKind::Memory, _) if ins.memory_base() == Register::EBP => {
                state.stack.remove(&displacement(ins));
                return;
            }
            _ => {}
        }
    }

    // Anything else that writes a register leaves it holding nothing we know.
    if ins.op_count() > 0
        && ins.op0_kind() == OpKind::Register
        && !matches!(
            ins.mnemonic(),
            Mnemonic::Cmp | Mnemonic::Test | Mnemonic::Push
        )
    {
        state.set(ins.op0_register(), None);
    }
}

fn is_high_byte(r: Register) -> bool {
    matches!(r, Register::AH | Register::BH | Register::CH | Register::DH)
}

/// Sets the pending read's rotation, unless it has one.
fn set_rotation(out: &mut Option<(&mut Vec<Event>, &mut Option<usize>)>, n: u32) {
    if let Some((events, pending)) = out.as_mut()
        && let Some(Event::Read { rotation, .. }) = pending.and_then(|i| events.get_mut(i))
        && rotation.is_none()
    {
        *rotation = Some(n);
    }
}

/// The field offset if the instruction addresses `[this + n]`.
fn this_offset(ins: &Instruction, state: &State) -> Option<u32> {
    let has_memory = (0..ins.op_count()).any(|i| ins.op_kind(i) == OpKind::Memory);
    if !has_memory || ins.memory_index() != Register::None || ins.memory_base() == Register::None {
        return None;
    }
    (state.register(ins.memory_base()) == Some(Value::This)).then(|| displacement(ins) as u32)
}

fn displacement(ins: &Instruction) -> i64 {
    ins.memory_displacement32() as i32 as i64
}

#[cfg(test)]
mod tests {
    use iced_x86::{Decoder, DecoderOptions};

    use super::*;

    fn decode(bytes: &[u8]) -> Vec<Instruction> {
        Decoder::with_ip(32, bytes, 0x1000, DecoderOptions::NONE)
            .iter()
            .collect()
    }

    const READ_INT: [u8; 11] = [
        0x8b, 0x06, //                   mov eax,[esi]
        0x8b, 0x88, 0x38, 0x01, 0, 0,    // mov ecx,[eax+138h]
        0x56, //                         push esi
        0xff, 0xd1, //                   call ecx
    ];

    #[test]
    fn a_rotated_int_stored_in_a_field() {
        // From LoginRequest.read: input in esi, this in edi.
        let code = decode(
            &[
                &[0x8b, 0x75, 0x0c][..], // mov esi,[ebp+0Ch]
                &READ_INT,
                &[
                    0x8b, 0x7d, 0x08, // mov edi,[ebp+8]
                    0x8b, 0xc8, //       mov ecx,eax
                    0xc1, 0xe9, 0x03, // shr ecx,3
                    0xc1, 0xe0, 0x1d, // shl eax,1Dh
                    0x0b, 0xc8, //       or ecx,eax
                    0x89, 0x4f, 0x08, // mov [edi+8],ecx
                    0xc3, //             ret
                ],
            ]
            .concat(),
        );
        assert_eq!(
            events(&code, 0x1000),
            [
                Event::Read {
                    slot: 0x138,
                    rotation: Some(3)
                },
                Event::Field(8),
            ]
        );
    }

    #[test]
    fn a_register_changed_on_a_side_path_is_unknown_after_it() {
        let code = decode(
            &[
                &[
                    0x8b, 0x75, 0x0c, // 1000 mov esi,[ebp+0Ch]
                    0x8b, 0x7d, 0x08, // 1003 mov edi,[ebp+8]
                    0x85, 0xc0, //       1006 test eax,eax
                    0x75, 0x05, //       1008 jne 100f
                    0x8b, 0x7d, 0x0c, // 100a mov edi,[ebp+0Ch]  (edi is input here)
                    0xeb, 0x00, //       100d jmp 100f
                ][..],
                &[
                    0x89, 0x47, 0x08, // 100f mov [edi+8],eax: edi may be either
                    0x8b, 0x7d, 0x08, // 1012 mov edi,[ebp+8]
                    0x89, 0x47, 0x0c, // 1015 mov [edi+0Ch],eax
                    0xc3, //             1018 ret
                ],
            ]
            .concat(),
        );
        assert_eq!(events(&code, 0x1000), [Event::Field(0x0c)]);
        let _ = READ_INT;
    }
}
