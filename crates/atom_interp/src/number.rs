//! Conversões entre números e strings UTF-16 conforme ECMAScript (BC-03).
//!
//! `number_to_string` segue a regra `Number::toString` (dígitos mais curtos que
//! recompõem o double, com notação decimal ou exponencial nos limites da
//! especificação). `parse_string_number` implementa `StringNumericLiteral`
//! (espaços, `Infinity`, prefixos bin/oct/hex e decimal).

/// Converte um número para texto conforme `Number::toString` (base 10).
pub(crate) fn number_to_string(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value == 0.0 {
        return "0".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if value < 0.0 {
        let mut out = String::from("-");
        out.push_str(&number_to_string(-value));
        return out;
    }
    let formatted = format!("{value:e}");
    let (mantissa, exponent_text) = formatted
        .split_once('e')
        .expect("formato LowerExp sempre contém expoente");
    let exponent: i32 = exponent_text
        .parse()
        .expect("expoente decimal válido em LowerExp");
    let mut digits = String::with_capacity(mantissa.len());
    for ch in mantissa.chars() {
        if ch != '.' {
            digits.push(ch);
        }
    }
    let k = digits.len() as i32;
    let n = exponent + 1;
    if k <= n && n <= 21 {
        let mut out = digits;
        out.extend(std::iter::repeat_n('0', (n - k) as usize));
        out
    } else if 0 < n && n <= 21 {
        let split = n as usize;
        let mut out = String::with_capacity(digits.len() + 1);
        out.push_str(&digits[..split]);
        out.push('.');
        out.push_str(&digits[split..]);
        out
    } else if -6 < n && n <= 0 {
        let mut out = String::from("0.");
        out.extend(std::iter::repeat_n('0', (-n) as usize));
        out.push_str(&digits);
        out
    } else if k == 1 {
        let exp = n - 1;
        if exp >= 0 {
            format!("{digits}e+{exp}")
        } else {
            format!("{digits}e{exp}")
        }
    } else {
        let exp = n - 1;
        let mut out = String::with_capacity(digits.len() + 6);
        out.push_str(&digits[..1]);
        out.push('.');
        out.push_str(&digits[1..]);
        if exp >= 0 {
            out.push_str(&format!("e+{exp}"));
        } else {
            out.push_str(&format!("e{exp}"));
        }
        out
    }
}

fn is_whitespace(unit: u16) -> bool {
    matches!(
        unit,
        0x0009..=0x000D
            | 0x0020
            | 0x00A0
            | 0x1680
            | 0x2000..=0x200A
            | 0x2028
            | 0x2029
            | 0x202F
            | 0x205F
            | 0x3000
            | 0xFEFF
    )
}

fn is_digit(unit: u16) -> bool {
    (u16::from(b'0')..=u16::from(b'9')).contains(&unit)
}

fn digit_value(unit: u16) -> Option<u32> {
    match unit {
        u if (u16::from(b'0')..=u16::from(b'9')).contains(&u) => {
            Some(u32::from(u - u16::from(b'0')))
        }
        u if (u16::from(b'a')..=u16::from(b'f')).contains(&u) => {
            Some(u32::from(u - u16::from(b'a')) + 10)
        }
        u if (u16::from(b'A')..=u16::from(b'F')).contains(&u) => {
            Some(u32::from(u - u16::from(b'A')) + 10)
        }
        _ => None,
    }
}

fn parse_radix(units: &[u16], radix: u32) -> f64 {
    if units.is_empty() {
        return f64::NAN;
    }
    let mut exact: u128 = 0;
    let mut overflowed = false;
    let mut approximate = 0.0_f64;
    for &unit in units {
        let Some(digit) = digit_value(unit) else {
            return f64::NAN;
        };
        if digit >= radix {
            return f64::NAN;
        }
        if overflowed {
            approximate = approximate * f64::from(radix) + f64::from(digit);
        } else {
            match exact
                .checked_mul(u128::from(radix))
                .and_then(|value| value.checked_add(u128::from(digit)))
            {
                Some(value) => exact = value,
                None => {
                    overflowed = true;
                    approximate = exact as f64 * f64::from(radix) + f64::from(digit);
                }
            }
        }
    }
    if overflowed {
        approximate
    } else {
        exact as f64
    }
}

fn parse_decimal(units: &[u16]) -> f64 {
    const INFINITY_UNITS: [u16; 8] = [
        b'I' as u16,
        b'n' as u16,
        b'f' as u16,
        b'i' as u16,
        b'n' as u16,
        b'i' as u16,
        b't' as u16,
        b'y' as u16,
    ];
    let len = units.len();
    let mut index = 0;
    let mut negative = false;
    if index < len && (units[index] == u16::from(b'+') || units[index] == u16::from(b'-')) {
        negative = units[index] == u16::from(b'-');
        index += 1;
    }
    if units[index..] == INFINITY_UNITS {
        return if negative {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    let mut integer_digits = 0;
    while index < len && is_digit(units[index]) {
        index += 1;
        integer_digits += 1;
    }
    let mut fraction_digits = 0;
    if index < len && units[index] == u16::from(b'.') {
        index += 1;
        while index < len && is_digit(units[index]) {
            index += 1;
            fraction_digits += 1;
        }
    }
    if integer_digits == 0 && fraction_digits == 0 {
        return f64::NAN;
    }
    if index < len && (units[index] == u16::from(b'e') || units[index] == u16::from(b'E')) {
        index += 1;
        if index < len && (units[index] == u16::from(b'+') || units[index] == u16::from(b'-')) {
            index += 1;
        }
        let mut exponent_digits = 0;
        while index < len && is_digit(units[index]) {
            index += 1;
            exponent_digits += 1;
        }
        if exponent_digits == 0 {
            return f64::NAN;
        }
    }
    if index != len {
        return f64::NAN;
    }
    let mut text = String::with_capacity(len);
    for &unit in units {
        if unit > 0x7F {
            return f64::NAN;
        }
        text.push(char::from(unit as u8));
    }
    text.parse::<f64>().unwrap_or(f64::NAN)
}

/// Converte uma string UTF-16 em número conforme `ToNumber` de string.
pub(crate) fn parse_string_number(units: &[u16]) -> f64 {
    let mut start = 0;
    let mut end = units.len();
    while start < end && is_whitespace(units[start]) {
        start += 1;
    }
    while end > start && is_whitespace(units[end - 1]) {
        end -= 1;
    }
    let trimmed = &units[start..end];
    if trimmed.is_empty() {
        return 0.0;
    }
    if trimmed.len() >= 2 && trimmed[0] == u16::from(b'0') {
        let radix = match trimmed[1] {
            unit if unit == u16::from(b'x') || unit == u16::from(b'X') => Some(16),
            unit if unit == u16::from(b'b') || unit == u16::from(b'B') => Some(2),
            unit if unit == u16::from(b'o') || unit == u16::from(b'O') => Some(8),
            _ => None,
        };
        if let Some(radix) = radix {
            return parse_radix(&trimmed[2..], radix);
        }
    }
    parse_decimal(trimmed)
}

#[cfg(test)]
mod tests {
    use super::{number_to_string, parse_string_number};

    fn number(text: &str) -> f64 {
        parse_string_number(&text.encode_utf16().collect::<Vec<_>>())
    }

    #[test]
    fn formats_numbers_like_ecmascript() {
        assert_eq!(number_to_string(f64::NAN), "NaN");
        assert_eq!(number_to_string(0.0), "0");
        assert_eq!(number_to_string(-0.0), "0");
        assert_eq!(number_to_string(f64::INFINITY), "Infinity");
        assert_eq!(number_to_string(f64::NEG_INFINITY), "-Infinity");
        assert_eq!(number_to_string(1.0), "1");
        assert_eq!(number_to_string(1.5), "1.5");
        assert_eq!(number_to_string(-0.25), "-0.25");
        assert_eq!(number_to_string(1e20), "100000000000000000000");
        assert_eq!(number_to_string(1e21), "1e+21");
        assert_eq!(number_to_string(1e-6), "0.000001");
        assert_eq!(number_to_string(1e-7), "1e-7");
        assert_eq!(
            number_to_string(123456789012345680000.0),
            "123456789012345680000"
        );
        assert_eq!(number_to_string(5e-324), "5e-324");
        assert_eq!(number_to_string(f64::MAX), "1.7976931348623157e+308");
    }

    #[test]
    fn parses_ecmascript_numeric_strings() {
        assert_eq!(number(""), 0.0);
        assert_eq!(number(" \t\n\u{00A0} "), 0.0);
        assert_eq!(number("42"), 42.0);
        assert_eq!(number("+17.5"), 17.5);
        assert_eq!(number("5."), 5.0);
        assert_eq!(number(".5"), 0.5);
        assert_eq!(number("1e3"), 1000.0);
        assert_eq!(number("1E-3"), 0.001);
        assert_eq!(number("Infinity"), f64::INFINITY);
        assert_eq!(number("-Infinity"), f64::NEG_INFINITY);
        assert_eq!(number("0x1f"), 31.0);
        assert_eq!(number("0b101"), 5.0);
        assert_eq!(number("0o17"), 15.0);
        assert_eq!(number("0x20000000000001"), 9007199254740992.0);
        assert!(number("-0").is_sign_negative());
        for invalid in ["0x", "0x1g", "1px", "1_0", "--1", "inf", "NaN", "+0x1"] {
            assert!(number(invalid).is_nan(), "{invalid} deveria ser NaN");
        }
    }
}
