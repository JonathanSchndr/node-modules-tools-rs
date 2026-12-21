use node_modules_tools_core::{list_package_dependencies, ListPackageDependenciesOptions};
use std::fs;
use std::path::Path;
use tempfile::tempdir;

fn write(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, contents).unwrap();
}

#[test]
fn scans_local_node_modules_graph() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    write(
        &root.join("package.json"),
        r#"{
          "name": "fixture-app",
          "version": "1.0.0",
          "dependencies": { "alpha": "1.0.0" },
          "devDependencies": { "beta": "2.0.0" }
        }"#,
    );
    write(
        &root.join("node_modules/alpha/package.json"),
        r#"{
          "name": "alpha",
          "version": "1.0.0",
          "main": "index.js",
          "dependencies": { "gamma": "3.0.0" }
        }"#,
    );
    write(
        &root.join("node_modules/alpha/index.js"),
        "module.exports = 1\n",
    );
    write(
        &root.join("node_modules/beta/package.json"),
        r#"{
          "name": "beta",
          "version": "2.0.0",
          "type": "module",
          "exports": "./index.js"
        }"#,
    );
    write(
        &root.join("node_modules/beta/index.js"),
        "export default 2\n",
    );
    write(
        &root.join("node_modules/gamma/package.json"),
        r#"{
          "name": "gamma",
          "version": "3.0.0",
          "main": "index.js",
          "peerDependencies": { "alpha": "1.0.0" }
        }"#,
    );
    write(
        &root.join("node_modules/gamma/index.js"),
        "module.exports = 3\n",
    );
    write(&root.join("package-lock.json"), "{}\n");

    let result = list_package_dependencies(ListPackageDependenciesOptions {
        cwd: root.to_string_lossy().into(),
        depth: 10,
        monorepo: false,
        workspace: true,
    })
    .unwrap();

    let by_spec: std::collections::BTreeMap<_, _> = result
        .packages
        .iter()
        .map(|p| (p.spec.clone(), p))
        .collect();

    assert!(by_spec.contains_key("fixture-app@1.0.0"));
    assert!(by_spec.contains_key("alpha@1.0.0"));
    assert!(by_spec.contains_key("beta@2.0.0"));
    assert!(by_spec.contains_key("gamma@3.0.0"));

    let root_pkg = by_spec["fixture-app@1.0.0"];
    assert_eq!(root_pkg.workspace, Some(true));
    assert_eq!(root_pkg.depth, 0);
    assert!(root_pkg.dependencies.contains("alpha@1.0.0"));
    assert!(root_pkg.dependencies.contains("beta@2.0.0"));

    let alpha = by_spec["alpha@1.0.0"];
    assert_eq!(alpha.resolved.module.as_str(), "cjs");
    assert!(alpha.dependencies.contains("gamma@3.0.0"));
    assert!(alpha.clusters.contains("dep:prod"));
    assert!(alpha.resolved.install_size.as_ref().unwrap().bytes > 0);
    assert_eq!(alpha.depth, 1);

    let beta = by_spec["beta@2.0.0"];
    assert_eq!(beta.resolved.module.as_str(), "esm");
    assert!(beta.clusters.contains("dep:dev"));

    let gamma = by_spec["gamma@3.0.0"];
    assert_eq!(gamma.depth, 2);
    assert!(root_pkg.flat_dependencies.contains("gamma@3.0.0"));
}

#[test]
fn scans_scoped_packages() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    write(
        &root.join("package.json"),
        r#"{ "name": "scoped-app", "version": "0.0.1", "dependencies": { "@scope/pkg": "1.2.3" } }"#,
    );
    write(
        &root.join("node_modules/@scope/pkg/package.json"),
        r#"{ "name": "@scope/pkg", "version": "1.2.3", "main": "index.js" }"#,
    );
    write(&root.join("node_modules/@scope/pkg/index.js"), "ok");

    let result = list_package_dependencies(ListPackageDependenciesOptions {
        cwd: root.to_string_lossy().into(),
        ..Default::default()
    })
    .unwrap();

    assert!(result.packages.iter().any(|p| p.spec == "@scope/pkg@1.2.3"));
}
