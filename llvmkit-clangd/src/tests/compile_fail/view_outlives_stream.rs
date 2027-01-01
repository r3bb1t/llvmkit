use llvmkit_clangd::{LanguageOptions, lex_owned};

fn main() {
    let view = {
        let stream = lex_owned(String::from("int main();"), &LanguageOptions::default()).unwrap();
        stream.front()
    };
    println!("{view}");
}
