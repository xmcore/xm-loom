export interface LoomWasmDiagnostic {
  line: number
  col: number
  severity: 'error' | 'warning'
  engine: 'qore' | 'xm-css' | 'loom'
  code: string
  message: string
  fix: string
}

export interface LoomWasmWeaveResult {
  ok: boolean
  errorCount: number
  warningCount: number
  rawBytes: number
  compiledBytes: number
  protectedBytes: number
  cssBytes: number
  cssClasses: number
  stringsProtected: number
  honeypotsPreserved: number
  compileError: string
  compiledJs: string
  protectedJs: string
  css: string
  icons: string[]
  imports: string[]
  diagnostics: LoomWasmDiagnostic[]
  elapsedMs: number
}

export interface LoomWasmEngine {
  wasmBytes: number
  weave(source: string): LoomWasmWeaveResult
}

export function loadLoomWasm(source?: string | URL | ArrayBuffer | Uint8Array): Promise<LoomWasmEngine>
export default loadLoomWasm
