/**
 * @xmcore/loom-wasm（公开发布名 @xmcore/loom-wasm）
 * 303 KB 纯 Rust 零外部胶水 C-ABI WASM 内核封装（兼容浏览器 WebAssembly 与 Node.js）。
 */

const encoder = new TextEncoder()
const decoder = new TextDecoder()

async function readDefaultWasmBytes(wasmUrl) {
  const url = wasmUrl || new URL('../wasm/xm_loom.wasm', import.meta.url)
  if (typeof url === 'object' && url instanceof URL && url.protocol === 'file:') {
    const fs = await import('node:fs/promises')
    return await fs.readFile(url)
  }
  if (typeof fetch === 'function') {
    const res = await fetch(url)
    if (!res.ok) throw new Error(`加载 xm_loom.wasm 失败: HTTP ${res.status}`)
    return new Uint8Array(await res.arrayBuffer())
  }
  const fs = await import('node:fs/promises')
  return await fs.readFile(url)
}

/**
 * 加载并实例化 303 KB 纯 Rust 天梭 WASM 真机引擎
 * @param {string | URL | ArrayBuffer | Uint8Array} [source]
 */
export async function loadLoomWasm(source) {
  let bytes
  if (source instanceof Uint8Array) {
    bytes = source
  } else if (source instanceof ArrayBuffer) {
    bytes = new Uint8Array(source)
  } else {
    bytes = await readDefaultWasmBytes(source)
  }

  const { instance } = await WebAssembly.instantiate(bytes, {})
  const exports = instance.exports
  const memory = exports.memory

  function weave(code) {
    const t0 = typeof performance !== 'undefined' ? performance.now() : Date.now()
    const encoded = encoder.encode(String(code ?? ''))
    const ptr = exports.xm_alloc(encoded.length)
    try {
      new Uint8Array(memory.buffer, ptr, encoded.length).set(encoded)
      const outLen = exports.loom_weave_utf8(ptr, encoded.length)
      const outPtr = exports.xm_result_ptr()
      const jsonStr = decoder.decode(new Uint8Array(memory.buffer, outPtr, outLen))
      const parsed = JSON.parse(jsonStr)
      const elapsedMs = (typeof performance !== 'undefined' ? performance.now() : Date.now()) - t0
      return { ...parsed, elapsedMs: Number(elapsedMs.toFixed(2)) }
    } finally {
      exports.xm_free(ptr, encoded.length)
    }
  }

  return {
    wasmBytes: bytes.byteLength,
    weave,
  }
}

export default loadLoomWasm
