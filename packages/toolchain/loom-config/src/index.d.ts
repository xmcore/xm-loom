export interface LoomConfigInput {
  productKey: string
  framework?: 'qore' | 'solid'
  cssEngine?: 'xm' | 'shadow'
  port?: number
  base?: string
  disableCodeProtection?: boolean
  backendDeps?: string[]
  extraProxy?: Record<string, unknown>
  extraDefine?: Record<string, string>
  injectSplash?: boolean
  daemon?: boolean
}

export interface ResolvedLoomConfig {
  schemaVersion: 1
  engine: 'xm-loom'
  productKey: string
  framework: 'qore' | 'solid'
  cssEngine: 'xm' | 'shadow'
  base: string
  port: number | null
  security: {
    enabled: boolean
    antiDebug: boolean
    sensitiveStrings: boolean
    sourceMap: boolean
  }
  dev: {
    daemon: boolean
    noStore304Immunity: boolean
    backendDeps: string[]
    extraProxy: Record<string, unknown>
    injectSplash: boolean
  }
  define: Record<string, string>
}

export function defineLoomConfig(options: LoomConfigInput): ResolvedLoomConfig
export function createXmLoomConfig(options: LoomConfigInput): ResolvedLoomConfig
export function toLoomBuildArgs(config: ResolvedLoomConfig, targetDir?: string): string[]
export default defineLoomConfig
