//! Ctrl/⌘-click navigation for the editor: links a local module's name and
//! `source` string to the module's Terraform file.

use crate::explore::module_sources;
use openidea_plugin::language_features::DocumentLink;
use openidea_plugin::providers::Document;
use openidea_plugin::{Project, Range, host, text};
use std::path::{Component, Path, PathBuf};

pub fn document_links(doc: &Document) -> Vec<DocumentLink> {
    if !matches!(doc.language.as_str(), "terraform" | "terraform-vars" | "hcl") {
        return Vec::new();
    }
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
}
