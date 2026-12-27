/**
 * @xmcore/loom/test — 零第三方依赖 Vitest 兼容模拟与虚拟时钟引擎 (`vi`)
 */

const activeMocks = new Set()
const activeSpies = new Set()
const stubbedGlobals = new Map()
const stubbedEnvs = new Map()

let fakeTimersActive = false
let fakeNow = Date.now()
let nextTimerId = 1
const fakeTimers = new Map()

const RealDate = globalThis.Date
const realSetTimeout = globalThis.setTimeout
const realClearTimeout = globalThis.clearTimeout
const realSetInterval = globalThis.setInterval
const realClearInterval = globalThis.clearInterval
const realPerfNow = globalThis.performance?.now?.bind(globalThis.performance)

function createMockFn(defaultImpl) {
  let impl = typeof defaultImpl === 'function' ? defaultImpl : undefined
  const onceQueue = []

  const mockState = {
    calls: [],
    results: [],
    instances: [],
    lastCall: undefined,
  }

  function fn(...args) {
    mockState.calls.push(args)
    mockState.lastCall = args
    mockState.instances.push(this)
    const active = onceQueue.length > 0 ? onceQueue.shift() : impl
    try {
      const value = active ? active.apply(this, args) : undefined
      mockState.results.push({ type: 'return', value })
      return value
    } catch (err) {
      mockState.results.push({ type: 'throw', value: err })
      throw err
    }
  }

  fn.mock = mockState
  fn.getMockImplementation = () => impl
  fn.mockImplementation = (next) => { impl = next; return fn }
  fn.mockImplementationOnce = (next) => { onceQueue.push(next); return fn }
  fn.mockReturnValue = (val) => { impl = () => val; return fn }
  fn.mockReturnValueOnce = (val) => { onceQueue.push(() => val); return fn }
  fn.mockResolvedValue = (val) => { impl = () => Promise.resolve(val); return fn }
  fn.mockResolvedValueOnce = (val) => { onceQueue.push(() => Promise.resolve(val)); return fn }
  fn.mockRejectedValue = (err) => { impl = () => Promise.reject(err); return fn }
  fn.mockRejectedValueOnce = (err) => { onceQueue.push(() => Promise.reject(err)); return fn }
  fn.mockClear = () => {
    mockState.calls.length = 0
    mockState.results.length = 0
    mockState.instances.length = 0
    mockState.lastCall = undefined
    return fn
  }
  fn.mockReset = () => {
    fn.mockClear()
    impl = undefined
    onceQueue.length = 0
    return fn
  }
  fn.mockRestore = () => {
    fn.mockReset()
    if (fn._restore) fn._restore()
    return fn
  }

  activeMocks.add(fn)
  return fn
}

function spyOn(obj, prop, accessType) {
  if (!obj || (typeof obj !== 'object' && typeof obj !== 'function')) {
    throw new Error(`vi.spyOn 目标无效: ${String(prop)}`)
  }
  const hadOwn = Object.prototype.hasOwnProperty.call(obj, prop)
  const origDesc = Object.getOwnPropertyDescriptor(obj, prop)
  const origVal = accessType === 'get' ? origDesc?.get : accessType === 'set' ? origDesc?.set : obj[prop]
  const spy = createMockFn(typeof origVal === 'function' ? origVal : undefined)

  if (accessType === 'get' || accessType === 'set') {
    Object.defineProperty(obj, prop, {
      configurable: true,
      enumerable: origDesc?.enumerable ?? true,
      get: accessType === 'get' ? spy : origDesc?.get,
      set: accessType === 'set' ? spy : origDesc?.set,
    })
  } else {
    try {
      obj[prop] = spy
    } catch {
      Object.defineProperty(obj, prop, { value: spy, writable: true, configurable: true })
    }
  }

  spy._restore = () => {
    if (hadOwn && origDesc) {
      Object.defineProperty(obj, prop, origDesc)
    } else {
      delete obj[prop]
    }
    activeSpies.delete(spy)
  }
  activeSpies.add(spy)
  return spy
}

function installFakeDate() {
  class FakeDate extends RealDate {
    constructor(...args) {
      if (args.length === 0) super(fakeNow)
      else super(...args)
    }
    static now() {
      return fakeNow
    }
  }
  globalThis.Date = FakeDate
}

function useFakeTimers(opts = {}) {
  if (fakeTimersActive) return vi
  fakeTimersActive = true
  fakeNow = opts?.now instanceof RealDate ? opts.now.getTime() : typeof opts?.now === 'number' ? opts.now : RealDate.now()
  fakeTimers.clear()
  installFakeDate()

  globalThis.setTimeout = (cb, delay = 0, ...args) => {
    const id = nextTimerId++
    const d = Math.max(0, Number(delay) || 0)
    fakeTimers.set(id, { id, cb, args, due: fakeNow + d, interval: null })
    return id
  }
  globalThis.clearTimeout = (id) => {
    fakeTimers.delete(id)
  }
  globalThis.setInterval = (cb, delay = 0, ...args) => {
    const id = nextTimerId++
    const d = Math.max(1, Number(delay) || 1)
    fakeTimers.set(id, { id, cb, args, due: fakeNow + d, interval: d })
    return id
  }
  globalThis.clearInterval = (id) => {
    fakeTimers.delete(id)
  }
  if (globalThis.performance) {
    try {
      Object.defineProperty(globalThis.performance, 'now', { value: () => fakeNow, configurable: true, writable: true })
    } catch {}
  }
  return vi
}

function useRealTimers() {
  if (!fakeTimersActive) return vi
  fakeTimersActive = false
  fakeTimers.clear()
  globalThis.Date = RealDate
  globalThis.setTimeout = realSetTimeout
  globalThis.clearTimeout = realClearTimeout
  globalThis.setInterval = realSetInterval
  globalThis.clearInterval = realClearInterval
  if (globalThis.performance && realPerfNow) {
    try {
      Object.defineProperty(globalThis.performance, 'now', { value: realPerfNow, configurable: true, writable: true })
    } catch {}
  }
  return vi
}

function advanceTimersByTime(ms) {
  const target = fakeNow + Math.max(0, Number(ms) || 0)
  let guard = 0
  while (guard++ < 10000) {
    let next = null
    for (const t of fakeTimers.values()) {
      if (t.due <= target && (!next || t.due < next.due)) next = t
    }
    if (!next) break
    fakeNow = next.due
    if (next.interval !== null) {
      next.due += next.interval
    } else {
      fakeTimers.delete(next.id)
    }
    if (typeof next.cb === 'function') next.cb(...next.args)
  }
  fakeNow = target
  return vi
}

async function advanceTimersByTimeAsync(ms) {
  const target = fakeNow + Math.max(0, Number(ms) || 0)
  let guard = 0
  while (guard++ < 10000) {
    await Promise.resolve()
    let next = null
    for (const t of fakeTimers.values()) {
      if (t.due <= target && (!next || t.due < next.due)) next = t
    }
    if (!next) break
    fakeNow = next.due
    if (next.interval !== null) next.due += next.interval
    else fakeTimers.delete(next.id)
    if (typeof next.cb === 'function') await next.cb(...next.args)
    await Promise.resolve()
  }
  fakeNow = target
  await Promise.resolve()
  return vi
}

export const vi = {
  fn: createMockFn,
  spyOn,
  useFakeTimers,
  useRealTimers,
  setSystemTime(t) {
    fakeNow = t instanceof RealDate ? t.getTime() : new RealDate(t).getTime()
    return vi
  },
  advanceTimersByTime,
  advanceTimersByTimeAsync,
  runAllTimers() {
    let maxDue = fakeNow
    for (const t of fakeTimers.values()) {
      if (t.interval === null && t.due > maxDue) maxDue = t.due
    }
    return advanceTimersByTime(maxDue - fakeNow)
  },
  async runAllTimersAsync() {
    let maxDue = fakeNow
    for (const t of fakeTimers.values()) {
      if (t.interval === null && t.due > maxDue) maxDue = t.due
    }
    return advanceTimersByTimeAsync(maxDue - fakeNow)
  },
  stubGlobal(name, value) {
    if (!stubbedGlobals.has(name)) {
      stubbedGlobals.set(name, {
        existed: Object.prototype.hasOwnProperty.call(globalThis, name),
        desc: Object.getOwnPropertyDescriptor(globalThis, name),
      })
    }
    Object.defineProperty(globalThis, name, { value, writable: true, configurable: true })
    return vi
  },
  unstubAllGlobals() {
    for (const [name, rec] of stubbedGlobals.entries()) {
      if (rec.existed && rec.desc) Object.defineProperty(globalThis, name, rec.desc)
      else delete globalThis[name]
    }
    stubbedGlobals.clear()
    return vi
  },
  stubEnv(name, value) {
    if (!stubbedEnvs.has(name)) stubbedEnvs.set(name, process.env[name])
    if (value === undefined) delete process.env[name]
    else process.env[name] = String(value)
    return vi
  },
  unstubAllEnvs() {
    for (const [k, v] of stubbedEnvs.entries()) {
      if (v === undefined) delete process.env[k]
      else process.env[k] = v
    }
    stubbedEnvs.clear()
    return vi
  },
  clearAllMocks() {
    for (const m of activeMocks) m.mockClear()
    return vi
  },
  resetAllMocks() {
    for (const m of activeMocks) m.mockReset()
    return vi
  },
  restoreAllMocks() {
    for (const s of [...activeSpies]) s.mockRestore()
    for (const m of activeMocks) m.mockClear()
    return vi
  },
  resetModules() { return vi },
  mock() { return vi },
  doMock() { return vi },
  unmock() { return vi },
  mocked(fn) { return fn },
  hoisted(fn) { return typeof fn === 'function' ? fn() : fn },
}
