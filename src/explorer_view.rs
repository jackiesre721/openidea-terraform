//! Terraform Explorer view: renders the scanned modules and providers and
//! handles its button/collapse/activate events.

use crate::util::{project_lock_files, project_tf_files, truncate};
use crate::{EXPLORER_VIEW, TerraformTools, explore, status};
use openidea_plugin::host;
use openidea_plugin::views::{Body, Button, TreeItem, View, ViewEvent};
use openidea_plugin::{Error, Invocation};
use std::collections::BTreeMap;

#[derive(Clone)]
pub(crate) enum ExplorerAction {
    Open { path: String, line: u32 },
    Url(String),
}

impl TerraformTools {
    pub(crate) fn render_explorer(&mut self, ctx: &Invocation) -> View {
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

        // Environment / module map: one expandable entry per directory that
        // contains Terraform files, with its workspace, init state, plan
        // freshness and resource counts, plus the module calls it makes.
        let mut by_dir: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
        for (path, text) in &files {
            let dir = path.rsplit_once('/').map_or(String::new(), |(dir, _)| dir.to_owned());
            by_dir.entry(dir).or_default().push((path.clone(), text.clone()));
        }
        let mut calls_by_dir: BTreeMap<String, Vec<&explore::ModuleRef>> = BTreeMap::new();
        for module in &explorer.modules {
            let dir = module.file.rsplit_once('/').map_or(String::new(), |(dir, _)| dir.to_owned());
            calls_by_dir.entry(dir).or_default().push(module);
        }
        if !by_dir.is_empty() {
            let collapsed = self.has_collapsed("sec:modules");
            items.push(
                TreeItem::new("sec:modules", if zh { "模块与环境" } else { "Modules & environments" })
                    .icon("module")
                    .detail(&by_dir.len().to_string())
                    .expandable(!collapsed),
            );
            if !collapsed {
                for (dir_index, (dir, dir_files)) in by_dir.iter().enumerate() {
                    let key = format!("dir:{dir_index}");
                    let state = status::module_state(&project, dir);
                    let summary = explore::ModuleSummary::from_files(dir_files);
                    let mut parts: Vec<String> = Vec::new();
                    parts.push(format!("ws {}", state.workspace));
                    parts.push(if state.initialized {
                        if zh { "已初始化" } else { "initialized" }.to_owned()
                    } else {
                        if zh { "未初始化" } else { "not initialized" }.to_owned()
                    });
                    parts.push(match (state.has_plan, state.plan_stale) {
                        (false, _) => if zh { "无计划" } else { "no plan" }.to_owned(),
                        (true, true) => if zh { "计划过期" } else { "plan stale" }.to_owned(),
                        (true, false) => if zh { "计划就绪" } else { "plan ready" }.to_owned(),
                    });
                    if summary.resources > 0 {
                        parts.push(if zh {
                            format!("{} 资源", summary.resources)
                        } else {
                            format!("{} resources", summary.resources)
                        });
                    }
                    if summary.data_sources > 0 {
                        parts.push(if zh {
                            format!("{} 数据源", summary.data_sources)
                        } else {
                            format!("{} data", summary.data_sources)
                        });
                    }
                    let detail = parts.join(" · ");
                    let label = if dir.is_empty() { "." } else { dir.as_str() };
                    let calls = calls_by_dir.get(dir).map(Vec::as_slice).unwrap_or(&[]);
                    items.push(
                        TreeItem::new(&key, label)
                            .parent("sec:modules")
                            .icon("folder")
                            .detail(&detail)
                            .expandable(!calls.is_empty()),
                    );
                    if let Some((first_file, _)) = dir_files.first() {
                        self.explorer_actions
                            .insert(key.clone(), ExplorerAction::Open { path: first_file.clone(), line: 0 });
                    }
                    for (call_index, module) in calls.iter().enumerate() {
                        let child_key = format!("m:{dir_index}:{call_index}");
                        let mut detail = format!("{} · {}", kind_label(&module.kind), truncate(&module.source, 64));
                        if let Some(version) = module.version.as_deref().filter(|v| !v.is_empty()) {
                            detail.push_str(&format!(" · {version}"));
                        }
                        let icon = if module.kind == "local" { "folder" } else { "module" };
                        items.push(TreeItem::new(&child_key, &module.name).parent(&key).icon(icon).detail(&detail));
                        if let Some(path) = module.open.clone() {
                            self.explorer_actions.insert(child_key, ExplorerAction::Open { path, line: 0 });
                        } else if let Some(url) = module.url.clone() {
                            self.explorer_actions.insert(child_key, ExplorerAction::Url(url));
                        }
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

    pub(crate) fn has_collapsed(&self, key: &str) -> bool {
        self.collapsed.contains(key)
    }

    pub(crate) fn handle_explorer_event(&mut self, event: ViewEvent) -> Result<(), Error> {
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
}
