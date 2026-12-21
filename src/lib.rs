use napi::bindgen_prelude::*;
use napi_derive::napi;
use node_modules_tools_core as core;
use serde_json::Value;

#[napi(object)]
pub struct JsPackageSizeInput {
    pub name: String,
    pub version: String,
    pub filepath: String,
    pub workspace: Option<bool>,
}

#[napi(object)]
pub struct JsCategorySize {
    pub bytes: f64,
    pub count: f64,
}

#[napi(object)]
pub struct JsInstallSize {
    pub bytes: f64,
    pub categories: std::collections::HashMap<String, JsCategorySize>,
}

#[napi(object)]
pub struct JsListOptions {
    pub cwd: String,
    pub depth: Option<u32>,
    pub monorepo: Option<bool>,
    pub workspace: Option<bool>,
}

#[napi(object)]
pub struct JsPackageResolved {
    pub module: String,
    pub package_json: Value,
    pub install_size: Option<JsInstallSize>,
}

#[napi(object)]
pub struct JsPackageNode {
    pub name: String,
    pub version: String,
    pub spec: String,
    pub filepath: String,
    pub resolved_name: Option<String>,
    pub dependencies: Vec<String>,
    pub peer_dependencies: Option<Vec<String>>,
    pub workspace: Option<bool>,
    pub private: Option<bool>,
    pub clusters: Vec<String>,
    pub dependents: Vec<String>,
    pub depth: u32,
    pub orphaned: Option<bool>,
    pub shallowest_dependent: Option<Vec<String>>,
    pub flat_dependencies: Vec<String>,
    pub flat_dependents: Vec<String>,
    pub flat_clusters: Vec<String>,
    pub resolved: JsPackageResolved,
}

#[napi(object)]
pub struct JsListResult {
    pub root: String,
    pub package_manager: String,
    pub package_manager_version: Option<String>,
    pub packages: Vec<JsPackageNode>,
    pub catalogs: Option<Value>,
}

fn to_js_size(info: core::PackageInstallSizeInfo) -> JsInstallSize {
    JsInstallSize {
        bytes: info.bytes as f64,
        categories: info
            .categories
            .into_iter()
            .map(|(k, v)| {
                (
                    k,
                    JsCategorySize {
                        bytes: v.bytes as f64,
                        count: v.count as f64,
                    },
                )
            })
            .collect(),
    }
}

fn to_js_node(node: core::PackageNode) -> JsPackageNode {
    JsPackageNode {
        name: node.name,
        version: node.version,
        spec: node.spec,
        filepath: node.filepath,
        resolved_name: node.resolved_name,
        dependencies: node.dependencies.into_iter().collect(),
        peer_dependencies: node.peer_dependencies.map(|s| s.into_iter().collect()),
        workspace: node.workspace,
        private: node.private,
        clusters: node.clusters.into_iter().collect(),
        dependents: node.dependents.into_iter().collect(),
        depth: node.depth,
        orphaned: node.orphaned,
        shallowest_dependent: node.shallowest_dependent.map(|s| s.into_iter().collect()),
        flat_dependencies: node.flat_dependencies.into_iter().collect(),
        flat_dependents: node.flat_dependents.into_iter().collect(),
        flat_clusters: node.flat_clusters.into_iter().collect(),
        resolved: JsPackageResolved {
            module: node.resolved.module.as_str().to_string(),
            package_json: Value::Object(node.resolved.package_json),
            install_size: node.resolved.install_size.map(to_js_size),
        },
    }
}

/// Analyze a package.json object and return its module type.
#[napi]
pub fn analyze_package_module_type(pkg_json: Value) -> String {
    core::analyze_package_module_type(&pkg_json)
        .as_str()
        .to_string()
}

/// Guess the install-size category for a file path relative to a package root.
#[napi]
pub fn guess_file_category(file: String) -> String {
    core::guess_file_category(&file).as_str().to_string()
}

/// Compute installed size for a package directory.
#[napi]
pub fn get_package_install_size(pkg: JsPackageSizeInput) -> Option<JsInstallSize> {
    core::get_package_install_size(&core::PackageSizeInput {
        name: pkg.name,
        version: pkg.version,
        filepath: pkg.filepath,
        workspace: pkg.workspace.unwrap_or(false),
    })
    .map(to_js_size)
}

/// Scan local `node_modules` and return a resolved dependency graph.
#[napi]
pub async fn list_package_dependencies(options: JsListOptions) -> Result<JsListResult> {
    let core_options = core::ListPackageDependenciesOptions {
        cwd: options.cwd,
        depth: options.depth.unwrap_or(999),
        monorepo: options.monorepo.unwrap_or(false),
        workspace: options.workspace.unwrap_or(true),
    };

    let result =
        napi::tokio::task::spawn_blocking(move || core::list_package_dependencies(core_options))
            .await
            .map_err(|err| Error::from_reason(format!("list task failed: {err}")))?
            .map_err(|err| Error::from_reason(err.to_string()))?;

    let catalogs = result
        .catalogs
        .map(|catalogs| serde_json::to_value(catalogs).unwrap_or(Value::Null));

    Ok(JsListResult {
        root: result.root,
        package_manager: result.package_manager,
        package_manager_version: result.package_manager_version,
        packages: result.packages.into_iter().map(to_js_node).collect(),
        catalogs,
    })
}
