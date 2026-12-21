//! Status bar context: active module, workspace, init state and plan freshness,
//! plus a menu of the plugin's workflow commands for that module.

use crate::util::{active_module_dir, module_dir_path, plan_file_path};
use openidea_plugin::host;
use openidea_plugin::{Invocation, Project, StatusItem, StatusMenuEntry};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModuleState {
    pub module_rel: String,
    pub workspace: String,
    pub initialized: bool,
    pub has_plan: bool,
    pub plan_modified: Option<u64>,
    pub plan_stale: bool,
}

pub(crate) fn module_state(project: &Project, module_rel: &str) -> ModuleState {
    let initialized = project.exists(&module_dir_path(module_rel, ".terraform")).unwrap_or(false)
        || project.exists(&module_dir_path(module_rel, ".terraform.lock.hcl")).unwrap_or(false);
    let workspace = project
        .read_file(&module_dir_path(module_rel, ".terraform/environment"))
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "default".to_owned());
    let plan_rel = plan_file_path(module_rel);
    let has_plan = project.exists(&plan_rel).unwrap_or(false);
    let plan_modified = has_plan.then(|| project.stat(&plan_rel).ok().and_then(|stat| stat.modified)).flatten();
    let source_modified = plan_modified.map(|_| source_times(project, module_rel));
    let plan_stale = plan_is_stale(plan_modified, source_modified.unwrap_or_default());
    ModuleState { module_rel: module_rel.to_owned(), workspace, initialized, has_plan, plan_modified, plan_stale }
}

fn source_times(project: &Project, module_rel: &str) -> Vec<Option<u64>> {
    let root = project.root().unwrap_or_default().replace('\\', "/");
    let root = root.trim_end_matches('/');
    let mut paths = BTreeSet::new();
    for glob in ["**/*.tf", "**/*.tofu", "**/*.tfvars"] {
        if let Ok(found) = project.find_files(glob, 2000) {
            for path in found {
                let absolute = path.replace('\\', "/");
                let relative = absolute.strip_prefix(&format!("{root}/")).unwrap_or(&absolute).to_owned();
                if relative.split('/').any(|part| part == ".terraform") {
                    continue;
                }
                let dir = relative.rsplit_once('/').map_or("", |(dir, _)| dir);
                if dir == module_rel {
                    paths.insert(path);
                }
            }
        }
    }
    let lock = module_dir_path(module_rel, ".terraform.lock.hcl");
    if project.exists(&lock).unwrap_or(false) {
        paths.insert(lock);
    }
    paths.into_iter().map(|path| project.stat(&path).ok().and_then(|stat| stat.modified)).collect()
}

/// True when the saved plan is older than any module source or lock file.
fn plan_is_stale(plan_modified: Option<u64>, sources: Vec<Option<u64>>) -> bool {
    let Some(plan) = plan_modified else { return false };
    sources.into_iter().flatten().any(|modified| modified > plan)
}

pub(crate) fn terminal_title(project: &Project, module_rel: &str, base: &str) -> String {
    let workspace = module_state(project, module_rel).workspace;
    let module = if module_rel.is_empty() { "root" } else { module_rel };
    format!("{base} · {module} · ws {workspace}")
}

/// Sets the status bar item before any Terraform file is focused.
pub(crate) fn install() {
    let zh = host::locale().to_lowercase().starts_with("zh");
    let (item, menu) = build_without_project(None, zh);
    let _ = host::set_window_status_item_menu("terraform", &item, &menu);
}

pub(crate) fn refresh(ctx: &Invocation) {
    let Some(project) = ctx.project() else { return };
    let active = active_module_dir(ctx);
    let zh = host::locale().to_lowercase().starts_with("zh");
    let (item, menu) = build(&project, active.as_deref(), zh);
    let _ = host::set_window_status_item_menu("terraform", &item, &menu);
}

fn build_without_project(active: Option<&str>, zh: bool) -> (StatusItem, Vec<StatusMenuEntry>) {
    let (text, tooltip) = if zh {
        ("Terraform · 未选择模块".to_owned(), "打开一个 Terraform 文件，或点击菜单选择目标模块".to_owned())
    } else {
        ("Terraform · no module".to_owned(), "Open a Terraform file, or click to pick a target module".to_owned())
    };
    (StatusItem { text, tooltip: Some(tooltip), command: None }, menu(active, zh))
}

fn build(project: &Project, active: Option<&str>, zh: bool) -> (StatusItem, Vec<StatusMenuEntry>) {
    let (text, tooltip) = match active {
        Some(module_rel) => {
            let state = module_state(project, module_rel);
            let module = if module_rel.is_empty() { "root" } else { module_rel };
            let init = if state.initialized {
                if zh { "已初始化" } else { "initialized" }
            } else if zh {
                "未初始化"
            } else {
                "not initialized"
            };
            let plan = match (state.has_plan, state.plan_stale) {
                (false, _) => {
                    if zh {
                        "无计划"
                    } else {
                        "no plan"
                    }
                }
                (true, true) => {
                    if zh {
                        "计划过期"
                    } else {
                        "plan stale"
                    }
                }
                (true, false) => {
                    if zh {
                        "计划就绪"
                    } else {
                        "plan ready"
                    }
                }
            };
            let ws =
                if state.workspace == "default" { "ws default".to_owned() } else { format!("ws {}", state.workspace) };
            let text = format!("Terraform · {module} · {ws} · {init} · {plan}");
            let tooltip =
                format!("Terraform\nModule: {module}\nWorkspace: {}\nInit: {init}\nPlan: {plan}", state.workspace);
            (text, tooltip)
        }
        None => {
            let text = if zh { "Terraform · 未选择模块" } else { "Terraform · no module" }.to_owned();
            let tooltip = if zh {
                "打开一个 Terraform 文件，或点击菜单选择目标模块".to_owned()
            } else {
                "Open a Terraform file, or click to pick a target module".to_owned()
            };
            (text, tooltip)
        }
    };
    let item = StatusItem { text, tooltip: Some(tooltip), command: None };
    (item, menu(active, zh))
}

fn menu(active: Option<&str>, zh: bool) -> Vec<StatusMenuEntry> {
    let target = active.map(|dir| if dir.is_empty() { "root" } else { dir }).unwrap_or("—");
    let label = |en: &str, cn: &str| if zh { cn.to_owned() } else { en.to_owned() };
    vec![
        StatusMenuEntry::Header(format!("Terraform · {target}")),
        StatusMenuEntry::action(label("Init Current Module", "初始化当前模块"), "init-current")
            .with_description(target),
        StatusMenuEntry::action(label("Init Project Root", "初始化项目根目录"), "init"),
        StatusMenuEntry::action(label("Validate", "校验"), "validate").with_description(target),
        StatusMenuEntry::action(label("Check Module Health", "检查模块健康"), "health").with_description(target),
        StatusMenuEntry::action(label("Plan & Visualize", "生成计划并可视化"), "plan-visualize")
            .with_description(target),
        StatusMenuEntry::action(label("Show Plan Impact Report", "查看计划影响报告"), "plan-report")
            .with_description(target),
        StatusMenuEntry::action(label("Show Architecture", "查看架构图"), "visualize"),
        StatusMenuEntry::Separator,
        StatusMenuEntry::action(label("Apply", "应用变更"), "apply").with_description(target),
        StatusMenuEntry::action(label("Destroy…", "销毁资源…"), "destroy").with_description(target),
        StatusMenuEntry::action(label("Refresh State", "刷新状态"), "refresh").with_description(target),
        StatusMenuEntry::action(label("Show Outputs", "查看输出"), "output").with_description(target),
        StatusMenuEntry::Separator,
        StatusMenuEntry::action(label("Select Workspace", "选择工作区"), "workspace-select").with_description(target),
        StatusMenuEntry::action(label("New Workspace", "新建工作区"), "workspace-new").with_description(target),
        StatusMenuEntry::Separator,
        StatusMenuEntry::action(label("Format Files", "格式化文件"), "fmt"),
        StatusMenuEntry::action(label("Open Plugin Permissions", "打开插件权限"), "open-permissions"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_stale_plans_by_modification_time() {
        assert!(!plan_is_stale(None, vec![Some(10)]));
        assert!(!plan_is_stale(Some(10), vec![Some(5), None, Some(10)]));
        assert!(plan_is_stale(Some(10), vec![Some(5), Some(11)]));
    }
}
