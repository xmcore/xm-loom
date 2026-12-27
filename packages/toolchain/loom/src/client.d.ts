/// <reference lib="dom" />

/**
 * @xmcore/loom/client — 天梭（xm-loom）纯 Rust 前端构建引擎客户端环境类型声明
 * 替代已永久退役的 vite/client，供全生态 @xm/qore + @xm/css 工程零报错通过 tsc 校验。
 */
interface ImportMetaEnv {
  readonly BASE_URL: string
  readonly MODE: string
  readonly DEV: boolean
  readonly PROD: boolean
  readonly SSR: boolean
  readonly [key: string]: string | boolean | undefined
}

interface ImportMeta {
  readonly env: ImportMetaEnv
  readonly url: string
  readonly hot?: {
    accept: (...args: unknown[]) => void
    dispose: (cb: () => void) => void
    invalidate?: () => void
  }
}

declare module 'virtual:xm.css' {}
declare module 'virtual:uno.css' {}

declare module '*.css' {
  const classes: Record<string, string>
  export default classes
}

declare module '*.svg' {
  const src: string
  export default src
}

declare module '*.png' {
  const src: string
  export default src
}

declare module '*.jpg' {
  const src: string
  export default src
}

declare module '*.webp' {
  const src: string
  export default src
}

declare module '*.wasm' {
  const src: string
  export default src
}

declare module '*?raw' {
  const content: string
  export default content
}

declare module '*?url' {
  const src: string
  export default src
}
