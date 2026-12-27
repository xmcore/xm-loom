#!/usr/bin/env node
/**
 * loom — 天梭（@xmcore/loom）跨平台原生 Rust 二进制调度器
 *
 * 解析优先级：
 *   1. 环境变量 XM_LOOM_BIN 显式指定路径
 *   2. 随 optionalDependencies 安装的平台原生包（@xmcore/loom-<platform>-<arch>）
 *   3. 当前工作区/大仓 target/release/xm-loom(.exe)
 * 内置纯 JS 辅助子命令：`loom sync-skills [targetDir]`
 */
import { spawnSync } from 'node:child_process'
import { existsSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'

const __dirname = dirname(fileURLToPath(import.meta.url))
const distEntry = join(__dirname, '..', 'dist', 'index.mjs')
const srcEntry = join(__dirname, '..', 'src', 'index.mjs')
const { resolveLoomBinary, syncLoomSkills } = await import(
  pathToFileURL(existsSync(distEntry) ? distEntry : srcEntry).href
)

const args = process.argv.slice(2)
const cmd = args[0]

if (cmd === 'sync-skills') {
  const targetDir = args[1] || process.cwd()
  const dest = syncLoomSkills(targetDir)
  console.log(`[loom] 已同步天梭 AI 技能规范至: ${dest}`)
  process.exit(0)
}

if (cmd === 'test') {
  const distRunner = join(__dirname, '..', 'dist', 'test-runner.mjs')
  const srcRunner = join(__dirname, '..', 'src', 'test-runner.mjs')
  const { runLoomTests } = await import(pathToFileURL(existsSync(distRunner) ? distRunner : srcRunner).href)
  const code = runLoomTests(args.slice(1))
  process.exit(code)
}

if (cmd === '--version' || cmd === '-v') {
  const bin = resolveLoomBinary({ allowMissing: true })
  if (bin) {
    const res = spawnSync(bin, ['--version'], { stdio: 'inherit', windowsHide: true })
    process.exit(res.status ?? 0)
  }
  const { createRequire } = await import('node:module')
  const req = createRequire(import.meta.url)
  const pkg = req('../package.json')
  console.log(`@xmcore/loom ${pkg.version} (wrapper)`)
  process.exit(0)
}

const bin = resolveLoomBinary({ allowMissing: true })
if (!bin) {
  console.error(
    '[loom] 未检测到当前平台的原生天梭二进制。\n' +
      '  - 外部工程请确认未传 --no-optional，或安装对应平台包 @xmcore/loom-' +
      `${process.platform}-${process.arch}\n` +
      '  - 大仓源码环境请先运行: cargo build --release -p xm-loom-cli',
  )
  process.exit(1)
}

const res = spawnSync(bin, args, {
  stdio: 'inherit',
  cwd: process.cwd(),
  env: process.env,
  windowsHide: true,
})
process.exit(res.status ?? 1)
