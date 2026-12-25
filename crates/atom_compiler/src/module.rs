//! Compilação de módulos ES: `import`, `export` e objeto de exportações.

use atom_bytecode::Op;
use oxc_ast::ast::*;

use crate::context::{CResult, CompileError, Compiler};

impl<'b, 'a> Compiler<'b, 'a> {
    /// Inicializa o objeto de exportações do módulo em um registrador fixo.
    pub fn compile_module_prologue(&mut self) -> CResult<()> {
        self.emit_at(Op::NewObject, &[]);
        let exports = self.store_acc();
        self.module_exports = Some(exports);
        Ok(())
    }

    /// Retorna o módulo ao final, devolvendo o objeto de exportações.
    pub fn compile_module_epilogue(&mut self) -> CResult<()> {
        let Some(exports) = self.module_exports else {
            return Err(CompileError::new("módulo sem objeto de exportações"));
        };
        self.emit_at(Op::LoadReg, &[u32::from(exports)]);
        self.emit_at(Op::Return, &[]);
        Ok(())
    }

    fn exports_reg(&self) -> CResult<u16> {
        self.module_exports
            .ok_or_else(|| CompileError::new("export fora de módulo"))
    }

    /// Compila `import ... from "..."`.
    pub fn compile_import(&mut self, decl: &'b ImportDeclaration<'a>) -> CResult<()> {
        if !self.is_module {
            return Err(CompileError::new("import só é válido em módulo"));
        }
        let source = self.builder.string_constant(decl.source.value.as_str());
        self.emit_at(Op::ImportModule, &[source]);
        let namespace = self.store_acc();
        if let Some(specifiers) = &decl.specifiers {
            for specifier in specifiers {
                match specifier {
                    ImportDeclarationSpecifier::ImportSpecifier(spec) => {
                        self.declare_import_local(spec.local.name.as_str());
                        let imported = module_export_name(&spec.imported);
                        let key = self.builder.string_constant(&imported);
                        let fb = u32::from(self.builder.alloc_feedback());
                        self.emit_at(Op::GetProp, &[u32::from(namespace), key, fb]);
                        let local = self.name(spec.local.name.as_str());
                        self.emit_at(Op::InitName, &[local]);
                    }
                    ImportDeclarationSpecifier::ImportDefaultSpecifier(spec) => {
                        self.declare_import_local(spec.local.name.as_str());
                        let key = self.builder.string_constant("default");
                        let fb = u32::from(self.builder.alloc_feedback());
                        self.emit_at(Op::GetProp, &[u32::from(namespace), key, fb]);
                        let local = self.name(spec.local.name.as_str());
                        self.emit_at(Op::InitName, &[local]);
                    }
                    ImportDeclarationSpecifier::ImportNamespaceSpecifier(spec) => {
                        self.declare_import_local(spec.local.name.as_str());
                        self.emit_at(Op::LoadReg, &[u32::from(namespace)]);
                        let local = self.name(spec.local.name.as_str());
                        self.emit_at(Op::InitName, &[local]);
                    }
                }
            }
        }
        self.builder.free_reg(namespace);
        Ok(())
    }

    fn declare_import_local(&mut self, name: &str) {
        let index = self.name(name);
        self.emit_at(Op::DeclareLet, &[index]);
    }

    /// Compila `export { ... }`, `export decl` e reexportações nomeadas.
    pub fn compile_export_named(&mut self, decl: &'b ExportNamedDeclaration<'a>) -> CResult<()> {
        let exports = self.exports_reg()?;
        if let Some(declaration) = &decl.declaration {
            let mut names = Vec::new();
            crate::context::binding_names_of_declaration(declaration, &mut names);
            self.compile_declaration(declaration)?;
            for name in names {
                let local = self.name(&name);
                self.emit_at(Op::LoadName, &[local]);
                let key = self.builder.string_constant(&name);
                self.emit_at(Op::DefineProp, &[u32::from(exports), key]);
            }
        }
        if let Some(source) = &decl.source {
            let source_index = self.builder.string_constant(source.value.as_str());
            self.emit_at(Op::ImportModule, &[source_index]);
            let namespace = self.store_acc();
            for specifier in &decl.specifiers {
                let local_name = module_export_name(&specifier.local);
                let exported = module_export_name(&specifier.exported);
                let key = self.builder.string_constant(&local_name);
                let fb = u32::from(self.builder.alloc_feedback());
                self.emit_at(Op::GetProp, &[u32::from(namespace), key, fb]);
                let exported_key = self.builder.string_constant(&exported);
                self.emit_at(Op::DefineProp, &[u32::from(exports), exported_key]);
            }
            self.builder.free_reg(namespace);
        } else {
            for specifier in &decl.specifiers {
                let local_name = module_export_name(&specifier.local);
                let exported = module_export_name(&specifier.exported);
                let local = self.name(&local_name);
                self.emit_at(Op::LoadName, &[local]);
                let key = self.builder.string_constant(&exported);
                self.emit_at(Op::DefineProp, &[u32::from(exports), key]);
            }
        }
        Ok(())
    }

    /// Compila `export default ...`.
    pub fn compile_export_default(
        &mut self,
        decl: &'b ExportDefaultDeclaration<'a>,
    ) -> CResult<()> {
        let exports = self.exports_reg()?;
        match &decl.declaration {
            ExportDefaultDeclarationKind::FunctionDeclaration(func) => {
                if let Some(id) = &func.id {
                    let name = id.name.as_str().to_string();
                    let index = self.name(&name);
                    self.emit_at(Op::DeclareVar, &[index]);
                    let info = self.compile_function(func, crate::FnKind::Normal)?;
                    let function_index = self.builder.add_function(info);
                    self.emit_at(Op::CreateClosure, &[function_index]);
                    self.emit_at(Op::InitName, &[index]);
                    self.emit_at(Op::LoadName, &[index]);
                } else {
                    let info = self.compile_function(func, crate::FnKind::Normal)?;
                    let function_index = self.builder.add_function(info);
                    self.emit_at(Op::CreateClosure, &[function_index]);
                }
            }
            ExportDefaultDeclarationKind::ClassDeclaration(class) => {
                self.compile_class(class)?;
                if let Some(id) = &class.id {
                    let name = self.name(id.name.as_str());
                    self.emit_at(Op::LoadName, &[name]);
                }
            }
            other => {
                self.compile_export_default_expr(other)?;
            }
        }
        let key = self.builder.string_constant("default");
        self.emit_at(Op::DefineProp, &[u32::from(exports), key]);
        Ok(())
    }

    /// Compila `export * from "..."`.
    pub fn compile_export_all(&mut self, decl: &'b ExportAllDeclaration<'a>) -> CResult<()> {
        let exports = self.exports_reg()?;
        let source = self.builder.string_constant(decl.source.value.as_str());
        self.emit_at(Op::ImportModule, &[source]);
        let namespace = self.store_acc();
        self.emit_at(Op::ExportStar, &[u32::from(exports), u32::from(namespace)]);
        if let Some(exported) = &decl.exported {
            let name = module_export_name(exported);
            let key = self.builder.string_constant(&name);
            let fb = u32::from(self.builder.alloc_feedback());
            self.emit_at(Op::GetProp, &[u32::from(namespace), key, fb]);
            self.emit_at(Op::DefineProp, &[u32::from(exports), key]);
        }
        self.builder.free_reg(namespace);
        Ok(())
    }

    fn compile_declaration(&mut self, declaration: &'b Declaration<'a>) -> CResult<()> {
        match declaration {
            Declaration::VariableDeclaration(decl) => self.compile_var_decl(decl),
            Declaration::FunctionDeclaration(func) => {
                if let Some(id) = &func.id {
                    let name = id.name.as_str().to_string();
                    let index = self.name(&name);
                    self.emit_at(Op::DeclareVar, &[index]);
                    let info = self.compile_function(func, crate::FnKind::Normal)?;
                    let function_index = self.builder.add_function(info);
                    self.emit_at(Op::CreateClosure, &[function_index]);
                    self.emit_at(Op::InitName, &[index]);
                }
                Ok(())
            }
            Declaration::ClassDeclaration(class) => self.compile_class(class),
            _ => Err(CompileError::new(
                "sintaxe TypeScript em export deve ser transpilada antes",
            )),
        }
    }
}

fn module_export_name(name: &ModuleExportName<'_>) -> String {
    match name {
        ModuleExportName::IdentifierName(name) => name.name.as_str().to_string(),
        ModuleExportName::IdentifierReference(name) => name.name.as_str().to_string(),
        ModuleExportName::StringLiteral(literal) => literal.value.as_str().to_string(),
    }
}
