<div align="center">

<img src="./packages/toolchain/loom/docs/logo.svg?v=2" alt="天梭 xm-loom" width="96" height="96" />

# 天梭 · @xmcore/loom

**纯 Rust 单趟融合构建与验证引擎 · 告别传统 Node 构建链路，内置并行混淆、共享 Daemon、全局缓存与 Overlay VFS 内存干跑**

[![npm](https://img.shields.io/badge/npm-coming%20soon-ea580c?style=flat-square&logo=npm&logoColor=white&labelColor=CB3837)](https://www.npmjs.com/package/@xmcore/loom)
[![GitHub stars](https://img.shields.io/github/stars/xmcore/xm-loom?style=flat-square&logo=github&logoColor=white&labelColor=555555&color=ea580c)](https://github.com/xmcore/xm-loom/stargazers)
[![license](https://img.shields.io/github/license/xmcore/xm-loom?style=flat-square&color=ea580c)](./LICENSE)
[![Rust + WASM](https://img.shields.io/badge/Rust%20%2B%20WASM-Zero%20Node-ea580c?style=flat-square&logo=rust&logoColor=white)](https://xmcore.top/xm-loom/)

[官方网站](https://xmcore.top/xm-loom/) · [在线演练](https://xmcore.top/xm-loom/) · [速查手册](./packages/toolchain/loom/CHEATSHEET.md) · [诊断字典](./packages/toolchain/loom/DIAGNOSTICS.md) · [npm 包](https://www.npmjs.com/package/@xmcore/loom) · [源码仓库](https://github.com/xmcore/xm-loom) · [问题反馈](https://github.com/xmcore/xm-loom/issues)

</div>

---

## 为什么做 `@xmcore/loom`？（解决什么痛点）

传统前端构建链（如 Vite / Rollup / Webpack + Node 插件链）在 **大型 Monorepo、桌面端 WebView2 与 AI Agent 高频改码** 场景下面临四大结构性瓶颈：
1. **JS 插件跨界序列化与 OOM 墙**：每个插件反复解析/序列化 AST，大仓多应用并行开发时 Node 进程动辄吃掉数 GB 内存，加上传统混淆器更是耗时数倍；
2. **分散缓存孤岛与冷启拖尾**：每个子包各自维护 `node_modules/.vite`，磁盘膨胀且无法跨应用复用预构建结果；
3. **WebView2 304 协商白屏与海量模块瀑布流**：数千个裸 ESM 请求在桌面端 WebView2 下极易触发缓存命中错乱或加载卡顿；
4. **AI 编程缺少“不落盘毫秒级验证”**：AI 改完代码只能先写盘、再全量构建才能发现语法/响应/样式错误，反馈慢且污染工作区。

`@xmcore/loom`（天梭）从底层以 **100% 纯 Rust** 重构前端构建与验证基础设施，静态融合 [`qore-compiler`](https://github.com/xmcore/xm-qore)、[`xm-css-core`](https://github.com/xmcore/xm-css) 与 `rolldown`，实现 **“单趟编译 ➔ 共享常驻 ➔ 内存干跑 ➔ MCP 闭环”** 全链路贯通。

> **天梭织万码，霓裳绘千姿，穹核驱万物** —— 与 [`@xmcore/qore`](https://github.com/xmcore/xm-qore)、[`@xmcore/css`](https://github.com/xmcore/xm-css)、[`@xmcore/ui`](https://github.com/xmcore/xm-ui) 共同构成星码行空（xmcore）AI-Native 前端全栈开源底座。

---

## 核心特性

- **纯 Rust 单趟融合编译与并行混淆**：零 Node 构建外壳与 JS 插件桥接开销，单遍完成 JSX/TS 编译、原子 CSS 提取、模块打包与敏感字符串 XOR 自解码保护，生产混淆构建较传统 Node 链路提速 **10x+**、内存直降 **89%+**。
- **全仓唯一共享 Workspace Daemon**：多应用并发开发自动接入同一常驻守护进程，共享内存编译结果与去重 Blob 池，同开多款应用仍保持极低稳态内存占用。
- **全局 BLAKE3 + Zstd CAS 内容寻址缓存**：彻底替代散落的 `node_modules/.vite` 孤岛，支持跨应用秒级命中复现与 LRU 自动修剪（`loom cas prune`）。
- **双层 Bundled-Dev + WebView2 304 免疫**：将数千个 ESM 瀑布流请求压缩为极简微合包，全量强制 `Cache-Control: no-store` 与零 `ETag`，根治桌面端 WebView2 304 白屏。
- **AI-Native Overlay VFS 内存干跑与原生 MCP**：无需落盘即可对虚拟补丁执行毫秒级全链路校验（`loom check`），并内置跨仓影响面切片（`loom impact`）与标准 stdio JSON-RPC 2.0 MCP Server（`loom mcp`）。
- **零外部胶水 WASM 真机编织内核**：提供独立包 `@xmcore/loom-wasm`，可在浏览器沙盒与 Node.js 中直接执行单趟编译、原子 CSS 提取与静态诊断。

---

## 快速上手

### 1. 安装

```bash
npm install -D @xmcore/loom
```

或同步内置 AI 编码技能到当前仓库（`.agents/skills/xm-loom/SKILL.md`）：

```bash
npx @xmcore/loom sync-skills
```

### 2. 常用 CLI 工作流

```bash
# 极速开发（自动连接或后台拉起全仓共享 Daemon）
npx loom dev ./apps/demo --kill-port

# 生产单趟融合编译（默认启用安全压缩保护，加 --no-obfuscate 进入极速校验模式）
npx loom build ./apps/demo --base /

# AI Overlay VFS 虚拟补丁不落盘干跑
npx loom check ./apps/demo --strict --json

# 跨工作区影响面语义切片
npx loom impact "@xmcore/ui" --root . --json

# 查看 / 修剪全局 BLAKE3 CAS 缓存
npx loom cas stats --scan-vite
npx loom cas prune --max-mb 2048 --stale-days 30
```

### 3. 声明式配置（`loom.config.json` / `@xmcore/loom-config`）

常规项目无需任何配置文件即可零配置裸跑；有自定义反代、别名或环境变量需求时，在项目根目录添加极简 `loom.config.json`：

```json
{
  "productKey": "my-app",
  "base": "/",
  "port": 40100,
  "extraAlias": {
    "@": "./src"
  },
  "extraProxy": {
    "/api": {
      "target": "http://127.0.0.1:8080"
    }
  }
}
```

### 4. 在浏览器或 Node 中调用 WASM 真机编织内核

```ts
import { loadLoomWasm } from '@xmcore/loom-wasm'

const loom = await loadLoomWasm()
const report = loom.weave(`
  import { createSignal } from '@xmcore/qore'
  export function Demo() {
    const [n] = createSignal(1)
    return <div class="flex items-center gap-2 p-4">{n()}</div>
  }
`)

console.log(report.ok, report.compiledJs, report.css, report.diagnostics)
```

---

## AI MCP 服务接入（Cursor / Claude / Antigravity）

直接通过 CLI 启动标准 stdio JSON-RPC 2.0 MCP Server，让 AI Agent 具备写盘前毫秒干跑与影响面分析能力：

```json
{
  "mcpServers": {
    "xm-loom": {
      "command": "npx",
      "args": ["-y", "@xmcore/loom", "mcp", "--root", "."]
    }
  }
}
```

内置开放三大 MCP 工具：
- `loom_check_patch`：在 Overlay VFS 内存中注入 AI 虚拟补丁并执行语法、Qore 响应式防呆、原子 CSS 与工程规范干跑，返回精确到行列的结构化诊断；
- `loom_query_impact`：跨 Monorepo 扫描指定模块或符号的全部下游消费者与受影响应用清单；
- `loom_build_product`：触发纯 Rust 生产单趟构建并返回耗时与产物体积报告。

---

## 为什么选择 `@xmcore/loom`（对比传统 Vite / Node 构建链）

| 维度 | 传统方案（Vite / Webpack + Node 插件链） | `@xmcore/loom`（纯 Rust AI 原生引擎） |
| :--- | :--- | :--- |
| **编译与混淆管线** | JS 多插件串联 + 外部混淆器，耗时高且易 OOM | **纯 Rust 单趟融合编译 + 并行密态保护**，提速 10x+、内存直降 89%+ |
| **多应用并发开发** | 每个应用独立 Node 进程，内存线性暴涨 | **全仓唯一共享 Workspace Daemon**，跨应用复用内存与 Blob 池 |
| **缓存与桌面端稳定性** | 散落 `.vite` 孤岛，WebView2 易触发 304 错乱 | **全局 BLAKE3 + Zstd CAS** + 双层 Bundled-Dev 与 `no-store` 304 免疫 |
| **AI 编程验证闭环** | 必须落盘 + 触发构建才能排错 | **Overlay VFS 不写盘干跑 + 原生 MCP**，毫秒级返回结构化诊断与修复建议 |

---

## 开源生态仓库矩阵

| 模块 | 定位 | 目录 / 包 |
| :--- | :--- | :--- |
| **`@xmcore/loom`** | CLI 跨平台调度器、Node 编程式 API、单测运行器与 AI 技能同步 | [`packages/toolchain/loom`](https://github.com/xmcore/xm-loom/tree/main/packages/toolchain/loom) |
| **`@xmcore/loom-config`** | 声明式配置工厂与类型契约（`defineLoomConfig` / `toLoomBuildArgs`） | [`packages/toolchain/loom-config`](https://github.com/xmcore/xm-loom/tree/main/packages/toolchain/loom-config) |
| **`@xmcore/loom-wasm`** | 纯 Rust 零外部胶水 WASM 真机编织与诊断内核（浏览器 / Node 双端） | [`packages/toolchain/loom-wasm`](https://github.com/xmcore/xm-loom/tree/main/packages/toolchain/loom-wasm) |
| **`xm-loom-core`** | Rust 核心引擎（融合打包、共享 Daemon、CAS、开发反代、VFS 干跑、MCP） | [`packages/rust/xm-loom-core`](https://github.com/xmcore/xm-loom/tree/main/packages/rust/xm-loom-core) |
| **`xm-loom-cli`** | Rust 原生二进制 CLI 与 stdio MCP Server 入口 | [`packages/rust/xm-loom-cli`](https://github.com/xmcore/xm-loom/tree/main/packages/rust/xm-loom-cli) |
| **`xm-loom-wasm`** | 面向浏览器与无原生二进制环境的 Rust WASM 编译目标 | [`packages/rust/xm-loom-wasm`](https://github.com/xmcore/xm-loom/tree/main/packages/rust/xm-loom-wasm) |

---

## 许可证

[MIT](./LICENSE) © 星码行空 (xmcore)
