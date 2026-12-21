'use strict'

const native = require('../index.js')

const SET_FIELDS = [
  'dependencies',
  'peerDependencies',
  'clusters',
  'dependents',
  'shallowestDependent',
  'flatDependencies',
  'flatDependents',
  'flatClusters',
]

function toSet(value) {
  if (value == null)
    return value
  return value instanceof Set ? value : new Set(value)
}

function revivePackage(node) {
  const revived = { ...node }
  for (const field of SET_FIELDS) {
    if (field in revived)
      revived[field] = toSet(revived[field])
  }
  return revived
}

function reviveResult(result) {
  const packages = new Map()
  for (const node of result.packages)
    packages.set(node.spec, revivePackage(node))
  return {
    ...result,
    packages,
  }
}

function analyzePackageModuleType(pkgJson) {
  return native.analyzePackageModuleType(pkgJson)
}

function guessFileCategory(file) {
  return native.guessFileCategory(file)
}

function getPackageInstallSize(pkg) {
  return native.getPackageInstallSize({
    name: pkg.name,
    version: pkg.version,
    filepath: pkg.filepath,
    workspace: pkg.workspace,
  }) ?? undefined
}

async function listPackageDependencies(options) {
  const result = await native.listPackageDependencies({
    cwd: options.cwd,
    depth: options.depth,
    monorepo: options.monorepo,
    workspace: options.workspace,
  })
  return reviveResult(result)
}

const PackageModuleTypes = Object.freeze(['cjs', 'esm', 'dual', 'faux', 'dts', 'unknown'])
const CLUSTER_DEP_PROD = 'dep:prod'
const CLUSTER_DEP_DEV = 'dep:dev'
const CLUSTER_DEP_OPTIONAL = 'dep:optional'

module.exports = {
  analyzePackageModuleType,
  guessFileCategory,
  getPackageInstallSize,
  listPackageDependencies,
  PackageModuleTypes,
  CLUSTER_DEP_PROD,
  CLUSTER_DEP_DEV,
  CLUSTER_DEP_OPTIONAL,
}
