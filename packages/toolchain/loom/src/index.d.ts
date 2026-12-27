export interface LoomBinaryOptions {
  cwd?: string
  allowMissing?: boolean
  env?: Record<string, string | undefined>
}

export interface LoomBuildOptions extends LoomBinaryOptions {
  root?: string
  productKey?: string
  base?: string
  outDir?: string
  noObfuscate?: boolean
  tauri?: boolean
}

export interface LoomBuildReport {
  ok: boolean
  engine: string
  product_key: string
  security_mode: boolean
  elapsed_ms: number
  modules_seen: number
  qore_transformed: number
  css_classes_unique: number
  icons_compiled: number
  strings_protected: number
  dist_files: number
  dist_total_bytes: number
  dist_js_bytes: number
  dist_css_bytes: number
  out_dir: string
  blake3_manifest: string
}

export interface LoomCheckOptions extends LoomBinaryOptions {
  strict?: boolean
  patchesOnly?: boolean
  patchJsonPath?: string
}

export interface LoomDiagnostic {
  severity: 'error' | 'warning'
  code: string
  file: string
  line: number
  col: number
  message: string
  fix: string
}

export interface LoomCheckReport {
  files_checked: number
  virtual_patches: number
  elapsed_ms: number
  error_count: number
  warning_count: number
  diagnostics: LoomDiagnostic[]
}

export interface LoomImpactReport {
  query: string
  elapsed_ms: number
  matched_files: string[]
  affected_products: string[]
}

export interface LoomCasStats {
  root_dir: string
  object_count: number
  snapshot_count: number
  total_bytes: number
  hits: number
  misses: number
  legacy_vite_dirs: number
  legacy_vite_bytes: number
}

export function getPlatformPackageName(): string | null
export function resolveLoomBinary(options?: LoomBinaryOptions): string | null
export function runLoomBuild(targetDir: string, options?: LoomBuildOptions): LoomBuildReport
export function runLoomCheck(targetDir: string, options?: LoomCheckOptions): LoomCheckReport
export function runLoomImpact(query: string, options?: LoomBinaryOptions & { root?: string }): LoomImpactReport
export function getLoomCasStats(options?: LoomBinaryOptions & { root?: string; scanVite?: boolean }): LoomCasStats
export function syncLoomSkills(targetDir?: string): string
