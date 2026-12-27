/**
 * @xmcore/loom/test — 零第三方依赖 Vitest 兼容断言引擎 (`expect`)
 */
import { matchSnapshot } from './test-snap.mjs'
import { isDeepStrictEqual } from 'node:util'

const ASYM_TAG = Symbol('loom.asymmetric')

function isAsymmetric(v) {
  return Boolean(v && typeof v === 'object' && v[ASYM_TAG])
}

export function smartEqual(actual, expected, strict = false) {
  if (isAsymmetric(expected)) return expected.match(actual)
  if (Object.is(actual, expected)) return true
  if (isDeepStrictEqual(actual, expected)) return true
  if (!actual || !expected || typeof actual !== 'object' || typeof expected !== 'object') return false
  if (Array.isArray(actual) !== Array.isArray(expected)) return false
  if (Array.isArray(actual)) {
    if (actual.length !== expected.length) return false
    return actual.every((item, idx) => smartEqual(item, expected[idx], strict))
  }
  const ak = strict ? Object.keys(actual) : Object.keys(actual).filter((k) => actual[k] !== undefined)
  const ek = strict ? Object.keys(expected) : Object.keys(expected).filter((k) => expected[k] !== undefined)
  if (ak.length !== ek.length) return false
  return ek.every((k) => Object.prototype.hasOwnProperty.call(actual, k) && smartEqual(actual[k], expected[k], strict))
}

function matchSubset(actual, subset) {
  if (isAsymmetric(subset)) return subset.match(actual)
  if (Object.is(actual, subset)) return true
  if (!actual || !subset || typeof actual !== 'object' || typeof subset !== 'object') return false
  if (Array.isArray(subset)) {
    if (!Array.isArray(actual) || actual.length !== subset.length) return false
    return subset.every((v, i) => matchSubset(actual[i], v))
  }
  return Object.entries(subset).every(([k, v]) => matchSubset(actual[k], v))
}

function fmt(v) {
  try {
    if (typeof v === 'string') return JSON.stringify(v)
    if (typeof v === 'function') return `[Function ${v.name || 'anonymous'}]`
    return JSON.stringify(v) ?? String(v)
  } catch {
    return String(v)
  }
}

function makeMatchers(received, inverted = false) {
  const check = (pass, msg) => {
    const ok = inverted ? !pass : pass
    if (!ok) {
      const err = new Error(inverted ? `期望不满足: ${msg}` : msg)
      err.name = 'AssertionError'
      throw err
    }
  }

  const m = {
    toBe(expected) {
      check(Object.is(received, expected), `期望 ${fmt(received)} === ${fmt(expected)}`)
    },
    toEqual(expected) {
      check(smartEqual(received, expected, false), `期望 ${fmt(received)} 等于 ${fmt(expected)}`)
    },
    toStrictEqual(expected) {
      check(smartEqual(received, expected, true), `期望 ${fmt(received)} 严格等于 ${fmt(expected)}`)
    },
    toMatchObject(subset) {
      check(matchSubset(received, subset), `期望 ${fmt(received)} 匹配子对象 ${fmt(subset)}`)
    },
    toBeTruthy() {
      check(Boolean(received), `期望 ${fmt(received)} 为真值`)
    },
    toBeFalsy() {
      check(!received, `期望 ${fmt(received)} 为假值`)
    },
    toBeNull() {
      check(received === null, `期望 ${fmt(received)} 为 null`)
    },
    toBeUndefined() {
      check(received === undefined, `期望 ${fmt(received)} 为 undefined`)
    },
    toBeDefined() {
      check(received !== undefined, `期望值已定义 (非 undefined)`)
    },
    toBeNaN() {
      check(Number.isNaN(received), `期望 ${fmt(received)} 为 NaN`)
    },
    toBeGreaterThan(n) {
      check(received > n, `期望 ${received} > ${n}`)
    },
    toBeGreaterThanOrEqual(n) {
      check(received >= n, `期望 ${received} >= ${n}`)
    },
    toBeLessThan(n) {
      check(received < n, `期望 ${received} < ${n}`)
    },
    toBeLessThanOrEqual(n) {
      check(received <= n, `期望 ${received} <= ${n}`)
    },
    toBeCloseTo(n, digits = 2) {
      const diff = Math.abs(received - n)
      check(diff < Math.pow(10, -digits) / 2, `期望 ${received} 接近 ${n} (精度 ${digits})`)
    },
    toHaveLength(len) {
      const actual = received?.length ?? received?.size
      check(actual === len, `期望长度 ${len}，实际 ${actual}`)
    },
    toContain(item) {
      let ok = false
      if (typeof received === 'string') ok = received.includes(String(item))
      else if (Array.isArray(received)) ok = received.includes(item)
      else if (received instanceof Set) ok = received.has(item)
      check(ok, `期望 ${fmt(received)} 包含 ${fmt(item)}`)
    },
    toContainEqual(item) {
      const arr = Array.isArray(received) ? received : Array.from(received || [])
      check(arr.some((x) => smartEqual(x, item)), `期望集合包含等于 ${fmt(item)} 的元素`)
    },
    toMatch(pattern) {
      const str = String(received ?? '')
      const ok = pattern instanceof RegExp ? pattern.test(str) : str.includes(String(pattern))
      check(ok, `期望 ${fmt(str)} 匹配 ${String(pattern)}`)
    },
    toBeInstanceOf(ctor) {
      check(received instanceof ctor, `期望是 ${ctor?.name || ctor} 的实例`)
    },
    toHaveProperty(keyPath, val) {
      const keys = Array.isArray(keyPath) ? keyPath : String(keyPath).split('.')
      let cur = received
      let found = true
      for (const k of keys) {
        if (cur != null && Object.prototype.hasOwnProperty.call(cur, k)) cur = cur[k]
        else if (cur != null && k in Object(cur)) cur = cur[k]
        else { found = false; break }
      }
      if (arguments.length >= 2) {
        check(found && smartEqual(cur, val), `期望属性 ${keyPath} 等于 ${fmt(val)}，实际 ${fmt(cur)}`)
      } else {
        check(found, `期望对象包含属性 ${keyPath}`)
      }
    },
    toThrow(expected) {
      let thrown = false
      let err
      try {
        received()
      } catch (e) {
        thrown = true
        err = e
      }
      if (!thrown) {
        check(false, '期望函数抛出异常，但未抛出')
        return
      }
      if (expected === undefined) {
        check(true, '函数抛出了异常')
        return
      }
      const msg = err?.message ?? String(err)
      const ok = expected instanceof RegExp
        ? expected.test(msg)
        : typeof expected === 'string'
          ? msg.includes(expected)
          : typeof expected === 'function'
            ? err instanceof expected
            : smartEqual(err, expected)
      check(ok, `抛出的异常 ${fmt(msg)} 未匹配预期 ${String(expected)}`)
    },
    toHaveBeenCalled() {
      const calls = received?.mock?.calls || []
      check(calls.length > 0, `期望 mock 函数至少被调用 1 次，实际 0 次`)
    },
    toHaveBeenCalledTimes(n) {
      const calls = received?.mock?.calls || []
      check(calls.length === n, `期望 mock 函数被调用 ${n} 次，实际 ${calls.length} 次`)
    },
    toHaveBeenCalledWith(...args) {
      const calls = received?.mock?.calls || []
      check(calls.some((c) => smartEqual(c, args)), `期望以 ${fmt(args)} 调用，实际调用: ${fmt(calls)}`)
    },
    toHaveBeenLastCalledWith(...args) {
      const calls = received?.mock?.calls || []
      const last = calls[calls.length - 1]
      check(calls.length > 0 && smartEqual(last, args), `期望末次以 ${fmt(args)} 调用，实际 ${fmt(last)}`)
    },
    toHaveBeenNthCalledWith(nth, ...args) {
      const calls = received?.mock?.calls || []
      const target = calls[nth - 1]
      check(smartEqual(target, args), `期望第 ${nth} 次以 ${fmt(args)} 调用，实际 ${fmt(target)}`)
    },
    toBeTypeOf(t) {
      check(typeof received === t, `期望 typeof 为 ${t}，实际 ${typeof received}`)
    },
    toMatchSnapshot() {
      const r = matchSnapshot(received)
      check(r.ok, r.message || '快照不匹配')
    },
  }

  Object.defineProperty(m, 'not', {
    get() {
      return makeMatchers(received, !inverted)
    },
  })

  const makeAsyncProxy = (expectReject) =>
    new Proxy(
      {},
      {
        get(_t, prop) {
          if (prop === 'not') return makeAsyncProxyWithInvert(expectReject, true)
          return async (...args) => {
            if (expectReject) {
              try {
                const v = await received
                throw new Error(`期望 Promise reject，但 resolved 为 ${fmt(v)}`)
              } catch (err) {
                if (prop === 'toThrow') return makeMatchers(() => { throw err }, false).toThrow(...args)
                return makeMatchers(err, false)[prop](...args)
              }
            } else {
              const v = await received
              return makeMatchers(v, false)[prop](...args)
            }
          }
        },
      },
    )

  const makeAsyncProxyWithInvert = (expectReject, inv) =>
    new Proxy(
      {},
      {
        get(_t, prop) {
          return async (...args) => {
            if (expectReject) {
              try {
                await received
                if (inv) return
                throw new Error('期望 Promise reject')
              } catch (err) {
                return makeMatchers(err, inv)[prop](...args)
              }
            } else {
              const v = await received
              return makeMatchers(v, inv)[prop](...args)
            }
          }
        },
      },
    )

  Object.defineProperty(m, 'resolves', { get: () => makeAsyncProxy(false) })
  Object.defineProperty(m, 'rejects', { get: () => makeAsyncProxy(true) })
  return m
}

export function expect(received) {
  return makeMatchers(received, false)
}

expect.anything = () => ({ [ASYM_TAG]: true, match: (v) => v !== null && v !== undefined })
expect.any = (ctor) => ({
  [ASYM_TAG]: true,
  match: (v) => {
    if (ctor === String) return typeof v === 'string' || v instanceof String
    if (ctor === Number) return typeof v === 'number' || v instanceof Number
    if (ctor === Boolean) return typeof v === 'boolean' || v instanceof Boolean
    if (ctor === Function) return typeof v === 'function'
    if (ctor === Object) return v !== null && typeof v === 'object'
    if (ctor === Array) return Array.isArray(v)
    return v instanceof ctor
  },
})
expect.stringContaining = (sub) => ({ [ASYM_TAG]: true, match: (v) => typeof v === 'string' && v.includes(sub) })
expect.stringMatching = (re) => ({ [ASYM_TAG]: true, match: (v) => typeof v === 'string' && (re instanceof RegExp ? re.test(v) : v.includes(re)) })
expect.objectContaining = (subset) => ({ [ASYM_TAG]: true, match: (v) => matchSubset(v, subset) })
expect.arrayContaining = (arr) => ({
  [ASYM_TAG]: true,
  match: (v) => Array.isArray(v) && arr.every((e) => v.some((x) => smartEqual(x, e))),
})
