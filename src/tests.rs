use super::*;
use crate::util::{project_tf_files, terminal_key};
use openidea_plugin::mock::MockHost;
use openidea_plugin::views::Body;
use openidea_plugin::{Error, Severity};
use serde_json::{Value, json};

fn plan_json() -> String {
    json!({
        "format_version": "1.2",
        "terraform_version": "1.9.8",
        "resource_changes": [{
            "address": "terraform_data.network",
            "mode": "managed", "type": "terraform_data", "name": "network",
            "provider_name": "terraform.io/builtin/terraform",
            "change": {"actions": ["create"], "before": null, "after": {"input": "x"}, "after_unknown": {"id": true}}
        }],
        "configuration": {
            "root_module": {
                "resources": [{
                    "address": "terraform_data.network", "mode": "managed",
                    "type": "terraform_data", "name": "network", "expressions": {}
                }]
            }
        }
    })
    .to_string()
}

fn host_with_project() -> MockHost {
    let host = MockHost::install().with_capabilities(&[
        "project.read",
        "storage",
        "editor.read",
        "events",
        "process:terraform",
    ]);
    host.set_project_root(Some("/project"));
    host
}

fn open_root_editor(host: &MockHost) {
    host.open_editor("/project/main.tf", "terraform", "resource \"terraform_data\" \"x\" {}\n", &[(0, 0, 0, 0)]);
}

#[test]
fn explorer_lists_modules_and_providers() {
    let host = host_with_project();
    host.add_file(
        "/project/main.tf",
        "terraform { required_providers { aws = { source = \"hashicorp/aws\", version = \"~> 5.0\" } } }\nprovider \"aws\" {}\nmodule \"vpc\" { source = \"./modules/vpc\" }\n",
    );
    host.add_file("/project/modules/vpc/main.tf", "resource \"aws_vpc\" \"main\" {}\n");
    let mut plugin = TerraformTools::default();
    let view = plugin.render(EXPLORER_VIEW, None, &host.invocation()).unwrap();
    let Body::Tree(items) = view.body else { panic!("expected tree") };
    let labels: Vec<(&str, Option<&str>)> =
        items.iter().map(|item| (item.label.as_str(), item.parent.as_deref())).collect();
    assert!(labels.contains(&("Modules & environments", None)));
    assert!(labels.contains(&(".", Some("sec:modules"))));
    assert!(labels.contains(&("modules/vpc", Some("sec:modules"))));
    assert!(labels.contains(&("vpc", Some("dir:0"))));
    assert!(labels.contains(&("Providers", None)));
    assert!(labels.contains(&("aws", Some("sec:providers"))));

    // Clicking the local module opens its main.tf; clicking the provider opens docs.
    plugin.handle(EXPLORER_VIEW, ViewEvent::Activate("m:0:0".into()), &host.invocation()).unwrap();
    assert_eq!(host.opened_locations(), vec![("modules/vpc/main.tf".to_string(), 0, 0)]);
    plugin.handle(EXPLORER_VIEW, ViewEvent::Activate("p:0".into()), &host.invocation()).unwrap();
    assert_eq!(
        host.opened_urls(),
        vec!["https://registry.terraform.io/providers/hashicorp/aws/latest/docs".to_string()]
    );
}

#[test]
fn project_scan_skips_installed_modules() {
    let host = host_with_project();
    host.add_file("main.tf", "module \"vpc\" { source = \"registry\" }\n");
    host.add_file(".terraform/modules/vpc/main.tf", "module \"nested\" { source = \"../x\" }\n");
    let project = host.invocation().project().unwrap();
    let files = project_tf_files(&project);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].0, "main.tf");
}

#[test]
fn explorer_collapses_sections() {
    let host = host_with_project();
    host.add_file("/project/main.tf", "module \"vpc\" { source = \"./modules/vpc\" }\n");
    let mut plugin = TerraformTools::default();
    let count = |p: &mut TerraformTools| match p.render(EXPLORER_VIEW, None, &host.invocation()).unwrap().body {
        Body::Tree(items) => items.len(),
        _ => 0,
    };
    assert_eq!(count(&mut plugin), 3);
    plugin.handle(EXPLORER_VIEW, ViewEvent::Collapse("sec:modules".into()), &host.invocation()).unwrap();
    assert_eq!(count(&mut plugin), 1);
    assert_eq!(host.refreshed_views(), vec![EXPLORER_VIEW.to_string()]);
    plugin.handle(EXPLORER_VIEW, ViewEvent::Expand("sec:modules".into()), &host.invocation()).unwrap();
    assert_eq!(count(&mut plugin), 3);
}

#[test]
fn bug_report_opens_a_prefilled_issue() {
    let host = host_with_project();
    host.on_process("terraform", |args, _| {
        assert_eq!(args, ["version"]);
        Ok(openidea_plugin::ProcessOutput {
            status: Some(0),
            stdout: "Terraform v1.14.0\non darwin_arm64\n".into(),
            stderr: String::new(),
        })
    });
    host.declare_secret("unused");
    host.answer_next_prompt(Some(&["completion is empty \"in providers\""]));
    let mut plugin = TerraformTools::default();
    plugin.run_command("bug-report", &host.invocation(), None).unwrap();
    let urls = host.opened_urls();
    assert_eq!(urls.len(), 1);
    let url = &urls[0];
    assert!(url.starts_with("https://github.com/l0ng-ai/openidea/issues/new?title="));
    assert!(url.contains("Terraform%20v1.14.0"));
    assert!(url.contains("completion%20is%20empty"));
}

#[test]
fn activation_shows_an_actionable_hint_once() {
    let host = host_with_project();
    host.set_declared_commands(&["plan-visualize", "visualize"]);
    let mut plugin = TerraformTools::default();
    plugin.activate(&host.context("jackiesre721.terraform")).unwrap();
    let hints = host.notifications_with_actions();
    assert_eq!(hints.len(), 1);
    assert_eq!(hints[0].notification.title, "Terraform Tools is ready");
    let commands: Vec<&str> = hints[0].actions.iter().map(|a| a.command.as_str()).collect();
    assert_eq!(commands, ["plan-visualize", "visualize"]);
    // Activating again inside the throttle window stays quiet.
    plugin.activate(&host.context("jackiesre721.terraform")).unwrap();
    assert_eq!(host.notifications_with_actions().len(), 1);
}

#[test]
fn plan_scopes_to_active_module_directory() {
    let host = host_with_project();
    host.add_file("/project/environments/dev/main.tf", "resource \"terraform_data\" \"network\" {}\n");
    host.add_file("environments/dev/.openidea.tfplan", "binary plan placeholder");
    host.on_process("terraform", |args, _| {
        assert_eq!(args, ["-chdir=environments/dev", "show", "-json", ".openidea.tfplan"]);
        Ok(openidea_plugin::ProcessOutput { status: Some(0), stdout: plan_json(), stderr: String::new() })
    });
    host.open_editor(
        "/project/environments/dev/main.tf",
        "terraform",
        "resource \"terraform_data\" \"network\" {}\n",
        &[(0, 0, 0, 0)],
    );
    let mut plugin = TerraformTools::default();
    plugin.run_command("plan-visualize", &host.invocation(), None).unwrap();
    let key = terminal_key(TERM_PLAN, "environments/dev");
    let exited = host.finish_terminal(&key).expect("module plan terminal opened");
    plugin.handle_events(&[exited], &host.invocation());
    let messages = host.view_messages();
    let model_msg = messages
        .iter()
        .find(|(view, text)| view == ARCH_VIEW && text.contains("\"type\":\"model\""))
        .expect("model message posted");
    let value: Value = serde_json::from_str(&model_msg.1).unwrap();
    assert_eq!(value["model"]["planFile"], "environments/dev/.openidea.tfplan");
    assert_eq!(value["model"]["nodes"][0]["file"], "environments/dev/main.tf");
}

#[test]
fn validate_in_module_resolves_diagnostic_paths() {
    let host = host_with_project();
    host.add_file("/project/environments/dev/main.tf", "resource \"terraform_data\" \"x\" {}\n");
    host.open_editor("/project/environments/dev/main.tf", "terraform", "", &[(0, 0, 0, 0)]);
    host.on_process("terraform", |args, _| {
        assert_eq!(args, ["-chdir=environments/dev", "validate", "-json"]);
        Ok(openidea_plugin::ProcessOutput {
            status: Some(1),
            stdout: json!({
                "valid": false,
                "diagnostics": [{
                    "severity": "error",
                    "summary": "Reference to undeclared resource",
                    "detail": "Missing resource.",
                    "range": {
                        "filename": "main.tf",
                        "start": {"line": 2, "column": 3},
                        "end": {"line": 2, "column": 8}
                    }
                }]
            })
            .to_string(),
            stderr: String::new(),
        })
    });
    let mut plugin = TerraformTools::default();
    plugin.run_command("validate", &host.invocation(), None).unwrap();
    let diagnostics = host.diagnostics();
    let items = diagnostics.get("/project/environments/dev/main.tf").expect("module diagnostics");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].range.start.line, 1);
}

#[test]
fn plan_command_opens_terminal_and_event_loads_model() {
    let host = host_with_project();
    host.add_file("/project/main.tf", "resource \"terraform_data\" \"network\" {}\n");
    host.open_editor("/project/main.tf", "terraform", "resource \"terraform_data\" \"network\" {}\n", &[(0, 0, 0, 0)]);
    host.add_file(".openidea.tfplan", "binary plan placeholder");
    host.on_process("terraform", |args, _| {
        assert_eq!(args, ["show", "-json", ".openidea.tfplan"]);
        Ok(openidea_plugin::ProcessOutput { status: Some(0), stdout: plan_json(), stderr: String::new() })
    });
    let mut plugin = TerraformTools::default();
    plugin.run_command("plan-visualize", &host.invocation(), None).unwrap();
    assert_eq!(host.revealed_views(), vec![ARCH_VIEW.to_string()]);

    let exited = host.finish_terminal(TERM_PLAN).expect("plan terminal opened");
    plugin.handle_events(&[exited], &host.invocation());
    let messages = host.view_messages();
    let model_msg = messages
        .iter()
        .find(|(view, text)| view == ARCH_VIEW && text.contains("\"type\":\"model\""))
        .expect("model message posted");
    let value: Value = serde_json::from_str(&model_msg.1).unwrap();
    assert_eq!(value["model"]["nodes"][0]["address"], "terraform_data.network");
    assert_eq!(value["model"]["nodes"][0]["file"], "main.tf");
    assert_eq!(value["model"]["summary"]["create"], 1);
}

#[test]
fn ready_message_reloads_saved_plan_from_disk() {
    let host = host_with_project();
    host.add_file(".openidea.tfplan", "binary plan placeholder");
    host.on_process("terraform", |args, _| {
        assert_eq!(args, ["show", "-json", ".openidea.tfplan"]);
        Ok(openidea_plugin::ProcessOutput { status: Some(0), stdout: plan_json(), stderr: String::new() })
    });
    let mut plugin = TerraformTools::default();
    plugin.handle(ARCH_VIEW, ViewEvent::Message(json!({"op": "ready"}).to_string()), &host.invocation()).unwrap();
    let messages = host.view_messages();
    assert!(messages.iter().any(|(_, text)| text.contains("\"type\":\"init\"")));
    assert!(messages.iter().any(|(_, text)| text.contains("\"type\":\"model\"")));
}

#[test]
fn ready_message_without_plan_is_empty() {
    let host = host_with_project();
    let mut plugin = TerraformTools::default();
    plugin.handle(ARCH_VIEW, ViewEvent::Message(json!({"op": "ready"}).to_string()), &host.invocation()).unwrap();
    assert!(host.view_messages().iter().any(|(_, text)| text.contains("\"type\":\"empty\"")));
}

#[test]
fn open_message_opens_location_and_rejects_traversal() {
    let host = host_with_project();
    let mut plugin = TerraformTools::default();
    plugin
        .handle(
            ARCH_VIEW,
            ViewEvent::Message(json!({"op": "open", "file": "modules/vpc/main.tf", "line": 12}).to_string()),
            &host.invocation(),
        )
        .unwrap();
    plugin
        .handle(
            ARCH_VIEW,
            ViewEvent::Message(json!({"op": "open", "file": "../secret.tf", "line": 0}).to_string()),
            &host.invocation(),
        )
        .unwrap();
    assert_eq!(host.opened_locations(), vec![("modules/vpc/main.tf".to_string(), 12, 0)]);
}

#[test]
fn validate_publishes_diagnostics_in_problems() {
    let host = host_with_project();
    open_root_editor(&host);
    host.add_file("/project/main.tf", "resource \"terraform_data\" \"x\" {}\n");
    host.on_process("terraform", |args, _| {
        assert_eq!(args, ["validate", "-json"]);
        Ok(openidea_plugin::ProcessOutput {
            status: Some(1),
            stdout: json!({
                "format_version": "1.0",
                "valid": false,
                "error_count": 1,
                "warning_count": 0,
                "diagnostics": [{
                    "severity": "error",
                    "summary": "Reference to undeclared input variable",
                    "detail": "An input variable with the name \"missing_var\" has not been declared.",
                    "range": {
                        "filename": "main.tf",
                        "start": {"line": 6, "column": 11},
                        "end": {"line": 6, "column": 26}
                    }
                }]
            })
            .to_string(),
            stderr: String::new(),
        })
    });
    let mut plugin = TerraformTools::default();
    plugin.run_command("validate", &host.invocation(), None).unwrap();
    let diagnostics = host.diagnostics();
    let items = diagnostics.get("/project/main.tf").expect("diagnostics for main.tf");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].severity, Severity::Error);
    assert_eq!(items[0].range.start.line, 5);
    assert_eq!(items[0].range.start.character, 10);
    assert_eq!(items[0].range.end.line, 5);
    assert_eq!(items[0].range.end.character, 25);
    assert_eq!(items[0].source.as_deref(), Some("terraform validate"));
    assert!(items[0].message.contains("Reference to undeclared input variable"));
}

#[test]
fn fmt_targets_open_terraform_file_or_recursive() {
    let host = host_with_project();
    host.on_process("terraform", |args, _| {
        if args == ["fmt", "-recursive"] {
            Ok(openidea_plugin::ProcessOutput { status: Some(0), stdout: "main.tf\n".into(), stderr: String::new() })
        } else {
            assert_eq!(args, ["fmt", "modules/vpc/main.tf"]);
            Ok(openidea_plugin::ProcessOutput {
                status: Some(0),
                stdout: "modules/vpc/main.tf\n".into(),
                stderr: String::new(),
            })
        }
    });
    let mut plugin = TerraformTools::default();
    plugin.run_command("fmt", &host.invocation(), None).unwrap();
    host.open_editor("/project/modules/vpc/main.tf", "terraform", "", &[(0, 0, 0, 0)]);
    plugin.run_command("fmt", &host.invocation(), None).unwrap();
    let runs = host.process_runs();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].args, ["fmt", "-recursive"]);
    assert_eq!(runs[1].args, ["fmt", "modules/vpc/main.tf"]);
}

#[test]
fn outputs_open_read_only_json_tab() {
    let host = host_with_project();
    open_root_editor(&host);
    host.on_process("terraform", |args, _| {
        assert_eq!(args, ["output", "-json"]);
        Ok(openidea_plugin::ProcessOutput {
            status: Some(0),
            stdout: r#"{"web_id":{"value":"abc","type":"string","sensitive":false}}"#.into(),
            stderr: String::new(),
        })
    });
    let mut plugin = TerraformTools::default();
    plugin.run_command("output", &host.invocation(), None).unwrap();
    let runs = host.process_runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].args, ["output", "-json"]);
}

#[test]
fn apply_confirms_before_opening_terminal() {
    let host = host_with_project();
    open_root_editor(&host);
    host.add_file(".openidea.tfplan", "binary");
    let mut plugin = TerraformTools::default();
    host.answer_next_prompt(None);
    let err = plugin.run_command("apply", &host.invocation(), None).unwrap_err();
    assert_eq!(err, Error::Cancelled);
    assert!(host.finish_terminal(TERM_APPLY).is_none());

    host.answer_next_prompt(Some(&["yes"]));
    plugin.run_command("apply", &host.invocation(), None).unwrap();
    assert!(host.finish_terminal(TERM_APPLY).is_some());
}

#[test]
fn workspace_new_rejects_unsafe_names() {
    let host = host_with_project();
    open_root_editor(&host);
    let mut plugin = TerraformTools::default();
    host.answer_next_prompt(Some(&["--auto-approve"]));
    let err = plugin.run_command("workspace-new", &host.invocation(), None).unwrap_err();
    assert!(matches!(err, Error::Invalid(_)));
    host.answer_next_prompt(Some(&["staging"]));
    host.on_process("terraform", |args, _| {
        assert_eq!(args, ["workspace", "new", "staging"]);
        Ok(openidea_plugin::ProcessOutput { status: Some(0), stdout: "Created".into(), stderr: String::new() })
    });
    plugin.run_command("workspace-new", &host.invocation(), None).unwrap();
}

#[test]
fn missing_cli_permission_has_actionable_message() {
    let host = MockHost::install().with_capabilities(&["project.read", "storage", "editor.read", "events"]);
    host.set_project_root(Some("/project"));
    open_root_editor(&host);
    let mut plugin = TerraformTools::default();
    let err = plugin.run_command("plan", &host.invocation(), None).unwrap_err();
    let Error::Failed(message) = err else { panic!("expected Failed, got {err:?}") };
    assert!(message.contains("process:terraform"));
}

#[test]
fn status_bar_shows_active_module_and_menu() {
    let host = host_with_project();
    host.add_file("/project/environments/dev/main.tf", "resource \"terraform_data\" \"x\" {}\n");
    host.add_dir("environments/dev/.terraform");
    host.open_editor("/project/environments/dev/main.tf", "terraform", "", &[(0, 0, 0, 0)]);
    let mut plugin = TerraformTools::default();
    plugin.handle_events(&[], &host.invocation());
    let items = host.status_items();
    let status = items.get("terraform").expect("status bar item");
    assert!(status.text.contains("environments/dev"), "{}", status.text);
    assert!(status.text.contains("ws default"), "{}", status.text);
    assert!(status.text.contains("· initialized ·"), "{}", status.text);
    assert!(status.text.contains("no plan"), "{}", status.text);
    let menu = host.status_menu("terraform");
    let commands: Vec<&str> = menu
        .iter()
        .filter_map(|entry| match entry {
            openidea_plugin::StatusMenuEntry::Action { command, .. } => Some(command.as_str()),
            _ => None,
        })
        .collect();
    assert!(commands.contains(&"plan-visualize"));
    assert!(commands.contains(&"apply"));
    assert!(commands.contains(&"init-current"));
}

#[test]
fn module_commands_ask_for_a_target_without_an_active_file() {
    let host = host_with_project();
    host.add_file("/project/environments/dev/main.tf", "resource \"terraform_data\" \"x\" {}\n");
    host.add_file("/project/prod/main.tf", "resource \"terraform_data\" \"y\" {}\n");
    let mut plugin = TerraformTools::default();
    host.answer_next_prompt(Some(&["prod"]));
    plugin.run_command("plan", &host.invocation(), None).unwrap();
    let key = terminal_key(TERM_PLAN, "prod");
    assert!(host.finish_terminal(&key).is_some());
}

#[test]
fn module_commands_cancel_when_target_picker_is_dismissed() {
    let host = host_with_project();
    host.add_file("/project/prod/main.tf", "resource \"terraform_data\" \"y\" {}\n");
    let mut plugin = TerraformTools::default();
    host.answer_next_prompt(None);
    let err = plugin.run_command("plan", &host.invocation(), None).unwrap_err();
    assert_eq!(err, Error::Cancelled);
}

#[test]
fn apply_prompt_names_target_workspace_and_plan_state() {
    let state = status::ModuleState {
        module_rel: "environments/dev".into(),
        workspace: "staging".into(),
        initialized: true,
        has_plan: true,
        plan_modified: None,
        plan_stale: true,
    };
    let prompt = commands::apply_prompt("environments/dev", true, None, &state, false);
    assert!(prompt.contains("Target module: environments/dev"));
    assert!(prompt.contains("Workspace: staging"));
    assert!(prompt.contains("stale"));
    let zh = commands::apply_prompt("environments/dev", true, None, &state, true);
    assert!(zh.contains("目标模块: environments/dev"));
    assert!(zh.contains("已过期"));
}

#[test]
fn destroy_requires_the_typed_module_name() {
    let host = host_with_project();
    open_root_editor(&host);
    let mut plugin = TerraformTools::default();
    host.answer_next_prompt(Some(&["yes"]));
    host.answer_next_prompt(Some(&["wrong"]));
    let err = plugin.run_command("destroy", &host.invocation(), None).unwrap_err();
    assert!(matches!(err, Error::Failed(_)));
    assert!(host.finish_terminal(TERM_DESTROY).is_none());

    host.answer_next_prompt(Some(&["yes"]));
    host.answer_next_prompt(Some(&["project"]));
    plugin.run_command("destroy", &host.invocation(), None).unwrap();
    assert!(host.finish_terminal(TERM_DESTROY).is_some());
}

#[test]
fn health_checks_cli_init_workspace_plan_and_validate() {
    let host = host_with_project();
    host.add_file("/project/main.tf", "resource \"terraform_data\" \"x\" {}\n");
    host.add_file(".terraform.lock.hcl", "# lock\n");
    host.add_file(".terraform/terraform.tfstate", r#"{"backend":{"type":"s3"}}"#);
    open_root_editor(&host);
    host.on_process("terraform", |args, _| {
        if args == ["version", "-json"] {
            Ok(openidea_plugin::ProcessOutput {
                status: Some(0),
                stdout: r#"{"terraform_version":"1.9.8"}"#.into(),
                stderr: String::new(),
            })
        } else if args == ["validate", "-json"] {
            Ok(openidea_plugin::ProcessOutput {
                status: Some(0),
                stdout: r#"{"valid":true,"error_count":0,"warning_count":0,"diagnostics":[]}"#.into(),
                stderr: String::new(),
            })
        } else {
            panic!("unexpected terraform args: {args:?}");
        }
    });
    let mut plugin = TerraformTools::default();
    plugin.run_command("health", &host.invocation(), None).unwrap();
    let runs = host.process_runs();
    assert_eq!(runs.len(), 2);
    assert!(runs.iter().any(|run| run.args == ["version", "-json"]));
    assert!(runs.iter().any(|run| run.args == ["validate", "-json"]));
}

#[test]
fn health_skips_validate_when_module_is_not_initialized() {
    let host = host_with_project();
    host.add_file("/project/main.tf", "resource \"terraform_data\" \"x\" {}\n");
    open_root_editor(&host);
    host.on_process("terraform", |args, _| {
        assert_eq!(args, ["version", "-json"]);
        Ok(openidea_plugin::ProcessOutput {
            status: Some(0),
            stdout: r#"{"terraform_version":"1.9.8"}"#.into(),
            stderr: String::new(),
        })
    });
    let mut plugin = TerraformTools::default();
    plugin.run_command("health", &host.invocation(), None).unwrap();
    assert_eq!(host.process_runs().len(), 1);
}

#[test]
fn outputs_redacts_sensitive_values() {
    let (content, hidden) = commands::redact_outputs(
        r#"{"password":{"sensitive":true,"type":"string","value":"s3cr3t"},"region":{"sensitive":false,"type":"string","value":"us-east-1"}}"#,
    );
    assert_eq!(hidden, 1);
    assert!(!content.contains("s3cr3t"), "{content}");
    assert!(content.contains("(sensitive value hidden)"), "{content}");
    assert!(content.contains("us-east-1"), "{content}");
    assert_eq!(commands::redact_outputs("not json").1, 0);
}

#[test]
fn plan_gitignore_covers_root_and_module_patterns() {
    let host = host_with_project();
    let project = host.invocation().project().unwrap();
    assert!(!plan_is_gitignored(&project, ""));

    host.add_file(".gitignore", "*.tfplan\n");
    assert!(plan_is_gitignored(&project, ""));
    assert!(plan_is_gitignored(&project, "environments/dev"));

    let host = host_with_project();
    host.add_file("environments/dev/.gitignore", ".openidea.tfplan\n");
    let project = host.invocation().project().unwrap();
    assert!(plan_is_gitignored(&project, "environments/dev"));
    assert!(!plan_is_gitignored(&project, "environments/prod"));

    let host = host_with_project();
    host.add_file(".gitignore", "# comment\n!keep\n.openidea.tfplan\n");
    let project = host.invocation().project().unwrap();
    assert!(plan_is_gitignored(&project, ""));
}

#[test]
fn plan_impact_report_lists_summary_destructive_changes_and_details() {
    let value: Value = serde_json::from_str(&plan_json()).unwrap();
    let model = plan::build(&value, &plan::SourceIndex::default(), "environments/dev/.openidea.tfplan", 1_700_000_000);
    let state = status::ModuleState {
        module_rel: "environments/dev".into(),
        workspace: "staging".into(),
        initialized: true,
        has_plan: true,
        plan_modified: None,
        plan_stale: true,
    };
    let zh = report::impact_report(&model, "environments/dev", "infra", &state, true);
    assert!(zh.contains("environments/dev"), "{zh}");
    assert!(zh.contains("staging"), "{zh}");
    assert!(zh.contains("terraform_data.network"), "{zh}");
    assert!(zh.contains("计划影响报告"), "{zh}");
    assert!(zh.contains("已过期"), "{zh}");

    let en = report::impact_report(&model, "environments/dev", "infra", &state, false);
    assert!(en.contains("Terraform plan impact report"), "{en}");
    assert!(en.contains("Workspace") && en.contains("stale"), "{en}");
    assert!(en.contains("terraform_data.network"), "{en}");
}

#[test]
fn plan_report_command_reads_the_saved_plan() {
    let host = host_with_project();
    host.add_file("/project/main.tf", "resource \"terraform_data\" \"network\" {}\n");
    host.add_file(".openidea.tfplan", "binary");
    open_root_editor(&host);
    host.on_process("terraform", |args, _| {
        assert_eq!(args, ["show", "-json", ".openidea.tfplan"]);
        Ok(openidea_plugin::ProcessOutput { status: Some(0), stdout: plan_json(), stderr: String::new() })
    });
    let mut plugin = TerraformTools::default();
    plugin.run_command("plan-report", &host.invocation(), None).unwrap();
    assert_eq!(host.process_runs().len(), 1);
}

#[test]
fn explorer_maps_environments_with_workspace_and_plan_state() {
    let host = host_with_project();
    host.add_file(
        "environments/dev/main.tf",
        "resource \"terraform_data\" \"x\" {}\nmodule \"rds\" { source = \"./rds\" }\n",
    );
    host.add_file("environments/dev/.terraform/environment", "staging\n");
    host.add_file("environments/dev/.openidea.tfplan", "binary");
    host.add_file("environments/dev/rds/main.tf", "resource \"terraform_data\" \"db\" {}\n");
    let mut plugin = TerraformTools::default();
    let view = plugin.render(EXPLORER_VIEW, None, &host.invocation()).unwrap();
    let Body::Tree(items) = view.body else { panic!("expected tree") };
    let dev = items.iter().find(|item| item.key == "dir:0").expect("dev directory");
    assert_eq!(dev.label, "environments/dev");
    let detail = dev.detail.as_deref().unwrap_or("");
    assert!(detail.contains("ws staging"), "{detail}");
    assert!(detail.contains("initialized"), "{detail}");
    assert!(detail.contains("plan ready"), "{detail}");
    assert!(detail.contains("1 resources"), "{detail}");
    let child = items.iter().find(|item| item.key == "m:0:0").expect("module call");
    assert_eq!(child.parent.as_deref(), Some("dir:0"));
}

#[test]
fn quiet_setting_suppresses_info_notifications_but_not_warnings() {
    let host = host_with_project();
    host.set_setting("notifications.quiet", "true");
    let mut plugin = TerraformTools::default();
    plugin.activate(&host.context("jackiesre721.terraform")).unwrap();
    assert!(host.notifications_with_actions().is_empty());
    crate::util::notify(openidea_plugin::NotificationLevel::Warning, "Terraform", "still visible");
    assert_eq!(host.notifications().len(), 1);
}
