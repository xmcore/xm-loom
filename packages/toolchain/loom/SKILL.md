---
name: xm-loom
description: 天梭（@xmcore/loom）纯 Rust AI 原生前端构建、共享 Daemon 开发、全局 CAS 缓存与 Overlay VFS 干跑使用规范。在使用 loom build/dev/daemon/check/impact/mcp 或从 Vite 迁移至天梭时激活。
---

# 天梭（@xmcore/loom）AI 工程使用指南

1. **写盘前先用 Overlay VFS 干跑**：执行 `loom check <dir> --patch-json - --strict --json` 或调用 MCP `loom_check_patch`，在内存中毫秒校验语法、Qore 响应式规则、原子 CSS 与单文件行数，全绿再落盘。
2. **改公共包前先查影响面**：执行 `loom impact "@xm/<pkg>" --json` 或 MCP `loom_query_impact`，精确锁定受影响产品，避免盲目全仓 grep。
3. **开发态优先复用全仓共享 Daemon**：运行 `loom dev <dir> --kill-port`，同开多产品仅驻留单进程内存，自动启用 WebView2 304 免疫响应头与本地优先/远端回退代理。
4. **生产构建默认安全模式**：`loom build <dir>` 默认执行 OXC 3-pass 压缩混淆、反调试与蜜罐密态串保护；CI 极速校验可追加 `--no-obfuscate`。
5. **全局缓存维护**：运行 `loom cas stats --scan-vite` 查看全局 BLAKE3 CAS 占用与遗留 `.vite` 孤岛；运行 `loom cas prune --max-mb 2048 --stale-days 30` 执行 LRU 修剪。
