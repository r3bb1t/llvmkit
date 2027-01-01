use llvmkit_clangd::{LanguageOptions, cook, lex};

fn main() {
    let raw = lex("int main();", &LanguageOptions::default()).unwrap();
    let cooked = cook(&raw);
    let _ = cook(&cooked);
}
