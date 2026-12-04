//! Posting the deployment diff to the pull request, from GitHub Actions.
//!
//! One comment per pull request, found by a marker on its first line and
//! edited on later runs, so the conversation shows the current diff only.
//! Uses the variables Actions sets (`GITHUB_API_URL`, `GITHUB_REPOSITORY`,
//! `GITHUB_EVENT_PATH`) and the workflow's `GITHUB_TOKEN`.

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};

const MARKER: &str = "<!-- horei-deploy-diff -->";

fn env(name: &str) -> Result<String> {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| anyhow!("{name} is not set (only GitHub Actions can comment)"))
}

/// The comment body for a diff report.
pub fn body(report: &str) -> String {
    let at = match std::env::var("GITHUB_SHA") {
        Ok(sha) if !sha.is_empty() => format!(", at `{}`", &sha[..sha.len().min(12)]),
        _ => String::new(),
    };
    format!(
        "{MARKER}\n### Deployment diff\n\nAgainst the sanitized production state{at}.\n\n```\n{}\n```\n",
        report.trim_end()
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
