use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use horei_api::{Decl, Export, Value};
use horei_eval::{check_vectors, Interpreter};
use std::collections::BTreeMap;
use std::path::PathBuf;

mod site;

#[derive(Parser)]
#[command(
    name = "horei",
    about = "Tools over the Lean corpus export (corpus.json)"
)]
struct Cli {
    /// Path to corpus.json written by `#export_corpus`.
    #[arg(
        long,
        env = "HOREI_CORPUS",
        default_value = "laws/lean/.lake/build/corpus.json"
    )]
    corpus: PathBuf,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run every `#vector` through the interpreter and compare with Lean.
    CheckVectors,
    /// List declarations with their citation and whether they have executable IR.
    List,
    /// Print the input schema (form) of a rule as JSON.
    Form { rule: String },
    /// Generate the static explorer's data directory from snapshots and the corpus.
    Site {
        #[arg(long, default_value = "laws/snapshots")]
        snapshots: PathBuf,
        #[arg(long, default_value = "site/data")]
        out: PathBuf,
    },
    /// Evaluate a rule. Inputs are a JSON object keyed by parameter name whose
    /// values use the `Value` wire format; omitted parameters are unknown.
    Eval {
        rule: String,
        /// Path to a JSON file of inputs, or `-` for stdin. Omit for all-unknown.
        inputs: Option<String>,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    if let Cmd::Site { snapshots, out } = &cli.cmd {
        site::generate(snapshots, &cli.corpus, out)?;
        println!("wrote {}", out.display());
        return Ok(());
    }
    let text = std::fs::read_to_string(&cli.corpus)
        .with_context(|| format!("reading {}", cli.corpus.display()))?;
    let export = Export::from_json(&text).context("corpus.json does not match horei-api")?;
    match cli.cmd {
        Cmd::CheckVectors => {
            let bad = check_vectors(&export);
            println!("{} vectors, {} mismatches", export.vectors.len(), bad.len());
            for m in &bad {
                println!(
                    "  #{} {} expected {} got {}\n      {}",
                    m.index, m.fn_, m.expected, m.got, m.source
                );
            }
            if !bad.is_empty() {
                std::process::exit(1);
            }
        }
        Cmd::List => {
            for d in &export.decls {
                let ir = match (&d.ir, &d.ir_error) {
                    (Some(Decl::Function { .. }), _) => "fn    ",
                    (Some(Decl::Structure { .. }), _) => "struct",
                    (Some(Decl::Enum { .. }), _) => "enum  ",
                    (None, Some(_)) => "ERR   ",
                    (None, None) => "-     ",
                };
                let cite = d.provision.as_ref().map(|p| p.path()).unwrap_or_default();
                println!("{ir} {:<16} {}", cite, d.name);
                if let Some(e) = &d.ir_error {
                    println!("       {e}");
                }
            }
        }
        Cmd::Form { rule } => {
            let interp = Interpreter::new(&export);
            let form = interp.form(&rule)?;
            println!("{}", serde_json::to_string_pretty(&form)?);
        }
        Cmd::Site { .. } => unreachable!(),
        Cmd::Eval { rule, inputs } => {
            let interp = Interpreter::new(&export);
            let inputs: BTreeMap<String, Value> = match inputs {
                None => BTreeMap::new(),
                Some(p) if p == "-" => serde_json::from_reader(std::io::stdin())?,
                Some(p) => serde_json::from_str(&std::fs::read_to_string(&p)?)?,
            };
            let r = interp.evaluate(&rule, &inputs)?;
            println!("{}", serde_json::to_string_pretty(&r)?);
            if r.value == Value::Unknown && r.needed.is_empty() {
                bail!("unknown result without needed inputs; this is an interpreter bug");
            }
        }
    }
    Ok(())
}
