//! Offline hover documentation for the Terraform language itself: built-in
//! functions, blocks, meta-arguments and type constraints.
//!
//! Provider-specific documentation and navigation come from `terraform-ls`;
//! this provider works even before `terraform init` has downloaded provider
//! schemas and adds a rule below the language server's hover.

use openidea_plugin::hover::{Document, Hover};
use openidea_plugin::providers::{CompletionItem, CompletionKind};
use openidea_plugin::{Position, Range, text};

const FUNCTIONS: &[(&str, &str, &str)] = &[
    ("abs", "abs(number)", "Returns the absolute value of the given number."),
    (
        "abspath",
        "abspath(path)",
        "Takes a string containing a filesystem path and converts it to an absolute path, relative to the current working directory.",
    ),
    ("alltrue", "alltrue(list)", "Returns true if all elements in the given list are true, or false otherwise."),
    ("anytrue", "anytrue(list)", "Returns true if any element in the given list is true, or false otherwise."),
    ("base64decode", "base64decode(string)", "Decodes a Base64-encoded string and returns the decoded UTF-8 text."),
    ("base64encode", "base64encode(string)", "Applies Base64 encoding to a string and returns the resulting string."),
    ("base64gzip", "base64gzip(string)", "Compresses a string with gzip and then encodes the result in Base64."),
    ("base64sha256", "base64sha256(string)", "Computes the SHA-256 hash of a string and returns it as Base64."),
    ("base64sha512", "base64sha512(string)", "Computes the SHA-512 hash of a string and returns it as Base64."),
    (
        "basename",
        "basename(path)",
        "Returns the last element of a filesystem path, after removing any directory prefix.",
    ),
    (
        "can",
        "can(expression)",
        "Evaluates an expression and returns true if it succeeds without an error, or false if it produces an error.",
    ),
    ("ceil", "ceil(number)", "Returns the smallest integer greater than or equal to the given number."),
    ("chomp", "chomp(string)", "Removes newline characters from the end of a string."),
    (
        "chunklist",
        "chunklist(list, size)",
        "Splits a single list into a list of fixed-size lists, with the last chunk possibly smaller.",
    ),
    (
        "cidrhost",
        "cidrhost(prefix, hostnum)",
        "Calculates the IP address for a given host number within a network prefix in CIDR notation.",
    ),
    ("cidrnetmask", "cidrnetmask(prefix)", "Converts an IPv4 CIDR prefix into a subnet mask address."),
    (
        "cidrsubnet",
        "cidrsubnet(prefix, newbits, netnum)",
        "Calculates a subnet address within a given IP network prefix, adding newbits to the prefix length.",
    ),
    (
        "cidrsubnets",
        "cidrsubnets(prefix, newbits...)",
        "Calculates a sequence of subnet addresses from a base IP network prefix using new prefix lengths.",
    ),
    (
        "coalesce",
        "coalesce(val1, val2, ...)",
        "Takes any number of arguments and returns the first one that is not null or an empty string.",
    ),
    (
        "coalescelist",
        "coalescelist(list1, list2, ...)",
        "Takes any number of list arguments and returns the first one that is not empty.",
    ),
    ("compact", "compact(list)", "Removes null or empty string elements from a list and returns a new list."),
    ("concat", "concat(list1, list2, ...)", "Takes two or more lists and combines them into a single list."),
    ("contains", "contains(list, value)", "Returns true if a given value is present in a list, or false otherwise."),
    (
        "csvdecode",
        "csvdecode(string)",
        "Parses a CSV-formatted string and returns a list of maps representing the rows.",
    ),
    ("dirname", "dirname(path)", "Returns all of the elements of a filesystem path except the last one."),
    (
        "distinct",
        "distinct(list)",
        "Removes duplicate elements from a list, keeping the first occurrence of each value.",
    ),
    (
        "element",
        "element(list, index)",
        "Retrieves a single element from a list, wrapping the index around the list length.",
    ),
    ("endswith", "endswith(string, suffix)", "Returns true if the given string ends with the specified suffix."),
    (
        "file",
        "file(path)",
        "Reads the contents of a file at the given path and returns them as a UTF-8 string. Paths are relative to the module directory.",
    ),
    ("filebase64", "filebase64(path)", "Reads the contents of a file and returns them as a Base64-encoded string."),
    (
        "filebase64sha256",
        "filebase64sha256(path)",
        "Computes the SHA-256 hash of the contents of a file and returns it as Base64.",
    ),
    (
        "filebase64sha512",
        "filebase64sha512(path)",
        "Computes the SHA-512 hash of the contents of a file and returns it as Base64.",
    ),
    ("fileexists", "fileexists(path)", "Returns true if a file exists at the given path, or false otherwise."),
    ("filemd5", "filemd5(path)", "Computes the MD5 hash of the contents of a file and returns it as a hex string."),
    ("fileset", "fileset(path, pattern)", "Returns a set of file paths matching a glob pattern within a directory."),
    ("filesha1", "filesha1(path)", "Computes the SHA-1 hash of the contents of a file and returns it as a hex string."),
    (
        "filesha256",
        "filesha256(path)",
        "Computes the SHA-256 hash of the contents of a file and returns it as a hex string.",
    ),
    (
        "filesha512",
        "filesha512(path)",
        "Computes the SHA-512 hash of the contents of a file and returns it as a hex string.",
    ),
    (
        "flatten",
        "flatten(list)",
        "Replaces nested lists with a flat list containing only the elements of the inner lists.",
    ),
    ("floor", "floor(number)", "Returns the largest integer less than or equal to the given number."),
    (
        "format",
        "format(spec, values...)",
        "Produces a string by formatting a number of other values according to a specification string (printf-style).",
    ),
    (
        "formatdate",
        "formatdate(spec, timestamp)",
        "Formats a timestamp given in RFC 3339 syntax using a format specification.",
    ),
    (
        "formatlist",
        "formatlist(spec, values...)",
        "Produces a list of strings by formatting each element of the given list arguments.",
    ),
    (
        "indent",
        "indent(num_spaces, string)",
        "Adds a given number of spaces to the beginning of every line but the first in a multi-line string.",
    ),
    (
        "index",
        "index(list, value)",
        "Returns the zero-based index of the first element in a list that has the given value.",
    ),
    (
        "join",
        "join(separator, list)",
        "Concatenates the elements of a list into a single string with a separator between each pair.",
    ),
    ("jsondecode", "jsondecode(string)", "Interprets a string as JSON and returns the decoded value."),
    ("jsonencode", "jsonencode(value)", "Encodes a given value as a JSON string."),
    ("keys", "keys(map)", "Returns a list of the keys in a map, sorted lexically."),
    ("length", "length(value)", "Returns the length of a string, list, map or set."),
    ("log", "log(number, base)", "Returns the logarithm of a number to the given base."),
    (
        "lookup",
        "lookup(map, key, default)",
        "Looks up a key in a map and returns its value, or a default value if the key is absent.",
    ),
    ("lower", "lower(string)", "Converts all letters in a string to lowercase."),
    (
        "matchkeys",
        "matchkeys(values, keys, searchset)",
        "Filters a list of values by taking only those whose corresponding keys are in a search set.",
    ),
    ("max", "max(numbers...)", "Returns the greatest of the given numbers."),
    ("md5", "md5(string)", "Computes the MD5 hash of a string and returns it as a hex string."),
    (
        "merge",
        "merge(map1, map2, ...)",
        "Takes any number of maps or objects and returns a single map containing a merged set of all elements. Later arguments override earlier ones for duplicate keys.",
    ),
    ("min", "min(numbers...)", "Returns the smallest of the given numbers."),
    (
        "nonsensitive",
        "nonsensitive(value)",
        "Removes the sensitive marking from a value. Use with care: the value may then appear in plan output and logs.",
    ),
    (
        "one",
        "one(list)",
        "Returns the only element of a list, or null if the list is empty. Fails if the list has more than one element.",
    ),
    ("parseint", "parseint(string, base)", "Parses a string as an integer in the given base (between 2 and 62)."),
    (
        "pathexpand",
        "pathexpand(path)",
        "Expands the special `~` symbols at the start of a path into the home directory path.",
    ),
    (
        "plantimestamp",
        "plantimestamp()",
        "Returns the current UTC timestamp in RFC 3339 format, fixed for the duration of the plan.",
    ),
    ("pow", "pow(number, power)", "Returns the given number raised to the given power."),
    ("range", "range(start, limit, step)", "Generates a list of numbers using start, limit and step values."),
    (
        "regex",
        "regex(pattern, string)",
        "Applies a regular expression to a string and returns the captured groups or a single match.",
    ),
    (
        "regexall",
        "regexall(pattern, string)",
        "Applies a regular expression to a string and returns a list of all non-overlapping matches.",
    ),
    (
        "replace",
        "replace(string, substr, replacement)",
        "Replaces all occurrences of a substring with another string, or replaces matches of a /regex/.",
    ),
    ("reverse", "reverse(list)", "Returns a list with the order of its elements reversed."),
    (
        "rsadecrypt",
        "rsadecrypt(ciphertext, privatekey)",
        "Decrypts an RSA-encrypted ciphertext using a PEM-encoded private key.",
    ),
    ("sensitive", "sensitive(value)", "Marks a value as sensitive so it is not shown in plan output and logs."),
    (
        "setintersection",
        "setintersection(set1, set2, ...)",
        "Returns the elements that are common to all of the given sets.",
    ),
    (
        "setproduct",
        "setproduct(set1, set2, ...)",
        "Returns the Cartesian product of the given sets as a list of lists.",
    ),
    (
        "setsubtract",
        "setsubtract(set1, set2)",
        "Returns a set containing the elements of the first set that are not in the second.",
    ),
    ("setunion", "setunion(set1, set2, ...)", "Returns a set containing all of the elements from the given sets."),
    ("sha1", "sha1(string)", "Computes the SHA-1 hash of a string and returns it as a hex string."),
    ("sha256", "sha256(string)", "Computes the SHA-256 hash of a string and returns it as a hex string."),
    ("sha512", "sha512(string)", "Computes the SHA-512 hash of a string and returns it as a hex string."),
    (
        "signum",
        "signum(number)",
        "Returns -1, 0 or 1 depending on whether the given number is negative, zero or positive.",
    ),
    (
        "slice",
        "slice(list, start_index, end_index)",
        "Extracts a sub-list from a list, from start_index up to but not including end_index.",
    ),
    ("sort", "sort(list)", "Returns a list of strings sorted lexically."),
    (
        "split",
        "split(separator, string)",
        "Produces a list of strings by splitting a string on every occurrence of a separator.",
    ),
    ("startswith", "startswith(string, prefix)", "Returns true if the given string starts with the specified prefix."),
    ("strcontains", "strcontains(string, substr)", "Returns true if a string contains a given substring."),
    ("strrev", "strrev(string)", "Returns a string with its characters in reverse order."),
    (
        "substr",
        "substr(string, offset, length)",
        "Extracts a substring from a string, starting at a zero-based offset and taking a given length.",
    ),
    ("sum", "sum(list)", "Returns the sum of the numbers in a list."),
    (
        "templatefile",
        "templatefile(path, vars)",
        "Renders a template file at a path using the template syntax and a map of variables.",
    ),
    (
        "templatestring",
        "templatestring(template, vars)",
        "Renders an inline template string using the template syntax and a map of variables.",
    ),
    (
        "timeadd",
        "timeadd(timestamp, duration)",
        "Adds a duration to a timestamp given in RFC 3339 format and returns the resulting timestamp.",
    ),
    ("timecmp", "timecmp(timestamp_a, timestamp_b)", "Compares two timestamps and returns -1, 0 or 1."),
    (
        "timestamp",
        "timestamp()",
        "Returns the current UTC timestamp in RFC 3339 format. The value changes on each evaluation.",
    ),
    ("title", "title(string)", "Converts the first letter of each word in a string to uppercase."),
    ("tobool", "tobool(value)", "Converts a value to a boolean, accepting only a bool or the strings true and false."),
    ("tolist", "tolist(value)", "Converts a value to a list type."),
    ("tomap", "tomap(value)", "Converts a value to a map type with string keys."),
    ("tonumber", "tonumber(value)", "Converts a value to a number, accepting numbers and numeric strings."),
    ("toset", "toset(value)", "Converts a value to a set type, which is an unordered collection of unique values."),
    ("tostring", "tostring(value)", "Converts a value to a string."),
    ("transpose", "transpose(map)", "Swaps the keys and string-values of a map, producing a map of lists of keys."),
    ("trim", "trim(string, cutset)", "Removes the given set of characters from the start and end of a string."),
    ("trimprefix", "trimprefix(string, prefix)", "Removes the given prefix from the start of a string."),
    ("trimspace", "trimspace(string)", "Removes whitespace characters from the start and end of a string."),
    ("trimsuffix", "trimsuffix(string, suffix)", "Removes the given suffix from the end of a string."),
    (
        "try",
        "try(expression1, expression2, ...)",
        "Evaluates the expressions in order and returns the result of the first one that succeeds without an error.",
    ),
    ("upper", "upper(string)", "Converts all letters in a string to uppercase."),
    ("urlencode", "urlencode(string)", "Encodes a string for use in a URL query component."),
    ("uuid", "uuid()", "Generates a new random UUID and returns it as a string."),
    ("uuidv5", "uuidv5(namespace, name)", "Generates a deterministic UUID from a namespace UUID and a name string."),
    ("values", "values(map)", "Returns a list of the values in a map, sorted by their corresponding keys."),
    ("yamldecode", "yamldecode(string)", "Parses a YAML-formatted string and returns the decoded value."),
    ("yamlencode", "yamlencode(value)", "Encodes a given value as a YAML string."),
    ("zipmap", "zipmap(keys, values)", "Constructs a map from a list of keys and a list of values of the same length."),
];

const BLOCKS: &[(&str, &str)] = &[
    (
        "resource",
        "Declares a managed infrastructure object. A resource block has a resource type and a local name, plus arguments specific to the provider; its attributes can be referenced elsewhere as `<type>.<name>.<attribute>`.",
    ),
    (
        "data",
        "Declares a data source that reads existing information from a provider. Data sources do not create or destroy infrastructure; their results are referenced as `data.<type>.<name>`.",
    ),
    (
        "variable",
        "Input variable for a module. Variables can have a type constraint, a default value, a description, validation rules and sensitivity settings.",
    ),
    (
        "output",
        "Output value for consumption by another module or a human interacting via the UI. An output requires a `value` argument and can carry a description and a `sensitive` flag.",
    ),
    (
        "locals",
        "Local values assigning names to expressions, so you can use these multiple times without repetition e.g. `service_name = \"forum\"`. Reference them as `local.<name>`.",
    ),
    (
        "module",
        "Calls another Terraform module. A module block requires a `source` and passes input variables as arguments; access its outputs as `module.<name>.<output>`.",
    ),
    (
        "provider",
        "Configures a provider, such as a cloud region or credentials. Providers can be aliased with `alias` and selected explicitly by resources and modules.",
    ),
    (
        "terraform",
        "Terraform block used to configure some high-level behaviors of Terraform: `required_version`, `required_providers`, `backend`, `cloud` and experimental features.",
    ),
    (
        "required_providers",
        "What provider version to use within this configuration and where to source it from. Each entry maps a local provider name to an object with `source` (registry address such as `hashicorp/aws` or `aliyun/alicloud`) and `version` (a constraint).",
    ),
    (
        "backend",
        "Configures where Terraform stores its state and how operations are coordinated. A `backend` block lives inside a `terraform` block.",
    ),
    (
        "dynamic",
        "Generates nested blocks dynamically from a collection using `for_each` and a `content` block, avoiding repetitive configuration.",
    ),
    (
        "lifecycle",
        "Customizes resource behavior: `create_before_destroy`, `prevent_destroy`, `ignore_changes` and `replace_triggered_by`.",
    ),
    ("provisioner", "Runs a script or local action when a resource is created or destroyed. Inside a resource block."),
    (
        "moved",
        "Records that a resource or module was renamed, so Terraform can move the existing object in state to its new address.",
    ),
    (
        "import",
        "Imports an existing infrastructure object into Terraform state as part of a plan/apply workflow. Requires `to` and `id`.",
    ),
    (
        "removed",
        "Declares that a resource block was removed from configuration without destroying the real object; pair it with a `lifecycle { destroy = false }` block.",
    ),
    ("check", "Defines continuous validation checks for a configuration, evaluated during plans and applies."),
];

const ATTRIBUTES: &[(&str, &str)] = &[
    (
        "count",
        "Meta-argument: creates one resource instance per integer value. Inside a resource, `count.index` is the zero-based index of the current instance.",
    ),
    (
        "for_each",
        "Meta-argument: creates one resource instance per element of a map or set. Each instance has `each.key` and `each.value`.",
    ),
    (
        "depends_on",
        "Meta-argument: adds explicit dependencies so Terraform waits for the listed objects before creating or destroying this one.",
    ),
    (
        "provider",
        "Selects a provider configuration by provider name and optional alias. Valid in resources, data sources, modules and providers.",
    ),
    (
        "providers",
        "Passes provider configurations from the current module into a child module, as a map of provider name to provider reference.",
    ),
    (
        "source",
        "Source address: in `required_providers`, the provider registry address such as `hashicorp/aws` or `aliyun/alicloud`; in a `module` block, a local path (`./modules/vpc`), a registry module address, or a git URL.",
    ),
    (
        "version",
        "Version constraint: for a provider in `required_providers`, or for a registry module in a `module` block. Provisioners also accept a version argument.",
    ),
    (
        "configuration_aliases",
        "In a `required_providers` entry, lists provider aliases this module expects the caller to pass (for example `[aws.west]`).",
    ),
    (
        "required_version",
        "Specifies which Terraform CLI versions are accepted by this configuration, using version constraint syntax such as `>= 1.5.0`.",
    ),
    (
        "required_providers",
        "Declares the providers a module needs, mapping each local provider name to a source address and a version constraint.",
    ),
    (
        "alias",
        "Gives a provider configuration an alternative local name, allowing multiple configurations of the same provider in one module.",
    ),
    (
        "type",
        "For input variables, constrains the value type (`string`, `number`, `bool`, `list(...)`, `map(...)`, `object({...})`, ...).",
    ),
    ("description", "Human-readable documentation for a variable, output or other declaration."),
    ("default", "Default value of an input variable, used when the caller does not pass a value."),
    ("sensitive", "Marks a variable or output value as sensitive so Terraform hides it in plan output and logs."),
    (
        "nullable",
        "For an input variable, when false a null value passed by the caller is replaced by the default value.",
    ),
    (
        "validation",
        "A block inside a variable that rejects invalid values using a `condition` expression and an `error_message`.",
    ),
    ("condition", "A boolean expression inside a `validation` or `check` block that must be true."),
    ("error_message", "The message shown when a `validation` condition fails."),
    (
        "region",
        "Provider configuration argument for the target region. Its exact meaning and allowed values depend on the provider.",
    ),
    (
        "cloud",
        "Configures Terraform Cloud/Enterprise integration inside a `terraform` block, including organization and workspaces.",
    ),
    (
        "experiments",
        "Enables experimental Terraform language features. Use with caution; features may change between releases.",
    ),
];

const TYPES: &[(&str, &str)] = &[
    ("string", "A sequence of characters. Example values: `\"hello\"`, `\"10.0.0.0/16\"`."),
    ("number", "A numeric value, integer or fractional. Example: `42`, `3.14`."),
    ("bool", "A boolean value: `true` or `false`."),
    ("list", "A collection of values of one type in order: `list(string)`, `list(number)`."),
    ("map", "A collection of values of one type indexed by string keys: `map(string)`, `map(object({...}))`."),
    ("set", "An unordered collection of unique values of one type: `set(string)`."),
    (
        "object",
        "A structured value with named attributes of potentially different types: `object({ name = string, size = number })`.",
    ),
    ("tuple", "A fixed-length sequence whose elements may have different types: `tuple([string, number])`."),
    ("any", "Accepts any type. Use sparingly: it disables type checking for the value."),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProviderRef {
    pub local: &'static str,
    pub source: &'static str,
}

/// Common Terraform providers offered as completion items. Kept alphabetical
/// by local name. Completion still accepts any typed provider; this list covers
/// the frequent ones that terraform-ls does not complete on its own.
pub const PROVIDERS: &[ProviderRef] = &[
    ProviderRef { local: "alicloud", source: "aliyun/alicloud" },
    ProviderRef { local: "archive", source: "hashicorp/archive" },
    ProviderRef { local: "aws", source: "hashicorp/aws" },
    ProviderRef { local: "azuread", source: "hashicorp/azuread" },
    ProviderRef { local: "azurerm", source: "hashicorp/azurerm" },
    ProviderRef { local: "cloudflare", source: "cloudflare/cloudflare" },
    ProviderRef { local: "consul", source: "hashicorp/consul" },
    ProviderRef { local: "datadog", source: "DataDog/datadog" },
    ProviderRef { local: "digitalocean", source: "digitalocean/digitalocean" },
    ProviderRef { local: "docker", source: "kreuzwerker/docker" },
    ProviderRef { local: "external", source: "hashicorp/external" },
    ProviderRef { local: "github", source: "integrations/github" },
    ProviderRef { local: "gitlab", source: "gitlabhq/gitlab" },
    ProviderRef { local: "google", source: "hashicorp/google" },
    ProviderRef { local: "google-beta", source: "hashicorp/google-beta" },
    ProviderRef { local: "grafana", source: "grafana/grafana" },
    ProviderRef { local: "helm", source: "hashicorp/helm" },
    ProviderRef { local: "http", source: "hashicorp/http" },
    ProviderRef { local: "huaweicloud", source: "huaweicloud/huaweicloud" },
    ProviderRef { local: "kubernetes", source: "hashicorp/kubernetes" },
    ProviderRef { local: "kubectl", source: "gavinbunney/kubectl" },
    ProviderRef { local: "local", source: "hashicorp/local" },
    ProviderRef { local: "mongodbatlas", source: "mongodbatlas/mongodbatlas" },
    ProviderRef { local: "null", source: "hashicorp/null" },
    ProviderRef { local: "oci", source: "oracle/oci" },
    ProviderRef { local: "okta", source: "okta/okta" },
    ProviderRef { local: "openstack", source: "terraform-provider-openstack/openstack" },
    ProviderRef { local: "random", source: "hashicorp/random" },
    ProviderRef { local: "tencentcloud", source: "tencentcloudstack/tencentcloud" },
    ProviderRef { local: "time", source: "hashicorp/time" },
    ProviderRef { local: "tls", source: "hashicorp/tls" },
    ProviderRef { local: "vault", source: "hashicorp/vault" },
    ProviderRef { local: "volcengine", source: "volcengine/volcengine" },
    ProviderRef { local: "vsphere", source: "hashicorp/vsphere" },
];

fn is_ident(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(is_word)
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

fn provider_by_local(local: &str) -> Option<ProviderRef> {
    PROVIDERS.iter().copied().find(|p| p.local == local)
}

fn provider_markdown(source: &str) -> String {
    format!(
        "**Terraform provider `{source}`**\n\n[Open provider documentation](https://registry.terraform.io/providers/{source}/latest/docs)\n\n`terraform-ls` loads provider schemas from the module's `.terraform/providers`. If resource arguments or provider attributes do not complete or document, run **Terraform: Init** in this module (and restart the language server if it was opened before init)."
    )
}

fn provider_markdown_named(local: &str, source: &str) -> String {
    format!(
        "**Provider `{local}`** · source `{source}`\n\n[Open provider documentation](https://registry.terraform.io/providers/{source}/latest/docs)\n\nRun **Terraform: Init** in this module so `terraform-ls` can index the provider schema for resource attributes and argument docs."
    )
}

/// Finds the `source = "..."` inside the `required_providers` entry named `local`.
pub fn provider_source_for(text: &str, local: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut from = 0usize;
    while let Some(found) = text[from..].find(local) {
        let start = from + found;
        let end = start + local.len();
        let before_ok = start == 0 || !is_word(bytes[start - 1]);
        let after_ok = end >= bytes.len() || !is_word(bytes[end]);
        if before_ok && after_ok {
            let after = text[end..].trim_start();
            if let Some(rest) = after.strip_prefix('=')
                && rest.trim_start().starts_with('{')
            {
                let open = text.len() - rest.trim_start().len();
                // The entry is a small object; scan up to the next `}`.
                let close = text[open..].find('}').map_or(text.len(), |i| open + i);
                if let Some(source) = source_literal(&text[open..close]) {
                    return Some(source);
                }
            }
        }
        from = end.max(from + 1);
        if from >= text.len() {
            break;
        }
    }
    None
}

fn source_literal(block: &str) -> Option<String> {
    let mut from = 0usize;
    for _ in 0..6 {
        let index = block[from..].find("source")? + from;
        let end = index + "source".len();
        let bytes = block.as_bytes();
        let boundary_before = index == 0 || !is_word(bytes[index - 1]);
        let boundary_after = end >= bytes.len() || !is_word(bytes[end]);
        if boundary_before && boundary_after {
            let rest = block[end..].trim_start();
            if let Some(rest) = rest.strip_prefix('=')
                && let Some(quote) = rest.find('"')
            {
                let value = &rest[quote + 1..];
                if let Some(close) = value.find('"') {
                    return Some(value[..close].to_owned());
                }
            }
        }
        from = end;
        if from >= block.len() {
            break;
        }
    }
    None
}

fn module_source_markdown(value: &str) -> Option<String> {
    if value.starts_with("./") || value.starts_with("../") || value.starts_with('/') {
        return Some(format!(
            "**Local module** `{value}`\n\nResolved relative to the current module directory. Open **Terraform Explorer** to jump to its files."
        ));
    }
    if value.starts_with("git::")
        || value.starts_with("git@")
        || value.starts_with("github.com/")
        || value.starts_with("http://")
        || value.starts_with("https://")
        || value.ends_with(".git")
    {
        return Some(format!(
            "**Git module** `{value}`\n\nTerraform clones this repository when you run `terraform init`. Subdirectories follow `//` and a revision can be pinned with `?ref=`."
        ));
    }
    let base = value.split("//").next().unwrap_or(value);
    let segments: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
    if segments.len() == 3 && !segments[0].contains('.') {
        return Some(format!(
            "**Terraform Registry module** `{base}`\n\n[Open module documentation](https://registry.terraform.io/modules/{base}/latest)"
        ));
    }
    None
}

// ---------------------------------------------------------------- brace context

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameKind {
    RequiredProviders,
    ProviderEntry,
    Module,
    Provider,
    Terraform,
    Other,
}

#[derive(Clone, Debug)]
struct Frame {
    kind: FrameKind,
    /// Byte offset just after the opening brace.
    start: usize,
    label: Option<String>,
}

#[derive(Clone, Debug)]
struct StringSpan {
    /// Byte offset of the opening quote.
    open: usize,
    content_start: usize,
    content_end: usize,
}

fn scan_frames(prefix: &str) -> Vec<Frame> {
    let bytes = prefix.as_bytes();
    let len = bytes.len();
    let mut frames: Vec<Frame> = Vec::new();
    let mut i = 0usize;
    while i < len {
        let byte = bytes[i];
        match byte {
            b'#' => {
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'/' => {
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
            }
            b'<' if i + 1 < len && bytes[i + 1] == b'<' => {
                // Skip a heredoc: `<<MARKER` or `<<-MARKER`.
                let mut j = i + 2;
                if j < len && bytes[j] == b'-' {
                    j += 1;
                }
                while j < len && (bytes[j] == b' ' || bytes[j] == b'\t') {
                    j += 1;
                }
                let marker_start = j;
                while j < len && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                    j += 1;
                }
                if j > marker_start
                    && (j >= len || bytes[j] == b'\n' || bytes[j] == b'\r' || bytes[j].is_ascii_whitespace())
                {
                    let marker = &prefix[marker_start..j];
                    let mut cursor = j;
                    while cursor < len {
                        if bytes[cursor] == b'\n' {
                            cursor += 1;
                            let line_start = cursor;
                            while cursor < len && bytes[cursor] != b'\n' {
                                cursor += 1;
                            }
                            if prefix[line_start..cursor].trim() == marker {
                                break;
                            }
                        } else {
                            cursor += 1;
                        }
                    }
                    i = cursor;
                } else {
                    i += 1;
                }
            }
            b'"' => {
                i += 1;
                while i < len {
                    if bytes[i] == b'\\' {
                        i = (i + 2).min(len);
                        continue;
                    }
                    if bytes[i] == b'"' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            }
            b'{' => {
                let statement_start = prefix[..i].rfind(['\n', '{', '}', ';']).map_or(0, |p| p + 1);
                let statement = prefix[statement_start..i].trim();
                let top = frames.last().map(|f| f.kind);
                let mut kind = FrameKind::Other;
                let mut label = None;
                if let Some((lhs, rhs)) = statement.split_once('=') {
                    let lhs = lhs.trim();
                    let rhs = rhs.trim();
                    if rhs.is_empty() && is_ident(lhs) && top == Some(FrameKind::RequiredProviders) {
                        kind = FrameKind::ProviderEntry;
                        label = Some(lhs.to_owned());
                    }
                } else {
                    let first = statement.split_whitespace().next().unwrap_or("");
                    if first == "required_providers" {
                        kind = FrameKind::RequiredProviders;
                    } else if first == "module" {
                        kind = FrameKind::Module;
                        label = first_quoted(statement);
                    } else if first == "provider" {
                        kind = FrameKind::Provider;
                        label = first_quoted(statement);
                    } else if first == "terraform" {
                        kind = FrameKind::Terraform;
                    }
                }
                frames.push(Frame { kind, start: i + 1, label });
                i += 1;
            }
            b'}' => {
                frames.pop();
                i += 1;
            }
            _ => i += 1,
        }
    }
    frames
}

fn first_quoted(text: &str) -> Option<String> {
    let open = text.find('"')?;
    let rest = &text[open + 1..];
    let close = rest.find('"')?;
    Some(rest[..close].to_owned())
}

fn line_start_of(source: &str, offset: usize) -> usize {
    source[..offset].rfind('\n').map_or(0, |i| i + 1)
}

fn line_indent(source: &str, line_start: usize) -> &str {
    let line = &source[line_start..];
    let end = line.find(|c: char| !matches!(c, ' ' | '\t')).unwrap_or(line.len());
    &line[..end]
}

/// The string literal containing `offset` on its line, if any.
fn string_on_line(source: &str, offset: usize) -> Option<StringSpan> {
    let start = line_start_of(source, offset);
    let end = source[offset..].find('\n').map_or(source.len(), |i| offset + i);
    let line = &source[start..end];
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut open: Option<usize> = None;
    while i < bytes.len() {
        let byte = bytes[i];
        if let Some(opened) = open {
            if byte == b'\\' {
                i = (i + 2).min(bytes.len());
                continue;
            }
            if byte == b'"' {
                if offset > start + opened && offset <= start + i {
                    return Some(StringSpan {
                        open: start + opened,
                        content_start: start + opened + 1,
                        content_end: start + i,
                    });
                }
                open = None;
            }
            i += 1;
            continue;
        }
        if byte == b'"' {
            open = Some(i);
        }
        i += 1;
    }
    if let Some(opened) = open
        && offset > start + opened
        && offset <= end
    {
        return Some(StringSpan { open: start + opened, content_start: start + opened + 1, content_end: end });
    }
    None
}

/// The attribute name before `=` on the same line as `before_quote`.
fn assignment_key(before_quote: &str) -> Option<&str> {
    let trimmed = before_quote.trim_end();
    let eq = trimmed.rfind('=')?;
    let lhs = trimmed[..eq].trim_end();
    let start = lhs.rfind(|c: char| !is_word(c as u8)).map_or(0, |i| i + 1);
    let key = &lhs[start..];
    (!key.is_empty()).then_some(key)
}

fn last_word_before_quote(before_quote: &str) -> Option<&str> {
    before_quote.split(|c: char| !is_word(c as u8)).rfind(|part| !part.is_empty())
}

fn is_provider_source(value: &str) -> bool {
    let mut parts = value.split('/');
    let (Some(namespace), Some(kind), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    is_ident(namespace) && is_ident(kind)
}

fn contains_assignment(entry_text: &str, key: &str) -> bool {
    let bytes = entry_text.as_bytes();
    let mut from = 0usize;
    while let Some(found) = entry_text[from..].find(key) {
        let start = from + found;
        let end = start + key.len();
        let boundary_before = start == 0 || !is_word(bytes[start - 1]);
        let boundary_after = end >= bytes.len() || !is_word(bytes[end]);
        if boundary_before && boundary_after && entry_text[end..].trim_start().starts_with('=') {
            return true;
        }
        from = end.max(from + 1);
        if from >= entry_text.len() {
            break;
        }
    }
    false
}

fn completion_item(
    label: &str,
    kind: CompletionKind,
    insert_text: &str,
    detail: Option<&str>,
    documentation: Option<String>,
    replace: Option<Range>,
    snippet: bool,
) -> CompletionItem {
    CompletionItem {
        label: label.to_owned(),
        detail: detail.map(str::to_owned),
        kind: Some(kind),
        insert_text: insert_text.to_owned(),
        snippet,
        replace,
        sort_text: None,
        filter_text: None,
        documentation,
        additional_edits: Vec::new(),
    }
}

fn range_between(source: &str, start: usize, end: usize) -> Range {
    Range { start: text::position(source, start), end: text::position(source, end) }
}

fn hover_in_string(source: &str, span: &StringSpan) -> Option<Hover> {
    let content = source[span.content_start..span.content_end].trim();
    let range = range_between(source, span.content_start, span.content_end);
    let line_start = line_start_of(source, span.open);
    let before = &source[line_start..span.open];
    let frames = scan_frames(&source[..span.open]);

    if let Some(key) = assignment_key(before) {
        if key == "source" {
            if frames.iter().any(|f| f.kind == FrameKind::RequiredProviders) && is_provider_source(content) {
                return Some(Hover::new(provider_markdown(content)).range(range));
            }
            if frames.last().is_some_and(|f| f.kind == FrameKind::Module)
                && let Some(markdown) = module_source_markdown(content)
            {
                return Some(Hover::new(markdown).range(range));
            }
        }
        return None;
    }
    if last_word_before_quote(before) == Some("provider") && is_ident(content) {
        let source_addr = provider_source_for(source, content).unwrap_or_else(|| format!("hashicorp/{content}"));
        return Some(Hover::new(provider_markdown_named(content, &source_addr)).range(range));
    }
    None
}

fn hover_provider_entry(source: &str, start: usize, end: usize, word: &str) -> Option<Hover> {
    let frames = scan_frames(&source[..start]);
    if frames.last().map(|f| f.kind) != Some(FrameKind::RequiredProviders) {
        return None;
    }
    let after = source[end..].trim_start();
    let rest = after.strip_prefix('=')?.trim_start();
    if !rest.starts_with('{') {
        return None;
    }
    let source_addr = provider_source_for(source, word)
        .or_else(|| provider_by_local(word).map(|p| p.source.to_owned()))
        .unwrap_or_else(|| format!("hashicorp/{word}"));
    Some(Hover::new(provider_markdown_named(word, &source_addr)).range(range_between(source, start, end)))
}

fn complete_in_string(source: &str, offset: usize, span: &StringSpan) -> Vec<CompletionItem> {
    let line_start = line_start_of(source, span.open);
    let before = &source[line_start..span.open];
    let typed = &source[span.content_start..offset.min(span.content_end)];
    let lower = typed.to_lowercase();
    let replace = Some(range_between(source, span.content_start, offset.min(span.content_end)));
    let frames = scan_frames(&source[..span.open]);
    let mut items = Vec::new();

    if assignment_key(before) == Some("source") && frames.iter().any(|f| f.kind == FrameKind::RequiredProviders) {
        for provider in PROVIDERS {
            if !lower.is_empty()
                && !provider.source.to_lowercase().starts_with(&lower)
                && !provider.local.starts_with(&lower)
            {
                continue;
            }
            items.push(completion_item(
                provider.source,
                CompletionKind::Module,
                provider.source,
                Some(provider.local),
                Some(provider_markdown(provider.source)),
                replace,
                false,
            ));
        }
        return items;
    }

    if last_word_before_quote(before) == Some("provider") {
        for provider in PROVIDERS {
            if !lower.is_empty() && !provider.local.starts_with(&lower) {
                continue;
            }
            items.push(completion_item(
                provider.local,
                CompletionKind::Module,
                provider.local,
                Some(provider.source),
                Some(provider_markdown(provider.source)),
                replace,
                false,
            ));
        }
    }
    items
}

/// Completion items for Terraform provider requirements and provider names.
pub fn completion(doc: &Document, at: Position) -> Vec<CompletionItem> {
    if !matches!(doc.language.as_str(), "terraform" | "terraform-vars") {
        return Vec::new();
    }
    let source = doc.text.as_str();
    let Some(offset) = text::offset(source, at) else { return Vec::new() };
    if let Some(span) = string_on_line(source, offset) {
        return complete_in_string(source, offset, &span);
    }
    let frames = scan_frames(&source[..offset]);
    let line_start = line_start_of(source, offset);
    let indent = line_indent(source, line_start);
    let bytes = source.as_bytes();
    let mut word_start = offset;
    while word_start > line_start && is_word(bytes[word_start - 1]) {
        word_start -= 1;
    }
    let typed = &source[word_start..offset];
    let lower = typed.to_lowercase();
    let replace = Some(range_between(source, word_start, offset));
    let mut items = Vec::new();

    match frames.last().map(|f| f.kind) {
        Some(FrameKind::RequiredProviders) => {
            for provider in PROVIDERS {
                if !lower.is_empty() && !provider.local.starts_with(&lower) && !provider.source.starts_with(&lower) {
                    continue;
                }
                let insert =
                    format!("{} = {{\n{}  source  = \"{}\"\n{}}}", provider.local, indent, provider.source, indent);
                items.push(completion_item(
                    provider.local,
                    CompletionKind::Module,
                    &insert,
                    Some(provider.source),
                    Some(provider_markdown(provider.source)),
                    replace,
                    false,
                ));
            }
        }
        Some(FrameKind::ProviderEntry) => {
            let frame = frames.last().unwrap();
            let entry_text = &source[frame.start..offset];
            let local = frame.label.as_deref().unwrap_or("");
            let default_source = provider_by_local(local)
                .map(|p| p.source.to_owned())
                .or_else(|| provider_source_for(source, local))
                .unwrap_or_else(|| "namespace/name".to_owned());
            let candidates: [(&str, String, &str, bool); 3] = [
                (
                    "source",
                    format!("source  = \"${{1:{default_source}}}\""),
                    "Provider registry address (namespace/type)",
                    true,
                ),
                ("version", "version = \"${1:~> 1.0}\"".to_owned(), "Provider version constraint", true),
                (
                    "configuration_aliases",
                    "configuration_aliases = [${1:provider.alias}]".to_owned(),
                    "Provider aliases this module expects from its caller",
                    true,
                ),
            ];
            for (label, insert, detail, snippet) in candidates {
                if contains_assignment(entry_text, label) {
                    continue;
                }
                if !lower.is_empty() && !label.starts_with(&lower) {
                    continue;
                }
                items.push(completion_item(
                    label,
                    CompletionKind::Property,
                    &insert,
                    Some(detail),
                    Some(format!(
                        "**`{label}`** · `required_providers` entry\n\nSee also the Terraform provider documentation: https://registry.terraform.io/providers/{default_source}/latest/docs"
                    )),
                    replace,
                    snippet,
                ));
            }
        }
        _ => {}
    }
    items
}

fn lookup(table: &'static [(&'static str, &'static str)], name: &str) -> Option<&'static str> {
    table.iter().find(|(key, _)| *key == name).map(|(_, value)| *value)
}

fn function(name: &str) -> Option<(&'static str, &'static str)> {
    FUNCTIONS.iter().find(|(key, _, _)| *key == name).map(|(_, signature, description)| (*signature, *description))
}

#[cfg(test)]
pub fn hover(doc: &Document, at: Position) -> Option<Hover> {
    hover_with_options(doc, at, true)
}

/// `offline` adds built-in function, block, argument and type documentation.
/// Terraform Language Server already covers those, so the plugin defaults to
/// complementing only what the server leaves out (provider sources, module
/// sources, registry links). Enable `hover.offlineDocs` to get them anyway.
pub fn hover_with_options(doc: &Document, at: Position, offline: bool) -> Option<Hover> {
    if !matches!(
        doc.language.as_str(),
        "terraform"
            | "terraform-vars"
            | "hcl"
            | "terraform-stack"
            | "terraform-deploy"
            | "terraform-mock"
            | "terraform-search"
            | "terraform-policy"
            | "terraform-policytest"
    ) {
        return None;
    }
    let source = doc.text.as_str();
    let offset = text::offset(source, at)?;
    if let Some(span) = string_on_line(source, offset) {
        return hover_in_string(source, &span);
    }
    let bytes = source.as_bytes();
    let mut start = offset.min(bytes.len());
    while start > 0 && is_word(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = offset.min(bytes.len());
    while end < bytes.len() && is_word(bytes[end]) {
        end += 1;
    }
    if start == end {
        return None;
    }
    let word = &source[start..end];
    let before = &source[..start];
    let after = &source[end..];
    let prev = before.chars().rev().find(|c| !c.is_whitespace());
    let next = after.chars().find(|c| !c.is_whitespace());
    // `var.merge`, `aws_instance.web.count`, ... are member accesses, not built-ins.
    if prev == Some('.') {
        return None;
    }
    let range = Range { start: text::position(source, start), end: text::position(source, end) };

    if let Some(hover) = hover_provider_entry(source, start, end, word) {
        return Some(hover);
    }
    if offline
        && next == Some('=')
        && !after.trim_start().starts_with("==")
        && matches!(word, "source" | "version")
        && scan_frames(&source[..start]).last().map(|f| f.kind) == Some(FrameKind::ProviderEntry)
    {
        let markdown = if word == "source" {
            "**`source`** · required, string in `required_providers`\n\nThe global source address for the provider you intend to use, such as `hashicorp/aws` or `aliyun/alicloud`.\n\n[Provider registry](https://registry.terraform.io/providers/aliyun/alicloud/latest/docs) — replace the address as needed."
        } else {
            "**`version`** · optional, string in `required_providers`\n\nVersion constraint specifying which subset of available provider versions the module is compatible with, e.g. `~> 1.0` or `~> 1.220`."
        };
        return Some(Hover::new(markdown).range(range));
    }

    if offline
        && next == Some('(')
        && let Some((signature, description)) = function(word)
    {
        let markdown = format!(
            "**`{word}`** · Terraform function\n\n```hcl\n{signature}\n```\n\n{description}\n\n[Terraform docs](https://developer.hashicorp.com/terraform/language/functions/{word})"
        );
        return Some(Hover::new(markdown).range(range));
    }

    if offline
        && matches!(next, Some('{') | Some('"'))
        && let Some(description) = lookup(BLOCKS, word)
    {
        return Some(Hover::new(format!("**`{word}`** · Terraform block\n\n{description}")).range(range));
    }

    if offline
        && next == Some('=')
        && !after.trim_start().starts_with("==")
        && let Some(description) = lookup(ATTRIBUTES, word)
    {
        return Some(Hover::new(format!("**`{word}`** · Terraform argument\n\n{description}")).range(range));
    }

    if offline && let Some(description) = lookup(TYPES, word) {
        let type_context = matches!(prev, None | Some('=') | Some('(') | Some(',') | Some('[') | Some('{') | Some(':'))
            || matches!(next, Some(')') | Some(',') | Some(']') | Some('}'));
        if type_context {
            return Some(Hover::new(format!("**`{word}`** · Terraform type\n\n{description}")).range(range));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str) -> Document {
        Document { path: "/project/main.tf".into(), language: "terraform".into(), version: 1, text: text.into() }
    }

    fn at(text: &str, needle: &str) -> Position {
        let offset = text.find(needle).unwrap() + needle.len() / 2;
        text::position(text, offset)
    }

    #[test]
    fn documents_builtin_functions() {
        let text = "locals {\n  m = merge(a, b)\n}\n";
        let hover = hover(&doc(text), at(text, "merge")).unwrap();
        assert!(hover.markdown.contains("`merge`"));
        assert!(hover.markdown.contains("merge(map1, map2, ...)"));
        assert!(hover.markdown.contains("functions/merge"));
    }

    #[test]
    fn documents_blocks_arguments_and_types() {
        let text = "variable \"name\" {\n  type    = list(string)\n  default = []\n}\n";
        let block = hover(&doc(text), at(text, "variable")).unwrap();
        assert!(block.markdown.contains("Terraform block"));
        let list = hover(&doc(text), at(text, "list")).unwrap();
        assert!(list.markdown.contains("`list`"));
        let string = hover(&doc(text), at(text, "string")).unwrap();
        assert!(string.markdown.contains("`string`"));
        let default = hover(&doc(text), at(text, "default")).unwrap();
        assert!(default.markdown.contains("Terraform argument"));
        let for_each = "resource \"terraform_data\" \"x\" {\n  for_each = toset([\"a\"])\n}\n";
        let meta = hover(&doc(for_each), at(for_each, "for_each")).unwrap();
        assert!(meta.markdown.contains("Meta-argument"));
    }

    #[test]
    fn ignores_member_access_and_unknown_identifiers() {
        let text = "locals {\n  x = var.merge\n  y = my_func(a)\n  z = var.count.name\n}\n";
        assert!(hover(&doc(text), at(text, "var.merge")).is_none());
        assert!(hover(&doc(text), at(text, "my_func")).is_none());
        assert!(hover(&doc(text), at(text, "var.count")).is_none());
    }

    fn caret(text: &str, needle: &str) -> Position {
        let offset = text.find(needle).unwrap() + needle.len();
        text::position(text, offset)
    }

    #[test]
    fn completes_provider_entries_in_required_providers() {
        let text = "terraform {\n  required_providers {\n    kube\n  }\n}\n";
        let items = completion(&doc(text), caret(text, "    kube"));
        let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
        assert!(labels.contains(&"kubernetes"), "{labels:?}");
        assert!(labels.contains(&"kubectl"), "{labels:?}");
        let kubernetes = items.iter().find(|item| item.label == "kubernetes").unwrap();
        assert!(kubernetes.insert_text.contains("kubernetes = {"));
        assert!(kubernetes.insert_text.contains("source  = \"hashicorp/kubernetes\""));
        assert_eq!(kubernetes.kind, Some(CompletionKind::Module));
    }

    #[test]
    fn completes_source_addresses_inside_quotes() {
        let text = "terraform {\n  required_providers {\n    alicloud = {\n      source = \"ali\n    }\n  }\n}\n";
        let caret_offset = text.find("\"ali").unwrap() + 4;
        let items = completion(&doc(text), text::position(text, caret_offset));
        let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, vec!["aliyun/alicloud"]);
        let item = &items[0];
        assert_eq!(item.insert_text, "aliyun/alicloud");
        let replace = item.replace.unwrap();
        assert_eq!(replace.start.character, 16);
        assert_eq!(replace.end.character, 19);
    }

    #[test]
    fn completes_entry_attributes_and_skips_existing_ones() {
        let text = "terraform {\n  required_providers {\n    alicloud = {\n      source = \"aliyun/alicloud\"\n      \n    }\n  }\n}\n";
        let caret_offset = text.find("\"aliyun/alicloud\"\n      ").unwrap() + "\"aliyun/alicloud\"\n      ".len();
        let items = completion(&doc(text), text::position(text, caret_offset));
        let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, vec!["version", "configuration_aliases"], "{labels:?}");
        assert!(items.iter().all(|item| item.snippet));
        // Source is still offered while the entry has no source attribute yet.
        let fresh = "terraform {\n  required_providers {\n    alicloud = {\n      \n    }\n  }\n}\n";
        let offset = fresh.find("      \n    }").unwrap() + 6;
        let items = completion(&doc(fresh), text::position(fresh, offset));
        let source = items.iter().find(|item| item.label == "source").unwrap();
        assert!(source.insert_text.contains("aliyun/alicloud"));
    }

    #[test]
    fn completes_provider_labels() {
        let text = "provider \"ali\n";
        let offset = text.find("\"ali").unwrap() + 4;
        let items = completion(&doc(text), text::position(text, offset));
        let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
        assert!(labels.contains(&"alicloud"), "{labels:?}");
    }

    #[test]
    fn provider_source_hover_documents_registry_and_init() {
        let text = "terraform {\n  required_providers {\n    alicloud = {\n      source  = \"aliyun/alicloud\"\n      version = \"~> 1.220\"\n    }\n  }\n}\n";
        let hover = hover(&doc(text), at(text, "aliyun/alicloud")).unwrap();
        assert!(hover.markdown.contains("aliyun/alicloud"));
        assert!(hover.markdown.contains("registry.terraform.io/providers/aliyun/alicloud"));
        assert!(hover.markdown.contains("Init"));
    }

    #[test]
    fn provider_entry_name_hover_finds_source() {
        let text = "terraform {\n  required_providers {\n    alicloud = {\n      source  = \"aliyun/alicloud\"\n    }\n  }\n}\n";
        let hover = hover(&doc(text), at(text, "alicloud =")).unwrap();
        assert!(hover.markdown.contains("`alicloud`"));
        assert!(hover.markdown.contains("aliyun/alicloud"));
    }

    #[test]
    fn provider_block_label_hover_uses_required_providers_source() {
        let text = "terraform {\n  required_providers {\n    alicloud = {\n      source = \"aliyun/alicloud\"\n    }\n  }\n}\nprovider \"alicloud\" {\n  region = \"cn-hangzhou\"\n}\n";
        let hover = hover(&doc(text), at(text, "\"alicloud\" {")).unwrap();
        assert!(hover.markdown.contains("`alicloud`"));
        assert!(hover.markdown.contains("registry.terraform.io/providers/aliyun/alicloud"));
    }

    #[test]
    fn module_source_hover_links_registry_or_local() {
        let registry = "module \"vpc\" {\n  source = \"terraform-aws-modules/vpc/aws\"\n}\n";
        let registry_hover = hover(&doc(registry), at(registry, "terraform-aws-modules/vpc/aws")).unwrap();
        assert!(registry_hover.markdown.contains("registry.terraform.io/modules/terraform-aws-modules/vpc/aws"));
        let local = "module \"sub\" {\n  source = \"./modules/sub\"\n}\n";
        let local_hover = hover(&doc(local), at(local, "./modules/sub")).unwrap();
        assert!(local_hover.markdown.contains("Local module"));
    }

    #[test]
    fn required_providers_block_keyword_has_docs() {
        let text = "terraform {\n  required_providers {\n  }\n}\n";
        let hover = hover(&doc(text), at(text, "required_providers")).unwrap();
        assert!(
            hover
                .markdown
                .contains("What provider version to use within this configuration and where to source it from")
        );
    }

    #[test]
    fn matches_vscode_hover_wording_for_blocks_and_provider_entry_keys() {
        let text = "terraform {\n  required_version = \"~> 1.14\"\n  required_providers {\n    alicloud = {\n      source  = \"aliyun/alicloud\"\n      version = \"~> 1.220\"\n    }\n    kubernetes = {\n      source  = \"hashicorp/kubernetes\"\n      version = \"~> 2.30\"\n    }\n  }\n}\n\nlocals {\n  name = \"forum\"\n}\n";
        let locals = hover(&doc(text), at(text, "locals")).unwrap();
        assert!(locals.markdown.contains(
            "Local values assigning names to expressions, so you can use these multiple times without repetition"
        ));
        let required = hover(&doc(text), at(text, "required_providers")).unwrap();
        assert!(
            required
                .markdown
                .contains("What provider version to use within this configuration and where to source it from")
        );
        let source = hover(&doc(text), at(text, "source  =")).unwrap();
        assert!(source.markdown.contains("The global source address for the provider you intend to use"));
        let version_at = text.find("version = \"~> 1.220\"").unwrap() + 3;
        let version = hover(&doc(text), text::position(text, version_at)).unwrap();
        assert!(version.markdown.contains("Version constraint specifying which subset of available provider versions"));
    }

    #[test]
    fn default_hover_only_complements_what_terraform_ls_leaves_out() {
        let text = "terraform {\n  required_providers {\n    alicloud = {\n      source = \"aliyun/alicloud\"\n    }\n  }\n}\nlocals {\n  x = merge({ a = 1 }, { b = 2 })\n}\n";
        assert!(hover_with_options(&doc(text), at(text, "locals"), false).is_none());
        assert!(hover_with_options(&doc(text), at(text, "merge"), false).is_none());
        assert!(hover_with_options(&doc(text), at(text, "terraform"), false).is_none());
        // Source addresses and provider labels are still documented.
        let source = hover_with_options(&doc(text), at(text, "aliyun/alicloud"), false).unwrap();
        assert!(source.markdown.contains("registry.terraform.io/providers/aliyun/alicloud"));
        let local = hover_with_options(&doc(text), at(text, "alicloud ="), false).unwrap();
        assert!(local.markdown.contains("Provider `alicloud`"));
        // Opting into offline docs restores the built-in documentation.
        let locals = hover_with_options(&doc(text), at(text, "locals"), true).unwrap();
        assert!(locals.markdown.contains("Local values assigning names to expressions"));
        let merge = hover_with_options(&doc(text), at(text, "merge"), true).unwrap();
        assert!(merge.markdown.contains("merge(map1, map2, ...)"));
    }

    #[test]
    fn only_runs_for_terraform_like_languages() {
        let mut other = doc("x = merge(a, b)\n");
        other.language = "python".into();
        assert!(hover(&other, at(&other.text, "merge")).is_none());
    }
}
