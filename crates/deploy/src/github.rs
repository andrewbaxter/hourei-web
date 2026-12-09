//! Posting the deployment diff to the pull request, from GitHub Actions.
//!
//! One comment per pull request, found by a marker on its first line and edited on
//! later runs, so the conversation shows the current diff only. Uses the variables
//! Actions sets (`GITHUB_API_URL`, `GITHUB_REPOSITORY`, `GITHUB_EVENT_PATH`) and
//! the workflow's `GITHUB_TOKEN`.
use {
    adastra::{
        Action,
        Change,
        DiffReport,
        Value as DeployValue,
    },
    anyhow::{
        Result,
        anyhow,
    },
    std::fmt::Write,
};

pub const MARKER: &str = "<!-- horei-deploy-diff -->";

pub fn env(name: &str) -> Result<String> {
    return std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| anyhow!("{name} is not set (only GitHub Actions can comment)"));
}

fn who(node: &adastra::NodeId, descriptor: &str) -> String {
    return if descriptor.is_empty() {
        node.to_string()
    } else {
        format!("{node} ({descriptor})")
    };
}

fn show_value(out: &mut String, sign: char, label: &str, value: &DeployValue) {
    let rendered = serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string());
    for (i, line) in rendered.lines().enumerate() {
        if i == 0 {
            writeln!(out, "{sign}   {label}: {line}").unwrap();
        } else {
            writeln!(out, "{sign}   {line}").unwrap();
        }
    }
}

fn show_changes(out: &mut String, changes: &[Change]) {
    for change in changes {
        let path = if change.path.is_empty() {
            "<root>".to_string()
        } else {
            change.path.to_string()
        };
        if let Some(before) = &change.before {
            show_value(out, '-', &path, before);
        }
        if let Some(after) = &change.after {
            show_value(out, '+', &path, after);
        }
    }
}

pub(crate) fn render(report: &DiffReport) -> String {
    if report.is_empty() {
        return "no changes\n".into();
    }
    let mut out = String::new();
    for action in &report.actions {
        if !out.is_empty() {
            out.push('\n');
        }
        {
            let out: &mut String = &mut out;
            match action {
                Action::Create { node, descriptor, inputs, changes, replaces: None, forced: false } if
                    changes.is_empty() => {
                    writeln!(out, "+ create {}", who(node, descriptor)).unwrap();
                    show_value(out, '+', "inputs", inputs);
                },
                Action::Create { node, descriptor, changes, replaces, forced, .. } => {
                    write!(out, "  replace {}", who(node, descriptor)).unwrap();
                    if let Some(instance) = replaces {
                        write!(out, "{instance}").unwrap();
                    }
                    if *forced {
                        write!(out, " (forced)").unwrap();
                    }
                    writeln!(out).unwrap();
                    show_changes(out, changes);
                },
                Action::Update { node, descriptor, instance, changes, .. } => {
                    writeln!(out, "  update {}{instance}", who(node, descriptor)).unwrap();
                    show_changes(out, changes);
                },
                Action::Delete { node, descriptor, instance } => writeln!(
                    out,
                    "- delete {}{instance}",
                    who(node, descriptor)
                ).unwrap(),
                Action::Forget { node, descriptor } => {
                    writeln!(out, "- forget {}", who(node, descriptor)).unwrap()
                },
            }
        }
    }
    return out;
}

/// The comment body for a diff report.
pub fn body(report: &DiffReport) -> String {
    let at = match std::env::var("GITHUB_SHA") {
        Ok(sha) if !sha.is_empty() => format!(", at `{}`", &sha[..sha.len().min(12)]),
        _ => String::new(),
    };
    format!(
        "{MARKER}\n### Deployment diff\n\nAgainst the sanitized production state{at}.\n\n```diff\n{}\n```\n",
        render(report).trim_end()
    )
}

#[cfg(test)]
mod tests {
    use {
        adastra::{
            InstanceId,
            NodeId,
            value::Path,
        },
        serde_json::json,
        super::*,
    };

    #[test]
    fn renders_one_diff_line_per_value_and_change() {
        let report = DiffReport { actions: vec![Action::Create {
            node: NodeId::new("create"),
            descriptor: "Cloud Run".into(),
            inputs: json!({
                "name": "horei",
                "template": {
                    "max": 3
                }
            }).into(),
            changes: vec![],
            replaces: None,
            forced: false,
        }, Action::Update {
            node: NodeId::new("update"),
            descriptor: String::new(),
            instance: InstanceId(7),
            inputs: DeployValue::Null,
            changes: vec![Change {
                path: Path::from(["template", "image"]),
                before: Some("old".into()),
                after: Some("new".into()),
                sensitive: false,
            }, Change {
                path: Path::from(["template", "removed"]),
                before: Some(true.into()),
                after: None,
                sensitive: false,
            }, Change {
                path: Path::from(["template", "added"]),
                before: None,
                after: Some(3.into()),
                sensitive: false,
            }],
        }, Action::Delete {
            node: NodeId::new("delete"),
            descriptor: String::new(),
            instance: InstanceId(8),
        }] };
        assert_eq!(render(&report), r#"+ create create (Cloud Run)
+   inputs: {
+     "name": "horei",
+     "template": {
+       "max": 3
+     }
+   }

  update update#7
-   template/image: "old"
+   template/image: "new"
-   template/removed: true
+   template/added: 3

- delete delete#8
"#);
        assert!(body(&report).contains("```diff\n+ create"));
    }

    #[test]
    fn renders_a_clean_plan() {
        assert_eq!(render(&DiffReport::default()), "no changes\n");
    }
}
