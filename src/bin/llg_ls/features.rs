//! features — LSP feature implementations over the shared compile/model layer.
//!
//! Cached feature queries are pure functions of a shared [`Analysis`] and a
//! position; [`semantic_tokens_for_open_document`] is the one exception, a blocking
//! isolated compile of an admitted open buffer. No `Client` and no async here: the
//! backend (`lsp.rs`, `lsp/`) owns caching, staging, scheduling and requests.
//!
//! [`Diag`] and `TokenInfo`/`FileTokens` positions are 1-based; the other feature
//! functions take 0-based LSP line and column values.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tower_lsp::lsp_types::{
    CompletionItem, CompletionItemKind, Diagnostic as LspDiagnostic, DiagnosticSeverity,
    DocumentSymbol, Hover, HoverContents, LSPAny, LSPObject, Location, MarkupContent, MarkupKind,
    NumberOrString, Position, Range, SemanticTokens, SymbolInformation, SymbolKind, Url,
};

use crate::semantic_tokens;
use llg::cancel::{CancelToken, Cancelled};
use llg::core::compile::{self, CompileOpts};
use llg::core::compile::{Diag, Severity};
use llg::core::design_checks::{self, DesignDiag, Reporter};
use llg::core::elab::Val;
use llg::core::lint::{self, LintConfig, LintDiag, LintRegistry, LintSeverity, RuleConfig};
use llg::core::macros;
use llg::core::model::{
    ClassDef, ClassFieldDef, DesignModel, Direction, EnumConstDef, FuncArgDef, FuncDef,
    InstanceModel, ModuleDef, PackageDef, ParamModel, PortModel, SignalModel, SymKind, TypeInfo,
};
use llg::core::tokens::{self, DeclTarget, FileTokens, ParseDeclPositions, TokenInfo};
use llg::profile::Stage;

// ── Analysis ──────────────────────────────────────────────────────────────────

mod analysis;
mod package_context;
mod protected;
mod requests;
mod slang;
mod source_graph;
mod symbol_index;

pub(crate) use analysis::*;
pub(crate) use package_context::*;
pub(crate) use protected::*;
pub(crate) use requests::*;
pub(crate) use slang::*;
pub(crate) use source_graph::*;
pub(crate) use symbol_index::*;

#[cfg(test)]
mod tests;
