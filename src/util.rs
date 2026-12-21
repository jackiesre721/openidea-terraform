//! Shared helpers for running Terraform, resolving the active module,
//! collecting project files and formatting values.

use crate::PLAN_FILE;
use openidea_plugin::host::{self, Command};
use openidea_plugin::{Error, Invocation, Project};
use std::collections::HashSet;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub(crate) fn storage_get(key: &str) -> Option<String> {
    host::storage::get(key).ok().flatten()
}

pub(crate) fn plan_file_path(module_rel: &str) -> String {
    if module_rel.is_empty() { PLAN_FILE.to_owned() } else { format!("{module_rel}/{PLAN_FILE}") }
}

pub(crate) fn plan_file_exists(project: &Project, module_rel: &str) -> bool {
    project.exists(&plan_file_path(module_rel)).unwrap_or(false)
}

/// Prepends `-chdir=<module>` for module-scoped commands; the project root
/// needs no option so invocations stay short.
pub(crate) fn terraform_args<S: AsRef<str>>(module_rel: &str, args: &[S]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len() + 1);
    if !module_rel.is_empty() {
        out.push(format!("-chdir={module_rel}"));
    }
    out.extend(args.iter().map(|arg| arg.as_ref().to_owned()));
    out
}

pub(crate) fn terraform_command<S: AsRef<str>>(module_rel: &str, args: &[S]) -> Command {
    Command::new("terraform").args(terraform_args(module_rel, args))
}

/// Terminal keys stay unique per module (and within the key length limit).
pub(crate) fn terminal_key(base: &str, module_rel: &str) -> String {
    if module_rel.is_empty() { base.to_owned() } else { format!("{base}-{:08x}", fnv1a(module_rel.as_bytes()) as u32) }
}

pub(crate) fn module_title(base: &str, module_rel: &str) -> String {
    if module_rel.is_empty() { base.to_owned() } else { format!("{base} · {module_rel}") }
}

pub(crate) fn module_label_for_prompt(module_rel: &str) -> String {
    if module_rel.is_empty() { "the project root".to_owned() } else { format!("`{module_rel}`") }
}

pub(crate) fn open_terminal(module_rel: &str, base_key: &str, title: &str, args: &[&str]) -> Result<(), Error> {
    let key = terminal_key(base_key, module_rel);
    let title = module_title(title, module_rel);
    let cmd = terraform_command(module_rel, args);
    host::open_terminal_session(&key, &title, &cmd).map_err(tf_error)?;
    Ok(())
}

pub(crate) fn is_terraform_file_path(path: &str) -> bool {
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
pub(crate) fn active_module_dir(ctx: &Invocation) -> String {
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
pub(crate) fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

pub(crate) fn cache_path(root: &str) -> Option<String> {
    let dir = host::fs::plugin_dir().ok()?;
    let trimmed = dir.trim_end_matches(['/', '\\']);
    Some(format!("{trimmed}/plan-{:016x}.json", fnv1a(root.as_bytes())))
}

/// Reads `.terraform.lock.hcl` files next to the project's Terraform files
/// (module directories and the project root), skipping duplicates.
pub(crate) fn project_lock_files(project: &Project, files: &[(String, String)]) -> Vec<String> {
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

pub(crate) fn project_tf_files(project: &Project) -> Vec<(String, String)> {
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

pub(crate) fn is_project_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.starts_with('\\')
        && !path.split(['/', '\\']).any(|part| part == ".." || part == "~")
        && !path.contains(':')
}

pub(crate) fn tf_error(error: Error) -> Error {
    match &error {
        Error::Denied(capability) if capability.starts_with("process:") => Error::Failed(
            "Terraform CLI is not permitted. Grant the process:terraform capability in Settings › Plugins.".into(),
        ),
        _ => error,
    }
}

pub(crate) fn describe(error: &Error) -> String {
    match error {
        Error::Denied(capability) if capability.starts_with("process:") => {
            "Terraform CLI is not permitted. Grant the process:terraform capability in Settings › Plugins.".into()
        }
        other => other.to_string(),
    }
}

pub(crate) fn host_env_detail() -> &'static str {
    "OpenIDEA desktop"
}

pub(crate) fn first_line(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or("").trim();
    truncate(line, max)
}

pub(crate) fn percent_encode(text: &str) -> String {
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

pub(crate) fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
