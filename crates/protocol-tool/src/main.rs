//! `orbiter-protocol`: reads DarkOrbit's game protocol out of the official client's files.
//!
//! The client is a Unity IL2CPP build: `global-metadata.dat` names every message class and field,
//! and `GameAssembly.dll` holds the field types and offsets and the compiled `read` methods,
//! which give the wire order and how each number is scrambled. `extract` writes all of it as a
//! spec for `crates/protocol`; `inspect` shows one class. Only reads those files; never runs the
//! client.

mod analyze;
mod binary;
mod metadata;
mod spec;
mod unity;
mod xml;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

use iced_x86::{Formatter, IntelFormatter};

use crate::binary::Binary;
use crate::metadata::Metadata;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Writes the protocol spec, read from the client, for `crates/protocol`.
    Extract {
        /// The client folder, with GameAssembly.dll and DarkOrbit_Data.
        client: PathBuf,
        /// Where to write the spec; standard output if left out.
        #[arg(long, short)]
        out: Option<PathBuf>,
    },
    /// Writes the data Orbiter bundles from the client's XML files: `npc_names.json` (from
    /// `game.xml`), `map_names.json` and `map_scales.json` (from `maps-config.xml`) and
    /// `npc_spawns.json` (from `spacemap-config.xml`).
    Data {
        /// The client folder, with DarkOrbit_Data.
        client: PathBuf,
        /// The folder to write them to, like `crates/server/src/game/data`.
        out: PathBuf,
    },
    /// Prints a text (`TextAsset`) of an asset bundle, like `game` of `xml_assets_all.bundle`.
    Text {
        /// The bundle file.
        bundle: PathBuf,
        /// The text's name, without `.xml`.
        name: String,
    },
    /// Shows a class from the client: its parent, fields and methods.
    Inspect {
        /// The client folder, with GameAssembly.dll and DarkOrbit_Data.
        client: PathBuf,
        /// The class's name, like `VersionRequest`.
        class: String,
        /// Also disassemble these methods, like `read`.
        #[arg(long)]
        disassemble: Vec<String>,
        /// Also show what the extractor reads from `read`: fields, reader calls, direct calls.
        #[arg(long)]
        events: bool,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Extract { client, out } => {
            let spec = spec::extract(&load_metadata(&client)?, &load_binary(&client)?)?;
            write(out, &(serde_json::to_string_pretty(&spec)? + "\n"))
        }
        Command::Data { client, out } => {
            let path = client.join(XML_BUNDLE);
            let bytes =
                std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
            let files = unity::unpack(&bytes)?;
            let text = |name| {
                unity::text_asset(&files, name)?
                    .with_context(|| format!("no {name}.xml in the bundle"))
            };
            let npcs = xml::npc_names(text("game")?);
            let maps = xml::map_names(text("maps-config")?);
            let scales = xml::map_scales(text("maps-config")?);
            let spawns = xml::npc_spawns(text("spacemap-config")?);
            anyhow::ensure!(
                !npcs.is_empty() && !maps.is_empty() && !spawns.is_empty(),
                "no NPCs, maps or spawns"
            );
            for (file, names) in [("npc_names.json", npcs), ("map_names.json", maps)] {
                let text = serde_json::to_string_pretty(&names)? + "\n";
                write(Some(out.join(file)), &text)?;
            }
            let text = serde_json::to_string_pretty(&scales)? + "\n";
            write(Some(out.join("map_scales.json")), &text)?;
            let text = serde_json::to_string_pretty(&spawns)? + "\n";
            write(Some(out.join("npc_spawns.json")), &text)
        }
        Command::Text { bundle, name } => {
            let bytes =
                std::fs::read(&bundle).with_context(|| format!("reading {}", bundle.display()))?;
            let files = unity::unpack(&bytes)?;
            print!(
                "{}",
                unity::text_asset(&files, &name)?.context("no such text")?
            );
            Ok(())
        }
        Command::Inspect {
            client,
            class,
            disassemble,
            events,
        } => inspect(&client, &class, &disassemble, events),
    }
}

/// The bundle of the client's XML files (Unity addressables), in a client folder.
const XML_BUNDLE: &str = "DarkOrbit_Data/StreamingAssets/aa/BuildTarget/xml_assets_all.bundle";

/// `text` written to `out`, or to standard output.
fn write(out: Option<PathBuf>, text: &str) -> Result<()> {
    match out {
        Some(path) => {
            std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
        }
        None => {
            print!("{text}");
            Ok(())
        }
    }
}

fn inspect(client: &Path, class: &str, disassemble: &[String], events: bool) -> Result<()> {
    let metadata = load_metadata(client)?;
    let binary = load_binary(client)?;
    println!(
        "{} images, {} types, {} methods, {} fields",
        metadata.images.len(),
        metadata.types.len(),
        metadata.methods.len(),
        metadata.fields.len()
    );
    let (index, ty) = metadata
        .type_named(class)
        .with_context(|| format!("no class named {class}"))?;
    let image = metadata.image_of(index).map_or("?", |i| i.name.as_str());
    println!(
        "\n{}.{} (type #{index}, token {:#x}, in {image}, parent type index {})",
        ty.namespace, ty.name, ty.token, ty.parent
    );
    println!("fields:");
    let registration = binary.registration(metadata.types.len())?;
    let offsets = binary.field_offsets(&registration, index, ty.field_count)?;
    for (field, offset) in metadata.fields_of(ty).iter().zip(offsets) {
        let kind = binary.type_at(&registration, field.type_index)?;
        println!("  {:32} at {offset:#x}  {kind:?}", field.name);
    }
    let image = metadata.image_of(index).context("the class's assembly")?;
    let module = binary.code_module(&image.name)?;
    println!(
        "methods ({} in {}'s code module):",
        module.method_pointers.len(),
        image.name
    );
    for method in metadata.methods_of(ty) {
        let address = module.method_address(method.token);
        println!(
            "  {:32} token {:#010x}, {} parameters, code at {}",
            method.name,
            method.token,
            method.parameter_count,
            address.map_or("-".into(), |a| format!("{a:#010x}"))
        );
    }
    if events {
        let read = metadata
            .methods_of(ty)
            .iter()
            .find(|m| m.name == "read")
            .context("no read")?;
        let address = module.method_address(read.token).context("no code")?;
        println!("\nevents of read:");
        for event in analyze::events(&binary.disassemble(address, 20_000)?, address.into()) {
            println!("  {event:x?}");
        }
    }
    let mut formatter = IntelFormatter::new();
    for name in disassemble {
        let method = metadata
            .methods_of(ty)
            .iter()
            .find(|m| &m.name == name)
            .with_context(|| format!("no method {name}"))?;
        let address = module.method_address(method.token).context("no code")?;
        println!("\n{class}.{name} at {address:#010x}:");
        for instruction in binary.disassemble(address, 400)? {
            let mut text = String::new();
            formatter.format(&instruction, &mut text);
            println!("  {:08x}  {text}", instruction.ip());
        }
    }
    Ok(())
}

fn load_binary(client: &Path) -> Result<Binary> {
    let path = client.join("GameAssembly.dll");
    let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
    Binary::parse(bytes)
}

fn load_metadata(client: &Path) -> Result<Metadata> {
    let path = client.join("DarkOrbit_Data/il2cpp_data/Metadata/global-metadata.dat");
    let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
    Metadata::parse(bytes)
}
