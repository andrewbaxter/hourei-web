use {
    aargvark::{
        Aargvark,
        base::{
            PeekR,
            R,
            VarkState,
        },
        help::{
            HelpPattern,
            HelpPatternElement,
            HelpState,
        },
        traits::AargvarkTrait,
    },
    anyhow::{
        Context,
        Result,
        bail,
    },
    horei_api::{
        Decl,
        Export,
        Value,
    },
    horei_eval::{
        Interpreter,
        check_vectors,
    },
    std::{
        collections::BTreeMap,
        path::PathBuf,
    },
};

/// Tools over the Lean corpus export (corpus.json)
//# genemichaels-norm-skip
#[derive(Aargvark)]
struct Args {
    /// Path to corpus.json written by `#export_corpus`. [env: HOREI_CORPUS] [default:
    /// laws/lean/.lake/build/corpus.json]
    corpus: Option<PathBuf>,
    cmd: Cmd,
}

//# genemichaels-norm-skip
#[derive(Aargvark)]
#[vark(break_help)]
enum Cmd {
    /// Run every `#vector` through the interpreter and compare with Lean.
    CheckVectors,
    /// List declarations with their citation and whether they have executable IR.
    List,
    /// Print the input schema (form) of a rule as JSON.
    Form {
        rule: String,
    },
    /// Evaluate a rule. Inputs are a JSON object keyed by parameter name whose values
    /// use the `Value` wire format; omitted parameters are unknown.
    Eval {
        rule: String,
        /// Path to a JSON file of inputs, or `-` for stdin. Omit for all-unknown.
        inputs: Inputs,
    },
}

struct Inputs(Option<String>);

impl AargvarkTrait for Inputs {
    fn build_help_pattern(_state: &mut HelpState) -> HelpPattern {
        return HelpPattern(
            vec![HelpPatternElement::Option(HelpPattern(vec![HelpPatternElement::Type("STRING".to_string())]))],
        );
    }

    fn vark(state: &mut VarkState) -> R<Self> {
        let inputs = match state.peek() {
            PeekR::Ok(s) if s == "-" || !s.starts_with('-') => Some(s.to_string()),
            _ => None,
        };
        if inputs.is_some() {
            state.consume();
        }
        return state.r_ok(Inputs(inputs), None);
    }
}

fn main() -> Result<()> {
    let args = aargvark::vark::<Args>();
    let corpus =
        args
            .corpus
            .or_else(|| std::env::var_os("HOREI_CORPUS").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("laws/lean/nosync/build/corpus.json"));
    if corpus.as_os_str().is_empty() {
        bail!("a value is required for '--corpus <CORPUS>' but none was supplied");
    }
    let text = std::fs::read_to_string(&corpus).with_context(|| format!("reading {}", corpus.display()))?;
    let export = Export::from_json(&text).context("corpus.json does not match horei-api")?;
    match args.cmd {
        Cmd::CheckVectors => {
            let bad = check_vectors(&export);
            println!("{} vectors, {} mismatches", export.vectors.len(), bad.len());
            for m in &bad {
                println!("  #{} {} expected {} got {}\n      {}", m.index, m.fn_, m.expected, m.got, m.source);
            }
            if !bad.is_empty() {
                std::process::exit(1);
            }
        },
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
        },
        Cmd::Form { rule } => {
            let interp = Interpreter::new(&export);
            let form = interp.form(&rule)?;
            println!("{}", serde_json::to_string_pretty(&form)?);
        },
        Cmd::Eval { rule, inputs: Inputs(inputs) } => {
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
        },
    }
    return Ok(());
}
