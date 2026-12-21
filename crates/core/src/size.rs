use crate::types::{CategorySize, FileCategory, PackageInstallSizeInfo, PackageSizeInput};
use regex::Regex;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use walkdir::WalkDir;

fn skip_dir_name(name: &str) -> bool {
    name.starts_with('.') || name == "node_modules"
}

/// Guess a file category from a path relative to the package root.
///
/// Mirrors `guessFileCategory` in `node-modules-tools`.
pub fn guess_file_category(file: &str) -> FileCategory {
    static TEST_DIR: OnceLock<Regex> = OnceLock::new();
    static DOT_DIR: OnceLock<Regex> = OnceLock::new();
    static BIN_DIR: OnceLock<Regex> = OnceLock::new();
    static TEST_FILE: OnceLock<Regex> = OnceLock::new();
    static MAP: OnceLock<Regex> = OnceLock::new();
    static DTS: OnceLock<Regex> = OnceLock::new();
    static EXE: OnceLock<Regex> = OnceLock::new();
    static CSS: OnceLock<Regex> = OnceLock::new();
    static JSON: OnceLock<Regex> = OnceLock::new();
    static HTML: OnceLock<Regex> = OnceLock::new();
    static JS: OnceLock<Regex> = OnceLock::new();
    static TS: OnceLock<Regex> = OnceLock::new();
    static COMP: OnceLock<Regex> = OnceLock::new();
    static IMAGE: OnceLock<Regex> = OnceLock::new();
    static DOC: OnceLock<Regex> = OnceLock::new();
    static WASM: OnceLock<Regex> = OnceLock::new();
    static FLOW: OnceLock<Regex> = OnceLock::new();
    static FONT: OnceLock<Regex> = OnceLock::new();

    let parts: Vec<&str> = file.split(['/', '\\']).collect();
    let base = parts.last().copied().unwrap_or("");
    let dirs = if parts.is_empty() {
        &[][..]
    } else {
        &parts[..parts.len() - 1]
    };

    let test_dir = TEST_DIR.get_or_init(|| Regex::new(r"^(?:test|tests|__tests__)$").unwrap());
    let dot_dir = DOT_DIR.get_or_init(|| Regex::new(r"^\.\w").unwrap());
    let bin_dir = BIN_DIR.get_or_init(|| Regex::new(r"^(?:bin|binary)$").unwrap());

    if dirs.iter().any(|d| test_dir.is_match(d)) {
        return FileCategory::Test;
    }
    if dirs.iter().any(|d| dot_dir.is_match(d)) || base.starts_with('.') {
        return FileCategory::Other;
    }
    if dirs.iter().any(|d| bin_dir.is_match(d)) {
        return FileCategory::Bin;
    }

    let test_file =
        TEST_FILE.get_or_init(|| Regex::new(r"(?i)\.(?:test|tests|spec|specs)\.\w+$").unwrap());
    let map = MAP.get_or_init(|| Regex::new(r"(?i)\.map$").unwrap());
    let dts = DTS.get_or_init(|| Regex::new(r"(?i)\.d(?:\.\w+)?\.[cm]?tsx?$").unwrap());
    let exe = EXE.get_or_init(|| Regex::new(r"(?i)\.exe$").unwrap());
    let css = CSS.get_or_init(|| Regex::new(r"(?i)\.(?:css|scss|sass|less)$").unwrap());
    let json = JSON.get_or_init(|| Regex::new(r"(?i)\.(?:json[c5]?|ya?ml)$").unwrap());
    let html = HTML.get_or_init(|| Regex::new(r"(?i)\.html?$").unwrap());
    let js = JS.get_or_init(|| Regex::new(r"(?i)\.[cm]?jsx?$").unwrap());
    let ts = TS.get_or_init(|| Regex::new(r"(?i)\.[cm]?tsx?$").unwrap());
    let comp = COMP.get_or_init(|| Regex::new(r"(?i)\.(?:vue|svelte|astro)$").unwrap());
    let image = IMAGE.get_or_init(|| Regex::new(r"(?i)\.(?:png|jpe?g|gif|svg)$").unwrap());
    let doc = DOC.get_or_init(|| Regex::new(r"(?i)\.(?:md|txt|mdx|markdown|rst)$").unwrap());
    let wasm = WASM.get_or_init(|| Regex::new(r"(?i)\.(?:wasm|wat)$").unwrap());
    let flow = FLOW.get_or_init(|| Regex::new(r"(?i)\.flow$").unwrap());
    let font = FONT.get_or_init(|| Regex::new(r"(?i)\.(?:ttf|otf|woff2?)$").unwrap());

    if test_file.is_match(base) {
        return FileCategory::Test;
    }
    if map.is_match(base) {
        return FileCategory::Map;
    }
    if dts.is_match(base) {
        return FileCategory::Dts;
    }
    if exe.is_match(base) {
        return FileCategory::Bin;
    }
    if css.is_match(base) {
        return FileCategory::Css;
    }
    if json.is_match(base) {
        return FileCategory::Json;
    }
    if html.is_match(base) {
        return FileCategory::Html;
    }
    if js.is_match(base) {
        return FileCategory::Js;
    }
    if ts.is_match(base) {
        return FileCategory::Ts;
    }
    if comp.is_match(base) {
        return FileCategory::Comp;
    }
    if image.is_match(base) {
        return FileCategory::Image;
    }
    if doc.is_match(base) {
        return FileCategory::Doc;
    }
    if wasm.is_match(base) {
        return FileCategory::Wasm;
    }
    if flow.is_match(base) {
        return FileCategory::Flow;
    }
    if font.is_match(base) {
        return FileCategory::Font;
    }
    FileCategory::Other
}

fn should_skip_size(pkg: &PackageSizeInput) -> bool {
    if pkg.workspace || pkg.name.is_empty() || pkg.version.is_empty() {
        return true;
    }
    if pkg.name.starts_with('#') {
        return true;
    }
    if pkg.version.starts_with("file:")
        || pkg.version.starts_with("link:")
        || pkg.version.starts_with("workspace:")
    {
        return true;
    }
    pkg.filepath.is_empty()
}

fn collect_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let walker = WalkDir::new(root).follow_links(false).into_iter();
    for entry in walker.filter_entry(|e| {
        if e.depth() == 0 {
            return true;
        }
        if e.file_type().is_dir() {
            let name = e.file_name().to_string_lossy();
            return !skip_dir_name(&name);
        }
        true
    }) {
        let Ok(entry) = entry else { continue };
        // Match Node Dirent.isFile(): regular files only, skip symlink files.
        if entry.file_type().is_file() {
            files.push(entry.into_path());
        }
    }
    files
}

/// Compute installed byte size and per-category breakdown for a package directory.
pub fn get_package_install_size(pkg: &PackageSizeInput) -> Option<PackageInstallSizeInfo> {
    if should_skip_size(pkg) {
        return None;
    }

    let root = Path::new(&pkg.filepath);
    if !root.is_dir() {
        return None;
    }

    let files = collect_files(root);
    let mut info = PackageInstallSizeInfo::default();

    for file in files {
        let rel = file
            .strip_prefix(root)
            .unwrap_or(&file)
            .to_string_lossy()
            .replace('\\', "/");
        let category = guess_file_category(&rel);
        let size = fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
        info.bytes += size;
        let entry = info
            .categories
            .entry(category.as_str().to_string())
            .or_insert(CategorySize { bytes: 0, count: 0 });
        entry.bytes += size;
        entry.count += 1;
    }

    Some(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, File};
    use std::io::Write;
    use tempfile::tempdir;

    fn write_file(path: &Path, contents: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let mut f = File::create(path).unwrap();
        f.write_all(contents).unwrap();
    }

    #[test]
    fn categorizes_common_files() {
        assert_eq!(guess_file_category("index.js"), FileCategory::Js);
        assert_eq!(guess_file_category("index.mjs"), FileCategory::Js);
        assert_eq!(guess_file_category("index.d.ts"), FileCategory::Dts);
        assert_eq!(guess_file_category("index.d.mts"), FileCategory::Dts);
        assert_eq!(guess_file_category("foo.test.js"), FileCategory::Test);
        assert_eq!(guess_file_category("tests/a.js"), FileCategory::Test);
        assert_eq!(guess_file_category("dist/app.js.map"), FileCategory::Map);
        assert_eq!(guess_file_category("style.css"), FileCategory::Css);
        assert_eq!(guess_file_category("package.json"), FileCategory::Json);
        assert_eq!(guess_file_category("README.md"), FileCategory::Doc);
        assert_eq!(guess_file_category("logo.svg"), FileCategory::Image);
        assert_eq!(guess_file_category("mod.wasm"), FileCategory::Wasm);
        assert_eq!(guess_file_category("font.woff2"), FileCategory::Font);
        assert_eq!(guess_file_category("bin/cli"), FileCategory::Bin);
        assert_eq!(guess_file_category(".hidden"), FileCategory::Other);
        assert_eq!(guess_file_category("src/index.ts"), FileCategory::Ts);
        assert_eq!(guess_file_category("App.vue"), FileCategory::Comp);
    }

    #[test]
    fn sums_bytes_and_skips_nested_node_modules_and_dotdirs() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        write_file(&root.join("index.js"), b"hello");
        write_file(&root.join("index.d.ts"), b"export {}");
        write_file(&root.join("node_modules/dep/index.js"), b"should-skip");
        write_file(&root.join(".git/config"), b"skip-me");
        write_file(&root.join("lib/util.js"), b"xyz");

        let info = get_package_install_size(&PackageSizeInput {
            name: "demo".into(),
            version: "1.0.0".into(),
            filepath: root.to_string_lossy().into(),
            workspace: false,
        })
        .unwrap();

        assert_eq!(info.bytes, 5 + 9 + 3);
        assert_eq!(info.categories.get("js").unwrap().count, 2);
        assert_eq!(info.categories.get("dts").unwrap().count, 1);
        assert!(!info.categories.contains_key("other") || info.categories["other"].count == 0);
    }

    #[test]
    fn skips_workspace_and_linked_packages() {
        assert!(get_package_install_size(&PackageSizeInput {
            name: "ws".into(),
            version: "1.0.0".into(),
            filepath: "/tmp".into(),
            workspace: true,
        })
        .is_none());
        assert!(get_package_install_size(&PackageSizeInput {
            name: "linked".into(),
            version: "workspace:1.0.0".into(),
            filepath: "/tmp".into(),
            workspace: false,
        })
        .is_none());
    }
}
