//! 启动加载屏状态提示语池（独立内置，零跨仓文件依赖）

use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_QUOTES: &[&str] = &[
    "纯 Rust 单趟编织就绪，正在唤醒工作台...",
    "零虚拟 DOM 细粒度信号图初始化中...",
    "确定性原子样式内核已就绪...",
    "全局内容寻址缓存就绪，正在快速装配模块...",
    "工欲善其事，必先利其器 —— 论语",
    "大道至简，衍化至繁 —— 道德经",
    "知行合一，止于至善 —— 王阳明",
    "博观而约取，厚积而薄发 —— 苏轼",
];

/// 生成本次启动的一组去重状态提示语队列（首帧 0ms 直出第 1 条）
pub fn pick_splash_quote_queue(size: usize) -> Vec<String> {
    let len = DEFAULT_QUOTES.len();
    let count = size.clamp(1, len);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as usize)
        .unwrap_or(0);
    let start = nanos % len;
    let step = if len > 3 { 3 } else { 1 };
    let mut picked = Vec::with_capacity(count);
    for idx in 0..count {
        let pos = (start + idx * step) % len;
        let q = DEFAULT_QUOTES[pos].to_string();
        if !picked.contains(&q) {
            picked.push(q);
        }
    }
    picked
}

/// HTML 文本安全转义
pub fn escape_html_text(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_unique_splash_quotes() {
        let q = pick_splash_quote_queue(6);
        assert_eq!(q.len(), 6);
        assert!(!q[0].is_empty());
    }
}
