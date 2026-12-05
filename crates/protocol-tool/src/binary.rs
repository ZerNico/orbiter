//! Reads `GameAssembly.dll`, the client's compiled code: finds each method's machine code through
//! IL2CPP's per-assembly code module, and disassembles it.

use anyhow::{Context, Result, bail};
use iced_x86::{Decoder, DecoderOptions, FlowControl, Instruction, OpKind};
use object::read::pe::{ImageNtHeaders, PeFile32};
use object::{LittleEndian as LE, Object, ObjectSection};

pub struct Binary {
    bytes: Vec<u8>,
    image_base: u32,
    sections: Vec<Section>,
}

struct Section {
    name: String,
    address: u32,
    size: u32,
    file_offset: u32,
    file_size: u32,
}

/// IL2CPP's `Il2CppMetadataRegistration`: every type the code uses, and each class's field
/// offsets.
pub struct Registration {
    /// Addresses of the `Il2CppType`s, by the metadata's type index.
    types: Vec<u32>,
    /// Addresses of each type definition's field offset array (0 for none).
    field_offsets: Vec<u32>,
}

/// A type as the code sees it, enough to name a field's wire type.
#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    /// A built-in, by its `Il2CppTypeEnum` (`I4` is 0x08 and so on).
    Builtin(u8),
    /// A class, struct or enum, by type definition index.
    Defined(usize),
    /// A generic class like `List<T>`: the definition and its arguments.
    Generic(usize, Vec<Type>),
    /// Anything else (arrays, generic parameters, pointers).
    Other(u8),
}

pub const I1: u8 = 0x04;
pub const U1: u8 = 0x05;
pub const I2: u8 = 0x06;
pub const I4: u8 = 0x08;
pub const I8: u8 = 0x0a;
pub const BOOLEAN: u8 = 0x02;
pub const R4: u8 = 0x0c;
pub const R8: u8 = 0x0d;
pub const STRING: u8 = 0x0e;
const VALUETYPE: u8 = 0x11;
const CLASS: u8 = 0x12;
const GENERICINST: u8 = 0x15;

/// The table IL2CPP keeps for one assembly: its method pointers, by method token.
pub struct CodeModule {
    pub method_pointers: Vec<u32>,
}

impl Binary {
    pub fn parse(bytes: Vec<u8>) -> Result<Self> {
        let pe = PeFile32::parse(&*bytes).context("GameAssembly.dll isn't a 32-bit PE file")?;
        let image_base = pe.nt_headers().optional_header().image_base.get(LE);
        let sections = pe
            .sections()
            .map(|s| {
                let (file_offset, file_size) = s.file_range().unwrap_or((0, 0));
                Ok(Section {
                    name: s.name()?.to_owned(),
                    address: (s.address() - u64::from(image_base)) as u32,
                    size: s.size() as u32,
                    file_offset: file_offset as u32,
                    file_size: file_size as u32,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            bytes,
            image_base,
            sections,
        })
    }

    /// The bytes at virtual address `va`, up to the end of its section's file data.
    pub fn at(&self, va: u32) -> Option<&[u8]> {
        let rva = va.checked_sub(self.image_base)?;
        let section = self
            .sections
            .iter()
            .find(|s| (s.address..s.address + s.size).contains(&rva))?;
        let offset = rva - section.address;
        if offset >= section.file_size {
            return None;
        }
        let start = (section.file_offset + offset) as usize;
        let end = (section.file_offset + section.file_size) as usize;
        self.bytes.get(start..end)
    }

    fn u32_at(&self, va: u32) -> Option<u32> {
        Some(u32::from_le_bytes(self.at(va)?.get(..4)?.try_into().ok()?))
    }

    /// Finds the code module of the assembly named `name` (like `darkorbit-protocol.dll`):
    /// the string, then the `Il2CppCodeGenModule` whose first field points at it,
    /// `{ moduleName, methodPointerCount, methodPointers, ... }`.
    pub fn code_module(&self, name: &str) -> Result<CodeModule> {
        let wanted = format!("{name}\0");
        for string_va in self.find_all(wanted.as_bytes(), &[".rdata", ".data"]) {
            for module_va in self.find_all(&string_va.to_le_bytes(), &[".data", ".rdata"]) {
                let (Some(count), Some(pointers)) =
                    (self.u32_at(module_va + 4), self.u32_at(module_va + 8))
                else {
                    continue;
                };
                // A plausible module: a sane count and a pointer array we can read.
                if !(1..200_000).contains(&count) || self.at(pointers).is_none() {
                    continue;
                }
                let method_pointers = (0..count)
                    .map(|i| self.u32_at(pointers + i * 4).context("method pointer"))
                    .collect::<Result<_>>()?;
                return Ok(CodeModule { method_pointers });
            }
        }
        bail!("no code module for {name}")
    }

    /// Finds the metadata registration, a run of `(count, pointer)` pairs: generic classes,
    /// generic insts, generic methods, types, method specs, field offsets, type definition
    /// sizes. The last two both count `type_definitions`, which is how it's found.
    pub fn registration(&self, type_definitions: usize) -> Result<Registration> {
        let n = type_definitions as u32;
        for section in self
            .sections
            .iter()
            .filter(|s| s.name == ".rdata" || s.name == ".data")
        {
            let start = section.file_offset as usize;
            let words: Vec<u32> = self.bytes[start..start + section.file_size as usize]
                .chunks_exact(4)
                .map(|w| u32::from_le_bytes(w.try_into().expect("four bytes")))
                .collect();
            for i in 10..words.len().saturating_sub(4) {
                if words[i] != n || words[i + 2] != n {
                    continue;
                }
                // Back past the method specs to the types.
                let i = i - 2;
                let (types_count, types, offsets) = (words[i - 2], words[i - 1], words[i + 3]);
                if types_count == 0 || self.at(types).is_none() || self.at(offsets).is_none() {
                    continue;
                }
                let read = |base: u32, count: u32| -> Result<Vec<u32>> {
                    (0..count)
                        .map(|k| self.u32_at(base + k * 4).context("registration table"))
                        .collect()
                };
                return Ok(Registration {
                    types: read(types, types_count)?,
                    field_offsets: read(offsets, n)?,
                });
            }
        }
        bail!("no metadata registration in GameAssembly.dll")
    }

    /// The type at `index` in the registration's type table.
    pub fn type_at(&self, registration: &Registration, index: i32) -> Result<Type> {
        let va = *usize::try_from(index)
            .ok()
            .and_then(|i| registration.types.get(i))
            .context("type index out of range")?;
        self.type_from(va)
    }

    /// The attributes of the type at `index`; for a field's type, the field's attributes.
    pub fn type_attributes(&self, registration: &Registration, index: i32) -> Result<u16> {
        let va = *usize::try_from(index)
            .ok()
            .and_then(|i| registration.types.get(i))
            .context("type index out of range")?;
        Ok(self.u32_at(va + 4).context("Il2CppType")? as u16)
    }

    /// Reads an `Il2CppType { data, bits }`: the kind is bits 16..24.
    fn type_from(&self, va: u32) -> Result<Type> {
        let data = self.u32_at(va).context("Il2CppType")?;
        let kind = ((self.u32_at(va + 4).context("Il2CppType")? >> 16) & 0xff) as u8;
        Ok(match kind {
            CLASS | VALUETYPE => Type::Defined(data as usize),
            GENERICINST => {
                // Il2CppGenericClass { type, context { class_inst, method_inst }, .. }.
                let definition = self.u32_at(data).context("generic class")?;
                let Type::Defined(definition) = self.type_from(definition)? else {
                    bail!("a generic class without a definition");
                };
                // Il2CppGenericInst { type_argc, type_argv }.
                let inst = self.u32_at(data + 4).context("generic class")?;
                let argc = self.u32_at(inst).context("generic inst")?;
                let argv = self.u32_at(inst + 4).context("generic inst")?;
                let args = (0..argc)
                    .map(|k| self.type_from(self.u32_at(argv + k * 4).context("generic arg")?))
                    .collect::<Result<_>>()?;
                Type::Generic(definition, args)
            }
            k if k <= STRING => Type::Builtin(k),
            k => Type::Other(k),
        })
    }

    /// The offsets of a type definition's fields, in declaration order.
    pub fn field_offsets(
        &self,
        registration: &Registration,
        type_definition: usize,
        count: usize,
    ) -> Result<Vec<u32>> {
        let base = *registration
            .field_offsets
            .get(type_definition)
            .context("type definition out of range")?;
        if count == 0 {
            return Ok(Vec::new());
        }
        if base == 0 {
            bail!("no field offsets for type definition {type_definition}");
        }
        (0..count as u32)
            .map(|k| self.u32_at(base + k * 4).context("field offset"))
            .collect()
    }

    /// Virtual addresses of every occurrence of `needle` in the named sections, 4-byte aligned
    /// for pointers.
    fn find_all(&self, needle: &[u8], sections: &[&str]) -> Vec<u32> {
        let aligned = needle.len() == 4;
        let mut found = Vec::new();
        for section in self
            .sections
            .iter()
            .filter(|s| sections.contains(&s.name.as_str()))
        {
            let start = section.file_offset as usize;
            let data = &self.bytes[start..start + section.file_size as usize];
            let step = if aligned { 4 } else { 1 };
            let mut i = 0;
            while i + needle.len() <= data.len() {
                if &data[i..i + needle.len()] == needle {
                    found.push(self.image_base + section.address + i as u32);
                }
                i += step;
            }
        }
        found
    }

    /// The method at `va`: every instruction reachable from it by falling through or jumping,
    /// by address. Calls aren't followed, nor jumps back before `va`, which leave the method for
    /// a shared helper. At most `limit` instructions.
    pub fn disassemble(&self, va: u32, limit: usize) -> Result<Vec<Instruction>> {
        let mut found = std::collections::BTreeMap::new();
        let mut todo = vec![u64::from(va)];
        while let Some(start) = todo.pop() {
            let code = self.at(start as u32).context("code outside the file")?;
            let mut decoder = Decoder::with_ip(32, code, start, DecoderOptions::NONE);
            while decoder.can_decode() && !found.contains_key(&decoder.ip()) {
                if found.len() >= limit {
                    bail!("a method of more than {limit} instructions at {va:#x}");
                }
                let ins = decoder.decode();
                found.insert(ins.ip(), ins);
                match ins.flow_control() {
                    FlowControl::ConditionalBranch if ins.near_branch_target() >= u64::from(va) => {
                        todo.push(ins.near_branch_target());
                    }
                    FlowControl::UnconditionalBranch => {
                        if ins.op0_kind() == OpKind::NearBranch32
                            && ins.near_branch_target() >= u64::from(va)
                        {
                            todo.push(ins.near_branch_target());
                        }
                        break;
                    }
                    FlowControl::Return
                    | FlowControl::IndirectBranch
                    | FlowControl::Exception
                    | FlowControl::Interrupt => break,
                    _ => {}
                }
            }
        }
        Ok(found.into_values().collect())
    }
}

impl CodeModule {
    /// The code address of the method with this metadata token (`0x06xxxxxx`).
    pub fn method_address(&self, token: u32) -> Option<u32> {
        let rid = (token & 0x00FF_FFFF) as usize;
        self.method_pointers
            .get(rid.checked_sub(1)?)
            .copied()
            .filter(|&p| p != 0)
    }
}
