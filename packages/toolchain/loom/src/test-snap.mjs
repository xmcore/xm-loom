/**
 * @xmcore/loom/test — Vitest Snapshot v1 兼容快照格式化与校验器
 */
import { existsSync, readFileSync } from 'node:fs'
import { basename, dirname, join } from 'node:path'
import { runInNewContext } from 'node:vm'

const snapCache = new Map()

function formatSnapValue(val, indent = '') {
  if (val === null) return 'null'
  if (val === undefined) return 'undefined'
  if (typeof val === 'string') return JSON.stringify(val)
  if (typeof val === 'number' || typeof val === 'boolean') return String(val)
  if (Array.isArray(val)) {
    if (val.length === 0) return '[]'
    const inner = val.map((v) => `${indent}  ${formatSnapValue(v, indent + '  ')},`).join('\n')
    return `[\n${inner}\n${indent}]`
  }
  if (typeof val === 'object') {
    const keys = Object.keys(val).sort()
    if (keys.length === 0) return '{}'
    const inner = keys
      .map((k) => `${indent}  ${JSON.stringify(k)}: ${formatSnapValue(val[k], indent + '  ')},`)
      .join('\n')
    return `{\n${inner}\n${indent}}`
  }
  return String(val)
}

function loadSnapFile(testFile) {
  if (snapCache.has(testFile)) return snapCache.get(testFile)
  const snapPath = join(dirname(testFile), '__snapshots__', `${basename(testFile)}.snap`)
  if (!existsSync(snapPath)) {
    snapCache.set(testFile, null)
    return null
  }
  const exportsObj = {}
  const src = readFileSync(snapPath, 'utf8')
  runInNewContext(src, { exports: exportsObj })
  snapCache.set(testFile, exportsObj)
  return exportsObj
}

export function matchSnapshot(received) {
  const testFile = globalThis.__LOOM_TEST_FILE__
  const title = globalThis.__LOOM_TEST_TITLE__ || ''
  globalThis.__LOOM_SNAP_SEQ__ = (globalThis.__LOOM_SNAP_SEQ__ || 0) + 1
  const key = `${title} ${globalThis.__LOOM_SNAP_SEQ__}`
  const actual = `\n${formatSnapValue(received)}\n`

  if (!testFile) return { ok: true }
  const snaps = loadSnapFile(testFile)
  if (!snaps || !(key in snaps)) {
    return { ok: false, message: `未找到快照项: ${key}` }
  }
  const expected = String(snaps[key]).replace(/\r\n/g, '\n')
  if (actual.trim() !== expected.trim()) {
    return { ok: false, message: `快照不匹配 (${key}):\n期望:\n${expected.trim()}\n实际:\n${actual.trim()}` }
  }
  return { ok: true }
}
