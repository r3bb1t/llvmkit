#[path = "tables/characters.rs"]
mod characters;
#[path = "tables/language.rs"]
mod language;
#[path = "tables/tokens.rs"]
mod tokens;

use std::fs;
use std::io;
use std::path::PathBuf;

struct Tables {
    root: PathBuf,
    output: PathBuf,
}

impl Tables {
    fn read(&self, relative: &str) -> io::Result<String> {
        let path = self.root.join(relative);
        println!("cargo:rerun-if-changed={}", path.display());
        fs::read_to_string(&path)
            .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))
    }

    fn write(&self, name: &str, data: impl AsRef<[u8]>) -> io::Result<()> {
        let path = self.output.join(name);
        fs::write(&path, data)
            .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))
    }
}

pub(super) fn generate() -> io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build");
    let tables = Tables {
        root: PathBuf::from("tablegen/llvm-23.1.8"),
        output: std::env::var_os("OUT_DIR")
            .ok_or_else(|| io::Error::other("Cargo did not provide OUT_DIR"))?
            .into(),
    };
    tokens::generate(&tables)?;
    characters::generate(&tables)?;
    language::generate(&tables)?;
    Ok(())
}
