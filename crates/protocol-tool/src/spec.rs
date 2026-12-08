//! Builds the protocol spec `crates/protocol` generates its code from: every message class in the
//! client's `darkorbit-protocol.dll`, its id, and its fields in wire order with their types and
//! rotations, plus the enums they use and the protocol hash.

use std::collections::{BTreeMap, HashMap};

use anyhow::{Context, Result, bail, ensure};
use iced_x86::{Mnemonic, OpKind};
use serde_json::{Map, Value, json};

use crate::analyze::{self, Event};
use crate::binary::{self, Binary, CodeModule, Registration, Type};
use crate::metadata::{Metadata, TypeDef};

const ASSEMBLY: &str = "darkorbit-protocol.dll";
const FIELD_STATIC: u16 = 0x10;

/// A message class as read from the client, before its reader slots are named.
struct Message {
    name: String,
    id: u16,
    fields: Vec<(String, Field)>,
}

enum Field {
    Super(String),
    Number {
        kind: u8,
        rotation: Option<u32>,
    },
    Plain(&'static str),
    Class(String),
    Enum(usize),
    List {
        count_slot: u32,
        element: Box<Field>,
    },
}

struct Extractor<'a> {
    metadata: &'a Metadata,
    binary: &'a Binary,
    registration: Registration,
    module: CodeModule,
    /// Message classes by type definition index.
    messages: HashMap<usize, usize>,
    /// Which slot each built-in type is read with, from fields whose type says it.
    slots: HashMap<u32, BTreeMap<u8, usize>>,
    /// How many of the protocol's enums have each short name.
    enum_names: HashMap<String, usize>,
}

pub fn extract(metadata: &Metadata, binary: &Binary) -> Result<Map<String, Value>> {
    let image = metadata
        .images
        .iter()
        .find(|i| i.name == ASSEMBLY)
        .with_context(|| format!("no {ASSEMBLY} in the metadata"))?;
    let mut extractor = Extractor {
        metadata,
        binary,
        registration: binary.registration(metadata.types.len())?,
        module: binary.code_module(ASSEMBLY)?,
        messages: HashMap::new(),
        slots: HashMap::new(),
        enum_names: HashMap::new(),
    };
    let classes: Vec<usize> = (image.type_start..image.type_start + image.type_count)
        .filter(|&t| {
            let methods = metadata.methods_of(&metadata.types[t]);
            methods.iter().any(|m| m.name == "getLibcomModuleId")
                && methods.iter().any(|m| m.name == "read")
        })
        .collect();
    extractor.messages = classes.iter().enumerate().map(|(i, &t)| (t, i)).collect();

    let mut messages = Vec::new();
    for &t in &classes {
        let ty = &metadata.types[t];
        messages.push(
            extractor
                .message(t)
                .with_context(|| format!("reading {}", ty.name))?,
        );
    }
    // By name, not id: a client update renumbers most messages, and in id order each one would
    // move in the file. By name, a renumbered message changes only its key line.
    messages.sort_by(|a, b| a.name.cmp(&b.name));

    let short = extractor.slot_of(binary::I2)?;
    let mut used = std::collections::BTreeSet::new();
    for message in &messages {
        for (_, field) in &message.fields {
            let mut field = field;
            while let Field::List { element, .. } = field {
                field = element;
            }
            if let Field::Enum(d) = field {
                used.insert(*d);
            }
        }
    }
    for d in used {
        *extractor
            .enum_names
            .entry(metadata.types[d].name.clone())
            .or_default() += 1;
    }
    let mut enums = BTreeMap::new();
    let mut out = Map::new();
    out.insert("hash".into(), json!(metadata.protocol_hash()?));
    out.insert("Enums#0".into(), json!({}));
    for message in &messages {
        let mut fields = Map::new();
        for (name, field) in &message.fields {
            let text = extractor.render(field, short, &mut enums)?;
            fields.insert(name.clone(), json!(text));
        }
        out.insert(
            format!("{}#{}", message.name, message.id),
            Value::Object(fields),
        );
    }
    let enums = extractor.enums(&enums)?;
    out.insert("Enums#0".into(), Value::Object(enums));
    Ok(out)
}

impl Extractor<'_> {
    fn message(&mut self, t: usize) -> Result<Message> {
        let ty = &self.metadata.types[t];
        let method = |name: &str| {
            let m = self
                .metadata
                .methods_of(ty)
                .iter()
                .find(|m| m.name == name)
                .with_context(|| format!("no {name}"))?;
            self.module
                .method_address(m.token)
                .with_context(|| format!("no code for {name}"))
        };
        let id = self.id(method("getLibcomModuleId")?)?;
        let read = method("read")?;
        let events = analyze::events(&self.binary.disassemble(read, 20_000)?, read.into());

        // The instance fields, by offset.
        let offsets = self
            .binary
            .field_offsets(&self.registration, t, ty.field_count)?;
        let mut by_offset = HashMap::new();
        for (field, offset) in self.metadata.fields_of(ty).iter().zip(offsets) {
            let attributes = self
                .binary
                .type_attributes(&self.registration, field.type_index)?;
            if attributes & FIELD_STATIC == 0 {
                let kind = self.binary.type_at(&self.registration, field.type_index)?;
                by_offset.insert(offset, (field.name.clone(), kind));
            }
        }
        let parent = self.parent_message(ty)?;
        let parent_read = parent
            .map(|p| {
                let parent = &self.metadata.types[p];
                let read = self
                    .metadata
                    .methods_of(parent)
                    .iter()
                    .find(|m| m.name == "read")
                    .context("the parent has no read")?;
                self.module
                    .method_address(read.token)
                    .context("no code for the parent's read")
            })
            .transpose()?;

        // Wire order: the parent's id and fields first, then where `read` stores each field. A
        // list is filled in place, and the compiler may fetch it early, so a list's place is its
        // last touch, in the loop that fills it.
        enum Item {
            Super(usize),
            Field(String, Type),
        }
        let mut places: HashMap<u32, usize> = HashMap::new();
        let mut called_parent = false;
        for (at, event) in events.iter().enumerate() {
            match event {
                Event::Field(offset) => {
                    if let Some((_, kind)) = by_offset.get(offset) {
                        let is_list = matches!(kind, Type::Generic(..));
                        if is_list || !places.contains_key(offset) {
                            places.insert(*offset, at);
                        }
                    }
                }
                Event::Call(target) if Some(*target) == parent_read => {
                    ensure!(
                        places.is_empty(),
                        "a field is read before the parent's fields"
                    );
                    called_parent = true;
                }
                _ => {}
            }
        }
        ensure!(
            places.len() == by_offset.len(),
            "read touches {} of its {} fields",
            places.len(),
            by_offset.len()
        );
        let mut placed: Vec<(usize, u32)> = places.iter().map(|(o, at)| (*at, *o)).collect();
        placed.sort();
        let mut order: Vec<Item> = parent.map(Item::Super).into_iter().collect();
        for (_, offset) in placed {
            let (name, kind) = &by_offset[&offset];
            order.push(Item::Field(name.clone(), kind.clone()));
        }
        // The parent's read is either called or inlined; inlined, its reads come first here.
        let inlined_reads = match (parent_read, called_parent) {
            (Some(read), false) => {
                analyze::events(&self.binary.disassemble(read, 20_000)?, read.into())
                    .iter()
                    .filter(|e| matches!(e, Event::Read { .. }))
                    .count()
            }
            _ => 0,
        };

        // Each field takes the reads its type needs, in order.
        let mut reads = events.iter().filter_map(|e| match e {
            Event::Read { slot, rotation } => Some((*slot, *rotation)),
            _ => None,
        });
        let mut fields = Vec::new();
        for item in order {
            match item {
                Item::Super(p) => {
                    for _ in 0..1 + inlined_reads {
                        reads.next().context("no read for the parent")?;
                    }
                    fields.push((
                        "super".to_owned(),
                        Field::Super(self.metadata.types[p].name.clone()),
                    ));
                }
                Item::Field(name, kind) => {
                    let field = self
                        .field(&kind, &mut reads)
                        .with_context(|| format!("field {name}"))?;
                    fields.push((name, field));
                }
            }
        }
        let left = reads.count();
        ensure!(left == 0, "{left} reads left over after the fields");
        Ok(Message {
            name: ty.name.clone(),
            id,
            fields,
        })
    }

    /// The field for `kind`, taking its reads from `reads`.
    fn field(
        &mut self,
        kind: &Type,
        reads: &mut impl Iterator<Item = (u32, Option<u32>)>,
    ) -> Result<Field> {
        let mut next = |what: &str| reads.next().with_context(|| format!("no read for {what}"));
        Ok(match kind {
            Type::Builtin(b) => {
                let (slot, rotation) = next("a value")?;
                *self.slots.entry(slot).or_default().entry(*b).or_default() += 1;
                match *b {
                    binary::I4 | binary::I2 | binary::I1 | binary::U1 => Field::Number {
                        kind: *b,
                        rotation: rotation.filter(|&r| r != 0),
                    },
                    binary::I8 => Field::Plain("i64"),
                    binary::BOOLEAN => Field::Plain("Boolean"),
                    binary::R4 => Field::Plain("Float"),
                    binary::R8 => Field::Plain("Double"),
                    binary::STRING => {
                        next("the string's bytes")?;
                        Field::Plain("String")
                    }
                    other => bail!("built-in type {other:#x}"),
                }
            }
            Type::Defined(d) => {
                next("a class id or enum")?;
                if self.is_enum(*d)? {
                    Field::Enum(*d)
                } else {
                    Field::Class(self.metadata.types[*d].name.clone())
                }
            }
            Type::Generic(definition, args)
                if self.metadata.types[*definition].name == "List`1" =>
            {
                let (count_slot, _) = next("the list's count")?;
                let [element] = &args[..] else {
                    bail!("a list with {} type arguments", args.len());
                };
                let element = self.field(element, reads)?;
                Field::List {
                    count_slot,
                    element: Box::new(element),
                }
            }
            other => bail!("unsupported field type {other:?}"),
        })
    }

    /// The text the spec uses for `field`.
    fn render(
        &self,
        field: &Field,
        short: u32,
        enums: &mut BTreeMap<String, usize>,
    ) -> Result<String> {
        Ok(match field {
            Field::Super(name) | Field::Class(name) => name.clone(),
            Field::Number { kind, rotation } => {
                let base = match *kind {
                    binary::I4 => "i32",
                    binary::I2 => "i16",
                    _ => "i8",
                };
                match rotation {
                    Some(r) => format!("{base}/{r}"),
                    None => base.to_owned(),
                }
            }
            Field::Plain(text) => (*text).to_owned(),
            Field::Enum(d) => {
                let name = self.enum_name(*d)?;
                enums.insert(name.clone(), *d);
                format!("Enum:{name}")
            }
            Field::List {
                count_slot,
                element,
            } => {
                let prefix = if *count_slot == short {
                    "List2"
                } else {
                    "List"
                };
                format!("{prefix}:{}", self.render(element, short, enums)?)
            }
        })
    }

    /// The slot most fields of built-in type `kind` are read with.
    fn slot_of(&self, kind: u8) -> Result<u32> {
        self.slots
            .iter()
            .filter_map(|(slot, kinds)| kinds.get(&kind).map(|n| (*n, *slot)))
            .max()
            .map(|(_, slot)| slot)
            .with_context(|| format!("no field of type {kind:#x} to learn its reader from"))
    }

    /// An enum's name: its own, or for a nested enum whose name another enum in the protocol
    /// shares, prefixed with the class it is in (`AmmunitionEmptyCommandAmmunitionType`).
    fn enum_name(&self, d: usize) -> Result<String> {
        let ty = &self.metadata.types[d];
        if ty.declaring_type < 0 || self.enum_names.get(&ty.name).copied().unwrap_or(0) < 2 {
            return Ok(ty.name.clone());
        }
        let Type::Defined(outer) = self.binary.type_at(&self.registration, ty.declaring_type)?
        else {
            bail!("{} is nested in something that isn't a class", ty.name);
        };
        Ok(format!("{}{}", self.metadata.types[outer].name, ty.name))
    }

    /// Each enum's value names, in order.
    fn enums(&self, enums: &BTreeMap<String, usize>) -> Result<Map<String, Value>> {
        let mut out = Map::new();
        for (name, &d) in enums {
            let values: Vec<&str> = self
                .metadata
                .fields_of(&self.metadata.types[d])
                .iter()
                .map(|f| f.name.as_str())
                .filter(|n| *n != "value__")
                .collect();
            out.insert(name.clone(), json!(values));
        }
        Ok(out)
    }

    fn is_enum(&self, d: usize) -> Result<bool> {
        let ty = &self.metadata.types[d];
        if ty.parent < 0 {
            return Ok(false);
        }
        Ok(match self.binary.type_at(&self.registration, ty.parent)? {
            Type::Defined(p) => {
                let parent = &self.metadata.types[p];
                parent.namespace == "System" && parent.name == "Enum"
            }
            _ => false,
        })
    }

    /// The parent class if it is itself a message.
    fn parent_message(&self, ty: &TypeDef) -> Result<Option<usize>> {
        if ty.parent < 0 {
            return Ok(None);
        }
        Ok(match self.binary.type_at(&self.registration, ty.parent)? {
            Type::Defined(p) if self.messages.contains_key(&p) => Some(p),
            _ => None,
        })
    }

    /// The constant `getLibcomModuleId` returns.
    fn id(&self, address: u32) -> Result<u16> {
        let code = self.binary.disassemble(address, 50)?;
        code.iter()
            .find(|i| {
                i.mnemonic() == Mnemonic::Mov
                    && i.op0_register() == iced_x86::Register::EAX
                    && i.op1_kind() == OpKind::Immediate32
            })
            .map(|i| i.immediate32() as u16)
            .context("getLibcomModuleId returns no constant")
    }
}
