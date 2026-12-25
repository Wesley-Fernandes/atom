use std::collections::HashSet;

use atom_objects::{BuiltinHost, HeapCell, HostError, PropertyDescriptor, PropertyKey};
use atom_value::Value;

use crate::helpers::{
    format_number_js, is_bigint, is_string_value, key, set_data_prop, set_fn,
    to_integer_or_infinity, to_length, to_string_units, value_to_utf8,
};

pub fn install_json(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();
    let json = host.alloc_object(host.intrinsics().object_proto)?;
    let guard = host.roots().pin(json);
    set_fn(host, json, "parse", 2, json_parse)?;
    set_fn(host, json, "stringify", 3, json_stringify)?;
    set_data_prop(host, global, "JSON", json, true, false, true)?;
    drop(guard);
    Ok(())
}

struct JsonParser<'a> {
    units: &'a [u16],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while let Some(&u) = self.units.get(self.pos) {
            if matches!(u, 0x0020 | 0x0009 | 0x000A | 0x000D) {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u16> {
        self.units.get(self.pos).copied()
    }

    fn parse_value(
        &mut self,
        host: &mut dyn BuiltinHost,
        depth: usize,
    ) -> Result<Value, HostError> {
        if depth > 512 {
            return Err(HostError::RangeError(
                "JSON nesting depth exceeded".to_string(),
            ));
        }
        self.skip_ws();
        let ch = self
            .peek()
            .ok_or_else(|| HostError::SyntaxError("Unexpected end of JSON input".to_string()))?;
        match ch as u8 {
            b'"' if ch < 128 => {
                let units = self.parse_string()?;
                host.alloc_string(&units)
            }
            b'{' if ch < 128 => self.parse_object(host, depth + 1),
            b'[' if ch < 128 => self.parse_array(host, depth + 1),
            b't' if ch < 128 => self.expect_kw(b"true", Value::TRUE),
            b'f' if ch < 128 => self.expect_kw(b"false", Value::FALSE),
            b'n' if ch < 128 => self.expect_kw(b"null", Value::NULL),
            b'-' | b'0'..=b'9' if ch < 128 => self.parse_number(),
            _ => Err(HostError::SyntaxError(
                "Unexpected token in JSON".to_string(),
            )),
        }
    }

    fn expect_kw(&mut self, kw: &[u8], val: Value) -> Result<Value, HostError> {
        for &b in kw {
            if self.peek() != Some(u16::from(b)) {
                return Err(HostError::SyntaxError(
                    "Unexpected token in JSON".to_string(),
                ));
            }
            self.pos += 1;
        }
        Ok(val)
    }

    fn parse_string(&mut self) -> Result<Vec<u16>, HostError> {
        self.pos += 1;
        let mut out = Vec::new();
        while let Some(u) = self.peek() {
            self.pos += 1;
            if u == u16::from(b'"') {
                return Ok(out);
            }
            if u < 0x20 {
                return Err(HostError::SyntaxError(
                    "Unescaped control character in JSON string".to_string(),
                ));
            }
            if u == u16::from(b'\\') {
                let esc = self
                    .peek()
                    .ok_or_else(|| HostError::SyntaxError("Unterminated escape".to_string()))?;
                self.pos += 1;
                match esc as u8 {
                    b'"' if esc < 128 => out.push(u16::from(b'"')),
                    b'\\' if esc < 128 => out.push(u16::from(b'\\')),
                    b'/' if esc < 128 => out.push(u16::from(b'/')),
                    b'b' if esc < 128 => out.push(0x0008),
                    b'f' if esc < 128 => out.push(0x000C),
                    b'n' if esc < 128 => out.push(0x000A),
                    b'r' if esc < 128 => out.push(0x000D),
                    b't' if esc < 128 => out.push(0x0009),
                    b'u' if esc < 128 => {
                        if self.pos + 4 > self.units.len() {
                            return Err(HostError::SyntaxError(
                                "Invalid unicode escape in JSON".to_string(),
                            ));
                        }
                        let mut val = 0u16;
                        for &h in &self.units[self.pos..self.pos + 4] {
                            let d = char::from_u32(u32::from(h))
                                .and_then(|c| c.to_digit(16))
                                .ok_or_else(|| {
                                    HostError::SyntaxError("Invalid hex in JSON".to_string())
                                })?;
                            val = (val << 4) | (d as u16);
                        }
                        self.pos += 4;
                        out.push(val);
                    }
                    _ => {
                        return Err(HostError::SyntaxError(
                            "Bad escaped character in JSON".to_string(),
                        ));
                    }
                }
            } else {
                out.push(u);
            }
        }
        Err(HostError::SyntaxError(
            "Unterminated string in JSON".to_string(),
        ))
    }

    fn parse_number(&mut self) -> Result<Value, HostError> {
        let start = self.pos;
        if self.peek() == Some(u16::from(b'-')) {
            self.pos += 1;
        }
        match self.peek() {
            Some(c) if c == u16::from(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(d) if (0x30..=0x39).contains(&d)) {
                    return Err(HostError::SyntaxError(
                        "Leading zero in JSON number".to_string(),
                    ));
                }
            }
            Some(c) if (0x31..=0x39).contains(&c) => {
                while matches!(self.peek(), Some(d) if (0x30..=0x39).contains(&d)) {
                    self.pos += 1;
                }
            }
            _ => return Err(HostError::SyntaxError("Invalid number in JSON".to_string())),
        }
        if self.peek() == Some(u16::from(b'.')) {
            self.pos += 1;
            if !matches!(self.peek(), Some(d) if (0x30..=0x39).contains(&d)) {
                return Err(HostError::SyntaxError(
                    "Invalid fraction in JSON number".to_string(),
                ));
            }
            while matches!(self.peek(), Some(d) if (0x30..=0x39).contains(&d)) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(c) if c == u16::from(b'e') || c == u16::from(b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(c) if c == u16::from(b'+') || c == u16::from(b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(d) if (0x30..=0x39).contains(&d)) {
                return Err(HostError::SyntaxError(
                    "Invalid exponent in JSON number".to_string(),
                ));
            }
            while matches!(self.peek(), Some(d) if (0x30..=0x39).contains(&d)) {
                self.pos += 1;
            }
        }
        let s: String = self.units[start..self.pos]
            .iter()
            .map(|&u| u as u8 as char)
            .collect();
        let n = s
            .parse::<f64>()
            .map_err(|_| HostError::SyntaxError("Invalid JSON number".to_string()))?;
        Ok(Value::from_f64(n))
    }

    fn parse_array(
        &mut self,
        host: &mut dyn BuiltinHost,
        depth: usize,
    ) -> Result<Value, HostError> {
        self.pos += 1;
        let arr = host.alloc_array(0)?;
        let guard = host.roots().pin(arr);
        self.skip_ws();
        if self.peek() == Some(u16::from(b']')) {
            self.pos += 1;
            drop(guard);
            return Ok(arr);
        }
        let mut idx = 0usize;
        loop {
            let val = self.parse_value(host, depth)?;
            let vg = host.roots().pin(val);
            host.set_property(arr, &PropertyKey::from_utf8(&idx.to_string()), val)?;
            drop(vg);
            idx += 1;
            self.skip_ws();
            match self.peek() {
                Some(c) if c == u16::from(b',') => {
                    self.pos += 1;
                }
                Some(c) if c == u16::from(b']') => {
                    self.pos += 1;
                    break;
                }
                _ => {
                    return Err(HostError::SyntaxError(
                        "Expected ',' or ']' in JSON array".to_string(),
                    ));
                }
            }
        }
        drop(guard);
        Ok(arr)
    }

    fn parse_object(
        &mut self,
        host: &mut dyn BuiltinHost,
        depth: usize,
    ) -> Result<Value, HostError> {
        self.pos += 1;
        let obj = host.alloc_object(host.intrinsics().object_proto)?;
        let guard = host.roots().pin(obj);
        self.skip_ws();
        if self.peek() == Some(u16::from(b'}')) {
            self.pos += 1;
            drop(guard);
            return Ok(obj);
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(u16::from(b'"')) {
                return Err(HostError::SyntaxError(
                    "Expected property name in JSON object".to_string(),
                ));
            }
            let k = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(u16::from(b':')) {
                return Err(HostError::SyntaxError(
                    "Expected ':' after property name in JSON".to_string(),
                ));
            }
            self.pos += 1;
            let val = self.parse_value(host, depth)?;
            let vg = host.roots().pin(val);
            host.define_own_property(
                obj,
                &PropertyKey::from_utf16(&k),
                PropertyDescriptor {
                    value: Some(val),
                    writable: Some(true),
                    enumerable: Some(true),
                    configurable: Some(true),
                    ..Default::default()
                },
            )?;
            drop(vg);
            self.skip_ws();
            match self.peek() {
                Some(c) if c == u16::from(b',') => {
                    self.pos += 1;
                }
                Some(c) if c == u16::from(b'}') => {
                    self.pos += 1;
                    break;
                }
                _ => {
                    return Err(HostError::SyntaxError(
                        "Expected ',' or '}' in JSON object".to_string(),
                    ));
                }
            }
        }
        drop(guard);
        Ok(obj)
    }
}

fn internalize(
    host: &mut dyn BuiltinHost,
    holder: Value,
    name: &PropertyKey,
    reviver: Value,
) -> Result<Value, HostError> {
    let val = host.get_property(holder, name)?;
    let vg = host.roots().pin(val);
    if host.is_object(val) {
        let is_arr = val
            .as_cell()
            .and_then(|c| host.heap().get(c))
            .is_some_and(|c| matches!(c.data(), HeapCell::Array(_)));
        if is_arr {
            let len_v = host.get_property(val, &key("length"))?;
            let len = to_length(host, len_v)?;
            for i in 0..len {
                let k = PropertyKey::from_utf8(&i.to_string());
                let new_elem = internalize(host, val, &k, reviver)?;
                if new_elem.is_undefined() {
                    host.delete_property(val, &k)?;
                } else {
                    host.set_property(val, &k, new_elem)?;
                }
            }
        } else {
            let keys = host.own_keys(val)?;
            for k in keys {
                if k.as_utf16().first() == Some(&0) {
                    continue;
                }
                let new_elem = internalize(host, val, &k, reviver)?;
                if new_elem.is_undefined() {
                    host.delete_property(val, &k)?;
                } else {
                    host.set_property(val, &k, new_elem)?;
                }
            }
        }
    }
    let name_str = host.intern_utf16(name.as_utf16())?;
    let res = host.call(reviver, holder, &[name_str, val])?;
    drop(vg);
    Ok(res)
}

fn json_parse(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let units = to_string_units(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    let mut parser = JsonParser {
        units: &units,
        pos: 0,
    };
    let val = parser.parse_value(host, 0)?;
    parser.skip_ws();
    if parser.pos != parser.units.len() {
        return Err(HostError::SyntaxError(
            "Unexpected non-whitespace character after JSON".to_string(),
        ));
    }
    if let Some(reviver) = args.get(1).copied().filter(|v| host.is_callable(*v)) {
        let root = host.alloc_object(host.intrinsics().object_proto)?;
        let rg = host.roots().pin(root);
        host.set_property(root, &key(""), val)?;
        let res = internalize(host, root, &key(""), reviver)?;
        drop(rg);
        return Ok(res);
    }
    Ok(val)
}

struct StringifyState {
    stack: HashSet<u32>,
    indent: String,
    replacer_fn: Option<Value>,
    prop_list: Option<Vec<Vec<u16>>>,
}

fn quote_json_units(units: &[u16]) -> String {
    let mut out = String::with_capacity(units.len() + 2);
    out.push('"');
    let mut i = 0;
    while i < units.len() {
        let u = units[i];
        match u {
            0x0022 => out.push_str("\\\""),
            0x005C => out.push_str("\\\\"),
            0x0008 => out.push_str("\\b"),
            0x000C => out.push_str("\\f"),
            0x000A => out.push_str("\\n"),
            0x000D => out.push_str("\\r"),
            0x0009 => out.push_str("\\t"),
            0x0000..=0x001F => out.push_str(&format!("\\u{:04x}", u)),
            0xD800..=0xDBFF => {
                if let Some(&low) = units.get(i + 1) {
                    if (0xDC00..=0xDFFF).contains(&low) {
                        let cp = 0x1_0000
                            + (((u32::from(u) - 0xD800) << 10) | (u32::from(low) - 0xDC00));
                        if let Some(ch) = char::from_u32(cp) {
                            out.push(ch);
                        }
                        i += 2;
                        continue;
                    }
                }
                out.push_str(&format!("\\u{:04x}", u));
            }
            0xDC00..=0xDFFF => out.push_str(&format!("\\u{:04x}", u)),
            _ => {
                if let Some(ch) = char::from_u32(u32::from(u)) {
                    out.push(ch);
                }
            }
        }
        i += 1;
    }
    out.push('"');
    out
}

fn serialize_prop(
    host: &mut dyn BuiltinHost,
    state: &mut StringifyState,
    holder: Value,
    prop_key: &PropertyKey,
    depth: usize,
) -> Result<Option<String>, HostError> {
    let mut val = host.get_property(holder, prop_key)?;
    if host.is_object(val) || is_bigint(host, val) {
        let to_json = host.get_property(val, &key("toJSON"))?;
        if host.is_callable(to_json) {
            let ks = host.intern_utf16(prop_key.as_utf16())?;
            val = host.call(to_json, val, &[ks])?;
        }
    }
    if let Some(rep) = state.replacer_fn {
        let ks = host.intern_utf16(prop_key.as_utf16())?;
        val = host.call(rep, holder, &[ks, val])?;
    }
    if is_bigint(host, val) {
        return Err(HostError::TypeError(
            "Do not know how to serialize a BigInt".to_string(),
        ));
    }
    if val.is_undefined() || host.is_callable(val) || crate::helpers::is_symbol(host, val) {
        return Ok(None);
    }
    if val.is_null() {
        return Ok(Some("null".to_string()));
    }
    if let Some(b) = val.as_bool() {
        return Ok(Some(if b { "true" } else { "false" }.to_string()));
    }
    if let Ok(n) = val.as_f64() {
        if !n.is_finite() {
            return Ok(Some("null".to_string()));
        }
        return Ok(Some(format_number_js(n)));
    }
    if is_string_value(host, val) {
        let u = host.string_units(val).unwrap_or_default();
        return Ok(Some(quote_json_units(&u)));
    }
    let cell_id = val.as_cell().map(|c| c.get()).unwrap_or(0);
    if !state.stack.insert(cell_id) {
        return Err(HostError::TypeError(
            "Converting circular structure to JSON".to_string(),
        ));
    }
    let is_arr = val
        .as_cell()
        .and_then(|c| host.heap().get(c))
        .is_some_and(|c| matches!(c.data(), HeapCell::Array(_)));
    let res = if is_arr {
        serialize_array(host, state, val, depth)
    } else {
        serialize_object(host, state, val, depth)
    };
    state.stack.remove(&cell_id);
    res.map(Some)
}

fn serialize_array(
    host: &mut dyn BuiltinHost,
    state: &mut StringifyState,
    arr: Value,
    depth: usize,
) -> Result<String, HostError> {
    let len_v = host.get_property(arr, &key("length"))?;
    let len = to_length(host, len_v)?;
    if len == 0 {
        return Ok("[]".to_string());
    }
    let mut parts = Vec::with_capacity(len);
    for i in 0..len {
        let k = PropertyKey::from_utf8(&i.to_string());
        let item =
            serialize_prop(host, state, arr, &k, depth + 1)?.unwrap_or_else(|| "null".to_string());
        parts.push(item);
    }
    if state.indent.is_empty() {
        Ok(format!("[{}]", parts.join(",")))
    } else {
        let step = state.indent.repeat(depth + 1);
        let close = state.indent.repeat(depth);
        Ok(format!(
            "[\n{step}{}\n{close}]",
            parts.join(&format!(",\n{step}"))
        ))
    }
}

fn serialize_object(
    host: &mut dyn BuiltinHost,
    state: &mut StringifyState,
    obj: Value,
    depth: usize,
) -> Result<String, HostError> {
    let keys: Vec<PropertyKey> = if let Some(ref list) = state.prop_list {
        list.iter().map(|u| PropertyKey::from_utf16(u)).collect()
    } else {
        host.own_keys(obj)?
            .into_iter()
            .filter(|k| k.as_utf16().first() != Some(&0))
            .collect()
    };
    let mut parts = Vec::new();
    let sep = if state.indent.is_empty() { ":" } else { ": " };
    for k in keys {
        if let Some(desc) = host.get_own_property_descriptor(obj, &k) {
            if desc.enumerable == Some(false) {
                continue;
            }
        }
        if let Some(v_str) = serialize_prop(host, state, obj, &k, depth + 1)? {
            let k_str = quote_json_units(k.as_utf16());
            parts.push(format!("{k_str}{sep}{v_str}"));
        }
    }
    if parts.is_empty() {
        return Ok("{}".to_string());
    }
    if state.indent.is_empty() {
        Ok(format!("{{{}}}", parts.join(",")))
    } else {
        let step = state.indent.repeat(depth + 1);
        let close = state.indent.repeat(depth);
        Ok(format!(
            "{{\n{step}{}\n{close}}}",
            parts.join(&format!(",\n{step}"))
        ))
    }
}

fn json_stringify(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let value = args.first().copied().unwrap_or(Value::UNDEFINED);
    let replacer = args.get(1).copied().unwrap_or(Value::UNDEFINED);
    let space = args.get(2).copied().unwrap_or(Value::UNDEFINED);

    let replacer_fn = if host.is_callable(replacer) {
        Some(replacer)
    } else {
        None
    };
    let prop_list = if replacer_fn.is_none()
        && replacer
            .as_cell()
            .and_then(|c| host.heap().get(c))
            .is_some_and(|c| matches!(c.data(), HeapCell::Array(_)))
    {
        let len_v = host.get_property(replacer, &key("length"))?;
        let len = to_length(host, len_v)?;
        let mut list = Vec::new();
        for i in 0..len {
            let item = host.get_property(replacer, &PropertyKey::from_utf8(&i.to_string()))?;
            if is_string_value(host, item) || item.as_f64().is_ok() {
                let u = to_string_units(host, item)?;
                if !list.contains(&u) {
                    list.push(u);
                }
            }
        }
        Some(list)
    } else {
        None
    };

    let indent = if let Ok(n) = space.as_f64() {
        let count =
            (to_integer_or_infinity(host, Value::from_f64(n))? as isize).clamp(0, 10) as usize;
        " ".repeat(count)
    } else if is_string_value(host, space) {
        let s = value_to_utf8(host, space)?;
        s.chars().take(10).collect()
    } else {
        String::new()
    };

    let wrapper = host.alloc_object(host.intrinsics().object_proto)?;
    let wg = host.roots().pin(wrapper);
    host.set_property(wrapper, &key(""), value)?;
    let mut state = StringifyState {
        stack: HashSet::new(),
        indent,
        replacer_fn,
        prop_list,
    };
    let out = serialize_prop(host, &mut state, wrapper, &key(""), 0)?;
    drop(wg);
    match out {
        Some(s) => host.intern_utf8(&s),
        None => Ok(Value::UNDEFINED),
    }
}
