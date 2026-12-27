/**
 * @xmcore/loom-config（公开发布名 @xmcore/loom-config）
 * 声明式天梭配置工厂，100% 向上兼容 createXmViteConfig 核心选项契约。
 */

/**
 * 定义标准化天梭构建与开发配置
 * @param {import('./index.d.ts').LoomConfigInput} options
 */
export function defineLoomConfig(options) {
  if (!options || typeof options.productKey !== 'string' || !options.productKey.trim()) {
    throw new Error('[@xmcore/loom-config] 必须提供非空的 productKey')
  }
  const productKey = options.productKey.trim()
  const base = normalizeBase(options.base)
  return {
    schemaVersion: 1,
    engine: 'xm-loom',
    productKey,
    framework: options.framework || 'qore',
    cssEngine: options.cssEngine || 'xm',
    base,
    port: typeof options.port === 'number' ? options.port : null,
    security: {
      enabled: options.disableCodeProtection !== true,
      antiDebug: options.disableCodeProtection !== true,
      sensitiveStrings: options.disableCodeProtection !== true,
      sourceMap: false,
    },
    dev: {
      daemon: options.daemon !== false,
      noStore304Immunity: true,
      backendDeps: Array.isArray(options.backendDeps) ? [...options.backendDeps] : [],
      extraProxy: options.extraProxy ? { ...options.extraProxy } : {},
      injectSplash: options.injectSplash !== false,
    },
    define: options.extraDefine ? { ...options.extraDefine } : {},
  }
}

/**
 * 向上兼容旧版 `createXmViteConfig` 参数形态的零改码适配入口
 * @param {import('./index.d.ts').LoomConfigInput} options
 */
export function createXmLoomConfig(options) {
  return defineLoomConfig(options)
}

/**
 * 将规范化天梭配置转换为 `xm-loom build` CLI 参数数组
 * @param {ReturnType<typeof defineLoomConfig>} config
 * @param {string} targetDir
 */
export function toLoomBuildArgs(config, targetDir = '.') {
  const args = ['build', targetDir, '--product-key', config.productKey, '--base', config.base]
  if (!config.security.enabled) {
    args.push('--no-obfuscate')
  }
  return args
}

function normalizeBase(base) {
  if (!base || typeof base !== 'string') return '/'
  const trimmed = base.trim()
  if (!trimmed || trimmed === '/') return '/'
  return trimmed.endsWith('/') ? trimmed : `${trimmed}/`
}

export default defineLoomConfig
