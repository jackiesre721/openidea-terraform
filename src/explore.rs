//! Static inspection of Terraform configuration files: the module/provider
//! explorer and the source index used to link graph resources to their `.tf`
//! declaration.
//!
//! This is a deliberately small HCL reader, not a parser: it tokenizes enough of
//! the language (comments, heredocs, strings, blocks and string attributes) to
//! find top-level `module`, `provider`, `terraform { required_providers { … } }`
//! blocks and `resource`/`data` declarations without needing `terraform init`.

use crate::plan::SourceIndex;

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    Str(String),
    Open,
    Close,
    Eq,
}

#[derive(Clone, Debug)]
struct Token {
    tok: Tok,
    /// Zero-based line.
    line: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleRef {
    pub name: String,
    pub source: String,
    pub version: Option<String>,
    /// `local`, `registry`, `git` or `other`.
    pub kind: String,
    /// Project-relative `.tf` file of a local module to open.
    pub open: Option<String>,
    pub url: Option<String>,
    /// Project-relative file the call is declared in.
    pub file: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderRef {
    pub name: String,
    pub source: String,
    pub version: Option<String>,
    /// Version recorded in `.terraform.lock.hcl` after `terraform init`.
    pub installed_version: Option<String>,
    pub url: Option<String>,
    /// Project-relative file the provider is declared in.
    pub file: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Explorer {
    pub modules: Vec<ModuleRef>,
    pub providers: Vec<ProviderRef>,
}

/// Parses all configuration files (project-relative path, text) into the
/// explorer model. The result is sorted by name and declaration file.
pub fn parse_files(files: &[(String, String)]) -> Explorer {
    let paths: Vec<String> = files.iter().map(|(p, _)| normalize_path(p)).collect();
    let mut modules: Vec<ModuleRef> = Vec::new();
    let mut providers: Vec<ProviderRef> = Vec::new();

    for (rel, text) in files {
        let parsed = parse_tokens(&tokenize(text));
        for raw in parsed.modules {
            let source = raw.source.unwrap_or_default();
            let (kind, open, url) = classify_module(&source, rel, &paths);
            modules.push(ModuleRef {
                name: raw.name,
                source,
                version: raw.version,
                kind,
                open,
                url,
                file: rel.clone(),
            });
        }
        for raw in parsed.provider_blocks {
            // A `provider "aws" {}` block: fill in defaults unless `required_providers`
            // already declared it (that entry carries the version and source).
            if !providers.iter().any(|p| p.name == raw.name) {
                let source = format!("hashicorp/{}", raw.name);
                providers.push(ProviderRef {
                    url: provider_url(&source),
                    name: raw.name,
                    source,
                    version: None,
                    installed_version: None,
                    file: rel.clone(),
                });
            }
        }
        for raw in parsed.required {
            let explicit_source = raw.source.is_some();
            let source = raw.source.unwrap_or_else(|| format!("hashicorp/{}", raw.name));
            if let Some(existing) = providers.iter_mut().find(|p| p.name == raw.name) {
                if explicit_source || existing.source == format!("hashicorp/{}", raw.name) {
                    existing.source = source;
                    existing.url = provider_url(&existing.source);
                }
                if raw.version.is_some() {
                    existing.version = raw.version;
                }
                if existing.file.is_empty() {
                    existing.file = rel.clone();
                }
            } else {
                providers.push(ProviderRef {
                    url: provider_url(&source),
                    name: raw.name,
                    source,
                    version: raw.version,
                    installed_version: None,
                    file: rel.clone(),
                });
            }
        }
    }

    modules.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.file.cmp(&b.file)));
    modules.dedup_by(|a, b| a.name == b.name && a.source == b.source && a.file == b.file);
    providers.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.source.cmp(&b.source)));
    providers.dedup_by(|a, b| a.name == b.name && a.source == b.source);
    Explorer { modules, providers }
}

/// Installed provider versions from `.terraform.lock.hcl` files, keyed by
/// lower-case source address (`hashicorp/aws`).
pub fn parse_lock_files(texts: &[String]) -> std::collections::HashMap<String, String> {
    let mut installed = std::collections::HashMap::new();
    for text in texts {
        let lines: Vec<&str> = text.lines().collect();
        let mut index = 0;
        while index < lines.len() {
            let line = lines[index].trim();
            if let Some(address) = line.strip_prefix("provider \"").and_then(|rest| rest.split('"').next()) {
                // `registry.terraform.io/hashicorp/aws` -> `hashicorp/aws`
                let source = address
                    .split_once('/')
                    .filter(|(host, _)| host.contains('.'))
                    .map_or(address, |(_, rest)| rest)
                    .to_ascii_lowercase();
                let mut version = None;
                let mut cursor = index + 1;
                while cursor < lines.len() {
                    let inner = lines[cursor].trim();
                    if inner.starts_with('}') {
                        break;
                    }
                    if version.is_none()
                        && let Some(rest) = inner.strip_prefix("version")
                        && let Some((_, value)) = rest.split_once('=')
                    {
                        let value = value.trim().trim_matches('"');
                        if !value.is_empty() {
                            version = Some(value.to_owned());
                        }
                    }
                    cursor += 1;
                }
                if let Some(version) = version {
                    installed.entry(source).or_insert(version);
                }
                index = cursor;
            }
            index += 1;
        }
    }
    installed
}

/// Locations of `resource "type" "name"` and `data "type" "name"` blocks.
pub fn source_index(files: &[(String, String)]) -> SourceIndex {
    let mut index = SourceIndex::default();
    for (rel, text) in files {
        let tokens = tokenize(text);
        let mut i = 0;
        while i + 2 < tokens.len() {
            let word = match &tokens[i].tok {
                Tok::Ident(w) if w == "resource" || w == "data" => w.clone(),
                _ => {
                    i += 1;
                    continue;
                }
            };
            if let (Tok::Str(rtype), Tok::Str(name)) = (&tokens[i + 1].tok, &tokens[i + 2].tok) {
                let key = if word == "data" { format!("data.{rtype}.{name}") } else { format!("{rtype}.{name}") };
                index.insert(&key, rel, tokens[i].line);
                i += 3;
            } else {
                i += 1;
            }
        }
    }
    index
}

// ---------------------------------------------------------------- module kinds

fn classify_module(source: &str, file: &str, files: &[String]) -> (String, Option<String>, Option<String>) {
    if source.is_empty() {
        return ("other".into(), None, None);
    }
    if source.starts_with("./") || source.starts_with("../") {
        let base = dir_of(file);
        let open = join_normal(base, source).and_then(|dir| module_file(files, &dir));
        return ("local".into(), open, None);
    }
    if is_git_source(source) {
        return ("git".into(), None, git_url(source));
    }
    let base = source.split("//").next().unwrap_or(source);
    let segments: Vec<&str> = base.split('/').filter(|s| !s.is_empty()).collect();
    if segments.len() == 3 && !segments[0].contains('.') {
        return ("registry".into(), None, Some(format!("https://registry.terraform.io/modules/{base}/latest")));
    }
    ("other".into(), None, None)
}

fn is_git_source(source: &str) -> bool {
    source.starts_with("git::")
        || source.starts_with("git@")
        || source.starts_with("github.com/")
        || source.starts_with("http://")
        || source.starts_with("https://")
        || source.starts_with("ssh://")
        || source.ends_with(".git")
}

fn git_url(source: &str) -> Option<String> {
    let s = source.strip_prefix("git::").unwrap_or(source);
    if let Some(rest) = s.strip_prefix("git@github.com:") {
        return Some(format!("https://github.com/{}", clean_repo(rest)));
    }
    if let Some(rest) = s.strip_prefix("github.com/") {
        return Some(format!("https://github.com/{}", clean_repo(rest)));
    }
    for scheme in ["https://", "http://", "ssh://"] {
        if let Some(rest) = s.strip_prefix(scheme) {
            let rest = rest.strip_prefix("git@").unwrap_or(rest);
            return Some(format!("https://{}", clean_repo(rest)));
        }
    }
    None
}

fn clean_repo(rest: &str) -> String {
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let rest = rest.split("//").next().unwrap_or(rest);
    rest.trim_end_matches(".git").trim_end_matches('/').to_owned()
}

fn provider_url(source: &str) -> Option<String> {
    let trimmed = source.trim_start_matches("registry.terraform.io/");
    let parts: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
    match parts.as_slice() {
        [ns, name] => Some(format!("https://registry.terraform.io/providers/{ns}/{name}/latest/docs")),
        [host, ns, name] if host.contains('.') => Some(format!("https://{host}/providers/{ns}/{name}")),
        _ => None,
    }
}

fn dir_of(file: &str) -> &str {
    file.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// Joins `source` onto `base` (both project-relative, slash-separated) without
/// leaving the project. `None` when the result would escape the project root.
pub fn join_normal(base: &str, source: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in base.split('/').chain(source.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

fn module_file(files: &[String], dir: &str) -> Option<String> {
    let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
    let main = format!("{prefix}main.tf");
    if files.iter().any(|f| f == &main) {
        return Some(main);
    }
    let mut candidates: Vec<&String> = files
        .iter()
        .filter(|f| {
            f.starts_with(&prefix) && !f[prefix.len()..].contains('/') && (f.ends_with(".tf") || f.ends_with(".tofu"))
        })
        .collect();
    candidates.sort();
    candidates.first().map(|f| (*f).clone())
}

fn normalize_path(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches("./").to_owned()
}

// ---------------------------------------------------------------- tokenizer

fn tokenize(text: &str) -> Vec<Token> {
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    let mut out = Vec::new();
    let mut line = 0u32;
    let mut i = 0usize;
    while i < len {
        let c = chars[i];
        if c == '\n' {
            line += 1;
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '#' {
            while i < len && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < len && chars[i + 1] == '/' {
            while i < len && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < len && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < len && !(chars[i] == '*' && chars[i + 1] == '/') {
                if chars[i] == '\n' {
                    line += 1;
                }
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        if c == '<'
            && i + 1 < len
            && chars[i + 1] == '<'
            && let Some(next) = skip_heredoc(&chars, i, &mut line)
        {
            i = next;
            continue;
        }
        if c == '"' {
            let mut s = String::new();
            i += 1;
            while i < len {
                let ch = chars[i];
                if ch == '\\' {
                    if i + 1 < len {
                        match chars[i + 1] {
                            'n' => s.push('\n'),
                            't' => s.push('\t'),
                            'r' => s.push('\r'),
                            '"' => s.push('"'),
                            '\\' => s.push('\\'),
                            other => s.push(other),
                        }
                        i += 2;
                    } else {
                        i += 1;
                    }
                    continue;
                }
                if ch == '"' {
                    i += 1;
                    break;
                }
                if ch == '\n' {
                    line += 1;
                }
                s.push(ch);
                i += 1;
            }
            out.push(Token { tok: Tok::Str(s), line });
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < len && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '-') {
                i += 1;
            }
            out.push(Token { tok: Tok::Ident(chars[start..i].iter().collect()), line });
            continue;
        }
        match c {
            '{' => out.push(Token { tok: Tok::Open, line }),
            '}' => out.push(Token { tok: Tok::Close, line }),
            '=' => out.push(Token { tok: Tok::Eq, line }),
            _ => {}
        }
        i += 1;
    }
    out
}

/// Skips a `<<MARKER` / `<<-MARKER` heredoc whose body starts on the next line.
/// Returns the index of the terminator line's newline, or `None` if this was
/// not a heredoc.
fn skip_heredoc(chars: &[char], start: usize, line: &mut u32) -> Option<usize> {
    let len = chars.len();
    let mut j = start + 2;
    if j < len && chars[j] == '-' {
        j += 1;
    }
    while j < len && (chars[j] == ' ' || chars[j] == '\t') {
        j += 1;
    }
    let marker_start = j;
    while j < len && (chars[j].is_alphanumeric() || chars[j] == '_') {
        j += 1;
    }
    if j == marker_start {
        return None;
    }
    if j < len && chars[j] != '\n' && chars[j] != '\r' && !chars[j].is_whitespace() {
        return None;
    }
    let marker: String = chars[marker_start..j].iter().collect();
    // Move past the rest of the opener line.
    let mut i = j;
    while i < len && chars[i] != '\n' {
        i += 1;
    }
    while i < len {
        if chars[i] == '\n' {
            *line += 1;
            i += 1;
        }
        let line_start = i;
        let mut line_end = i;
        while line_end < len && chars[line_end] != '\n' {
            line_end += 1;
        }
        let text: String = chars[line_start..line_end].iter().collect();
        let trimmed = text.trim();
        if trimmed == marker {
            return Some(line_end);
        }
        i = line_end;
        if i >= len {
            return Some(len);
        }
    }
    Some(len)
}

// ---------------------------------------------------------------- block parser

#[derive(Default)]
struct RawModule {
    name: String,
    source: Option<String>,
    version: Option<String>,
}

struct RawRequired {
    name: String,
    source: Option<String>,
    version: Option<String>,
}

struct RawProvider {
    name: String,
}

struct RawVariable {
    name: String,
    description: Option<String>,
}

struct RawOutput {
    name: String,
    description: Option<String>,
}

#[derive(Default)]
struct ParsedFile {
    modules: Vec<RawModule>,
    provider_blocks: Vec<RawProvider>,
    required: Vec<RawRequired>,
    variables: Vec<RawVariable>,
    outputs: Vec<RawOutput>,
    resources: u32,
    data_sources: u32,
}

enum Frame {
    Module { name: String, source: Option<String>, version: Option<String> },
    Provider { name: String },
    Variable { name: String, description: Option<String> },
    Output { name: String, description: Option<String> },
    Resource,
    DataSource,
    Terraform,
    RequiredProviders,
    ReqProvider { name: String, source: Option<String>, version: Option<String> },
    Other,
}

fn parse_tokens(tokens: &[Token]) -> ParsedFile {
    let mut out = ParsedFile::default();
    let mut stack: Vec<Frame> = Vec::new();
    let mut i = 0usize;
    while i < tokens.len() {
        match &tokens[i].tok {
            Tok::Close => {
                if let Some(frame) = stack.pop() {
                    finish_frame(frame, &mut out);
                }
                i += 1;
            }
            Tok::Open => {
                stack.push(Frame::Other);
                i += 1;
            }
            Tok::Eq | Tok::Str(_) => i += 1,
            Tok::Ident(word) => {
                let word = word.clone();
                // Block header: Ident Str* {
                let mut j = i + 1;
                let mut labels: Vec<String> = Vec::new();
                while let Some(Token { tok: Tok::Str(s), .. }) = tokens.get(j) {
                    labels.push(s.clone());
                    j += 1;
                }
                if matches!(tokens.get(j).map(|t| &t.tok), Some(Tok::Open)) {
                    let at_root = stack.is_empty();
                    let in_terraform = matches!(stack.last(), Some(Frame::Terraform));
                    let frame = match (at_root, in_terraform, word.as_str(), labels.as_slice()) {
                        (true, _, "module", [name]) => {
                            Frame::Module { name: name.clone(), source: None, version: None }
                        }
                        (true, _, "provider", [name]) => Frame::Provider { name: name.clone() },
                        (true, _, "variable", [name]) => Frame::Variable { name: name.clone(), description: None },
                        (true, _, "output", [name]) => Frame::Output { name: name.clone(), description: None },
                        (true, _, "resource", [_, _]) => Frame::Resource,
                        (true, _, "data", [_, _]) => Frame::DataSource,
                        (true, _, "terraform", []) => Frame::Terraform,
                        (_, true, "required_providers", []) => Frame::RequiredProviders,
                        _ => Frame::Other,
                    };
                    stack.push(frame);
                    i = j + 1;
                    continue;
                }
                // Attribute assignment: Ident = Str | { …
                if matches!(tokens.get(j).map(|t| &t.tok), Some(Tok::Eq)) {
                    let value = match tokens.get(j + 1).map(|t| &t.tok) {
                        Some(Tok::Str(s)) => Some(s.clone()),
                        _ => None,
                    };
                    let opens_brace = matches!(tokens.get(j + 1).map(|t| &t.tok), Some(Tok::Open));
                    match stack.last_mut() {
                        Some(Frame::Module { source, version, .. } | Frame::ReqProvider { source, version, .. }) => {
                            record_attribute(&word, value, source, version)
                        }
                        Some(Frame::Variable { description, .. } | Frame::Output { description, .. }) => {
                            if word == "description"
                                && let Some(value) = value
                            {
                                *description = Some(value);
                            }
                        }
                        Some(Frame::RequiredProviders) if opens_brace => {
                            stack.push(Frame::ReqProvider { name: word, source: None, version: None });
                            i = j + 2;
                            continue;
                        }
                        _ => {}
                    }
                    i = j + 1;
                    continue;
                }
                i += 1;
            }
        }
    }
    while let Some(frame) = stack.pop() {
        finish_frame(frame, &mut out);
    }
    out
}

fn record_attribute(word: &str, value: Option<String>, source: &mut Option<String>, version: &mut Option<String>) {
    match (word, value) {
        ("source", Some(value)) => *source = Some(value),
        ("version", Some(value)) => *version = Some(value),
        _ => {}
    }
}

fn finish_frame(frame: Frame, out: &mut ParsedFile) {
    match frame {
        Frame::Module { name, source, version } => {
            out.modules.push(RawModule { name, source, version });
        }
        Frame::Provider { name } => out.provider_blocks.push(RawProvider { name }),
        Frame::ReqProvider { name, source, version } => {
            out.required.push(RawRequired { name, source, version });
        }
        Frame::Variable { name, description } => out.variables.push(RawVariable { name, description }),
        Frame::Output { name, description } => out.outputs.push(RawOutput { name, description }),
        Frame::Resource => out.resources += 1,
        Frame::DataSource => out.data_sources += 1,
        Frame::Terraform | Frame::RequiredProviders | Frame::Other => {}
    }
}

/// Declared variables, outputs and resource counts of a module's files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModuleSummary {
    pub variables: Vec<(String, Option<String>)>,
    pub outputs: Vec<(String, Option<String>)>,
    pub resources: u32,
    pub data_sources: u32,
}

impl ModuleSummary {
    pub fn from_files(files: &[(String, String)]) -> Self {
        let mut summary = ModuleSummary::default();
        for (_, text) in files {
            let parsed = parse_tokens(&tokenize(text));
            summary.variables.extend(parsed.variables.into_iter().map(|v| (v.name, v.description)));
            summary.outputs.extend(parsed.outputs.into_iter().map(|o| (o.name, o.description)));
            summary.resources += parsed.resources;
            summary.data_sources += parsed.data_sources;
        }
        summary.variables.sort_by(|a, b| a.0.cmp(&b.0));
        summary.variables.dedup_by(|a, b| a.0 == b.0);
        summary.outputs.sort_by(|a, b| a.0.cmp(&b.0));
        summary.outputs.dedup_by(|a, b| a.0 == b.0);
        summary
    }
}

/// A `module "name" { source = "..." }` call with byte ranges of the label
/// and source string contents (without quotes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleSource {
    pub label: Option<(usize, usize)>,
    pub source: (usize, usize),
    pub value: String,
}

/// Finds module blocks and their `source` string attributes, keeping byte
/// offsets so the editor can link them. Comments, heredocs and nested blocks
/// are skipped; only direct attributes of a module block match.
pub fn module_sources(text: &str) -> Vec<ModuleSource> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut depth = 0i32;
    // (brace depth of the module block, label span)
    let mut modules: Vec<(i32, Option<(usize, usize)>)> = Vec::new();

    while i < len {
        let byte = bytes[i];
        if byte == b'#' || (byte == b'/' && i + 1 < len && bytes[i + 1] == b'/') {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if byte == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        if byte == b'"' {
            i = scan_quoted(bytes, i).map_or(i + 1, |(_, _, after)| after);
            continue;
        }
        if byte == b'<' && i + 1 < len && bytes[i + 1] == b'<' {
            i = skip_module_heredoc(text, i).unwrap_or(i + 1);
            continue;
        }
        if byte == b'{' {
            depth += 1;
            i += 1;
            continue;
        }
        if byte == b'}' {
            if modules.last().is_some_and(|(d, _)| *d == depth) {
                modules.pop();
            }
            depth -= 1;
            i += 1;
            continue;
        }
        if byte.is_ascii_alphabetic() || byte == b'_' {
            let start = i;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'-') {
                i += 1;
            }
            let word = &text[start..i];
            if word == "module" && modules.is_empty() {
                let j = skip_ws_comments(bytes, i);
                if j < len
                    && bytes[j] == b'"'
                    && let Some((ls, le, after)) = scan_quoted(bytes, j)
                {
                    let k = skip_ws_comments(bytes, after);
                    if k < len && bytes[k] == b'{' {
                        depth += 1;
                        modules.push((depth, Some((ls, le))));
                        i = k + 1;
                    }
                }
            } else if word == "source"
                && let Some((_, label)) = modules.last().copied()
                && modules.last().is_some_and(|(d, _)| *d == depth)
            {
                let j = skip_ws_comments(bytes, i);
                if j < len && bytes[j] == b'=' {
                    let k = skip_ws_comments(bytes, j + 1);
                    if k < len
                        && bytes[k] == b'"'
                        && let Some((cs, ce, after)) = scan_quoted(bytes, k)
                    {
                        out.push(ModuleSource { label, source: (cs, ce), value: text[cs..ce].to_owned() });
                        i = after;
                    }
                }
            }
            continue;
        }
        i += 1;
    }
    out
}

fn skip_ws_comments(bytes: &[u8], mut i: usize) -> usize {
    let len = bytes.len();
    loop {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < len && bytes[i] == b'#' {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        return i;
    }
}

/// Returns (content_start, content_end, after_closing_quote) for a quoted string.
fn scan_quoted(bytes: &[u8], quote: usize) -> Option<(usize, usize, usize)> {
    let mut i = quote + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i = (i + 2).min(bytes.len()),
            b'"' => return Some((quote + 1, i, i + 1)),
            _ => i += 1,
        }
    }
    None
}

fn skip_module_heredoc(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = start + 2;
    if i < len && bytes[i] == b'-' {
        i += 1;
    }
    while i < len && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    let marker_start = i;
    while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    if i == marker_start {
        return None;
    }
    let marker = &text[marker_start..i];
    while i < len && bytes[i] != b'\n' {
        i += 1;
    }
    if i < len {
        i += 1;
    }
    while i < len {
        let line_start = i;
        while i < len && bytes[i] != b'\n' {
            i += 1;
        }
        let line = &text[line_start..i];
        if i < len {
            i += 1;
        }
        if line.trim() == marker {
            return Some(i);
        }
    }
    Some(len)
}

struct RawDeclaration {
    kind: String,
    labels: Vec<(usize, usize, String)>,
    attributes: Vec<(String, String)>,
}

fn declarations(text: &str) -> Vec<RawDeclaration> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut depth = 0i32;
    // (block depth, declaration being collected)
    let mut active: Option<(i32, RawDeclaration)> = None;

    while i < len {
        let byte = bytes[i];
        if byte == b'#' || (byte == b'/' && i + 1 < len && bytes[i + 1] == b'/') {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if byte == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        if byte == b'"' {
            i = scan_quoted(bytes, i).map_or(i + 1, |(_, _, after)| after);
            continue;
        }
        if byte == b'<' && i + 1 < len && bytes[i + 1] == b'<' {
            i = skip_module_heredoc(text, i).unwrap_or(i + 1);
            continue;
        }
        if byte == b'{' {
            depth += 1;
            i += 1;
            continue;
        }
        if byte == b'}' {
            if active.as_ref().is_some_and(|(block_depth, _)| *block_depth == depth)
                && let Some((_, decl)) = active.take()
            {
                out.push(decl);
            }
            depth -= 1;
            i += 1;
            continue;
        }
        if byte.is_ascii_alphabetic() || byte == b'_' {
            let start = i;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'-') {
                i += 1;
            }
            let word = &text[start..i];
            if active.is_none() && depth == 0 && matches!(word, "module" | "resource" | "data") {
                let mut j = skip_ws_comments(bytes, i);
                let mut labels = Vec::new();
                while j < len && bytes[j] == b'"' {
                    let Some((ls, le, after)) = scan_quoted(bytes, j) else { break };
                    labels.push((ls, le, text[ls..le].to_owned()));
                    j = skip_ws_comments(bytes, after);
                }
                if !labels.is_empty() && j < len && bytes[j] == b'{' {
                    depth += 1;
                    active = Some((depth, RawDeclaration { kind: word.to_owned(), labels, attributes: Vec::new() }));
                    i = j + 1;
                }
                continue;
            }
            if let Some((block_depth, decl)) = active.as_mut()
                && *block_depth == depth
            {
                let j = skip_ws_comments(bytes, i);
                if j < len && bytes[j] == b'=' {
                    let k = skip_ws_comments(bytes, j + 1);
                    if k < len
                        && bytes[k] == b'"'
                        && let Some((cs, ce, after)) = scan_quoted(bytes, k)
                    {
                        decl.attributes.push((word.to_owned(), text[cs..ce].to_owned()));
                        i = after;
                        continue;
                    }
                }
            }
            continue;
        }
        i += 1;
    }
    out
}

/// A module or resource block with a database-style `engine` attribute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineMarker {
    pub label: (usize, usize),
    pub address: String,
    pub engine: String,
    pub engine_version: Option<String>,
    pub instance_type: Option<String>,
    pub database: Option<String>,
    pub service: Option<String>,
}

fn engine_display(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "mysql" => "MySQL".into(),
        "postgresql" | "postgres" | "pg" => "PostgreSQL".into(),
        "mariadb" => "MariaDB".into(),
        "mssql" | "sqlserver" => "SQL Server".into(),
        "oracle" => "Oracle".into(),
        "mongodb" | "mongo" => "MongoDB".into(),
        "redis" => "Redis".into(),
        "kafka" => "Kafka".into(),
        "" => String::new(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        }
    }
}

/// Finds `module`/`resource` blocks whose `engine = "..."` attribute identifies a
/// database engine. `label` is the byte span of the call or resource name.
pub fn engine_markers(text: &str) -> Vec<EngineMarker> {
    let mut out = Vec::new();
    for decl in declarations(text) {
        let Some(engine_raw) = decl.attributes.iter().find(|(key, _)| key == "engine").map(|(_, v)| v) else {
            continue;
        };
        let Some(label) = decl.labels.last() else { continue };
        let attr = |key: &str| decl.attributes.iter().find(|(name, _)| name == key).map(|(_, v)| v.clone());
        let address = match decl.kind.as_str() {
            "module" => format!("module.{}", label.2),
            "resource" => {
                let kind = decl.labels.first().map_or("resource", |l| l.2.as_str());
                format!("{kind}.{}", label.2)
            }
            "data" => {
                let kind = decl.labels.first().map_or("data", |l| l.2.as_str());
                format!("data.{kind}.{}", label.2)
            }
            _ => label.2.clone(),
        };
        out.push(EngineMarker {
            label: (label.0, label.1),
            address,
            engine: engine_display(engine_raw),
            engine_version: attr("engine_version"),
            instance_type: attr("instance_type").or_else(|| attr("instance_class")),
            database: attr("database_name").or_else(|| attr("db_name")),
            service: attr("service"),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, text: &str) -> (String, String) {
        (path.to_owned(), text.to_owned())
    }

    #[test]
    fn reads_installed_versions_from_lock_file() {
        let lock = r#"
# This file is maintained automatically by "terraform init".
provider "registry.terraform.io/aliyun/alicloud" {
  version     = "1.276.0"
  constraints = "~> 1.220"
  hashes = [
    "h1:abc=",
  ]
}
provider "registry.terraform.io/hashicorp/kubernetes" {
  version = "2.38.0"
}
provider "registry.terraform.io/gavinbunney/kubectl" {
  version     = "1.19.0"
  constraints = "~> 1.14"
}
"#;
        let versions = parse_lock_files(&[lock.to_owned()]);
        assert_eq!(versions.get("aliyun/alicloud").map(String::as_str), Some("1.276.0"));
        assert_eq!(versions.get("hashicorp/kubernetes").map(String::as_str), Some("2.38.0"));
        assert_eq!(versions.get("gavinbunney/kubectl").map(String::as_str), Some("1.19.0"));
    }

    #[test]
    fn finds_modules_providers_and_required_versions() {
        let files = vec![
            file(
                "infra/main.tf",
                r#"
terraform {
  required_version = ">= 1.5"
  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 5.0"
    }
    random = {
      source = "hashicorp/random"
    }
  }
}

provider "aws" {
  region = var.region
  default_tags {
    tags = { team = "platform" }
  }
}

provider "null" {}

module "vpc" {
  source  = "./modules/vpc"
  version = ""
  cidr    = "10.0.0.0/16"
  tags = {
    source = "not-a-module-attribute"
  }
}

module "registry" {
  source  = "terraform-aws-modules/vpc/aws"
  version = "5.1.0"
}

module "from_git" {
  source = "git::https://github.com/acme/tf-modules.git//network?ref=v1.2.0"
}
"#,
            ),
            file("infra/modules/vpc/main.tf", "variable \"cidr\" {}\n"),
            file(
                "infra/modules/vpc/outputs.tf",
                r#"
output "id" {
  value = module.inner.id
}
"#,
            ),
        ];
        let ex = parse_files(&files);
        let modules: Vec<&str> = ex.modules.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(modules, ["from_git", "registry", "vpc"]);
        let vpc = ex.modules.iter().find(|m| m.name == "vpc").unwrap();
        assert_eq!(vpc.kind, "local");
        assert_eq!(vpc.source, "./modules/vpc");
        assert_eq!(vpc.open.as_deref(), Some("infra/modules/vpc/main.tf"));
        let registry = ex.modules.iter().find(|m| m.name == "registry").unwrap();
        assert_eq!(registry.kind, "registry");
        assert_eq!(
            registry.url.as_deref(),
            Some("https://registry.terraform.io/modules/terraform-aws-modules/vpc/aws/latest")
        );
        let git = ex.modules.iter().find(|m| m.name == "from_git").unwrap();
        assert_eq!(git.kind, "git");
        assert_eq!(git.url.as_deref(), Some("https://github.com/acme/tf-modules"));

        let names: Vec<&str> = ex.providers.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["aws", "null", "random"]);
        let aws = ex.providers.iter().find(|p| p.name == "aws").unwrap();
        assert_eq!(aws.source, "hashicorp/aws");
        assert_eq!(aws.version.as_deref(), Some("~> 5.0"));
        assert_eq!(aws.url.as_deref(), Some("https://registry.terraform.io/providers/hashicorp/aws/latest/docs"));
        let random = ex.providers.iter().find(|p| p.name == "random").unwrap();
        assert_eq!(random.source, "hashicorp/random");
        let null = ex.providers.iter().find(|p| p.name == "null").unwrap();
        assert_eq!(null.version, None);
    }

    #[test]
    fn one_line_required_provider_and_one_line_module() {
        let files = vec![file(
            "main.tf",
            "terraform { required_providers { google = { source = \"hashicorp/google\", version = \"6.0.0\" } } }\nmodule \"x\" { source = \"./x\" }\n",
        )];
        let ex = parse_files(&files);
        assert_eq!(ex.providers.len(), 1);
        assert_eq!(ex.providers[0].name, "google");
        assert_eq!(ex.providers[0].version.as_deref(), Some("6.0.0"));
        assert_eq!(ex.modules.len(), 1);
        assert_eq!(ex.modules[0].name, "x");
        assert_eq!(ex.modules[0].kind, "local");
    }

    #[test]
    fn heredoc_and_comments_do_not_break_blocks() {
        let files = vec![file(
            "main.tf",
            r#"
# module "commented" { source = "./nope" }
resource "aws_instance" "web" {
  // module "also-commented" {
  user_data = <<-EOT
    #!/bin/bash
    echo "} module \"fake\" { source = \"./fake\" }"
    if [ -f x ]; then
      echo ok
    fi
  EOT
  tags = {
    Name = "web"
  }
}
/* provider "hidden" {} */
module "real" {
  source = "./real"
}
"#,
        )];
        let ex = parse_files(&files);
        assert_eq!(ex.modules.len(), 1);
        assert_eq!(ex.modules[0].name, "real");
        assert!(ex.providers.is_empty());
    }

    #[test]
    fn source_index_finds_resource_and_data_declarations() {
        let files = vec![file(
            "modules/vpc/main.tf",
            "resource \"aws_vpc\" \"main\" {\n  cidr_block = \"10.0.0.0/16\"\n}\n\ndata \"aws_ami\" \"ubuntu\" {\n  most_recent = true\n}\n",
        )];
        let index = source_index(&files);
        assert_eq!(index.get("aws_vpc.main"), Some(("modules/vpc/main.tf".into(), 0)));
        assert_eq!(index.get("data.aws_ami.ubuntu"), Some(("modules/vpc/main.tf".into(), 4)));
        assert_eq!(index.get("aws_vpc.missing"), None);
    }

    #[test]
    fn local_module_may_not_escape_the_project() {
        let files = vec![
            file("main.tf", "module \"up\" { source = \"../../outside\" }\n"),
            file("shared/net/main.tf", ""),
            file("infra/main.tf", "module \"net\" { source = \"../shared/net\" }\n"),
        ];
        let ex = parse_files(&files);
        let up = ex.modules.iter().find(|m| m.name == "up").unwrap();
        assert_eq!(up.open, None);
        let net = ex.modules.iter().find(|m| m.name == "net").unwrap();
        assert_eq!(net.open.as_deref(), Some("shared/net/main.tf"));
    }

    #[test]
    fn join_normal_handles_parent_dirs() {
        assert_eq!(join_normal("infra", "./modules/vpc"), Some("infra/modules/vpc".into()));
        assert_eq!(join_normal("infra/env", "../shared"), Some("infra/shared".into()));
        assert_eq!(join_normal("", "../x"), None);
        assert_eq!(dir_of("main.tf"), "");
        assert_eq!(dir_of("a/b/main.tf"), "a/b");
    }
}
