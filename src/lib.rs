//! Terraform Tools: Terraform workflow commands, a module/provider explorer
//! and a visual architecture of the latest `terraform plan`.
//!
//! The IDE already ships HCL syntax highlighting and `terraform-ls`. This
//! plugin adds the workflow around the CLI (init/validate/fmt/plan/apply/…),
//! publishes `terraform validate` diagnostics to Problems, lists modules and
//! providers of the project, and turns `terraform show -json` into an
//! interactive graph (`.openidea.tfplan` is the saved plan file).

mod arch_view;
mod commands;
mod docs;
mod explore;
mod explorer_view;
mod navigation;
mod plan;
mod report;
mod status;
#[cfg(test)]
mod tests;
mod util;

use crate::explorer_view::ExplorerAction;
use crate::util::*;
use openidea_plugin::host::{self, Command};
use openidea_plugin::hover::{Document, Hover, HoverProvider};
use openidea_plugin::language_features::{DocumentLink, LanguageFeatures};
use openidea_plugin::providers::{CompletionItem, Providers};
use openidea_plugin::views::{View, ViewEvent, Views};
use openidea_plugin::{
    ContentTab, Context, Error, Event, EventKind, Invocation, LogLevel, PickItem, Plugin, Position, register_plugin,
};
use std::collections::{BTreeSet, HashMap, HashSet};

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

#[derive(Default)]
struct TerraformTools {
    /// Latest graph per project root, so returning to the view is instant.
    models: HashMap<String, plan::GraphModel>,
    /// What clicking each item of the last rendered explorer tree does.
    explorer_actions: HashMap<String, ExplorerAction>,
    collapsed: HashSet<String>,
}

/// Target project and module directory: the focused Terraform file's
/// directory, or an explicit module pick when no Terraform file is active.
/// Never silently falls back to the project root.
fn target(ctx: &Invocation) -> Result<(openidea_plugin::Project, String), Error> {
    let project = ctx.project().ok_or("no open project")?;
    let module_rel = target_module(ctx)?;
    Ok((project, module_rel))
}

fn target_module(ctx: &Invocation) -> Result<String, Error> {
    if let Some(module_rel) = active_module_dir(ctx) {
        return Ok(module_rel);
    }
    let project = ctx.project().ok_or("no open project")?;
    let files = project_tf_files(&project);
    let dirs: BTreeSet<String> = files
        .iter()
        .map(|(path, _)| path.rsplit_once('/').map_or(String::new(), |(dir, _)| dir.to_owned()))
        .filter(|dir| !dir.split('/').any(|part| part == ".terraform"))
        .collect();
    if dirs.is_empty() {
        let zh = host::locale().to_lowercase().starts_with("zh");
        return Err(Error::Failed(if zh {
            "当前项目没有可用的 Terraform 文件，请先打开或创建一个 .tf 文件。".into()
        } else {
            "No Terraform files found in this project. Open or create a .tf file first.".into()
        }));
    }
    let zh = host::locale().to_lowercase().starts_with("zh");
    let items: Vec<PickItem> = dirs
        .iter()
        .map(|dir| {
            if dir.is_empty() {
                PickItem::new(".", if zh { "项目根目录" } else { "Project root" })
            } else {
                PickItem::new(dir, dir)
            }
        })
        .collect();
    let title = if zh { "选择 Terraform 模块" } else { "Select Terraform module" };
    let chosen = host::pick(title, &items)?.ok_or(Error::Cancelled)?;
    Ok(if chosen == "." { String::new() } else { chosen })
}

impl Plugin for TerraformTools {
    fn activate(&mut self, _ctx: &Context) -> Result<(), Error> {
        host::log(LogLevel::Info, "terraform tools activated");
        status::install();
        let _ = host::subscribe(EventKind::FileOpened);
        let _ = host::subscribe(EventKind::EditorFocused);
        let _ = host::subscribe_paths("document-changed", &["**/*.tf", "**/*.tofu", "**/*.tfvars", "**/*.hcl"]);
        self.hint_once();
        Ok(())
    }

    fn deactivate(&mut self) {}

    fn run_command(&mut self, id: &str, ctx: &Invocation, _arg: Option<&str>) -> Result<Option<String>, Error> {
        status::refresh(ctx);
        let result = match id {
            "init" => {
                open_terminal("", TERM_INIT, "Terraform: Init", &["init"])?;
                Ok(None)
            }
            "init-current" => {
                let (project, module_rel) = target(ctx)?;
                let title = status::terminal_title(&project, &module_rel, "Terraform: Init");
                open_terminal(&module_rel, TERM_INIT, &title, &["init"])?;
                Ok(None)
            }
            "plan" => {
                let (project, module_rel) = target(ctx)?;
                self.start_plan(&project, &module_rel, false)?;
                Ok(None)
            }
            "plan-visualize" => {
                let (project, module_rel) = target(ctx)?;
                self.start_plan(&project, &module_rel, true)?;
                Ok(None)
            }
            "plan-report" => {
                let (project, module_rel) = target(ctx)?;
                let model = self.load_plan(&project, &module_rel).map_err(Error::Failed)?;
                let state = status::module_state(&project, &module_rel);
                let zh = host::locale().to_lowercase().starts_with("zh");
                let root = project.root().unwrap_or_default();
                let project_name = std::path::Path::new(root.trim_end_matches(['/', '\\']))
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("root");
                let content = report::impact_report(&model, &module_rel, project_name, &state, zh);
                let module = if module_rel.is_empty() { project_name } else { module_rel.as_str() };
                host::open_content_tab(&ContentTab {
                    key: "terraform-plan-report".into(),
                    title: format!("Terraform plan impact · {module}"),
                    file_name: Some("terraform-plan-impact.md".into()),
                    language: Some("markdown".into()),
                    content,
                    read_only: true,
                    actions: Vec::new(),
                })?;
                Ok(None)
            }
            "visualize" => {
                host::reveal_view(ARCH_VIEW)?;
                Ok(None)
            }
            "apply" => {
                let (project, module_rel) = target(ctx)?;
                let saved = plan_file_exists(&project, &module_rel);
                let state = status::module_state(&project, &module_rel);
                let zh = host::locale().to_lowercase().starts_with("zh");
                let model = if saved { self.load_plan(&project, &module_rel).ok() } else { None };
                if saved && state.plan_stale {
                    let items = [
                        PickItem::new("replan", if zh { "重新生成计划（推荐）" } else { "Re-plan now (recommended)" })
                            .description(if zh {
                                "重新计算并更新架构图"
                            } else {
                                "recompute and refresh the graph"
                            }),
                        PickItem::new(
                            "apply-stale",
                            if zh { "仍然应用已过期计划" } else { "Apply the stale plan anyway" },
                        ),
                    ];
                    match host::pick(if zh { "已保存的计划已过期" } else { "The saved plan is stale" }, &items)?
                    {
                        None => return Err(Error::Cancelled),
                        Some(choice) if choice == "replan" => {
                            self.start_plan(&project, &module_rel, true)?;
                            return Ok(None);
                        }
                        Some(_) => {}
                    }
                }
                let prompt = commands::apply_prompt(&module_rel, saved, model.as_ref(), &state, zh);
                if !host::confirm("Terraform: Apply", &prompt)? {
                    return Err(Error::Cancelled);
                }
                let args: Vec<String> = if saved {
                    terraform_args(&module_rel, &["apply", PLAN_FILE])
                } else {
                    terraform_args(&module_rel, &["apply"])
                };
                let key = terminal_key(TERM_APPLY, &module_rel);
                let title = status::terminal_title(&project, &module_rel, "Terraform: Apply");
                host::open_terminal_session(&key, &title, &Command::new("terraform").args(args)).map_err(tf_error)?;
                Ok(None)
            }
            "destroy" => {
                let (project, module_rel) = target(ctx)?;
                let zh = host::locale().to_lowercase().starts_with("zh");
                let state = status::module_state(&project, &module_rel);
                let token = commands::destroy_token(&project, &module_rel);
                let prompt = commands::destroy_prompt(&module_rel, &state.workspace, &token, zh);
                if !host::confirm("Terraform: Destroy", &prompt)? {
                    return Err(Error::Cancelled);
                }
                let ask = if zh {
                    format!("请输入 `{token}` 以确认销毁")
                } else {
                    format!("Type `{token}` to confirm destroy")
                };
                let Some(entered) = host::input(&ask, None)? else {
                    return Err(Error::Cancelled);
                };
                if entered.trim() != token {
                    return Err(Error::Failed(format!(
                        "{} `{token}`",
                        if zh {
                            "销毁已取消：确认名称不匹配，需要输入"
                        } else {
                            "Destroy cancelled: expected"
                        }
                    )));
                }
                let title = status::terminal_title(&project, &module_rel, "Terraform: Destroy");
                open_terminal(&module_rel, TERM_DESTROY, &title, &["destroy"])?;
                Ok(None)
            }
            "refresh" => {
                let (project, module_rel) = target(ctx)?;
                let title = status::terminal_title(&project, &module_rel, "Terraform: Refresh");
                open_terminal(&module_rel, TERM_REFRESH, &title, &["refresh"])?;
                Ok(None)
            }
            "validate" => {
                let (project, module_rel) = target(ctx)?;
                self.run_validate(&project, &module_rel)
            }
            "health" => {
                let (project, module_rel) = target(ctx)?;
                self.check_health(&project, &module_rel)
            }
            "fmt" => {
                let project = ctx.project().ok_or("no open project")?;
                let root = project.root()?;
                let editor_path = ctx.editor().map(|editor| editor.path());
                self.run_fmt(&project, &root, editor_path)
            }
            "output" => {
                let (project, module_rel) = target(ctx)?;
                self.run_outputs(&project, &module_rel)
            }
            "bug-report" => self.generate_bug_report(ctx),
            "open-permissions" => {
                host::open_permissions()?;
                Ok(None)
            }
            "workspace-select" => {
                let (project, module_rel) = target(ctx)?;
                self.select_workspace(&project, &module_rel)
            }
            "workspace-new" => {
                let (project, module_rel) = target(ctx)?;
                self.new_workspace(&project, &module_rel)
            }
            other => Err(Error::NotFound(other.into())),
        };
        status::refresh(ctx);
        result
    }

    fn handle_events(&mut self, events: &[Event], ctx: &Invocation) {
        for event in events {
            match event {
                Event::FileOpened(path) | Event::FileSaved(path) => navigation::decorate_path(ctx, path),
                Event::EditorFocused(Some(path)) => navigation::decorate_path(ctx, path),
                Event::DocumentChanged(change) => {
                    let path = match &change.project {
                        Some(root) => format!("{}/{}", root.trim_end_matches(['/', '\\']), change.path),
                        None => change.path.clone(),
                    };
                    navigation::decorate_path(ctx, &path);
                }
                _ => {}
            }
            if let Some(exited) = event.terminal_exited() {
                self.on_terminal_exited(&exited, ctx);
            }
        }
        status::refresh(ctx);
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
        if let Some(hover) = navigation::hover(doc, at) {
            return Some(hover);
        }
        let offline = host::setting_bool("hover.offlineDocs").unwrap_or(false);
        docs::hover_with_options(doc, at, offline)
    }
}

impl LanguageFeatures for TerraformTools {
    fn document_links(&mut self, doc: &Document) -> Vec<DocumentLink> {
        navigation::document_links(doc)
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

register_plugin!(TerraformTools, views, hover, providers, language_features);
