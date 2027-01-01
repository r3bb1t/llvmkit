use llvmkit_clangd::{LanguageOptions, lex};

fn main() {
    let stream = {
        let source = String::from("int main();");
        lex(&source, &LanguageOptions::default()).unwrap()
    };
    println!("{stream}");
}
