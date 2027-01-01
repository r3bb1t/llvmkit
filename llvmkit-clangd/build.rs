#![forbid(unsafe_code)]

#[path = "build/tables.rs"]
mod tables;

fn main() -> std::io::Result<()> {
    tables::generate()
}
