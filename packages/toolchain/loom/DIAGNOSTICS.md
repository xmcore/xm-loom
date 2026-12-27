# @xmcore/loom 诊断错误码字典（DIAGNOSTICS）

`loom check --json` 与 `loom mcp` 工具 `loom_check_patch` 均输出确定性结构化诊断码，供 AI Agent 与 CI 自动定位并修复：

| 错误码 | 级别 | 触发原因 | 建议修复动作 |
| :--- | :---: | :--- | :--- |
| `LOOM_FILE_TOO_LONG` | warning / error | 单文件源码行数超过 300 行红线 | 按同名文件夹拆分 Hook / Modal / 子视图 |
| `LOOM_NATIVE_FORM_TAG` | error | JSX 中出现原生 `<input>` / `<select>` / `<button>` / `<table>` | 替换为 `@xm/ui` 对应组件（`Input` / `Select` / `Button` / `Table`） |
| `LOOM_RAW_EMOJI` | error | 源码文案或标签中包含 Emoji 字符 | 改用 `@xm/css` 图标类名（如 `i-carbon-flash`） |
| `LOOM_HARDCODED_PALETTE` | warning | 直接硬编码调色板类名（如 `bg-emerald-600`） | 改为语义品牌令牌 `var(--brand)` / `var(--brand-10)` |
| `QORE_FOR_INDEX_CALL` | error | `<For keyed={false}>` 回调中误将纯数字 `index` 当函数调用 `i()` | 直接使用数字 `index` 而非 `index()` |
| `QORE_EFFECT_IN_REF` | error | `ref` 回调（含多行）内直接调用 `createEffect` / `createTrackedEffect` | 改为响应式 `style` 绑定，或将 Effect 移至组件顶层配合 `signal` 引用 |
| `QORE_EFFECT_IN_FORBIDDEN_SCOPE` | error | 在 `createTrackedEffect` / `onSettled` / `createEffect` 禁区内嵌套创建 Effect | 将内层 Effect 提升至组件顶层，或显式用 `createRoot` 托管并回收 disposer |
| `QORE_COMPILE_ERROR` | error | `qore-compiler` 词法/语法或 JSX 模板编译失败 | 依据 `line`/`col` 修正 JSX 标签闭合或注释歧义 |
| `XM_CSS_DYNAMIC_TEMPLATE` | error | 使用反引号动态拼接原子类名（如 ``class={`p-${n}`}``） | 改用静态数组/对象语法 `class={['base', { active: cond() }]}` |
| `XM_CSS_UNKNOWN_CLASS` | warning | 出现未定义或拼写错误的原子 CSS 类名 | 核对 `@xm/css` 词表并修正类名 |
