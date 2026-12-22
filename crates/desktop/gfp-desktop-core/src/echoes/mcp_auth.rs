use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpInject {
    pub mcp_config_json: String,
}

pub struct McpAuth {
    local_bin: Mutex<Option<PathBuf>>,
    local_version: Mutex<Option<String>>,
    local_plan_bin: Mutex<Option<PathBuf>>,
    local_law_bin: Mutex<Option<PathBuf>>,
    support_root: PathBuf,
}

impl McpAuth {
    pub fn local(support_root: PathBuf) -> Self {
        let me = Self {
            local_bin: Mutex::new(None),
            local_version: Mutex::new(None),
            local_plan_bin: Mutex::new(None),
            local_law_bin: Mutex::new(None),
            support_root,
        };
        me.refresh();
        me
    }

    pub fn refresh(&self) {
        let current_est = self
            .local_bin
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .filter(|p| p.is_file());
        if current_est.is_none() {
            if let Some(bin) = super::mcp_local::resolve_binary(&self.support_root) {
                let version = super::mcp_local::probe_version(&bin);
                if let Some(false) = super::mcp_local::version_ok(version.as_deref()) {
                    tracing::warn!(
                        target: "mcp-auth",
                        "gfp-estimate の版が gfp-app と違う（{} ≠ {}）: {} — 別の場所の古いバイナリを掴んでいる可能性",
                        version.as_deref().unwrap_or("?"),
                        super::mcp_local::APP_VERSION,
                        bin.display()
                    );
                }
                *self.local_version.lock().unwrap_or_else(|e| e.into_inner()) = version;
                *self.local_bin.lock().unwrap_or_else(|e| e.into_inner()) = Some(bin);
            } else {
                *self.local_version.lock().unwrap_or_else(|e| e.into_inner()) = None;
                *self.local_bin.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
        }

        let current_plan = self
            .local_plan_bin
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .filter(|p| p.is_file());
        if current_plan.is_none() {
            *self
                .local_plan_bin
                .lock()
                .unwrap_or_else(|e| e.into_inner()) =
                super::mcp_local::resolve_plan_binary(&self.support_root);
        }

        let current_law = self
            .local_law_bin
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .filter(|p| p.is_file());
        if current_law.is_none() {
            *self.local_law_bin.lock().unwrap_or_else(|e| e.into_inner()) =
                super::mcp_local::resolve_law_binary(&self.support_root);
        }
    }

    pub fn local_plan_binary(&self) -> Option<PathBuf> {
        self.local_plan_bin
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn local_law_binary(&self) -> Option<PathBuf> {
        self.local_law_bin
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn local_binary(&self) -> Option<PathBuf> {
        self.local_bin
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn local_version(&self) -> Option<String> {
        self.local_version
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn inject_for(&self, case_dir: Option<&Path>) -> Option<McpInject> {
        self.refresh();
        let bin = self.local_binary();
        let plan = self.local_plan_binary();
        let law = self.local_law_binary();
        super::mcp_local::inject_available(
            bin.as_deref(),
            plan.as_deref(),
            law.as_deref(),
            &self.support_root,
            case_dir,
        )
    }

    pub fn inject_for_project(&self, case_dir: Option<&Path>) -> anyhow::Result<Option<McpInject>> {
        match super::mcp_local::inject_target(case_dir) {
            super::mcp_local::InjectTarget::Unlinked => Ok(self.inject_for(None)),
            super::mcp_local::InjectTarget::Case(dir) => Ok(self.inject_for(Some(dir))),
            super::mcp_local::InjectTarget::Unmounted(dir) => anyhow::bail!(
                "案件フォルダが見つからないためローカル MCP を接続できません: {}",
                dir.display()
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmounted_project_cannot_fall_back_to_support_store() {
        let temp = tempfile::tempdir().unwrap();
        let missing = temp.path().join("unmounted-case");
        let auth = McpAuth::local(temp.path().to_path_buf());
        assert!(auth.inject_for_project(Some(&missing)).is_err());
        assert!(!missing.exists());
    }

    #[test]
    fn plan_and_law_inject_even_without_estimate_and_pick_up_late_builds() {
        let temp = tempfile::tempdir().unwrap();
        let bin_dir = temp.path().join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let case_dir = temp.path().join("case");
        std::fs::create_dir_all(&case_dir).unwrap();

        let plan_path = bin_dir.join(super::super::mcp_local::PLAN_BIN_NAME);
        std::fs::write(&plan_path, b"stub").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&plan_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let injected = super::super::mcp_local::inject_available(
            None,
            Some(&plan_path),
            None,
            temp.path(),
            Some(&case_dir),
        )
        .expect("gfp-estimate 不在でも gfp-plan 単体で注入できる");
        let parsed: serde_json::Value = serde_json::from_str(&injected.mcp_config_json).unwrap();
        assert!(parsed["mcpServers"]["gfp-plan"].is_object());
        assert!(parsed["mcpServers"]["gfp-estimate"].is_null());
    }
}
