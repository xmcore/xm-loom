/**
 * @xmcore/loom/test — 零第三方依赖测试套件注册与执行运行时
 */
export { expect } from './test-expect.mjs'
export { vi } from './test-vi.mjs'

globalThis.__LOOM_MOCK_REG__ = globalThis.__LOOM_MOCK_REG__ || {}
globalThis.__LOOM_MOCK_HYDRATE__ = globalThis.__LOOM_MOCK_HYDRATE__ || {}
globalThis.__LOOM_REGISTER_MOCK__ = async (key, factory, importOriginal) => {
  const mod = typeof factory === 'function' ? await factory(importOriginal) : (factory ?? {})
  globalThis.__LOOM_MOCK_REG__[key] = mod
  const hydrate = globalThis.__LOOM_MOCK_HYDRATE__[key]
  if (typeof hydrate === 'function') hydrate(mod)
  return mod
}

function makeSuite(name) {
  return {
    name,
    tests: [],
    suites: [],
    beforeAll: [],
    afterAll: [],
    beforeEach: [],
    afterEach: [],
  }
}

const rootSuite = makeSuite('(root)')
let currentSuite = rootSuite

export function setCurrentTestFile(filePath) {
  globalThis.__LOOM_TEST_FILE__ = filePath
}

export function describe(name, fn) {
  const child = makeSuite(String(name))
  currentSuite.suites.push(child)
  const prev = currentSuite
  currentSuite = child
  try {
    fn()
  } finally {
    currentSuite = prev
  }
}
describe.skip = () => {}
describe.only = (name, fn) => describe(name, fn)
describe.each = (cases) => (name, fn) => {
  for (const row of cases) {
    const args = Array.isArray(row) ? row : [row]
    describe(String(name), () => fn(...args))
  }
}

export function it(name, fn, timeout) {
  currentSuite.tests.push({ name: String(name), fn, skip: false, timeout })
}
it.skip = (name, fn) => {
  currentSuite.tests.push({ name: String(name), fn, skip: true })
}
it.only = (name, fn, timeout) => it(name, fn, timeout)
it.each = (cases) => (name, fn) => {
  for (const row of cases) {
    const args = Array.isArray(row) ? row : [row]
    it(String(name), () => fn(...args))
  }
}

export const test = it

export function beforeAll(fn) { currentSuite.beforeAll.push(fn) }
export function afterAll(fn) { currentSuite.afterAll.push(fn) }
export function beforeEach(fn) { currentSuite.beforeEach.push(fn) }
export function afterEach(fn) { currentSuite.afterEach.push(fn) }

async function runSuite(suite, prefix, beforeEachChain, afterEachChain, report) {
  const fullPrefix = suite.name === '(root)' ? prefix : prefix ? `${prefix} > ${suite.name}` : suite.name
  const nextBeforeEach = [...beforeEachChain, ...suite.beforeEach]
  const nextAfterEach = [...suite.afterEach, ...afterEachChain]

  for (const hook of suite.beforeAll) await hook()

  for (const t of suite.tests) {
    const title = fullPrefix ? `${fullPrefix} > ${t.name}` : t.name
    if (t.skip || typeof t.fn !== 'function') {
      report.skipped++
      continue
    }
    try {
      globalThis.__LOOM_TEST_TITLE__ = title
      globalThis.__LOOM_SNAP_SEQ__ = 0
      for (const h of nextBeforeEach) await h()
      await t.fn()
      for (const h of nextAfterEach) await h()
      report.passed++
    } catch (err) {
      for (const h of nextAfterEach) {
        try { await h() } catch {}
      }
      report.failed++
      report.failures.push({
        title,
        message: err?.message || String(err),
        stack: err?.stack || '',
      })
    }
  }

  for (const child of suite.suites) {
    await runSuite(child, fullPrefix, nextBeforeEach, nextAfterEach, report)
  }

  for (const hook of suite.afterAll) await hook()
}

export async function runRegisteredSuites() {
  const report = { passed: 0, failed: 0, skipped: 0, failures: [] }
  await runSuite(rootSuite, '', [], [], report)
  return report
}
