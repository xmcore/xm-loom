//! 0ms 零延迟品牌启动骨架屏渲染器（开源通用版）

use crate::config::LoomBuildConfig;
use crate::dev_html::read_product_favicon_svg;
use regex::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

#[path = "splash_quotes.rs"]
mod splash_quotes;

const RAW_SPLASH_CSS: &str = include_str!("splash_style.css");

const PLATFORM_PROBE_JS: &str = r##"(function(){try{var w=window,n=typeof navigator!=="undefined"?navigator:{},ua=String(n.userAgent||""),uaL=ua.toLowerCase(),p=String(n.platform||"");var f=String(w.__XM_OS__||w.__XM_PLATFORM__||'').toLowerCase();var mac=f==='macos'||f==='darwin'||f==='mac';if(!mac&&f!=='windows'&&f!=='win32'&&f!=='linux'){mac=/macintosh|mac os x|macintel|macppc|mac68k/i.test(ua)||/mac|macos/i.test(p);}if(mac){document.documentElement.classList.add("xm-platform-macos");w.__XM_OS__=w.__XM_OS__||"macos";}var isDesktopOS=/windows nt|macintosh|mac os x|x11; linux x86_64/i.test(uaL);var isTauriMobile=Boolean(w.__TAURI_INTERNALS__&&w.__TAURI_INTERNALS__.plugins&&w.__TAURI_INTERNALS__.plugins.mobile||w.__TAURI_MOBILE__);var hasRealTauri=Boolean((w.__TAURI_INTERNALS__&&(typeof w.__TAURI_INTERNALS__.invoke==="function"||typeof w.__TAURI_INTERNALS__.ipc==="function"))||typeof w.__TAURI_IPC__==="function"||typeof w.__tauri_ipc==="function"||(w.__TAURI__&&(typeof w.__TAURI__.invoke==="function"||(w.__TAURI__.core&&typeof w.__TAURI__.core.invoke==="function")))||(w.chrome&&w.chrome.webview&&typeof w.chrome.webview.postMessage==="function")||w.location.protocol==="tauri:"||w.location.hostname==="tauri.localhost"||(typeof w.location.hostname==="string"&&/\.localhost$/.test(w.location.hostname))||uaL.indexOf("tauri")>=0);var isMobile=false;if(!(isDesktopOS&&!isTauriMobile)){if(isTauriMobile||/android|iphone|ipad|ipod|harmonyos|mobile|tablet|silk|kindle|playbook|bb10|rim/i.test(uaL)){isMobile=true;}else if(!(hasRealTauri||String(w.location.search||"").indexOf("desktop=1")>=0)){if("ontouchstart" in w&&w.matchMedia&&w.matchMedia("(max-width: 1024px)").matches){isMobile=true;}}}var isEmbedded=false;try{isEmbedded=w.self!==w.top||String(w.location.search||"").indexOf("embedded=1")>=0;}catch(e){isEmbedded=true;}var isDesktopShell=!isMobile&&!isEmbedded&&Boolean(hasRealTauri||(w.pywebview&&w.pywebview.api)||(w.location.protocol==="file:"&&!w.location.hostname)||String(w.location.search||"").indexOf("desktop=1")>=0);if(!isDesktopShell){document.documentElement.classList.add("xm-splash-no-shell-bar");}var isHmrReload=false;try{var hmrTs=Number(sessionStorage.getItem('__xm_loom_hmr_reload__')||'0');if(hmrTs>0){sessionStorage.removeItem('__xm_loom_hmr_reload__');if(Date.now()-hmrTs<8000){isHmrReload=true;w.__XM_LOOM_IS_HMR_RELOAD__=true;}}}catch(e){}var qs=String(w.location.search||''),pn=String(w.location.pathname||'');var noSplash=Boolean(w.__XM_FLOATING_WIDGET__)||Boolean(w.__XM_WINDOW_TYPE__)||Boolean(w.__XM_NO_SPLASH__)||qs.indexOf('window=')>=0||qs.indexOf('nosplash=1')>=0||pn.indexOf('desktop-overlay')>=0;if(noSplash){w.__XM_IS_DIALOG__=true;document.documentElement.classList.add('window-transparent-active');var st=document.createElement("style");st.id="xm-lyric-no-splash";st.textContent="html,body,#root,#app{background:transparent!important;background-color:transparent!important;border:none!important;box-shadow:none!important}#xm-static-splash,#xm-splash-style{display:none!important;visibility:hidden!important}";(document.head||document.documentElement).appendChild(st);}else if(isHmrReload){w.__XM_IS_DIALOG__=true;var hs=document.createElement("style");hs.id="xm-hmr-no-splash";hs.textContent="#xm-static-splash,#xm-splash-style{display:none!important;visibility:hidden!important}";(document.head||document.documentElement).appendChild(hs);}}catch(e){}})();"##;

fn minified_base_css() -> &'static str {
    static MINIFIED: OnceLock<String> = OnceLock::new();
    MINIFIED.get_or_init(|| {
        let mut out = String::with_capacity(RAW_SPLASH_CSS.len());
        let mut prev_ws = false;
        for line in RAW_SPLASH_CSS.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            for ch in trimmed.chars() {
                if ch.is_whitespace() {
                    if !prev_ws {
                        out.push(' ');
                        prev_ws = true;
                    }
                } else {
                    out.push(ch);
                    prev_ws = false;
                }
            }
            out.push(' ');
            prev_ws = true;
        }
        out.replace(" {", "{")
            .replace("{ ", "{")
            .replace(" }", "}")
            .replace("} ", "}")
            .replace("; ", ";")
            .replace(": ", ":")
            .replace(", ", ",")
            .replace(";}", "}")
            .trim()
            .to_string()
    })
}

fn color_attr_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)\b(?:fill|stroke)\s*=\s*["'](#[^"']+)["']"#).unwrap())
}

/// 判定是否为多色/渐变富彩 Logo
pub(crate) fn is_rich_logo_svg(svg: &str) -> bool {
    let low = svg.to_ascii_lowercase();
    if low.contains("<lineargradient") || low.contains("<radialgradient") || low.contains("url(#") {
        return true;
    }
    let mut colors = BTreeSet::new();
    for cap in color_attr_re().captures_iter(svg) {
        let c = cap[1].trim().to_ascii_lowercase();
        if !c.is_empty() {
            colors.insert(c);
            if colors.len() >= 2 {
                return true;
            }
        }
    }
    false
}

fn render_logo_inner(svg: &str, rich: bool, brand_color: &str) -> String {
    let trimmed = svg.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if rich {
        let encoded = encode_svg_data_uri(trimmed);
        return format!(
            r#"<img src="data:image/svg+xml;utf8,{encoded}" alt="" draggable="false" style="width:100%;height:100%;object-fit:contain;display:block" />"#
        );
    }
    let synced = color_attr_re()
        .replace_all(trimmed, |caps: &regex::Captures| {
            let m = &caps[0];
            if m.to_ascii_lowercase().starts_with("stroke") {
                "stroke=\"currentColor\"".to_string()
            } else {
                "fill=\"currentColor\"".to_string()
            }
        })
        .into_owned();
    if let Some(pos) = synced.find("<svg") {
        if let Some(gt) = synced[pos..].find('>') {
            let head = &synced[pos..pos + gt];
            let tail = &synced[pos + gt..];
            if !head.contains("style=") {
                return format!("{head} style=\"color:{brand_color}\"{tail}");
            }
        }
    }
    synced
}

/// 生成 0ms 零延迟品牌启动骨架屏
pub fn render_brand_splash_html(
    cfg: &LoomBuildConfig,
    product_key: &str,
    version: &str,
    brand_color: &str,
) -> String {
    let css = minified_base_css().replace("#3b82f6", brand_color);

    let svg_opt = read_product_favicon_svg(cfg).and_then(|b| String::from_utf8(b).ok());
    let (rich, logo_inner) = match svg_opt {
        Some(svg) => {
            let is_rich = is_rich_logo_svg(&svg);
            let html = render_logo_inner(&svg, is_rich, brand_color);
            (is_rich, html)
        }
        None => (false, String::new()),
    };

    let shell_logo_cls = if rich { "ss-shell-logo ss-shell-logo--rich" } else { "ss-shell-logo" };
    let logo_box_cls = if rich { "ss-logo-box ss-logo-box--rich" } else { "ss-logo-box" };
    let safe_title = if product_key.is_empty() { "loom-app" } else { product_key };
    let quote_queue = splash_quotes::pick_splash_quote_queue(6);
    let initial_quote_html = splash_quotes::escape_html_text(
        quote_queue.first().map(String::as_str).unwrap_or("Loading..."),
    );
    let client_js = build_splash_client_script(safe_title, brand_color, &quote_queue);

    format!(
        r#"  <style id="xm-splash-style">{css}</style>
  <script id="xm-splash-platform-probe">{PLATFORM_PROBE_JS}</script>
  <div id="xm-static-splash" data-tauri-drag-region="deep">
    <div id="xm-splash-shell-bar" data-tauri-drag-region="deep">
      <div class="ss-shell-start">
        <div class="{shell_logo_cls}" style="color:{brand_color}">{logo_inner}</div>
        <span>{safe_title}</span>
        <span class="ss-shell-version">v{version}</span>
      </div>
      <div class="ss-shell-controls" data-tauri-drag-region="false">
        <div class="ss-shell-btn ss-min" onclick="window.__XM_WIN_CTRL__&&window.__XM_WIN_CTRL__('minimize')"><svg width="17.27" height="17.27" viewBox="0 0 32 32" fill="none" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M8 15h16v2H8z"/></svg></div>
        <div class="ss-shell-btn ss-max" onclick="window.__XM_WIN_CTRL__&&window.__XM_WIN_CTRL__('maximize')"><svg width="17.27" height="17.27" viewBox="0 0 32 32" fill="none" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M26 4H6a2 2 0 0 0-2 2v20a2 2 0 0 0 2 2h20a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2m0 22H6V6h20Z"/></svg></div>
        <div class="ss-shell-btn ss-close" onclick="window.__XM_WIN_CTRL__&&window.__XM_WIN_CTRL__('close')"><svg width="19.2" height="19.2" viewBox="0 0 32 32" fill="none" xmlns="http://www.w3.org/2000/svg"><path fill="currentColor" d="M24 9.4L22.6 8L16 14.6L9.4 8L8 9.4l6.6 6.6L8 22.6L9.4 24l6.6-6.6l6.6 6.6l1.4-1.4l-6.6-6.6L24 9.4z"/></svg></div>
      </div>
    </div>
    <div class="ss-logo-wrap">
      <div class="{logo_box_cls}" style="color:{brand_color}">{logo_inner}</div>
      <div class="ss-ping"></div>
    </div>
    <div class="ss-title">{safe_title}</div>
    <div class="ss-version">v{version}</div>
    <div class="ss-progress"><div class="ss-bar"></div></div>
    <div class="ss-status" id="ss-status"><span class="ss-status-item is-peak" data-fluid-id="fluid-init" style="left:50%;opacity:1;transition:opacity 0.32s ease;">{initial_quote_html}</span></div>
  </div>
  <script id="xm-splash-runtime">{client_js}</script>
"#
    )
}

fn build_splash_client_script(product_key: &str, brand_color: &str, quote_queue: &[String]) -> String {
    let key_json = serde_json::to_string(product_key).unwrap_or_else(|_| "\"loom-app\"".into());
    let brand_json = serde_json::to_string(brand_color).unwrap_or_else(|_| "\"#EA580C\"".into());
    let quotes_json = serde_json::to_string(quote_queue).unwrap_or_else(|_| "[]".into());
    format!(
        r#"(function(){{try{{var w=window,d=document,pk={key_json},bc={brand_json},qs={quotes_json};if(bc)d.documentElement.style.setProperty('--splash-brand',bc);if(w.__XM_IS_DIALOG__){{var s0=d.getElementById('xm-static-splash');if(s0)s0.remove();var st0=d.getElementById('xm-splash-style');if(st0)st0.remove();return;}}if(pk&&localStorage.getItem('xm_window_transparent_mode')==='true'){{var isAc=localStorage.getItem('xm_window_transparency_style')==='acrylic';var b=Number(localStorage.getItem('xm_window_transparency_blur')||'40');b=isFinite(b)?Math.min(100,Math.max(0,b)):40;var a=b>0?((b/100)*(isAc?0.75:0.4)).toFixed(3):'0';d.documentElement.style.setProperty('--xm-transparent-overlay-alpha',a);d.documentElement.classList.add('window-transparent-active',isAc?'window-transparent-acrylic':'window-transparent-crystal');var sp=d.getElementById('xm-static-splash');if(sp){{sp.classList.add('window-transparent-active');sp.style.background='transparent';}}}}var qi=0;try{{var lk='xm_splash_last_quote',last=localStorage.getItem(lk);if(qs.length>1&&last===qs[0])qi=1;if(qs[qi])localStorage.setItem(lk,qs[qi]);}}catch(e){{}}var setStatus=function(txt,fade){{var c=d.getElementById('ss-status');if(!c)return;var it=c.querySelector('.ss-status-item');if(!it)return;if(!fade){{it.textContent=String(txt||'');return;}}it.style.opacity='0';setTimeout(function(){{it.textContent=String(txt||'');it.style.opacity='1';}},220);}};if(qs[qi])setStatus(qs[qi],false);w.__XM_WIN_CTRL__=function(act){{try{{var inv=w.__TAURI_INTERNALS__&&typeof w.__TAURI_INTERNALS__.invoke==='function'?w.__TAURI_INTERNALS__.invoke.bind(w.__TAURI_INTERNALS__):null;if(!inv)return;if(act==='minimize')inv('plugin:window|minimize');else if(act==='maximize')inv('plugin:window|toggle_maximize');else if(act==='close')inv('plugin:window|close');}}catch(e){{}}}};w.__XM_UPDATE_STATUS__=function(txt){{w.__XM_STATUS_CUSTOM__=true;setStatus(txt,true);}};var rot=qs.length>1?setInterval(function(){{var s=d.getElementById('xm-static-splash');if(!s||s.classList.contains('fade-out')||w.__XM_STATUS_CUSTOM__===true){{clearInterval(rot);return;}}qi=(qi+1)%qs.length;setStatus(qs[qi],true);}},5000):null;var done=false;w.__XM_DISMISS_SPLASH__=function(){{if(done)return;done=true;if(rot)clearInterval(rot);var s=d.getElementById('xm-static-splash');if(!s){{var st=d.getElementById('xm-splash-style');if(st)st.remove();return;}}s.classList.add('fade-out');setTimeout(function(){{if(s.parentNode)s.parentNode.removeChild(s);var st=d.getElementById('xm-splash-style');if(st)st.remove();}},220);}};var dismiss=function(){{if(w.__XM_SPLASH_HOLD__===true)return;w.__XM_DISMISS_SPLASH__();}};var bind=function(){{var r=d.getElementById('root')||d.getElementById('app');if(!r)return;if(r.children.length>0){{dismiss();return;}}new MutationObserver(function(_,o){{if(r.children.length>0){{o.disconnect();requestAnimationFrame(dismiss);}}}}).observe(r,{{childList:true}});}};if(d.readyState==='loading')d.addEventListener('DOMContentLoaded',bind,{{once:true}});else bind();setTimeout(function(){{if(!done&&w.__XM_SPLASH_HOLD__!==true)w.__XM_DISMISS_SPLASH__();}},4500);}}catch(e){{}}}})();"#
    )
}

fn encode_svg_data_uri(svg: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let compact = svg.replace('\r', "").replace('\n', "");
    let mut out = String::with_capacity(compact.len() * 2);
    for &b in compact.trim().as_bytes() {
        let keep = b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')');
        if keep {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}
