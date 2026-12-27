/**
 * @xmcore/loom（公开发布名 @xmcore/loom）编程式 Node 桥接 API
 * 100% 委托纯 Rust 原生二进制 `xm-loom`，零 JS 插件序列化税。
 */
import { spawnSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync } from 'node:fs'
import { createRequire } from 'node:module'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const __dirname = dirname(fileURLToPath(import.meta.url))
const require = createRequire(import.meta.url)

const PLATFORM_PACKAGES = {
  'win32-x64': { pkg: '@xmcore/loom-win32-x64', bin: 'bin/xm-loom.exe' },
  'darwin-arm64': { pkg: '@xmcore/loom-darwin-arm64', bin: 'bin/xm-loom' },
  'darwin-x64': { pkg: '@xmcore/loom-darwin-x64', bin: 'bin/xm-loom' },
  'linux-x64': { pkg: '@xmcore/loom-linux-x64-gnu', bin: 'bin/xm-loom' },
}

export function getPlatformPackageName() {
  const key = `${process.platform}-${process.arch}`
  return PLATFORM_PACKAGES[key]?.pkg || null
}

/**
 * 解析当前机器可用的纯 Rust `xm-loom` 二进制绝对路径
 */
export function resolveLoomBinary(options = {}) {
  const envBin = process.env.XM_LOOM_BIN
  if (envBin && existsSync(envBin)) return resolve(envBin)

  const key = `${process.platform}-${process.arch}`
  const entry = PLATFORM_PACKAGES[key]
  if (entry) {
    try {
      const pkgJson = require.resolve(`${entry.pkg}/package.json`)
      const candidate = join(dirname(pkgJson), entry.bin)
      if (existsSync(candidate)) return candidate
    } catch {}
  }

  const exe = process.platform === 'win32' ? 'xm-loom.exe' : 'xm-loom'
  const cwd = options.cwd || process.cwd()
  let cur = resolve(cwd)
  for (let i = 0; i < 6; i++) {
    const releaseBin = join(cur, 'target', 'release', exe)
    if (existsSync(releaseBin)) return releaseBin
    const parent = dirname(cur)
    if (parent === cur) break
    cur = parent
  }

  if (options.allowMissing) return null
  throw new Error(`未找到天梭原生二进制（平台 ${key}），请安装 ${entry?.pkg || '对应平台包'} 或设置 XM_LOOM_BIN`)
}

function invokeJson(args, options = {}) {
  const bin = resolveLoomBinary(options)
  const res = spawnSync(bin, [...args, '--json'], {
    cwd: options.cwd || process.cwd(),
    env: { ...process.env, ...(options.env || {}) },
    encoding: 'utf8',
    windowsHide: true,
  })
  if (res.status !== 0) {
    throw new Error(`xm-loom ${args[0]} 失败 (${res.status}): ${(res.stderr || res.stdout || '').trim()}`)
  }
  return JSON.parse(res.stdout)
}

export function runLoomBuild(targetDir, options = {}) {
  const args = ['build', resolve(targetDir)]
  if (options.root) args.push('--root', resolve(options.root))
  if (options.productKey) args.push('--product-key', options.productKey)
  if (options.base) args.push('--base', options.base)
  if (options.outDir) args.push('--out', resolve(options.outDir))
  if (options.noObfuscate) args.push('--no-obfuscate')
  if (options.tauri) args.push('--tauri')
  return invokeJson(args, options)
}

export function runLoomCheck(targetDir, options = {}) {
  const args = ['check', resolve(targetDir)]
  if (options.strict) args.push('--strict')
  if (options.patchesOnly) args.push('--patches-only')
  if (options.patchJsonPath) args.push('--patch-json', resolve(options.patchJsonPath))
  return invokeJson(args, options)
}

export function runLoomImpact(query, options = {}) {
  const args = ['impact', query]
  if (options.root) args.push('--root', resolve(options.root))
  return invokeJson(args, options)
}

export function getLoomCasStats(options = {}) {
  const args = ['cas', 'stats']
  if (options.scanVite) args.push('--scan-vite')
  if (options.root) args.push('--root', resolve(options.root))
  return invokeJson(args, options)
}

/**
 * 将随包携带的 AI 编码技能规范同步到目标项目 `.agents/skills/xm-loom/SKILL.md`
 */
export function syncLoomSkills(targetDir = process.cwd()) {
  const pkgRoot = resolve(__dirname, '..')
  const srcSkill = join(pkgRoot, 'SKILL.md')
  if (!existsSync(srcSkill)) {
    throw new Error(`未找到随包技能文档: ${srcSkill}`)
  }
  const destDir = join(resolve(targetDir), '.agents', 'skills', 'xm-loom')
  mkdirSync(destDir, { recursive: true })
  const dest = join(destDir, 'SKILL.md')
  copyFileSync(srcSkill, dest)
  return dest
}
