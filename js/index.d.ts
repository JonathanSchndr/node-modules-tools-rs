export type PackageModuleTypeSimple = 'cjs' | 'esm' | 'other'
export type PackageModuleType = 'cjs' | 'esm' | 'dual' | 'faux' | 'dts' | 'bin' | 'unknown'

export type FileCategory
  = | 'comp'
    | 'css'
    | 'doc'
    | 'dts'
    | 'html'
    | 'image'
    | 'js'
    | 'json'
    | 'other'
    | 'test'
    | 'ts'
    | 'bin'
    | 'map'
    | 'wasm'
    | 'flow'
    | 'font'

export interface PackageInstallSizeInfo {
  bytes: number
  categories: Partial<Record<FileCategory, { bytes: number, count: number }>>
}

export interface BaseOptions {
  cwd: string
}

export interface ListPackageDependenciesOptions extends BaseOptions {
  depth: number
  monorepo: boolean
  workspace?: boolean
}

export interface PackageJson {
  name?: string
  version?: string
  main?: string | false
  module?: string
  type?: string
  types?: string
  typings?: string
  exports?: unknown
  os?: unknown
  cpu?: unknown
  [key: string]: unknown
}

export interface PackageNodeRaw {
  name: string
  version: string
  spec: string
  filepath: string
  resolvedName?: string
  dependencies: Set<string>
  peerDependencies?: Set<string>
  workspace?: boolean
  private?: boolean
  clusters: Set<string>
}

export interface PackageNodeBase extends PackageNodeRaw {
  dependents: Set<string>
  depth: number
  orphaned?: boolean
  shallowestDependent: Set<string> | undefined
  flatDependencies: Set<string>
  flatDependents: Set<string>
  flatClusters: Set<string>
}

export interface PackageNode extends PackageNodeBase {
  resolved: {
    module: PackageModuleType
    packageJson: PackageJson
    installSize?: PackageInstallSizeInfo
  }
}

export interface ListPackageDependenciesResult {
  root: string
  packageManager: string
  packageManagerVersion?: string
  packages: Map<string, PackageNode>
  catalogs?: Record<string, Record<string, string>>
}

export declare const PackageModuleTypes: readonly PackageModuleType[]
export declare const CLUSTER_DEP_PROD: 'dep:prod'
export declare const CLUSTER_DEP_DEV: 'dep:dev'
export declare const CLUSTER_DEP_OPTIONAL: 'dep:optional'

export declare function analyzePackageModuleType(pkgJson: PackageJson): PackageModuleType
export declare function guessFileCategory(file: string): FileCategory
export declare function getPackageInstallSize(pkg: PackageNodeRaw): PackageInstallSizeInfo | undefined
export declare function listPackageDependencies(
  options: ListPackageDependenciesOptions,
): Promise<ListPackageDependenciesResult>
