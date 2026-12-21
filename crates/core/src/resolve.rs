use crate::analyze_esm::analyze_package_module_type;
use crate::package_json::{object_keys, read_package_json};
use crate::size::get_package_install_size;
use crate::types::{
    name_from_spec, pick_package_json_fields, PackageNode, PackageResolved, PackageSizeInput,
};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

pub fn resolve_peer_dependencies(pkg: &mut PackageNode, package_json: &Value) {
    let peer_names = object_keys(package_json, "peerDependencies");
    if peer_names.is_empty() {
        return;
    }

    let mut name_to_spec = std::collections::BTreeMap::new();
    for dep in &pkg.dependencies {
        name_to_spec.insert(name_from_spec(dep).to_string(), dep.clone());
    }

    let mut peers = BTreeSet::new();
    for peer_name in peer_names {
        if let Some(spec) = name_to_spec.get(&peer_name) {
            peers.insert(spec.clone());
        }
    }
    if !peers.is_empty() {
        pkg.peer_dependencies = Some(peers);
    }
}

pub fn resolve_package(pkg: &mut PackageNode) {
    let manifest = Path::new(&pkg.filepath).join("package.json");
    if manifest.exists() {
        match read_package_json(&manifest) {
            Ok(json) => {
                resolve_peer_dependencies(pkg, &json);
                let module = analyze_package_module_type(&json);
                let install_size = get_package_install_size(&PackageSizeInput {
                    name: pkg.name.clone(),
                    version: pkg.version.clone(),
                    filepath: pkg.filepath.clone(),
                    workspace: pkg.workspace == Some(true),
                });
                pkg.resolved = PackageResolved {
                    module,
                    package_json: pick_package_json_fields(&json),
                    install_size,
                };
            }
            Err(_) => {
                pkg.filepath.clear();
                pkg.resolved = PackageResolved {
                    module: crate::types::PackageModuleType::Unknown,
                    package_json: serde_json::Map::new(),
                    install_size: None,
                };
            }
        }
    } else {
        pkg.filepath.clear();
        pkg.resolved = PackageResolved {
            module: crate::types::PackageModuleType::Unknown,
            package_json: serde_json::Map::new(),
            install_size: None,
        };
    }
}
