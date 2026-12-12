//! D7 guard for caller-supplied block identities. Historical snapshots admit
//! an owner tag, and live lookups also check liveness. A marker cannot justify
//! recovering a raw slot without either check.

use std::path::Path;

#[path = "support/source_files.rs"]
mod source_files;
use source_files::rust_files;

const REMOVED_DOOR: &str = "slot_unchecked_at_marked_boundary";

// Inspect the inherent impls as well as scanning for the old name. Renaming
// the old accessor must not restore an unchecked route to a ValueSlot.
fn block_slot_methods(source: &str) -> Vec<String> {
    let mut methods = Vec::new();
    let mut in_block_id = false;
    let mut signature = String::new();
    for line in source.lines() {
        let line = line.split("//").next().unwrap_or_default();
        if line.starts_with("impl") {
            in_block_id = line.contains(" BlockId<") && !line.contains(" for BlockId<");
        }
        if line.starts_with('}') {
            in_block_id = false;
        }
        if !in_block_id {
            continue;
        }
        if let Some((_, rest)) = line.split_once("fn ") {
            signature.clear();
            signature.push_str(rest);
        } else if !signature.is_empty() {
            signature.push_str(line);
        }
        if let Some((header, _)) = signature.split_once('{') {
            if let Some((_, result)) = header.split_once("->")
                && result.contains("ValueSlot")
            {
                methods.push(header.split(['<', '(']).next().unwrap().trim().to_owned());
            }
            signature.clear();
        }
    }
    methods.sort();
    methods
}

/// llvmkit-specific. LLVM's IR/BasicBlock.h uses pointer identity. Check
/// both the disappearance of the unchecked accessor and the set of checked
/// slot accessors on BlockId, including a renamed synthetic bypass.
#[test]
fn block_id_slot_access_requires_admission() {
    let synthetic = r"
impl<R: ReturnMarker, B: ModuleBrand> BlockId<R, B> {
    fn renamed(self) -> ValueSlot { self.slot }
    fn wrapped(self)
        -> Option<ValueSlot> { Some(self.slot) }
}
";
    assert_eq!(block_slot_methods(synthetic), ["renamed", "wrapped"]);
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut methods = Vec::new();
    for file in rust_files(&src) {
        let source = std::fs::read_to_string(&file).expect("source file reads");
        assert!(
            !source.contains(REMOVED_DOOR),
            "unchecked block ID accessor reintroduced in {}",
            file.display(),
        );
        methods.extend(block_slot_methods(&source));
    }
    methods.sort();
    assert_eq!(methods, ["slot_in", "snapshot_slot_in"]);
}
