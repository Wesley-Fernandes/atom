use atom_compiler::compile_script;

fn main() {
    let arg = std::env::args().nth(1).expect("source");
    let source = std::fs::read_to_string(&arg).unwrap_or(arg);
    let source = source.trim_start_matches('\u{feff}');
    let info = compile_script(source).expect("compila");
    println!("{}", info.disassemble());
}
