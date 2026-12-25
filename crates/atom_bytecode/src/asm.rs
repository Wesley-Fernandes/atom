//! Construção de código: emite opcodes e operandos de tamanho fixo.

use std::rc::Rc;

use crate::op::{instruction_len, op_from_u8, operands};
use crate::{Constant, ExceptionEntry, FunctionInfo, Op, OperandKind, SourcePosition};

/// Montador de bytecode de uma função.
pub struct BytecodeBuilder {
    /// Nome da função.
    pub name: String,
    /// Bytes emitidos.
    pub code: Vec<u8>,
    /// Pool de constantes.
    pub constants: Vec<Constant>,
    /// Funções aninhadas.
    pub functions: Vec<Rc<FunctionInfo>>,
    /// Número total de registradores.
    pub reg_count: u16,
    /// Número de parâmetros formais.
    pub param_count: u16,
    /// Próximo slot de feedback.
    pub feedback_count: u16,
    /// Tabela de posições de origem.
    pub source_positions: Vec<SourcePosition>,
    /// Modo estrito.
    pub strict: bool,
    /// Função geradora.
    pub is_generator: bool,
    /// Função async.
    pub is_async: bool,
    /// Função arrow.
    pub is_arrow: bool,
    /// Construtor.
    pub is_constructor: bool,
    /// Construtor derivado.
    pub is_derived_constructor: bool,
    /// Expressão de função nomeada.
    pub is_named_expression: bool,
    /// Módulo ES.
    pub is_module: bool,
    position: (u32, u32),
    freed: Vec<u16>,
}

impl BytecodeBuilder {
    /// Cria um montador com a função ainda vazia.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            code: Vec::new(),
            constants: Vec::new(),
            functions: Vec::new(),
            reg_count: 0,
            param_count: 0,
            feedback_count: 0,
            source_positions: Vec::new(),
            strict: false,
            is_generator: false,
            is_async: false,
            is_arrow: false,
            is_constructor: false,
            is_derived_constructor: false,
            is_named_expression: false,
            is_module: false,
            position: (1, 1),
            freed: Vec::new(),
        }
    }

    /// Define a linha/coluna 1-based registrada nas próximas instruções.
    pub fn mark(&mut self, line: u32, column: u32) {
        self.position = (line.max(1), column.max(1));
    }

    /// Endereço do próximo byte a emitir.
    pub fn here(&self) -> usize {
        self.code.len()
    }

    /// Emite uma instrução com os operandos dados e devolve o pc inicial.
    pub fn emit(&mut self, op: Op, args: &[u32]) -> usize {
        let kinds = operands(op);
        assert_eq!(
            kinds.len(),
            args.len(),
            "instrução {op:?} espera {} operandos",
            kinds.len()
        );
        let start = self.code.len();
        self.source_positions.push(SourcePosition {
            pc: u32::try_from(start).expect("bytecode excede u32"),
            line: self.position.0,
            column: self.position.1,
        });
        self.code.push(op as u8);
        for (kind, value) in kinds.iter().zip(args.iter()) {
            match kind {
                OperandKind::Reg | OperandKind::Slot | OperandKind::U16 => {
                    let value = u16::try_from(*value).expect("operando u16 fora da faixa");
                    self.code.extend_from_slice(&value.to_le_bytes());
                }
                OperandKind::Index | OperandKind::Jump => {
                    self.code.extend_from_slice(&value.to_le_bytes());
                }
            }
        }
        start
    }

    /// Emite um salto com destino zerado e devolve o deslocamento do campo de
    /// destino para [`BytecodeBuilder::patch_jump`].
    pub fn emit_jump(&mut self, op: Op) -> usize {
        let start = self.emit(op, &[0]);
        start + 1
    }

    /// Corrige o destino absoluto de um salto já emitido.
    pub fn patch_jump(&mut self, operand_offset: usize, target: usize) {
        let target = u32::try_from(target).expect("alvo de salto excede u32");
        self.code[operand_offset..operand_offset + 4].copy_from_slice(&target.to_le_bytes());
    }

    /// Devolve um registrador temporário livre.
    pub fn alloc_reg(&mut self) -> u16 {
        if let Some(reg) = self.freed.pop() {
            return reg;
        }
        let reg = self.reg_count;
        self.reg_count = self
            .reg_count
            .checked_add(1)
            .expect("excesso de registradores");
        reg
    }

    /// Libera um registrador temporário.
    pub fn free_reg(&mut self, reg: u16) {
        self.freed.push(reg);
    }

    /// Aloca `count` registradores consecutivos e devolve o primeiro.
    pub fn alloc_regs(&mut self, count: u16) -> u16 {
        let start = self.reg_count;
        self.reg_count = self
            .reg_count
            .checked_add(count)
            .expect("excesso de registradores");
        start
    }

    /// Libera um bloco consecutivo de `count` registradores.
    pub fn free_regs(&mut self, start: u16, count: u16) {
        for offset in 0..count {
            self.freed.push(start + offset);
        }
    }

    /// Reserva um slot de feedback.
    pub fn alloc_feedback(&mut self) -> u16 {
        let slot = self.feedback_count;
        self.feedback_count = self
            .feedback_count
            .checked_add(1)
            .expect("excesso de slots de feedback");
        slot
    }

    /// Adiciona uma constante (reutiliza strings e números iguais).
    pub fn add_constant(&mut self, constant: Constant) -> u32 {
        if let Some(index) = self
            .constants
            .iter()
            .position(|existing| existing == &constant)
        {
            return u32::try_from(index).expect("pool excede u32");
        }
        let index = self.constants.len();
        self.constants.push(constant);
        u32::try_from(index).expect("pool excede u32")
    }

    /// Adiciona uma string UTF-8 ao pool (como UTF-16).
    pub fn string_constant(&mut self, text: &str) -> u32 {
        self.add_constant(Constant::string(text))
    }

    /// Adiciona uma string UTF-16 ao pool.
    pub fn units_constant(&mut self, units: &[u16]) -> u32 {
        self.add_constant(Constant::String(units.to_vec()))
    }

    /// Adiciona um número ao pool.
    pub fn number_constant(&mut self, number: f64) -> u32 {
        self.add_constant(Constant::Number(number))
    }

    /// Registra uma função aninhada e devolve o índice para `CreateClosure`.
    pub fn add_function(&mut self, function: Rc<FunctionInfo>) -> u32 {
        let index = self.functions.len();
        self.functions.push(function);
        u32::try_from(index).expect("funções excedem u32")
    }

    /// Finaliza a função com a tabela de exceções fornecida.
    pub fn finish(self, exceptions: Vec<ExceptionEntry>) -> FunctionInfo {
        FunctionInfo {
            name: self.name,
            code: self.code,
            constants: self.constants,
            functions: self.functions,
            reg_count: self.reg_count,
            param_count: self.param_count,
            feedback_count: self.feedback_count,
            exceptions,
            source_positions: self.source_positions,
            strict: self.strict,
            is_generator: self.is_generator,
            is_async: self.is_async,
            is_arrow: self.is_arrow,
            is_constructor: self.is_constructor,
            is_derived_constructor: self.is_derived_constructor,
            is_named_expression: self.is_named_expression,
            is_module: self.is_module,
        }
    }
}

/// Lê `u16` little-endian no deslocamento dado.
pub fn read_u16(code: &[u8], pos: usize) -> Option<u16> {
    let bytes = code.get(pos..pos + 2)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

/// Lê `u32` little-endian no deslocamento dado.
pub fn read_u32(code: &[u8], pos: usize) -> Option<u32> {
    let bytes = code.get(pos..pos + 4)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Decodifica a instrução em `pc`, devolvendo o opcode e os operandos crus.
pub fn decode_instruction(code: &[u8], pc: usize) -> Option<(Op, [u32; 5], usize)> {
    let op = op_from_u8(*code.get(pc)?)?;
    let kinds = operands(op);
    let mut values = [0u32; 5];
    let mut cursor = pc + 1;
    for (index, kind) in kinds.iter().enumerate() {
        let value = match kind {
            OperandKind::Reg | OperandKind::Slot | OperandKind::U16 => {
                u32::from(read_u16(code, cursor)?)
            }
            OperandKind::Index | OperandKind::Jump => read_u32(code, cursor)?,
        };
        values[index] = value;
        cursor += kind.width();
    }
    let _ = instruction_len(op);
    Some((op, values, cursor - pc))
}
