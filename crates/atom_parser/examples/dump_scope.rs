use atom_parser::{parse, analyze_scopes, SourceKind};

fn main() {
    for src in [
        "function f(x){ var x = 5; return x; }",
        "function f(x){ x; var x; }",
    ] {
        let alloc = oxc_allocator::Allocator::default();
        let parsed = parse(&alloc, src, SourceKind::Script).unwrap();
        let a = analyze_scopes(&parsed.program);
        println!("=== {src}\n{a}");
    }
}
