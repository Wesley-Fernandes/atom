//! Estruturas imutáveis do bytecode: constantes, funções, tabela de exceções e
//! posições de origem (ADR 0003).

use std::fmt;
use std::rc::Rc;

/// Constante imaterializada do pool de uma função.
#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    /// Número IEEE-754.
    Number(f64),
    /// String em unidades UTF-16.
    String(Vec<u16>),
    /// Literal BigInt em texto decimal UTF-16 (sem sufixo `n`).
    BigInt(Vec<u16>),
}

impl Constant {
    /// Cria uma constante de string a partir de texto UTF-8.
    pub fn string(text: &str) -> Self {
        Self::String(text.encode_utf16().collect())
    }

    /// Cria uma constante BigInt a partir de texto decimal UTF-8.
    pub fn bigint(text: &str) -> Self {
        Self::BigInt(text.encode_utf16().collect())
    }

    /// Retorna as unidades UTF-16 se for string.
    pub fn as_utf16(&self) -> Option<&[u16]> {
        match self {
            Self::String(units) => Some(units),
            Self::Number(_) | Self::BigInt(_) => None,
        }
    }

    /// Retorna as unidades UTF-16 se for um literal BigInt.
    pub fn as_bigint_utf16(&self) -> Option<&[u16]> {
        match self {
            Self::BigInt(units) => Some(units),
            Self::Number(_) | Self::String(_) => None,
        }
    }
}

impl fmt::Display for Constant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(number) => write!(f, "{number}"),
            Self::String(units) => write!(f, "{}", escape_utf16(units)),
            Self::BigInt(units) => write!(f, "{}n", String::from_utf16_lossy(units)),
        }
    }
}

/// Escapa uma string UTF-16 para exibição textual estável.
pub fn escape_utf16(units: &[u16]) -> String {
    let mut out = String::from("\"");
    for item in char::decode_utf16(units.iter().copied()) {
        match item {
            Ok('"') => out.push_str("\\\""),
            Ok('\\') => out.push_str("\\\\"),
            Ok('\n') => out.push_str("\\n"),
            Ok('\r') => out.push_str("\\r"),
            Ok('\t') => out.push_str("\\t"),
            Ok(ch) if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            Ok(ch) => out.push(ch),
            Err(surrogate) => out.push_str(&format!("\\u{:04x}", surrogate.unpaired_surrogate())),
        }
    }
    out.push('"');
    out
}

/// Posição de origem de uma instrução: `pc` em bytes, linha e coluna 1-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourcePosition {
    /// Deslocamento em bytes no código.
    pub pc: u32,
    /// Linha (1-based).
    pub line: u32,
    /// Coluna em unidades UTF-16 (1-based).
    pub column: u32,
}

/// Entrada da tabela de exceções: cobre `pc` em `[start, end)` e salta para
/// `handler` após restaurar o ambiente até `env_depth`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExceptionEntry {
    /// Primeiro pc coberto (inclusive).
    pub start: u32,
    /// Fim do intervalo (exclusivo).
    pub end: u32,
    /// Destino do tratamento.
    pub handler: u32,
    /// Profundidade da pilha de ambientes no início do `try`.
    pub env_depth: u16,
}

/// Função compilada: código, pool de constantes, funções aninhadas e tabelas
/// laterais imutáveis.
#[derive(Debug, Clone)]
pub struct FunctionInfo {
    /// Nome usado em stack traces e no disassembler.
    pub name: String,
    /// Código em bytes.
    pub code: Vec<u8>,
    /// Pool de constantes.
    pub constants: Vec<Constant>,
    /// Funções aninhadas (alvo de `CreateClosure`).
    pub functions: Vec<Rc<FunctionInfo>>,
    /// Número de registradores locais.
    pub reg_count: u16,
    /// Número de parâmetros formais (para `length` e diagnóstico).
    pub param_count: u16,
    /// Número de slots de feedback por instância da função.
    pub feedback_count: u16,
    /// Tabela de exceções.
    pub exceptions: Vec<ExceptionEntry>,
    /// Tabela lateral `pc -> linha:coluna`.
    pub source_positions: Vec<SourcePosition>,
    /// Modo estrito.
    pub strict: bool,
    /// O corpo referencia `arguments` (ou precisa do array para parâmetros):
    /// quando `false`, o interpretador pode evitar materializar o array.
    pub uses_arguments: bool,
    /// A função precisa de célula de ambiente própria na chamada. Quando
    /// `false` (todas as ligações locais em registradores, sem `arguments`,
    /// `eval` ou nome de expressão), o ambiente do frame é o do closure.
    pub has_env: bool,
    /// Chave do escopo da função para os slots indexados do ambiente (0 = sem).
    pub env_key: u16,
    /// Quantidade de slots indexados na célula de ambiente da função.
    pub env_slots: u16,
    /// Função geradora.
    pub is_generator: bool,
    /// Função async (corpo compilado como gerador com `await` virando `yield`).
    pub is_async: bool,
    /// Função arrow (usa `this`/`new.target` lexicais).
    pub is_arrow: bool,
    /// Pode ser chamada com `new`.
    pub is_constructor: bool,
    /// Construtor derivado (`extends`).
    pub is_derived_constructor: bool,
    /// Expressão de função nomeada (liga o próprio nome no escopo interno).
    pub is_named_expression: bool,
    /// Código de módulo ES.
    pub is_module: bool,
}

impl FunctionInfo {
    /// Posição de origem do `pc` dado (procura a última entrada com `pc' <= pc`).
    pub fn position(&self, pc: u32) -> Option<(u32, u32)> {
        let index = self
            .source_positions
            .partition_point(|position| position.pc <= pc);
        if index == 0 {
            return None;
        }
        let position = self.source_positions[index - 1];
        Some((position.line, position.column))
    }

    /// Disassembla esta função (sem funções aninhadas).
    pub fn disassemble(&self) -> String {
        crate::disasm::disassemble(self)
    }
}
