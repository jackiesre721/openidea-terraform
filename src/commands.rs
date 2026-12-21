//! Terraform CLI workflow commands: validate, fmt, outputs, workspaces, the
//! first-run hint and bug report generation.

use crate::util::{
    first_line, host_env_detail, now_secs, percent_encode, storage_get, terraform_args, terraform_command, tf_error,
    truncate,
};
use crate::{STORE_HINT_SHOWN, STORE_VALIDATE_FILES, TerraformTools};
use openidea_plugin::host::{self, ProcessOptions};
use openidea_plugin::{
    ContentTab, Diagnostic, Error, Invocation, NotificationAction, NotificationLevel, PickItem, Position, Project,
    Range, Severity,
};
use serde_json::Value;
use std::path::Path;

impl TerraformTools {
    pub(crate) fn run_validate(&self, project: &Project, module_rel: &str) -> Result<Option<String>, Error> {
        let _task = host::begin_task("Terraform: validate", false);
        let cmd = terraform_command(module_rel, &["validate", "-json"]);
        let out = host::run_captured(
            &cmd,
            Some(project),
            None,
            Some(ProcessOptions { max_output_bytes: Some(16 << 20), buffer_bytes: None }),
        )
        .map_err(tf_error)?;
        let text = out.stdout.trim();
        let parsed: Value = match serde_json::from_str(text) {
            Ok(value) => value,
            Err(error) => {
                let stderr = out.stderr.trim();
                let detail = if stderr.is_empty() {
                    format!("terraform validate did not return JSON ({error})")
                } else {
                    format!("terraform validate failed: {}", truncate(stderr, 400))
                };
                return Err(Error::Failed(detail));
            }
        };
        let root = project.root()?;
        let module_root =
            if module_rel.is_empty() { Path::new(&root).to_path_buf() } else { Path::new(&root).join(module_rel) };
        let mut grouped: std::collections::BTreeMap<String, Vec<Diagnostic>> = std::collections::BTreeMap::new();
        let mut errors = 0u32;
        let mut warnings = 0u32;
        if let Some(diagnostics) = parsed.get("diagnostics").and_then(Value::as_array) {
            for item in diagnostics {
                let severity_name = item.get("severity").and_then(Value::as_str).unwrap_or("error");
                match severity_name {
                    "warning" => warnings += 1,
                    "error" => errors += 1,
                    _ => {}
                }
                let Some(range) = item.get("range") else { continue };
                let filename = range.get("filename").and_then(Value::as_str).unwrap_or("");
                if filename.is_empty() {
                    continue;
                }
                let path = if Path::new(filename).is_absolute() {
                    filename.to_owned()
                } else {
                    module_root.join(filename.trim_start_matches("./")).to_string_lossy().into_owned()
                };
                let line = range.pointer("/start/line").and_then(Value::as_u64).unwrap_or(1).saturating_sub(1) as u32;
                let column =
                    range.pointer("/start/column").and_then(Value::as_u64).unwrap_or(1).saturating_sub(1) as u32;
                let end_line = range.pointer("/end/line").and_then(Value::as_u64).unwrap_or(1).saturating_sub(1) as u32;
                let end_column =
                    range.pointer("/end/column").and_then(Value::as_u64).unwrap_or(1).saturating_sub(1) as u32;
                let summary = item.get("summary").and_then(Value::as_str).unwrap_or("Terraform validation");
                let detail = item.get("detail").and_then(Value::as_str).unwrap_or("");
                let message = if detail.is_empty() { summary.to_owned() } else { format!("{summary}: {detail}") };
                let severity = match severity_name {
                    "warning" => Severity::Warning,
                    "error" => Severity::Error,
                    _ => Severity::Info,
                };
                let mut diagnostic = Diagnostic::new(
                    Range::new(Position::new(line, column), Position::new(end_line.max(line), end_column)),
                    severity,
                    message,
                );
                diagnostic.code = Some(summary.to_owned());
                diagnostic.source = Some("terraform validate".into());
                grouped.entry(path).or_default().push(diagnostic);
            }
        }

        // Replace this plugin's previous diagnostics, clearing files that are fixed.
        let previous: Vec<String> =
            storage_get(STORE_VALIDATE_FILES).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        for old in &previous {
            if !grouped.contains_key(old) {
                let _ = host::publish_diagnostics(old, &[]);
            }
        }
        for (path, items) in &grouped {
            host::publish_diagnostics(path, items)?;
        }
        let paths: Vec<&String> = grouped.keys().collect();
        if let Ok(text) = serde_json::to_string(&paths) {
            let _ = host::storage::set(STORE_VALIDATE_FILES, &text);
        }

        let (level, body) = if errors > 0 {
            (NotificationLevel::Error, format!("{errors} error(s), {warnings} warning(s) — see Problems"))
        } else if warnings > 0 {
            (NotificationLevel::Warning, format!("Configuration is valid with {warnings} warning(s) — see Problems"))
        } else {
            (NotificationLevel::Info, "Configuration is valid.".to_owned())
        };
        host::notify(level, "Terraform validate", &body);
        Ok(Some(body))
    }

    pub(crate) fn run_fmt(
        &self,
        project: &Project,
        project_root: &str,
        editor_path: Option<String>,
    ) -> Result<Option<String>, Error> {
        let _task = host::begin_task("Terraform: format", false);
        let mut args: Vec<String> = vec!["fmt".into()];
        let mut targeted = false;
        if let Some(path) = editor_path.as_deref() {
            let looks_terraform = path.ends_with(".tf") || path.ends_with(".tfvars") || path.ends_with(".tofu");
            if looks_terraform && let Ok(relative) = Path::new(path).strip_prefix(project_root) {
                let relative = relative.to_string_lossy().replace('\\', "/");
                if !relative.is_empty() && !relative.starts_with("..") {
                    args.push(relative);
                    targeted = true;
                }
            }
        }
        if !targeted {
            args.push("-recursive".into());
        }
        let out = project.run_process("terraform", &args, None).map_err(tf_error)?;
        if out.status != Some(0) {
            let err = out.stderr.trim();
            return Err(Error::Failed(if err.is_empty() {
                "terraform fmt failed".into()
            } else {
                format!("terraform fmt failed: {}", truncate(err, 400))
            }));
        }
        let changed = out.stdout.trim();
        let body = if changed.is_empty() {
            "All files are already formatted.".to_owned()
        } else {
            format!("Formatted: {}", truncate(&changed.replace('\n', ", "), 600))
        };
        host::notify(NotificationLevel::Info, "Terraform fmt", &body);
        Ok(Some(body))
    }

    pub(crate) fn run_outputs(&self, project: &Project, module_rel: &str) -> Result<Option<String>, Error> {
        let _task = host::begin_task("Terraform: outputs", false);
        let args = terraform_args(module_rel, &["output", "-json"]);
        let out = project.run_process("terraform", &args, None).map_err(tf_error)?;
        if out.status != Some(0) {
            let err = out.stderr.trim();
            return Err(Error::Failed(format!(
                "terraform output failed: {}",
                truncate(if err.is_empty() { "unknown error" } else { err }, 400)
            )));
        }
        let text = out.stdout.trim();
        if text.is_empty() {
            host::notify(NotificationLevel::Info, "Terraform output", "No outputs are defined.");
            return Ok(None);
        }
        let content = match serde_json::from_str::<Value>(text) {
            Ok(value) => serde_json::to_string_pretty(&value).unwrap_or_else(|_| text.to_owned()),
            Err(_) => text.to_owned(),
        };
        host::open_content_tab(&ContentTab {
            key: "terraform-output".into(),
            title: "terraform output".into(),
            file_name: Some("terraform-output.json".into()),
            language: Some("json".into()),
            content,
            read_only: true,
            actions: Vec::new(),
        })?;
        Ok(None)
    }

    pub(crate) fn select_workspace(&self, project: &Project, module_rel: &str) -> Result<Option<String>, Error> {
        let _task = host::begin_task("Terraform: workspaces", false);
        let list_args = terraform_args(module_rel, &["workspace", "list"]);
        let out = project.run_process("terraform", &list_args, None).map_err(tf_error)?;
        if out.status != Some(0) {
            let err = out.stderr.trim();
            return Err(Error::Failed(format!(
                "terraform workspace list failed: {}",
                truncate(if err.is_empty() { "unknown error" } else { err }, 400)
            )));
        }
        let mut items: Vec<PickItem> = Vec::new();
        for line in out.stdout.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let current = line.starts_with('*');
            let name = line.trim_start_matches('*').trim();
            if name.is_empty() {
                continue;
            }
            let item = PickItem::new(name, name);
            items.push(if current { item.description("current") } else { item });
        }
        if items.is_empty() {
            host::notify(NotificationLevel::Info, "Terraform workspace", "No workspaces found.");
            return Ok(None);
        }
        let Some(chosen) = host::pick("Select Terraform workspace", &items)? else {
            return Err(Error::Cancelled);
        };
        let select_args = terraform_args(module_rel, &["workspace", "select", chosen.as_str()]);
        let out = project.run_process("terraform", &select_args, None).map_err(tf_error)?;
        if out.status != Some(0) {
            let err = out.stderr.trim();
            host::notify(NotificationLevel::Error, "Terraform workspace", &truncate(err, 400));
            return Err(Error::Failed(format!("terraform workspace select failed: {}", truncate(err, 400))));
        }
        let body = format!("Switched to workspace {chosen}.");
        host::notify(NotificationLevel::Info, "Terraform workspace", &body);
        Ok(Some(body))
    }

    /// A one-off hint (at most every 12 hours) so the plugin is discoverable
    /// the first time a Terraform file activates it.
    pub(crate) fn hint_once(&self) {
        let now = now_secs();
        let last = storage_get(STORE_HINT_SHOWN).and_then(|value| value.parse::<u64>().ok()).unwrap_or(0);
        if now.saturating_sub(last) < 12 * 60 * 60 {
            return;
        }
        let zh = host::locale().to_lowercase().starts_with("zh");
        let (title, body, plan_label, view_label) = if zh {
            (
                "Terraform 工具已就绪",
                "补全、跳转、悬停文档和实时诊断由 Terraform Language Server 提供；若属性补全不完整，请先执行 Terraform: Init 下载 provider schema。点击编辑器标签栏的 ▶ 或下方按钮可生成计划并可视化。",
                "生成计划并可视化",
                "打开架构视图",
            )
        } else {
            (
                "Terraform Tools is ready",
                "Completion, navigation, hover docs and live diagnostics come from the Terraform Language Server. If provider attributes are missing, run Terraform: Init to download provider schemas. Use the buttons below or the ▶ button in the editor tab bar to plan and visualize.",
                "Plan & Visualize",
                "Show Architecture",
            )
        };
        let actions =
            [NotificationAction::new(plan_label, "plan-visualize"), NotificationAction::new(view_label, "visualize")];
        if host::notify_with_actions(NotificationLevel::Info, title, body, &actions).is_ok() {
            let _ = host::storage::set(STORE_HINT_SHOWN, &now.to_string());
        }
    }

    pub(crate) fn generate_bug_report(&self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let Some(problem) = host::input(
            "Terraform: Generate Bug Report — describe the problem",
            Some("What went wrong while editing Terraform?"),
        )?
        else {
            return Err(Error::Cancelled);
        };
        let problem = problem.trim();
        let mut terraform = "not available (Terraform CLI not started)".to_owned();
        if let Some(project) = ctx.project()
            && let Ok(out) = project.run_process("terraform", &["version".into()], None)
            && out.status == Some(0)
            && let Some(line) = out.stdout.lines().next()
        {
            terraform = line.trim().to_owned();
        }
        let plugin_version = env!("CARGO_PKG_VERSION");
        let locale = host::locale();
        let title = format!("Terraform Tools: {}", first_line(problem, 72));
        let body = format!(
            "### Problem description\n\n{problem}\n\n### Environment\n\n- Plugin: `jackiesre721.terraform` {plugin_version}\n- IDE locale: {locale}\n- Platform: {}/{} {}\n- Terraform CLI: {terraform}\n- Language server: terraform-ls (see Settings › Tools)\n\n### Steps to reproduce\n\n1. \n2. \n\n### Expected vs actual\n\n",
            std::env::consts::OS,
            std::env::consts::ARCH,
            host_env_detail()
        );
        let url = format!(
            "https://github.com/l0ng-ai/openidea/issues/new?title={}&body={}",
            percent_encode(&title),
            percent_encode(&body)
        );
        host::open_url(&url)?;
        Ok(Some("Opened a pre-filled bug report in your browser.".to_owned()))
    }

    pub(crate) fn new_workspace(&self, project: &Project, module_rel: &str) -> Result<Option<String>, Error> {
        let Some(name) = host::input("New Terraform workspace name", None)? else {
            return Err(Error::Cancelled);
        };
        let name = name.trim();
        if name.is_empty() || name.starts_with('-') || name.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(Error::Invalid("Workspace names cannot be empty, start with '-' or contain spaces.".into()));
        }
        let _task = host::begin_task("Terraform: new workspace", false);
        let args = terraform_args(module_rel, &["workspace", "new", name]);
        let out = project.run_process("terraform", &args, None).map_err(tf_error)?;
        if out.status != Some(0) {
            let err = out.stderr.trim();
            host::notify(NotificationLevel::Error, "Terraform workspace", &truncate(err, 400));
            return Err(Error::Failed(format!("terraform workspace new failed: {}", truncate(err, 400))));
        }
        let body = format!("Created and switched to workspace {name}.");
        host::notify(NotificationLevel::Info, "Terraform workspace", &body);
        Ok(Some(body))
    }
}
