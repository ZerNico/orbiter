//! Reads Unity's IL2CPP `global-metadata.dat`, version 31: the names of every type, field and
//! method of the game's C#, without its code. Layouts follow Il2CppDumper (MIT, Perfare).

use anyhow::{Context, Result, bail, ensure};

const SANITY: u32 = 0xFAB1_1BAF;
const VERSION: i32 = 31;

pub struct Metadata {
    bytes: Vec<u8>,
    strings: Table,
    field_defaults: Table,
    default_data: Table,
    pub images: Vec<Image>,
    pub types: Vec<TypeDef>,
    pub methods: Vec<MethodDef>,
    pub fields: Vec<FieldDef>,
}

#[derive(Clone, Copy)]
struct Table {
    offset: usize,
    size: usize,
}

pub struct Image {
    pub name: String,
    pub type_start: usize,
    pub type_count: usize,
}

pub struct TypeDef {
    pub name: String,
    pub namespace: String,
    /// Index into the binary's type table, not into `types`; -1 for none.
    pub declaring_type: i32,
    /// Index into the binary's type table, not into `types`; -1 for none.
    pub parent: i32,
    pub field_start: usize,
    pub field_count: usize,
    pub method_start: usize,
    pub method_count: usize,
    pub token: u32,
}

pub struct MethodDef {
    pub name: String,
    pub token: u32,
    pub parameter_count: u16,
}

pub struct FieldDef {
    pub name: String,
    /// Index into the binary's type table.
    pub type_index: i32,
}

impl Metadata {
    pub fn parse(bytes: Vec<u8>) -> Result<Self> {
        let mut header = Reader::at(&bytes, 0);
        ensure!(header.u32()? == SANITY, "not an IL2CPP metadata file");
        let version = header.i32()?;
        if version != VERSION {
            bail!("metadata version {version}; this tool reads version {VERSION}");
        }
        // The header is a list of (offset, size) pairs, one per table, in this order.
        let mut tables = Vec::new();
        for _ in 0..31 {
            let offset = header.u32()? as usize;
            let size = header.i32()? as usize;
            ensure!(
                offset + size <= bytes.len(),
                "a table runs past the end of the file"
            );
            tables.push(Table { offset, size });
        }
        let [
            _literals,
            _literal_data,
            strings,
            _events,
            _properties,
            methods,
            _parameter_defaults,
            field_defaults,
            default_data,
            ..,
        ] = tables[..]
        else {
            unreachable!()
        };
        let (fields, types, images) = (tables[11], tables[19], tables[20]);

        let mut metadata = Self {
            strings,
            field_defaults,
            default_data,
            images: Vec::new(),
            types: Vec::new(),
            methods: Vec::new(),
            fields: Vec::new(),
            bytes: Vec::new(),
        };
        metadata.bytes = bytes;
        metadata.images = metadata.records(images, 40, |m, r| {
            let name = m.string(r.u32()?)?;
            let _assembly = r.i32()?;
            let type_start = r.i32()? as usize;
            let type_count = r.u32()? as usize;
            let _exported = (r.i32()?, r.u32()?);
            Ok(Image {
                name,
                type_start,
                type_count,
            })
        })?;
        metadata.types = metadata.records(types, 88, |m, r| {
            let name = m.string(r.u32()?)?;
            let namespace = m.string(r.u32()?)?;
            let _byval_type = r.i32()?;
            let declaring_type = r.i32()?;
            let parent = r.i32()?;
            let _element_type = r.i32()?;
            let _generic_container = r.i32()?;
            let _flags = r.u32()?;
            let field_start = r.i32()? as usize;
            let method_start = r.i32()? as usize;
            r.skip(6 * 4)?; // events, properties, nested types, interfaces, vtable, offsets
            let method_count = r.u16()? as usize;
            let _property_count = r.u16()?;
            let field_count = r.u16()? as usize;
            r.skip(5 * 2 + 4)?; // the other counts, then the bitfield
            let token = r.u32()?;
            Ok(TypeDef {
                name,
                namespace,
                declaring_type,
                parent,
                field_start,
                field_count,
                method_start,
                method_count,
                token,
            })
        })?;
        metadata.methods = metadata.records(methods, 36, |m, r| {
            let name = m.string(r.u32()?)?;
            let _declaring_type = r.i32()?;
            let _return_type = r.i32()?;
            let _return_parameter_token = r.i32()?;
            let _parameter_start = r.i32()?;
            let _generic_container = r.i32()?;
            let token = r.u32()?;
            let _flags = (r.u16()?, r.u16()?, r.u16()?);
            let parameter_count = r.u16()?;
            Ok(MethodDef {
                name,
                token,
                parameter_count,
            })
        })?;
        metadata.fields = metadata.records(fields, 12, |m, r| {
            let name = m.string(r.u32()?)?;
            let type_index = r.i32()?;
            Ok(FieldDef { name, type_index })
        })?;
        Ok(metadata)
    }

    pub fn type_named(&self, name: &str) -> Option<(usize, &TypeDef)> {
        self.types.iter().enumerate().find(|(_, t)| t.name == name)
    }

    /// A type's fields; a type without any has -1 as its start.
    pub fn fields_of(&self, ty: &TypeDef) -> &[FieldDef] {
        self.fields
            .get(ty.field_start..ty.field_start.wrapping_add(ty.field_count))
            .unwrap_or_default()
    }

    /// A type's methods; a type without any has -1 as its start.
    pub fn methods_of(&self, ty: &TypeDef) -> &[MethodDef] {
        self.methods
            .get(ty.method_start..ty.method_start.wrapping_add(ty.method_count))
            .unwrap_or_default()
    }

    /// The image (assembly) a type belongs to.
    pub fn image_of(&self, type_index: usize) -> Option<&Image> {
        self.images
            .iter()
            .find(|i| (i.type_start..i.type_start + i.type_count).contains(&type_index))
    }

    /// The protocol hash, the constant `DarkOrbit.VersionHash.VERSION_HASH`.
    pub fn protocol_hash(&self) -> Result<String> {
        let (_, ty) = self
            .types
            .iter()
            .enumerate()
            .find(|(_, t)| t.namespace == "DarkOrbit" && t.name == "VersionHash")
            .context("no DarkOrbit.VersionHash class")?;
        let field = (ty.field_start..ty.field_start + ty.field_count)
            .find(|&f| self.fields[f].name == "VERSION_HASH")
            .context("no VersionHash.VERSION_HASH")?;
        // Il2CppFieldDefaultValue { fieldIndex, typeIndex, dataIndex }.
        let data = (0..self.field_defaults.size / 12)
            .map(|i| Reader::at(&self.bytes, self.field_defaults.offset + i * 12))
            .find_map(|mut r| {
                (r.i32().ok()? as usize == field).then(|| {
                    r.i32().ok()?;
                    r.i32().ok()
                })?
            })
            .context("VERSION_HASH has no value")? as usize;
        // A string constant is its length, compressed and zigzag-signed, then UTF-8.
        let mut r = Reader::at(&self.bytes, self.default_data.offset + data);
        let encoded = match r.take::<1>()?[0] {
            b if b & 0x80 == 0 => u32::from(b),
            b if b & 0xc0 == 0x80 => (u32::from(b & 0x3f) << 8) | u32::from(r.take::<1>()?[0]),
            _ => bail!("VERSION_HASH is implausibly long"),
        };
        let length = ((encoded >> 1) as i32 ^ -((encoded & 1) as i32)) as usize;
        let start = r.at;
        let bytes = self
            .bytes
            .get(start..start + length)
            .context("VERSION_HASH runs past the end")?;
        let hash = String::from_utf8_lossy(bytes).into_owned();
        ensure!(
            hash.len() == 32 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "VERSION_HASH is {hash:?}, not a 32-character hash"
        );
        Ok(hash)
    }

    fn records<T>(
        &self,
        table: Table,
        size: usize,
        read: impl Fn(&Self, &mut Reader) -> Result<T>,
    ) -> Result<Vec<T>> {
        ensure!(
            table.size.is_multiple_of(size),
            "a table's size isn't a multiple of its record size"
        );
        (0..table.size / size)
            .map(|i| read(self, &mut Reader::at(&self.bytes, table.offset + i * size)))
            .collect()
    }

    fn string(&self, index: u32) -> Result<String> {
        let start = self.strings.offset + index as usize;
        let end = self.bytes[start..self.strings.offset + self.strings.size]
            .iter()
            .position(|&b| b == 0)
            .context("unterminated string")?;
        Ok(String::from_utf8_lossy(&self.bytes[start..start + end]).into_owned())
    }
}

/// Little-endian reads from a byte slice.
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn at(bytes: &'a [u8], at: usize) -> Self {
        Self { bytes, at }
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N]> {
        let slice = self
            .bytes
            .get(self.at..self.at + N)
            .context("read past the end")?;
        self.at += N;
        Ok(slice.try_into().expect("the slice has N bytes"))
    }

    pub fn skip(&mut self, n: usize) -> Result<()> {
        ensure!(self.at + n <= self.bytes.len(), "skip past the end");
        self.at += n;
        Ok(())
    }

    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take()?))
    }

    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take()?))
    }

    pub fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.take()?))
    }
}
