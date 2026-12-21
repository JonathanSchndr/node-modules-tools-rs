use crate::error::Result;
use crate::package_json::read_package_json;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageManager {
    Pnpm,
    Npm,
    Yarn,
    Bun,
}

impl PackageManager {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pnpm => "pnpm",
            Self::Npm => "npm",
            Self::Yarn => "yarn",
            Self::Bun => "bun",
        }
    }
}

pub fn detect_package_manager(cwd: &Path) -> PackageManager {
    if cwd.join("pnpm-lock.yaml").exists() || cwd.join("pnpm-workspace.yaml").exists() {
        return PackageManager::Pnpm;
    }
    if cwd.join("bun.lock").exists() || cwd.join("bun.lockb").exists() {
        return PackageManager::Bun;
    }
    if cwd.join("yarn.lock").exists() {
        return PackageManager::Yarn;
    }
    if cwd.join("package-lock.json").exists() {
        return PackageManager::Npm;
    }
    if cwd.join("node_modules/.pnpm").is_dir() {
        return PackageManager::Pnpm;
    }
    PackageManager::Npm
}

pub fn find_workspace_root(start: &Path, use_workspace: bool) -> PathBuf {
    let start = fs::canonicalize(start).unwrap_or_else(|_| start.to_path_buf());
    if !use_workspace {
        return start;
    }

    let mut current = start.clone();
    loop {
        if current.join("pnpm-workspace.yaml").exists() {
            return current;
        }
        if let Ok(json) = read_package_json(&current.join("package.json")) {
            if json.get("workspaces").is_some() {
                return current;
            }
        }
        if !current.pop() {
            break;
        }
    }
    start
}

pub fn read_workspace_globs(root: &Path) -> Result<Vec<String>> {
    let mut globs = Vec::new();

    let pnpm_ws = root.join("pnpm-workspace.yaml");
    if pnpm_ws.exists() {
        let raw = fs::read_to_string(&pnpm_ws)?;
        let data: Value = serde_yaml_ng::from_str(&raw)?;
        if let Some(packages) = data.get("packages").and_then(Value::as_array) {
            for item in packages {
                if let Some(s) = item.as_str() {
                    globs.push(s.to_string());
                }
            }
        }
    }

    if globs.is_empty() {
        if let Ok(json) = read_package_json(&root.join("package.json")) {
            match json.get("workspaces") {
                Some(Value::Array(items)) => {
                    for item in items {
                        if let Some(s) = item.as_str() {
                            globs.push(s.to_string());
                        }
                    }
                }
                Some(Value::Object(obj)) => {
                    if let Some(Value::Array(items)) = obj.get("packages") {
                        for item in items {
                            if let Some(s) = item.as_str() {
                                globs.push(s.to_string());
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    Ok(globs)
}

pub fn read_catalogs(
    root: &Path,
) -> Result<std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>> {
    let mut catalogs = std::collections::BTreeMap::new();
    let pnpm_ws = root.join("pnpm-workspace.yaml");
    if !pnpm_ws.exists() {
        return Ok(catalogs);
    }
    let raw = fs::read_to_string(&pnpm_ws)?;
    let data: Value = serde_yaml_ng::from_str(&raw).unwrap_or(Value::Null);

    if let Some(default) = yaml_string_map(data.get("catalog")) {
        catalogs.insert("default".into(), default);
    }
    if let Some(named) = data.get("catalogs").and_then(Value::as_object) {
        for (name, value) in named {
            if let Some(map) = yaml_string_map(Some(value)) {
                catalogs.insert(name.clone(), map);
            }
        }
    }
    Ok(catalogs)
}

fn yaml_string_map(value: Option<&Value>) -> Option<std::collections::BTreeMap<String, String>> {
    let obj = value?.as_object()?;
    let mut map = std::collections::BTreeMap::new();
    for (k, v) in obj {
        if let Some(s) = v.as_str() {
            map.insert(k.clone(), s.to_string());
        }
    }
    Some(map)
}

/// Expand a small subset of workspace globs (`*`, `**`, exact paths).
pub fn expand_workspace_packages(root: &Path, globs: &[String]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for pattern in globs {
        if pattern.starts_with('!') {
            continue;
        }
        expand_one(root, pattern, &mut out);
    }
    out.sort();
    out.dedup();
    out
}

fn expand_one(root: &Path, pattern: &str, out: &mut Vec<PathBuf>) {
    let pattern = pattern.trim_end_matches('/');
    if !pattern.contains('*') {
        let path = root.join(pattern);
        if path.join("package.json").exists() {
            out.push(path);
        }
        return;
    }

    if let Some((prefix, rest)) = pattern.split_once("**") {
        let base = root.join(prefix.trim_end_matches('/'));
        walk_packages(&base, true, out);
        let _ = rest;
        return;
    }

    let parts: Vec<&str> = pattern.split('/').collect();
    expand_parts(root, &parts, out);
}

fn expand_parts(current: &Path, parts: &[&str], out: &mut Vec<PathBuf>) {
    if parts.is_empty() {
        if current.join("package.json").exists() {
            out.push(current.to_path_buf());
        }
        return;
    }
    let (head, tail) = (parts[0], &parts[1..]);
    if head == "*" {
        let Ok(entries) = fs::read_dir(current) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                expand_parts(&path, tail, out);
            }
        }
        return;
    }
    expand_parts(&current.join(head), tail, out);
}

fn walk_packages(dir: &Path, recursive: bool, out: &mut Vec<PathBuf>) {
    if dir.join("package.json").exists() && dir.file_name().is_some_and(|n| n != "node_modules") {
        out.push(dir.to_path_buf());
    }
    if !recursive {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name == "node_modules" || name.starts_with('.') {
            continue;
        }
        walk_packages(&path, true, out);
    }
}
