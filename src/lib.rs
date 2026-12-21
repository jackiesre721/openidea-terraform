//! Terraform Tools: Terraform workflow commands, a module/provider explorer
//! and a visual architecture of the latest `terraform plan`.
//!
//! The IDE already ships HCL syntax highlighting and `terraform-ls`. This
//! plugin adds the workflow around the CLI (init/validate/fmt/plan/apply/…),
//! publishes `terraform validate` diagnostics to Problems, lists modules and
//! providers of the project, and turns `terraform show -json` into an
//! interactive graph (`.openidea.tfplan` is the saved plan file).

mod docs;
mod explore;
mod plan;

use openidea_plugin::host::{Command, ProcessOptions};
use openidea_plugin::hover::{Document, Hover, HoverProvider};
use openidea_plugin::providers::{CompletionItem, Providers};
use openidea_plugin::views::{Body, Button, TreeItem, View, ViewEvent, Views};
use openidea_plugin::{
    ContentTab, Context, Diagnostic, Error, Event, Invocation, LogLevel, NotificationAction, NotificationLevel,
    PickItem, Plugin, Position, Project, Range, Severity, TerminalExited, host, register_plugin,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const ARCH_VIEW: &str = "arch";
const EXPLORER_VIEW: &str = "explorer";
/// The saved plan file, relative to the project root. Kept in the project root
/// because `terraform init` with no providers does not create `.terraform`.
const PLAN_FILE: &str = ".openidea.tfplan";
const TERM_INIT: &str = "terraform-init";
const TERM_PLAN: &str = "terraform-plan";
const TERM_APPLY: &str = "terraform-apply";
const TERM_DESTROY: &str = "terraform-destroy";
const TERM_REFRESH: &str = "terraform-refresh";

const STORE_PLANNING: &str = "planning_root";
const STORE_REVEAL: &str = "reveal_plan_root";
const STORE_VALIDATE_FILES: &str = "validate_files";
const STORE_HINT_SHOWN: &str = "coding_hint_shown_at";
const STORE_PLAN_MODULE: &str = "plan_module";

#[derive(Clone)]
enum ExplorerAction {
    Open { path: String, line: u32 },
    Url(String),
}

#[derive(Default)]
struct TerraformTools {
    /// Latest graph per project root, so returning to the view is instant.
    models: HashMap<String, plan::GraphModel>,
    /// What clicking each item of the last rendered explorer tree does.
    explorer_actions: HashMap<String, ExplorerAction>,
    collapsed: HashSet<String>,
}

impl TerraformTools {
    fn trust_model(&mut self, root: &str, model: plan::GraphModel) {
        self.models.insert(root.to_owned(), model);
    }

    fn post_arch(&self, message: &Value) {
        let _ = host::post_view_message(ARCH_VIEW, &message.to_string());
    }

    fn post_status(&self, state: &str, message: Option<&str>) {
        let mut value = json!({ "type": "status", "state": state });
        if let Some(message) = message {
            value["message"] = json!(message);
        }
        self.post_arch(&value);
    }

    fn send_model(&self, model: &plan::GraphModel) {
        let message = json!({ "type": "model", "model": model }).to_string();
        if message.len() > 7_500_000 {
            host::log(LogLevel::Warn, &format!("terraform graph message too large: {} bytes", message.len()));
            return;
        }
        let _ = host::post_view_message(ARCH_VIEW, &message);
    }

    fn cached_model(&self, root: &str) -> Option<plan::GraphModel> {
        if let Some(model) = self.models.get(root) {
            return Some(model.clone());
        }
        let path = cache_path(root)?;
        let text = host::fs::read_file(&path).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Runs `terraform show -json` for the saved plan and builds the model.
    fn load_plan(&mut self, project: &Project, module_rel: &str) -> Result<plan::GraphModel, String> {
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

    fn start_plan(&mut self, project: &Project, module_rel: &str, reveal: bool) -> Result<(), Error> {
        let root = project.root()?;
        let out_arg = format!("-out={PLAN_FILE}");
        let args = terraform_args(module_rel, &["plan", out_arg.as_str()]);
        let key = terminal_key(TERM_PLAN, module_rel);
        let title = module_title("Terraform: Plan", module_rel);
        host::open_terminal_session(&key, &title, &Command::new("terraform").args(args)).map_err(tf_error)?;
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
    fn reload_plan(&mut self, project: &Project, module_rel: &str) -> Result<(), Error> {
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

    fn handle_arch_message(&mut self, text: &str, ctx: &Invocation) -> Result<(), Error> {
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
                let module_rel = active_module_dir(ctx);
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

    fn on_terminal_exited(&mut self, exited: &TerminalExited, ctx: &Invocation) {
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

    fn render_explorer(&mut self, ctx: &Invocation) -> View {
        self.explorer_actions.clear();
        let Some(project) = ctx.project() else {
            return View::message("Open a project to explore its Terraform configuration.");
        };
        let files = project_tf_files(&project);
        if files.is_empty() {
            return View::message("No Terraform files found in this project.");
        }
        let lock_texts = project_lock_files(&project, &files);
        let installed = explore::parse_lock_files(&lock_texts);
        let explorer = explore::parse_files(&files);
        if explorer.modules.is_empty() && explorer.providers.is_empty() {
            return View::message("No Terraform modules or providers found in this project.");
        }
        let zh = host::locale().to_lowercase().starts_with("zh");
        let kind_label = |kind: &str| -> &'static str {
            match (zh, kind) {
                (true, "local") => "本地",
                (true, "registry") => "注册表",
                (true, "git") => "Git",
                (true, _) => "其他",
                (false, "local") => "local",
                (false, "registry") => "registry",
                (false, "git") => "git",
                (false, _) => "other",
            }
        };
        let mut items: Vec<TreeItem> = Vec::new();

        if !explorer.modules.is_empty() {
            let collapsed = self.has_collapsed("sec:modules");
            items.push(
                TreeItem::new("sec:modules", "Modules")
                    .icon("module")
                    .detail(&explorer.modules.len().to_string())
                    .expandable(!collapsed),
            );
            if !collapsed {
                for (index, module) in explorer.modules.iter().enumerate() {
                    let key = format!("m:{index}");
                    let mut detail = format!("{} · {}", kind_label(&module.kind), truncate(&module.source, 64));
                    if let Some(version) = module.version.as_deref().filter(|v| !v.is_empty()) {
                        detail.push_str(&format!(" · {version}"));
                    }
                    let icon = if module.kind == "local" { "folder" } else { "module" };
                    items.push(TreeItem::new(&key, &module.name).parent("sec:modules").icon(icon).detail(&detail));
                    if let Some(path) = module.open.clone() {
                        self.explorer_actions.insert(key, ExplorerAction::Open { path, line: 0 });
                    } else if let Some(url) = module.url.clone() {
                        self.explorer_actions.insert(key, ExplorerAction::Url(url));
                    }
                }
            }
        }

        if !explorer.providers.is_empty() {
            let collapsed = self.has_collapsed("sec:providers");
            items.push(
                TreeItem::new("sec:providers", "Providers")
                    .icon("package")
                    .detail(&explorer.providers.len().to_string())
                    .expandable(!collapsed),
            );
            if !collapsed {
                for (index, provider) in explorer.providers.iter().enumerate() {
                    let key = format!("p:{index}");
                    let mut detail = provider.source.clone();
                    if let Some(version) = provider.version.as_deref().filter(|v| !v.is_empty()) {
                        detail.push_str(&format!(" · {version}"));
                    }
                    if let Some(installed) = installed.get(&provider.source.to_lowercase()) {
                        detail.push_str(&format!(" · {} {installed}", if zh { "已安装" } else { "installed" }));
                    }
                    items.push(
                        TreeItem::new(&key, &provider.name).parent("sec:providers").icon("package").detail(&detail),
                    );
                    if let Some(url) = provider.url.clone() {
                        self.explorer_actions.insert(key, ExplorerAction::Url(url));
                    }
                }
            }
        }

        View::new(Body::Tree(items))
            .button(Button::new("refresh", "Refresh").icon("refresh"))
            .status("Terraform configuration")
    }

    fn has_collapsed(&self, key: &str) -> bool {
        self.collapsed.contains(key)
    }

    fn handle_explorer_event(&mut self, event: ViewEvent) -> Result<(), Error> {
        match event {
            ViewEvent::Expand(key) => {
                self.collapsed.remove(&key);
                host::refresh_view(EXPLORER_VIEW);
            }
            ViewEvent::Collapse(key) => {
                self.collapsed.insert(key);
                host::refresh_view(EXPLORER_VIEW);
            }
            ViewEvent::Button(button) if button == "refresh" => {
                host::refresh_view(EXPLORER_VIEW);
            }
            ViewEvent::Activate(key) => {
                if let Some(action) = self.explorer_actions.get(&key).cloned() {
                    match action {
                        ExplorerAction::Open { path, line } => host::open_location(&path, line, 0)?,
                        ExplorerAction::Url(url) => host::open_url(&url)?,
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn run_validate(&self, project: &Project, module_rel: &str) -> Result<Option<String>, Error> {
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

    fn run_fmt(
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

    fn run_outputs(&self, project: &Project, module_rel: &str) -> Result<Option<String>, Error> {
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

    fn select_workspace(&self, project: &Project, module_rel: &str) -> Result<Option<String>, Error> {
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
    fn hint_once(&self) {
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

    fn generate_bug_report(&self, ctx: &Invocation) -> Result<Option<String>, Error> {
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
            "### Problem description\n\n{problem}\n\n### Environment\n\n- Plugin: `openidea.terraform` {plugin_version}\n- IDE locale: {locale}\n- Platform: {}/{} {}\n- Terraform CLI: {terraform}\n- Language server: terraform-ls (see Settings › Tools)\n\n### Steps to reproduce\n\n1. \n2. \n\n### Expected vs actual\n\n",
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

    fn new_workspace(&self, project: &Project, module_rel: &str) -> Result<Option<String>, Error> {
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

impl Plugin for TerraformTools {
    fn activate(&mut self, _ctx: &Context) -> Result<(), Error> {
        host::log(LogLevel::Info, "terraform tools activated");
        self.hint_once();
        Ok(())
    }

    fn deactivate(&mut self) {}

    fn run_command(&mut self, id: &str, ctx: &Invocation, _arg: Option<&str>) -> Result<Option<String>, Error> {
        match id {
            "init" => {
                open_terminal("", TERM_INIT, "Terraform: Init", &["init"])?;
                Ok(None)
            }
            "init-current" => {
                let module_rel = active_module_dir(ctx);
                open_terminal(&module_rel, TERM_INIT, "Terraform: Init", &["init"])?;
                Ok(None)
            }
            "plan" => {
                let project = ctx.project().ok_or("no open project")?;
                let module_rel = active_module_dir(ctx);
                self.start_plan(&project, &module_rel, false)?;
                Ok(None)
            }
            "plan-visualize" => {
                let project = ctx.project().ok_or("no open project")?;
                let module_rel = active_module_dir(ctx);
                self.start_plan(&project, &module_rel, true)?;
                Ok(None)
            }
            "visualize" => {
                host::reveal_view(ARCH_VIEW)?;
                Ok(None)
            }
            "apply" => {
                let project = ctx.project().ok_or("no open project")?;
                let module_rel = active_module_dir(ctx);
                let saved = plan_file_exists(&project, &module_rel);
                let display = plan_file_path(&module_rel);
                let prompt = if saved {
                    format!("Apply the saved plan ({display})?")
                } else {
                    "Run terraform apply? Terraform will ask for confirmation in the terminal.".to_owned()
                };
                if !host::confirm("Terraform: Apply", &prompt)? {
                    return Err(Error::Cancelled);
                }
                let args: Vec<String> = if saved {
                    terraform_args(&module_rel, &["apply", PLAN_FILE])
                } else {
                    terraform_args(&module_rel, &["apply"])
                };
                let key = terminal_key(TERM_APPLY, &module_rel);
                let title = module_title("Terraform: Apply", &module_rel);
                host::open_terminal_session(&key, &title, &Command::new("terraform").args(args)).map_err(tf_error)?;
                Ok(None)
            }
            "destroy" => {
                if ctx.project().is_none() {
                    return Err("no open project".into());
                }
                let module_rel = active_module_dir(ctx);
                if !host::confirm(
                    "Terraform: Destroy",
                    &format!(
                        "Destroy all resources managed by {}? This cannot be undone.",
                        module_label_for_prompt(&module_rel)
                    ),
                )? {
                    return Err(Error::Cancelled);
                }
                open_terminal(&module_rel, TERM_DESTROY, "Terraform: Destroy", &["destroy"])?;
                Ok(None)
            }
            "refresh" => {
                if ctx.project().is_none() {
                    return Err("no open project".into());
                }
                let module_rel = active_module_dir(ctx);
                open_terminal(&module_rel, TERM_REFRESH, "Terraform: Refresh", &["refresh"])?;
                Ok(None)
            }
            "validate" => {
                let project = ctx.project().ok_or("no open project")?;
                let module_rel = active_module_dir(ctx);
                self.run_validate(&project, &module_rel)
            }
            "fmt" => {
                let project = ctx.project().ok_or("no open project")?;
                let root = project.root()?;
                let editor_path = ctx.editor().map(|editor| editor.path());
                self.run_fmt(&project, &root, editor_path)
            }
            "output" => {
                let project = ctx.project().ok_or("no open project")?;
                let module_rel = active_module_dir(ctx);
                self.run_outputs(&project, &module_rel)
            }
            "bug-report" => self.generate_bug_report(ctx),
            "open-permissions" => {
                host::open_permissions()?;
                Ok(None)
            }
            "workspace-select" => {
                let project = ctx.project().ok_or("no open project")?;
                let module_rel = active_module_dir(ctx);
                self.select_workspace(&project, &module_rel)
            }
            "workspace-new" => {
                let project = ctx.project().ok_or("no open project")?;
                let module_rel = active_module_dir(ctx);
                self.new_workspace(&project, &module_rel)
            }
            other => Err(Error::NotFound(other.into())),
        }
    }

    fn handle_events(&mut self, events: &[Event], ctx: &Invocation) {
        for event in events {
            if let Some(exited) = event.terminal_exited() {
                self.on_terminal_exited(&exited, ctx);
            }
        }
    }
}

impl Providers for TerraformTools {
    fn completion(&mut self, doc: &Document, at: Position, _trigger: Option<&str>) -> Vec<CompletionItem> {
        if !host::setting_bool("completion.providerRequirements").unwrap_or(true) {
            return Vec::new();
        }
        docs::completion(doc, at)
    }
}

impl HoverProvider for TerraformTools {
    fn hover(&mut self, doc: &Document, at: Position) -> Option<Hover> {
        let offline = host::setting_bool("hover.offlineDocs").unwrap_or(false);
        docs::hover_with_options(doc, at, offline)
    }
}

impl Views for TerraformTools {
    fn render(
        &mut self,
        view: &str,
        _viewport: Option<openidea_plugin::views::Viewport>,
        ctx: &Invocation,
    ) -> Result<View, Error> {
        match view {
            EXPLORER_VIEW => Ok(self.render_explorer(ctx)),
            ARCH_VIEW => Ok(View::message("Terraform Architecture")),
            other => Err(Error::NotFound(other.into())),
        }
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        match view {
            ARCH_VIEW => {
                if let ViewEvent::Message(text) = event {
                    self.handle_arch_message(&text, ctx)?;
                }
                Ok(())
            }
            EXPLORER_VIEW => self.handle_explorer_event(event),
            _ => Ok(()),
        }
    }
}

register_plugin!(TerraformTools, views, hover, providers);

// ---------------------------------------------------------------- helpers

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn storage_get(key: &str) -> Option<String> {
    host::storage::get(key).ok().flatten()
}

fn plan_file_path(module_rel: &str) -> String {
    if module_rel.is_empty() { PLAN_FILE.to_owned() } else { format!("{module_rel}/{PLAN_FILE}") }
}

fn plan_file_exists(project: &Project, module_rel: &str) -> bool {
    project.exists(&plan_file_path(module_rel)).unwrap_or(false)
}

/// Prepends `-chdir=<module>` for module-scoped commands; the project root
/// needs no option so invocations stay short.
fn terraform_args<S: AsRef<str>>(module_rel: &str, args: &[S]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len() + 1);
    if !module_rel.is_empty() {
        out.push(format!("-chdir={module_rel}"));
    }
    out.extend(args.iter().map(|arg| arg.as_ref().to_owned()));
    out
}

fn terraform_command<S: AsRef<str>>(module_rel: &str, args: &[S]) -> Command {
    Command::new("terraform").args(terraform_args(module_rel, args))
}

/// Terminal keys stay unique per module (and within the key length limit).
fn terminal_key(base: &str, module_rel: &str) -> String {
    if module_rel.is_empty() { base.to_owned() } else { format!("{base}-{:08x}", fnv1a(module_rel.as_bytes()) as u32) }
}

fn module_title(base: &str, module_rel: &str) -> String {
    if module_rel.is_empty() { base.to_owned() } else { format!("{base} · {module_rel}") }
}

fn module_label_for_prompt(module_rel: &str) -> String {
    if module_rel.is_empty() { "the project root".to_owned() } else { format!("`{module_rel}`") }
}

fn open_terminal(module_rel: &str, base_key: &str, title: &str, args: &[&str]) -> Result<(), Error> {
    let key = terminal_key(base_key, module_rel);
    let title = module_title(title, module_rel);
    let cmd = terraform_command(module_rel, args);
    host::open_terminal_session(&key, &title, &cmd).map_err(tf_error)?;
    Ok(())
}

fn is_terraform_file_path(path: &str) -> bool {
    let lower = path.to_lowercase();
    [
        ".tf",
        ".tfvars",
        ".tofu",
        ".tfcomponent.hcl",
        ".tfdeploy.hcl",
        ".tfmock.hcl",
        ".tfquery.hcl",
        ".tftest.hcl",
        ".policy.hcl",
        ".policytest.hcl",
    ]
    .iter()
    .any(|suffix| lower.ends_with(suffix))
}

/// Directory of the active Terraform file relative to the project root, or
/// empty for the project root. Matches how vscode-terraform scopes init,
/// validate, plan and apply to the module containing the open file.
fn active_module_dir(ctx: &Invocation) -> String {
    let Some(project) = ctx.project() else { return String::new() };
    let root = project.root().unwrap_or_default();
    let Some(editor) = ctx.editor() else { return String::new() };
    let path = editor.path();
    if !is_terraform_file_path(&path) {
        return String::new();
    }
    let Some(parent) = Path::new(&path).parent() else { return String::new() };
    let Ok(relative) = parent.strip_prefix(Path::new(&root)) else { return String::new() };
    let relative = relative.to_string_lossy().replace('\\', "/");
    if relative.split('/').any(|part| part == "..") { String::new() } else { relative.trim_matches('/').to_owned() }
}

/// FNV-1a 64-bit: a short stable file name for a project root.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn cache_path(root: &str) -> Option<String> {
    let dir = host::fs::plugin_dir().ok()?;
    let trimmed = dir.trim_end_matches(['/', '\\']);
    Some(format!("{trimmed}/plan-{:016x}.json", fnv1a(root.as_bytes())))
}

/// Reads `.terraform.lock.hcl` files next to the project's Terraform files
/// (module directories and the project root), skipping duplicates.
fn project_lock_files(project: &Project, files: &[(String, String)]) -> Vec<String> {
    let mut dirs: HashSet<String> = HashSet::new();
    dirs.insert(String::new());
    for (path, _) in files {
        if let Some((dir, _)) = path.rsplit_once('/') {
            dirs.insert(dir.to_owned());
        }
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut texts = Vec::new();
    for dir in dirs {
        let lock = if dir.is_empty() { ".terraform.lock.hcl".to_owned() } else { format!("{dir}/.terraform.lock.hcl") };
        if seen.insert(lock.clone())
            && project.exists(&lock).unwrap_or(false)
            && let Ok(text) = project.read_file(&lock)
        {
            texts.push(text);
        }
    }
    texts
}

fn project_tf_files(project: &Project) -> Vec<(String, String)> {
    let root = project.root().unwrap_or_default();
    let limit = host::setting_number("explorer.maxFiles").map(|value| value as usize).unwrap_or(400).clamp(20, 5000);
    let mut paths: Vec<String> = Vec::new();
    for glob in ["**/*.tf", "**/*.tofu"] {
        if let Ok(mut found) = project.find_files(glob, limit as u32) {
            paths.append(&mut found);
        }
    }
    paths.sort();
    paths.dedup();
    paths.truncate(limit);
    paths
        .into_iter()
        .filter_map(|absolute| {
            let relative =
                absolute.strip_prefix(&root).unwrap_or(&absolute).trim_start_matches(['/', '\\']).replace('\\', "/");
            // Installed third-party modules and provider working directories are
            // not the project's own configuration.
            if relative.split('/').any(|part| part == ".terraform") {
                return None;
            }
            project.read_file(&absolute).ok().map(|text| (relative, text))
        })
        .collect()
}

fn is_project_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.starts_with('\\')
        && !path.split(['/', '\\']).any(|part| part == ".." || part == "~")
        && !path.contains(':')
}

fn tf_error(error: Error) -> Error {
    match &error {
        Error::Denied(capability) if capability.starts_with("process:") => Error::Failed(
            "Terraform CLI is not permitted. Grant the process:terraform capability in Settings › Plugins.".into(),
        ),
        _ => error,
    }
}

fn describe(error: &Error) -> String {
    match error {
        Error::Denied(capability) if capability.starts_with("process:") => {
            "Terraform CLI is not permitted. Grant the process:terraform capability in Settings › Plugins.".into()
        }
        other => other.to_string(),
    }
}

fn host_env_detail() -> &'static str {
    "OpenIDEA desktop"
}

fn first_line(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or("").trim();
    truncate(line, max)
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*byte as char),
            b' ' => out.push_str("%20"),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    fn plan_json() -> String {
        json!({
            "format_version": "1.2",
            "terraform_version": "1.9.8",
            "resource_changes": [{
                "address": "terraform_data.network",
                "mode": "managed", "type": "terraform_data", "name": "network",
                "provider_name": "terraform.io/builtin/terraform",
                "change": {"actions": ["create"], "before": null, "after": {"input": "x"}, "after_unknown": {"id": true}}
            }],
            "configuration": {
                "root_module": {
                    "resources": [{
                        "address": "terraform_data.network", "mode": "managed",
                        "type": "terraform_data", "name": "network", "expressions": {}
                    }]
                }
            }
        })
        .to_string()
    }

    fn host_with_project() -> MockHost {
        let host =
            MockHost::install().with_capabilities(&["project.read", "storage", "editor.read", "process:terraform"]);
        host.set_project_root(Some("/project"));
        host
    }

    #[test]
    fn explorer_lists_modules_and_providers() {
        let host = host_with_project();
        host.add_file(
            "/project/main.tf",
            "terraform { required_providers { aws = { source = \"hashicorp/aws\", version = \"~> 5.0\" } } }\nprovider \"aws\" {}\nmodule \"vpc\" { source = \"./modules/vpc\" }\n",
        );
        host.add_file("/project/modules/vpc/main.tf", "resource \"aws_vpc\" \"main\" {}\n");
        let mut plugin = TerraformTools::default();
        let view = plugin.render(EXPLORER_VIEW, None, &host.invocation()).unwrap();
        let Body::Tree(items) = view.body else { panic!("expected tree") };
        let labels: Vec<(&str, Option<&str>)> =
            items.iter().map(|item| (item.label.as_str(), item.parent.as_deref())).collect();
        assert!(labels.contains(&("Modules", None)));
        assert!(labels.contains(&("vpc", Some("sec:modules"))));
        assert!(labels.contains(&("Providers", None)));
        assert!(labels.contains(&("aws", Some("sec:providers"))));

        // Clicking the local module opens its main.tf; clicking the provider opens docs.
        plugin.handle(EXPLORER_VIEW, ViewEvent::Activate("m:0".into()), &host.invocation()).unwrap();
        assert_eq!(host.opened_locations(), vec![("modules/vpc/main.tf".to_string(), 0, 0)]);
        plugin.handle(EXPLORER_VIEW, ViewEvent::Activate("p:0".into()), &host.invocation()).unwrap();
        assert_eq!(
            host.opened_urls(),
            vec!["https://registry.terraform.io/providers/hashicorp/aws/latest/docs".to_string()]
        );
    }

    #[test]
    fn project_scan_skips_installed_modules() {
        let host = host_with_project();
        host.add_file("main.tf", "module \"vpc\" { source = \"registry\" }\n");
        host.add_file(".terraform/modules/vpc/main.tf", "module \"nested\" { source = \"../x\" }\n");
        let project = host.invocation().project().unwrap();
        let files = project_tf_files(&project);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].0, "main.tf");
    }

    #[test]
    fn explorer_collapses_sections() {
        let host = host_with_project();
        host.add_file("/project/main.tf", "module \"vpc\" { source = \"./modules/vpc\" }\n");
        let mut plugin = TerraformTools::default();
        let count = |p: &mut TerraformTools| match p.render(EXPLORER_VIEW, None, &host.invocation()).unwrap().body {
            Body::Tree(items) => items.len(),
            _ => 0,
        };
        assert_eq!(count(&mut plugin), 2);
        plugin.handle(EXPLORER_VIEW, ViewEvent::Collapse("sec:modules".into()), &host.invocation()).unwrap();
        assert_eq!(count(&mut plugin), 1);
        assert_eq!(host.refreshed_views(), vec![EXPLORER_VIEW.to_string()]);
        plugin.handle(EXPLORER_VIEW, ViewEvent::Expand("sec:modules".into()), &host.invocation()).unwrap();
        assert_eq!(count(&mut plugin), 2);
    }

    #[test]
    fn bug_report_opens_a_prefilled_issue() {
        let host = host_with_project();
        host.on_process("terraform", |args, _| {
            assert_eq!(args, ["version"]);
            Ok(openidea_plugin::ProcessOutput {
                status: Some(0),
                stdout: "Terraform v1.14.0\non darwin_arm64\n".into(),
                stderr: String::new(),
            })
        });
        host.declare_secret("unused");
        host.answer_next_prompt(Some(&["completion is empty \"in providers\""]));
        let mut plugin = TerraformTools::default();
        plugin.run_command("bug-report", &host.invocation(), None).unwrap();
        let urls = host.opened_urls();
        assert_eq!(urls.len(), 1);
        let url = &urls[0];
        assert!(url.starts_with("https://github.com/l0ng-ai/openidea/issues/new?title="));
        assert!(url.contains("Terraform%20v1.14.0"));
        assert!(url.contains("completion%20is%20empty"));
    }

    #[test]
    fn activation_shows_an_actionable_hint_once() {
        let host = host_with_project();
        host.set_declared_commands(&["plan-visualize", "visualize"]);
        let mut plugin = TerraformTools::default();
        plugin.activate(&host.context("openidea.terraform")).unwrap();
        let hints = host.notifications_with_actions();
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].notification.title, "Terraform Tools is ready");
        let commands: Vec<&str> = hints[0].actions.iter().map(|a| a.command.as_str()).collect();
        assert_eq!(commands, ["plan-visualize", "visualize"]);
        // Activating again inside the throttle window stays quiet.
        plugin.activate(&host.context("openidea.terraform")).unwrap();
        assert_eq!(host.notifications_with_actions().len(), 1);
    }

    #[test]
    fn plan_scopes_to_active_module_directory() {
        let host = host_with_project();
        host.add_file("/project/environments/dev/main.tf", "resource \"terraform_data\" \"network\" {}\n");
        host.add_file("environments/dev/.openidea.tfplan", "binary plan placeholder");
        host.on_process("terraform", |args, _| {
            assert_eq!(args, ["-chdir=environments/dev", "show", "-json", ".openidea.tfplan"]);
            Ok(openidea_plugin::ProcessOutput { status: Some(0), stdout: plan_json(), stderr: String::new() })
        });
        host.open_editor(
            "/project/environments/dev/main.tf",
            "terraform",
            "resource \"terraform_data\" \"network\" {}\n",
            &[(0, 0, 0, 0)],
        );
        let mut plugin = TerraformTools::default();
        plugin.run_command("plan-visualize", &host.invocation(), None).unwrap();
        let key = terminal_key(TERM_PLAN, "environments/dev");
        let exited = host.finish_terminal(&key).expect("module plan terminal opened");
        plugin.handle_events(&[exited], &host.invocation());
        let messages = host.view_messages();
        let model_msg = messages
            .iter()
            .find(|(view, text)| view == ARCH_VIEW && text.contains("\"type\":\"model\""))
            .expect("model message posted");
        let value: Value = serde_json::from_str(&model_msg.1).unwrap();
        assert_eq!(value["model"]["planFile"], "environments/dev/.openidea.tfplan");
        assert_eq!(value["model"]["nodes"][0]["file"], "environments/dev/main.tf");
    }

    #[test]
    fn validate_in_module_resolves_diagnostic_paths() {
        let host = host_with_project();
        host.add_file("/project/environments/dev/main.tf", "resource \"terraform_data\" \"x\" {}\n");
        host.open_editor("/project/environments/dev/main.tf", "terraform", "", &[(0, 0, 0, 0)]);
        host.on_process("terraform", |args, _| {
            assert_eq!(args, ["-chdir=environments/dev", "validate", "-json"]);
            Ok(openidea_plugin::ProcessOutput {
                status: Some(1),
                stdout: json!({
                    "valid": false,
                    "diagnostics": [{
                        "severity": "error",
                        "summary": "Reference to undeclared resource",
                        "detail": "Missing resource.",
                        "range": {
                            "filename": "main.tf",
                            "start": {"line": 2, "column": 3},
                            "end": {"line": 2, "column": 8}
                        }
                    }]
                })
                .to_string(),
                stderr: String::new(),
            })
        });
        let mut plugin = TerraformTools::default();
        plugin.run_command("validate", &host.invocation(), None).unwrap();
        let diagnostics = host.diagnostics();
        let items = diagnostics.get("/project/environments/dev/main.tf").expect("module diagnostics");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].range.start.line, 1);
    }

    #[test]
    fn plan_command_opens_terminal_and_event_loads_model() {
        let host = host_with_project();
        host.add_file("/project/main.tf", "resource \"terraform_data\" \"network\" {}\n");
        host.add_file(".openidea.tfplan", "binary plan placeholder");
        host.on_process("terraform", |args, _| {
            assert_eq!(args, ["show", "-json", ".openidea.tfplan"]);
            Ok(openidea_plugin::ProcessOutput { status: Some(0), stdout: plan_json(), stderr: String::new() })
        });
        let mut plugin = TerraformTools::default();
        plugin.run_command("plan-visualize", &host.invocation(), None).unwrap();
        assert_eq!(host.revealed_views(), vec![ARCH_VIEW.to_string()]);

        let exited = host.finish_terminal(TERM_PLAN).expect("plan terminal opened");
        plugin.handle_events(&[exited], &host.invocation());
        let messages = host.view_messages();
        let model_msg = messages
            .iter()
            .find(|(view, text)| view == ARCH_VIEW && text.contains("\"type\":\"model\""))
            .expect("model message posted");
        let value: Value = serde_json::from_str(&model_msg.1).unwrap();
        assert_eq!(value["model"]["nodes"][0]["address"], "terraform_data.network");
        assert_eq!(value["model"]["nodes"][0]["file"], "main.tf");
        assert_eq!(value["model"]["summary"]["create"], 1);
    }

    #[test]
    fn ready_message_reloads_saved_plan_from_disk() {
        let host = host_with_project();
        host.add_file(".openidea.tfplan", "binary plan placeholder");
        host.on_process("terraform", |args, _| {
            assert_eq!(args, ["show", "-json", ".openidea.tfplan"]);
            Ok(openidea_plugin::ProcessOutput { status: Some(0), stdout: plan_json(), stderr: String::new() })
        });
        let mut plugin = TerraformTools::default();
        plugin.handle(ARCH_VIEW, ViewEvent::Message(json!({"op": "ready"}).to_string()), &host.invocation()).unwrap();
        let messages = host.view_messages();
        assert!(messages.iter().any(|(_, text)| text.contains("\"type\":\"init\"")));
        assert!(messages.iter().any(|(_, text)| text.contains("\"type\":\"model\"")));
    }

    #[test]
    fn ready_message_without_plan_is_empty() {
        let host = host_with_project();
        let mut plugin = TerraformTools::default();
        plugin.handle(ARCH_VIEW, ViewEvent::Message(json!({"op": "ready"}).to_string()), &host.invocation()).unwrap();
        assert!(host.view_messages().iter().any(|(_, text)| text.contains("\"type\":\"empty\"")));
    }

    #[test]
    fn open_message_opens_location_and_rejects_traversal() {
        let host = host_with_project();
        let mut plugin = TerraformTools::default();
        plugin
            .handle(
                ARCH_VIEW,
                ViewEvent::Message(json!({"op": "open", "file": "modules/vpc/main.tf", "line": 12}).to_string()),
                &host.invocation(),
            )
            .unwrap();
        plugin
            .handle(
                ARCH_VIEW,
                ViewEvent::Message(json!({"op": "open", "file": "../secret.tf", "line": 0}).to_string()),
                &host.invocation(),
            )
            .unwrap();
        assert_eq!(host.opened_locations(), vec![("modules/vpc/main.tf".to_string(), 12, 0)]);
    }

    #[test]
    fn validate_publishes_diagnostics_in_problems() {
        let host = host_with_project();
        host.add_file("/project/main.tf", "resource \"terraform_data\" \"x\" {}\n");
        host.on_process("terraform", |args, _| {
            assert_eq!(args, ["validate", "-json"]);
            Ok(openidea_plugin::ProcessOutput {
                status: Some(1),
                stdout: json!({
                    "format_version": "1.0",
                    "valid": false,
                    "error_count": 1,
                    "warning_count": 0,
                    "diagnostics": [{
                        "severity": "error",
                        "summary": "Reference to undeclared input variable",
                        "detail": "An input variable with the name \"missing_var\" has not been declared.",
                        "range": {
                            "filename": "main.tf",
                            "start": {"line": 6, "column": 11},
                            "end": {"line": 6, "column": 26}
                        }
                    }]
                })
                .to_string(),
                stderr: String::new(),
            })
        });
        let mut plugin = TerraformTools::default();
        plugin.run_command("validate", &host.invocation(), None).unwrap();
        let diagnostics = host.diagnostics();
        let items = diagnostics.get("/project/main.tf").expect("diagnostics for main.tf");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].severity, Severity::Error);
        assert_eq!(items[0].range.start.line, 5);
        assert_eq!(items[0].range.start.character, 10);
        assert_eq!(items[0].range.end.line, 5);
        assert_eq!(items[0].range.end.character, 25);
        assert_eq!(items[0].source.as_deref(), Some("terraform validate"));
        assert!(items[0].message.contains("Reference to undeclared input variable"));
    }

    #[test]
    fn fmt_targets_open_terraform_file_or_recursive() {
        let host = host_with_project();
        host.on_process("terraform", |args, _| {
            if args == ["fmt", "-recursive"] {
                Ok(openidea_plugin::ProcessOutput {
                    status: Some(0),
                    stdout: "main.tf\n".into(),
                    stderr: String::new(),
                })
            } else {
                assert_eq!(args, ["fmt", "modules/vpc/main.tf"]);
                Ok(openidea_plugin::ProcessOutput {
                    status: Some(0),
                    stdout: "modules/vpc/main.tf\n".into(),
                    stderr: String::new(),
                })
            }
        });
        let mut plugin = TerraformTools::default();
        plugin.run_command("fmt", &host.invocation(), None).unwrap();
        host.open_editor("/project/modules/vpc/main.tf", "terraform", "", &[(0, 0, 0, 0)]);
        plugin.run_command("fmt", &host.invocation(), None).unwrap();
        let runs = host.process_runs();
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].args, ["fmt", "-recursive"]);
        assert_eq!(runs[1].args, ["fmt", "modules/vpc/main.tf"]);
    }

    #[test]
    fn outputs_open_read_only_json_tab() {
        let host = host_with_project();
        host.on_process("terraform", |args, _| {
            assert_eq!(args, ["output", "-json"]);
            Ok(openidea_plugin::ProcessOutput {
                status: Some(0),
                stdout: r#"{"web_id":{"value":"abc","type":"string","sensitive":false}}"#.into(),
                stderr: String::new(),
            })
        });
        let mut plugin = TerraformTools::default();
        plugin.run_command("output", &host.invocation(), None).unwrap();
        let runs = host.process_runs();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].args, ["output", "-json"]);
    }

    #[test]
    fn apply_confirms_before_opening_terminal() {
        let host = host_with_project();
        host.add_file(".openidea.tfplan", "binary");
        let mut plugin = TerraformTools::default();
        host.answer_next_prompt(None);
        let err = plugin.run_command("apply", &host.invocation(), None).unwrap_err();
        assert_eq!(err, Error::Cancelled);
        assert!(host.finish_terminal(TERM_APPLY).is_none());

        host.answer_next_prompt(Some(&["yes"]));
        plugin.run_command("apply", &host.invocation(), None).unwrap();
        assert!(host.finish_terminal(TERM_APPLY).is_some());
    }

    #[test]
    fn workspace_new_rejects_unsafe_names() {
        let host = host_with_project();
        let mut plugin = TerraformTools::default();
        host.answer_next_prompt(Some(&["--auto-approve"]));
        let err = plugin.run_command("workspace-new", &host.invocation(), None).unwrap_err();
        assert!(matches!(err, Error::Invalid(_)));
        host.answer_next_prompt(Some(&["staging"]));
        host.on_process("terraform", |args, _| {
            assert_eq!(args, ["workspace", "new", "staging"]);
            Ok(openidea_plugin::ProcessOutput { status: Some(0), stdout: "Created".into(), stderr: String::new() })
        });
        plugin.run_command("workspace-new", &host.invocation(), None).unwrap();
    }

    #[test]
    fn missing_cli_permission_has_actionable_message() {
        let host = MockHost::install().with_capabilities(&["project.read", "storage"]);
        host.set_project_root(Some("/project"));
        let mut plugin = TerraformTools::default();
        let err = plugin.run_command("plan", &host.invocation(), None).unwrap_err();
        let Error::Failed(message) = err else { panic!("expected Failed, got {err:?}") };
        assert!(message.contains("process:terraform"));
    }
}
