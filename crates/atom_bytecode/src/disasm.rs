//! Disassembler e verificação estrutural do bytecode.

use std::collections::HashSet;
use std::fmt::Write as _;

use crate::asm::decode_instruction;
use crate::{FunctionInfo, Op, OperandKind};

fn operand_label(op: Op, kind: OperandKind, value: u32) -> String {
    match kind {
        OperandKind::Reg => format!("r{value}"),
        OperandKind::Slot => format!("fb{value}"),
        OperandKind::Jump => format!("@{value}"),
        OperandKind::U16 => format!("{value}"),
        OperandKind::Index => match op {
            Op::LoadConst => format!("c{value}"),
            _ => format!("#{value}"),
        },
    }
}

fn annotation(function: &FunctionInfo, op: Op, index: usize, value: u32) -> Option<String> {
    let kind = crate::operands(op)[index];
    if kind != OperandKind::Index {
        return None;
    }
    match op {
        Op::CreateClosure => {
            let nested = function.functions.get(value as usize)?;
            Some(nested.name.clone())
        }
        Op::ArraySetLength => Some(format!("len={value}")),
        Op::LoadConst => {
            let constant = function.constants.get(value as usize)?;
            Some(constant.to_string())
        }
        Op::LoadName
        | Op::StoreName
        | Op::InitName
        | Op::DeleteName
        | Op::DeclareVar
        | Op::DeclareLet
        | Op::DeclareConst
        | Op::TypeofName
        | Op::GetProp
        | Op::SetProp
        | Op::DefineProp
        | Op::DeleteProp
        | Op::GetSuperProp
        | Op::SetSuperProp
        | Op::LoadRegTdz
        | Op::LoadSlot
        | Op::StoreSlot
        | Op::ThrowTypeError
        | Op::ImportModule => {
            let constant = function.constants.get(value as usize)?;
            Some(constant.to_string())
        }
        _ => None,
    }
}

/// Produz o disassembly textual estável de uma função e suas aninhadas.
pub fn disassemble(function: &FunctionInfo) -> String {
    let mut out = String::new();
    write_function(&mut out, function, 0);
    out
}

fn write_function(out: &mut String, function: &FunctionInfo, indent: usize) {
    let pad = "  ".repeat(indent);
    let flags = function_flags(function);
    let _ = writeln!(
        out,
        "{pad}function {} regs={} params={} feedback={} {flags}",
        function.name, function.reg_count, function.param_count, function.feedback_count
    );
    let mut pc = 0usize;
    while pc < function.code.len() {
        let Some((op, values, len)) = decode_instruction(&function.code, pc) else {
            let _ = writeln!(out, "{pad}{pc:04x} <byte inválido>");
            break;
        };
        let mut text = String::new();
        for (index, kind) in crate::operands(op).iter().enumerate() {
            if index > 0 {
                text.push(' ');
            }
            let value = values[index];
            text.push_str(&operand_label(op, *kind, value));
            if let Some(note) = annotation(function, op, index, value) {
                let _ = write!(text, " ; {note}");
            }
        }
        if text.is_empty() {
            let _ = writeln!(out, "{pad}{pc:04x} {op:?}");
        } else {
            let _ = writeln!(out, "{pad}{pc:04x} {op:?} {text}");
        }
        pc += len;
    }
    for entry in &function.exceptions {
        let _ = writeln!(
            out,
            "{pad}  exception [{}..{}) -> {} env={}",
            entry.start, entry.end, entry.handler, entry.env_depth
        );
    }
    for nested in &function.functions {
        write_function(out, nested, indent + 1);
    }
}

fn function_flags(function: &FunctionInfo) -> String {
    let mut flags = Vec::new();
    if function.strict {
        flags.push("strict");
    }
    if function.is_generator {
        flags.push("generator");
    }
    if function.is_async {
        flags.push("async");
    }
    if function.is_arrow {
        flags.push("arrow");
    }
    if function.is_constructor {
        flags.push("constructor");
    }
    if function.is_derived_constructor {
        flags.push("derived");
    }
    if function.is_module {
        flags.push("module");
    }
    if flags.is_empty() {
        String::new()
    } else {
        format!("[{}]", flags.join(","))
    }
}

fn constant_index(op: Op) -> bool {
    matches!(
        op,
        Op::LoadConst
            | Op::LoadName
            | Op::StoreName
            | Op::InitName
            | Op::DeleteName
            | Op::DeclareVar
            | Op::DeclareLet
            | Op::DeclareConst
            | Op::TypeofName
            | Op::GetProp
            | Op::SetProp
            | Op::DefineProp
            | Op::DeleteProp
            | Op::GetSuperProp
            | Op::SetSuperProp
            | Op::ImportModule
            | Op::LoadRegTdz
            | Op::LoadSlot
            | Op::StoreSlot
            | Op::ThrowTypeError
    )
}

fn name_index(op: Op) -> bool {
    constant_index(op) && !matches!(op, Op::LoadConst | Op::ImportModule)
}

/// Verifica a estrutura de uma função e das aninhadas: opcodes, operandos,
/// índices de pool, saltos e tabela de exceções.
pub fn verify(function: &FunctionInfo) -> Result<(), String> {
    let mut starts: HashSet<u32> = HashSet::new();
    let mut pc = 0usize;
    while pc < function.code.len() {
        starts.insert(pc as u32);
        let Some((_, _, len)) = decode_instruction(&function.code, pc) else {
            return Err(format!("{}: opcode inválido em pc {pc}", function.name));
        };
        pc += len;
    }
    pc = 0;
    while pc < function.code.len() {
        let Some((op, values, len)) = decode_instruction(&function.code, pc) else {
            return Err(format!("{}: opcode inválido em pc {pc}", function.name));
        };
        for (index, kind) in crate::operands(op).iter().enumerate() {
            let value = values[index];
            match kind {
                OperandKind::Reg | OperandKind::U16 => {
                    if kind == &OperandKind::Reg && value >= u32::from(function.reg_count) {
                        let empty_block = (op == Op::Call && index == 2 && values[3] == 0)
                            || (op == Op::Construct && index == 1 && values[2] == 0);
                        if !empty_block {
                            return Err(format!(
                                "{}: registrador {value} fora da faixa em pc {pc}",
                                function.name
                            ));
                        }
                    }
                }
                OperandKind::Slot => {
                    if value >= u32::from(function.feedback_count) {
                        return Err(format!(
                            "{}: slot de feedback {value} fora da faixa em pc {pc}",
                            function.name
                        ));
                    }
                }
                OperandKind::Jump => {
                    if value as usize > function.code.len()
                        || (value as usize != function.code.len() && !starts.contains(&value))
                    {
                        return Err(format!(
                            "{}: salto para {value} inválido em pc {pc}",
                            function.name
                        ));
                    }
                }
                OperandKind::Index => {
                    if constant_index(op) && (value as usize) >= function.constants.len() {
                        return Err(format!(
                            "{}: constante {value} fora da faixa em pc {pc}",
                            function.name
                        ));
                    }
                    if name_index(op)
                        && function
                            .constants
                            .get(value as usize)
                            .and_then(|c| c.as_utf16())
                            .is_none()
                    {
                        return Err(format!(
                            "{}: nome {value} não é string em pc {pc}",
                            function.name
                        ));
                    }
                    if op == Op::CreateClosure && (value as usize) >= function.functions.len() {
                        return Err(format!(
                            "{}: função {value} fora da faixa em pc {pc}",
                            function.name
                        ));
                    }
                }
            }
        }
        pc += len;
    }
    for entry in &function.exceptions {
        if entry.start > entry.end
            || entry.end as usize > function.code.len()
            || !starts.contains(&entry.start)
            || (entry.handler as usize != function.code.len() && !starts.contains(&entry.handler))
            || entry.handler < entry.end
        {
            return Err(format!(
                "{}: entrada de exceção inválida [{}..{}) -> {}",
                function.name, entry.start, entry.end, entry.handler
            ));
        }
    }
    for nested in &function.functions {
        verify(nested)?;
    }
    Ok(())
}
