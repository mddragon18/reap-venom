use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Represents a detected project
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    /// Project root directory
    pub root: PathBuf,

    /// Project type (Foundry, Hardhat, etc.)
    pub project_type: ProjectType,

    /// Project name
    pub name: String,

    /// Detected contracts
    pub contracts: Vec<Contract>,

    /// Source directories
    pub src_dirs: Vec<PathBuf>,

    /// Test directories  
    pub test_dirs: Vec<PathBuf>,
}

/// Supported project types
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectType {
    /// Foundry project (foundry.toml)
    Foundry,
    /// Hardhat project (hardhat.config.js/ts)
    Hardhat,
    /// Truffle project (truffle-config.js)
    Truffle,
    /// Raw Solidity files
    RawSolidity,
    /// Unknown project type
    Unknown,
}

/// Represents a Solidity contract
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Contract {
    /// Contract name
    pub name: String,

    /// File path relative to project root
    pub path: PathBuf,

    /// Contract kind
    pub kind: ContractKind,

    /// Detected pragmas
    pub solidity_version: Option<String>,

    /// Lines of code
    pub loc: usize,

    /// Imported contracts/libraries
    pub imports: Vec<String>,

    /// Detected functions
    pub functions: Vec<FunctionInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContractKind {
    Contract,
    Interface,
    Library,
    Abstract,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FunctionInfo {
    pub name: String,
    pub visibility: Visibility,
    pub state_mutability: StateMutability,
    pub line: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Visibility {
    Public,
    External,
    Internal,
    Private,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StateMutability {
    Pure,
    View,
    Payable,
    NonPayable,
}

impl Project {
    /// Detect project type from a directory
    pub fn detect(path: &Path) -> crate::Result<Self> {
        let project_type = Self::detect_type(path);
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
            .to_string();

        let (src_dirs, test_dirs) = match project_type {
            ProjectType::Foundry => (
                vec![path.join("src"), path.join("contracts")],
                vec![path.join("test"), path.join("tests")],
            ),
            ProjectType::Hardhat => (
                vec![path.join("contracts")],
                vec![path.join("test"), path.join("tests")],
            ),
            ProjectType::Truffle => (vec![path.join("contracts")], vec![path.join("test")]),
            _ => (vec![path.to_path_buf()], vec![]),
        };

        Ok(Self {
            root: path.to_path_buf(),
            project_type,
            name,
            contracts: Vec::new(), // Populated by parser
            src_dirs: src_dirs.into_iter().filter(|p| p.exists()).collect(),
            test_dirs: test_dirs.into_iter().filter(|p| p.exists()).collect(),
        })
    }

    fn detect_type(path: &Path) -> ProjectType {
        if path.join("foundry.toml").exists() {
            ProjectType::Foundry
        } else if path.join("hardhat.config.js").exists() || path.join("hardhat.config.ts").exists()
        {
            ProjectType::Hardhat
        } else if path.join("truffle-config.js").exists() {
            ProjectType::Truffle
        } else if path.join("contracts").exists() || path.join("src").exists() {
            ProjectType::RawSolidity
        } else {
            ProjectType::Unknown
        }
    }
}

impl std::fmt::Display for ProjectType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProjectType::Foundry => write!(f, "Foundry"),
            ProjectType::Hardhat => write!(f, "Hardhat"),
            ProjectType::Truffle => write!(f, "Truffle"),
            ProjectType::RawSolidity => write!(f, "Raw Solidity"),
            ProjectType::Unknown => write!(f, "Unknown"),
        }
    }
}
