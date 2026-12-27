# @xmcore/loom 速查手册（CHEATSHEET）

## CLI 子命令速查

| 命令 | 用途 | 常用参数 |
| :--- | :--- | :--- |
| `loom build <dir>` | 生产单趟融合编译 + OXC 3-pass 混淆 + 蜜罐密态串 | `--base /`, `--no-obfuscate`, `--tauri`, `--out <dir>`, `--json` |
| `loom dev <dir>` | 双层 Bundled-Dev 开发服务器（默认复用全仓唯一共享 Daemon） | `--port <P>`, `--daemon-port <P>`, `--standalone`, `--kill-port`, `--tauri` |
| `loom daemon [start\|status\|stop]` | 管理全仓唯一共享守护进程与共享内存池 | `--port 43900`, `--root <repo>`, `--json` |
| `loom cas [stats\|prune]` | 查看或按 LRU 修剪全局 BLAKE3 Zstd 缓存 | `--max-mb 2048`, `--stale-days 30`, `--scan-vite`, `--json` |
| `loom check <target>` | AI Overlay VFS 不写盘亚秒级干跑校验 | `--patch-json <file\|->`, `--patches-only`, `--strict`, `--json` |
| `loom impact <query>` | 全仓语义引用扫描与受影响产品切片 | `--root <repo>`, `--json` |
| `loom mcp` | 启动标准 stdio JSON-RPC 2.0 MCP Server | `--root <repo>` |
| `loom sync-skills [dir]` | 同步天梭 AI 编码技能到 `.agents/skills/xm-loom/SKILL.md` | — |

## 大仓环境变量

- `XM_BUILD_ENGINE=loom` / `XM_DEV_ENGINE=loom`：全局切换构建或开发默认引擎为天梭。
- `XM_LOOM_DAEMON_PORT=43900`：覆盖共享 Daemon 控制面端口。
- `XM_LOOM_CAS_DIR=<dir>`：覆盖全局 BLAKE3 CAS 落盘目录（默认 `target/xm-loom-cas`）。
- `XM_NO_OBFUSCATE=1`：跳过生产反调试与密态混淆（进入极速构建模式）。
