//! Turns `terraform show -json <plan>` output into the compact architecture
//! model the web view draws.
//!
//! The model keeps what a diagram needs: resources with their action, module
//! hierarchy, providers, dependency edges derived from the configuration's
//! references and the changed attributes shown in the details panel. Values
//! marked sensitive in the plan are masked so secrets never reach the web view.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Most resources sent to the web view. The plan's summary still counts all.
pub const MAX_NODES: usize = 2000;
const MAX_EDGES: usize = 8000;
const MAX_ATTRS: usize = 10;
const MAX_VALUE_CHARS: usize = 100;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub create: u32,
    pub update: u32,
    pub delete: u32,
    pub replace: u32,
    pub read: u32,
    pub noop: u32,
}

impl Summary {
    fn add(&mut self, action: &str) {
        match action {
            "create" => self.create += 1,
            "update" => self.update += 1,
            "delete" => self.delete += 1,
            "replace" => self.replace += 1,
            "read" => self.read += 1,
            _ => self.noop += 1,
        }
    }

    pub fn changed(&self) -> u32 {
        self.create + self.update + self.delete + self.replace
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleNode {
    pub id: String,
    /// The module address (`module.vpc`, `module.vpc.module.db`), `root` for the root module.
    pub label: String,
    pub parent: Option<String>,
    pub source: Option<String>,
    pub depth: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInfo {
    pub name: String,
    pub source: String,
    pub resources: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttrChange {
    pub name: String,
    pub before: Option<String>,
    pub after: Option<String>,
    /// The new value is only known after apply.
    pub unknown: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceNode {
    /// Full resource address, e.g. `module.vpc.aws_subnet.private["a"]`.
    pub address: String,
    /// Module id: `root` or the module address.
    pub module: String,
    #[serde(rename = "type")]
    pub resource_type: String,
    pub name: String,
    /// Instance key of a `count` or `for_each` resource.
    pub index: Option<Value>,
    /// `managed` or `data`.
    pub mode: String,
    /// Short provider name, e.g. `aws` or `terraform`.
    pub provider: String,
    pub provider_source: String,
    /// `create`, `update`, `delete`, `replace`, `read` or `noop`.
    pub action: String,
    pub action_reason: Option<String>,
    pub changed: Vec<AttrChange>,
    /// Changed attributes before the model's per-resource cap.
    pub changed_count: u32,
    /// Project-relative file and zero-based line of the resource declaration.
    pub file: Option<String>,
    pub line: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Edge {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphModel {
    /// Unix seconds when this model was built.
    pub generated_at: u64,
    pub terraform_version: Option<String>,
    pub format_version: Option<String>,
    /// Project-relative path of the plan file the model came from.
    pub plan_file: String,
    pub has_changes: bool,
    pub summary: Summary,
    pub modules: Vec<ModuleNode>,
    pub providers: Vec<ProviderInfo>,
    pub nodes: Vec<ResourceNode>,
    pub edges: Vec<Edge>,
    /// Resources left out because the plan had more than [`MAX_NODES`].
    pub truncated: u32,
}

/// Declaration locations found in the project's `.tf` files.
#[derive(Clone, Debug, Default)]
pub struct SourceIndex {
    map: HashMap<String, (String, u32)>,
}

impl SourceIndex {
    pub fn insert(&mut self, key: &str, file: &str, line: u32) {
        self.map.entry(key.to_owned()).or_insert_with(|| (file.to_owned(), line));
    }

    pub fn get(&self, key: &str) -> Option<(String, u32)> {
        self.map.get(key).cloned()
    }
}

/// Builds the graph from a plan JSON document.
pub fn build(plan: &Value, sources: &SourceIndex, plan_file: &str, generated_at: u64) -> GraphModel {
    let terraform_version = plan.get("terraform_version").and_then(Value::as_str).map(str::to_owned);
    let format_version = plan.get("format_version").and_then(Value::as_str).map(str::to_owned);

    let mut modules: BTreeMap<String, ModuleNode> = BTreeMap::new();
    ensure_module(&mut modules, "root", None, 0);

    // 1. Module tree, configured resources and module calls from `configuration`.
    let mut config = ConfigInfo::default();
    if let Some(root) = plan.get("configuration").and_then(|c| c.get("root_module")) {
        walk_config_module(root, "root", "", 0, &mut modules, &mut config);
    }

    // 2. Resources from `resource_changes` (falls back to planned values).
    let mut summary = Summary::default();
    let mut nodes: Vec<ResourceNode> = Vec::new();
    let mut provider_counts: BTreeMap<(String, String), u32> = BTreeMap::new();
    let mut seen: HashSet<String> = HashSet::new();
    if let Some(changes) = plan.get("resource_changes").and_then(Value::as_array) {
        for change in changes {
            let Some(node) = node_from_change(change, sources, &mut modules, &mut summary) else { continue };
            if !seen.insert(node.address.clone()) {
                continue;
            }
            *provider_counts.entry((node.provider.clone(), node.provider_source.clone())).or_insert(0) += 1;
            nodes.push(node);
        }
    } else if let Some(root) = plan.get("planned_values").and_then(|p| p.get("root_module")) {
        collect_planned(root, "", sources, &mut modules, &mut nodes, &mut provider_counts, &mut seen);
    }
    // A plan with only deleted resources still reports them in `resource_changes`;
    // modules that came from configuration but hold no resource stay in the graph
    // only when they have a node (handled when the web view lays out modules).

    let has_changes = summary.changed() > 0;
    let total_nodes = nodes.len();
    let truncated = total_nodes.saturating_sub(MAX_NODES) as u32;
    if nodes.len() > MAX_NODES {
        nodes.truncate(MAX_NODES);
    }

    // 3. Resolve references into edges between the surviving nodes.
    let mut by_base: HashMap<String, Vec<String>> = HashMap::new();
    for node in &nodes {
        by_base.entry(strip_indices(&node.address)).or_default().push(node.address.clone());
    }
    let edges = resolve_edges(&config, &by_base);

    // 4. Providers, modules sorted for a stable layout.
    let providers = provider_counts
        .into_iter()
        .map(|((name, source), resources)| ProviderInfo { name, source, resources })
        .collect();
    let mut modules: Vec<ModuleNode> =
        modules.into_values().filter(|m| m.id == "root" || nodes.iter().any(|n| n.module == m.id)).collect();
    modules.sort_by_key(|m| (m.depth, m.label.clone()));

    GraphModel {
        generated_at,
        terraform_version,
        format_version,
        plan_file: plan_file.to_owned(),
        has_changes,
        summary,
        modules,
        providers,
        nodes,
        edges,
        truncated,
    }
}

fn ensure_module(modules: &mut BTreeMap<String, ModuleNode>, id: &str, source: Option<String>, depth: u32) {
    if modules.contains_key(id) {
        if let Some(source) = source {
            let entry = modules.get_mut(id).unwrap();
            if entry.source.is_none() {
                entry.source = Some(source);
            }
        }
        return;
    }
    let parent_id = if id == "root" {
        None
    } else if let Some(pos) = id.rfind(".module.") {
        let parent = &id[..pos];
        ensure_module(modules, parent, None, 0);
        Some(parent.to_owned())
    } else {
        ensure_module(modules, "root", None, 0);
        Some("root".to_owned())
    };
    let calculated = match &parent_id {
        Some(parent) => modules.get(parent).map_or(depth, |m| m.depth + 1),
        None => 0,
    };
    let label = if id == "root" { "root".to_owned() } else { id.to_owned() };
    modules.insert(
        id.to_owned(),
        ModuleNode { id: id.to_owned(), label, parent: parent_id, source, depth: calculated.max(depth) },
    );
}

fn node_from_change(
    change: &Value,
    sources: &SourceIndex,
    modules: &mut BTreeMap<String, ModuleNode>,
    summary: &mut Summary,
) -> Option<ResourceNode> {
    let address = change.get("address").and_then(Value::as_str)?.to_owned();
    let resource_type = change.get("type").and_then(Value::as_str).unwrap_or("").to_owned();
    let name = change.get("name").and_then(Value::as_str).unwrap_or("").to_owned();
    let mode = change.get("mode").and_then(Value::as_str).unwrap_or("managed").to_owned();
    let module_id = change
        .get("module_address")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| "root".to_owned());
    ensure_module(modules, &module_id, None, 0);
    let failure = change.get("change");
    let actions: Vec<String> = failure
        .and_then(|c| c.get("actions"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default();
    let action = classify(&actions);
    summary.add(action);
    let (provider, provider_source) = split_provider(change.get("provider_name").and_then(Value::as_str).unwrap_or(""));
    let (changed, changed_count) = diff_changes(failure);
    let local_key =
        if mode == "data" { format!("data.{resource_type}.{name}") } else { format!("{resource_type}.{name}") };
    let (file, line) = match sources.get(&local_key) {
        Some((file, line)) => (Some(file), Some(line)),
        None => (None, None),
    };
    Some(ResourceNode {
        address,
        module: module_id,
        resource_type,
        name,
        index: change.get("index").cloned().filter(|v| !v.is_null()),
        mode,
        provider,
        provider_source,
        action: action.to_owned(),
        action_reason: change.get("action_reason").and_then(Value::as_str).map(str::to_owned),
        changed,
        changed_count,
        file,
        line,
    })
}

#[allow(clippy::too_many_arguments)]
fn collect_planned(
    module: &Value,
    prefix: &str,
    sources: &SourceIndex,
    modules: &mut BTreeMap<String, ModuleNode>,
    nodes: &mut Vec<ResourceNode>,
    provider_counts: &mut BTreeMap<(String, String), u32>,
    seen: &mut HashSet<String>,
) {
    let module_id = if prefix.is_empty() { "root" } else { prefix.trim_end_matches('.') };
    ensure_module(modules, module_id, None, 0);
    if let Some(resources) = module.get("resources").and_then(Value::as_array) {
        for resource in resources {
            let address = resource
                .get("address")
                .and_then(Value::as_str)
                .map(|a| if prefix.is_empty() { a.to_owned() } else { format!("{prefix}{a}") })
                .unwrap_or_default();
            if address.is_empty() || !seen.insert(address.clone()) {
                continue;
            }
            let resource_type = resource.get("type").and_then(Value::as_str).unwrap_or("").to_owned();
            let name = resource.get("name").and_then(Value::as_str).unwrap_or("").to_owned();
            let mode = resource.get("mode").and_then(Value::as_str).unwrap_or("managed").to_owned();
            let (provider, provider_source) =
                split_provider(resource.get("provider_name").and_then(Value::as_str).unwrap_or(""));
            let local_key =
                if mode == "data" { format!("data.{resource_type}.{name}") } else { format!("{resource_type}.{name}") };
            let (file, line) = match sources.get(&local_key) {
                Some((file, line)) => (Some(file), Some(line)),
                None => (None, None),
            };
            *provider_counts.entry((provider.clone(), provider_source.clone())).or_insert(0) += 1;
            nodes.push(ResourceNode {
                address,
                module: module_id.to_owned(),
                resource_type,
                name,
                index: resource.get("index").cloned().filter(|v| !v.is_null()),
                mode,
                provider,
                provider_source,
                action: "noop".into(),
                action_reason: None,
                changed: Vec::new(),
                changed_count: 0,
                file,
                line,
            });
        }
    }
    if let Some(children) = module.get("child_modules").and_then(Value::as_array) {
        for child in children {
            let address = child.get("address").and_then(Value::as_str).unwrap_or("");
            if !address.is_empty() {
                let child_prefix = format!("{address}.");
                ensure_module(modules, address, None, 0);
                collect_planned(child, &child_prefix, sources, modules, nodes, provider_counts, seen);
            }
        }
    }
}

fn classify(actions: &[String]) -> &'static str {
    let has = |a: &str| actions.iter().any(|x| x == a);
    if has("create") && has("delete") {
        "replace"
    } else if has("create") {
        "create"
    } else if has("delete") {
        "delete"
    } else if has("update") {
        "update"
    } else if has("read") {
        "read"
    } else {
        "noop"
    }
}

/// `registry.terraform.io/hashicorp/aws` → `("aws", "hashicorp/aws")`,
/// `terraform.io/builtin/terraform` → `("terraform", "builtin/terraform")`.
pub fn split_provider(full_name: &str) -> (String, String) {
    let without_host = match full_name.split_once('/') {
        Some((first, rest)) if first.contains('.') => rest,
        _ => full_name,
    };
    let source = without_host.trim_start_matches('/').to_owned();
    let last = source.rsplit('/').next().unwrap_or(source.as_str());
    let short = last.split('.').next().unwrap_or(last);
    if source.is_empty() { ("unknown".into(), String::new()) } else { (short.to_owned(), source) }
}

fn diff_changes(change: Option<&Value>) -> (Vec<AttrChange>, u32) {
    let Some(change) = change else { return (Vec::new(), 0) };
    let before = change.get("before");
    let after = change.get("after");
    let unknown = change.get("after_unknown");
    let before_sensitive = change.get("before_sensitive");
    let after_sensitive = change.get("after_sensitive");
    let before_obj = before.and_then(Value::as_object);
    let after_obj = after.and_then(Value::as_object);
    if before_obj.is_none() && after_obj.is_none() {
        return (Vec::new(), 0);
    }
    let mut keys: BTreeSet<&str> = BTreeSet::new();
    if let Some(b) = before_obj {
        keys.extend(b.keys().map(String::as_str));
    }
    if let Some(a) = after_obj {
        keys.extend(a.keys().map(String::as_str));
    }
    // Unknown attributes computed after apply (e.g. a create's `id` or an
    // unknown `input`) are named in `after_unknown` even when `after` omits them.
    if let Some(unknown) = unknown.and_then(Value::as_object) {
        keys.extend(unknown.keys().map(String::as_str));
    }
    let mut out = Vec::new();
    let mut count = 0u32;
    for key in keys {
        let b = before_obj.and_then(|b| b.get(key));
        let a = after_obj.and_then(|a| a.get(key));
        let after_unknown = unknown.and_then(|u| u.get(key)) == Some(&Value::Bool(true))
            || matches!(unknown.and_then(|u| u.get(key)), Some(Value::Object(o)) if !o.is_empty());
        if !after_unknown && b == a {
            continue;
        }
        if matches!(b, None | Some(Value::Null)) && matches!(a, None | Some(Value::Null)) && !after_unknown {
            continue;
        }
        count += 1;
        if out.len() >= MAX_ATTRS {
            continue;
        }
        let sensitive_before = is_sensitive(before_sensitive, key);
        let sensitive_after = is_sensitive(after_sensitive, key);
        let before_text = match (b, sensitive_before) {
            (None, _) | (Some(Value::Null), _) => None,
            (Some(_), true) => Some("(sensitive value)".to_owned()),
            (Some(v), false) => Some(preview(v)),
        };
        let after_text = if a.is_none() || matches!(a, Some(Value::Null)) {
            if after_unknown {
                None
            } else if sensitive_after {
                Some("(sensitive value)".to_owned())
            } else {
                None
            }
        } else if sensitive_after {
            Some("(sensitive value)".to_owned())
        } else {
            a.map(preview)
        };
        out.push(AttrChange {
            name: key.to_owned(),
            before: before_text,
            after: after_text,
            unknown: after_unknown && (a.is_none() || matches!(a, Some(Value::Null))),
        });
    }
    (out, count)
}

fn is_sensitive(marker: Option<&Value>, key: &str) -> bool {
    let Some(marker) = marker else { return false };
    match marker {
        Value::Bool(true) => true,
        Value::Object(map) => map.get(key).is_some_and(contains_true),
        _ => false,
    }
}

fn contains_true(v: &Value) -> bool {
    match v {
        Value::Bool(true) => true,
        Value::Bool(false) | Value::Null => false,
        Value::Object(map) => map.values().any(contains_true),
        Value::Array(items) => items.iter().any(contains_true),
        _ => false,
    }
}

fn preview(value: &Value) -> String {
    let text = match value {
        Value::String(s) => s.clone(),
        Value::Null => "null".to_owned(),
        other => serde_json::to_string(other).unwrap_or_default(),
    };
    truncate_chars(&text, MAX_VALUE_CHARS)
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Removes `[...]` instance keys: `aws_subnet.a["x"].id` → `aws_subnet.a.id`.
pub fn strip_indices(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for ch in text.chars() {
        if depth > 0 {
            if in_string {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
            } else if ch == '"' {
                in_string = true;
            } else if ch == ']' {
                depth -= 1;
            }
            continue;
        }
        if ch == '[' {
            depth += 1;
            continue;
        }
        out.push(ch);
    }
    out
}

#[derive(Default)]
struct ConfigInfo {
    /// Raw references per output, keyed by module id.
    outputs: HashMap<String, HashMap<String, Vec<String>>>,
    /// Resource occurrences whose references need resolving.
    resources: Vec<RefOccurrence>,
    /// Module calls: inputs passed from the parent and the module they enter.
    calls: Vec<CallInfo>,
    /// For each module: which local resource base references `var.<name>`.
    var_users: HashMap<String, HashMap<String, Vec<String>>>,
}

struct RefOccurrence {
    module_prefix: String,
    current_base: String,
    refs: Vec<String>,
}

struct CallInfo {
    parent_prefix: String,
    child_id: String,
    child_prefix: String,
    inputs: HashMap<String, Vec<String>>,
}

fn walk_config_module(
    module: &Value,
    module_id: &str,
    prefix: &str,
    depth: u32,
    modules: &mut BTreeMap<String, ModuleNode>,
    config: &mut ConfigInfo,
) {
    ensure_module(modules, module_id, None, depth);

    if let Some(outputs) = module.get("outputs").and_then(Value::as_object) {
        let entry = config.outputs.entry(module_id.to_owned()).or_default();
        for (name, output) in outputs {
            let mut refs = Vec::new();
            if let Some(expr) = output.get("expression") {
                collect_references(expr, &mut refs);
            }
            entry.insert(name.clone(), refs);
        }
    }

    if let Some(resources) = module.get("resources").and_then(Value::as_array) {
        for resource in resources {
            let rtype = resource.get("type").and_then(Value::as_str).unwrap_or("");
            let name = resource.get("name").and_then(Value::as_str).unwrap_or("");
            let mode = resource.get("mode").and_then(Value::as_str).unwrap_or("managed");
            if rtype.is_empty() || name.is_empty() {
                continue;
            }
            let local_base = if mode == "data" { format!("data.{rtype}.{name}") } else { format!("{rtype}.{name}") };
            let mut refs = Vec::new();
            if let Some(expressions) = resource.get("expressions") {
                collect_references(expressions, &mut refs);
            }
            if let Some(depends) = resource.get("depends_on").and_then(Value::as_array) {
                for dep in depends {
                    if let Some(dep) = dep.as_str() {
                        refs.push(dep.to_owned());
                    }
                }
            }
            for var in refs.iter().filter_map(|r| var_name(r)) {
                config
                    .var_users
                    .entry(module_id.to_owned())
                    .or_default()
                    .entry(var.to_owned())
                    .or_default()
                    .push(local_base.clone());
            }
            config.resources.push(RefOccurrence {
                module_prefix: prefix.to_owned(),
                current_base: format!("{prefix}{local_base}"),
                refs,
            });
        }
    }

    if let Some(calls) = module.get("module_calls").and_then(Value::as_object) {
        for (name, call) in calls {
            let child_id = format!("{prefix}module.{name}");
            let child_prefix = format!("{child_id}.");
            let source = call.get("source").and_then(Value::as_str).map(str::to_owned);
            ensure_module(modules, &child_id, source, depth + 1);
            let mut inputs = HashMap::new();
            if let Some(expressions) = call.get("expressions").and_then(Value::as_object) {
                for (input, expr) in expressions {
                    let mut refs = Vec::new();
                    collect_references(expr, &mut refs);
                    inputs.insert(input.clone(), refs);
                }
            }
            config.calls.push(CallInfo {
                parent_prefix: prefix.to_owned(),
                child_id: child_id.clone(),
                child_prefix: child_prefix.clone(),
                inputs,
            });
            if let Some(child) = call.get("module") {
                walk_config_module(child, &child_id, &child_prefix, depth + 1, modules, config);
            }
        }
    }
}

/// Walks an expression value and collects every string in a `references` array.
fn collect_references(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            if let Some(refs) = map.get("references").and_then(Value::as_array) {
                for r in refs {
                    if let Some(r) = r.as_str() {
                        out.push(r.to_owned());
                    }
                }
            }
            for (key, child) in map {
                // Literal values are not references; a user map may legitimately
                // contain a "references" key of its own.
                if key != "references" && key != "constant_value" {
                    collect_references(child, out);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_references(item, out);
            }
        }
        _ => {}
    }
}

fn var_name(reference: &str) -> Option<&str> {
    let rest = reference.strip_prefix("var.")?;
    let name = rest.split(['.', '[']).next()?;
    if name.is_empty() { None } else { Some(name) }
}

fn resolve_local_resource(prefix: &str, reference: &str) -> Option<String> {
    let cleaned = strip_indices(reference);
    let parts: Vec<&str> = cleaned.split('.').collect();
    if parts.is_empty() {
        return None;
    }
    let local = match parts[0] {
        "data" if parts.len() >= 3 => format!("data.{}.{}", parts[1], parts[2]),
        "data" => return None,
        "var" | "local" | "each" | "count" | "path" | "terraform" | "self" | "module" | "provider" => return None,
        _ if parts.len() >= 2 => format!("{}.{}", parts[0], parts[1]),
        _ => return None,
    };
    Some(format!("{prefix}{local}"))
}

/// Resolves a `module.a.module.b.output` style reference relative to the module
/// prefix it appears in: returns (child module id, output name).
fn split_module_reference(reference: &str) -> Option<(String, String)> {
    let cleaned = strip_indices(reference);
    let parts: Vec<&str> = cleaned.split('.').collect();
    if parts.first() != Some(&"module") {
        return None;
    }
    let mut i = 0;
    let mut path = String::new();
    loop {
        if parts.get(i) != Some(&"module") || i + 1 >= parts.len() {
            return None;
        }
        path.push_str(&format!("module.{}.", parts[i + 1]));
        i += 2;
        if parts.get(i) == Some(&"module") {
            continue;
        }
        let output = parts.get(i)?;
        return Some((path.trim_end_matches('.').to_owned(), (*output).to_owned()));
    }
}

fn resolve_edges(config: &ConfigInfo, by_base: &HashMap<String, Vec<String>>) -> Vec<Edge> {
    let mut edges: BTreeSet<(String, String)> = BTreeSet::new();
    let mut add = |from: &str, to: &str| {
        if from != to && edges.len() < MAX_EDGES {
            edges.insert((from.to_owned(), to.to_owned()));
        }
    };

    for occurrence in &config.resources {
        let Some(currents) = by_base.get(&occurrence.current_base) else { continue };
        for reference in &occurrence.refs {
            if reference.starts_with("var.")
                || reference.starts_with("local.")
                || reference.starts_with("each.")
                || reference.starts_with("count.")
                || reference.starts_with("path.")
                || reference.starts_with("terraform.")
                || reference.starts_with("self")
            {
                continue;
            }
            if let Some((relative_module, output)) = split_module_reference(reference) {
                let child_id = format!("{}{}", occurrence.module_prefix, relative_module);
                let child_prefix = format!("{child_id}.");
                let refs =
                    config.outputs.get(&child_id).and_then(|outputs| outputs.get(&output)).cloned().unwrap_or_default();
                for child_ref in refs {
                    if let Some(target_base) = resolve_local_resource(&child_prefix, &child_ref) {
                        for target in by_base.get(&target_base).into_iter().flatten() {
                            for current in currents {
                                add(target, current);
                            }
                        }
                    }
                }
                continue;
            }
            let Some(target_base) = resolve_local_resource(&occurrence.module_prefix, reference) else { continue };
            let Some(targets) = by_base.get(&target_base) else { continue };
            for target in targets {
                for current in currents {
                    add(target, current);
                }
            }
        }
    }

    // Inputs passed into a module: external resources referenced by the call's
    // expressions become dependencies of the child resources reading that variable.
    for call in &config.calls {
        let Some(users) = config.var_users.get(&call.child_id) else { continue };
        for (input, refs) in &call.inputs {
            let Some(local_bases) = users.get(input) else { continue };
            for reference in refs {
                if reference.starts_with("var.")
                    || reference.starts_with("local.")
                    || reference.starts_with("each.")
                    || reference.starts_with("count.")
                {
                    continue;
                }
                let (parent_prefix, raw) = if let Some((relative_module, output)) = split_module_reference(reference) {
                    let child_id = format!("{}{}", call.parent_prefix, relative_module);
                    let child_prefix = format!("{child_id}.");
                    let refs = config
                        .outputs
                        .get(&child_id)
                        .and_then(|outputs| outputs.get(&output))
                        .cloned()
                        .unwrap_or_default();
                    for child_ref in refs {
                        if let Some(target_base) = resolve_local_resource(&child_prefix, &child_ref) {
                            for target in by_base.get(&target_base).into_iter().flatten() {
                                for local in local_bases {
                                    if let Some(users) = by_base.get(&format!("{}{local}", call.child_prefix)) {
                                        for user in users {
                                            add(target, user);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    continue;
                } else {
                    (&call.parent_prefix, reference.as_str())
                };
                let Some(target_base) = resolve_local_resource(parent_prefix, raw) else { continue };
                for target in by_base.get(&target_base).into_iter().flatten() {
                    for local in local_bases {
                        for user in by_base.get(&format!("{}{local}", call.child_prefix)).into_iter().flatten() {
                            add(target, user);
                        }
                    }
                }
            }
        }
    }

    edges.into_iter().map(|(from, to)| Edge { from, to }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_plan() -> Value {
        json!({
            "format_version": "1.2",
            "terraform_version": "1.9.8",
            "resource_changes": [
                {
                    "address": "terraform_data.network",
                    "mode": "managed", "type": "terraform_data", "name": "network",
                    "provider_name": "terraform.io/builtin/terraform",
                    "change": {
                        "actions": ["create"],
                        "before": null,
                        "after": {"input": {"cidr": "10.0.0.0/16"}, "id": null},
                        "after_unknown": {"id": true, "output": true}
                    }
                },
                {
                    "address": "terraform_data.subnet",
                    "mode": "managed", "type": "terraform_data", "name": "subnet",
                    "provider_name": "terraform.io/builtin/terraform",
                    "change": {
                        "actions": ["create"],
                        "before": null,
                        "after": {"input": {"cidr": "10.0.1.0/24"}},
                        "after_unknown": {"input": {"vpc_id": true}}
                    }
                },
                {
                    "address": "aws_instance.web",
                    "mode": "managed", "type": "aws_instance", "name": "web",
                    "index": 0,
                    "provider_name": "registry.terraform.io/hashicorp/aws",
                    "action_reason": "replace_because_tainted",
                    "change": {
                        "actions": ["delete", "create"],
                        "before": {"ami": "ami-1", "password": "old-secret", "tags": {"a": "1"}},
                        "after": {"ami": "ami-2", "password": "new-secret", "tags": {"a": "1"}},
                        "after_unknown": {},
                        "before_sensitive": {"password": true},
                        "after_sensitive": {"password": true}
                    }
                },
                {
                    "address": "aws_s3_bucket.logs",
                    "mode": "managed", "type": "aws_s3_bucket", "name": "logs",
                    "provider_name": "registry.terraform.io/hashicorp/aws",
                    "change": {
                        "actions": ["no-op"],
                        "before": {"bucket": "logs"}, "after": {"bucket": "logs"},
                        "after_unknown": {}
                    }
                },
                {
                    "address": "aws_s3_bucket.old",
                    "mode": "managed", "type": "aws_s3_bucket", "name": "old",
                    "provider_name": "registry.terraform.io/hashicorp/aws",
                    "change": {"actions": ["delete"], "before": {"bucket": "old"}, "after": null, "after_unknown": {}}
                },
                {
                    "address": "data.aws_ami.ubuntu",
                    "mode": "data", "type": "aws_ami", "name": "ubuntu",
                    "provider_name": "registry.terraform.io/hashicorp/aws",
                    "change": {"actions": ["read"], "before": null, "after": {"id": "ami-9"}, "after_unknown": {}}
                },
                {
                    "address": "module.sub.terraform_data.item",
                    "module_address": "module.sub",
                    "mode": "managed", "type": "terraform_data", "name": "item",
                    "provider_name": "terraform.io/builtin/terraform",
                    "change": {"actions": ["create"], "before": null, "after": {"input": "x"}, "after_unknown": {"id": true}}
                },
                {
                    "address": "module.sub.terraform_data.nested",
                    "module_address": "module.sub",
                    "mode": "managed", "type": "terraform_data", "name": "nested",
                    "provider_name": "terraform.io/builtin/terraform",
                    "change": {"actions": ["create"], "before": null, "after": {"input": "y"}, "after_unknown": {"id": true}}
                },
                {
                    "address": "terraform_data.consumer",
                    "mode": "managed", "type": "terraform_data", "name": "consumer",
                    "provider_name": "terraform.io/builtin/terraform",
                    "change": {"actions": ["create"], "before": null, "after": {"input": "z"}, "after_unknown": {"id": true}}
                }
            ],
            "configuration": {
                "root_module": {
                    "resources": [
                        {
                            "address": "terraform_data.network", "mode": "managed", "type": "terraform_data", "name": "network",
                            "expressions": {"input": {"constant_value": {"cidr": "10.0.0.0/16"}}}
                        },
                        {
                            "address": "terraform_data.subnet", "mode": "managed", "type": "terraform_data", "name": "subnet",
                            "expressions": {"input": {"references": ["terraform_data.network.id", "terraform_data.network"]}}
                        },
                        {
                            "address": "terraform_data.consumer", "mode": "managed", "type": "terraform_data", "name": "consumer",
                            "expressions": {"input": {"references": ["module.sub.id", "module.sub"]}}
                        }
                    ],
                    "module_calls": {
                        "sub": {
                            "source": "./modules/sub",
                            "expressions": {"name": {"references": ["terraform_data.subnet.id"]}},
                            "module": {
                                "resources": [
                                    {
                                        "address": "terraform_data.item", "mode": "managed", "type": "terraform_data", "name": "item",
                                        "expressions": {"input": {"references": ["var.name"]}}
                                    },
                                    {
                                        "address": "terraform_data.nested", "mode": "managed", "type": "terraform_data", "name": "nested",
                                        "expressions": {"input": {"references": ["terraform_data.item.id"]}}
                                    }
                                ],
                                "outputs": {"id": {"expression": {"references": ["terraform_data.nested.id"]}}}
                            }
                        }
                    }
                }
            }
        })
    }

    #[test]
    fn summarizes_actions_and_modules() {
        let mut sources = SourceIndex::default();
        sources.insert("terraform_data.subnet", "main.tf", 10);
        let model = build(&sample_plan(), &sources, ".openidea.tfplan", 1000);
        assert_eq!(model.summary.create, 5);
        assert_eq!(model.summary.replace, 1);
        assert_eq!(model.summary.delete, 1);
        assert_eq!(model.summary.read, 1);
        assert_eq!(model.summary.noop, 1);
        assert!(model.has_changes);
        assert_eq!(model.nodes.len(), 9);
        assert_eq!(model.providers.len(), 2);
        let aws = model.providers.iter().find(|p| p.name == "aws").unwrap();
        assert_eq!(aws.source, "hashicorp/aws");
        assert_eq!(aws.resources, 4);
        let modules: Vec<&str> = model.modules.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(modules, ["root", "module.sub"]);
        let subnet = model.nodes.iter().find(|n| n.name == "subnet").unwrap();
        assert_eq!(subnet.file.as_deref(), Some("main.tf"));
        assert_eq!(subnet.line, Some(10));
        assert_eq!(subnet.action, "create");
        let web = model.nodes.iter().find(|n| n.name == "web").unwrap();
        assert_eq!(web.action, "replace");
        assert_eq!(web.action_reason.as_deref(), Some("replace_because_tainted"));
        assert_eq!(web.index, Some(json!(0)));
        assert_eq!(web.changed_count, 2);
        let password = web.changed.iter().find(|c| c.name == "password").unwrap();
        assert_eq!(password.before.as_deref(), Some("(sensitive value)"));
        assert_eq!(password.after.as_deref(), Some("(sensitive value)"));
        let ami = web.changed.iter().find(|c| c.name == "ami").unwrap();
        assert_eq!(ami.before.as_deref(), Some("ami-1"));
        assert_eq!(ami.after.as_deref(), Some("ami-2"));
    }

    #[test]
    fn resolves_resource_module_and_variable_edges() {
        let model = build(&sample_plan(), &SourceIndex::default(), ".openidea.tfplan", 1);
        let has = |from: &str, to: &str| model.edges.iter().any(|e| e.from == from && e.to == to);
        assert!(has("terraform_data.network", "terraform_data.subnet"));
        // module input: root resource -> child resource reading var.name
        assert!(has("terraform_data.subnet", "module.sub.terraform_data.item"));
        // child resource reference
        assert!(has("module.sub.terraform_data.item", "module.sub.terraform_data.nested"));
        // module output: child resource -> root consumer
        assert!(has("module.sub.terraform_data.nested", "terraform_data.consumer"));
        // no self edges or duplicate edges
        let mut set = HashSet::new();
        for e in &model.edges {
            assert_ne!(e.from, e.to);
            assert!(set.insert((e.from.clone(), e.to.clone())));
        }
    }

    #[test]
    fn masks_nested_sensitive_values_and_unknowns() {
        let plan = json!({
            "resource_changes": [{
                "address": "x.y.z", "mode": "managed", "type": "x", "name": "y",
                "provider_name": "registry.terraform.io/acme/x",
                "change": {
                    "actions": ["update"],
                    "before": {"secret": {"token": "old"}, "known": 1},
                    "after": {"secret": {"token": "new"}, "computed": null},
                    "after_unknown": {"computed": true},
                    "before_sensitive": {"secret": {"token": true}},
                    "after_sensitive": {"secret": {"token": true}}
                }
            }]
        });
        let model = build(&plan, &SourceIndex::default(), "plan", 0);
        let node = &model.nodes[0];
        let secret = node.changed.iter().find(|c| c.name == "secret").unwrap();
        assert_eq!(secret.before.as_deref(), Some("(sensitive value)"));
        assert_eq!(secret.after.as_deref(), Some("(sensitive value)"));
        let computed = node.changed.iter().find(|c| c.name == "computed").unwrap();
        assert!(computed.unknown);
        assert_eq!(computed.after, None);
        let known = node.changed.iter().find(|c| c.name == "known").unwrap();
        assert_eq!(known.before.as_deref(), Some("1"));
        assert_eq!(known.after, None);
    }

    #[test]
    fn strips_indices_including_strings() {
        assert_eq!(strip_indices("aws_subnet.a[\"x.y\"].id"), "aws_subnet.a.id");
        assert_eq!(strip_indices("module.m[\"a\"].aws_vpc.v[0].id"), "module.m.aws_vpc.v.id");
        assert_eq!(strip_indices("plain.address"), "plain.address");
    }

    #[test]
    fn handles_plan_without_configuration() {
        let plan = json!({
            "resource_changes": [{
                "address": "null_resource.a", "mode": "managed", "type": "null_resource", "name": "a",
                "provider_name": "registry.terraform.io/hashicorp/null",
                "change": {"actions": ["create"], "before": null, "after": {"triggers": null}, "after_unknown": {"id": true}}
            }]
        });
        let model = build(&plan, &SourceIndex::default(), ".openidea.tfplan", 5);
        assert_eq!(model.nodes.len(), 1);
        assert!(model.edges.is_empty());
        assert_eq!(model.modules.len(), 1);
        assert_eq!(model.nodes[0].action, "create");
    }

    #[test]
    fn parses_a_real_terraform_plan_fixture() {
        let plan: Value = serde_json::from_str(include_str!("../tests/fixtures/terraform-data-plan.json")).unwrap();
        let model = build(&plan, &SourceIndex::default(), ".openidea.tfplan", 1700000000);
        assert_eq!(model.terraform_version.as_deref(), Some("1.9.8"));
        assert_eq!(model.format_version.as_deref(), Some("1.2"));
        assert_eq!(model.nodes.len(), 6);
        assert_eq!(model.summary.create, 6);
        assert!(model.has_changes);
        assert_eq!(model.modules.len(), 2);
        assert_eq!(model.modules[0].id, "root");
        assert_eq!(model.modules[1].id, "module.sub");
        assert_eq!(model.modules[1].source.as_deref(), Some("./modules/sub"));
        let addresses: HashSet<&str> = model.nodes.iter().map(|n| n.address.as_str()).collect();
        assert!(addresses.contains("module.sub.terraform_data.nested"));
        let has = |from: &str, to: &str| model.edges.iter().any(|e| e.from == from && e.to == to);
        assert!(has("terraform_data.subnet", "terraform_data.web"));
        assert!(has("terraform_data.subnet", "module.sub.terraform_data.item"));
        assert!(has("terraform_data.network", "terraform_data.web"));
        assert!(has("module.sub.terraform_data.nested", "terraform_data.consumer"));
        let consumer = model.nodes.iter().find(|n| n.address == "terraform_data.consumer").unwrap();
        assert!(consumer.changed_count > 0);
        let input = consumer.changed.iter().find(|c| c.name == "input").unwrap();
        assert!(input.unknown);
        assert_eq!(input.after, None);
    }

    #[test]
    fn truncates_very_large_plans() {
        let changes: Vec<Value> = (0..(MAX_NODES + 5))
            .map(|i| {
                json!({
                    "address": format!("null_resource.r{i}"), "mode": "managed",
                    "type": "null_resource", "name": format!("r{i}"),
                    "provider_name": "registry.terraform.io/hashicorp/null",
                    "change": {"actions": ["no-op"], "before": {}, "after": {}, "after_unknown": {}}
                })
            })
            .collect();
        let plan = json!({"resource_changes": changes});
        let model = build(&plan, &SourceIndex::default(), "plan", 0);
        assert_eq!(model.nodes.len(), MAX_NODES);
        assert_eq!(model.truncated, 5);
        assert_eq!(model.summary.noop as usize, MAX_NODES + 5);
    }
}
