//! Ctrl/⌘-click navigation for the editor: links a local module's name and
//! `source` string to the module's Terraform file.

use crate::explore::{ModuleSummary, engine_markers, module_sources};
use openidea_plugin::hover::{Document, Hover};
use openidea_plugin::language_features::DocumentLink;
use openidea_plugin::{Invocation, MarkdownDecoration, Position, Project, Range, host, text};
use std::path::{Component, Path, PathBuf};

pub fn document_links(doc: &Document) -> Vec<DocumentLink> {
    if !matches!(doc.language.as_str(), "terraform" | "terraform-vars" | "hcl") {
        return Vec::new();
    }
    decorate_document(doc);
    let Some(project) = host::project_of(&doc.path) else {
        return Vec::new();
    };
    let Ok(root) = project.root() else {
        return Vec::new();
    };
    let root = normalize(Path::new(&root));
    let doc_path = normalize(Path::new(&doc.path));
    let Some(base) = doc_path.parent() else {
        return Vec::new();
    };

    let mut links = Vec::new();
    for module in module_sources(&doc.text) {
        let value = module.value.trim();
        if !(value.starts_with("./") || value.starts_with("../")) {
            continue;
        }
        let dir = normalize(&base.join(value));
        let Ok(relative) = dir.strip_prefix(&root) else {
            continue;
        };
        let Some(target) = module_file(&project, &dir, relative) else {
            continue;
        };
        let target = target.to_string_lossy().replace('\\', "/");
        let mut add = |span: (usize, usize)| {
            let range = Range { start: text::position(&doc.text, span.0), end: text::position(&doc.text, span.1) };
            links.push(DocumentLink { range, target: target.clone() });
        };
        if let Some(label) = module.label {
            add(label);
        }
        add(module.source);
    }
    links
}

pub fn hover(doc: &Document, at: Position) -> Option<Hover> {
    if !matches!(doc.language.as_str(), "terraform" | "terraform-vars" | "hcl") {
        return None;
    }
    let offset = text::offset(&doc.text, at)?;
    let module = module_sources(&doc.text)
        .into_iter()
        .find(|module| span_contains(module.label, offset) || span_contains(Some(module.source), offset))?;
    let value = module.value.trim();
    if !(value.starts_with("./") || value.starts_with("../")) {
        return None;
    }
    let project = host::project_of(&doc.path)?;
    let root = normalize(Path::new(&project.root().ok()?));
    let base = normalize(Path::new(&doc.path)).parent()?.to_path_buf();
    let dir = normalize(&base.join(value));
    let relative = dir.strip_prefix(&root).ok()?;
    let target = module_file(&project, &dir, relative)?;
    let files = module_files(&project, &dir, relative);

    let name = module.label.map(|(start, end)| doc.text[start..end].to_owned()).unwrap_or_else(|| value.to_owned());
    let target_rel = target.strip_prefix(&root).unwrap_or(&target).to_string_lossy().replace('\\', "/");
    let mut markdown = format!(
        "**Terraform module `{name}`**\n\nSource `{value}` → `{target_rel}`  \nCtrl/⌘-click to open the module file.\n"
    );

    let summary = ModuleSummary::from_files(&files);
    if !summary.variables.is_empty() {
        markdown.push_str(&format!("\n**Variables ({})**\n", summary.variables.len()));
        for (name, description) in summary.variables.iter().take(12) {
            push_declaration(&mut markdown, name, description.as_deref());
        }
        if summary.variables.len() > 12 {
            markdown.push_str(&format!("- +{} more\n", summary.variables.len() - 12));
        }
    }
    if !summary.outputs.is_empty() {
        markdown.push_str(&format!("\n**Outputs ({})**\n", summary.outputs.len()));
        for (name, description) in summary.outputs.iter().take(12) {
            push_declaration(&mut markdown, name, description.as_deref());
        }
        if summary.outputs.len() > 12 {
            markdown.push_str(&format!("- +{} more\n", summary.outputs.len() - 12));
        }
    }
    if summary.resources > 0 || summary.data_sources > 0 {
        markdown.push_str(&format!("\n**Resources:** {} managed · {} data\n", summary.resources, summary.data_sources));
    }

    let span = if span_contains(module.label, offset) { module.label } else { Some(module.source) }?;
    Some(Hover::new(markdown).range(span_range(&doc.text, span)))
}

fn span_contains(span: Option<(usize, usize)>, offset: usize) -> bool {
    span.is_some_and(|(start, end)| offset >= start && offset <= end)
}

fn span_range(text: &str, (start, end): (usize, usize)) -> Range {
    Range { start: text::position(text, start), end: text::position(text, end) }
}

fn push_declaration(markdown: &mut String, name: &str, description: Option<&str>) {
    let description = description.map(|d| d.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
    if description.is_empty() {
        markdown.push_str(&format!("- `{name}`\n"));
    } else {
        markdown.push_str(&format!("- `{name}` — {}\n", crate::util::truncate(&description, 100)));
    }
}

fn module_files(project: &Project, dir: &Path, relative: &Path) -> Vec<(String, String)> {
    let rel = relative.to_string_lossy().replace('\\', "/");
    let prefix = if rel.is_empty() { String::new() } else { format!("{rel}/") };
    let mut paths = Vec::new();
    for ext in ["tf", "tofu"] {
        if let Ok(found) = project.find_files(&format!("{prefix}*.{ext}"), 128) {
            paths.extend(found.into_iter().map(PathBuf::from).filter(|path| path.parent() == Some(dir)));
        }
    }
    paths.sort();
    paths.dedup();
    paths
        .into_iter()
        .filter_map(|path| {
            let text = project.read_file(&path.to_string_lossy()).ok()?;
            Some((path.to_string_lossy().into_owned(), text))
        })
        .collect()
}

const ENGINE_SET: &str = "terraform-engines";

/// Publishes RDS/database engine badges for an open document.
pub(crate) fn decorate_document(doc: &Document) {
    let items = engine_decorations(&doc.text);
    let _ = host::set_markdown_decorations(&doc.path, ENGINE_SET, &items);
}

/// Refreshes engine badges after an editor event names `path`.
pub(crate) fn decorate_path(ctx: &Invocation, path: &str) {
    let Some(project) = ctx.project() else { return };
    let Ok(root) = project.root() else { return };
    let absolute = if Path::new(path).is_absolute() {
        normalize(Path::new(path))
    } else {
        normalize(&Path::new(&root).join(path))
    };
    let path = absolute.to_string_lossy().replace('\\', "/");
    if !crate::util::is_terraform_file_path(&path) {
        return;
    }
    let items = project.read_file(&path).map(|text| engine_decorations(&text)).unwrap_or_default();
    let _ = host::set_markdown_decorations(&path, ENGINE_SET, &items);
}

fn engine_decorations(text: &str) -> Vec<MarkdownDecoration> {
    engine_markers(text)
        .into_iter()
        .map(|marker| {
            let version = marker.engine_version.clone().filter(|v| !v.is_empty());
            let title = match &version {
                Some(version) => format!("{} {version}", marker.engine),
                None => marker.engine.clone(),
            };
            let mut markdown = format!("**Database · {title}**\n\n- Address: `{}`\n", marker.address);
            if let Some(version) = &version {
                markdown.push_str(&format!("- Engine version: `{version}`\n"));
            }
            if let Some(instance_type) = &marker.instance_type {
                markdown.push_str(&format!("- Instance type: `{instance_type}`\n"));
            }
            if let Some(database) = &marker.database {
                markdown.push_str(&format!("- Database: `{database}`\n"));
            }
            if let Some(service) = &marker.service {
                markdown.push_str(&format!("- Service: `{service}`\n"));
            }
            MarkdownDecoration {
                range: span_range(text, marker.label),
                style: "info".into(),
                hover: Some(format!("{} ({})", marker.engine, marker.address)),
                after: Some(format!("  · {title}")),
                markdown_hover: Some(markdown),
            }
        })
        .collect()
}

fn module_file(project: &Project, dir: &Path, relative: &Path) -> Option<PathBuf> {
    let rel = relative.to_string_lossy().replace('\\', "/");
    let prefix = if rel.is_empty() { String::new() } else { format!("{rel}/") };
    let main = format!("{prefix}main.tf");
    if project.exists(&main).unwrap_or(false) {
        return Some(dir.join("main.tf"));
    }
    let mut files = Vec::new();
    for ext in ["tf", "tofu"] {
        if let Ok(found) = project.find_files(&format!("{prefix}*.{ext}"), 64) {
            files.extend(found.into_iter().map(PathBuf::from).filter(|path| path.parent() == Some(dir)));
        }
    }
    files.sort();
    files.into_iter().next()
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    fn host() -> MockHost {
        let host = MockHost::install().with_capabilities(&["project.read"]);
        host.set_project_root(Some("/project"));
        host
    }

    #[test]
    fn links_local_module_name_and_source() {
        let host = host();
        let source = "# ACK\nmodule \"ack\" {\n  source = \"../../modules/ack\"\n}\n";
        host.add_file("/project/environments/dev/ack.tf", source);
        host.add_file("/project/modules/ack/main.tf", "resource \"x\" \"y\" {}\n");
        let doc = Document {
            path: "/project/environments/dev/ack.tf".into(),
            language: "terraform".into(),
            version: 1,
            text: source.into(),
        };
        let links = document_links(&doc);
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].target, "/project/modules/ack/main.tf");
        assert_eq!(links[0].range.start.line, 1);
        assert_eq!(links[0].range.start.character, 8);
        assert_eq!(links[1].range.start.line, 2);
        assert_eq!(links[1].range.start.character, 12);
    }

    #[test]
    fn falls_back_to_first_module_file_and_ignores_remote_sources() {
        let host = host();
        let source = "module \"net\" {\n  source = \"./net\"\n}\nmodule \"vpc\" {\n  source = \"terraform-aws-modules/vpc/aws\"\n}\n";
        host.add_file("/project/main.tf", source);
        host.add_file("/project/net/variables.tf", "variable \"x\" {}\n");
        let doc =
            Document { path: "/project/main.tf".into(), language: "terraform".into(), version: 1, text: source.into() };
        let links = document_links(&doc);
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].target, "/project/net/variables.tf");
    }

    #[test]
    fn hover_describes_local_module_inputs_and_outputs() {
        let host = host();
        let source = "module \"ack\" {\n  source = \"../../modules/ack\"\n}\n";
        host.add_file("/project/environments/dev/ack.tf", source);
        host.add_file(
            "/project/modules/ack/main.tf",
            "variable \"cluster_name\" {\n  description = \"ACK cluster name\"\n  type = string\n}\noutput \"cluster_id\" {\n  description = \"Cluster id\"\n}\nresource \"alicloud_cs\" \"ack\" {}\ndata \"alicloud_vpcs\" \"all\" {}\n",
        );
        let doc = Document {
            path: "/project/environments/dev/ack.tf".into(),
            language: "terraform".into(),
            version: 1,
            text: source.into(),
        };
        let at = text::position(source, source.find("ack\"").unwrap() + 1);
        let hover = hover(&doc, at).expect("module hover");
        assert!(hover.markdown.contains("Terraform module `ack`"));
        assert!(hover.markdown.contains("../../modules/ack"));
        assert!(hover.markdown.contains("modules/ack/main.tf"));
        assert!(hover.markdown.contains("Variables (1)"));
        assert!(hover.markdown.contains("cluster_name"));
        assert!(hover.markdown.contains("ACK cluster name"));
        assert!(hover.markdown.contains("Outputs (1)"));
        assert!(hover.markdown.contains("cluster_id"));
        assert!(hover.markdown.contains("1 managed · 1 data"));
    }

    #[test]
    fn decorates_module_blocks_with_database_engines() {
        use openidea_plugin::Plugin;
        let host = host();
        let source = r#"module "rds_mysql" {
  source = "../../modules/rds"
  engine = "mysql"
  engine_version = "8.0"
  instance_type = "mysql.n2.medium.1"
  database_name = "app_db"
}

module "rds_pgsql" {
  source = "../../modules/rds"
  engine = "postgresql"
  engine_version = "17"
}
"#;
        host.add_file("/project/environments/dev/rds.tf", source);
        let mut plugin = crate::TerraformTools::default();
        plugin.handle_events(
            &[openidea_plugin::Event::FileOpened("/project/environments/dev/rds.tf".into())],
            &host.invocation(),
        );
        let decorations = host.markdown_decorations();
        let items = decorations.values().find(|items| !items.is_empty()).expect("engine decorations");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].range.start.line, 0);
        assert_eq!(items[0].after.as_deref(), Some("  · MySQL 8.0"));
        assert!(items[0].markdown_hover.as_deref().unwrap().contains("mysql.n2.medium.1"));
        assert_eq!(items[1].after.as_deref(), Some("  · PostgreSQL 17"));
    }
}
