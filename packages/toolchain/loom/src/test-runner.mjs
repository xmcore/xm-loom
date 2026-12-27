/**
 * @xmcore/loom/test — 天梭纯 Rust 编织 + Node 隔离执行单测运行器 (`loom test`)
 */
import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { dirname, join, relative, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { resolveLoomBinary } from './index.mjs'

const __dirname = dirname(fileURLToPath(import.meta.url))
const TEST_FILE_RE = /\.(test|spec)\.(ts|tsx|js|mjs)$/
const SKIP_DIRS = new Set(['node_modules', 'dist', 'target', '.git', '_archived', 'dist-package'])

function findRepoRoot(start) {
  let cur = resolve(start)
  for (let i = 0; i < 8; i++) {
    if (existsSync(join(cur, 'packages', 'frontend')) && existsSync(join(cur, 'Cargo.toml'))) return cur
    const parent = dirname(cur)
    if (parent === cur) break
    cur = parent
  }
  return resolve(start)
}

function findNearestPkgDir(filePath, fallback) {
  let cur = dirname(resolve(filePath))
  for (let i = 0; i < 8; i++) {
    if (existsSync(join(cur, 'package.json'))) return cur
    const parent = dirname(cur)
    if (parent === cur) break
    cur = parent
  }
  return fallback
}

function collectTestFiles(targets) {
  const out = []
  const walk = (dir) => {
    for (const e of readdirSync(dir, { withFileTypes: true })) {
      if (e.isDirectory()) {
        if (!SKIP_DIRS.has(e.name)) walk(join(dir, e.name))
      } else if (e.isFile() && TEST_FILE_RE.test(e.name)) {
        out.push(join(dir, e.name))
      }
    }
  }
  for (const t of targets) {
    const abs = resolve(t)
    if (!existsSync(abs)) continue
    if (statSync(abs).isDirectory()) walk(abs)
    else if (TEST_FILE_RE.test(abs)) out.push(abs)
  }
  return out.sort()
}

export function runLoomTests(rawArgs = []) {
  const started = Date.now()
  const positionals = rawArgs.filter((a) => !a.startsWith('-'))
  const targets = positionals.length > 0 ? positionals : [process.cwd()]
  const files = collectTestFiles(targets)

  if (files.length === 0) {
    console.log('[loom test] 未发现匹配的测试文件 (.test.ts/.tsx/.js)')
    return 0
  }

  const repoRoot = findRepoRoot(files[0])
  const bin = resolveLoomBinary({ cwd: repoRoot })
  const runtimePath = join(__dirname, 'test-runtime.mjs')
  const runtimeUrl = pathToFileURL(runtimePath).href

  // 按所属包分组输出到 `<pkgDir>/node_modules/.loom-test-<pid>`，确保 Node 原生 ESM 100% 命中该包的 node_modules
  const groups = new Map()
  for (const f of files) {
    const pkgDir = findNearestPkgDir(f, repoRoot)
    if (!groups.has(pkgDir)) groups.set(pkgDir, [])
    groups.get(pkgDir).push(f)
  }

  const tmpDirs = []
  let totalFilesPassed = 0
  let totalFilesFailed = 0
  let totalPassed = 0
  let totalFailed = 0
  let totalSkipped = 0

  try {
    for (const [pkgDir, pkgFiles] of groups.entries()) {
      const tmpRoot = join(pkgDir, 'node_modules', `.loom-test-${Date.now()}-${process.pid}`)
      mkdirSync(tmpRoot, { recursive: true })
      tmpDirs.push(tmpRoot)

      const bundleRes = spawnSync(
        bin,
        ['test-bundle', ...pkgFiles, '--root', repoRoot, '--out', tmpRoot, '--runtime', runtimeUrl],
        { cwd: repoRoot, encoding: 'utf8', windowsHide: true, maxBuffer: 64 * 1024 * 1024 },
      )
      if (bundleRes.status !== 0) {
        console.error(`[loom test] 编译测试文件失败:\n${bundleRes.stderr || bundleRes.stdout}`)
        return 1
      }
      const compiledPaths = JSON.parse(bundleRes.stdout.trim())
      const runnerEntry = join(tmpRoot, '_exec.mjs')
      writeFileSync(
        runnerEntry,
        `
import { pathToFileURL } from 'node:url'
import { runRegisteredSuites, setCurrentTestFile } from ${JSON.stringify(runtimeUrl)}
const target = process.argv[2]
const srcFile = process.argv[3]
setCurrentTestFile(srcFile)
await import(pathToFileURL(target).href)
const rep = await runRegisteredSuites()
console.log('__LOOM_TEST_JSON__' + JSON.stringify(rep))
if (rep.failed > 0) process.exit(1)
`,
        'utf8',
      )

      for (let i = 0; i < pkgFiles.length; i++) {
        const srcFile = pkgFiles[i]
        const mjsFile = compiledPaths[i]
        const rel = relative(process.cwd(), srcFile).replace(/\\/g, '/')
        const run = spawnSync(process.execPath, [runnerEntry, mjsFile, srcFile], {
          cwd: dirname(srcFile),
          encoding: 'utf8',
          windowsHide: true,
          env: { ...process.env, NODE_ENV: 'test' },
        })
        const markerLine = (run.stdout || '')
          .split(/\r?\n/)
          .find((l) => l.startsWith('__LOOM_TEST_JSON__'))

        if (markerLine) {
          const rep = JSON.parse(markerLine.slice('__LOOM_TEST_JSON__'.length))
          totalPassed += rep.passed
          totalFailed += rep.failed
          totalSkipped += rep.skipped
          if (rep.failed === 0 && run.status === 0) {
            totalFilesPassed++
            console.log(`  PASS  ${rel} (${rep.passed} passed${rep.skipped ? `, ${rep.skipped} skipped` : ''})`)
          } else {
            totalFilesFailed++
            console.error(`  FAIL  ${rel} (${rep.failed} failed / ${rep.passed} passed)`)
            for (const f of rep.failures) {
              console.error(`        - ${f.title}: ${f.message}`)
            }
          }
        } else {
          totalFilesFailed++
          totalFailed++
          console.error(`  FAIL  ${rel} (执行异常 exit=${run.status})`)
          if (run.stderr) console.error(run.stderr.trim().slice(0, 500))
        }
      }
    }

    const elapsed = Date.now() - started
    console.log(
      `\n[loom test] 文件 ${totalFilesPassed}/${files.length} 通过 | 用例 ${totalPassed} passed, ${totalFailed} failed, ${totalSkipped} skipped | 耗时 ${elapsed} ms`,
    )
    return totalFilesFailed > 0 || totalFailed > 0 ? 1 : 0
  } finally {
    for (const d of tmpDirs) rmSync(d, { recursive: true, force: true })
  }
}
