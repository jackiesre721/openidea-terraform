//! Readable Markdown impact report for a saved Terraform plan. Built from the
//! same masked [`GraphModel`] as the architecture view, so sensitive values
//! never appear here either.

use crate::plan::GraphModel;
use crate::status::ModuleState;
use crate::util::now_secs;
use std::collections::BTreeMap;

const MAX_LISTED: usize = 100;
const MAX_DETAILS: usize = 300;

pub(crate) fn impact_report(
    model: &GraphModel,
    module_rel: &str,
    project_name: &str,
    state: &ModuleState,
    zh: bool,
) -> String {
    let module = if module_rel.is_empty() { project_name } else { module_rel };
    let t = |en: &str, cn: &str| if zh { cn.to_owned() } else { en.to_owned() };
    let action_label = |action: &str| match (zh, action) {
        (true, "create") => "新增",
        (true, "update") => "更新",
        (true, "replace") => "替换",
        (true, "delete") => "删除",
        (true, "read") => "读取",
        (true, _) => "无变化",
        (false, "create") => "create",
        (false, "update") => "update",
        (false, "replace") => "replace",
        (false, "delete") => "delete",
        (false, "read") => "read",
        (false, _) => "no-op",
    };

    let mut out = String::new();
    out.push_str(if zh { "# Terraform 计划影响报告\n\n" } else { "# Terraform plan impact report\n\n" });
    out.push_str(&format!("- {}: `{module}`\n", t("Module", "模块")));
    out.push_str(&format!("- {}: `{}`\n", t("Workspace", "Workspace"), state.workspace));
    out.push_str(&format!("- {}: `{}`\n", t("Plan file", "计划文件"), model.plan_file));
    if let Some(version) = model.terraform_version.as_deref() {
        out.push_str(&format!("- Terraform: `{version}`\n"));
    }
    let freshness = match (state.has_plan, state.plan_stale) {
        (true, true) => t("stale — files changed after the plan was generated", "已过期 — 生成计划后有文件变更"),
        (true, false) => t("up to date", "最新"),
        (false, _) => t("no saved plan on disk", "磁盘上没有已保存的计划"),
    };
    out.push_str(&format!("- {}: {freshness}", t("Freshness", "计划状态")));
    if let Some(modified) = state.plan_modified {
        out.push_str(&format!(" ({})", age_label(modified, zh)));
    }
    out.push_str("\n\n");

    if state.plan_stale {
        out.push_str(&if zh {
            "> **注意**：保存计划后模块文件发生了变更。应用前建议重新执行 Plan & Visualize。\n\n".to_owned()
        } else {
            "> **Note**: module files changed after this plan was saved. Re-run Plan & Visualize before applying.\n\n"
                .to_owned()
        });
    }

    let summary = &model.summary;
    out.push_str(if zh { "## 摘要\n\n" } else { "## Summary\n\n" });
    out.push_str(&format!("{}: **{}**\n\n", t("Resources with changes", "发生变更的资源"), summary.changed()));
    out.push_str(if zh { "| 操作 | 数量 |\n| --- | ---: |\n" } else { "| Action | Count |\n| --- | ---: |\n" });
    for (action, count) in [
        ("create", summary.create),
        ("update", summary.update),
        ("replace", summary.replace),
        ("delete", summary.delete),
        ("read", summary.read),
        ("noop", summary.noop),
    ] {
        out.push_str(&format!("| {} | {count} |\n", action_label(action)));
    }
    if model.truncated > 0 {
        out.push_str(&format!(
            "\n{}\n",
            if zh {
                format!(
                    "计划较大：详细节点只保留了前 {} 个，另有 {} 个未在下方列出。",
                    model.nodes.len(),
                    model.truncated
                )
            } else {
                format!(
                    "Large plan: details cover the first {} resources; {} more are not listed below.",
                    model.nodes.len(),
                    model.truncated
                )
            }
        ));
    }
    out.push('\n');

    // Destructive changes first.
    out.push_str(if zh { "## 破坏性变更\n\n" } else { "## Destructive changes\n\n" });
    let destructive: Vec<_> =
        model.nodes.iter().filter(|node| node.action == "replace" || node.action == "delete").collect();
    if destructive.is_empty() {
        out.push_str(&if zh {
            "没有删除或替换资源。\n\n".to_owned()
        } else {
            "No resources are deleted or replaced.\n\n".to_owned()
        });
    } else {
        for action in ["replace", "delete"] {
            let items: Vec<_> = model.nodes.iter().filter(|node| node.action == action).collect();
            if items.is_empty() {
                continue;
            }
            out.push_str(&format!("### {} ({})\n\n", action_label(action), items.len()));
            for node in items.iter().take(MAX_LISTED) {
                let reason = node.action_reason.as_deref().map(|r| format!(" — {r}")).unwrap_or_default();
                out.push_str(&format!("- `{}` ({}){reason}\n", node.address, node.resource_type));
            }
            if items.len() > MAX_LISTED {
                out.push_str(&format!("- … +{}\n", items.len() - MAX_LISTED));
            }
            out.push('\n');
        }
    }

    // Changes grouped by module and provider.
    if !model.modules.is_empty() {
        out.push_str(if zh { "## 按模块统计\n\n" } else { "## Changes by module\n\n" });
        out.push_str(if zh {
            "| 模块 | 新增 | 更新 | 替换 | 删除 |\n| --- | ---: | ---: | ---: | ---: |\n"
        } else {
            "| Module | Create | Update | Replace | Delete |\n| --- | ---: | ---: | ---: | ---: |\n"
        });
        let labels: BTreeMap<&str, &str> =
            model.modules.iter().map(|module| (module.id.as_str(), module.label.as_str())).collect();
        let mut counts: BTreeMap<&str, [u32; 4]> = BTreeMap::new();
        for node in &model.nodes {
            let entry = counts.entry(node.module.as_str()).or_default();
            match node.action.as_str() {
                "create" => entry[0] += 1,
                "update" => entry[1] += 1,
                "replace" => entry[2] += 1,
                "delete" => entry[3] += 1,
                _ => {}
            }
        }
        for (&id, values) in &counts {
            if values.iter().all(|value| *value == 0) {
                continue;
            }
            let label = labels.get(id).copied().unwrap_or(if id == "root" { "root" } else { id });
            out.push_str(&format!("| `{label}` | {} | {} | {} | {} |\n", values[0], values[1], values[2], values[3]));
        }
        out.push('\n');
    }

    let mut providers: BTreeMap<&str, [u32; 2]> = BTreeMap::new();
    for node in &model.nodes {
        if node.action == "noop" || node.action == "read" {
            continue;
        }
        let entry = providers.entry(node.provider.as_str()).or_default();
        entry[0] += 1;
        if node.action == "delete" || node.action == "replace" {
            entry[1] += 1;
        }
    }
    if !providers.is_empty() {
        out.push_str(if zh { "## 按 Provider 统计\n\n" } else { "## Changes by provider\n\n" });
        out.push_str(if zh {
            "| Provider | 变更资源 | 其中删除/替换 |\n| --- | ---: | ---: |\n"
        } else {
            "| Provider | Changed | Delete/Replace |\n| --- | ---: | ---: |\n"
        });
        for (provider, values) in &providers {
            out.push_str(&format!("| `{provider}` | {} | {} |\n", values[0], values[1]));
        }
        out.push('\n');
    }

    // Attribute-level details for non-noop resources.
    let detailed: Vec<_> = model.nodes.iter().filter(|node| node.action != "noop" && node.action != "read").collect();
    out.push_str(if zh { "## 变更明细\n\n" } else { "## Change details\n\n" });
    if detailed.is_empty() {
        out.push_str(if zh { "计划没有资源变更。\n" } else { "The plan makes no resource changes.\n" });
    } else {
        if zh {
            out.push_str("敏感属性已在计划模型中脱敏，仍请确认是否有需要人工核对的值。\n\n");
        } else {
            out.push_str("Sensitive attributes are masked in the plan model; still review anything that needs a human check.\n\n");
        }
        for node in detailed.iter().take(MAX_DETAILS) {
            let reason = node.action_reason.as_deref().map(|r| format!(" — {r}")).unwrap_or_default();
            out.push_str(&format!(
                "- **{}** `{}` ({} · {}){reason}\n",
                action_label(&node.action),
                node.address,
                node.resource_type,
                node.provider
            ));
            for attr in &node.changed {
                let after = if attr.unknown {
                    t("(known after apply)", "（应用后可知）")
                } else {
                    attr.after.clone().unwrap_or_else(|| t("(none)", "（无）"))
                };
                let before = attr.before.clone().unwrap_or_else(|| t("(none)", "（无）"));
                out.push_str(&format!("  - `{}`: `{}` → `{}`\n", attr.name, before, after));
            }
            if node.changed_count as usize > node.changed.len() {
                out.push_str(&format!("  - … +{}\n", node.changed_count as usize - node.changed.len()));
            }
        }
        if detailed.len() > MAX_DETAILS {
            out.push_str(&format!(
                "\n{}\n",
                if zh {
                    format!("另有 {} 个变更资源未列出。", detailed.len() - MAX_DETAILS)
                } else {
                    format!("{} more changed resources are not listed.", detailed.len() - MAX_DETAILS)
                }
            ));
        }
    }
    out
}

fn age_label(modified: u64, zh: bool) -> String {
    let now = now_secs();
    let seconds = now.saturating_sub(modified);
    if zh {
        if seconds < 60 {
            "刚刚生成".to_owned()
        } else if seconds < 3600 {
            format!("{} 分钟前生成", seconds / 60)
        } else if seconds < 86_400 {
            format!("{} 小时前生成", seconds / 3600)
        } else {
            format!("{} 天前生成", seconds / 86_400)
        }
    } else if seconds < 60 {
        "generated just now".to_owned()
    } else if seconds < 3600 {
        format!("generated {} minute(s) ago", seconds / 60)
    } else if seconds < 86_400 {
        format!("generated {} hour(s) ago", seconds / 3600)
    } else {
        format!("generated {} day(s) ago", seconds / 86_400)
    }
}
