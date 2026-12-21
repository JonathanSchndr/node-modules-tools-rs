use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const CLUSTER_DEP_PROD: &str = "dep:prod";
pub const CLUSTER_DEP_DEV: &str = "dep:dev";
pub const CLUSTER_DEP_OPTIONAL: &str = "dep:optional";

pub const PACKAGE_JSON_KEYS: &[&str] = &[
    "author",
    "authors",
    "bin",
    "bugs",
    "dependencies",
    "description",
    "devDependencies",
    "engines",
    "exports",
    "funding",
    "fundings",
    "homepage",
    "imports",
    "keywords",
    "license",
    "licenses",
    "main",
    "module",
    "name",
    "optionalDependencies",
    "peerDependencies",
    "peerDependenciesMeta",
    "repository",
    "types",
    "version",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PackageModuleType {
    Cjs,
    Esm,
    Dual,
    Faux,
    Dts,
    Bin,
    Unknown,
}

impl PackageModuleType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cjs => "cjs",
            Self::Esm => "esm",
            Self::Dual => "dual",
            Self::Faux => "faux",
            Self::Dts => "dts",
            Self::Bin => "bin",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileCategory {
    Comp,
    Css,
    Doc,
    Dts,
    Html,
    Image,
    Js,
    Json,
    Other,
    Test,
    Ts,
    Bin,
    Map,
    Wasm,
    Flow,
    Font,
}

impl FileCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Comp => "comp",
            Self::Css => "css",
            Self::Doc => "doc",
            Self::Dts => "dts",
            Self::Html => "html",
            Self::Image => "image",
            Self::Js => "js",
            Self::Json => "json",
            Self::Other => "other",
            Self::Test => "test",
            Self::Ts => "ts",
            Self::Bin => "bin",
            Self::Map => "map",
            Self::Wasm => "wasm",
            Self::Flow => "flow",
            Self::Font => "font",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CategorySize {
    pub bytes: u64,
    pub count: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PackageInstallSizeInfo {
    pub bytes: u64,
    pub categories: BTreeMap<String, CategorySize>,
}

#[derive(Debug, Clone, Default)]
pub struct PackageSizeInput {
    pub name: String,
    pub version: String,
    pub filepath: String,
    pub workspace: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListPackageDependenciesOptions {
    pub cwd: String,
    #[serde(default = "default_depth")]
    pub depth: u32,
    #[serde(default)]
    pub monorepo: bool,
    #[serde(default = "default_true")]
    pub workspace: bool,
}

fn default_depth() -> u32 {
    999
}

fn default_true() -> bool {
    true
}

impl Default for ListPackageDependenciesOptions {
    fn default() -> Self {
        Self {
            cwd: ".".into(),
            depth: default_depth(),
            monorepo: false,
            workspace: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageResolved {
    pub module: PackageModuleType,
    pub package_json: Map<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install_size: Option<PackageInstallSizeInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageNode {
    pub name: String,
    pub version: String,
    pub spec: String,
    pub filepath: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved_name: Option<String>,
    pub dependencies: BTreeSet<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer_dependencies: Option<BTreeSet<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub private: Option<bool>,
    pub clusters: BTreeSet<String>,
    pub dependents: BTreeSet<String>,
    pub depth: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orphaned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shallowest_dependent: Option<BTreeSet<String>>,
    pub flat_dependencies: BTreeSet<String>,
    pub flat_dependents: BTreeSet<String>,
    pub flat_clusters: BTreeSet<String>,
    pub resolved: PackageResolved,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListPackageDependenciesResult {
    pub root: String,
    pub package_manager: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_manager_version: Option<String>,
    pub packages: Vec<PackageNode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub catalogs: Option<BTreeMap<String, BTreeMap<String, String>>>,
}

pub fn pick_package_json_fields(json: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    let Some(obj) = json.as_object() else {
        return out;
    };
    for key in PACKAGE_JSON_KEYS {
        if let Some(value) = obj.get(*key) {
            out.insert((*key).to_string(), value.clone());
        }
    }
    out
}

pub fn spec_of(name: &str, version: &str) -> String {
    format!("{name}@{version}")
}

pub fn name_from_spec(spec: &str) -> &str {
    match spec.rfind('@') {
        Some(idx) if idx > 0 => &spec[..idx],
        _ => spec,
    }
}
