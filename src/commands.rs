//! Terraform CLI workflow commands: validate, fmt, outputs, workspaces, the
//! first-run hint and bug report generation.

use crate::util::{
    describe, first_line, host_env_detail, now_secs, percent_encode, storage_get, terraform_args, terraform_command,
    tf_error, truncate,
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

    /// Read-only health report for one module: CLI, init, workspace, plan
    /// freshness, validation and backend/state. Never changes state.
    pub(crate) fn check_health(&self, project: &Project, module_rel: &str) -> Result<Option<String>, Error> {
        let _task = host::begin_task("Terraform: module health", false);
        let zh = host::locale().to_lowercase().starts_with("zh");
        let t = |en: &str, cn: &str| if zh { cn.to_owned() } else { en.to_owned() };
        let state = crate::status::module_state(project, module_rel);
        let module = if module_rel.is_empty() { "." } else { module_rel };
        let mut checks: Vec<(&'static str, String, String)> = Vec::new();

        // Terraform CLI availability and version.
        let mut cli_ok = false;
        match project.run_process("terraform", &["version".into(), "-json".into()], None) {
            Ok(out) if out.status == Some(0) => {
                let version = serde_json::from_str::<Value>(&out.stdout)
                    .ok()
                    .and_then(|value| value.get("terraform_version").and_then(Value::as_str).map(str::to_owned))
                    .or_else(|| out.stdout.lines().next().map(|line| line.trim().to_owned()))
                    .filter(|text| !text.is_empty())
                    .unwrap_or_else(|| "unknown".into());
                cli_ok = true;
                checks.push(("ok", t("Terraform CLI", "Terraform CLI"), version));
            }
            Ok(out) => {
                let detail = out.stderr.trim();
                checks.push((
                    "fail",
                    t("Terraform CLI", "Terraform CLI"),
                    if detail.is_empty() { t("not runnable", "无法运行") } else { truncate(detail, 300) },
                ));
            }
            Err(error) => {
                checks.push(("fail", t("Terraform CLI", "Terraform CLI"), describe(&error)));
            }
        }

        // Init state and provider lock file.
        let lock_rel = crate::util::module_dir_path(module_rel, ".terraform.lock.hcl");
        let has_lock = project.exists(&lock_rel).unwrap_or(false);
        if state.initialized {
            let detail = if has_lock {
                t("lock file present", "存在 lock 文件")
            } else {
                t(".terraform present", "存在 .terraform")
            };
            checks.push(("ok", t("Initialized", "已初始化"), detail));
        } else {
            checks.push((
                "warn",
                t("Initialized", "已初始化"),
                t("run Terraform: Init for this module", "运行 Terraform: Init 初始化该模块"),
            ));
        }

        // Active workspace.
        checks.push(("ok", t("Workspace", "Workspace"), state.workspace.clone()));

        // Saved plan freshness.
        let plan_check = match (state.has_plan, state.plan_stale) {
            (false, _) => ("warn", t("no saved plan", "没有已保存的计划")),
            (true, true) => ("warn", t("stale: files changed after the plan", "已过期：生成计划后有文件变更")),
            (true, false) => ("ok", t("up to date", "最新")),
        };
        checks.push((plan_check.0, t("Saved plan", "已保存计划"), plan_check.1));
        let ignored = crate::util::plan_is_gitignored(project, module_rel);
        checks.push((
            if ignored { "ok" } else { "warn" },
            t("Plan file gitignored", "计划文件已写入 .gitignore"),
            if ignored {
                t(".openidea.tfplan is ignored by git", ".openidea.tfplan 已被 git 忽略")
            } else {
                t(
                    "add .openidea.tfplan to .gitignore; saved plans can contain sensitive values",
                    "请将 .openidea.tfplan 加入 .gitignore；计划文件可能包含敏感信息",
                )
            },
        ));

        // Backend from the init metadata.
        let backend = project
            .read_file(&crate::util::module_dir_path(module_rel, ".terraform/terraform.tfstate"))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|value| value.pointer("/backend/type").and_then(Value::as_str).map(str::to_owned));
        checks.push((
            "ok",
            t("Backend", "Backend"),
            backend.unwrap_or_else(|| t("local (or not initialized)", "local（或尚未初始化）")),
        ));

        // Local state file presence.
        let state_file = crate::util::module_dir_path(module_rel, "terraform.tfstate");
        let has_state = project.exists(&state_file).unwrap_or(false);
        checks.push((
            if has_state { "ok" } else { "info" },
            t("Local state", "本地状态文件"),
            if has_state {
                t("terraform.tfstate present", "存在 terraform.tfstate")
            } else {
                t("not present (remote backend or not applied yet)", "不存在（远程 backend 或尚未 apply）")
            },
        ));

        // Validation.
        if cli_ok && state.initialized {
            let args = terraform_args(module_rel, &["validate", "-json"]);
            match project.run_process("terraform", &args, None) {
                Ok(out) => match serde_json::from_str::<Value>(out.stdout.trim()) {
                    Ok(value) => {
                        let valid = value.get("valid").and_then(Value::as_bool).unwrap_or(false);
                        let errors = value.get("error_count").and_then(Value::as_u64).unwrap_or(0);
                        let warnings = value.get("warning_count").and_then(Value::as_u64).unwrap_or(0);
                        let (level, detail) = if !valid || errors > 0 {
                            (
                                "fail",
                                if zh {
                                    format!("{errors} 个错误，{warnings} 个警告 — 运行 Terraform: Validate 查看详情")
                                } else {
                                    format!(
                                        "{errors} error(s), {warnings} warning(s) — run Terraform: Validate for details"
                                    )
                                },
                            )
                        } else if warnings > 0 {
                            (
                                "warn",
                                if zh {
                                    format!("有效，但有 {warnings} 个警告")
                                } else {
                                    format!("valid, {warnings} warning(s)")
                                },
                            )
                        } else {
                            ("ok", t("configuration is valid", "配置有效"))
                        };
                        checks.push((level, t("Validation", "校验"), detail));
                    }
                    Err(_) => {
                        let detail = out.stderr.trim();
                        checks.push((
                            "fail",
                            t("Validation", "校验"),
                            if detail.is_empty() {
                                t("terraform validate did not return JSON", "terraform validate 未返回 JSON")
                            } else {
                                truncate(detail, 300)
                            },
                        ));
                    }
                },
                Err(error) => {
                    checks.push(("fail", t("Validation", "校验"), describe(&error)));
                }
            }
        } else {
            checks.push((
                "info",
                t("Validation", "校验"),
                t(
                    "skipped: initialize the module and enable process:terraform",
                    "跳过：请初始化模块并授权 process:terraform",
                ),
            ));
        }

        let fails = checks.iter().filter(|(level, _, _)| *level == "fail").count();
        let warns = checks.iter().filter(|(level, _, _)| *level == "warn").count();
        let badge = |level: &str| match level {
            "ok" => "OK",
            "warn" => "WARN",
            "fail" => "FAIL",
            _ => "INFO",
        };
        let mut report = String::new();
        report.push_str(if zh { "# Terraform 模块健康检查\n\n" } else { "# Terraform module health\n\n" });
        report.push_str(&format!(
            "- {}: `{}`\n- {}: `{}`\n\n",
            t("Module", "模块"),
            module,
            t("Workspace", "Workspace"),
            state.workspace
        ));
        report.push_str(if zh {
            "| 检查项 | 结果 | 详情 |\n| --- | --- | --- |\n"
        } else {
            "| Check | Result | Detail |\n| --- | --- | --- |\n"
        });
        for (level, label, detail) in &checks {
            report.push_str(&format!("| {label} | {} | {} |\n", badge(level), detail.replace('|', "\\|")));
        }
        let title = format!("Terraform health · {module}");
        host::open_content_tab(&ContentTab {
            key: "terraform-health".into(),
            title,
            file_name: Some("terraform-health.md".into()),
            language: Some("markdown".into()),
            content: report,
            read_only: true,
            actions: Vec::new(),
        })?;
        let summary = if fails > 0 {
            (NotificationLevel::Error, format!("{fails} check(s) failed, {warns} warning(s) — see the health tab"))
        } else if warns > 0 {
            (NotificationLevel::Warning, format!("{warns} warning(s) — see the health tab"))
        } else {
            (NotificationLevel::Info, "All health checks passed.".to_owned())
        };
        host::notify(summary.0, "Terraform health", &summary.1);
        Ok(Some(summary.1))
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
        let (content, hidden) = redact_outputs(text);
        host::open_content_tab(&ContentTab {
            key: "terraform-output".into(),
            title: "terraform output".into(),
            file_name: Some("terraform-output.json".into()),
            language: Some("json".into()),
            content,
            read_only: true,
            actions: Vec::new(),
        })?;
        if hidden > 0 {
            let body = if host::locale().to_lowercase().starts_with("zh") {
                format!("已隐藏 {hidden} 个敏感输出值。")
            } else {
                format!("{hidden} sensitive output value(s) hidden.")
            };
            host::notify(NotificationLevel::Info, "Terraform output", &body);
        }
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

/// Multi-line confirmation text for Terraform: Apply, including the target,
/// workspace, plan freshness and a summary of the saved plan when available.
pub(crate) fn apply_prompt(
    module_rel: &str,
    saved: bool,
    model: Option<&crate::plan::GraphModel>,
    state: &crate::status::ModuleState,
    zh: bool,
) -> String {
    let target = if module_rel.is_empty() { if zh { "项目根目录" } else { "project root" } } else { module_rel };
    let mut lines = Vec::new();
    if zh {
        lines.push(if saved {
            "应用已保存的计划？".to_owned()
        } else {
            "直接运行 terraform apply？".to_owned()
        });
        lines.push(String::new());
        lines.push(format!("目标模块: {target}"));
        lines.push(format!("Workspace: {}", state.workspace));
        if saved {
            let freshness = if state.plan_stale { "已过期（生成计划后有文件变更）" } else { "最新" };
            lines.push(format!("计划状态: {freshness}"));
        } else {
            lines.push("未找到已保存的计划，将重新计算变更。建议先执行 Plan & Visualize。".to_owned());
        }
        if let Some(model) = model {
            let summary = &model.summary;
            lines.push(format!(
                "变更: 新增 {} / 更新 {} / 替换 {} / 删除 {}",
                summary.create, summary.update, summary.replace, summary.delete
            ));
            let list = |action: &str| -> Vec<String> {
                model.nodes.iter().filter(|node| node.action == action).map(|node| node.address.clone()).collect()
            };
            let deletes = list("delete");
            let replaces = list("replace");
            if !deletes.is_empty() {
                lines.push(format!("将删除 ({}): {}", deletes.len(), compact_list(&deletes, 5)));
            }
            if !replaces.is_empty() {
                lines.push(format!("将替换 ({}): {}", replaces.len(), compact_list(&replaces, 5)));
            }
        }
    } else {
        lines.push(if saved {
            "Apply the saved plan?".to_owned()
        } else {
            "Run terraform apply without a saved plan?".to_owned()
        });
        lines.push(String::new());
        lines.push(format!("Target module: {target}"));
        lines.push(format!("Workspace: {}", state.workspace));
        if saved {
            let freshness = if state.plan_stale { "stale (files changed after the plan)" } else { "up to date" };
            lines.push(format!("Plan: {freshness}"));
        } else {
            lines.push("No saved plan found; changes will be recomputed. Run Plan & Visualize first.".to_owned());
        }
        if let Some(model) = model {
            let summary = &model.summary;
            lines.push(format!(
                "Changes: +{} / ~{} / replace {} / -{}",
                summary.create, summary.update, summary.replace, summary.delete
            ));
            let list = |action: &str| -> Vec<String> {
                model.nodes.iter().filter(|node| node.action == action).map(|node| node.address.clone()).collect()
            };
            let deletes = list("delete");
            let replaces = list("replace");
            if !deletes.is_empty() {
                lines.push(format!("Destroy ({}): {}", deletes.len(), compact_list(&deletes, 5)));
            }
            if !replaces.is_empty() {
                lines.push(format!("Replace ({}): {}", replaces.len(), compact_list(&replaces, 5)));
            }
        }
    }
    lines.join("\n")
}

/// Formats `terraform output -json` while replacing the value of every output
/// marked `"sensitive": true`, so secrets never appear in the tab or logs.
pub(crate) fn redact_outputs(text: &str) -> (String, usize) {
    let Ok(mut value) = serde_json::from_str::<Value>(text) else {
        return (text.to_owned(), 0);
    };
    let mut hidden = 0usize;
    if let Some(outputs) = value.as_object_mut() {
        for output in outputs.values_mut() {
            let sensitive = output.get("sensitive").and_then(Value::as_bool).unwrap_or(false);
            if sensitive
                && let Some(entry) = output.as_object_mut()
                && let Some(slot) = entry.get_mut("value")
            {
                *slot = Value::String("(sensitive value hidden)".into());
                hidden += 1;
            }
        }
    }
    let content = serde_json::to_string_pretty(&value).unwrap_or_else(|_| text.to_owned());
    (content, hidden)
}

fn compact_list(items: &[String], max: usize) -> String {
    let mut out = items.iter().take(max).cloned().collect::<Vec<_>>().join(", ");
    if items.len() > max {
        out.push_str(&format!(" … +{}", items.len() - max));
    }
    out
}

/// Confirmation text for Terraform: Destroy.
pub(crate) fn destroy_prompt(module_rel: &str, workspace: &str, token: &str, zh: bool) -> String {
    let target = if module_rel.is_empty() { if zh { "项目根目录" } else { "project root" } } else { module_rel };
    if zh {
        format!(
            "确定要销毁该模块管理的全部资源吗？此操作不可恢复。\n\n目标模块: {target}\nWorkspace: {workspace}\n\n确认时请输入 `{token}`。"
        )
    } else {
        format!(
            "Destroy all resources managed by this module? This cannot be undone.\n\nTarget module: {target}\nWorkspace: {workspace}\n\nType `{token}` when asked to confirm."
        )
    }
}

/// Token the user must type to confirm a destroy for this module.
pub(crate) fn destroy_token(project: &Project, module_rel: &str) -> String {
    if module_rel.is_empty() {
        let root = project.root().unwrap_or_default();
        std::path::Path::new(root.trim_end_matches(['/', '\\']))
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "root".to_owned())
    } else {
        module_rel.rsplit('/').next().unwrap_or(module_rel).to_owned()
    }
}
