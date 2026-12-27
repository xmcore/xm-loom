/**
 * 工作区前端共享包与本地后端服务代理注册表模板
 *
 * 在独立项目或自有 Monorepo 中按需扩展 BACKEND_SERVICES 与 DEFAULT_BACKEND_DEPS，
 * 或直接在应用目录 `loom.config.json` 中配置 `extraProxy`。
 */

export const FRONTEND_PACKAGES = [
  'qore',
  'qore-signals',
  'qore-dom',
  'qore-router',
  'qore-core',
  'ui',
] as const

export const LEGACY_ALIASES: Record<string, string> = {}

export const BACKEND_SERVICES: Record<string, { port: number; prefixes: string[] }> = {}

export const DEFAULT_BACKEND_DEPS: string[] = []
