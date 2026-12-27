//! 纯 Rust 开发态 HTML 装配器（`__LOOM_ENV__` 注入 + Tauri 防护垫片 + 品牌 Splash + `/__loom_hmr` 客户端）

use crate::config::LoomBuildConfig;
use regex::Regex;
use std::fs;
use std::sync::OnceLock;

#[path = "splash_template.rs"]
mod splash_template;

fn module_script_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?is)<script\b([^>]*\btype=["']module["'][^>]*)></script>"#).unwrap()
    })
}

/// 生成开发态实时 `index.html`（常规主窗口入口）
pub fn assemble_dev_html(cfg: &LoomBuildConfig, port: u16, rev: u64) -> String {
    assemble_dev_html_for(cfg, port, rev, false)
}

/// 生成开发态实时 `index.html`
pub fn assemble_dev_html_for(
    cfg: &LoomBuildConfig,
    port: u16,
    rev: u64,
    is_transparent_subwindow: bool,
) -> String {
    let html_path = cfg.product_dir.join("index.html");
    let mut html = fs::read_to_string(&html_path).unwrap_or_else(|_| {
        "<!DOCTYPE html><html lang=\"zh-CN\"><head><meta charset=\"UTF-8\" /><title></title></head><body><div id=\"root\"></div><script type=\"module\" src=\"/src/index.tsx\"></script></body></html>".to_string()
    });

    let brand_color = cfg.resolve_brand_color();
    let app_version = cfg.resolve_app_version();
    let env_json = serde_json::Value::Object(cfg.build_env_json_object(true, Some(port))).to_string();
    html = crate::html::ensure_viewport_fit_cover(&html);

    let base_style = if is_transparent_subwindow {
        r#"  <style id="xm-base-bg-style">html,body,#root,#app{margin:0;padding:0;background:transparent!important;background-color:transparent!important;overflow:hidden}</style>"#
    } else {
        r#"  <style id="xm-base-bg-style">html:not(.window-transparent-active),body:not(.window-transparent-active){margin:0;padding:0;background-color:#ffffff;color:#111827}</style>"#
    };
    let transparent_flags = if is_transparent_subwindow {
        "window.__XM_NO_SPLASH__=true;window.__XM_IS_DIALOG__=true;document.documentElement.classList.add('window-transparent-active');"
    } else {
        ""
    };
    let env_script = format!(
        "  <script id=\"xm-loom-env\">window.__LOOM_ENV__={env_json};window.__XM_VITE_SERVE__=true;window.__XM_APP_VERSION__={ver};window.__XM_PRODUCT_KEY__={key};window.__XM_BRAND_COLOR__={color};{transparent_flags}</script>",
        ver = serde_json::to_string(&app_version).unwrap_or_else(|_| "\"0.1.0\"".into()),
        key = serde_json::to_string(&cfg.product_key).unwrap_or_else(|_| "\"app\"".into()),
        color = serde_json::to_string(&brand_color).unwrap_or_else(|_| "\"#EA580C\"".into()),
    );
    let tauri_shim = if cfg.is_tauri_project { TAURI_DEV_SHIM } else { "" };
    let favicon_link = if !html.contains("rel=\"icon\"") && !html.contains("rel=\"shortcut icon\"") {
        "  <link rel=\"icon\" type=\"image/svg+xml\" href=\"/favicon.svg\">\n"
    } else {
        ""
    };
    let css_link = format!(
        "  <link id=\"loom-dev-css-link\" rel=\"stylesheet\" href=\"/__loom/style.css?v={rev}\">"
    );

    let head_bundle = format!("{base_style}\n{env_script}{tauri_shim}\n{favicon_link}{css_link}");
    if let Some(pos) = html.find("<head>") {
        html.insert_str(pos + 6, &format!("\n{head_bundle}"));
    } else {
        html = format!("{head_bundle}\n{html}");
    }

    if !is_transparent_subwindow && !html.contains("id=\"xm-static-splash\"") && !html.contains("id=\"splash\"") {
        let splash = build_brand_splash(cfg, &cfg.product_key, &app_version, &brand_color);
        if let Some(pos) = html.find("<div id=\"root\">").or_else(|| html.find("<div id=\"app\">")) {
            html.insert_str(pos, &splash);
        }
    }

    let dev_entry = format!(
        "<script type=\"module\" src=\"/__loom/app.js\"></script>\n{HMR_CLIENT_SCRIPT}"
    );
    let mut replaced = false;
    html = module_script_re()
        .replace(&html, |_: &regex::Captures| {
            replaced = true;
            dev_entry.clone()
        })
        .into_owned();
    if !replaced {
        if let Some(pos) = html.rfind("</body>") {
            html.insert_str(pos, &format!("  {dev_entry}\n"));
        } else {
            html.push_str(&dev_entry);
        }
    }
    crate::portal_hooks::apply_product_html_hooks(cfg, html)
}

/// 读取应用 Logo SVG（优先项目 `public/logo.svg`、`public/favicon.svg`、`src-tauri/logo.svg`）
pub fn read_product_favicon_svg(cfg: &LoomBuildConfig) -> Option<Vec<u8>> {
    for rel in [
        "public/logo.svg",
        "public/favicon.svg",
        "src-tauri/logo.svg",
        "docs/logo.svg",
        "logo.svg",
    ] {
        let path = cfg.product_dir.join(rel);
        if let Ok(bytes) = fs::read(path) {
            if bytes.windows(4).any(|w| w.eq_ignore_ascii_case(b"<svg")) {
                return Some(bytes);
            }
        }
    }
    None
}

/// 生成 0ms 品牌启动加载屏 HTML
pub fn build_brand_splash(
    cfg: &LoomBuildConfig,
    product_key: &str,
    version: &str,
    brand_color: &str,
) -> String {
    splash_template::render_brand_splash_html(cfg, product_key, version, brand_color)
}

const TAURI_DEV_SHIM: &str = r#"
  <script id="xm-tauri-shim">
    (function(){try{if(typeof window==='undefined')return;if(window.__TAURI_INTERNALS__&&!window.__TAURI_INTERNALS__.plugins){window.__TAURI_INTERNALS__.plugins={};}if(typeof navigator!=='undefined'&&navigator.plugins==null){Object.defineProperty(navigator,'plugins',{value:Object.assign([],{namedItem:function(){return null;},refresh:function(){}}),writable:false,configurable:true});}}catch(e){}})();
  </script>"#;

const HMR_CLIENT_SCRIPT: &str = r#"<script id="xm-loom-hmr">
(function () {
  try {
    var prevTs = Number(sessionStorage.getItem('__xm_loom_hmr_reload__') || '0');
    if (prevTs > 0) {
      sessionStorage.removeItem('__xm_loom_hmr_reload__');
      if (Date.now() - prevTs < 8000) window.__XM_LOOM_IS_HMR_RELOAD__ = true;
    }
  } catch (e) {}
  var proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
  var wsUrl = proto + '//' + location.host + '/__loom_hmr';
  var retry = 0;
  var pendingReload = false;
  function applyCss(cssText) {
    var style = document.getElementById('loom-dev-css-live');
    if (!style) {
      style = document.createElement('style');
      style.id = 'loom-dev-css-live';
      document.head.appendChild(style);
    }
    style.textContent = cssText;
    var link = document.getElementById('loom-dev-css-link');
    if (link) link.remove();
  }
  function performReload() {
    pendingReload = false;
    try { sessionStorage.setItem('__xm_loom_hmr_reload__', String(Date.now())); } catch (e) {}
    location.reload();
  }
  function smoothReload() {
    if (typeof document !== 'undefined' && document.hidden === true) {
      pendingReload = true;
      return;
    }
    performReload();
  }
  if (typeof document !== 'undefined') {
    document.addEventListener('visibilitychange', function () {
      if (pendingReload && document.hidden === false) {
        performReload();
      }
    });
  }
  function connect() {
    var ws = new WebSocket(wsUrl);
    ws.onopen = function () {
      if (retry > 0) smoothReload();
      retry = 0;
    };
    ws.onmessage = function (ev) {
      try {
        var msg = JSON.parse(ev.data);
        window.__LOOM_LAST_HMR__ = msg;
        if (msg.type === 'css-update' && typeof msg.css === 'string') {
          applyCss(msg.css);
          window.dispatchEvent(new CustomEvent('loom:hmr', { detail: msg }));
        } else if (msg.type === 'full-reload') {
          window.dispatchEvent(new CustomEvent('loom:hmr', { detail: msg }));
          smoothReload();
        }
      } catch (e) {}
    };
    ws.onclose = function () {
      retry++;
      setTimeout(connect, Math.min(3000, 300 * retry));
    };
  }
  connect();
})();
</script>"#;

#[cfg(test)]
mod tests {
    use super::assemble_dev_html;
    use crate::config::LoomBuildConfig;
    use crate::loom_cfg::LoomProductJsonConfig;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    #[test]
    fn dev_entry_script_has_no_query_string_to_prevent_double_esm_mount() {
        let tmp = std::env::temp_dir().join("xm-loom-dev-html-test");
        let _ = std::fs::create_dir_all(&tmp);
        std::fs::write(
            tmp.join("index.html"),
            "<!doctype html><html><head><meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\" /></head><body><div id=\"app\"></div><script type=\"module\" src=\"/src/index.tsx\"></script></body></html>",
        )
        .unwrap();
        let cfg = LoomBuildConfig {
            product_key: "demo-app".into(),
            product_dir: tmp.clone(),
            monorepo_root: PathBuf::from("."),
            out_dir: tmp.join("dist"),
            base: "/".into(),
            enable_security: false,
            is_tauri_build: false,
            is_tauri_project: true,
            inject_splash: false,
            extra_defines: BTreeMap::new(),
            json_cfg: LoomProductJsonConfig::default(),
        };
        let html = assemble_dev_html(&cfg, 40001, 7);
        assert!(html.contains(r#"<script type="module" src="/__loom/app.js"></script>"#));
        assert!(!html.contains("/__loom/app.js?"));
        assert_eq!(html.matches("name=\"viewport\"").count(), 1);
        assert!(html.contains("viewport-fit=cover"));
        assert!(html.contains("id=\"xm-static-splash\""));
        assert!(html.contains("class=\"ss-logo-wrap\""));
        assert!(html.contains("__xm_loom_hmr_reload__"));
        let sub_html = super::assemble_dev_html_for(&cfg, 40001, 7, true);
        assert!(!sub_html.contains("id=\"xm-static-splash\""));
        assert!(sub_html.contains("background:transparent!important"));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
