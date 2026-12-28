use std::any::Any;

use atom_gc::Tracer;
use atom_objects::{BuiltinHost, BuiltinPayload, HeapCell, HostError, PropertyKey};
use atom_value::{CellId, Value};

use crate::helpers::{
    key, set_ctor_prop, set_data_prop, set_fn, to_length, to_string_units, value_to_utf8,
};

#[derive(Debug, Clone)]
pub struct RegExpFlags {
    pub global: bool,
    pub ignore_case: bool,
    pub multiline: bool,
    pub dot_all: bool,
    pub unicode: bool,
    pub sticky: bool,
    pub has_indices: bool,
}

impl RegExpFlags {
    pub fn parse(s: &str) -> Result<Self, HostError> {
        let mut flags = Self {
            global: false,
            ignore_case: false,
            multiline: false,
            dot_all: false,
            unicode: false,
            sticky: false,
            has_indices: false,
        };
        let mut seen = 0u32;
        for b in s.bytes() {
            let bit = match b {
                b'g' => {
                    flags.global = true;
                    1
                }
                b'i' => {
                    flags.ignore_case = true;
                    2
                }
                b'm' => {
                    flags.multiline = true;
                    4
                }
                b's' => {
                    flags.dot_all = true;
                    8
                }
                b'u' | b'v' => {
                    flags.unicode = true;
                    16
                }
                b'y' => {
                    flags.sticky = true;
                    32
                }
                b'd' => {
                    flags.has_indices = true;
                    64
                }
                _ => {
                    return Err(HostError::SyntaxError(format!(
                        "Invalid RegExp flag: {}",
                        b as char
                    )));
                }
            };
            if (seen & bit) != 0 {
                return Err(HostError::SyntaxError(format!(
                    "Duplicate RegExp flag: {}",
                    b as char
                )));
            }
            seen |= bit;
        }
        Ok(flags)
    }

    pub fn canonical(&self) -> String {
        let mut s = String::new();
        if self.has_indices {
            s.push('d');
        }
        if self.global {
            s.push('g');
        }
        if self.ignore_case {
            s.push('i');
        }
        if self.multiline {
            s.push('m');
        }
        if self.dot_all {
            s.push('s');
        }
        if self.unicode {
            s.push('u');
        }
        if self.sticky {
            s.push('y');
        }
        s
    }
}

#[derive(Debug, Clone)]
enum Atom {
    Literal(u16),
    Dot,
    Digit(bool),
    Word(bool),
    Space(bool),
    CharClass {
        negated: bool,
        ranges: Vec<(u16, u16)>,
        digits: bool,
        nondigits: bool,
        words: bool,
        nonwords: bool,
        spaces: bool,
        nonspaces: bool,
    },
    AnchorStart,
    AnchorEnd,
    WordBoundary(bool),
    Group {
        index: usize,
        name: Option<String>,
        alts: Vec<Vec<Node>>,
    },
    NonCapGroup(Vec<Vec<Node>>),
    Lookahead {
        positive: bool,
        alts: Vec<Vec<Node>>,
    },
    Backref(usize),
}

#[derive(Debug, Clone)]
struct Node {
    atom: Atom,
    min: usize,
    max: Option<usize>,
    lazy: bool,
}

#[derive(Debug)]
pub struct RegExpData {
    pub source: Vec<u16>,
    pub flags_str: String,
    pub flags: RegExpFlags,
    ast: Vec<Vec<Node>>,
    group_count: usize,
    group_names: Vec<(usize, String)>,
}

impl BuiltinPayload for RegExpData {
    fn trace(&self, _tracer: &mut Tracer) {}
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn install_regexp(host: &mut dyn BuiltinHost) -> Result<(), HostError> {
    let global = host.global_object();
    let re_proto = host.intrinsics().regexp_proto;

    set_fn(host, re_proto, "exec", 1, regexp_exec)?;
    set_fn(host, re_proto, "test", 1, regexp_test)?;
    set_fn(host, re_proto, "toString", 0, regexp_to_string)?;

    let _ = set_ctor_prop(host, global, "RegExp", 2, regexp_ctor, re_proto)?;
    Ok(())
}

struct Parser<'a> {
    units: &'a [u16],
    pos: usize,
    group_count: usize,
    group_names: Vec<(usize, String)>,
}

type ParsedPattern = (Vec<Vec<Node>>, usize, Vec<(usize, String)>);
type ExecMatch = (
    usize,
    usize,
    Vec<Option<(usize, usize)>>,
    Vec<(usize, String)>,
);

impl<'a> Parser<'a> {
    fn parse(units: &'a [u16]) -> Result<ParsedPattern, HostError> {
        let mut p = Self {
            units,
            pos: 0,
            group_count: 0,
            group_names: Vec::new(),
        };
        let alts = p.parse_alts(false)?;
        Ok((alts, p.group_count, p.group_names))
    }

    fn peek(&self) -> Option<u16> {
        self.units.get(self.pos).copied()
    }

    fn parse_alts(&mut self, in_group: bool) -> Result<Vec<Vec<Node>>, HostError> {
        let mut alts = Vec::new();
        let mut seq = Vec::new();
        while let Some(ch) = self.peek() {
            if in_group && ch == b')' as u16 {
                self.pos += 1;
                alts.push(seq);
                return Ok(alts);
            }
            if ch == b'|' as u16 {
                self.pos += 1;
                alts.push(seq);
                seq = Vec::new();
                continue;
            }
            seq.push(self.parse_node()?);
        }
        if in_group {
            return Err(HostError::SyntaxError(
                "Unterminated group in RegExp".to_string(),
            ));
        }
        alts.push(seq);
        Ok(alts)
    }

    fn parse_node(&mut self) -> Result<Node, HostError> {
        let atom = self.parse_atom()?;
        let (min, max) = match self.peek() {
            Some(c) if c == b'*' as u16 => {
                self.pos += 1;
                (0, None)
            }
            Some(c) if c == b'+' as u16 => {
                self.pos += 1;
                (1, None)
            }
            Some(c) if c == b'?' as u16 => {
                self.pos += 1;
                (0, Some(1))
            }
            Some(c) if c == b'{' as u16 => self.parse_quantifier().unwrap_or((1, Some(1))),
            _ => (1, Some(1)),
        };
        let lazy = if self.peek() == Some(b'?' as u16) && (min != 1 || max != Some(1)) {
            self.pos += 1;
            true
        } else {
            false
        };
        Ok(Node {
            atom,
            min,
            max,
            lazy,
        })
    }

    fn parse_quantifier(&mut self) -> Option<(usize, Option<usize>)> {
        let save = self.pos;
        self.pos += 1;
        let min = self.read_digits()?;
        let max = if self.peek() == Some(b',' as u16) {
            self.pos += 1;
            if self.peek() == Some(b'}' as u16) {
                None
            } else {
                Some(self.read_digits()?)
            }
        } else {
            Some(min)
        };
        if self.peek() == Some(b'}' as u16) {
            self.pos += 1;
            Some((min, max))
        } else {
            self.pos = save;
            None
        }
    }

    fn read_digits(&mut self) -> Option<usize> {
        let start = self.pos;
        let mut val = 0usize;
        while let Some(c) = self.peek() {
            if (b'0' as u16..=b'9' as u16).contains(&c) {
                val = val
                    .saturating_mul(10)
                    .saturating_add((c - b'0' as u16) as usize);
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos > start { Some(val) } else { None }
    }

    fn parse_atom(&mut self) -> Result<Atom, HostError> {
        let ch = self.units[self.pos];
        self.pos += 1;
        match ch as u8 {
            b'^' if ch < 128 => Ok(Atom::AnchorStart),
            b'$' if ch < 128 => Ok(Atom::AnchorEnd),
            b'.' if ch < 128 => Ok(Atom::Dot),
            b'\\' if ch < 128 => self.parse_escape(),
            b'[' if ch < 128 => self.parse_char_class(),
            b'(' if ch < 128 => self.parse_group(),
            _ => Ok(Atom::Literal(ch)),
        }
    }

    fn parse_escape(&mut self) -> Result<Atom, HostError> {
        let Some(esc) = self.peek() else {
            return Err(HostError::SyntaxError(
                "Trailing backslash in RegExp".to_string(),
            ));
        };
        self.pos += 1;
        match esc as u8 {
            b'd' if esc < 128 => Ok(Atom::Digit(false)),
            b'D' if esc < 128 => Ok(Atom::Digit(true)),
            b'w' if esc < 128 => Ok(Atom::Word(false)),
            b'W' if esc < 128 => Ok(Atom::Word(true)),
            b's' if esc < 128 => Ok(Atom::Space(false)),
            b'S' if esc < 128 => Ok(Atom::Space(true)),
            b'b' if esc < 128 => Ok(Atom::WordBoundary(false)),
            b'B' if esc < 128 => Ok(Atom::WordBoundary(true)),
            b'n' if esc < 128 => Ok(Atom::Literal(b'\n' as u16)),
            b'r' if esc < 128 => Ok(Atom::Literal(b'\r' as u16)),
            b't' if esc < 128 => Ok(Atom::Literal(b'\t' as u16)),
            b'0' if esc < 128 => Ok(Atom::Literal(0)),
            b'1'..=b'9' if esc < 128 => {
                let mut idx = (esc - b'0' as u16) as usize;
                while let Some(next) = self.peek() {
                    if (b'0' as u16..=b'9' as u16).contains(&next) {
                        idx = idx * 10 + (next - b'0' as u16) as usize;
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                Ok(Atom::Backref(idx))
            }
            b'x' if esc < 128 => Ok(Atom::Literal(self.read_hex(2)?)),
            b'u' if esc < 128 => Ok(Atom::Literal(self.read_unicode_escape()?)),
            _ => Ok(Atom::Literal(esc)),
        }
    }

    fn read_hex(&mut self, count: usize) -> Result<u16, HostError> {
        if self.pos + count > self.units.len() {
            return Err(HostError::SyntaxError(
                "Invalid escape in RegExp".to_string(),
            ));
        }
        let mut val = 0u16;
        for &u in &self.units[self.pos..self.pos + count] {
            let d = char::from_u32(u32::from(u))
                .and_then(|c| c.to_digit(16))
                .ok_or_else(|| HostError::SyntaxError("Invalid hex escape".to_string()))?;
            val = (val << 4) | (d as u16);
        }
        self.pos += count;
        Ok(val)
    }

    fn read_unicode_escape(&mut self) -> Result<u16, HostError> {
        if self.peek() != Some(b'{' as u16) {
            return self.read_hex(4);
        }
        self.pos += 1;
        let start = self.pos;
        let mut code_point = 0u32;
        while let Some(unit) = self.peek() {
            let Some(digit) = char::from_u32(u32::from(unit)).and_then(|ch| ch.to_digit(16)) else {
                break;
            };
            if self.pos - start == 6 {
                return Err(HostError::SyntaxError("Invalid Unicode escape".to_string()));
            }
            code_point = code_point
                .checked_mul(16)
                .and_then(|value| value.checked_add(digit))
                .ok_or_else(|| HostError::SyntaxError("Invalid Unicode escape".to_string()))?;
            self.pos += 1;
        }
        if self.pos == start || self.peek() != Some(b'}' as u16) || code_point > 0x10FFFF {
            return Err(HostError::SyntaxError("Invalid Unicode escape".to_string()));
        }
        self.pos += 1;
        u16::try_from(code_point).map_err(|_| {
            HostError::SyntaxError(
                "Unicode code point escapes above U+FFFF are not supported".to_string(),
            )
        })
    }

    fn parse_char_class(&mut self) -> Result<Atom, HostError> {
        let negated = if self.peek() == Some(b'^' as u16) {
            self.pos += 1;
            true
        } else {
            false
        };
        let mut ranges = Vec::new();
        let mut digits = false;
        let mut nondigits = false;
        let mut words = false;
        let mut nonwords = false;
        let mut spaces = false;
        let mut nonspaces = false;
        while let Some(c) = self.peek() {
            if c == b']' as u16 {
                self.pos += 1;
                return Ok(Atom::CharClass {
                    negated,
                    ranges,
                    digits,
                    nondigits,
                    words,
                    nonwords,
                    spaces,
                    nonspaces,
                });
            }
            let Some(start) = self.parse_class_char(
                &mut digits,
                &mut nondigits,
                &mut words,
                &mut nonwords,
                &mut spaces,
                &mut nonspaces,
            )?
            else {
                continue;
            };
            if self.peek() == Some(b'-' as u16)
                && self.units.get(self.pos + 1).copied() != Some(b']' as u16)
            {
                self.pos += 1;
                let end = self
                    .parse_class_char(
                        &mut digits,
                        &mut nondigits,
                        &mut words,
                        &mut nonwords,
                        &mut spaces,
                        &mut nonspaces,
                    )?
                    .ok_or_else(|| {
                        HostError::SyntaxError("Invalid character class range".to_string())
                    })?;
                if end < start {
                    return Err(HostError::SyntaxError(format!(
                        "Range out of order in character class: U+{start:04X} > U+{end:04X}"
                    )));
                }
                ranges.push((start, end));
            } else {
                ranges.push((start, start));
            }
        }
        Err(HostError::SyntaxError(
            "Unterminated character class".to_string(),
        ))
    }

    fn parse_class_char(
        &mut self,
        digits: &mut bool,
        nondigits: &mut bool,
        words: &mut bool,
        nonwords: &mut bool,
        spaces: &mut bool,
        nonspaces: &mut bool,
    ) -> Result<Option<u16>, HostError> {
        let Some(ch) = self.peek() else {
            return Err(HostError::SyntaxError(
                "Unterminated character class".to_string(),
            ));
        };
        self.pos += 1;
        if ch != b'\\' as u16 {
            return Ok(Some(ch));
        }
        let Some(escape) = self.peek() else {
            return Err(HostError::SyntaxError(
                "Unterminated character class".to_string(),
            ));
        };
        self.pos += 1;
        match escape as u8 {
            b'd' if escape < 128 => {
                *digits = true;
                Ok(None)
            }
            b'D' if escape < 128 => {
                *nondigits = true;
                Ok(None)
            }
            b'w' if escape < 128 => {
                *words = true;
                Ok(None)
            }
            b'W' if escape < 128 => {
                *nonwords = true;
                Ok(None)
            }
            b's' if escape < 128 => {
                *spaces = true;
                Ok(None)
            }
            b'S' if escape < 128 => {
                *nonspaces = true;
                Ok(None)
            }
            b'x' if escape < 128 => Ok(Some(self.read_hex(2)?)),
            b'u' if escape < 128 => Ok(Some(self.read_unicode_escape()?)),
            b'b' if escape < 128 => Ok(Some(0x0008)),
            b'n' if escape < 128 => Ok(Some(b'\n' as u16)),
            b'r' if escape < 128 => Ok(Some(b'\r' as u16)),
            b't' if escape < 128 => Ok(Some(b'\t' as u16)),
            b'f' if escape < 128 => Ok(Some(0x000C)),
            b'v' if escape < 128 => Ok(Some(0x000B)),
            b'0' if escape < 128 => Ok(Some(0)),
            _ => Ok(Some(escape)),
        }
    }

    fn parse_group(&mut self) -> Result<Atom, HostError> {
        if self.peek() == Some(b'?' as u16) {
            self.pos += 1;
            match self.peek() {
                Some(c) if c == b':' as u16 => {
                    self.pos += 1;
                    let alts = self.parse_alts(true)?;
                    return Ok(Atom::NonCapGroup(alts));
                }
                Some(c) if c == b'=' as u16 => {
                    self.pos += 1;
                    let alts = self.parse_alts(true)?;
                    return Ok(Atom::Lookahead {
                        positive: true,
                        alts,
                    });
                }
                Some(c) if c == b'!' as u16 => {
                    self.pos += 1;
                    let alts = self.parse_alts(true)?;
                    return Ok(Atom::Lookahead {
                        positive: false,
                        alts,
                    });
                }
                Some(c) if c == b'<' as u16 => {
                    self.pos += 1;
                    let mut name_units = Vec::new();
                    while let Some(nc) = self.peek() {
                        self.pos += 1;
                        if nc == b'>' as u16 {
                            break;
                        }
                        name_units.push(nc);
                    }
                    let name = String::from_utf16_lossy(&name_units);
                    self.group_count += 1;
                    let index = self.group_count;
                    self.group_names.push((index, name.clone()));
                    let alts = self.parse_alts(true)?;
                    return Ok(Atom::Group {
                        index,
                        name: Some(name),
                        alts,
                    });
                }
                _ => return Err(HostError::SyntaxError("Invalid group syntax".to_string())),
            }
        }
        self.group_count += 1;
        let index = self.group_count;
        let alts = self.parse_alts(true)?;
        Ok(Atom::Group {
            index,
            name: None,
            alts,
        })
    }
}

fn is_word_unit(u: u16) -> bool {
    matches!(u, 0x30..=0x39 | 0x41..=0x5A | 0x61..=0x7A | 0x5F)
}

fn is_space_unit(u: u16) -> bool {
    matches!(
        u,
        0x0009..=0x000D | 0x0020 | 0x00A0 | 0x2028 | 0x2029 | 0xFEFF
    )
}

fn fold_case(u: u16) -> u16 {
    if (b'A' as u16..=b'Z' as u16).contains(&u) {
        u + 32
    } else {
        u
    }
}

fn match_atom_char(atom: &Atom, u: u16, flags: &RegExpFlags) -> bool {
    let eq = |a: u16, b: u16| {
        if flags.ignore_case {
            fold_case(a) == fold_case(b)
        } else {
            a == b
        }
    };
    match atom {
        Atom::Literal(lit) => eq(u, *lit),
        Atom::Dot => flags.dot_all || !matches!(u, 0x000A | 0x000D | 0x2028 | 0x2029),
        Atom::Digit(neg) => ((0x30..=0x39).contains(&u)) ^ neg,
        Atom::Word(neg) => is_word_unit(u) ^ neg,
        Atom::Space(neg) => is_space_unit(u) ^ neg,
        Atom::CharClass {
            negated,
            ranges,
            digits,
            nondigits,
            words,
            nonwords,
            spaces,
            nonspaces,
        } => {
            let mut matched = (*digits && (0x30..=0x39).contains(&u))
                || (*nondigits && !(0x30..=0x39).contains(&u))
                || (*words && is_word_unit(u))
                || (*nonwords && !is_word_unit(u))
                || (*spaces && is_space_unit(u))
                || (*nonspaces && !is_space_unit(u));
            if !matched {
                for &(lo, hi) in ranges {
                    let uc = if flags.ignore_case { fold_case(u) } else { u };
                    let lc = if flags.ignore_case { fold_case(lo) } else { lo };
                    let hc = if flags.ignore_case { fold_case(hi) } else { hi };
                    if (lc..=hc).contains(&uc) {
                        matched = true;
                        break;
                    }
                }
            }
            matched ^ negated
        }
        _ => false,
    }
}

fn match_seq(
    seq: &[Node],
    input: &[u16],
    pos: usize,
    flags: &RegExpFlags,
    caps: &mut Vec<Option<(usize, usize)>>,
) -> Option<usize> {
    if seq.is_empty() {
        return Some(pos);
    }
    let node = &seq[0];
    let rest = &seq[1..];
    match &node.atom {
        Atom::AnchorStart => {
            let ok = pos == 0
                || (flags.multiline && matches!(input.get(pos.wrapping_sub(1)), Some(&10 | &13)));
            if ok {
                match_seq(rest, input, pos, flags, caps)
            } else {
                None
            }
        }
        Atom::AnchorEnd => {
            let ok = pos == input.len()
                || (flags.multiline && matches!(input.get(pos), Some(&10 | &13)));
            if ok {
                match_seq(rest, input, pos, flags, caps)
            } else {
                None
            }
        }
        Atom::WordBoundary(neg) => {
            let left = pos > 0 && is_word_unit(input[pos - 1]);
            let right = pos < input.len() && is_word_unit(input[pos]);
            if (left ^ right) ^ neg {
                match_seq(rest, input, pos, flags, caps)
            } else {
                None
            }
        }
        Atom::Lookahead { positive, alts } => {
            let mut saved = caps.clone();
            let matched = alts
                .iter()
                .any(|alt| match_seq(alt, input, pos, flags, &mut saved).is_some());
            if matched == *positive {
                if *positive {
                    *caps = saved;
                }
                match_seq(rest, input, pos, flags, caps)
            } else {
                None
            }
        }
        Atom::Group { index, alts, .. } => {
            match_quantified_group(node, rest, Some(*index), alts, input, pos, 0, flags, caps)
        }
        Atom::NonCapGroup(alts) => {
            match_quantified_group(node, rest, None, alts, input, pos, 0, flags, caps)
        }
        Atom::Backref(idx) => {
            if let Some(Some((s, e))) = caps.get(*idx).copied() {
                let slice = &input[s..e];
                if pos + slice.len() <= input.len() && &input[pos..pos + slice.len()] == slice {
                    return match_seq(rest, input, pos + slice.len(), flags, caps);
                }
            } else if node.min == 0 {
                return match_seq(rest, input, pos, flags, caps);
            }
            None
        }
        _ => match_quantified_char(node, rest, input, pos, 0, flags, caps),
    }
}

fn match_quantified_char(
    node: &Node,
    rest: &[Node],
    input: &[u16],
    pos: usize,
    count: usize,
    flags: &RegExpFlags,
    caps: &mut Vec<Option<(usize, usize)>>,
) -> Option<usize> {
    if node.lazy && count >= node.min {
        if let Some(end) = match_seq(rest, input, pos, flags, caps) {
            return Some(end);
        }
    }
    if node.max.is_none_or(|m| count < m)
        && pos < input.len()
        && match_atom_char(&node.atom, input[pos], flags)
    {
        let mut saved = caps.clone();
        if let Some(end) =
            match_quantified_char(node, rest, input, pos + 1, count + 1, flags, &mut saved)
        {
            *caps = saved;
            return Some(end);
        }
    }
    if !node.lazy && count >= node.min {
        return match_seq(rest, input, pos, flags, caps);
    }
    None
}

fn match_quantified_group(
    node: &Node,
    rest: &[Node],
    cap_idx: Option<usize>,
    alts: &[Vec<Node>],
    input: &[u16],
    pos: usize,
    count: usize,
    flags: &RegExpFlags,
    caps: &mut Vec<Option<(usize, usize)>>,
) -> Option<usize> {
    if node.lazy && count >= node.min {
        if let Some(end) = match_seq(rest, input, pos, flags, caps) {
            return Some(end);
        }
    }
    if node.max.is_none_or(|m| count < m) {
        for alt in alts {
            let mut saved = caps.clone();
            if let Some(next_pos) = match_seq(alt, input, pos, flags, &mut saved) {
                if let Some(idx) = cap_idx {
                    saved[idx] = Some((pos, next_pos));
                }
                if next_pos > pos || count < node.min {
                    if let Some(end) = match_quantified_group(
                        node,
                        rest,
                        cap_idx,
                        alts,
                        input,
                        next_pos,
                        count + 1,
                        flags,
                        &mut saved,
                    ) {
                        *caps = saved;
                        return Some(end);
                    }
                }
            }
        }
    }
    if !node.lazy && count >= node.min {
        return match_seq(rest, input, pos, flags, caps);
    }
    None
}

pub fn alloc_regexp(
    host: &mut dyn BuiltinHost,
    pattern: &[u16],
    flags_str: &str,
) -> Result<Value, HostError> {
    let flags = RegExpFlags::parse(flags_str)?;
    let (ast, group_count, group_names) = Parser::parse(pattern)?;
    let canon = flags.canonical();
    let proto = host.intrinsics().regexp_proto;
    let data = RegExpData {
        source: pattern.to_vec(),
        flags_str: canon.clone(),
        flags: flags.clone(),
        ast,
        group_count,
        group_names,
    };
    let obj = host.alloc_builtin(Box::new(data), proto)?;
    let guard = host.roots().pin(obj);
    let src_val = host.alloc_string(pattern)?;
    let sg = host.roots().pin(src_val);
    let fl_val = host.intern_utf8(&canon)?;
    let fg = host.roots().pin(fl_val);
    set_data_prop(host, obj, "source", src_val, false, false, true)?;
    set_data_prop(host, obj, "flags", fl_val, false, false, true)?;
    set_data_prop(
        host,
        obj,
        "global",
        Value::from_bool(flags.global),
        false,
        false,
        true,
    )?;
    set_data_prop(
        host,
        obj,
        "ignoreCase",
        Value::from_bool(flags.ignore_case),
        false,
        false,
        true,
    )?;
    set_data_prop(
        host,
        obj,
        "multiline",
        Value::from_bool(flags.multiline),
        false,
        false,
        true,
    )?;
    set_data_prop(
        host,
        obj,
        "dotAll",
        Value::from_bool(flags.dot_all),
        false,
        false,
        true,
    )?;
    set_data_prop(
        host,
        obj,
        "unicode",
        Value::from_bool(flags.unicode),
        false,
        false,
        true,
    )?;
    set_data_prop(
        host,
        obj,
        "sticky",
        Value::from_bool(flags.sticky),
        false,
        false,
        true,
    )?;
    set_data_prop(
        host,
        obj,
        "hasIndices",
        Value::from_bool(flags.has_indices),
        false,
        false,
        true,
    )?;
    set_data_prop(
        host,
        obj,
        "lastIndex",
        Value::from_i32(0),
        true,
        false,
        false,
    )?;
    drop(fg);
    drop(sg);
    drop(guard);
    Ok(obj)
}

fn regexp_ctor(
    host: &mut dyn BuiltinHost,
    _this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let pat = match args.first().copied() {
        Some(v) if !v.is_undefined() => to_string_units(host, v)?,
        _ => Vec::new(),
    };
    let flags = match args.get(1).copied() {
        Some(v) if !v.is_undefined() => value_to_utf8(host, v)?,
        _ => String::new(),
    };
    alloc_regexp(host, &pat, &flags)
}

fn get_regexp_id(host: &dyn BuiltinHost, val: Value) -> Result<CellId, HostError> {
    let id = val
        .as_cell()
        .ok_or_else(|| HostError::TypeError("Expected a RegExp".to_string()))?;
    match host.heap().get(id).map(|c| c.data()) {
        Some(HeapCell::Builtin(b)) if b.as_any().is::<RegExpData>() => Ok(id),
        _ => Err(HostError::TypeError("Expected a RegExp".to_string())),
    }
}

fn exec_internal(
    host: &mut dyn BuiltinHost,
    re_val: Value,
    input: &[u16],
) -> Result<Option<ExecMatch>, HostError> {
    let id = get_regexp_id(host, re_val)?;
    let last_idx_val = host.get_property(re_val, &key("lastIndex"))?;
    let mut last_idx = to_length(host, last_idx_val)?;
    let flags = {
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        let re = b.as_any().downcast_ref::<RegExpData>().expect("RegExpData");
        re.flags.clone()
    };
    if !flags.global && !flags.sticky {
        last_idx = 0;
    }
    if last_idx > input.len() {
        if flags.global || flags.sticky {
            host.set_property(re_val, &key("lastIndex"), Value::from_i32(0))?;
        }
        return Ok(None);
    }
    let max_start = if flags.sticky { last_idx } else { input.len() };
    let mut found: Option<ExecMatch> = None;
    {
        let cell = host.heap().get(id).expect("alive");
        let HeapCell::Builtin(b) = cell.data() else {
            unreachable!()
        };
        let re = b.as_any().downcast_ref::<RegExpData>().expect("RegExpData");
        'search: for start in last_idx..=max_start {
            for alt in &re.ast {
                let mut caps = vec![None; re.group_count + 1];
                if let Some(end) = match_seq(alt, input, start, &flags, &mut caps) {
                    caps[0] = Some((start, end));
                    let names = if re.group_names.is_empty() {
                        Vec::new()
                    } else {
                        re.group_names.clone()
                    };
                    found = Some((start, end, caps, names));
                    break 'search;
                }
            }
        }
    }
    if let Some((start, end, caps, names)) = found {
        if flags.global || flags.sticky {
            host.set_property(re_val, &key("lastIndex"), Value::from_f64(end as f64))?;
        }
        return Ok(Some((start, end, caps, names)));
    }
    if flags.global || flags.sticky {
        host.set_property(re_val, &key("lastIndex"), Value::from_i32(0))?;
    }
    Ok(None)
}

fn regexp_exec(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let input_val = args.first().copied().unwrap_or(Value::UNDEFINED);
    let input = to_string_units(host, input_val)?;
    let Some((start, _end, caps, group_names)) = exec_internal(host, this, &input)? else {
        return Ok(Value::NULL);
    };
    let arr = host.alloc_array(caps.len())?;
    let guard = host.roots().pin(arr);
    for (i, cap) in caps.iter().enumerate() {
        let val = match cap {
            Some((s, e)) => host.alloc_string(&input[*s..*e])?,
            None => Value::UNDEFINED,
        };
        let vg = host.roots().pin(val);
        host.set_property(arr, &PropertyKey::from_utf8(&i.to_string()), val)?;
        drop(vg);
    }
    host.set_property(arr, &key("index"), Value::from_f64(start as f64))?;
    let in_str = host.alloc_string(&input)?;
    let ig = host.roots().pin(in_str);
    host.set_property(arr, &key("input"), in_str)?;
    drop(ig);
    if !group_names.is_empty() {
        let groups = host.alloc_object(Value::NULL)?;
        let gg = host.roots().pin(groups);
        for (idx, name) in group_names {
            let val = match caps.get(idx).copied().flatten() {
                Some((s, e)) => host.alloc_string(&input[s..e])?,
                None => Value::UNDEFINED,
            };
            let vg = host.roots().pin(val);
            host.set_property(groups, &key(&name), val)?;
            drop(vg);
        }
        host.set_property(arr, &key("groups"), groups)?;
        drop(gg);
    } else {
        host.set_property(arr, &key("groups"), Value::UNDEFINED)?;
    }
    drop(guard);
    Ok(arr)
}

fn regexp_test(
    host: &mut dyn BuiltinHost,
    this: Value,
    args: &[Value],
) -> Result<Value, HostError> {
    let input = to_string_units(host, args.first().copied().unwrap_or(Value::UNDEFINED))?;
    Ok(Value::from_bool(
        exec_internal(host, this, &input)?.is_some(),
    ))
}

fn regexp_to_string(
    host: &mut dyn BuiltinHost,
    this: Value,
    _args: &[Value],
) -> Result<Value, HostError> {
    let src_val = host.get_property(this, &key("source"))?;
    let src = value_to_utf8(host, src_val)?;
    let flags_val = host.get_property(this, &key("flags"))?;
    let flags = value_to_utf8(host, flags_val)?;
    host.intern_utf8(&format!("/{src}/{flags}"))
}
