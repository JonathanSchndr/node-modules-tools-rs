import { mkdtemp, mkdir, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import {
  analyzePackageModuleType,
  getPackageInstallSize,
  guessFileCategory,
  listPackageDependencies,
} from '../js/index.js'

describe('analyzePackageModuleType', () => {
  it('matches node-modules-tools snapshot fixtures', () => {
    expect(analyzePackageModuleType({
      name: 'type-fest',
      version: '4.41.0',
      types: './index.d.ts',
    })).toBe('dts')

    expect(analyzePackageModuleType({
      name: 'debug',
      version: '4.4.3',
      main: './src/index.js',
    })).toBe('cjs')

    expect(analyzePackageModuleType({
      name: 'p-limit',
      version: '7.3.0',
      type: 'module',
      exports: {
        types: './index.d.ts',
        default: './index.js',
      },
    })).toBe('esm')

    expect(analyzePackageModuleType({
      name: 'vue',
      version: '3.5.27',
      main: 'index.js',
      module: 'dist/vue.runtime.esm-bundler.js',
      exports: {
        '.': {
          import: {
            node: './index.mjs',
            default: './dist/vue.runtime.esm-bundler.js',
          },
          require: {
            node: {
              default: './index.js',
            },
            default: './index.js',
          },
        },
      },
    })).toBe('dual')
  })

  it('handles main: false', () => {
    expect(analyzePackageModuleType({
      name: 'math-intrinsics',
      main: false,
      exports: { './abs': './abs.js' },
    })).toBe('unknown')
  })
})

describe('getPackageInstallSize', () => {
  it('walks a real package directory', async () => {
    const dir = await mkdtemp(join(tmpdir(), 'nmt-size-'))
    await writeFile(join(dir, 'index.js'), 'console.log(1)\n')
    await writeFile(join(dir, 'index.d.ts'), 'export {}\n')
    await mkdir(join(dir, 'node_modules', 'skip'), { recursive: true })
    await writeFile(join(dir, 'node_modules', 'skip', 'index.js'), 'nope')

    const size = getPackageInstallSize({
      name: 'demo',
      version: '1.0.0',
      spec: 'demo@1.0.0',
      filepath: dir,
      dependencies: new Set(),
      clusters: new Set(),
    })

    expect(size).toBeDefined()
    expect(size!.bytes).toBeGreaterThan(0)
    expect(size!.categories.js?.count).toBe(1)
    expect(size!.categories.dts?.count).toBe(1)
    expect(guessFileCategory('foo.spec.ts')).toBe('test')
  })
})

describe('listPackageDependencies', () => {
  it('scans a fixture project into Maps and Sets', async () => {
    const dir = await mkdtemp(join(tmpdir(), 'nmt-list-'))
    await writeFile(join(dir, 'package.json'), JSON.stringify({
      name: 'fixture-app',
      version: '1.0.0',
      dependencies: { alpha: '1.0.0' },
    }))
    await mkdir(join(dir, 'node_modules', 'alpha'), { recursive: true })
    await writeFile(join(dir, 'node_modules', 'alpha', 'package.json'), JSON.stringify({
      name: 'alpha',
      version: '1.0.0',
      main: 'index.js',
    }))
    await writeFile(join(dir, 'node_modules', 'alpha', 'index.js'), 'module.exports = 1\n')

    const result = await listPackageDependencies({
      cwd: dir,
      depth: 5,
      monorepo: false,
    })

    expect(result.packages).toBeInstanceOf(Map)
    const root = result.packages.get('fixture-app@1.0.0')
    const alpha = result.packages.get('alpha@1.0.0')
    expect(root?.dependencies).toBeInstanceOf(Set)
    expect(root?.dependencies.has('alpha@1.0.0')).toBe(true)
    expect(alpha?.resolved.module).toBe('cjs')
    expect(alpha?.resolved.installSize?.bytes).toBeGreaterThan(0)
    expect(alpha?.depth).toBe(1)
  })

  it('scans this repository node_modules', async () => {
    const result = await listPackageDependencies({
      cwd: process.cwd(),
      depth: 3,
      monorepo: false,
    })

    expect(result.packages.size).toBeGreaterThan(1)
    const vitest = [...result.packages.values()].find(pkg => pkg.name === 'vitest')
    expect(vitest).toBeDefined()
    expect(vitest?.resolved.packageJson.name).toBe('vitest')
    expect(vitest?.resolved.module).toBeTruthy()
  })
})
