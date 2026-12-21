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
pnpm build                # release addon: LTO, codegen-units = 1, symbols stripped
pnpm build:debug          # debug addon (outputs to ./native, then copies to repo root)
pnpm bench                # release build, then compare with node-modules-tools
cargo test --workspace    # Rust unit + scan tests
pnpm test:js              # Vitest against the built addon
pnpm lint                 # cargo clippy
```

`pnpm test` runs Rust tests and JS tests. Build the addon before Vitest (`pnpm build:debug` or `pnpm build`).

## Benchmarks

`pnpm bench` runs `pnpm build` and then `bench/run.mjs`. The runner uses [tinybench](https://github.com/tinylibs/tinybench) and checks that the `.node` addon is a stripped release binary before it measures anything.

```bash
pnpm install
pnpm bench
```

The corpus is this repository's installed `node_modules` after `pnpm install`. Nothing under `bench/` is a checked-in fixture. Size and module-type timings use every physical package in the pnpm store, deduped by realpath. `listPackageDependencies` is timed as each library implements it, with `{ cwd: <repo>, depth: 999, monorepo: false, workspace: false }`. Depth `999` is a full scan: the Rust lister prunes only when `depth < 999`, and the official lister forwards that depth to `pnpm ls`. `workspace: false` keeps both on this package instead of walking parent directories for a workspace root.

`getPackageInstallSize` lives in the installed `node-modules-tools@2.7.0` bundle (`dist/index.mjs`) and `resolvePackage` calls it. The package exports omit that name. The runner re-exports the bundled function, so the timed walk is the published implementation.

Timings are warm-cache. ops/sec is `1000 / mean latency` for one full call (the whole scan, one package at a time for size and module type). List samples are 8 after 1 warmup. Size and module type run until both 1 second and 8 samples have elapsed. The official implementation is measured first; both tasks are warmed up before their samples.

### Snapshot from 2026-12-21

Linux x64 KVM guest, Intel Xeon, 4 vCPU, Node v22.24.0, pnpm 10.33.4, rustc 1.100.1. Release profile: LTO, `codegen-units = 1`, symbols stripped. `node-modules-tools@2.7.0` vs `node-modules-tools-rs@0.1.0`.

Size and module-type corpus: **127 packages, 6,481 files, 119.9 MiB**.

| API | node-modules-tools | node-modules-tools-rs | Rust speedup | ops/sec JS | ops/sec Rust |
| --- | ---: | ---: | ---: | ---: | ---: |
| `listPackageDependencies` | 1.28 s ± 3.7% (n=8) | 40.2 ms ± 12.3% (n=8) | 31.7× | 0.784 | 24.9 |
| `getPackageInstallSize` | 113.0 ms ± 8.4% (n=9) | 18.8 ms ± 0.9% (n=54) | 6.02× | 8.85 | 53.3 |
| `analyzePackageModuleType` | 32.5 µs ± 0.8% (n=30810) | 3.32 ms ± 0.9% (n=301) | 0.010× | 30810 | 301 |

`±` is tinybench's relative margin of error of the mean. `pnpm ls --json --depth 999 --ignore-workspace` alone took 414 ms inside the official list time.

`analyzePackageModuleType` is faster in the official package. Each Rust call converts one `package.json` across NAPI, and the classification itself is a small amount of work. The list API classifies every package inside the Rust process; that cost sits in the 40.2 ms list figure.

Peak memory is from a fresh probe process per implementation. Tree RSS sums `VmRSS` of the process and its children (25 ms samples), so the official lister includes the `pnpm` subprocess. A module-type probe was already about 62 MiB, which is the Node process plus the runner.

| API | JS tree RSS | Rust tree RSS |
| --- | ---: | ---: |
| `listPackageDependencies` | 172.7 MiB | 61.2 MiB |
| `getPackageInstallSize` | 93.1 MiB | 67.1 MiB |
| `analyzePackageModuleType` | 62.4 MiB | 64.5 MiB |

V8 heap after GC, with the result retained, stayed around 5–7 MiB on both sides. Rust allocations show up in RSS.

### Parity on that run

- `analyzePackageModuleType` agreed on all 127 installed manifests, both as exact `PackageModuleType` and as a coarse ESM / CJS / other bucket (`esm`+`dual`, `cjs`+`faux`, otherwise other).
- `getPackageInstallSize` matched on all 127 packages, byte for byte (119.9 MiB, 6,481 files).
- `listPackageDependencies` returned 128 packages from the filesystem scan and 147 from `pnpm ls`. 102 specs were in both results, and those 102 agreed on module type.
- 45 official-only entries had an empty `filepath`. `pnpm ls` named optional bindings for other OS/CPU targets that are not installed in this tree.
- 26 Rust-only specs are installed directories the `pnpm ls` tree omitted, including `@esbuild/linux-x64` and several `@octokit/*` packages.

`pnpm bench` prints a fresh snapshot. Treat the table above as one measurement on this host; the corpus changes when dependencies change.

## Compatibility gaps

This MVP matches the core `ListPackageDependenciesResult` used by the inspector graph. Remaining differences versus the TypeScript package:

- Listing scans the local filesystem (`node_modules`, including pnpm `.pnpm`) instead of shelling out to `pnpm ls` / `npm query` / `bun pm ls`.
- `packageManagerVersion` is currently omitted.
- Yarn Berry Plug'n'Play (no `node_modules`) is not supported.
- `traverseFilter` / `dependenciesFilter` callbacks are not exposed over NAPI.
- Registry metadata (`npmMeta`), publint, and author/license/funding normalization are not implemented.
- `resolved.packageJson` includes the same picked keys as `PACKAGE_JSON_KEYS`, without the extra parsed author objects.

These gaps are isolated so they can be filled without changing the UI contract.
