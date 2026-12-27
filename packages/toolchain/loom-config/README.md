# @xmcore/loom-config

天梭（`@xmcore/loom`）声明式配置工厂，向上兼容 `createXmViteConfig` 参数契约。

## 用法

```ts
import { defineLoomConfig } from '@xmcore/loom-config'

export default defineLoomConfig({
  productKey: 'my-app',
  framework: 'qore',
  cssEngine: 'xm',
  base: '/',
})
```

## License

MIT
