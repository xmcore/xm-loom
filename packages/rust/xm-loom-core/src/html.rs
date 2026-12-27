//! 纯 Rust HTML 装配器（入口提取 + 子窗分流门 + Favicon/Viewport + 静态资产拷贝）

use crate::config::LoomBuildConfig;
use crate::eco_snap_boot::ProdEcoSnapAssets;
use crate::spatial_boot::ProdSpatialBootAssets;
use regex::Regex;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn module_script_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?is)<script\b([^>]*\btype=["']module["'][^>]*)></script>"#).unwrap()
    })
}

fn src_attr_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)\bsrc=["']([^"']+)["']"#).unwrap())
}

/// 从 `index.html` 中解析 `<script type="module" src="...">` 指向的入口文件绝对路径
pub fn extract_html_entry(product_dir: &Path) -> anyhow::Result<PathBuf> {
    let html_path = product_dir.join("index.html");
    if html_path.is_file() {
        let html = fs::read_to_string(&html_path)?;
        for caps in module_script_re().captures_iter(&html) {
            let attrs = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            if let Some(sc) = src_attr_re().captures(attrs) {
                let raw_src = sc.get(1).unwrap().as_str().trim();
                let rel = raw_src.trim_start_matches('/');
                let candidate = product_dir.join(rel);
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
        }
    }
    for fallback in ["src/index.tsx", "src/main.tsx", "src/index.ts", "src/main.ts"] {
        let p = product_dir.join(fallback);
        if p.is_file() {
            return Ok(p);
        }
    }
    anyhow::bail!("在 {} 中未找到有效的 HTML 入口或 src/index.tsx", product_dir.display())
}

/// 组装生产 `dist/index.html`，自动注入元信息、子窗分流门、CSS 链接与 favicon
pub fn assemble_prod_html(
    cfg: &LoomBuildConfig,
    entry_js_file: &str,
    css_files: &[String],
    preload_js_files: &[String],
    eco_snap: Option<&ProdEcoSnapAssets>,
    spatial_boot: Option<&ProdSpatialBootAssets>,
) -> anyhow::Result<String> {
    let html_path = cfg.product_dir.join("index.html");
    let mut html = if html_path.is_file() {
        fs::read_to_string(&html_path)?
    } else {
        "<!DOCTYPE html><html lang=\"zh-CN\"><head><meta charset=\"UTF-8\" /><title></title></head><body><div id=\"root\"></div><script type=\"module\" src=\"/src/index.tsx\"></script></body></html>".to_string()
    };

    html = ensure_viewport_fit_cover(&html);
    html = ensure_base_bg_style(&html);

    if cfg.inject_splash && !html.contains("id=\"xm-static-splash\"") && !html.contains("id=\"splash\"") {
        let splash = crate::dev_html::build_brand_splash(
            cfg,
            &cfg.product_key,
            &cfg.resolve_app_version(),
            &cfg.resolve_brand_color(),
        );
        if let Some(pos) = html.find("<div id=\"root\">").or_else(|| html.find("<div id=\"app\">")) {
            html.insert_str(pos, &splash);
        }
    }
    html = ensure_prod_meta_script(cfg, &html);

    if !html.contains("rel=\"icon\"") && !html.contains("rel=\"shortcut icon\"") {
        let link = format!("  <link rel=\"icon\" type=\"image/svg+xml\" href=\"{}favicon.svg\">", cfg.base);
        html = insert_before_head_end(&html, &link);
    }

    let prod_script = if eco_snap.is_some() || spatial_boot.is_some() {
        let snap_css = eco_snap.map(|s| format!("{}{}", cfg.base, s.css_file));
        let snap_js = eco_snap.map(|s| format!("{}{}", cfg.base, s.entry_js));
        let sp_css = spatial_boot.map(|s| format!("{}{}", cfg.base, s.css_file));
        let sp_js = spatial_boot.map(|s| format!("{}{}", cfg.base, s.entry_js));
        let main_js = format!("{}{}", cfg.base, entry_js_file);
        let main_css_list: Vec<String> = css_files.iter().map(|c| format!("{}{}", cfg.base, c)).collect();
        let main_preloads: Vec<String> = preload_js_files.iter().map(|p| format!("{}{}", cfg.base, p)).collect();
        let gate_head = build_prod_subwindow_head_gate(
            snap_css.as_deref(),
            sp_css.as_deref(),
            &main_css_list,
            &main_preloads,
        );
        html = insert_before_head_end(&html, &gate_head);
        format!(
            "<script type=\"module\">var t=window.__XM_SUBWIN_BOOT_TARGET__;if(t==='eco'&&{has_snap}){{await import({snap})}}else if(t==='spatial'&&{has_sp}){{await import({sp})}}else{{await import({main})}}</script>",
            has_snap = snap_js.is_some(),
            has_sp = sp_js.is_some(),
            snap = serde_json::to_string(snap_js.as_deref().unwrap_or("")).unwrap_or_else(|_| "\"\"".into()),
            sp = serde_json::to_string(sp_js.as_deref().unwrap_or("")).unwrap_or_else(|_| "\"\"".into()),
            main = serde_json::to_string(&main_js).unwrap_or_else(|_| "\"\"".into()),
        )
    } else {
        let mut head_inject = String::new();
        for preload in preload_js_files {
            head_inject.push_str(&format!(
                "  <link rel=\"modulepreload\" crossorigin href=\"{}{}\">\n",
                cfg.base, preload
            ));
        }
        for css in css_files {
            head_inject.push_str(&format!(
                "  <link rel=\"stylesheet\" crossorigin href=\"{}{}\">\n",
                cfg.base, css
            ));
        }
        if !head_inject.is_empty() {
            html = insert_before_head_end(&html, head_inject.trim_end());
        }
        format!(
            "<script type=\"module\" crossorigin src=\"{}{}\"></script>",
            cfg.base, entry_js_file
        )
    };

    let mut replaced = false;
    html = module_script_re()
        .replace(&html, |_: &regex::Captures| {
            replaced = true;
            prod_script.clone()
        })
        .into_owned();
    if !replaced {
        if let Some(pos) = html.rfind("</body>") {
            html.insert_str(pos, &format!("  {prod_script}\n"));
        } else {
            html.push_str(&prod_script);
        }
    }
    Ok(crate::portal_hooks::apply_product_html_hooks(cfg, html))
}

fn ensure_prod_meta_script(cfg: &LoomBuildConfig, html: &str) -> String {
    if html.contains("id=\"xm-app-version\"") {
        return html.to_string();
    }
    let ver = serde_json::to_string(&cfg.resolve_app_version()).unwrap_or_else(|_| "\"0.1.0\"".into());
    let key = serde_json::to_string(&cfg.product_key).unwrap_or_else(|_| "\"app\"".into());
    let color = serde_json::to_string(&cfg.resolve_brand_color()).unwrap_or_else(|_| "\"#EA580C\"".into());
    let script = format!(
        "<script id=\"xm-app-version\">window.__XM_APP_VERSION__={ver};window.__XM_PRODUCT_KEY__={key};window.__XM_BRAND_COLOR__={color};</script>"
    );
    if let Some(pos) = html.find("<head>") {
        let mut out = html.to_string();
        out.insert_str(pos + 6, &format!("\n  {script}"));
        return out;
    }
    html.to_string()
}

fn build_prod_subwindow_head_gate(
    snap_css: Option<&str>,
    spatial_css: Option<&str>,
    main_css: &[String],
    main_preloads: &[String],
) -> String {
    let snap_css_json = serde_json::to_string(snap_css.unwrap_or("")).unwrap_or_else(|_| "\"\"".into());
    let sp_css_json = serde_json::to_string(spatial_css.unwrap_or("")).unwrap_or_else(|_| "\"\"".into());
    let main_css_json = serde_json::to_string(main_css).unwrap_or_else(|_| "[]".into());
    let preloads_json = serde_json::to_string(main_preloads).unwrap_or_else(|_| "[]".into());
    format!(
        r#"  <script id="xm-subwin-gate">(function(){{var w=window,qs=String(location.search||''),pn=String(location.pathname||'');var sp=qs.indexOf('spatialOverlay=1')!==-1||pn.indexOf('desktop-overlay')!==-1;var spCss={sp_css_json},snapCss={snap_css_json};w.__XM_SUBWIN_BOOT_TARGET__=sp&&spCss?'spatial':(w.__XM_SUBWIN_ECO__&&snapCss?'eco':'');var h=document.head||document.documentElement;if(w.__XM_SUBWIN_BOOT_TARGET__==='eco'){{var l=document.createElement('link');l.rel='stylesheet';l.crossOrigin='';l.href=snapCss;h.appendChild(l);}}else if(w.__XM_SUBWIN_BOOT_TARGET__==='spatial'){{var l2=document.createElement('link');l2.rel='stylesheet';l2.crossOrigin='';l2.href=spCss;h.appendChild(l2);}}else{{({preloads_json}).forEach(function(u){{var p=document.createElement('link');p.rel='modulepreload';p.crossOrigin='';p.href=u;h.appendChild(p);}});({main_css_json}).forEach(function(u){{var c=document.createElement('link');c.rel='stylesheet';c.crossOrigin='';c.href=u;h.appendChild(c);}});}}}})();</script>"#
    )
}

/// 写出 `dist/favicon.svg` 与 `dist/logo.svg`（若项目存在 SVG Logo 且 `public/` 未覆盖）
pub fn emit_product_favicon(cfg: &LoomBuildConfig) -> bool {
    let Some(svg) = crate::dev_html::read_product_favicon_svg(cfg) else {
        return false;
    };
    let mut ok = true;
    for fname in ["favicon.svg", "logo.svg"] {
        let target = cfg.out_dir.join(fname);
        let pub_custom = cfg.product_dir.join("public").join(fname);
        if !target.exists() && !pub_custom.is_file() {
            ok &= fs::write(target, &svg).is_ok();
        }
    }
    ok
}

/// 递归复制项目 `public/` 目录下的静态资源到 `dist/`
pub fn copy_public_dir(cfg: &LoomBuildConfig) -> anyhow::Result<usize> {
    let public_dir = cfg.product_dir.join("public");
    if !public_dir.is_dir() {
        return Ok(0);
    }
    let mut copied = 0usize;
    for entry in walkdir::WalkDir::new(&public_dir).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let rel = entry.path().strip_prefix(&public_dir)?;
        let dst = cfg.out_dir.join(rel);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(entry.path(), &dst)?;
        copied += 1;
    }
    Ok(copied)
}

pub(crate) fn ensure_viewport_fit_cover(html: &str) -> String {
    if html.contains("viewport-fit=cover") {
        return html.to_string();
    }
    let re = Regex::new(r#"(?i)(<meta\s+[^>]*name=["']viewport["'][^>]*content=["'])([^"']*)(["'][^>]*>)"#).unwrap();
    if re.is_match(html) {
        return re
            .replace(html, |caps: &regex::Captures| {
                let c = caps[2].trim_end_matches(',').trim();
                format!("{}{}, viewport-fit=cover{}", &caps[1], c, &caps[3])
            })
            .into_owned();
    }
    insert_before_head_end(
        html,
        "  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0, viewport-fit=cover\">",
    )
}

fn ensure_base_bg_style(html: &str) -> String {
    if html.contains("id=\"xm-base-bg-style\"") {
        return html.to_string();
    }
    let style = "<style id=\"xm-base-bg-style\">html:not(.window-transparent-active),body:not(.window-transparent-active){margin:0;padding:0;background-color:#ffffff;color:#111827}</style>";
    if let Some(pos) = html.find("<head>") {
        let mut out = html.to_string();
        out.insert_str(pos + 6, &format!("\n  {style}"));
        return out;
    }
    html.to_string()
}

fn insert_before_head_end(html: &str, snippet: &str) -> String {
    if let Some(pos) = html.rfind("</head>") {
        let mut out = html.to_string();
        out.insert_str(pos, &format!("{snippet}\n"));
        return out;
    }
    format!("{snippet}\n{html}")
}

#[cfg(test)]
mod tests {
    use super::assemble_prod_html;
    use crate::config::LoomBuildConfig;
    use crate::eco_snap_boot::ProdEcoSnapAssets;
    use crate::loom_cfg::LoomProductJsonConfig;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    #[test]
    fn prod_html_injects_subwindow_gate_and_meta() {
        let tmp = std::env::temp_dir().join("xm-loom-prod-html-test");
        let _ = std::fs::create_dir_all(&tmp);
        std::fs::write(tmp.join("index.html"), "<!doctype html><html><head></head><body><div id=\"root\"></div><script type=\"module\" src=\"/src/index.tsx\"></script></body></html>").unwrap();
        let cfg = LoomBuildConfig {
            product_key: "demo-app".into(), product_dir: tmp.clone(), monorepo_root: PathBuf::from("."),
            out_dir: tmp.join("dist"), base: "/".into(), enable_security: false, is_tauri_build: true,
            is_tauri_project: true, inject_splash: false, extra_defines: BTreeMap::new(), json_cfg: LoomProductJsonConfig::default(),
        };
        let snap = ProdEcoSnapAssets { entry_js: "assets/sub-1234.js".into(), css_file: "assets/sub-5678.css".into() };
        let sp = crate::spatial_boot::ProdSpatialBootAssets { entry_js: "assets/spatial-boot-aaaa.js".into(), css_file: "assets/spatial-boot-bbbb.css".into() };
        let html = assemble_prod_html(&cfg, "assets/app-9999.js", &["assets/xm-main.css".into()], &["assets/c-0001.js".into()], Some(&snap), Some(&sp)).unwrap();
        assert!(html.contains("window.__XM_PRODUCT_KEY__=\"demo-app\"") && html.contains("window.__XM_BRAND_COLOR__="));
        assert!(html.contains("__XM_SUBWIN_BOOT_TARGET__") && html.contains("/assets/sub-1234.js") && html.contains("/assets/spatial-boot-aaaa.js") && html.contains("/assets/app-9999.js"));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
