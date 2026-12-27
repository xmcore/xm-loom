/**
 * Tauri Mock Module — 非桌面端（纯 Web）构建时的编译期安全占位垫片
 *
 * 在纯浏览器环境下安全降级 `@tauri-apps/*` 动态导入；
 * 运行在真实 Tauri WebView 中时自动透传至 `window.__TAURI_INTERNALS__`。
 */

const noop = () => {}
const asyncNoop = async () => {}
const noopUnlisten = async () => noop

type RawTauriInternals = {
  invoke?: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>
  convertFileSrc?: (filePath: string, protocol?: string) => string
  metadata?: { currentWindow?: { label?: string } }
}

function getLiveInternals(): RawTauriInternals | null {
  if (typeof window === 'undefined') return null
  const internals = (window as unknown as { __TAURI_INTERNALS__?: RawTauriInternals }).__TAURI_INTERNALS__
  return typeof internals?.invoke === 'function' ? internals : null
}

function getCurrentLabel(): string {
  return getLiveInternals()?.metadata?.currentWindow?.label || 'main'
}

async function invokeWinCmd<T = void>(
  cmd: string,
  extra?: Record<string, unknown>,
  fallback?: T,
): Promise<T> {
  const internals = getLiveInternals()
  if (!internals?.invoke) return fallback as T
  return (await internals.invoke(`plugin:window|${cmd}`, {
    label: getCurrentLabel(),
    ...(extra || {}),
  })) as T
}

const mockWindow = {
  get label() {
    return getCurrentLabel()
  },
  toggleMaximize: async () => {
    const internals = getLiveInternals()
    if (internals?.invoke) await internals.invoke('plugin:window|toggle_maximize', { label: getCurrentLabel() })
  },
  maximize: () => invokeWinCmd('maximize'),
  unmaximize: () => invokeWinCmd('unmaximize'),
  startDragging: async () => {
    const internals = getLiveInternals()
    if (internals?.invoke) await internals.invoke('plugin:window|start_dragging')
  },
  startResizeDragging: (direction: string) => invokeWinCmd('start_resize_dragging', { value: direction }),
  close: () => invokeWinCmd('close'),
  minimize: () => invokeWinCmd('minimize'),
  unminimize: () => invokeWinCmd('unminimize'),
  hide: () => invokeWinCmd('hide'),
  show: () => invokeWinCmd('show'),
  setFocus: () => invokeWinCmd('set_focus'),
  setFullscreen: (fullscreen: boolean) => invokeWinCmd('set_fullscreen', { value: Boolean(fullscreen) }),
  setAlwaysOnTop: (alwaysOnTop: boolean) => invokeWinCmd('set_always_on_top', { value: Boolean(alwaysOnTop) }),
  setMaximizable: (maximizable: boolean) => invokeWinCmd('set_maximizable', { value: Boolean(maximizable) }),
  setResizable: (resizable: boolean) => invokeWinCmd('set_resizable', { value: Boolean(resizable) }),
  isMaximized: () => invokeWinCmd<boolean>('is_maximized', undefined, false),
  isMinimized: () => invokeWinCmd<boolean>('is_minimized', undefined, false),
  isFullscreen: () => invokeWinCmd<boolean>('is_fullscreen', undefined, false),
  isAlwaysOnTop: () => invokeWinCmd<boolean>('is_always_on_top', undefined, false),
  isVisible: () => invokeWinCmd<boolean>('is_visible', undefined, true),
  outerPosition: () => invokeWinCmd('outer_position', undefined, { x: 0, y: 0 }),
  outerSize: () => invokeWinCmd('outer_size', undefined, { width: 1200, height: 800 }),
  scaleFactor: () => invokeWinCmd<number>('scale_factor', undefined, 1),
  setTitle: (title: string) => invokeWinCmd('set_title', { value: title }),
  setSize: (size: unknown) => invokeWinCmd('set_size', { value: size }),
  setPosition: (position: unknown) => invokeWinCmd('set_position', { value: position }),
  center: () => invokeWinCmd('center'),
  onCloseRequested: noopUnlisten,
  onResized: noopUnlisten,
  listen: noopUnlisten,
  emit: asyncNoop,
}

export const getCurrentWindow = () => mockWindow
export const getCurrentWebviewWindow = () => mockWindow
export const getAllWindows = async () => [mockWindow]
export const getAllWebviewWindows = async () => [mockWindow]
export class WebviewWindow {
  constructor() { return mockWindow }
}
export class LogicalSize {
  width: number
  height: number
  constructor(width: number, height: number) {
    this.width = width
    this.height = height
  }
}
export class LogicalPosition {
  x: number
  y: number
  constructor(x: number, y: number) {
    this.x = x
    this.y = y
  }
}
export class PhysicalSize {
  width: number
  height: number
  constructor(width: number, height: number) {
    this.width = width
    this.height = height
  }
}
export class PhysicalPosition {
  x: number
  y: number
  constructor(x: number, y: number) {
    this.x = x
    this.y = y
  }
}
export const availableMonitors = async () => []

export const convertFileSrc = (filePath: string, protocol?: string) => {
  const internals = getLiveInternals()
  if (internals?.convertFileSrc) {
    return internals.convertFileSrc(filePath, protocol)
  }
  return filePath
}

export const invoke = async (cmd: string, args?: Record<string, unknown>) => {
  const internals = getLiveInternals()
  if (internals?.invoke) {
    return internals.invoke(cmd, args)
  }
  return undefined
}

export const getVersion = async () => String((import.meta as unknown as { env?: Record<string, string> })?.env?.VITE_APP_VERSION || '').trim()
export const getName = async () => ''
export const getTauriVersion = async () => ''

export const appDataDir = async () => ''
export const appLocalDataDir = async () => ''
export const downloadDir = async () => ''
export const resourceDir = async () => ''
export const join = async (..._args: string[]) => ''

export const listen = noopUnlisten
export const emit = asyncNoop
export const fetch = globalThis.fetch
export const check = async () => null
export const relaunch = asyncNoop
export const exit = asyncNoop

export class Command {
  static create() { return new Command() }
  async execute() { return { code: 0, stdout: '', stderr: '' } }
  async spawn() { return { pid: 0, kill: asyncNoop } }
}

export const writeFile = asyncNoop
export const readFile = async () => new Uint8Array()
export const readDir = async () => []
export const mkdir = asyncNoop
export const exists = async () => false
export const stat = async () => ({ isFile: false, isDirectory: false, isSymlink: false, size: 0 })
export const lstat = async () => ({ isFile: false, isDirectory: false, isSymlink: false, size: 0 })
export const remove = asyncNoop
export const BaseDirectory = {}

export const openPath = asyncNoop
export const revealItemInDir = asyncNoop
export const download = asyncNoop
export const upload = asyncNoop
export const open = asyncNoop
export const save = asyncNoop
export const message = asyncNoop
export const ask = async () => false
export const confirm = async () => false
export const platform = async () => 'web'
export const version = async () => ''
export const arch = async () => ''

export default new Proxy({}, {
  get: (_target, prop) => {
    if (prop === '__esModule') return true
    if (prop === 'default') return {}
    return asyncNoop
  },
})
