use reap_core::{Contract, ContractKind, FunctionInfo, StateMutability, Visibility};
use std::path::Path;
use tree_sitter::{Node, Parser, Tree};

/// Solidity source parser using tree-sitter
pub struct SolidityParser {
    parser: Parser,
}

/// Result of parsing a Solidity file
#[derive(Debug)]
pub struct ParsedContract {
    pub tree: Tree,
    pub source: String,
    pub contracts: Vec<Contract>,
}

impl SolidityParser {
    pub fn new() -> anyhow::Result<Self> {
        let mut parser = Parser::new();
        let language = tree_sitter_solidity::LANGUAGE;
        parser
            .set_language(&language.into())
            .map_err(|e| anyhow::anyhow!("Failed to set language: {}", e))?;

        Ok(Self { parser })
    }

    /// Parse a Solidity source string
    pub fn parse(&mut self, source: &str, path: &Path) -> anyhow::Result<ParsedContract> {
        let tree = self
            .parser
            .parse(source, None)
            .ok_or_else(|| anyhow::anyhow!("Failed to parse source"))?;

        let contracts = self.extract_contracts(&tree, source, path)?;

        Ok(ParsedContract {
            tree,
            source: source.to_string(),
            contracts,
        })
    }

    /// Parse a Solidity file
    pub fn parse_file(&mut self, path: &Path) -> anyhow::Result<ParsedContract> {
        let source = std::fs::read_to_string(path)?;
        self.parse(&source, path)
    }

    fn extract_contracts(
        &self,
        tree: &Tree,
        source: &str,
        path: &Path,
    ) -> anyhow::Result<Vec<Contract>> {
        let mut contracts = Vec::new();
        let root = tree.root_node();

        // Find pragma
        let solidity_version = self.find_pragma(&root, source);

        // Find imports
        let imports = self.find_imports(&root, source);

        // Traverse to find contract definitions
        let mut cursor = root.walk();
        for child in root.children(&mut cursor) {
            if let Some(contract) =
                self.extract_contract(&child, source, path, &solidity_version, &imports)?
            {
                contracts.push(contract);
            }
        }

        Ok(contracts)
    }

    fn extract_contract(
        &self,
        node: &Node,
        source: &str,
        path: &Path,
        solidity_version: &Option<String>,
        imports: &[String],
    ) -> anyhow::Result<Option<Contract>> {
        let kind_str = node.kind();

        let kind = match kind_str {
            "contract_declaration" => ContractKind::Contract,
            "interface_declaration" => ContractKind::Interface,
            "library_declaration" => ContractKind::Library,
            _ => return Ok(None),
        };

        // Get contract name
        let name = node
            .child_by_field_name("name")
            .and_then(|n| n.utf8_text(source.as_bytes()).ok())
            .unwrap_or("Unknown")
            .to_string();

        // Check if abstract
        let is_abstract = node
            .children(&mut node.walk())
            .any(|c| c.kind() == "abstract");

        let kind = if is_abstract {
            ContractKind::Abstract
        } else {
            kind
        };

        // Get body and extract functions
        let body = node.child_by_field_name("body");
        let functions = if let Some(body) = body {
            self.extract_functions(&body, source)
        } else {
            Vec::new()
        };

        // Count lines
        let loc = node.end_position().row - node.start_position().row + 1;

        Ok(Some(Contract {
            name,
            path: path.to_path_buf(),
            kind,
            solidity_version: solidity_version.clone(),
            loc,
            imports: imports.to_vec(),
            functions,
        }))
    }

    fn extract_functions(&self, body: &Node, source: &str) -> Vec<FunctionInfo> {
        let mut functions = Vec::new();

        let mut cursor = body.walk();
        for child in body.children(&mut cursor) {
            if child.kind() == "function_definition" {
                if let Some(func) = self.extract_function(&child, source) {
                    functions.push(func);
                }
            }
        }

        functions
    }

    fn extract_function(&self, node: &Node, source: &str) -> Option<FunctionInfo> {
        let name = node
            .child_by_field_name("name")
            .and_then(|n| n.utf8_text(source.as_bytes()).ok())
            .unwrap_or("fallback")
            .to_string();

        // Find visibility and state mutability from children
        let mut visibility = Visibility::Public; // default
        let mut state_mutability = StateMutability::NonPayable;

        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            match child.kind() {
                "visibility" => {
                    if let Ok(vis_text) = child.utf8_text(source.as_bytes()) {
                        visibility = match vis_text {
                            "public" => Visibility::Public,
                            "external" => Visibility::External,
                            "internal" => Visibility::Internal,
                            "private" => Visibility::Private,
                            _ => Visibility::Public,
                        };
                    }
                }
                "state_mutability" => {
                    if let Ok(mut_text) = child.utf8_text(source.as_bytes()) {
                        state_mutability = match mut_text {
                            "pure" => StateMutability::Pure,
                            "view" => StateMutability::View,
                            "payable" => StateMutability::Payable,
                            _ => StateMutability::NonPayable,
                        };
                    }
                }
                _ => {}
            }
        }

        Some(FunctionInfo {
            name,
            visibility,
            state_mutability,
            line: node.start_position().row + 1,
        })
    }

    fn find_pragma(&self, root: &Node, source: &str) -> Option<String> {
        let mut cursor = root.walk();
        for child in root.children(&mut cursor) {
            if child.kind() == "pragma_directive" {
                return child
                    .utf8_text(source.as_bytes())
                    .ok()
                    .map(|s| s.to_string());
            }
        }
        None
    }

    fn find_imports(&self, root: &Node, source: &str) -> Vec<String> {
        let mut imports = Vec::new();
        let mut cursor = root.walk();

        for child in root.children(&mut cursor) {
            if child.kind() == "import_directive" {
                if let Ok(text) = child.utf8_text(source.as_bytes()) {
                    imports.push(text.to_string());
                }
            }
        }

        imports
    }
}

impl Default for SolidityParser {
    fn default() -> Self {
        Self::new().expect("Failed to create parser")
    }
}
