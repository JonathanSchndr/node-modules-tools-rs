use crate::types::PackageModuleType;
use serde_json::Value;

#[derive(Default, Clone, Copy)]
struct ExportsAnalysis {
    has_import: bool,
    has_require: bool,
    has_module: bool,
}

fn merge_analysis(target: &mut ExportsAnalysis, source: ExportsAnalysis) {
    target.has_import = target.has_import || source.has_import;
    target.has_require = target.has_require || source.has_require;
    target.has_module = target.has_module || source.has_module;
}

fn analyze_exports(exports: &Value, depth: u32) -> ExportsAnalysis {
    let mut result = ExportsAnalysis::default();

    if depth > 10 {
        return result;
    }
    if exports.is_null() {
        return result;
    }

    if let Some(path) = exports.as_str() {
        if path.ends_with(".mjs") || path.ends_with(".mts") {
            result.has_import = true;
        } else if path.ends_with(".cjs") || path.ends_with(".cts") {
            result.has_require = true;
        } else if path.ends_with(".node") {
            return ExportsAnalysis::default();
        }
        return result;
    }

    if let Some(items) = exports.as_array() {
        for item in items {
            merge_analysis(&mut result, analyze_exports(item, depth + 1));
        }
        return result;
    }

    if let Some(obj) = exports.as_object() {
        for (key, value) in obj {
            if key == "import" {
                result.has_import = true;
            } else if key == "require" {
                result.has_require = true;
            } else if key == "module" {
                result.has_module = true;
            }
            merge_analysis(&mut result, analyze_exports(value, depth + 1));
        }
    }

    result
}

fn json_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|v| v != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

fn string_field<'a>(pkg: &'a Value, key: &str) -> Option<&'a str> {
    pkg.get(key).and_then(Value::as_str)
}

/// Detect whether a package is ESM, CJS, dual, faux, dts, bin, or unknown.
///
/// Rules match `node-modules-tools`'s `analyzePackageModuleType`.
pub fn analyze_package_module_type(pkg_json: &Value) -> PackageModuleType {
    if string_field(pkg_json, "name").is_some_and(|name| name.starts_with("@types/")) {
        return PackageModuleType::Dts;
    }

    let main = string_field(pkg_json, "main");

    if main.is_some_and(|m| m.ends_with(".node")) {
        return PackageModuleType::Bin;
    }

    let has_exports = pkg_json.get("exports").is_some_and(|v| !v.is_null());
    let has_module = json_truthy(pkg_json.get("module"));
    let has_main = main.is_some_and(|m| !m.is_empty());
    let is_type_module = string_field(pkg_json, "type") == Some("module");

    if has_exports {
        if let Some(exports) = pkg_json.get("exports") {
            let export_info = analyze_exports(exports, 0);

            if export_info.has_import && export_info.has_require {
                return PackageModuleType::Dual;
            }

            if export_info.has_import || export_info.has_module {
                if has_main && !is_type_module {
                    return PackageModuleType::Dual;
                }
                return PackageModuleType::Esm;
            }

            if export_info.has_require {
                if has_module {
                    return PackageModuleType::Dual;
                }
                return PackageModuleType::Cjs;
            }
        }
    }

    if has_module && has_main {
        let main_is_cjs = main.is_some_and(|m| m.ends_with(".cjs"))
            || (main.is_some_and(|m| m.ends_with(".js")) && !is_type_module);
        return if main_is_cjs {
            PackageModuleType::Faux
        } else {
            PackageModuleType::Esm
        };
    }

    if has_module {
        return PackageModuleType::Faux;
    }

    if is_type_module || (has_main && main.is_some_and(|m| m.ends_with(".mjs"))) {
        return PackageModuleType::Esm;
    }

    if has_main {
        return PackageModuleType::Cjs;
    }

    if json_truthy(pkg_json.get("types")) || json_truthy(pkg_json.get("typings")) {
        return PackageModuleType::Dts;
    }

    if json_truthy(pkg_json.get("os")) || json_truthy(pkg_json.get("cpu")) {
        return PackageModuleType::Bin;
    }

    if string_field(pkg_json, "type") == Some("commonjs") {
        return PackageModuleType::Cjs;
    }

    if !has_exports && !has_main {
        return PackageModuleType::Cjs;
    }

    PackageModuleType::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn nest_exports(depth: u32, value: Value) -> Value {
        let mut nested = value;
        for _ in 0..depth {
            nested = json!({ "default": nested });
        }
        nested
    }

    #[test]
    fn snapshot_fixtures() {
        let cases = [
            (
                json!({"name": "type-fest", "version": "4.41.0", "types": "./index.d.ts"}),
                PackageModuleType::Dts,
            ),
            (
                json!({"name": "debug", "version": "4.4.3", "main": "./src/index.js"}),
                PackageModuleType::Cjs,
            ),
            (
                json!({
                    "name": "p-limit",
                    "version": "7.3.0",
                    "type": "module",
                    "exports": { "types": "./index.d.ts", "default": "./index.js" }
                }),
                PackageModuleType::Esm,
            ),
            (
                json!({"name": "lodash", "version": "4.17.21", "main": "lodash.js"}),
                PackageModuleType::Cjs,
            ),
            (
                json!({
                    "name": "vue",
                    "version": "3.5.27",
                    "main": "index.js",
                    "module": "dist/vue.runtime.esm-bundler.js",
                    "exports": {
                        ".": {
                            "import": { "node": "./index.mjs", "default": "./dist/vue.runtime.esm-bundler.js" },
                            "require": { "node": { "default": "./index.js" }, "default": "./index.js" }
                        }
                    }
                }),
                PackageModuleType::Dual,
            ),
            (
                json!({
                    "name": "rollup-plugin-esbuild",
                    "main": "dist/index.js",
                    "module": "dist/index.mjs",
                    "exports": { "import": "./dist/index.mjs", "default": "./dist/index.js" }
                }),
                PackageModuleType::Dual,
            ),
            (
                json!({
                    "name": "@octokit/core",
                    "type": "module",
                    "types": "./dist-types/index.d.ts",
                    "exports": { ".": { "types": "./dist-types/index.d.ts", "import": "./dist-src/index.js" } }
                }),
                PackageModuleType::Esm,
            ),
            (
                json!({
                    "name": "@oxc-parser/binding-linux-x64-gnu",
                    "main": "parser.linux-x64-gnu.node"
                }),
                PackageModuleType::Bin,
            ),
            (
                json!({
                    "name": "@esbuild/darwin-arm64",
                    "os": ["darwin"],
                    "cpu": ["arm64"]
                }),
                PackageModuleType::Bin,
            ),
            (
                json!({
                    "name": "anymatch",
                    "files": ["index.js", "index.d.ts"]
                }),
                PackageModuleType::Cjs,
            ),
            (
                json!({
                    "name": "js-tokens",
                    "type": "commonjs",
                    "exports": "./index.js"
                }),
                PackageModuleType::Cjs,
            ),
            (
                json!({
                    "name": "express",
                    "engines": { "node": ">= 18" },
                    "files": ["LICENSE", "Readme.md", "index.js", "lib/"]
                }),
                PackageModuleType::Cjs,
            ),
            (
                json!({
                    "name": "theme-vitesse",
                    "exports": { "./*": "./*" }
                }),
                PackageModuleType::Unknown,
            ),
        ];

        for (pkg, expected) in cases {
            assert_eq!(
                analyze_package_module_type(&pkg),
                expected,
                "package {}",
                pkg.get("name").and_then(Value::as_str).unwrap_or("?")
            );
        }
    }

    #[test]
    fn stops_recursive_export_analysis_after_max_depth() {
        let pkg = json!({ "exports": nest_exports(11, json!("./index.mjs")) });
        assert_eq!(
            analyze_package_module_type(&pkg),
            PackageModuleType::Unknown
        );
    }

    #[test]
    fn handles_main_false_without_crashing() {
        let pkg = json!({
            "name": "math-intrinsics",
            "main": false,
            "exports": { "./abs": "./abs.js" }
        });
        assert_eq!(
            analyze_package_module_type(&pkg),
            PackageModuleType::Unknown
        );
    }

    #[test]
    fn types_packages_are_dts() {
        let pkg = json!({ "name": "@types/node", "main": "index.d.ts" });
        assert_eq!(analyze_package_module_type(&pkg), PackageModuleType::Dts);
    }

    #[test]
    fn faux_esm_when_module_and_cjs_main() {
        let pkg = json!({
            "name": "legacy-dual",
            "main": "index.js",
            "module": "index.mjs"
        });
        assert_eq!(analyze_package_module_type(&pkg), PackageModuleType::Faux);
    }

    #[test]
    fn esm_from_mjs_main() {
        let pkg = json!({ "name": "mjs-pkg", "main": "index.mjs" });
        assert_eq!(analyze_package_module_type(&pkg), PackageModuleType::Esm);
    }
}
