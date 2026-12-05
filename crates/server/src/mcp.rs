//! Model Context Protocol service over the corpus, independent of transport.
//!
//! Speaks JSON-RPC 2.0 as MCP specifies: `initialize`, `ping`, `tools/list`,
//! `tools/call`, `resources/list`, `resources/read`; notifications get no
//! reply. The tools are the same operations the explorer does client-side,
//! plus search over statute text and declarations, so an assistant can cite
//! provisions and run rules without reading the Lean itself.

use anyhow::{Context, Result};
use horei_api::{Decl, Export, Value};
use horei_eval::Interpreter;
use serde::Serialize;
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;
use std::path::Path;

pub const PROTOCOL_VERSION: &str = "2025-06-18";

pub struct Service {
    export: Export,
    index: Json,
    laws: BTreeMap<String, Json>,
    used_by: BTreeMap<String, Vec<String>>,
}

#[derive(Serialize)]
struct Tool {
    name: &'static str,
    description: &'static str,
    #[serde(rename = "inputSchema")]
    input_schema: Json,
}

const INPUT_FORMAT: &str = "Inputs are keyed by parameter name. Values: {\"bool\":true}, {\"nat\":5}, \
{\"date\":{\"year\":2026,\"month\":12,\"day\":4}}, \"none\", {\"some\":V}, {\"list\":[V,...]}, \
{\"ctor\":{\"ty\":T,\"name\":N}}, {\"record\":{\"ty\":T,\"fields\":{F:V,...}}}. Omit a parameter or \
field, or pass \"unknown\", for inputs you do not know; the result then has no value and lists the \
inputs that still matter under `needed`, and under `next` the ones to ask now (the rest wait on those \
answers: a question about a corporation's officers is not asked before it is known to be a corporation).";

fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "list_laws",
            description: "Laws in the corpus with their e-Gov IDs, pinned revision and how many elements are encoded.",
            input_schema: json!({"type":"object","properties":{}}),
        },
        Tool {
            name: "list_rules",
            description: "Rules that can be evaluated: name, provision cited, term and translations.",
            input_schema: json!({"type":"object","properties":{}}),
        },
        Tool {
            name: "search",
            description: "Search statute text (titles, captions, sentences) and declarations (names, terms, translations, docstrings). Returns provisions with their citation paths and declarations with their names.",
            input_schema: json!({"type":"object","required":["query"],"properties":{
                "query":{"type":"string"},
                "limit":{"type":"integer","default":20}}}),
        },
        Tool {
            name: "get_provision",
            description: "One element of a law by citation path (e.g. law_id 356AC0000000059, path 52_61_5/1/1/3): its text, children, and the declarations that encode it.",
            input_schema: json!({"type":"object","required":["law_id","path"],"properties":{
                "law_id":{"type":"string"},"path":{"type":"string"},
                "depth":{"type":"integer","description":"How many levels of children to include","default":2}}}),
        },
        Tool {
            name: "get_declaration",
            description: "A Lean declaration by full name: citation, term, docstring, Lean source, IR, dependencies and the declarations using it.",
            input_schema: json!({"type":"object","required":["name"],"properties":{"name":{"type":"string"}}}),
        },
        Tool {
            name: "get_form",
            description: "The inputs a rule needs, as a tree of typed fields with their docstrings (what a form would ask). A field's `fact` (owning structure and field) identifies the question across rules; its `terms` are the terms that input alone decides, with status and citation. Status external, delegated or open means nothing encoded decides the term yet, so it has to be asked.",
            input_schema: json!({"type":"object","required":["rule"],"properties":{"rule":{"type":"string"}}}),
        },
        Tool {
            name: "evaluate",
            description: INPUT_FORMAT,
            input_schema: json!({"type":"object","required":["rule"],"properties":{
                "rule":{"type":"string"},
                "inputs":{"type":"object","additionalProperties":true}}}),
        },
    ]
}

fn err(code: i64, message: impl ToString) -> Json {
    json!({"code": code, "message": message.to_string()})
}

impl Service {
    /// Load from a directory produced by `horei site` (corpus.json, index.json, law/*.json).
    pub fn load(data: &Path) -> Result<Self> {
        let corpus = std::fs::read_to_string(data.join("corpus.json"))
            .with_context(|| format!("reading {}", data.join("corpus.json").display()))?;
        let export = Export::from_json(&corpus).context("corpus.json does not match horei-api")?;
        let index = std::fs::read_to_string(data.join("index.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(Json::Null);
        let mut laws = BTreeMap::new();
        if let Ok(rd) = std::fs::read_dir(data.join("law")) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().map(|x| x == "json").unwrap_or(false) {
                    let v: Json = serde_json::from_str(&std::fs::read_to_string(&p)?)?;
                    if let Some(id) = v.get("law_id").and_then(|x| x.as_str()) {
                        laws.insert(id.to_string(), v);
                    }
                }
            }
        }
        let mut used_by: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for d in &export.decls {
            for dep in &d.deps {
                used_by.entry(dep.clone()).or_default().push(d.name.clone());
            }
        }
        Ok(Service {
            export,
            index,
            laws,
            used_by,
        })
    }

    /// Handle one JSON-RPC message. `None` means no reply (a notification).
    pub fn handle(&self, msg: &Json) -> Option<Json> {
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(json!({}));
        if method.starts_with("notifications/") || (id.is_none() && !method.is_empty()) {
            return None;
        }
        let id = id?;
        let result = match method {
            "initialize" => Ok(json!({
                "protocolVersion": params.get("protocolVersion").and_then(|v| v.as_str()).unwrap_or(PROTOCOL_VERSION),
                "capabilities": {"tools": {}, "resources": {}},
                "serverInfo": {"name": "horei", "version": env!("CARGO_PKG_VERSION")},
                "instructions": "Japanese law encoded in Lean 4. Use search/get_provision for statute text with citation paths, get_declaration for the Lean, get_form + evaluate to run a rule, asking the user for the inputs evaluate lists under `next`; every answer should cite law_id and path."
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tools()})),
            "tools/call" => self.call(&params),
            "resources/list" => Ok(json!({"resources": self.laws.values().map(|l| json!({
                "uri": format!("horei://law/{}", l["law_id"].as_str().unwrap_or("")),
                "name": l["title"].as_str().unwrap_or(""),
                "description": format!("{} ({})", l["law_num"].as_str().unwrap_or(""), l["revision_id"].as_str().unwrap_or("")),
                "mimeType": "application/json"})).collect::<Vec<_>>()})),
            "resources/read" => {
                let uri = params.get("uri").and_then(|u| u.as_str()).unwrap_or("");
                match uri
                    .strip_prefix("horei://law/")
                    .and_then(|id| self.laws.get(id))
                {
                    Some(l) => Ok(
                        json!({"contents": [{"uri": uri, "mimeType": "application/json", "text": l.to_string()}]}),
                    ),
                    None => Err(err(-32002, format!("unknown resource {uri}"))),
                }
            }
            _ => Err(err(-32601, format!("method not found: {method}"))),
        };
        Some(match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": e}),
        })
    }

    fn call(&self, params: &Json) -> std::result::Result<Json, Json> {
        let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
        let args = params.get("arguments").cloned().unwrap_or(json!({}));
        let out = match name {
            "list_laws" => self.list_laws(),
            "list_rules" => Ok(self.list_rules()),
            "search" => Ok(self.search(
                args.get("query").and_then(|q| q.as_str()).unwrap_or(""),
                args.get("limit").and_then(|l| l.as_u64()).unwrap_or(20) as usize,
            )),
            "get_provision" => self.get_provision(
                args.get("law_id").and_then(|q| q.as_str()).unwrap_or(""),
                args.get("path").and_then(|q| q.as_str()).unwrap_or(""),
                args.get("depth").and_then(|l| l.as_u64()).unwrap_or(2) as usize,
            ),
            "get_declaration" => {
                self.get_declaration(args.get("name").and_then(|q| q.as_str()).unwrap_or(""))
            }
            "get_form" => {
                let rule = args.get("rule").and_then(|q| q.as_str()).unwrap_or("");
                Interpreter::new(&self.export)
                    .form(rule)
                    .map(|f| json!(f))
                    .map_err(|e| e.to_string())
            }
            "evaluate" => (|| {
                let rule = args.get("rule").and_then(|q| q.as_str()).unwrap_or("");
                let inputs: BTreeMap<String, Value> =
                    serde_json::from_value(args.get("inputs").cloned().unwrap_or(json!({})))
                        .map_err(|e| format!("inputs: {e}. {INPUT_FORMAT}"))?;
                Interpreter::new(&self.export)
                    .evaluate(rule, &inputs)
                    .map(|r| json!(r))
                    .map_err(|e| e.to_string())
            })(),
            _ => return Err(err(-32602, format!("unknown tool {name}"))),
        };
        Ok(match out {
            Ok(v) => {
                json!({"content": [{"type": "text", "text": serde_json::to_string_pretty(&v).unwrap()}],
                             "structuredContent": v})
            }
            Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
        })
    }

    fn list_laws(&self) -> std::result::Result<Json, String> {
        if let Some(i) = self.index.get("instruments") {
            return Ok(i.clone());
        }
        Ok(json!(self.export.instruments))
    }

    fn list_rules(&self) -> Json {
        json!(self
            .export
            .decls
            .iter()
            .filter(|d| matches!(d.ir, Some(Decl::Function { .. })))
            .map(|d| json!({"name": d.name, "provision": d.provision.as_ref().map(|p| json!({"law_id": p.instrument.law_id, "path": p.path()})),
                           "term": d.term, "doc": d.doc}))
            .collect::<Vec<_>>())
    }

    fn search(&self, query: &str, limit: usize) -> Json {
        let q = query.trim();
        let mut hits = Vec::new();
        if q.is_empty() {
            return json!(hits);
        }
        let ql = q.to_lowercase();
        for d in &self.export.decls {
            let mut fields = vec![d.name.clone()];
            if let Some(t) = &d.term {
                fields.push(t.source.clone());
                fields.extend(t.translations.iter().map(|(_, s)| s.clone()));
            }
            if let Some(doc) = &d.doc {
                fields.push(doc.clone());
            }
            if let Some(f) = fields.iter().find(|f| f.to_lowercase().contains(&ql)) {
                hits.push(json!({"kind": "declaration", "name": d.name,
                    "provision": d.provision.as_ref().map(|p| json!({"law_id": p.instrument.law_id, "path": p.path()})),
                    "snippet": f}));
            }
        }
        fn walk(n: &Json, law_id: &str, ql: &str, hits: &mut Vec<Json>, limit: usize) {
            if hits.len() >= limit {
                return;
            }
            let texts = ["title", "caption", "text"]
                .iter()
                .filter_map(|k| n.get(*k).and_then(|v| v.as_str()));
            for t in texts {
                if t.to_lowercase().contains(ql) {
                    if let Some(p) = n.get("path").and_then(|p| p.as_str()) {
                        hits.push(
                            json!({"kind": "provision", "law_id": law_id, "path": p, "snippet": t,
                            "status": n.get("status"), "decls": n.get("decls")}),
                        );
                    }
                    break;
                }
            }
            if let Some(cs) = n.get("children").and_then(|c| c.as_array()) {
                for c in cs {
                    walk(c, law_id, ql, hits, limit);
                }
            }
        }
        for (id, l) in &self.laws {
            walk(&l["root"], id, &ql, &mut hits, limit);
        }
        hits.truncate(limit);
        json!(hits)
    }

    fn get_provision(
        &self,
        law_id: &str,
        path: &str,
        depth: usize,
    ) -> std::result::Result<Json, String> {
        let law = self
            .laws
            .get(law_id)
            .ok_or_else(|| format!("unknown law {law_id}; see list_laws"))?;
        fn find<'a>(n: &'a Json, path: &str) -> Option<&'a Json> {
            if n.get("path").and_then(|p| p.as_str()) == Some(path) {
                return Some(n);
            }
            n.get("children")?
                .as_array()?
                .iter()
                .find_map(|c| find(c, path))
        }
        fn trim(n: &Json, depth: usize) -> Json {
            let mut o = n.clone();
            if let Some(obj) = o.as_object_mut() {
                if depth == 0 {
                    obj.remove("children");
                } else if let Some(cs) = obj.get("children").and_then(|c| c.as_array()).cloned() {
                    obj.insert(
                        "children".into(),
                        json!(cs.iter().map(|c| trim(c, depth - 1)).collect::<Vec<_>>()),
                    );
                }
            }
            o
        }
        let node =
            find(&law["root"], path).ok_or_else(|| format!("no element {path} in {law_id}"))?;
        let decls: Vec<Json> = self
            .export
            .decls
            .iter()
            .filter(|d| d.provision.as_ref().map(|p| p.instrument.law_id == law_id && p.path() == path).unwrap_or(false))
            .map(|d| json!({"name": d.name, "kind": d.kind, "term": d.term, "doc": d.doc, "evaluable": matches!(d.ir, Some(Decl::Function{..}))}))
            .collect();
        Ok(
            json!({"law_id": law_id, "title": law["title"], "revision_id": law["revision_id"], "element": trim(node, depth), "declarations": decls}),
        )
    }

    fn get_declaration(&self, name: &str) -> std::result::Result<Json, String> {
        let d = self
            .export
            .decl(name)
            .ok_or_else(|| format!("unknown declaration {name}; use search"))?;
        let mut v = json!(d);
        v["usedBy"] = json!(self.used_by.get(name).cloned().unwrap_or_default());
        if let Some(p) = &d.provision {
            v["citation"] = json!({"law_id": p.instrument.law_id, "path": p.path(), "title": p.instrument.title});
        }
        Ok(v)
    }
}
