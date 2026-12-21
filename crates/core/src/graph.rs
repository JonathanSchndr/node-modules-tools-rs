use crate::types::PackageNode;
use std::collections::{BTreeMap, BTreeSet, HashSet};

const DEPTH_INFINITY: u32 = u32::MAX;

/// Invert dependency edges, compute depth / flat sets, matching `populateRawResult`.
pub fn populate_raw_result(packages: &mut BTreeMap<String, PackageNode>) {
    for node in packages.values_mut() {
        node.dependents.clear();
        node.flat_dependencies.clear();
        node.flat_dependents.clear();
        node.flat_clusters = node.clusters.clone();
        node.depth = if node.workspace == Some(true) {
            0
        } else {
            DEPTH_INFINITY
        };
        node.orphaned = None;
        node.shallowest_dependent = None;
    }

    let specs: Vec<String> = packages.keys().cloned().collect();
    for spec in &specs {
        let deps: Vec<String> = packages
            .get(spec)
            .map(|p| p.dependencies.iter().cloned().collect())
            .unwrap_or_default();
        for dep in deps {
            if let Some(dep_node) = packages.get_mut(&dep) {
                dep_node.dependents.insert(spec.clone());
            }
        }
    }

    for spec in &specs {
        resolve_flat_dependencies(packages, spec);
    }

    for node in packages.values_mut() {
        if node.depth == DEPTH_INFINITY {
            node.depth = 1;
            node.orphaned = Some(true);
        }
    }
}

fn resolve_flat_dependencies(packages: &mut BTreeMap<String, PackageNode>, pkg_spec: &str) {
    let mut post_flat_dependents: Vec<(String, String)> = Vec::new();
    let mut post_flat_dependencies: Vec<(String, String)> = Vec::new();

    traverse_dependencies(
        packages,
        pkg_spec,
        pkg_spec,
        &mut HashSet::new(),
        &mut post_flat_dependents,
    );
    traverse_dependents(packages, pkg_spec, pkg_spec, &mut post_flat_dependencies);

    for (dep_spec, from_spec) in post_flat_dependents {
        if let Some(dep_node) = packages.get_mut(&dep_spec) {
            dep_node.flat_dependents.insert(from_spec);
        }
    }
    for (parent_spec, child_spec) in post_flat_dependencies {
        if let Some(parent) = packages.get_mut(&parent_spec) {
            parent.flat_dependencies.insert(child_spec);
        }
    }
}

fn traverse_dependencies(
    packages: &mut BTreeMap<String, PackageNode>,
    root_spec: &str,
    node_spec: &str,
    seen: &mut HashSet<String>,
    post_flat_dependents: &mut Vec<(String, String)>,
) {
    let (deps, peers, node_depth, node_workspace, node_clusters) = {
        let Some(node) = packages.get(node_spec) else {
            return;
        };
        (
            node.dependencies.iter().cloned().collect::<Vec<_>>(),
            node.peer_dependencies.clone().unwrap_or_default(),
            node.depth,
            node.workspace == Some(true),
            node.flat_clusters.clone(),
        )
    };

    for dep in deps {
        if peers.contains(&dep) {
            continue;
        }
        let level = node_depth.saturating_add(1);
        if !packages.contains_key(&dep) {
            continue;
        }

        if !node_workspace {
            if let Some(dep_node) = packages.get_mut(&dep) {
                for cluster in &node_clusters {
                    dep_node.flat_clusters.insert(cluster.clone());
                }
            }
        }

        let dep_depth = packages
            .get(&dep)
            .map(|n| n.depth)
            .unwrap_or(DEPTH_INFINITY);
        if dep_depth > level {
            if let Some(dep_node) = packages.get_mut(&dep) {
                dep_node.depth = level;
                if let Some(shallow) = dep_node.shallowest_dependent.as_mut() {
                    shallow.clear();
                }
            }
        }
        let dep_depth = packages
            .get(&dep)
            .map(|n| n.depth)
            .unwrap_or(DEPTH_INFINITY);
        if dep_depth == level {
            if let Some(dep_node) = packages.get_mut(&dep) {
                dep_node
                    .shallowest_dependent
                    .get_or_insert_with(BTreeSet::new)
                    .insert(node_spec.to_string());
            }
        }

        if seen.contains(&dep) {
            continue;
        }

        if let Some(root) = packages.get_mut(root_spec) {
            root.flat_dependencies.insert(dep.clone());
        }
        seen.insert(dep.clone());
        post_flat_dependents.push((dep.clone(), root_spec.to_string()));
        traverse_dependencies(packages, root_spec, &dep, seen, post_flat_dependents);
    }
}

fn traverse_dependents(
    packages: &mut BTreeMap<String, PackageNode>,
    root_spec: &str,
    node_spec: &str,
    post_flat_dependencies: &mut Vec<(String, String)>,
) {
    let dependents: Vec<String> = packages
        .get(node_spec)
        .map(|n| n.dependents.iter().cloned().collect())
        .unwrap_or_default();

    for dep in dependents {
        let already = packages
            .get(root_spec)
            .is_some_and(|p| p.flat_dependents.contains(&dep));
        if already {
            continue;
        }
        if let Some(root) = packages.get_mut(root_spec) {
            root.flat_dependents.insert(dep.clone());
        }
        let parent_peers = packages
            .get(&dep)
            .and_then(|p| p.peer_dependencies.clone())
            .unwrap_or_default();
        if !parent_peers.contains(root_spec) {
            post_flat_dependencies.push((dep.clone(), root_spec.to_string()));
        }
        traverse_dependents(packages, root_spec, &dep, post_flat_dependencies);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{PackageModuleType, PackageResolved};
    use serde_json::Map;

    fn node(spec: &str, workspace: bool, deps: &[&str]) -> PackageNode {
        let (name, version) = spec.rsplit_once('@').unwrap_or((spec, "0.0.0"));
        PackageNode {
            name: name.to_string(),
            version: version.to_string(),
            spec: spec.to_string(),
            filepath: format!("/tmp/{name}"),
            resolved_name: None,
            dependencies: deps.iter().map(|s| s.to_string()).collect(),
            peer_dependencies: None,
            workspace: if workspace { Some(true) } else { None },
            private: None,
            clusters: BTreeSet::new(),
            dependents: BTreeSet::new(),
            depth: 0,
            orphaned: None,
            shallowest_dependent: None,
            flat_dependencies: BTreeSet::new(),
            flat_dependents: BTreeSet::new(),
            flat_clusters: BTreeSet::new(),
            resolved: PackageResolved {
                module: PackageModuleType::Cjs,
                package_json: Map::new(),
                install_size: None,
            },
        }
    }

    #[test]
    fn computes_depth_and_flat_sets() {
        let mut packages = BTreeMap::new();
        packages.insert("root@1.0.0".into(), node("root@1.0.0", true, &["a@1.0.0"]));
        packages.insert("a@1.0.0".into(), node("a@1.0.0", false, &["b@1.0.0"]));
        packages.insert("b@1.0.0".into(), node("b@1.0.0", false, &[]));

        populate_raw_result(&mut packages);

        assert_eq!(packages["root@1.0.0"].depth, 0);
        assert_eq!(packages["a@1.0.0"].depth, 1);
        assert_eq!(packages["b@1.0.0"].depth, 2);
        assert!(packages["root@1.0.0"].flat_dependencies.contains("a@1.0.0"));
        assert!(packages["root@1.0.0"].flat_dependencies.contains("b@1.0.0"));
        assert!(packages["b@1.0.0"].flat_dependents.contains("root@1.0.0"));
        assert!(packages["a@1.0.0"].dependents.contains("root@1.0.0"));
        assert!(packages["b@1.0.0"]
            .shallowest_dependent
            .as_ref()
            .unwrap()
            .contains("a@1.0.0"));
    }

    #[test]
    fn peer_edges_do_not_count_as_flat_dependencies() {
        let mut packages = BTreeMap::new();
        packages.insert("root@1.0.0".into(), node("root@1.0.0", true, &["a@1.0.0"]));
        let mut a = node("a@1.0.0", false, &["peer@1.0.0"]);
        a.peer_dependencies = Some(["peer@1.0.0".into()].into_iter().collect());
        packages.insert("a@1.0.0".into(), a);
        packages.insert("peer@1.0.0".into(), node("peer@1.0.0", false, &[]));

        populate_raw_result(&mut packages);

        assert!(!packages["a@1.0.0"].flat_dependencies.contains("peer@1.0.0"));
        assert_eq!(packages["peer@1.0.0"].orphaned, Some(true));
        assert_eq!(packages["peer@1.0.0"].depth, 1);
    }
}
