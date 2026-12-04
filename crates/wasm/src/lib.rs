//! wasm-bindgen surface. All payloads are JSON strings so the JavaScript side
//! needs nothing but `JSON.parse`; the shapes are those of `horei-api`.

use horei_api::{Export, Value};
use horei_eval::Interpreter;
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct Corpus {
    export: Export,
}

fn err(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

#[wasm_bindgen]
impl Corpus {
    /// Load a corpus from the JSON text of `corpus.json` (or a shard with the
    /// same shape).
    #[wasm_bindgen(constructor)]
    pub fn new(json: &str) -> Result<Corpus, JsValue> {
        Ok(Corpus {
            export: Export::from_json(json).map_err(err)?,
        })
    }

    /// Names of rules that can be evaluated.
    pub fn rules(&self) -> String {
        let names: Vec<&str> = self
            .export
            .decls
            .iter()
            .filter(|d| matches!(d.ir, Some(horei_api::Decl::Function { .. })))
            .map(|d| d.name.as_str())
            .collect();
        serde_json::to_string(&names).unwrap()
    }

    /// `FormField[]` for the rule's parameters.
    pub fn form(&self, rule: &str) -> Result<String, JsValue> {
        let form = Interpreter::new(&self.export).form(rule).map_err(err)?;
        serde_json::to_string(&form).map_err(err)
    }

    /// Evaluate `rule` on `inputs_json`, an object keyed by parameter name with
    /// `Value`s; returns an `Evaluation`.
    pub fn evaluate(&self, rule: &str, inputs_json: &str) -> Result<String, JsValue> {
        let inputs: BTreeMap<String, Value> = serde_json::from_str(inputs_json).map_err(err)?;
        let r = Interpreter::new(&self.export)
            .evaluate(rule, &inputs)
            .map_err(err)?;
        serde_json::to_string(&r).map_err(err)
    }

    /// Run the exported vectors; returns `Mismatch[]`, empty when all agree.
    pub fn check_vectors(&self) -> String {
        serde_json::to_string(&horei_eval::check_vectors(&self.export)).unwrap()
    }
}
