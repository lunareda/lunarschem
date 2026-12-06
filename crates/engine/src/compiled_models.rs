// SPDX-License-Identifier: GPL-3.0-or-later
//! Tier 2 Verilog-A / OpenVAF / OSDI (`sim.veriloga.*`) and Tier 3 XSPICE `.cm`
//! (`sim.xspice.compile`) engine commands with strict native sandboxing and AI exclusion.

#[cfg(not(target_arch = "wasm32"))]
use std::fs::File;
#[cfg(not(target_arch = "wasm32"))]
use std::io::Read as _;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

#[cfg(not(target_arch = "wasm32"))]
use ferroschem_sim::{
    MAX_VERILOGA_BYTES, OpenVafCompiler, OpenVafConfig, XspiceCmCompiler, XspiceCmConfig,
};
use ferroschem_sim::{SimError, generate_osdi_fsym, parse_veriloga_module};
use serde_json::{Value, json};

#[cfg(not(target_arch = "wasm32"))]
use crate::parse_bool_param;
use crate::{EngineError, Session};

impl Session {
    pub(crate) fn cmd_sim_veriloga_inspect(&self, params: &Value) -> Result<Value, EngineError> {
        let source = resolve_veriloga_source(params)?;
        let osdi_path = optional_non_empty_str(params, "osdi_path")?;
        let module = parse_veriloga_module(&source)?;
        let generated_fsym = generate_osdi_fsym(&module, osdi_path.as_deref());
        Ok(json!({
            "module": module,
            "generated_fsym": generated_fsym,
        }))
    }

    pub(crate) fn cmd_sim_veriloga_compile(
        &mut self,
        params: &Value,
    ) -> Result<Value, EngineError> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = params;
            Err(SimError::BackendUnavailable(
                "Verilog-A compilation requires Desktop/CLI or sim-bridge (Local Power Mode)"
                    .to_owned(),
            )
            .into())
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let mut config = OpenVafConfig::default();
            if let Some(bin) = optional_non_empty_str(params, "openvaf_bin")? {
                config.binary = PathBuf::from(bin);
            }
            if let Some(cache) = optional_non_empty_str(params, "cache_dir")? {
                config.cache_dir = PathBuf::from(cache);
            }
            let compiler = OpenVafCompiler::with_config(config);

            let compiled = if let Some(path_str) = optional_non_empty_str(params, "path")? {
                compiler.compile_file(&PathBuf::from(path_str))?
            } else {
                let source = match params.get("source") {
                    Some(v) => v.as_str().ok_or_else(|| {
                        EngineError::InvalidParams("`source` must be a string".into())
                    })?,
                    None => {
                        return Err(EngineError::InvalidParams(
                            "expected `source` or `path` parameter".into(),
                        ));
                    }
                };
                let filename = optional_non_empty_str(params, "filename")?
                    .unwrap_or_else(|| "model.va".to_owned());
                compiler.compile_source(source, &filename)?
            };

            let osdi_path_str = compiled.osdi_path.to_string_lossy().into_owned();
            if !self
                .script_runtime
                .config
                .sim
                .osdi_libs
                .iter()
                .any(|p| p == &osdi_path_str)
            {
                self.script_runtime
                    .config
                    .sim
                    .osdi_libs
                    .push(osdi_path_str.clone());
            }

            let generated_fsym = generate_osdi_fsym(&compiled.module, Some(&osdi_path_str));
            let register_symbol = parse_bool_param(params, "register_symbol", false)?;
            let mut registered_symbol: Option<String> = None;
            if register_symbol {
                let sym_name = optional_non_empty_str(params, "symbol_name")?
                    .unwrap_or_else(|| format!("osdi/{}.fsym", compiled.module.name));
                let sym = ferroschem_format::parse_symbol(&generated_fsym)?;
                self.library.insert_symbol(&sym_name, sym);
                registered_symbol = Some(sym_name);
            }

            self.bump_revision();
            Ok(json!({
                "module": compiled.module,
                "osdi_path": osdi_path_str,
                "cache_key": compiled.cache_key,
                "cache_hit": compiled.cache_hit,
                "openvaf_version": compiled.openvaf_version,
                "compiler_log": compiled.compiler_log,
                "generated_fsym": generated_fsym,
                "registered_symbol": registered_symbol,
            }))
        }
    }

    pub(crate) fn cmd_sim_xspice_compile(&mut self, params: &Value) -> Result<Value, EngineError> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = params;
            Err(SimError::BackendUnavailable(
                "XSPICE .cm compilation requires Desktop or CLI".to_owned(),
            )
            .into())
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let path = optional_non_empty_str(params, "path")?.ok_or_else(|| {
                EngineError::InvalidParams("missing string parameter `path`".into())
            })?;
            let name = optional_non_empty_str(params, "name")?.ok_or_else(|| {
                EngineError::InvalidParams("missing string parameter `name`".into())
            })?;
            let allowed_arr = params
                .get("allowed_dirs")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    EngineError::InvalidParams("missing array parameter `allowed_dirs`".into())
                })?;
            let mut allowed_dirs = Vec::with_capacity(allowed_arr.len());
            for (idx, item) in allowed_arr.iter().enumerate() {
                let dir = item
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| {
                        EngineError::InvalidParams(format!(
                            "`allowed_dirs[{idx}]` must be a non-empty string"
                        ))
                    })?;
                allowed_dirs.push(PathBuf::from(dir));
            }

            let mut config = XspiceCmConfig {
                allowed_source_dirs: allowed_dirs,
                ..XspiceCmConfig::default()
            };
            if let Some(compiler_bin) = optional_non_empty_str(params, "compiler")? {
                config.compiler = PathBuf::from(compiler_bin);
            }
            if let Some(cache) = optional_non_empty_str(params, "cache_dir")? {
                config.cache_dir = PathBuf::from(cache);
            }

            let compiler = XspiceCmCompiler::with_config(config);
            let compiled = compiler.compile_source_file(&PathBuf::from(path), &name)?;
            let cm_path_str = compiled.cm_path.to_string_lossy().into_owned();
            if !self
                .script_runtime
                .config
                .sim
                .codemodels
                .iter()
                .any(|p| p == &cm_path_str)
            {
                self.script_runtime
                    .config
                    .sim
                    .codemodels
                    .push(cm_path_str.clone());
            }

            self.bump_revision();
            Ok(json!({
                "name": compiled.name,
                "cm_path": cm_path_str,
                "cache_key": compiled.cache_key,
                "cache_hit": compiled.cache_hit,
                "compiler_log": compiled.compiler_log,
            }))
        }
    }
}

fn optional_non_empty_str(params: &Value, key: &str) -> Result<Option<String>, EngineError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| Some(s.to_owned()))
            .ok_or_else(|| {
                EngineError::InvalidParams(format!("`{key}` must be a non-empty string"))
            }),
    }
}

fn resolve_veriloga_source(params: &Value) -> Result<String, EngineError> {
    if let Some(src) = params.get("source") {
        if !src.is_null() {
            let s = src
                .as_str()
                .ok_or_else(|| EngineError::InvalidParams("`source` must be a string".into()))?;
            return Ok(s.to_owned());
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    if let Some(path_str) = optional_non_empty_str(params, "path")? {
        let path = PathBuf::from(&path_str);
        let file = File::open(&path)
            .map_err(|e| EngineError::InvalidParams(format!("failed to open `{path_str}`: {e}")))?;
        let mut buf = Vec::new();
        file.take(MAX_VERILOGA_BYTES.saturating_add(1) as u64)
            .read_to_end(&mut buf)
            .map_err(|e| EngineError::InvalidParams(format!("failed to read `{path_str}`: {e}")))?;
        if buf.len() > MAX_VERILOGA_BYTES {
            return Err(
                SimError::LimitExceeded("Verilog-A source exceeds MAX_VERILOGA_BYTES").into(),
            );
        }
        return String::from_utf8(buf)
            .map_err(|_| EngineError::InvalidParams(format!("`{path_str}` must be valid UTF-8")));
    }

    Err(EngineError::InvalidParams(
        "expected `source` string (or native `path`)".into(),
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use crate::{EngineError, Session};

    const VA_RES: &str = r#"
module va_res(p, m);
  inout p, m;
  electrical p, m;
  parameter real r = 2k;
  analog I(p, m) <+ V(p, m) / r;
endmodule
"#;

    #[test]
    fn veriloga_inspect_generates_osdi_fsym_and_netlists_device_and_model_card()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut s = Session::new();
        let inspected = s.execute(
            "sim.veriloga.inspect",
            &json!({ "source": VA_RES, "osdi_path": "/cache/va_res.osdi" }),
        )?;
        assert_eq!(inspected["module"]["name"], json!("va_res"));
        let fsym_text = inspected["generated_fsym"]
            .as_str()
            .ok_or("missing generated_fsym")?;

        s.execute(
            "lib.register_symbol",
            &json!({ "name": "osdi/va_res.fsym", "text": fsym_text }),
        )?;
        s.execute(
            "sch.instance.place",
            &json!({
                "symbol": "osdi/va_res.fsym",
                "pos": [100.0, 0.0],
                "props": { "name": "N1", "model": "my_va_res", "r": "4k" }
            }),
        )?;
        // Connect p=(-50,0)->(50,0) and m=(50,0)->(150,0).
        s.execute(
            "sch.wire.add",
            &json!({ "a": [10.0, 0.0], "b": [50.0, 0.0], "lab": "IN" }),
        )?;
        s.execute(
            "sch.wire.add",
            &json!({ "a": [150.0, 0.0], "b": [190.0, 0.0], "lab": "0" }),
        )?;

        let netlist = s.execute("netlist.spice", &json!({ "top_name": "va_top" }))?;
        let spice = netlist["spice"].as_str().ok_or("missing spice")?;
        assert!(
            spice.contains("N1 IN 0 my_va_res"),
            "unexpected spice:\n{spice}"
        );
        assert!(
            spice.contains(".model my_va_res va_res r=4k"),
            "unexpected spice:\n{spice}"
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn compile_commands_stage_pre_osdi_and_codemodel_and_script_blocks_them()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("ferroschem-eng-cm-{}", std::process::id()));
        fs::create_dir_all(&dir)?;

        let mock_opv = dir.join("mock_opv.sh");
        fs::write(
            &mock_opv,
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"OpenVAF 23.5\"; exit 0; fi\nout=\"\"\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then shift; out=\"$1\"; fi; shift; done\nprintf \"OSDI\" > \"$out\"\n",
        )?;
        fs::set_permissions(&mock_opv, fs::Permissions::from_mode(0o755))?;

        let mock_cc = dir.join("mock_cc.sh");
        fs::write(
            &mock_cc,
            "#!/bin/sh\nout=\"\"\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then shift; out=\"$1\"; fi; shift; done\nprintf \"CM\" > \"$out\"\n",
        )?;
        fs::set_permissions(&mock_cc, fs::Permissions::from_mode(0o755))?;

        let cm_src_dir = dir.join("csrc");
        fs::create_dir_all(&cm_src_dir)?;
        let cm_src = cm_src_dir.join("gain.c");
        fs::write(&cm_src, "void gain(void) {}\n")?;

        let mut s = Session::new();
        let va_res = s.execute(
            "sim.veriloga.compile",
            &json!({
                "source": VA_RES,
                "openvaf_bin": mock_opv.to_string_lossy(),
                "cache_dir": dir.join("osdi_cache").to_string_lossy(),
                "register_symbol": true,
            }),
        )?;
        assert_eq!(va_res["registered_symbol"], json!("osdi/va_res.fsym"));

        let cm_res = s.execute(
            "sim.xspice.compile",
            &json!({
                "path": cm_src.to_string_lossy(),
                "name": "my_cm",
                "allowed_dirs": [cm_src_dir.to_string_lossy()],
                "compiler": mock_cc.to_string_lossy(),
                "cache_dir": dir.join("cm_cache").to_string_lossy(),
            }),
        )?;
        assert_eq!(cm_res["name"], json!("my_cm"));

        let prepared = s.execute("sim.prepare", &Value::Null)?;
        let init = prepared["spiceinit"].as_str().unwrap_or("");
        assert!(init.contains("pre_osdi "), "missing pre_osdi:\n{init}");
        assert!(init.contains("codemodel "), "missing codemodel:\n{init}");
        assert_eq!(prepared["osdi_libs"].as_array().map(Vec::len), Some(1));
        assert_eq!(prepared["codemodels"].as_array().map(Vec::len), Some(1));

        let script_blocked = s.execute(
            "script.eval",
            &json!({
                "lang": "lua",
                "code": "return pcall(ferroschem.exec, 'sim.xspice.compile', {})"
            }),
        )?;
        assert_eq!(script_blocked["result"], json!(false));

        let batch_blocked = s.execute(
            "edit.batch",
            &json!({
                "label": "bad",
                "commands": [{ "id": "sim.veriloga.compile", "params": {} }]
            }),
        );
        assert!(matches!(batch_blocked, Err(EngineError::InvalidParams(_))));

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
