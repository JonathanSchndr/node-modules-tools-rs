use crate::detect::{
    detect_package_manager, expand_workspace_packages, find_workspace_root, read_catalogs,
    read_workspace_globs,
};
use crate::error::{Error, Result};
use crate::graph::populate_raw_result;
use crate::package_json::{bool_field, object_keys, read_package_json, string_field};
use crate::resolve::resolve_package;
use crate::types::{
    spec_of, ListPackageDependenciesOptions, ListPackageDependenciesResult, PackageModuleType,
    PackageNode, PackageResolved, CLUSTER_DEP_DEV, CLUSTER_DEP_OPTIONAL, CLUSTER_DEP_PROD,
};
use rayon::prelude::*;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
struct DiscoveredPackage {
    name: String,
    version: String,
    spec: String,
    filepath: PathBuf,
    realpath: PathBuf,
    resolved_name: Option<String>,
    workspace: bool,
    private: Option<bool>,
    json: Value,
}

pub fn list_package_dependencies(
    options: ListPackageDependenciesOptions,
) -> Result<ListPackageDependenciesResult> {
    let cwd = PathBuf::from(&options.cwd);
    if !cwd.exists() {
        return Err(Error::Message(format!(
            "cwd does not exist: {}",
            options.cwd
        )));
    }

    let root = find_workspace_root(&cwd, options.workspace);
    let package_manager = detect_package_manager(&root);
    let catalogs = read_catalogs(&root).ok().filter(|c| !c.is_empty());

    let mut discovered: Vec<DiscoveredPackage> = Vec::new();
    let mut seen_realpaths: HashSet<PathBuf> = HashSet::new();

    let root_pkg = read_root_package(&root)?;
    seen_realpaths.insert(root_pkg.realpath.clone());
    discovered.push(root_pkg);

    if options.monorepo {
        let globs = read_workspace_globs(&root)?;
        for path in expand_workspace_packages(&root, &globs) {
            if let Some(pkg) = read_workspace_package(&path) {
                if seen_realpaths.insert(pkg.realpath.clone()) {
                    discovered.push(pkg);
                }
            }
        }
    }

    collect_installed_packages(
        &root.join("node_modules"),
        &mut discovered,
        &mut seen_realpaths,
    );

    if options.monorepo {
        let workspace_paths: Vec<PathBuf> = discovered
            .iter()
            .filter(|p| p.workspace)
            .map(|p| p.filepath.clone())
            .collect();
        for path in workspace_paths {
            collect_installed_packages(
                &path.join("node_modules"),
                &mut discovered,
                &mut seen_realpaths,
            );
        }
    }

    let mut packages: BTreeMap<String, PackageNode> = BTreeMap::new();
    let mut by_realpath: HashMap<PathBuf, String> = HashMap::new();
    let mut by_alias_path: HashMap<PathBuf, String> = HashMap::new();

    for item in &discovered {
        by_realpath
            .entry(item.realpath.clone())
            .or_insert_with(|| item.spec.clone());
        by_alias_path
            .entry(item.filepath.clone())
            .or_insert_with(|| item.spec.clone());

        packages
            .entry(item.spec.clone())
            .or_insert_with(|| PackageNode {
                name: item.name.clone(),
                version: item.version.clone(),
                spec: item.spec.clone(),
                filepath: item.filepath.to_string_lossy().into_owned(),
                resolved_name: item.resolved_name.clone(),
                dependencies: BTreeSet::new(),
                peer_dependencies: None,
                workspace: if item.workspace { Some(true) } else { None },
                private: item.private,
                clusters: BTreeSet::new(),
                dependents: BTreeSet::new(),
                depth: 0,
                orphaned: None,
                shallowest_dependent: None,
                flat_dependencies: BTreeSet::new(),
                flat_dependents: BTreeSet::new(),
                flat_clusters: BTreeSet::new(),
                resolved: PackageResolved {
                    module: PackageModuleType::Unknown,
                    package_json: Map::new(),
                    install_size: None,
                },
            });
    }

    assign_root_clusters(&discovered, &mut packages, catalogs.as_ref());

    let json_by_spec: HashMap<String, Value> = discovered
        .iter()
        .map(|d| (d.spec.clone(), d.json.clone()))
        .collect();

    for item in &discovered {
        let dep_names = declared_dependency_names(&item.json, item.workspace);
        let mut resolved_deps = BTreeSet::new();
        for dep_name in dep_names {
            if let Some(dep_spec) = resolve_dependency(
                &item.filepath,
                &item.realpath,
                &dep_name,
                &by_realpath,
                &by_alias_path,
            ) {
                resolved_deps.insert(dep_spec);
            }
        }
        if let Some(node) = packages.get_mut(&item.spec) {
            node.dependencies.extend(resolved_deps);
        }
    }

    if options.depth < 999 {
        prune_beyond_depth(&mut packages, options.depth);
    }

    let mut nodes: Vec<PackageNode> = packages.into_values().collect();
    nodes.par_iter_mut().for_each(resolve_package);

    let mut packages: BTreeMap<String, PackageNode> =
        nodes.into_iter().map(|n| (n.spec.clone(), n)).collect();

    // Peer marking needs resolved dependency specs, which resolve_package also does,
    // but resolve_package runs in parallel after edges exist. Re-run peer marking
    // from cached manifests so graph populate can skip peer edges.
    for (spec, node) in packages.iter_mut() {
        if let Some(json) = json_by_spec.get(spec) {
            crate::resolve::resolve_peer_dependencies(node, json);
        }
    }

    populate_raw_result(&mut packages);

    Ok(ListPackageDependenciesResult {
        root: root.to_string_lossy().into_owned(),
        package_manager: package_manager.as_str().to_string(),
        package_manager_version: None,
        packages: packages.into_values().collect(),
        catalogs,
    })
}

fn read_root_package(root: &Path) -> Result<DiscoveredPackage> {
    let manifest = root.join("package.json");
    if !manifest.exists() {
        return Err(Error::Message(format!(
            "Could not find root package.json in {}",
            root.display()
        )));
    }
    let json = read_package_json(&manifest)?;
    let (name, version) = identity_from_json(&json, root, "#workspace-root");
    let spec = spec_of(&name, &version);
    let realpath = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    Ok(DiscoveredPackage {
        name,
        version,
        spec,
        filepath: root.to_path_buf(),
        realpath,
        resolved_name: None,
        workspace: true,
        private: bool_field(&json, "private"),
        json,
    })
}

fn read_workspace_package(path: &Path) -> Option<DiscoveredPackage> {
    let json = read_package_json(&path.join("package.json")).ok()?;
    let (name, version) = identity_from_json(&json, path, "#workspace-package");
    let spec = spec_of(&name, &version);
    let realpath = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    Some(DiscoveredPackage {
        name,
        version,
        spec,
        filepath: path.to_path_buf(),
        realpath,
        resolved_name: None,
        workspace: true,
        private: bool_field(&json, "private"),
        json,
    })
}

fn identity_from_json(json: &Value, path: &Path, fallback: &str) -> (String, String) {
    let name = string_field(json, "name")
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| {
            let suffix = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| fallback.to_string());
            if fallback == "#workspace-root" {
                fallback.to_string()
            } else {
                format!("{fallback}-{suffix}")
            }
        });
    let version = string_field(json, "version").unwrap_or("0.0.0").to_string();
    (name, version)
}

fn collect_installed_packages(
    nm_dir: &Path,
    out: &mut Vec<DiscoveredPackage>,
    seen_realpaths: &mut HashSet<PathBuf>,
) {
    if !nm_dir.is_dir() {
        return;
    }
    collect_node_modules(nm_dir, out, seen_realpaths, &mut HashSet::new());
}

fn collect_node_modules(
    nm_dir: &Path,
    out: &mut Vec<DiscoveredPackage>,
    seen_realpaths: &mut HashSet<PathBuf>,
    visiting: &mut HashSet<PathBuf>,
) {
    let real_nm = fs::canonicalize(nm_dir).unwrap_or_else(|_| nm_dir.to_path_buf());
    if !visiting.insert(real_nm) {
        return;
    }

    let Ok(entries) = fs::read_dir(nm_dir) else {
        return;
    };

    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name == ".pnpm" {
            collect_pnpm_store(&entry.path(), out, seen_realpaths, visiting);
            continue;
        }
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if name.starts_with('@') {
            let Ok(scoped) = fs::read_dir(&path) else {
                continue;
            };
            for scoped_entry in scoped.flatten() {
                let scoped_name = format!("{name}/{}", scoped_entry.file_name().to_string_lossy());
                consider_package(
                    &scoped_entry.path(),
                    &scoped_name,
                    out,
                    seen_realpaths,
                    visiting,
                );
            }
        } else {
            consider_package(&path, &name, out, seen_realpaths, visiting);
        }
    }
}

fn collect_pnpm_store(
    store: &Path,
    out: &mut Vec<DiscoveredPackage>,
    seen_realpaths: &mut HashSet<PathBuf>,
    visiting: &mut HashSet<PathBuf>,
) {
    let Ok(entries) = fs::read_dir(store) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let nested = path.join("node_modules");
        if nested.is_dir() {
            collect_node_modules(&nested, out, seen_realpaths, visiting);
        }
    }
}

fn consider_package(
    path: &Path,
    alias_name: &str,
    out: &mut Vec<DiscoveredPackage>,
    seen_realpaths: &mut HashSet<PathBuf>,
    visiting: &mut HashSet<PathBuf>,
) {
    let realpath = match fs::canonicalize(path) {
        Ok(p) => p,
        Err(_) => return,
    };
    if !realpath.is_dir() {
        return;
    }

    let manifest = realpath.join("package.json");
    if manifest.exists() && seen_realpaths.insert(realpath.clone()) {
        if let Ok(json) = read_package_json(&manifest) {
            let real_name = string_field(&json, "name")
                .unwrap_or(alias_name)
                .to_string();
            let version = string_field(&json, "version")
                .unwrap_or("0.0.0")
                .to_string();
            let spec = spec_of(alias_name, &version);
            let resolved_name = if alias_name != real_name {
                Some(real_name)
            } else {
                None
            };
            out.push(DiscoveredPackage {
                name: alias_name.to_string(),
                version,
                spec,
                filepath: path.to_path_buf(),
                realpath: realpath.clone(),
                resolved_name,
                workspace: false,
                private: bool_field(&json, "private"),
                json,
            });
        }
    }

    let nested = path.join("node_modules");
    if nested.is_dir() {
        collect_node_modules(&nested, out, seen_realpaths, visiting);
    }
    let nested_real = realpath.join("node_modules");
    if nested_real.is_dir() && nested_real != nested {
        collect_node_modules(&nested_real, out, seen_realpaths, visiting);
    }
}

fn declared_dependency_names(json: &Value, workspace: bool) -> Vec<String> {
    let mut names = object_keys(json, "dependencies");
    names.extend(object_keys(json, "optionalDependencies"));
    names.extend(object_keys(json, "peerDependencies"));
    if workspace {
        names.extend(object_keys(json, "devDependencies"));
    }
    names.sort();
    names.dedup();
    names
}

fn resolve_dependency(
    filepath: &Path,
    realpath: &Path,
    dep_name: &str,
    by_realpath: &HashMap<PathBuf, String>,
    by_alias_path: &HashMap<PathBuf, String>,
) -> Option<String> {
    for start in [filepath, realpath] {
        if let Some(found) = resolve_from(start, dep_name, by_realpath, by_alias_path) {
            return Some(found);
        }
    }
    None
}

fn resolve_from(
    start: &Path,
    dep_name: &str,
    by_realpath: &HashMap<PathBuf, String>,
    by_alias_path: &HashMap<PathBuf, String>,
) -> Option<String> {
    let mut dir = start.to_path_buf();
    loop {
        let candidate = dir.join("node_modules").join(dep_name);
        if candidate.exists() {
            if let Some(spec) = by_alias_path.get(&candidate) {
                return Some(spec.clone());
            }
            if let Ok(real) = fs::canonicalize(&candidate) {
                if let Some(spec) = by_realpath.get(&real) {
                    return Some(spec.clone());
                }
            }
        }
        if !dir.pop() {
            break;
        }
    }
    None
}

fn assign_root_clusters(
    discovered: &[DiscoveredPackage],
    packages: &mut BTreeMap<String, PackageNode>,
    catalogs: Option<&BTreeMap<String, BTreeMap<String, String>>>,
) {
    for item in discovered.iter().filter(|p| p.workspace) {
        let groups = [
            ("dependencies", CLUSTER_DEP_PROD),
            ("devDependencies", CLUSTER_DEP_DEV),
            ("optionalDependencies", CLUSTER_DEP_OPTIONAL),
        ];
        for (field, cluster) in groups {
            for dep_name in object_keys(&item.json, field) {
                if let Some(spec) = find_direct_dep_spec(packages, &item.filepath, &dep_name) {
                    if let Some(node) = packages.get_mut(&spec) {
                        if node.workspace != Some(true) {
                            node.clusters.insert(cluster.to_string());
                            if let Some(catalogs) = catalogs {
                                for (catalog_name, entries) in catalogs {
                                    if entries.contains_key(&node.name) {
                                        node.clusters.insert(format!("catalog:{catalog_name}"));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn find_direct_dep_spec(
    packages: &BTreeMap<String, PackageNode>,
    workspace_path: &Path,
    dep_name: &str,
) -> Option<String> {
    let candidate = workspace_path.join("node_modules").join(dep_name);
    if let Ok(real) = fs::canonicalize(&candidate) {
        for node in packages.values() {
            if Path::new(&node.filepath) == candidate
                || fs::canonicalize(&node.filepath).ok().as_ref() == Some(&real)
            {
                return Some(node.spec.clone());
            }
        }
    }
    packages
        .values()
        .find(|n| n.name == dep_name)
        .map(|n| n.spec.clone())
}

fn prune_beyond_depth(packages: &mut BTreeMap<String, PackageNode>, max_depth: u32) {
    // Temporary depth walk from workspace roots using current edges.
    let mut depth: HashMap<String, u32> = HashMap::new();
    let mut queue: Vec<(String, u32)> = packages
        .values()
        .filter(|p| p.workspace == Some(true))
        .map(|p| (p.spec.clone(), 0))
        .collect();
    for (spec, d) in &queue {
        depth.insert(spec.clone(), *d);
    }
    while let Some((spec, d)) = queue.pop() {
        if d >= max_depth {
            continue;
        }
        let deps: Vec<String> = packages
            .get(&spec)
            .map(|p| p.dependencies.iter().cloned().collect())
            .unwrap_or_default();
        for dep in deps {
            let next = d + 1;
            if depth.get(&dep).is_none_or(|existing| next < *existing) {
                depth.insert(dep.clone(), next);
                queue.push((dep, next));
            }
        }
    }

    packages.retain(|spec, node| {
        node.workspace == Some(true) || depth.get(spec).is_some_and(|d| *d <= max_depth)
    });
    let kept: HashSet<String> = packages.keys().cloned().collect();
    for node in packages.values_mut() {
        node.dependencies.retain(|dep| kept.contains(dep));
    }
}
