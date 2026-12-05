//! Generates `protocol.rs` from the pinned spec in `spec/`: one struct per message class, one
//! enum per message enum, and the `Message` enum that dispatches by id.
//!
//! The spec is data, not code: nothing here decides how a field looks on the wire, it only copies
//! what the client's own serializer does (see `wire.rs` for the format).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::Value;

const MAX_DEPTH: u32 = 64;

/// A field type, as the spec spells it.
enum Ty {
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
    Bool,
    Str,
    RotI8(u32),
    RotI16(u32),
    RotI32(u32),
    Enum(String),
    List { count: u8, elem: Box<Ty> },
    Module(String),
}

struct Class {
    id: u16,
    parent: Option<String>,
    fields: Vec<(String, Ty)>,
}

struct Spec {
    hash: String,
    /// Enum name to its variants, in declaration order (the index is the wire value).
    enums: BTreeMap<String, Vec<String>>,
    classes: BTreeMap<String, Class>,
    /// Class name to its direct subclasses.
    children: BTreeMap<String, Vec<String>>,
}

fn main() {
    println!("cargo:rerun-if-changed=spec");
    println!("cargo:rerun-if-changed=build.rs");

    let path = spec_path().unwrap_or_else(|e| panic!("{e}"));
    println!("cargo:rerun-if-changed={}", path.display());
    // The tests check the generated code against the spec it came from.
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    println!(
        "cargo:rustc-env=ORBITER_SPEC={}",
        manifest.join(&path).display()
    );
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
    let mut spec = parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    validate(&spec).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    spec.children = children(&spec);

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    std::fs::write(out.join("protocol.rs"), generate(&spec)).expect("writing protocol.rs");
}

/// The one JSON file in `spec/`.
fn spec_path() -> Result<PathBuf, String> {
    let dir = Path::new("spec");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("reading {}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().is_some_and(|e| e == "json") {
            found.push(path);
        }
    }
    match found.len() {
        1 => Ok(found.remove(0)),
        n => Err(format!(
            "expected exactly one spec in {}, found {n}",
            dir.display()
        )),
    }
}

fn parse(text: &str) -> Result<Spec, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let root = root.as_object().ok_or("the spec is not an object")?;
    let hash = root
        .get("hash")
        .and_then(Value::as_str)
        .ok_or("no `hash`")?
        .to_owned();

    let mut enums = BTreeMap::new();
    let mut classes = BTreeMap::new();
    for (key, value) in root {
        if key == "hash" {
            continue;
        }
        let (name, id) = key
            .rsplit_once('#')
            .ok_or_else(|| format!("`{key}` has no `#id`"))?;
        let id: u16 = id.parse().map_err(|e| format!("`{key}`: bad id: {e}"))?;
        if name == "Enums" {
            for (enum_name, variants) in value.as_object().ok_or("`Enums` is not an object")? {
                let variants: Vec<String> = variants
                    .as_array()
                    .ok_or_else(|| format!("enum `{enum_name}` is not a list"))?
                    .iter()
                    .map(|v| {
                        v.as_str()
                            .map(str::to_owned)
                            .ok_or_else(|| format!("enum `{enum_name}` has a non-string"))
                    })
                    .collect::<Result<_, _>>()?;
                enums.insert(enum_name.clone(), variants);
            }
            continue;
        }
        let fields = value
            .as_object()
            .ok_or_else(|| format!("`{name}` is not an object"))?;
        let mut parent = None;
        let mut list = Vec::new();
        for (field, ty) in fields {
            let ty = ty
                .as_str()
                .ok_or_else(|| format!("`{name}.{field}` is not a string"))?;
            if field == "super" {
                parent = Some(ty.to_owned());
            } else {
                list.push((
                    field.clone(),
                    parse_ty(ty).map_err(|e| format!("`{name}.{field}`: {e}"))?,
                ));
            }
        }
        classes.insert(
            name.to_owned(),
            Class {
                id,
                parent,
                fields: list,
            },
        );
    }
    Ok(Spec {
        hash,
        enums,
        classes,
        children: BTreeMap::new(),
    })
}

fn parse_ty(text: &str) -> Result<Ty, String> {
    let ty = match text {
        "i8" => Ty::I8,
        "i16" => Ty::I16,
        "i32" => Ty::I32,
        "i64" => Ty::I64,
        "Float" => Ty::F32,
        "Double" => Ty::F64,
        "Boolean" => Ty::Bool,
        "String" => Ty::Str,
        _ => {
            if let Some(name) = text.strip_prefix("Enum:") {
                Ty::Enum(name.to_owned())
            } else if let Some((count, elem)) = list(text)? {
                Ty::List {
                    count,
                    elem: Box::new(parse_ty(elem)?),
                }
            } else if let Some((base, bits)) = text.split_once('/') {
                let bits: u32 = bits.parse().map_err(|e| format!("bad rotation: {e}"))?;
                match base {
                    "i8" => Ty::RotI8(bits),
                    "i16" => Ty::RotI16(bits),
                    "i32" => Ty::RotI32(bits),
                    other => return Err(format!("`{other}` cannot be rotated")),
                }
            } else {
                Ty::Module(text.to_owned())
            }
        }
    };
    Ok(ty)
}

/// `List:` (1-byte count) and `List2:` (2 bytes).
fn list(text: &str) -> Result<Option<(u8, &str)>, String> {
    for (prefix, count) in [("List:", 1), ("List2:", 2)] {
        if let Some(elem) = text.strip_prefix(prefix) {
            if let Some((..)) = list(elem)? {
                return Err("a list inside a list is not supported".into());
            }
            return Ok(Some((count, elem)));
        }
    }
    Ok(None)
}

/// Names the generated code itself uses, which a class or enum can't take.
const RESERVED: &[&str] = &[
    "Message",
    "Error",
    "Result",
    "Cursor",
    "Writer",
    "ModuleBody",
    "Option",
    "Box",
    "Vec",
    "String",
    "Default",
    "Self",
];

fn validate(spec: &Spec) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    let generated: BTreeSet<String> = spec
        .classes
        .values()
        .filter_map(|c| c.parent.as_ref().map(|p| format!("Any{p}")))
        .collect();
    for name in spec.classes.keys().chain(spec.enums.keys()) {
        if RESERVED.contains(&name.as_str()) || generated.contains(name) {
            return Err(format!(
                "`{name}` clashes with a name the generated code uses"
            ));
        }
    }
    if let Some(name) = spec.classes.keys().find(|n| spec.enums.contains_key(*n)) {
        return Err(format!("`{name}` is both a class and an enum"));
    }
    for (name, class) in &spec.classes {
        if !ids.insert(class.id) || class.id == 0 {
            return Err(format!("id {} is used twice or is 0", class.id));
        }
        if let Some(parent) = &class.parent {
            if !spec.classes.contains_key(parent) {
                return Err(format!("`{name}` extends unknown `{parent}`"));
            }
            if parent == name {
                return Err(format!("`{name}` extends itself"));
            }
        }
        for (field, ty) in &class.fields {
            check_ty(spec, name, field, ty)?;
        }
        if chain_len(spec, name) > MAX_DEPTH as usize {
            return Err(format!("`{name}` has too long an inheritance chain"));
        }
    }
    Ok(())
}

fn check_ty(spec: &Spec, class: &str, field: &str, ty: &Ty) -> Result<(), String> {
    match ty {
        Ty::Enum(name) if !spec.enums.contains_key(name) => {
            Err(format!("`{class}.{field}` uses unknown enum `{name}`"))
        }
        Ty::Module(name) if !spec.classes.contains_key(name) => {
            Err(format!("`{class}.{field}` uses unknown class `{name}`"))
        }
        Ty::RotI8(bits) | Ty::RotI16(bits) | Ty::RotI32(bits) => {
            let width = match ty {
                Ty::RotI8(_) => 8,
                Ty::RotI16(_) => 16,
                _ => 32,
            };
            if *bits == 0 || *bits >= width {
                Err(format!("`{class}.{field}` rotates by {bits}"))
            } else {
                Ok(())
            }
        }
        Ty::List { elem, .. } => check_ty(spec, class, field, elem),
        _ => Ok(()),
    }
}

fn chain_len(spec: &Spec, name: &str) -> usize {
    let mut len = 0;
    let mut cur = name;
    while let Some(parent) = spec.classes.get(cur).and_then(|c| c.parent.as_deref()) {
        len += 1;
        cur = parent;
    }
    len
}

fn children(spec: &Spec) -> BTreeMap<String, Vec<String>> {
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, class) in &spec.classes {
        if let Some(parent) = &class.parent {
            map.entry(parent.clone()).or_default().push(name.clone());
        }
    }
    map
}

fn generate(spec: &Spec) -> String {
    let mut out = String::new();
    out.push_str("// @generated by build.rs from spec/, do not edit.\n\n");
    out.push_str("use crate::{Cursor, Error, ModuleBody, Result, Writer, write_module};\n\n");
    let _ = writeln!(
        out,
        "/// The protocol hash this code speaks; what version checks send.\npub const PROTOCOL_HASH: &str = \"{}\";\n",
        spec.hash
    );

    for (name, variants) in &spec.enums {
        generate_enum(&mut out, name, variants);
    }
    for (name, class) in &spec.classes {
        generate_struct(&mut out, spec, name, class);
    }
    for (name, class) in &spec.classes {
        generate_body(&mut out, spec, name, class);
    }
    for (parent, kids) in &spec.children {
        generate_any(&mut out, spec, parent, kids);
    }
    generate_message(&mut out, spec);
    out
}

fn generate_enum(out: &mut String, name: &str, variants: &[String]) {
    if variants.is_empty() {
        let _ = writeln!(
            out,
            "/// Enum `{name}`, which the client never sends.\n#[derive(Debug, Clone, Copy, PartialEq, Eq)]\n#[repr(i16)]\npub enum {name} {{}}\n"
        );
        return;
    }
    let _ = writeln!(
        out,
        "/// Enum `{name}`, which the client numbers in this order.\n#[derive(Debug, Clone, Copy, PartialEq, Eq)]\n#[repr(i16)]\npub enum {name} {{"
    );
    for (value, variant) in variants.iter().enumerate() {
        let _ = writeln!(out, "    {} = {value},", ident(variant));
    }
    let _ = writeln!(
        out,
        "}}\n\nimpl {name} {{\n    /// The value of `raw`, or an error if the client invented one.\n    pub fn from_i16(raw: i16) -> Result<Self> {{\n        match raw {{"
    );
    for (value, variant) in variants.iter().enumerate() {
        let _ = writeln!(out, "            {value} => Ok(Self::{}),", ident(variant));
    }
    let _ = writeln!(
        out,
        "            value => Err(Error::UnknownValue {{ enum_name: \"{name}\", value }}),\n        }}\n    }}\n}}\n"
    );
    let _ = writeln!(
        out,
        "impl Default for {name} {{\n    fn default() -> Self {{\n        Self::{}\n    }}\n}}\n",
        ident(&variants[0])
    );
}

fn generate_struct(out: &mut String, spec: &Spec, name: &str, class: &Class) {
    if let Some(parent) = &class.parent {
        let _ = writeln!(out, "/// Extends `{parent}`.");
    }
    out.push_str("#[derive(Debug, Clone, PartialEq)]\n");
    let _ = writeln!(out, "pub struct {name} {{");
    for (owner, field, ty) in flat_fields(spec, name) {
        let _ = writeln!(out, "    /// From `{owner}`.");
        let _ = writeln!(out, "    pub {}: {},", ident(&field), rust_ty(spec, ty));
    }
    out.push_str("}\n\n");
    let _ = write!(
        out,
        "impl Default for {name} {{\n    fn default() -> Self {{\n        Self {{"
    );
    for (_, field, _) in flat_fields(spec, name) {
        let _ = write!(out, " {}: Default::default(),", ident(&field));
    }
    out.push_str(" }\n    }\n}\n\n");
}

/// The class's own fields with its ancestors' in front, i.e. wire order.
fn flat_fields<'a>(spec: &'a Spec, name: &'a str) -> Vec<(String, String, &'a Ty)> {
    let mut chain = Vec::new();
    let mut cur = Some(name);
    while let Some(n) = cur {
        let class = &spec.classes[n];
        chain.push((n, class));
        cur = class.parent.as_deref();
    }
    let mut out = Vec::new();
    for (owner, class) in chain.iter().rev() {
        for (field, ty) in &class.fields {
            out.push(((*owner).to_owned(), field.clone(), ty));
        }
    }
    out
}

fn rust_ty(spec: &Spec, ty: &Ty) -> String {
    match ty {
        Ty::I8 | Ty::RotI8(_) => "i8".into(),
        Ty::I16 | Ty::RotI16(_) => "i16".into(),
        Ty::I32 | Ty::RotI32(_) => "i32".into(),
        Ty::I64 => "i64".into(),
        Ty::F32 => "f32".into(),
        Ty::F64 => "f64".into(),
        Ty::Bool => "bool".into(),
        Ty::Str => "String".into(),
        Ty::Enum(name) => name.clone(),
        Ty::Module(name) => format!("Option<Box<{}>>", module_ty(spec, name)),
        Ty::List { elem, .. } => format!("Vec<{}>", rust_ty(spec, elem)),
    }
}

/// A class used as a field is an enum of itself and its subclasses when it has any.
fn module_ty(spec: &Spec, name: &str) -> String {
    if spec.children.contains_key(name) {
        format!("Any{name}")
    } else {
        name.to_owned()
    }
}

fn generate_body(out: &mut String, spec: &Spec, name: &str, class: &Class) {
    let _ = writeln!(
        out,
        "impl ModuleBody for {name} {{\n    const ID: u16 = {};\n\n    fn encode_body(&self, w: &mut Writer) {{\n        let _ = &w;",
        class.id
    );
    // Every ancestor's id, nearest first, as the client writes them.
    for ancestor in ancestors(spec, name) {
        let _ = writeln!(
            out,
            "        w.u16({}u16); // `{ancestor}` id",
            spec.classes[&ancestor].id
        );
    }
    for (_, field, ty) in flat_fields(spec, name) {
        encode(out, ty, &format!("self.{}", ident(&field)));
    }
    out.push_str("    }\n\n");
    out.push_str("    fn decode_body(c: &mut Cursor<'_>) -> Result<Self> {\n        c.enter()?;\n");
    let own = class
        .fields
        .iter()
        .map(|(f, _)| f.clone())
        .collect::<Vec<_>>();
    if let Some(parent) = &class.parent {
        let _ = writeln!(
            out,
            "        c.expect({}u16, \"{parent}\")?; // the parent's id\n        let _parent = {parent}::decode_body(c)?;",
            spec.classes[parent].id
        );
    }
    out.push_str("        let value = Self {");
    for (_, field) in ancestor_fields(spec, name) {
        let _ = write!(out, " {}: _parent.{},", ident(&field), ident(&field));
    }
    for field in &own {
        let ty = &class.fields.iter().find(|(f, _)| f == field).unwrap().1;
        let _ = write!(out, " {}: {},", ident(field), decode(spec, ty));
    }
    out.push_str(" };\n        c.leave();\n        Ok(value)\n    }\n}\n\n");
}

/// The classes above `name`, starting at its parent.
fn ancestors<'a>(spec: &'a Spec, name: &'a str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = spec.classes[name].parent.clone();
    while let Some(parent) = cur {
        cur = spec.classes[&parent].parent.clone();
        out.push(parent);
    }
    out
}

/// The classes' fields above `name`, outermost first.
fn ancestor_fields(spec: &Spec, name: &str) -> Vec<(String, String)> {
    let mut chain = Vec::new();
    let mut cur = spec.classes[name].parent.as_deref();
    while let Some(parent) = cur {
        chain.push(parent);
        cur = spec.classes[parent].parent.as_deref();
    }
    chain.reverse();
    chain
        .into_iter()
        .flat_map(|class| {
            spec.classes[class]
                .fields
                .iter()
                .map(move |(f, _)| (class.to_owned(), f.clone()))
        })
        .collect()
}

fn encode(out: &mut String, ty: &Ty, value: &str) {
    match ty {
        Ty::List { count, elem } => {
            // The count is capped to its width; write only as many items as it says.
            let _ = writeln!(
                out,
                "        for item in {value}.iter().take(w.count{count}({value}.len())) {{"
            );
            let _ = writeln!(out, "            {};", element_encode(elem, "item"));
            out.push_str("        }\n");
        }
        Ty::Module(_) => {
            let _ = writeln!(out, "        write_module({value}.as_deref(), w);");
        }
        Ty::Str => {
            let _ = writeln!(out, "        w.string(&{value});");
        }
        Ty::Enum(_) => {
            let _ = writeln!(out, "        w.i16({value} as i16);");
        }
        _ => {
            let _ = writeln!(out, "        {};", element_encode(ty, &format!("&{value}")));
        }
    }
}

/// The expression that writes one value; list elements pass `item` (a reference).
fn element_encode(ty: &Ty, value: &str) -> String {
    match ty {
        Ty::Str => format!("w.string({value})"),
        Ty::Enum(_) => format!("w.i16((*{value}) as i16)"),
        Ty::I8 => format!("w.i8(*{value})"),
        Ty::I16 => format!("w.i16(*{value})"),
        Ty::I32 => format!("w.i32(*{value})"),
        Ty::I64 => format!("w.i64(*{value})"),
        Ty::F32 => format!("w.f32(*{value})"),
        Ty::F64 => format!("w.f64(*{value})"),
        Ty::Bool => format!("w.bool(*{value})"),
        Ty::RotI8(bits) => format!("w.i8_rot(*{value}, {bits})"),
        Ty::RotI16(bits) => format!("w.i16_rot(*{value}, {bits})"),
        Ty::RotI32(bits) => format!("w.i32_rot(*{value}, {bits})"),
        Ty::Module(_) => format!("write_module(({value}).as_deref(), w)"),
        Ty::List { .. } => unreachable!("lists are written by the caller"),
    }
}

fn decode(spec: &Spec, ty: &Ty) -> String {
    match ty {
        Ty::List { count, elem } => format!(
            "{{\n            let n = c.count{count}()?;\n            let mut list = Vec::with_capacity(n.min(c.remaining()));\n            for _ in 0..n {{\n                list.push({});\n            }}\n            list\n        }}",
            decode(spec, elem)
        ),
        Ty::Module(name) => format!("{}::decode(c)?", module_ty(spec, name)),
        Ty::Str => "c.string()?".into(),
        Ty::Enum(name) => format!("{name}::from_i16(c.i16()?)?"),
        Ty::I8 => "c.i8()?".into(),
        Ty::I16 => "c.i16()?".into(),
        Ty::I32 => "c.i32()?".into(),
        Ty::I64 => "c.i64()?".into(),
        Ty::F32 => "c.f32()?".into(),
        Ty::F64 => "c.f64()?".into(),
        Ty::Bool => "c.bool()?".into(),
        Ty::RotI8(bits) => format!("c.i8_rot({bits})?"),
        Ty::RotI16(bits) => format!("c.i16_rot({bits})?"),
        Ty::RotI32(bits) => format!("c.i32_rot({bits})?"),
    }
}

/// The ids of `class` and every class that extends it, however far down.
fn lineage(spec: &Spec, class: &str) -> Vec<u16> {
    let mut ids = vec![spec.classes[class].id];
    for kid in spec.children.get(class).into_iter().flatten() {
        ids.extend(lineage(spec, kid));
    }
    ids
}

/// The enum of a class and everything that extends it, as a field can hold any of them: the
/// client reads whatever id comes and only checks that the class fits the field.
fn generate_any(out: &mut String, spec: &Spec, parent: &str, kids: &[String]) {
    let name = format!("Any{parent}");
    let _ = writeln!(out, "/// `{parent}` itself or one of its subclasses.");
    out.push_str("#[derive(Debug, Clone, PartialEq)]\n");
    let _ = writeln!(out, "pub enum {name} {{");
    let _ = writeln!(out, "    {parent}(Box<{parent}>),");
    for kid in kids {
        let _ = writeln!(out, "    {kid}(Box<{}>),", module_ty(spec, kid));
    }
    let _ = writeln!(
        out,
        "}}\n\nimpl {name} {{\n    /// Reads a value whose id is already read.\n    fn decode_id(id: u16, c: &mut Cursor<'_>) -> Result<Self> {{\n        match id {{"
    );
    let _ = writeln!(
        out,
        "            {} => Ok(Self::{parent}(Box::new({parent}::decode_body(c)?))),",
        spec.classes[parent].id
    );
    for kid in kids {
        let decode = if spec.children.contains_key(kid) {
            format!("Any{kid}::decode_id(id, c)?")
        } else {
            format!("{kid}::decode_body(c)?")
        };
        // A subclass with subclasses of its own takes their ids too.
        let ids: Vec<String> = lineage(spec, kid).iter().map(u16::to_string).collect();
        let _ = writeln!(
            out,
            "            {} => Ok(Self::{kid}(Box::new({decode}))),",
            ids.join(" | ")
        );
    }
    out.push_str("            _ => Err(Error::UnknownId(id)),\n        }\n    }\n}\n\n");
    let _ = writeln!(
        out,
        "impl ModuleBody for {name} {{\n    const ID: u16 = {};\n\n    fn encode_body(&self, w: &mut Writer) {{\n        self.encode_module(w);\n    }}\n\n    fn decode_body(c: &mut Cursor<'_>) -> Result<Self> {{\n        let id = c.u16()?;\n        Self::decode_id(id, c)\n    }}\n\n    fn encode_module(&self, w: &mut Writer) {{\n        match self {{",
        spec.classes[parent].id
    );
    let _ = writeln!(out, "            Self::{parent}(v) => v.encode_module(w),");
    for kid in kids {
        let body = if spec.children.contains_key(kid) {
            "v.encode_module(w);".to_owned()
        } else {
            format!(
                "w.u16({}u16);\n                v.encode_body(w);",
                spec.classes[kid].id
            )
        };
        let _ = writeln!(
            out,
            "            Self::{kid}(v) => {{\n                {body}\n            }}"
        );
    }
    out.push_str("        }\n    }\n\n    fn decode(c: &mut Cursor<'_>) -> Result<Option<Box<Self>>> {\n        let id = c.u16()?;\n        if id == 0 {\n            return Ok(None);\n        }\n        Ok(Some(Box::new(Self::decode_id(id, c)?)))\n    }\n}\n\n");
}

fn generate_message(out: &mut String, spec: &Spec) {
    let mut by_id: Vec<(&u16, &String)> = spec.classes.iter().map(|(n, c)| (&c.id, n)).collect();
    by_id.sort();
    out.push_str(
        "/// Every message class, by id.\n#[derive(Debug, Clone, PartialEq)]\npub enum Message {\n",
    );
    for (_, name) in &by_id {
        let _ = writeln!(out, "    {name}({name}),");
    }
    out.push_str(
        "}\n\nimpl Message {\n    /// The id the frame carries before the message.\n    pub fn id(&self) -> u16 {\n        match self {\n",
    );
    for (id, name) in &by_id {
        let _ = writeln!(out, "            Self::{name}(_) => {id}u16,");
    }
    out.push_str(
        "        }\n    }\n\n    /// The class's name, for logs.\n    pub fn name(&self) -> &'static str {\n        match self {\n",
    );
    for (_, name) in &by_id {
        let _ = writeln!(out, "            Self::{name}(_) => \"{name}\",");
    }
    out.push_str("        }\n    }\n\n    /// The message's bytes: its id and then its body.\n    pub fn encode(&self) -> Vec<u8> {\n        let mut w = Writer::default();\n        w.u16(self.id());\n        match self {\n");
    for (_, name) in &by_id {
        let _ = writeln!(out, "            Self::{name}(v) => v.encode_body(&mut w),");
    }
    out.push_str("        }\n        w.into_vec()\n    }\n\n    /// Every byte of `payload` must belong to the message.\n    pub fn decode(payload: &[u8]) -> Result<Self> {\n        if payload.len() < 2 {\n            return Err(Error::UnexpectedEnd { want: 2 });\n        }\n        let id = u16::from_be_bytes([payload[0], payload[1]]);\n        let mut c = Cursor::new(&payload[2..]);\n        let value = match id {\n");
    for (id, name) in &by_id {
        let _ = writeln!(
            out,
            "            {id} => Self::{name}({name}::decode_body(&mut c)?),"
        );
    }
    out.push_str("            _ => return Err(Error::UnknownId(id)),\n        };\n        if c.remaining() != 0 {\n            return Err(Error::Leftover(c.remaining()));\n        }\n        Ok(value)\n    }\n\n    /// One `Message` per class, each with default fields, by id.\n    pub fn defaults() -> impl Iterator<Item = Message> {\n        let values: Vec<Message> = vec![\n");
    for (_, name) in &by_id {
        let _ = writeln!(out, "            Self::{name}(Default::default()),");
    }
    out.push_str("        ];\n        values.into_iter()\n    }\n}\n");
}

/// A field name as Rust allows it: keywords become raw identifiers.
fn ident(name: &str) -> String {
    const KEYWORDS: &[&str] = &[
        "as", "async", "await", "box", "break", "const", "continue", "dyn", "else", "enum",
        "extern", "false", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "match", "mod",
        "move", "mut", "pub", "ref", "return", "static", "struct", "trait", "true", "try", "type",
        "unsafe", "use", "where", "while", "yield", "abstract", "become", "do", "final", "macro",
        "override", "priv", "typeof", "unsized", "virtual",
    ];
    if KEYWORDS.contains(&name) {
        format!("r#{name}")
    } else {
        name.into()
    }
}
