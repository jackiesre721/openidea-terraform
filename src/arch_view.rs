//! Architecture view: loads `terraform show -json` for the saved plan, caches
//! the model and coordinates the web view and plan terminal lifecycle.

use crate::status;
use crate::util::{
    active_module_dir, cache_path, describe, is_project_relative, now_secs, plan_file_exists, plan_file_path,
    project_tf_files, storage_get, terminal_key, terraform_args, terraform_command, tf_error, truncate,
};
use crate::{
    ARCH_VIEW, PLAN_FILE, STORE_PLAN_MODULE, STORE_PLANNING, STORE_REVEAL, TERM_APPLY, TERM_DESTROY, TERM_INIT,
    TERM_PLAN, TERM_REFRESH, TerraformTools, explore, plan,
};
use openidea_plugin::host::{self, Command, ProcessOptions};
use openidea_plugin::{Error, Invocation, LogLevel, NotificationAction, NotificationLevel, Project, TerminalExited};
use serde_json::{Value, json};

impl TerraformTools {
    pub(crate) fn trust_model(&mut self, root: &str, model: plan::GraphModel) {
        self.models.insert(root.to_owned(), model);
    }

    pub(crate) fn post_arch(&self, message: &Value) {
        let _ = host::post_view_message(ARCH_VIEW, &message.to_string());
    }

    pub(crate) fn post_status(&self, state: &str, message: Option<&str>) {
        let mut value = json!({ "type": "status", "state": state });
        if let Some(message) = message {
            value["message"] = json!(message);
        }
        self.post_arch(&value);
    }

    pub(crate) fn send_model(&self, model: &plan::GraphModel) {
        let message = json!({ "type": "model", "model": model }).to_string();
        if message.len() > 7_500_000 {
            host::log(LogLevel::Warn, &format!("terraform graph message too large: {} bytes", message.len()));
            return;
        }
        let _ = host::post_view_message(ARCH_VIEW, &message);
    }

    pub(crate) fn cached_model(&self, root: &str) -> Option<plan::GraphModel> {
        if let Some(model) = self.models.get(root) {
            return Some(model.clone());
        }
        let path = cache_path(root)?;
        let text = host::fs::read_file(&path).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Runs `terraform show -json` for the saved plan and builds the model.
    pub(crate) fn load_plan(&mut self, project: &Project, module_rel: &str) -> Result<plan::GraphModel, String> {
        let root = project.root().map_err(|e| e.to_string())?;
        let display = plan_file_path(module_rel);
        if !plan_file_exists(project, module_rel) {
            return Err(format!("No saved plan found ({display}). Run Terraform: Plan & Visualize first."));
        }
        let _task = host::begin_task("Terraform: read plan", true);
        let cmd = terraform_command(module_rel, &["show", "-json", PLAN_FILE]);
        let out = host::run_captured(
            &cmd,
            Some(project),
            None,
            Some(ProcessOptions { max_output_bytes: Some(96 << 20), buffer_bytes: None }),
        )
        .map_err(|e| describe(&e))?;
        if out.status != Some(0) {
            let err = out.stderr.trim();
            return Err(if err.is_empty() {
                format!("terraform show failed (exit status {:?})", out.status)
            } else {
                format!("terraform show failed: {}", truncate(err, 500))
            });
        }
        let value: Value =
            serde_json::from_str(&out.stdout).map_err(|e| format!("terraform show returned invalid JSON: {e}"))?;
        let files = project_tf_files(project);
        let sources = explore::source_index(&files);
        let model = plan::build(&value, &sources, &display, now_secs());
        let json = serde_json::to_string(&model).map_err(|e| e.to_string())?;
        if let Some(path) = cache_path(&root) {
            let _ = host::fs::write_file(&path, &json);
        }
        let _ = host::storage::set(STORE_PLAN_MODULE, module_rel);
        self.trust_model(&root, model.clone());
        Ok(model)
    }

    pub(crate) fn start_plan(&mut self, project: &Project, module_rel: &str, reveal: bool) -> Result<(), Error> {
        let root = project.root()?;
        let out_arg = format!("-out={PLAN_FILE}");
        let args = terraform_args(module_rel, &["plan", out_arg.as_str()]);
        let key = terminal_key(TERM_PLAN, module_rel);
        let title = status::terminal_title(project, module_rel, "Terraform: Plan");
        host::open_terminal_session(&key, &title, &Command::new("terraform").args(args)).map_err(tf_error)?;
        if !crate::util::plan_is_gitignored(project, module_rel) {
            let zh = host::locale().to_lowercase().starts_with("zh");
            let body = if zh {
                format!(
                    "计划文件 {} 未被 git 忽略，且可能包含敏感值。请将它加入 .gitignore。",
                    plan_file_path(module_rel)
                )
            } else {
                format!(
                    "The plan file {} is not ignored by git and can contain sensitive values. Add it to .gitignore.",
                    plan_file_path(module_rel)
                )
            };
            host::notify(NotificationLevel::Warning, "Terraform plan file not ignored", &body);
        }
        host::storage::set(STORE_PLANNING, &root)?;
        host::storage::set(STORE_PLAN_MODULE, module_rel)?;
        if reveal {
            host::storage::set(STORE_REVEAL, &root)?;
            host::reveal_view(ARCH_VIEW)?;
        } else {
            let _ = host::storage::delete(STORE_REVEAL);
        }
        self.post_status("planning", None);
        Ok(())
    }

    /// Loads (or reloads) the plan already on disk and pushes it to the view.
    pub(crate) fn reload_plan(&mut self, project: &Project, module_rel: &str) -> Result<(), Error> {
        match self.load_plan(project, module_rel) {
            Ok(model) => {
                self.send_model(&model);
                self.post_status("ready", None);
                Ok(())
            }
            Err(error) => {
                self.post_status("error", Some(&error));
                Err(Error::Failed(error))
            }
        }
    }

    pub(crate) fn handle_arch_message(&mut self, text: &str, ctx: &Invocation) -> Result<(), Error> {
        let Ok(message) = serde_json::from_str::<Value>(text) else {
            host::log(LogLevel::Warn, "terraform view sent a non-JSON message");
            return Ok(());
        };
        let op = message.get("op").and_then(Value::as_str).unwrap_or("");
        if op == "open" {
            let file = message.get("file").and_then(Value::as_str).unwrap_or("");
            let line = message.get("line").and_then(Value::as_u64).unwrap_or(0) as u32;
            if is_project_relative(file) {
                host::open_location(file, line, 0)?;
            }
            return Ok(());
        }
        let Some(project) = ctx.project() else {
            self.post_status("error", Some("Open a project to visualize a Terraform plan."));
            return Ok(());
        };
        match op {
            "ready" => {
                let _ = host::post_view_message(
                    ARCH_VIEW,
                    &json!({ "type": "init", "locale": host::locale() }).to_string(),
                );
                let root = project.root().unwrap_or_default();
                if storage_get(STORE_PLANNING).as_deref() == Some(root.as_str()) {
                    self.post_status("planning", None);
                }
                if let Some(model) = self.cached_model(&root) {
                    self.send_model(&model);
                    if storage_get(STORE_PLANNING).as_deref() != Some(root.as_str()) {
                        self.post_status("ready", None);
                    }
                } else {
                    let module_rel = storage_get(STORE_PLAN_MODULE).unwrap_or_default();
                    if plan_file_exists(&project, &module_rel) {
                        self.post_status("parsing", None);
                        match self.load_plan(&project, &module_rel) {
                            Ok(model) => {
                                self.send_model(&model);
                                self.post_status("ready", None);
                            }
                            Err(error) => self.post_status("error", Some(&error)),
                        }
                    } else {
                        self.post_arch(&json!({ "type": "empty" }));
                    }
                }
            }
            "plan" => {
                let project = ctx.project().ok_or("no open project")?;
                let module_rel = match active_module_dir(ctx) {
                    Some(module_rel) => module_rel,
                    None => match storage_get(STORE_PLAN_MODULE) {
                        Some(module_rel) => module_rel,
                        None => {
                            self.post_status(
                                "error",
                                Some("Open a Terraform file so the plugin knows which module to plan."),
                            );
                            return Ok(());
                        }
                    },
                };
                if let Err(error) = self.start_plan(&project, &module_rel, true) {
                    self.post_status("error", Some(&describe(&error)));
                }
            }
            "reload" => {
                let module_rel = storage_get(STORE_PLAN_MODULE).unwrap_or_default();
                let _ = self.reload_plan(&project, &module_rel);
            }
            _ => host::log(LogLevel::Debug, &format!("terraform view: ignored op {op:?}")),
        }
        Ok(())
    }

    pub(crate) fn on_terminal_exited(&mut self, exited: &TerminalExited, ctx: &Invocation) {
        let plan_prefix = format!("{TERM_PLAN}-");
        if exited.key != TERM_PLAN && !exited.key.starts_with(&plan_prefix) {
            if exited.closed || exited.status != Some(0) {
                return;
            }
            let key = exited.key.as_str();
            if key == TERM_APPLY || key.starts_with(&format!("{TERM_APPLY}-")) {
                host::notify(
                    NotificationLevel::Info,
                    "Terraform apply finished",
                    "Run Terraform: Plan & Visualize to refresh the architecture.",
                );
            } else if key == TERM_DESTROY || key.starts_with(&format!("{TERM_DESTROY}-")) {
                host::notify(NotificationLevel::Info, "Terraform destroy finished", "Resources were destroyed.");
            } else if key == TERM_INIT || key.starts_with(&format!("{TERM_INIT}-")) {
                host::notify(
                    NotificationLevel::Info,
                    "Terraform init finished",
                    "The working directory is initialized.",
                );
            } else if key == TERM_REFRESH || key.starts_with(&format!("{TERM_REFRESH}-")) {
                host::notify(NotificationLevel::Info, "Terraform refresh finished", "State was refreshed.");
            }
            return;
        }

        // Clear the in-progress markers first: a view opened by `reveal_view`
        // below asks for the model and must not be told a plan is still running.
        let project = ctx.project();
        let root = project.as_ref().and_then(|p| p.root().ok()).unwrap_or_default();
        let module_rel = storage_get(STORE_PLAN_MODULE).unwrap_or_default();
        let reveal = !root.is_empty() && storage_get(STORE_REVEAL).as_deref() == Some(root.as_str());
        let _ = host::storage::delete(STORE_PLANNING);
        let _ = host::storage::delete(STORE_REVEAL);
        let Some(project) = project else { return };
        if exited.closed {
            self.post_status("idle", None);
            return;
        }
        if exited.status == Some(0) {
            match self.load_plan(&project, &module_rel) {
                Ok(model) => {
                    self.send_model(&model);
                    self.post_status("ready", None);
                    let zh = host::locale().to_lowercase().starts_with("zh");
                    let summary = &model.summary;
                    let body = if zh {
                        format!(
                            "新增 {} / 更新 {} / 替换 {} / 删除 {}。",
                            summary.create, summary.update, summary.replace, summary.delete
                        )
                    } else {
                        format!(
                            "{} to create / {} to update / {} to replace / {} to destroy.",
                            summary.create, summary.update, summary.replace, summary.delete
                        )
                    };
                    let label = if zh { "查看计划影响报告" } else { "Show plan impact report" };
                    let actions = [NotificationAction::new(label, "plan-report")];
                    let _ = host::notify_with_actions(NotificationLevel::Info, "Terraform plan", &body, &actions);
                }
                Err(error) => {
                    host::log(LogLevel::Warn, &format!("terraform plan parse failed: {error}"));
                    self.post_status("error", Some(&error));
                    if reveal {
                        host::notify(NotificationLevel::Warning, "Terraform", &error);
                    }
                }
            }
        } else {
            self.post_status("error", Some("Terraform plan did not complete. See the terminal for details."));
        }
        if reveal {
            let _ = host::reveal_view(ARCH_VIEW);
        }
    }
}
