# @xmcore/loom-wasm

天梭（`@xmcore/loom`）303 KB 零外部胶水纯 Rust WASM 真机编织内核，单趟完成 Qore JSX 编译、`@xm/css` 原子类提取、蜜罐密态串保护与 AI 铁律诊断，兼容浏览器与 Node.js。

```js
import { loadLoomWasm } from '@xmcore/loom-wasm'

const engine = await loadLoomWasm()
const result = engine.weave('export const App = () => <div class="p-4">hi</div>')
console.log(result.compiledJs, result.css, result.diagnostics)
```

## License

MIT
