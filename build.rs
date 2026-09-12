use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use erg_common::python_util::{env_magic_number, env_python_version};

/// The standard library, as it sits in the source tree. The release archive carries a
/// copy of it beside the executable, but nothing keeps the two together: a binary moved
/// to `~/.local/bin` on its own has no library at all, and `cargo install` only ever
/// wrote one into the *building* machine's `~/.erg`. So the binary carries its own copy
/// and unpacks it on first use (see `erg_common::env`).
const LIB_DIR: &str = "crates/erg_compiler/lib";

fn main() -> std::io::Result<()> {
    let Some(version) = env_python_version() else {
        panic!("Failed to get python version");
    };
    if version.major != 3 {
        panic!("Python 3 is required");
    }
    println!(
        "cargo:rustc-env=PYTHON_VERSION_MINOR={}",
        version.minor.unwrap_or(11)
    );
    println!(
        "cargo:rustc-env=PYTHON_VERSION_MICRO={}",
        version.micro.unwrap_or(0)
    );
    let magic_number = env_magic_number();
    println!("cargo:rustc-env=PYTHON_MAGIC_NUMBER={magic_number}");
    embed_lib()
}

/// Directories that are not part of the library: a virtualenv, a cache, build metadata.
/// They are gitignored, so they are absent from a published package and from CI, and
/// present in any tree where the Python side has been run once.
fn is_junk_dir(name: &str) -> bool {
    name.starts_with('.')
        || name.ends_with(".egg-info")
        || matches!(name, "__pycache__" | "Scripts" | "Lib")
}

fn is_junk_file(name: &str) -> bool {
    name == "pyvenv.cfg"
        || Path::new(name)
            .extension()
            .is_some_and(|ext| matches!(ext.to_str(), Some("pyc" | "pyo" | "so" | "pyd")))
}

/// Every file of the library, as (path relative to `LIB_DIR`, absolute path), sorted so
/// that the generated table -- and the hash taken over it -- does not depend on the order
/// the file system happens to hand the entries over.
fn collect(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) -> std::io::Result<()> {
    let mut entries = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        if path.is_dir() {
            if !is_junk_dir(&name) {
                collect(&path, &rel, out)?;
            }
        } else if !is_junk_file(&name) {
            out.push((rel, path));
        }
    }
    Ok(())
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn fnv1a(hash: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *hash ^= u64::from(*byte);
        *hash = hash.wrapping_mul(FNV_PRIME);
    }
}

fn embed_lib() -> std::io::Result<()> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(LIB_DIR);
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR is not set"))
        .join("embedded_lib.rs");
    let mut files = vec![];
    if root.is_dir() {
        println!("cargo:rerun-if-changed={}", root.display());
        collect(&root, "", &mut files)?;
    } else if Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("crates")
        .is_dir()
    {
        // Said only from a checkout, where the library is meant to be here. A package
        // published to crates.io holds only its own directory, so `erg_compiler`'s library
        // is legitimately absent there; that build installs it the way it always did,
        // through `erg_compiler`'s own build script, and has no reason to be warned.
        println!("cargo:warning=`{LIB_DIR}` not found; this build carries no standard library");
    }
    // The id names the unpacked copy. It is the content, not the version, because a
    // version does not change while the library is being worked on: keyed by version, a
    // copy unpacked before an edit would go on being used after it.
    let mut hash = FNV_OFFSET;
    let mut file = fs::File::create(&out)?;
    writeln!(
        file,
        "/// Identifies this copy of the library by its content."
    )?;
    writeln!(file, "pub static ID: &str = \"{{ID}}\";")?;
    writeln!(
        file,
        "/// Every file of `{LIB_DIR}`, by its path relative to that directory."
    )?;
    writeln!(file, "pub static FILES: &[(&str, &[u8])] = &[")?;
    for (rel, path) in &files {
        fnv1a(&mut hash, rel.as_bytes());
        fnv1a(&mut hash, &fs::read(path)?);
        writeln!(
            file,
            "    ({rel:?}, include_bytes!({:?})),",
            path.to_string_lossy()
        )?;
    }
    writeln!(file, "];")?;
    drop(file);
    // written last: the hash is only known once every file has been read
    let generated = fs::read_to_string(&out)?.replace("{ID}", &format!("{hash:016x}"));
    fs::write(&out, generated)
}
