/**
 * Release-only comparison of node-modules-tools-rs against the official
 * node-modules-tools package.
 *
 * `pnpm bench` always runs `pnpm build` first (`napi build --release`).
 * This runner also refuses a native addon that still has debug symbols.
 *
 * Corpus: this repo's installed node_modules (pnpm virtual store). Nothing
 * under bench/ is a checked-in fixture.
 *
 * node-modules-tools@2.7.0 implements getPackageInstallSize inside
 * dist/index.mjs but does not export it. The runner re-exports that same
 * function from the installed bundle. It does not reimplement the walk.
 */

import { execFileSync, spawn, spawnSync } from 'node:child_process'
import { existsSync, readdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs'
import nodeModule, { createRequire } from 'node:module'
import { cpus } from 'node:os'
import { dirname, join } from 'node:path'
import { performance } from 'node:perf_hooks'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { Bench } from 'tinybench'

const { registerHooks } = nodeModule
const require = createRequire(import.meta.url)
const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const scriptPath = fileURLToPath(import.meta.url)

const LIST_OPTIONS = Object.freeze({
  cwd: root,
  // Rust prunes only when depth < 999, so this is a full filesystem scan.
  // The official package forwards the same number to `pnpm ls --depth`.
  depth: 999,
  monorepo: false,
  // Stay on this package. `true` walks parents looking for a workspace root.
  workspace: false,
})

const SLOW_BENCH = Object.freeze({
  time: 0,
  iterations: 8,
  warmup: true,
  warmupTime: 0,
  warmupIterations: 1,
  throws: true,
})

const FAST_BENCH = Object.freeze({
  time: 1000,
  iterations: 8,
  warmup: true,
  warmupTime: 150,
  warmupIterations: 2,
  throws: true,
})

function fail(message) {
  console.error(message)
  process.exit(1)
}

function commandExists(name) {
  const result = spawnSync('sh', ['-c', `command -v ${name}`], { encoding: 'utf8' })
  return result.status === 0 && result.stdout.trim().length > 0
}

function elfSectionNames(filePath) {
  const buf = readFileSync(filePath)
  if (buf.length < 64 || buf[0] !== 0x7f || buf.toString('latin1', 1, 4) !== 'ELF')
    return null
  if (buf[4] !== 2 || buf[5] !== 1)
    throw new Error(`${filePath} is not a 64-bit little-endian ELF file`)

  const shOff = Number(buf.readBigUInt64LE(40))
  const shEntSize = buf.readUInt16LE(58)
  const shNum = buf.readUInt16LE(60)
  const shStrNdx = buf.readUInt16LE(62)
  if (shNum === 0 || shStrNdx === 0xffff)
    throw new Error(`${filePath} has an unusual section header table`)

  const strHeader = shOff + shStrNdx * shEntSize
  const strOff = Number(buf.readBigUInt64LE(strHeader + 24))
  const strSize = Number(buf.readBigUInt64LE(strHeader + 32))
  const strings = buf.subarray(strOff, strOff + strSize)
  const names = []
  for (let i = 0; i < shNum; i++) {
    const nameOff = buf.readUInt32LE(shOff + i * shEntSize)
    let end = nameOff
    while (end < strings.length && strings[end] !== 0)
      end++
    names.push(Buffer.from(strings.subarray(nameOff, end)).toString('utf8'))
  }
  return names
}

function addonPaths() {
  return readdirSync(root)
    .filter(name => name.endsWith('.node'))
    .map(name => join(root, name))
}

function assertReleaseAddon() {
  const addons = addonPaths()
  if (addons.length === 0) {
    fail(
      'No native addon (.node) found in the repo root.\n'
      + 'Run `pnpm build` (napi build --release). This suite never measures a debug build.',
    )
  }

  const descriptions = []
  for (const filePath of addons) {
    const name = filePath.slice(root.length + 1)
    if (commandExists('file')) {
      const info = execFileSync('file', ['-b', filePath], { encoding: 'utf8' }).trim()
      descriptions.push(`${name}: ${info}`)
      const stripped = /\bstripped\b/.test(info)
        && !/not stripped/.test(info)
        && !/debug_info/.test(info)
      if (!stripped) {
        fail(
          `Refusing to benchmark ${name}: ${info}\n`
          + 'Only the stripped release build is measured. Run `pnpm build`, not `pnpm build:debug`.',
        )
      }
      continue
    }

    const sections = elfSectionNames(filePath)
    if (sections == null) {
      fail(
        `Cannot verify that ${name} is a release build (no \`file\` command, and the addon is not ELF).\n`
        + 'Build with `pnpm build` and re-run on a machine where the binary can be checked.',
      )
    }
    if (sections.includes('.symtab') || sections.includes('.debug_info')) {
      fail(
        `Refusing to benchmark ${name}: the addon still has a symbol or debug section.\n`
        + 'Only the stripped release build is measured. Run `pnpm build`, not `pnpm build:debug`.',
      )
    }
    descriptions.push(`${name}: ELF stripped (no .symtab)`)
  }
  return descriptions
}

function readJson(filePath) {
  let text = readFileSync(filePath, 'utf8')
  if (text.charCodeAt(0) === 0xfeff)
    text = text.slice(1)
  return JSON.parse(text)
}

function discoverInstalledPackages() {
  const nm = join(root, 'node_modules')
  if (!existsSync(nm))
    fail('node_modules is missing. Run `pnpm install` before benchmarking.')

  const packages = []
  const seen = new Set()
  const store = join(nm, '.pnpm')
  if (existsSync(store)) {
    for (const entry of readdirSync(store, { withFileTypes: true })) {
      if (!entry.isDirectory())
        continue
      walkNodeModules(join(store, entry.name, 'node_modules'), packages, seen, false)
    }
  }
  else {
    walkNodeModules(nm, packages, seen, true)
  }

  packages.sort((a, b) => a.filepath.localeCompare(b.filepath))
  return packages
}

function walkNodeModules(dir, packages, seen, recurseNested) {
  if (!existsSync(dir))
    return
  let entries
  try {
    entries = readdirSync(dir, { withFileTypes: true })
  }
  catch {
    return
  }
  for (const entry of entries) {
    if (entry.name === '.bin' || entry.name.startsWith('.'))
      continue
    const path = join(dir, entry.name)
    if (entry.isDirectory() && entry.name.startsWith('@')) {
      let scoped
      try {
        scoped = readdirSync(path, { withFileTypes: true })
      }
      catch {
        continue
      }
      for (const child of scoped)
        consider(join(path, child.name), packages, seen, recurseNested)
    }
    else {
      consider(path, packages, seen, recurseNested)
    }
  }
}

function consider(path, packages, seen, recurseNested) {
  let real
  try {
    real = realpathSync(path)
  }
  catch {
    return
  }
  const manifest = join(real, 'package.json')
  if (existsSync(manifest) && !seen.has(real)) {
    seen.add(real)
    try {
      const packageJson = readJson(manifest)
      if (packageJson && typeof packageJson === 'object' && !Array.isArray(packageJson)) {
        packages.push({
          name: typeof packageJson.name === 'string' ? packageJson.name : '',
          version: typeof packageJson.version === 'string' ? packageJson.version : '',
          filepath: real,
          packageJson,
        })
      }
    }
    catch {
      // Unreadable manifests are omitted from the size and module corpora.
    }
  }
  if (recurseNested) {
    const nested = join(path, 'node_modules')
    if (existsSync(nested))
      walkNodeModules(nested, packages, seen, true)
  }
}

function sourceText(source) {
  if (source == null)
    return ''
  if (typeof source === 'string')
    return source
  return Buffer.from(source).toString('utf8')
}

function exportsInstallSize(source) {
  return /export\s*\{[^}]*\bgetPackageInstallSize\b/.test(source)
    || /export\s+(?:async\s+)?function\s+getPackageInstallSize\b/.test(source)
}

function assertInstallSizeSource(source) {
  if (!source.includes('function getPackageInstallSize')) {
    fail(
      'The installed node-modules-tools bundle no longer contains getPackageInstallSize.\n'
      + 'The benchmark calls that function from dist/index.mjs. Update the loader before comparing.',
    )
  }
}

/**
 * getPackageInstallSize is part of the published bundle but not its export list.
 * Re-export the existing function. Fall back to a sibling module when
 * registerHooks is unavailable (Node < 22.15).
 */
async function loadOfficial() {
  const entry = require.resolve('node-modules-tools')
  if (typeof registerHooks === 'function') {
    registerHooks({
      load(url, context, nextLoad) {
        const result = nextLoad(url, context)
        if (!url.includes('/node-modules-tools/dist/index.mjs'))
          return result
        const source = sourceText(result.source) || readFileSync(fileURLToPath(url), 'utf8')
        assertInstallSizeSource(source)
        if (exportsInstallSize(source))
          return result
        return {
          format: 'module',
          source: `${source}\nexport { getPackageInstallSize }\n`,
          shortCircuit: true,
        }
      },
    })
    const mod = await import('node-modules-tools')
    if (typeof mod.getPackageInstallSize !== 'function')
      fail('Failed to re-export getPackageInstallSize from node-modules-tools.')
    return mod
  }

  const source = readFileSync(entry, 'utf8')
  assertInstallSizeSource(source)
  const dest = join(dirname(entry), '.bench-install-size.mjs')
  writeFileSync(dest, exportsInstallSize(source) ? source : `${source}\nexport { getPackageInstallSize }\n`)
  const mod = await import(pathToFileURL(dest).href)
  if (typeof mod.getPackageInstallSize !== 'function')
    fail('Failed to load getPackageInstallSize from the installed node-modules-tools bundle.')
  return mod
}

function loadRs() {
  return require(join(root, 'js', 'index.js'))
}

function emptyNode(pkg) {
  return {
    name: pkg.name,
    version: pkg.version,
    spec: pkg.name && pkg.version ? `${pkg.name}@${pkg.version}` : pkg.name,
    filepath: pkg.filepath,
    dependencies: new Set(),
    clusters: new Set(),
    workspace: false,
  }
}

function sizeBytes(info) {
  return info && typeof info.bytes === 'number' ? info.bytes : 0
}

async function timeCall(fn) {
  const started = performance.now()
  const value = await fn()
  return { value, ms: performance.now() - started }
}

function readVmHwm() {
  const status = readFileSync('/proc/self/status', 'utf8')
  const match = status.match(/^VmHWM:\s+(\d+)\s+kB/m)
  if (!match)
    return process.memoryUsage().rss
  return Number(match[1]) * 1024
}

function rssKb(pid) {
  try {
    const status = readFileSync(`/proc/${pid}/status`, 'utf8')
    const match = status.match(/^VmRSS:\s+(\d+)\s+kB/m)
    return match ? Number(match[1]) : 0
  }
  catch {
    return 0
  }
}

function treeRssKb(pid, seen = new Set()) {
  if (seen.has(pid))
    return 0
  seen.add(pid)
  let total = rssKb(pid)
  let children = ''
  try {
    children = readFileSync(`/proc/${pid}/task/${pid}/children`, 'utf8')
  }
  catch {
    return total
  }
  for (const child of children.trim().split(/\s+/)) {
    if (child)
      total += treeRssKb(Number(child), seen)
  }
  return total
}

function formatMs(ms) {
  if (!Number.isFinite(ms))
    return 'n/a'
  if (ms >= 1000)
    return `${(ms / 1000).toFixed(2)} s`
  if (ms >= 10)
    return `${ms.toFixed(1)} ms`
  if (ms >= 1)
    return `${ms.toFixed(2)} ms`
  return `${(ms * 1000).toFixed(1)} µs`
}

function formatOps(hz) {
  if (!Number.isFinite(hz))
    return 'n/a'
  if (hz >= 100)
    return hz.toFixed(0)
  if (hz >= 10)
    return hz.toFixed(1)
  if (hz >= 1)
    return hz.toFixed(2)
  return hz.toFixed(3)
}

function formatBytes(bytes) {
  const sign = bytes < 0 ? '-' : ''
  const value = Math.abs(bytes)
  if (value >= 1024 ** 3)
    return `${sign}${(value / 1024 ** 3).toFixed(2)} GiB`
  if (value >= 1024 ** 2)
    return `${sign}${(value / 1024 ** 2).toFixed(1)} MiB`
  if (value >= 1024)
    return `${sign}${(value / 1024).toFixed(1)} KiB`
  return `${sign}${Math.round(value)} B`
}

function formatSpeedup(jsMean, rsMean) {
  if (!(jsMean > 0) || !(rsMean > 0))
    return 'n/a'
  const factor = jsMean / rsMean
  if (factor >= 10)
    return `${factor.toFixed(1)}×`
  if (factor >= 1)
    return `${factor.toFixed(2)}×`
  return `${factor.toFixed(3)}×`
}

function formatSample(result) {
  if (!result || result.state !== 'completed')
    return 'failed'
  const mean = result.latency.mean
  const rme = result.latency.rme
  const rmeText = Number.isFinite(rme) ? ` ± ${rme.toFixed(1)}%` : ''
  return `${formatMs(mean)}${rmeText} (n=${result.latency.samplesCount})`
}

function opsPerSec(result) {
  if (!result || result.state !== 'completed' || !(result.latency.mean > 0))
    return Number.NaN
  return 1000 / result.latency.mean
}

function coarseModule(type) {
  // Summary bucket only. dual exposes an import condition; faux is a CJS main
  // with a legacy module field. Exact PackageModuleType agreement is primary.
  if (type === 'esm' || type === 'dual')
    return 'esm'
  if (type === 'cjs' || type === 'faux')
    return 'cjs'
  return 'other'
}

function countMap(items) {
  const counts = new Map()
  for (const item of items)
    counts.set(item, (counts.get(item) ?? 0) + 1)
  return [...counts.entries()].sort((a, b) => b[1] - a[1])
}

async function collectParity(rs, official, packages) {
  const listed = {}
  listed.rs = await timeCall(() => rs.listPackageDependencies(LIST_OPTIONS))
  listed.js = await timeCall(() => official.listPackageDependencies({ ...LIST_OPTIONS }))

  const rsMap = listed.rs.value.packages
  const jsMap = listed.js.value.packages
  const rsSpecs = new Set(rsMap.keys())
  const jsSpecs = new Set(jsMap.keys())
  const sharedSpecs = [...rsSpecs].filter(spec => jsSpecs.has(spec)).sort()
  const onlyRs = [...rsSpecs].filter(spec => !jsSpecs.has(spec)).sort()
  const onlyJs = [...jsSpecs].filter(spec => !rsSpecs.has(spec)).sort()

  let listModuleAgree = 0
  let listCoarseAgree = 0
  const listModuleMismatches = []
  for (const spec of sharedSpecs) {
    const rsType = rsMap.get(spec).resolved?.module ?? 'missing'
    const jsType = jsMap.get(spec).resolved?.module ?? 'missing'
    if (rsType === jsType)
      listModuleAgree++
    else
      listModuleMismatches.push({ spec, rs: rsType, js: jsType })
    if (coarseModule(rsType) === coarseModule(jsType))
      listCoarseAgree++
  }

  let directAgree = 0
  let directCoarseAgree = 0
  const directMismatches = []
  const directErrors = []
  for (const pkg of packages) {
    let rsType
    let jsType
    try {
      rsType = rs.analyzePackageModuleType(pkg.packageJson)
      jsType = official.analyzePackageModuleType(pkg.packageJson)
    }
    catch (error) {
      directErrors.push({
        name: pkg.name,
        version: pkg.version,
        message: error instanceof Error ? error.message : String(error),
      })
      continue
    }
    if (rsType === jsType)
      directAgree++
    else
      directMismatches.push({ spec: labelOf(pkg), rs: rsType, js: jsType })
    if (coarseModule(rsType) === coarseModule(jsType))
      directCoarseAgree++
  }

  const sizeCompared = []
  let sizeExact = 0
  let sizeClose = 0
  let rsBytes = 0
  let jsBytes = 0
  let rsFiles = 0
  let jsFiles = 0
  for (const pkg of packages) {
    const input = emptyNode(pkg)
    const rsInfo = rs.getPackageInstallSize(input)
    const jsInfo = await official.getPackageInstallSize(input)
    const rsByte = sizeBytes(rsInfo)
    const jsByte = sizeBytes(jsInfo)
    rsBytes += rsByte
    jsBytes += jsByte
    rsFiles += categoryCount(rsInfo)
    jsFiles += categoryCount(jsInfo)
    const delta = rsByte - jsByte
    const denom = Math.max(rsByte, jsByte, 1)
    if (rsByte === jsByte)
      sizeExact++
    if (Math.abs(delta) / denom <= 0.01)
      sizeClose++
    sizeCompared.push({ spec: labelOf(pkg), rs: rsByte, js: jsByte, delta })
  }
  sizeCompared.sort((a, b) => Math.abs(b.delta) - Math.abs(a.delta))

  return {
    listed,
    counts: {
      rs: rsMap.size,
      js: jsMap.size,
      shared: sharedSpecs.length,
      onlyRs,
      onlyJs,
      rsEmptyFilepath: emptyFilepathCount(rsMap),
      jsEmptyFilepath: emptyFilepathCount(jsMap),
    },
    managers: {
      rs: listed.rs.value.packageManager,
      js: listed.js.value.packageManager,
      jsVersion: listed.js.value.packageManagerVersion,
    },
    listModule: {
      agree: listModuleAgree,
      coarse: listCoarseAgree,
      total: sharedSpecs.length,
      mismatches: listModuleMismatches,
    },
    directModule: {
      agree: directAgree,
      coarse: directCoarseAgree,
      total: directAgree + directMismatches.length,
      mismatches: directMismatches,
      errors: directErrors,
    },
    size: {
      total: packages.length,
      exact: sizeExact,
      close: sizeClose,
      rsBytes,
      jsBytes,
      rsFiles,
      jsFiles,
      largest: sizeCompared.filter(row => row.delta !== 0).slice(0, 5),
    },
  }
}

function emptyFilepathCount(packages) {
  let count = 0
  for (const node of packages.values()) {
    if (!node.filepath)
      count++
  }
  return count
}

function timePnpmLs() {
  const started = performance.now()
  return new Promise((resolve, reject) => {
    const child = spawn('pnpm', [
      'ls',
      '--json',
      '--depth',
      String(LIST_OPTIONS.depth),
      '--ignore-workspace',
    ], {
      cwd: root,
      stdio: ['ignore', 'ignore', 'inherit'],
    })
    child.on('error', reject)
    child.on('exit', (code) => {
      if (code === 0)
        resolve(performance.now() - started)
      else
        reject(new Error(`pnpm ls exited ${code}`))
    })
  })
}

function labelOf(pkg) {
  if (pkg.name && pkg.version)
    return `${pkg.name}@${pkg.version}`
  return pkg.filepath
}

function categoryCount(info) {
  if (!info?.categories)
    return 0
  let count = 0
  for (const category of Object.values(info.categories))
    count += category?.count ?? 0
  return count
}

function makeTasks(which, packages, rs, official) {
  let sink = 0
  if (which === 'list') {
    return {
      options: SLOW_BENCH,
      note: 'one full listPackageDependencies call',
      js: async () => {
        const result = await official.listPackageDependencies({ ...LIST_OPTIONS })
        sink = result.packages.size
      },
      rs: async () => {
        const result = await rs.listPackageDependencies(LIST_OPTIONS)
        sink = result.packages.size
      },
    }
  }
  if (which === 'size') {
    return {
      options: FAST_BENCH,
      note: `getPackageInstallSize once per installed package (${packages.length} packages, sequential)`,
      js: async () => {
        let bytes = 0
        for (const pkg of packages)
          bytes += sizeBytes(await official.getPackageInstallSize(emptyNode(pkg)))
        sink = bytes
      },
      rs: () => {
        let bytes = 0
        for (const pkg of packages)
          bytes += sizeBytes(rs.getPackageInstallSize(emptyNode(pkg)))
        sink = bytes
      },
    }
  }
  if (which === 'module') {
    return {
      options: FAST_BENCH,
      note: `analyzePackageModuleType once per installed manifest (${packages.length} package.json files, in memory)`,
      js: () => {
        let n = 0
        for (const pkg of packages)
          n += official.analyzePackageModuleType(pkg.packageJson).length
        sink = n
      },
      rs: () => {
        let n = 0
        for (const pkg of packages)
          n += rs.analyzePackageModuleType(pkg.packageJson).length
        sink = n
      },
    }
  }
  fail(`Unknown benchmark "${which}"`)
}

async function runBench(name, tasks) {
  // Official first, then Rust. Both are warmed, so the page cache is hot
  // before either measured sample. Rust runs second.
  const bench = new Bench({ name, ...tasks.options })
  bench.add('node-modules-tools', tasks.js)
  bench.add('node-modules-tools-rs', tasks.rs)
  await bench.run()
  const byName = new Map(bench.tasks.map(task => [task.name, task.result]))
  for (const [taskName, result] of byName) {
    if (!result || result.state !== 'completed') {
      const error = result?.error
      fail(`Benchmark "${name}" / ${taskName} did not complete: ${error?.stack || error?.message || result?.state || 'no result'}`)
    }
  }
  return {
    name,
    note: tasks.note,
    js: byName.get('node-modules-tools'),
    rs: byName.get('node-modules-tools-rs'),
  }
}

function probeEnv(which, impl) {
  const child = spawnSync(
    process.execPath,
    ['--expose-gc', scriptPath, '--probe', which, impl],
    {
      cwd: root,
      encoding: 'utf8',
      env: process.env,
    },
  )
  if (child.status !== 0) {
    fail(
      `Memory probe ${which}/${impl} failed.\n${child.stderr || ''}${child.stdout || ''}`,
    )
  }
  const line = child.stdout.trim().split('\n').filter(Boolean).at(-1)
  return JSON.parse(line)
}

async function runProbe(which, impl) {
  assertReleaseAddon()
  const packages = which === 'list' ? null : discoverInstalledPackages()
  const rs = impl === 'rs' ? loadRs() : null
  const official = impl === 'js' ? await loadOfficial() : null
  const tasks = makeTasks(which, packages ?? [], rs ?? {}, official ?? {})
  const fn = impl === 'rs' ? tasks.rs : tasks.js
  if (typeof globalThis.gc === 'function')
    globalThis.gc()
  const hwmBefore = readVmHwm()
  const memBefore = process.memoryUsage()
  let treePeakKb = treeRssKb(process.pid)
  const timer = setInterval(() => {
    treePeakKb = Math.max(treePeakKb, treeRssKb(process.pid))
  }, 25)
  const started = performance.now()
  try {
    await fn()
  }
  finally {
    clearInterval(timer)
  }
  const elapsedMs = performance.now() - started
  const hwmAfter = readVmHwm()
  // Sync NAPI calls block the event loop, so the sampler cannot observe them.
  // VmHWM still records that process. Tree RSS stays >= the process peak, and
  // can sit higher when a child such as `pnpm ls` is alive during a sample.
  treePeakKb = Math.max(treePeakKb, treeRssKb(process.pid), Math.ceil(hwmAfter / 1024))
  if (typeof globalThis.gc === 'function')
    globalThis.gc()
  const memAfter = process.memoryUsage()
  console.log(JSON.stringify({
    peakRss: hwmAfter,
    addedPeakRss: Math.max(0, hwmAfter - hwmBefore),
    treePeakRss: treePeakKb * 1024,
    rssBefore: memBefore.rss,
    heapBefore: memBefore.heapUsed,
    heapAfter: memAfter.heapUsed,
    elapsedMs,
  }))
}

function toolchainLine() {
  const rustc = commandExists('rustc')
    ? execFileSync('rustc', ['-V'], { encoding: 'utf8' }).trim()
    : 'rustc unavailable'
  const nodePkg = readJson(join(root, 'package.json'))
  const officialPkg = readJson(join(dirname(require.resolve('node-modules-tools')), '..', 'package.json'))
  return {
    rustc,
    node: process.version,
    pnpm: nodePkg.packageManager,
    official: `${officialPkg.name}@${officialPkg.version}`,
    ours: `${nodePkg.name}@${nodePkg.version}`,
  }
}

function printReport({ descriptions, packages, parity, benches, memory, tools, pnpmLsMs }) {
  const cpu = cpus()[0]?.model?.trim() || 'unknown CPU'
  const rows = [
    ['listPackageDependencies', benches.list],
    ['getPackageInstallSize', benches.size],
    ['analyzePackageModuleType', benches.module],
  ]

  console.log('')
  console.log('## Benchmark snapshot')
  console.log('')
  console.log(`- Date: ${new Date().toISOString().slice(0, 10)}`)
  console.log(`- Host: ${cpu}, ${cpus().length} vCPU, ${process.platform} ${process.arch}, Node ${tools.node}`)
  console.log(`- Toolchain: ${tools.rustc}; ${tools.pnpm}`)
  console.log(`- Packages: ${tools.ours} (release, LTO, codegen-units = 1, stripped) vs ${tools.official}`)
  console.log(`- Native addon: ${descriptions.join('; ')}`)
  console.log(`- Corpus for size and module type: ${packages.length} installed packages, ${parity.size.jsFiles.toLocaleString('en-US')} files, ${formatBytes(parity.size.jsBytes)} (official byte total)`)
  console.log('- Timings are warm-cache means. ops/sec is `1000 / mean latency` for one full call (the whole scan, not a single package).')
  console.log(`- listPackageDependencies samples: ${SLOW_BENCH.iterations} after ${SLOW_BENCH.warmupIterations} warmup. Size and module type run for at least ${FAST_BENCH.time} ms and ${FAST_BENCH.iterations} samples.`)
  console.log('')
  console.log('| API | node-modules-tools | node-modules-tools-rs | Rust speedup | ops/sec JS | ops/sec Rust |')
  console.log('| --- | ---: | ---: | ---: | ---: | ---: |')
  for (const [api, result] of rows) {
    console.log(`| ${api} | ${formatSample(result.js)} | ${formatSample(result.rs)} | ${formatSpeedup(result.js.latency.mean, result.rs.latency.mean)} | ${formatOps(opsPerSec(result.js))} | ${formatOps(opsPerSec(result.rs))} |`)
  }
  console.log('')
  console.log('Per-call work:')
  for (const [api, result] of rows)
    console.log(`- \`${api}\`: ${result.note}`)
  const moduleFactor = benches.module.js.latency.mean / benches.module.rs.latency.mean
  if (moduleFactor < 1) {
    console.log(`- \`analyzePackageModuleType\` speedup is ${formatSpeedup(benches.module.js.latency.mean, benches.module.rs.latency.mean)} because each Rust call converts a package.json across NAPI. The official function stays in JavaScript. \`listPackageDependencies\` classifies modules inside the Rust process, so that per-call cost is not part of the list timing.`)
  }
  console.log('')
  console.log('| API | JS tree RSS | Rust tree RSS | JS process peak | Rust process peak | JS heap after GC | Rust heap after GC |')
  console.log('| --- | ---: | ---: | ---: | ---: | ---: | ---: |')
  for (const [api, key] of rows.map(([api], index) => [api, ['list', 'size', 'module'][index]])) {
    const js = memory[key].js
    const rs = memory[key].rs
    console.log(`| ${api} | ${formatBytes(js.treePeakRss)} | ${formatBytes(rs.treePeakRss)} | ${formatBytes(js.peakRss)} | ${formatBytes(rs.peakRss)} | ${formatBytes(js.heapAfter)} | ${formatBytes(rs.heapAfter)} |`)
  }
  console.log('')
  console.log('Tree RSS is the sampled high-water mark of `VmRSS` summed across the probe process and its children (25 ms samples), so the official lister includes the `pnpm ls` subprocess. Process peak is that process’s own `VmHWM` and does not include children. Heap is V8 `heapUsed` after an explicit GC with the result still retained. Rust heap allocations appear in RSS, not in the V8 heap.')
  console.log('')
  console.log('## Parity')
  console.log('')
  console.log(`- \`listPackageDependencies\` package count: Rust ${parity.counts.rs} (${parity.managers.rs}, filesystem scan), official ${parity.counts.js} (${parity.managers.js}${parity.managers.jsVersion ? ` ${parity.managers.jsVersion}` : ''}, \`pnpm ls --json --depth ${LIST_OPTIONS.depth}\`).`)
  console.log(`- Specs in both results: ${parity.counts.shared}. Only Rust: ${parity.counts.onlyRs.length}. Only official: ${parity.counts.onlyJs.length}.`)
  console.log(`- Entries with an empty filepath: Rust ${parity.counts.rsEmptyFilepath}, official ${parity.counts.jsEmptyFilepath}. An empty filepath means \`pnpm ls\` named a package that is not installed on disk (typically an optional binding for another OS or CPU).`)
  if (pnpmLsMs != null)
    console.log(`- Untimed \`pnpm ls --json --depth ${LIST_OPTIONS.depth} --ignore-workspace\` by itself: ${formatMs(pnpmLsMs)}. That subprocess is included in the official list time and is not part of the Rust scan.`)
  console.log(`- Module type on shared specs: ${parity.listModule.agree}/${parity.listModule.total} exact (${pct(parity.listModule.agree, parity.listModule.total)}), ${parity.listModule.coarse}/${parity.listModule.total} coarse ESM/CJS/other (${pct(parity.listModule.coarse, parity.listModule.total)}).`)
  console.log(`- \`analyzePackageModuleType\` on ${parity.directModule.total} installed manifests: ${parity.directModule.agree} exact (${pct(parity.directModule.agree, parity.directModule.total)}), ${parity.directModule.coarse} coarse (${pct(parity.directModule.coarse, parity.directModule.total)}). Parse/call errors: ${parity.directModule.errors.length}.`)
  console.log(`- \`getPackageInstallSize\` bytes: ${parity.size.exact}/${parity.size.total} exact, ${parity.size.close}/${parity.size.total} within 1%. Totals: Rust ${formatBytes(parity.size.rsBytes)} (${parity.size.rsFiles.toLocaleString('en-US')} files), official ${formatBytes(parity.size.jsBytes)} (${parity.size.jsFiles.toLocaleString('en-US')} files).`)
  console.log('- Coarse buckets: `esm` and `dual` count as ESM, `cjs` and `faux` count as CJS, everything else is other. Exact `PackageModuleType` agreement is the classification check.')
  console.log('- The two listers are not the same algorithm. Rust walks `node_modules`, including the pnpm store, and dedupes by realpath. Official shells out to the package manager and keeps the packages that `pnpm ls` returns. Counts are expected to differ.')
  printMismatch('Direct module mismatches', parity.directModule.mismatches)
  printMismatch('Listed module mismatches', parity.listModule.mismatches)
  if (parity.directModule.errors.length) {
    console.log('- Module calls that threw:')
    for (const error of parity.directModule.errors.slice(0, 5))
      console.log(`  - ${error.name}@${error.version}: ${error.message}`)
  }
  if (parity.size.largest.length) {
    console.log('- Largest install-size disagreements (Rust − official):')
    for (const row of parity.size.largest)
      console.log(`  - ${row.spec}: Rust ${formatBytes(row.rs)}, official ${formatBytes(row.js)}, delta ${formatBytes(row.delta)}`)
  }
  printSpecSample('Only in the Rust listing', parity.counts.onlyRs)
  printSpecSample('Only in the official listing', parity.counts.onlyJs)
  console.log('')
  console.log('Untimed parity calls (also the cache warmup): '
    + `Rust list ${formatMs(parity.listed.rs.ms)}, official list ${formatMs(parity.listed.js.ms)}.`)
  console.log('')
}

function pct(part, total) {
  if (!total)
    return 'n/a'
  return `${((100 * part) / total).toFixed(1)}%`
}

function printMismatch(title, rows) {
  if (!rows.length)
    return
  const grouped = countMap(rows.map(row => `${row.rs} vs ${row.js}`))
  console.log(`- ${title}: ${rows.length} (${grouped.map(([pair, count]) => `${pair} × ${count}`).join(', ')})`)
  for (const row of rows.slice(0, 8))
    console.log(`  - ${row.spec}: Rust ${row.rs}, official ${row.js}`)
}

function printSpecSample(title, specs) {
  if (!specs.length)
    return
  const sample = specs.slice(0, 8).join(', ')
  const extra = specs.length > 8 ? `, +${specs.length - 8} more` : ''
  console.log(`- ${title}: ${sample}${extra}`)
}

async function main() {
  const probeAt = process.argv.indexOf('--probe')
  if (probeAt !== -1) {
    await runProbe(process.argv[probeAt + 1], process.argv[probeAt + 2])
    return
  }

  console.error('Checking the native addon is a stripped release build...')
  const descriptions = assertReleaseAddon()
  console.error('Loading node-modules-tools-rs and node-modules-tools...')
  const rs = loadRs()
  const official = await loadOfficial()
  if (typeof official.getPackageInstallSize !== 'function')
    fail('node-modules-tools did not provide getPackageInstallSize.')

  console.error('Discovering installed packages...')
  const packages = discoverInstalledPackages()
  if (packages.length === 0)
    fail('No installed packages were discovered under node_modules.')

  console.error(`Running parity checks on ${packages.length} packages...`)
  const parity = await collectParity(rs, official, packages)

  console.error('Benchmarking listPackageDependencies...')
  const list = await runBench('listPackageDependencies', makeTasks('list', packages, rs, official))
  console.error('Benchmarking getPackageInstallSize...')
  const size = await runBench('getPackageInstallSize', makeTasks('size', packages, rs, official))
  console.error('Benchmarking analyzePackageModuleType...')
  const moduleBench = await runBench('analyzePackageModuleType', makeTasks('module', packages, rs, official))

  let pnpmLsMs = null
  if (parity.managers.js === 'pnpm') {
    console.error('Timing pnpm ls by itself...')
    pnpmLsMs = await timePnpmLs()
  }

  console.error('Measuring peak RSS in fresh processes...')
  const memory = {
    list: { js: probeEnv('list', 'js'), rs: probeEnv('list', 'rs') },
    size: { js: probeEnv('size', 'js'), rs: probeEnv('size', 'rs') },
    module: { js: probeEnv('module', 'js'), rs: probeEnv('module', 'rs') },
  }

  printReport({
    descriptions,
    packages,
    parity,
    benches: { list, size, module: moduleBench },
    memory,
    tools: toolchainLine(),
    pnpmLsMs,
  })
}

await main()
