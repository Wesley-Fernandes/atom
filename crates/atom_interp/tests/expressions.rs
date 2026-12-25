//! BC-03: literais, operadores e coerções primitivas.
//!
//! Cada expectativa foi conferida com o Node v26.15.0. As expressões evitam
//! identificadores (ambiente/escopo chega nas BC-04/BC-05); `NaN` e
//! `Infinity` são escritos como `0 / 0` e `1 / 0`.

use atom_compiler::compile_expression;
use atom_interp::Interpreter;
use atom_objects::string_units;
use atom_value::Value;

fn run(source: &str) -> (Value, Interpreter) {
    let function = compile_expression(source).unwrap_or_else(|error| {
        panic!("{source} deveria compilar: {error}");
    });
    let mut interpreter = Interpreter::new();
    let value = interpreter
        .run(function)
        .unwrap_or_else(|error| panic!("{source} deveria executar: {error}"));
    (value, interpreter)
}

fn number(source: &str) -> f64 {
    let (value, _) = run(source);
    value
        .as_f64()
        .unwrap_or_else(|_| panic!("{source} deveria devolver número"))
}

fn text(source: &str) -> String {
    let (value, interpreter) = run(source);
    let units = string_units(interpreter.heap(), value)
        .unwrap_or_else(|_| panic!("{source} deveria devolver string"));
    String::from_utf16(&units).expect("string UTF-16 válida")
}

fn boolean(source: &str) -> bool {
    let (value, _) = run(source);
    assert!(
        value == Value::TRUE || value == Value::FALSE,
        "{source} deveria devolver booleano"
    );
    value == Value::TRUE
}

fn assert_nan(source: &str) {
    assert!(number(source).is_nan(), "{source} deveria ser NaN");
}

#[test]
fn arithmetic_and_numeric_coercions_match_node() {
    assert_eq!(number("true + true"), 2.0);
    assert_eq!(number("null + 1"), 1.0);
    assert_nan("undefined + 1");
    assert_eq!(number("\"5\" - 2"), 3.0);
    assert_eq!(number("\"5\" * \"2\""), 10.0);
    assert_eq!(number("\"10\" / 4"), 2.5);
    assert_eq!(number("\"7\" % 4"), 3.0);
    assert_nan("5 % 0");
    assert_eq!(number("1 / 0"), f64::INFINITY);
    assert_eq!(number("1 / -0"), f64::NEG_INFINITY);
    assert_nan("0 / 0");
    assert_eq!(number("\"0x10\" - 0"), 16.0);
    assert_eq!(number("\" 42 \" * 1"), 42.0);
    assert_eq!(number("\"\" * 1"), 0.0);
    assert_eq!(number("\"Infinity\" * 1"), f64::INFINITY);
    assert_eq!(number("\"-Infinity\" * 1"), f64::NEG_INFINITY);
    assert_nan("\"abc\" * 1");
}

#[test]
fn exponentiation_edge_cases_match_node() {
    assert_eq!(number("2 ** 10"), 1024.0);
    assert_eq!(number("(-2) ** 3"), -8.0);
    assert_nan("(-2) ** 0.5");
    assert_eq!(number("0 ** 0"), 1.0);
    assert_eq!(number("(0 / 0) ** 0"), 1.0);
    assert_nan("1 ** (1 / 0)");
    assert_nan("(-1) ** (1 / 0)");
    assert_eq!(number("0 ** -1"), f64::INFINITY);
    assert_eq!(number("(-0) ** -3"), f64::NEG_INFINITY);
    assert_eq!(number("(-0) ** -2"), f64::INFINITY);
    assert_eq!(number("(-(1 / 0)) ** 0.5"), f64::INFINITY);
    assert_eq!(number("(-(1 / 0)) ** 3"), f64::NEG_INFINITY);
    assert_eq!(number("2 ** (1 / 0)"), f64::INFINITY);
    assert_eq!(number("0.5 ** (1 / 0)"), 0.0);
    assert_eq!(number("2 ** (-(1 / 0))"), 0.0);
    assert_eq!(number("0.5 ** (-(1 / 0))"), f64::INFINITY);
}

#[test]
fn bitwise_and_shift_operators_match_node() {
    assert_eq!(number("\"5\" | 2"), 7.0);
    assert_eq!(number("5 & 3"), 1.0);
    assert_eq!(number("5 ^ 3"), 6.0);
    assert_eq!(number("~5"), -6.0);
    assert_eq!(number("1 << 31"), -2_147_483_648.0);
    assert_eq!(number("-1 >>> 0"), 4_294_967_295.0);
    assert_eq!(number("-8 >> 1"), -4.0);
    assert_eq!(number("4294967296 | 0"), 0.0);
    assert_eq!(number("2147483648 | 0"), -2_147_483_648.0);
    assert_eq!(number("\"abc\" | 0"), 0.0);
    assert_eq!(number("1.9 | 0"), 1.0);
    assert_eq!(number("-1.9 | 0"), -1.0);
    assert_eq!(number("1 << 32"), 1.0);
}

#[test]
fn comparisons_and_equality_match_node() {
    assert!(boolean("\"10\" < \"9\""));
    assert!(!boolean("\"10\" < 9"));
    assert!(boolean("\"a\" < \"b\""));
    assert!(boolean("\"abc\" <= \"abc\""));
    assert!(boolean("null >= 0"));
    assert!(!boolean("null > 0"));
    assert!(boolean("undefined == null"));
    assert!(!boolean("undefined === null"));
    assert!(!boolean("(0 / 0) === (0 / 0)"));
    assert!(boolean("(0 / 0) !== (0 / 0)"));
    assert!(boolean("-0 === 0"));
    assert!(boolean("\"1\" == 1"));
    assert!(!boolean("\"1\" === 1"));
    assert!(boolean("\"\" == 0"));
    assert!(boolean("\" \\n \" == 0"));
    assert!(boolean("0 == false"));
    assert!(!boolean("\"true\" == true"));
    assert!(boolean("\"1\" == true"));
    assert!(!boolean("1 != \"1\""));
    assert!(boolean("1 !== \"1\""));
    assert!(!boolean("null == false"));
    assert!(!boolean("undefined == 0"));
    assert!(boolean("1 < 2 < 3"));
    assert!(!boolean("3 > 2 > 1"));
    assert!(boolean("\"2\" > 1"));
    assert!(!boolean("(0 / 0) < 1"));
    assert!(!boolean("(0 / 0) >= 1"));
    assert!(boolean("\"\\u{1F600}\" > \"z\""));
    assert!(boolean("(\"a\" + \"b\") === \"ab\""));
}

#[test]
fn unary_operators_match_node() {
    assert_eq!(text("typeof (void 0)"), "undefined");
    assert_eq!(text("typeof null"), "object");
    assert_eq!(text("typeof true"), "boolean");
    assert_eq!(text("typeof 1"), "number");
    assert_eq!(text("typeof \"x\""), "string");
    assert_eq!(text("typeof (0 / 0)"), "number");

    assert!(boolean("!\"\""));
    assert!(!boolean("!\"x\""));
    assert!(boolean("!0"));
    assert!(boolean("!-0"));
    assert!(boolean("!(0 / 0)"));
    assert!(boolean("!null"));
    assert!(boolean("!undefined"));

    assert_eq!(number("+true"), 1.0);
    assert_eq!(number("+null"), 0.0);
    assert_nan("+undefined");
    assert_eq!(number("+\" 0x10 \""), 16.0);
    assert_eq!(number("+\"Infinity\""), f64::INFINITY);
    assert_eq!(number("+\"-Infinity\""), f64::NEG_INFINITY);
    assert_eq!(number("+\"1e3\""), 1000.0);
    assert_eq!(number("-\"3\""), -3.0);
    assert_eq!(number("+true"), 1.0);
    assert_eq!(number("-true"), -1.0);
    assert_eq!(number("~~\"5.9\""), 5.0);
    let (value, _) = run("void 0");
    assert_eq!(value, Value::UNDEFINED);
}

#[test]
fn logical_conditional_and_sequence_match_node() {
    assert_eq!(text("0 || \"x\""), "x");
    assert_eq!(text("\"\" || \"fallback\""), "fallback");
    assert_eq!(number("1 && 2"), 2.0);
    assert_eq!(number("0 && 2"), 0.0);
    assert_eq!(number("null ?? 7"), 7.0);
    assert_eq!(number("0 ?? 7"), 0.0);
    let (value, _) = run("undefined ?? null");
    assert!(value.is_null());
    assert_eq!(text("1 ? \"a\" : \"b\""), "a");
    assert_eq!(text("0 ? \"a\" : \"b\""), "b");
    assert_eq!(text("(1, 2, \"s\")"), "s");
}

#[test]
fn strings_and_number_to_string_match_node() {
    assert_eq!(text("\"1\" + 2"), "12");
    assert_eq!(text("1 + \"2\""), "12");
    assert_eq!(text("\"\\u00e9\" + \"\\u{1F600}\""), "é😀");
    assert_eq!(text("1e21 + \"\""), "1e+21");
    assert_eq!(text("-0 + \"\""), "0");
    assert_eq!(text("(0 / 0) + \"\""), "NaN");
    assert_eq!(text("(1 / 0) + \"\""), "Infinity");
    assert_eq!(text("1 / 3 + \"\""), "0.3333333333333333");
    assert_eq!(text("0.1 + 0.2 + \"\""), "0.30000000000000004");
    assert_eq!(text("100 + \"\""), "100");
    assert_eq!(text("true + \"\""), "true");
    assert_eq!(text("null + \"\""), "null");
    assert_eq!(text("undefined + \"\""), "undefined");
    assert_eq!(text("\"\" + 1e-7"), "1e-7");
    assert_eq!(text("1e20 + \"\""), "100000000000000000000");
    assert_eq!(text("5e-324 + \"\""), "5e-324");
    assert_eq!(
        text("123456789012345680000 + \"\""),
        "123456789012345680000"
    );
}
