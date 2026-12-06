//! Posting the deployment diff to the pull request, from GitHub Actions.
//!
//! One comment per pull request, found by a marker on its first line and
//! edited on later runs, so the conversation shows the current diff only.
//! Uses the variables Actions sets (`GITHUB_API_URL`, `GITHUB_REPOSITORY`,
//! `GITHUB_EVENT_PATH`) and the workflow's `GITHUB_TOKEN`.

use adastra::{Action, Change, DiffReport, Value as DeployValue};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::fmt::Write;

const MARKER: &str = "<!-- horei-deploy-diff -->";

fn env(name: &str) -> Result<String> {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| anyhow!("{name} is not set (only GitHub Actions can comment)"))
}

fn who(node: &adastra::NodeId, descriptor: &str) -> String {
    if descriptor.is_empty() {
        node.to_string()
    } else {
        format!("{node} ({descriptor})")
    }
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

fn show_action(out: &mut String, action: &Action) {
    match action {
        Action::Create {
            node,
            descriptor,
            inputs,
            changes,
            replaces: None,
            forced: false,
        } if changes.is_empty() => {
            writeln!(out, "+ create {}", who(node, descriptor)).unwrap();
            show_value(out, '+', "inputs", inputs);
        }
        Action::Create {
            node,
            descriptor,
            changes,
            replaces,
            forced,
            ..
        } => {
            write!(out, "  replace {}", who(node, descriptor)).unwrap();
            if let Some(instance) = replaces {
                write!(out, "{instance}").unwrap();
            }
            if *forced {
                write!(out, " (forced)").unwrap();
            }
            writeln!(out).unwrap();
            show_changes(out, changes);
        }
        Action::Update {
            node,
            descriptor,
            instance,
            changes,
            ..
        } => {
            writeln!(out, "  update {}{instance}", who(node, descriptor)).unwrap();
            show_changes(out, changes);
        }
        Action::Delete {
            node,
            descriptor,
            instance,
        } => writeln!(out, "- delete {}{instance}", who(node, descriptor)).unwrap(),
        Action::Forget { node, descriptor } => {
            writeln!(out, "- forget {}", who(node, descriptor)).unwrap()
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
        show_action(&mut out, action);
    }
    out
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

/// Add `markdown` to the job summary, when running in Actions.
pub fn summarize(markdown: &str) -> Result<()> {
    if let Ok(path) = std::env::var("GITHUB_STEP_SUMMARY") {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&path)
            .with_context(|| format!("opening {path}"))?;
        writeln!(f, "{markdown}")?;
    }
    Ok(())
}

/// Create or update this pull request's diff comment.
pub async fn comment(body: &str) -> Result<()> {
    let api = std::env::var("GITHUB_API_URL").unwrap_or_else(|_| "https://api.github.com".into());
    let repo = env("GITHUB_REPOSITORY")?;
    let token = env("GITHUB_TOKEN")?;
    let event: Value = serde_json::from_str(
        &std::fs::read_to_string(env("GITHUB_EVENT_PATH")?).context("reading the event")?,
    )?;
    let Some(number) = event["pull_request"]["number"].as_u64() else {
        bail!("not a pull request event");
    };
    let client = reqwest::Client::new();
    let send = |req: reqwest::RequestBuilder| async {
        let resp = req
            .bearer_auth(&token)
            .header("accept", "application/vnd.github+json")
            .header("user-agent", "horei-deploy")
            .send()
            .await?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            bail!("GitHub answered {status}: {text}");
        }
        Ok::<Value, anyhow::Error>(serde_json::from_str(&text).unwrap_or(Value::Null))
    };

    let mut existing = None;
    for page in 1.. {
        let url = format!("{api}/repos/{repo}/issues/{number}/comments?per_page=100&page={page}");
        let list = send(client.get(&url)).await?;
        let Some(items) = list.as_array().filter(|a| !a.is_empty()) else {
            break;
        };
        existing = items
            .iter()
            .find(|c| c["body"].as_str().is_some_and(|b| b.starts_with(MARKER)))
            .and_then(|c| c["id"].as_u64());
        if existing.is_some() || items.len() < 100 {
            break;
        }
    }
    match existing {
        Some(id) => {
            let url = format!("{api}/repos/{repo}/issues/comments/{id}");
            send(client.patch(&url).json(&json!({ "body": body }))).await?;
        }
        None => {
            let url = format!("{api}/repos/{repo}/issues/{number}/comments");
            send(client.post(&url).json(&json!({ "body": body }))).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use adastra::{value::Path, InstanceId, NodeId};

    #[test]
    fn renders_one_diff_line_per_value_and_change() {
        let report = DiffReport {
            actions: vec![
                Action::Create {
                    node: NodeId::new("create"),
                    descriptor: "Cloud Run".into(),
                    inputs: json!({"name":"horei","template":{"max":3}}).into(),
                    changes: vec![],
                    replaces: None,
                    forced: false,
                },
                Action::Update {
                    node: NodeId::new("update"),
                    descriptor: String::new(),
                    instance: InstanceId(7),
                    inputs: DeployValue::Null,
                    changes: vec![
                        Change {
                            path: Path::from(["template", "image"]),
                            before: Some("old".into()),
                            after: Some("new".into()),
                            sensitive: false,
                        },
                        Change {
                            path: Path::from(["template", "removed"]),
                            before: Some(true.into()),
                            after: None,
                            sensitive: false,
                        },
                        Change {
                            path: Path::from(["template", "added"]),
                            before: None,
                            after: Some(3.into()),
                            sensitive: false,
                        },
                    ],
                },
                Action::Delete {
                    node: NodeId::new("delete"),
                    descriptor: String::new(),
                    instance: InstanceId(8),
                },
            ],
        };
        assert_eq!(
            render(&report),
            r#"+ create create (Cloud Run)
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
"#
        );
        assert!(body(&report).contains("```diff\n+ create"));
    }

    #[test]
    fn renders_a_clean_plan() {
        assert_eq!(render(&DiffReport::default()), "no changes\n");
    }
}
