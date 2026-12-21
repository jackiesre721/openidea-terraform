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
use openidea_plugin::{Context, Error, Event, Invocation, LogLevel, Plugin, Position, register_plugin};
use std::collections::{HashMap, HashSet};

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
