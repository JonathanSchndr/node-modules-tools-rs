# node-modules-tools-rs

High-performance Rust drop-in replacement for [`node-modules-tools`](https://github.com/antfu/node-modules-inspector/tree/main/packages/node-modules-tools). The existing `node-modules-inspector` Vue/Nuxt UI can call this package through NAPI-RS and keep the same TypeScript shapes (`Map` of packages, `Set` edges, ESM module types, install sizes).

## Architecture

```
crates/core/     Pure Rust library (no Node.js). Reusable by a future CLI.
src/lib.rs       NAPI-RS bindings over the core crate.
js/index.js      Thin JS wrapper that revives Maps/Sets to match node-modules-tools.
```

CPU/I/O-heavy work lives in Rust:

- `analyzePackageModuleType` — ESM / CJS / dual / faux / dts / bin detection
- `getPackageInstallSize` — parallel directory walk and category sizes
- `listPackageDependencies` — local `node_modules` scan, graph edges, peer marking, depth / flat sets

`rayon` parallelizes per-package resolve + size. `serde_json` parses manifests.

## Usage

```bash
pnpm install
pnpm build
```

```js
import {
  analyzePackageModuleType,
  getPackageInstallSize,
  listPackageDependencies,
} from 'node-modules-tools-rs'

const type = analyzePackageModuleType({ name: 'vue', main: 'index.js', exports: { '.': { import: './index.mjs', require: './index.js' } } })

const result = await listPackageDependencies({
  cwd: process.cwd(),
  depth: 10,
  monorepo: false,
})

for (const pkg of result.packages.values()) {
  console.log(pkg.spec, pkg.resolved.module, pkg.resolved.installSize?.bytes)
}
```

The public API uses the same names as `node-modules-tools`. `listPackageDependencies` returns `packages` as a `Map`, and edge fields as `Set`s.

## Development

```bash
pnpm install
pnpm build:debug          # compile the native addon (outputs to ./native, then copies to repo root)
cargo test --workspace    # Rust unit + scan tests
pnpm test:js              # Vitest against the built addon
pnpm lint                 # cargo clippy
```

`pnpm test` runs Rust tests and JS tests. Build the addon before Vitest (`pnpm build:debug`).

## Compatibility gaps

This MVP matches the core `ListPackageDependenciesResult` used by the inspector graph. Remaining differences versus the TypeScript package:

- Listing scans the local filesystem (`node_modules`, including pnpm `.pnpm`) instead of shelling out to `pnpm ls` / `npm query` / `bun pm ls`.
- `packageManagerVersion` is currently omitted.
- Yarn Berry Plug'n'Play (no `node_modules`) is not supported.
- `traverseFilter` / `dependenciesFilter` callbacks are not exposed over NAPI.
- Registry metadata (`npmMeta`), publint, and author/license/funding normalization are not implemented.
- `resolved.packageJson` includes the same picked keys as `PACKAGE_JSON_KEYS`, without the extra parsed author objects.

These gaps are isolated so they can be filled without changing the UI contract.
