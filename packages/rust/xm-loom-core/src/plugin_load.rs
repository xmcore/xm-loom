//! `LoomUnifiedPlugin::load` 专用资源与样式加载解耦模块（保持单文件 ≤ 300 行）

use crate::config::LoomBuildConfig;
use crate::icons::{compile_css_module, read_css_with_inline_imports};
use crate::plugin::BuildRuntimeState;
use arcstr::ArcStr;
use rolldown_common::ModuleType;
use rolldown_plugin::{HookLoadOutput, HookLoadReturn};
use std::fs;
use std::path::Path;

pub const VIRTUAL_CSS_ID: &str = "\0loom:virtual.css";
pub const ECO_SNAP_ENTRY_ID: &str = "\0loom:eco-snap-entry.ts";
pub const ECO_SNAP_NOOP_ID: &str = "\0loom:eco-snap-noop.ts";
pub const SPATIAL_BOOT_ENTRY_ID: &str = "\0loom:spatial-boot-entry.ts";
pub const STREAM_STUB_ID: &str = "\0loom:stream-stub";
pub const RAW_PREFIX: &str = "\0loom-raw:";
pub const URL_PREFIX: &str = "\0loom-url:";

pub fn load_special_module(
    id: &str,
    cfg: &LoomBuildConfig,
    state: &BuildRuntimeState,
) -> HookLoadReturn {
    if id == VIRTUAL_CSS_ID {
        return Ok(Some(HookLoadOutput {
            code: ArcStr::from("/* xm-loom virtual css emitted in bundle */"),
            module_type: Some(ModuleType::Js),
            ..Default::default()
        }));
    }
    if id == ECO_SNAP_ENTRY_ID {
        return Ok(Some(HookLoadOutput {
            code: ArcStr::from("import { claimEcoSnapWindowBoot } from '@xm/shell/eco-snap-boot';\nvoid claimEcoSnapWindowBoot();\n"),
            module_type: Some(ModuleType::Ts),
            ..Default::default()
        }));
    }
    if id == SPATIAL_BOOT_ENTRY_ID {
        return Ok(Some(HookLoadOutput {
            code: ArcStr::from("import { claimDesktopShellBoot } from '@xm/shell';\nvoid claimDesktopShellBoot();\n"),
            module_type: Some(ModuleType::Ts),
            ..Default::default()
        }));
    }
    if id == ECO_SNAP_NOOP_ID {
        return Ok(Some(HookLoadOutput {
            code: ArcStr::from("export const PRODUCT_MATRIX=[];export const XM_INFRA={};export async function downloadAndRevealFile(){return null;}export async function openExternalUrl(u){if(typeof window!=='undefined'&&u)window.open(u,'_blank','noopener,noreferrer');}export async function pushEcoSnapPrefsToCloud(){}export default {};\n"),
            module_type: Some(ModuleType::Js),
            ..Default::default()
        }));
    }
    if id == STREAM_STUB_ID {
        return Ok(Some(HookLoadOutput {
            code: ArcStr::from("export class Duplex{constructor(){}}export default {Duplex};"),
            module_type: Some(ModuleType::Js),
            ..Default::default()
        }));
    }
    if let Some(raw_path) = id.strip_prefix(RAW_PREFIX) {
        let text = fs::read_to_string(raw_path)?;
        return Ok(Some(HookLoadOutput {
            code: ArcStr::from(format!("export default {};", serde_json::to_string(&text)?)),
            module_type: Some(ModuleType::Js),
            ..Default::default()
        }));
    }
    if let Some(url_path) = id.strip_prefix(URL_PREFIX) {
        let p = Path::new(url_path);
        let bytes = fs::read(p)?;
        let hash = &blake3::hash(&bytes).to_hex()[..8];
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("asset");
        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("bin");
        let rel = if cfg.enable_security {
            format!("assets/a-{hash}.{ext}")
        } else {
            format!("assets/{stem}-{hash}.{ext}")
        };
        state.emitted_assets.lock().unwrap().insert(rel.clone(), bytes);
        let url = format!("{}{}", cfg.base, rel);
        return Ok(Some(HookLoadOutput {
            code: ArcStr::from(format!("export default {};", serde_json::to_string(&url)?)),
            module_type: Some(ModuleType::Js),
            ..Default::default()
        }));
    }
    if id.contains("monaco-editor") && id.contains("marked.js") {
        let clean = id.split('?').next().unwrap_or(id);
        if let Ok(content) = fs::read_to_string(clean) {
            let stripped = content
                .lines()
                .filter(|l| !l.trim_start().starts_with("//# sourceMappingURL="))
                .collect::<Vec<_>>()
                .join("\n");
            return Ok(Some(HookLoadOutput {
                code: ArcStr::from(stripped),
                module_type: Some(ModuleType::Js),
                ..Default::default()
            }));
        }
    }
    let clean_id = id.split('?').next().unwrap_or(id);
    if clean_id.ends_with(".css") && !id.starts_with('\0') {
        if let Ok(css_text) = read_css_with_inline_imports(Path::new(clean_id), 0) {
            let (final_css, js_stub) = if clean_id.ends_with(".module.css") {
                compile_css_module(Path::new(clean_id), &css_text)
            } else {
                (css_text, "export default '';".to_string())
            };
            if let Ok(mut chunks) = state.imported_css_chunks.lock() {
                chunks.push(final_css);
            }
            return Ok(Some(HookLoadOutput {
                code: ArcStr::from(js_stub),
                module_type: Some(ModuleType::Js),
                ..Default::default()
            }));
        }
    }
    Ok(None)
}
