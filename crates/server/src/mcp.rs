#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> BTreeMap<String, Vec<u8>> {
        let law = json!({
            "law_id": "L1",
            "title": "銀行法",
            "law_num": "",
            "revision_id": "r",
            "root": {
                "tag": "LawBody",
                "title": "銀行法",
                "children":[{
                    "tag": "Article",
                    "path": "1",
                    "title": "第一条",
                    "caption": "（目的）",
                    "children":[{
                        "tag": "Paragraph",
                        "path": "1/1",
                        "text": "この法律は、銀行の業務の公共性にかんがみ、信用を維持する。"
                    }]
                }, {
                    "tag": "Article",
                    "path": "2",
                    "title": "第二条",
                    "caption": "（定義等）",
                    "children":[{
                        "tag": "Paragraph",
                        "path": "2/1",
                        "text": "この法律において「銀行」とは、内閣総理大臣の免許を受けた者をいう。"
                    }]
                },]
            }
        });
        let export = Export::default();
        let ix = horei_search::write::build(std::slice::from_ref(&law), &export);
        let mut files = BTreeMap::new();
        files.insert("index.json".to_string(), b"{}".to_vec());
        files.insert("law/L1.json".to_string(), serde_json::to_vec(&law).unwrap());
        files.insert(horei_search::ROOT.to_string(), serde_json::to_vec(&ix.root).unwrap());
        files.insert(horei_search::POSTINGS.to_string(), ix.postings);
        files.insert(horei_search::DOCS.to_string(), ix.docs);
        return files;
    }

    fn search(s: &Service, args: Json) -> Json {
        let r = s.handle(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "search",
                "arguments": args
            }
        })).unwrap();
        return r["result"]["structuredContent"].clone();
    }

    #[test]
    fn search_uses_the_index_within_a_scope() {
        let s = Service::state(Export::default(), &files(), "").unwrap();
        let hits = search(&s, json!({
            "query": "第2条"
        }));
        assert_eq!(hits.as_array().unwrap().len(), 1, "{hits}");
        assert_eq!(hits[0]["path"], "2");
        assert_eq!(hits[0]["match"], "name");
        let hits = search(&s, json!({
            "query": "この法律"
        }));
        assert_eq!(hits.as_array().unwrap().len(), 2, "{hits}");
        let hits = search(&s, json!({
            "query": "この法律",
            "law_id": "L1",
            "path": "2"
        }));
        assert_eq!(hits.as_array().unwrap().len(), 1, "{hits}");
        assert_eq!(hits[0]["path"], "2/1");
        assert_eq!(hits[0]["context"], "銀行法 › 第二条　（定義等）");
        let mut f = files();
        f.retain(|k, _| !k.starts_with("search/"));
        let s = Service::state(Export::default(), &f, "").unwrap();
        assert_eq!(search(&s, json!({
            "query": "免許"
        })).as_array().unwrap().len(), 1);
        let r = s.handle(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "search",
                "arguments": {
                    "query": "免許",
                    "law_id": "L1"
                }
            }
        })).unwrap();
        assert_eq!(r["result"]["isError"], true);
    }
}

use {
    anyhow::{
        Context,
        Result,
    },
    horei_api::{
        Decl,
        Export,
        Value,
    },
    horei_eval::Interpreter,
    serde::Serialize,
    serde_json::{
        Value as Json,
        json,
    },
    std::collections::BTreeMap,
};

const INPUT_FORMAT: &str =
    "Inputs are keyed by parameter name. Values: {\"bool\":true}, {\"nat\":\"5\"}, \
{\"int\":\"-2\"}, {\"rat\":\"1/20\"} (or exact decimals such as {\"rat\":\"0.05\"}), \
{\"date\":{\"year\":2026,\"month\":12,\"day\":4}}, \"none\", {\"some\":V}, {\"list\":[V,...]}, \
{\"ctor\":{\"ty\":T,\"name\":N,\"args\":[V,...]}}, {\"record\":{\"ty\":T,\"fields\":{F:V,...}}}. \
Numeric strings are arbitrary precision and exact; outputs always use them. Legacy small JSON numbers are accepted as numeric inputs. Omit a parameter or \
field, or pass \"unknown\", for inputs you do not know; the result is then unknown and lists the \
inputs that still matter under `needed`, and under `next` the ones to ask now (the rest wait on those \
answers: a question about a corporation's officers is not asked before it is known to be a corporation). \
Unknown means more information is needed: never treat it as false, zero or none. A top-level none is a \
known absence of a result (N/A) when the function's legal definition specifies that meaning. Qualify \
N/A as being under the selected encoded rules, especially when relevant law is not encoded yet.";

fn err(code: i64, message: impl ToString) -> Json {
    json!({
        "code": code,
        "message": message.to_string()
    })
}

struct SearchIndex {
    docs: Vec<u8>,
    postings: Vec<u8>,
    root: horei_search::Root,
}

pub struct Service {
    export: Export,
    pub full: Export,
    index: Json,
    laws: BTreeMap<String, Json>,
    search: Option<SearchIndex>,
    used_by: BTreeMap<String, Vec<String>>,
    pub views: BTreeMap<String, Service>,
}

impl Service {
    pub fn handle(&self, msg: &Json) -> Option<Json> {
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(json!({ }));
        if method.starts_with("notifications/") || (id.is_none() && !method.is_empty()) {
            return None;
        }
        let id = id?;
        let result = match method {
            "initialize" => Ok(json!({
                "protocolVersion": params.get("protocolVersion").and_then(|v| v.as_str()).unwrap_or("2025-06-18"),
                "capabilities": {
                    "tools": {
                    },
                    "resources": {
                    }
                },
                "serverInfo": {
                    "name": "horei",
                    "version": env !("CARGO_PKG_VERSION")
                },
                "instructions": "Japanese law encoded in Lean 4. Use search/get_provision for statute text with citation paths, get_declaration for the Lean, get_form + evaluate to run a rule, asking the user for the inputs evaluate lists under `next`; every answer should cite law_id and path. Tools answer from the law in force today; list_views gives the amendments and bills the corpus has, and every tool takes `at` (a date) or `bills` to answer from another state of the law. Say which state an answer is from when it is not today's."
            })),
            "ping" => Ok(json!({ })),
            "tools/list" => {
                let tools: Vec<Tool> = vec![Tool {
                    name: "list_laws",
                    description: "Laws in the corpus with their e-Gov IDs, pinned revision and how many elements are encoded.",
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                        }
                    }),
                }, Tool {
                    name: "list_views",
                    description: "The states of the law the corpus has besides the law as first encoded: amendments with the date they take effect, bills, and the bills that cannot be applied together. Pass a date as `at`, or bill ids as `bills`, to any other tool.",
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                        }
                    }),
                }, Tool {
                    name: "list_rules",
                    description: "Rules that can be evaluated: name, provision cited, term and translations.",
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                        }
                    }),
                }, Tool {
                    name: "search",
                    description: "Search statute text and declarations for a substring: names first (law titles, chapter and article headings, declaration names, terms and translations), then text (statute sentences, declaration docstrings), each in document order. Kanji and Arabic numerals match alike (第五十二条の六十一の五 = 第52条の61の5); case, width and spaces are ignored. Give law_id, and optionally a path, to search only that law or element. Returns provisions with their citation paths and declarations with their names.",
                    input_schema: json!({
                        "type": "object",
                        "required":["query"],
                        "properties": {
                            "query": {
                                "type": "string"
                            },
                            "law_id": {
                                "type": "string",
                                "description": "Search only this law"
                            },
                            "path": {
                                "type": "string",
                                "description": "With law_id: search only this element (citation path) and what it contains"
                            },
                            "limit": {
                                "type": "integer",
                                "default": 20
                            }
                        }
                    }),
                }, Tool {
                    name: "get_provision",
                    description: "One element of a law by citation path (e.g. law_id 356AC0000000059, path 52_61_5/1/1/3): its text, children, and the declarations that encode it.",
                    input_schema: json!({
                        "type": "object",
                        "required":["law_id", "path"],
                        "properties": {
                            "law_id": {
                                "type": "string"
                            },
                            "path": {
                                "type": "string"
                            },
                            "depth": {
                                "type": "integer",
                                "description": "How many levels of children to include",
                                "default": 2
                            }
                        }
                    }),
                }, Tool {
                    name: "get_declaration",
                    description: "A Lean declaration by full name: citation, term, docstring, Lean source, IR, dependencies and the declarations using it.",
                    input_schema: json!({
                        "type": "object",
                        "required":["name"],
                        "properties": {
                            "name": {
                                "type": "string"
                            }
                        }
                    }),
                }, Tool {
                    name: "get_form",
                    description: "The inputs a rule needs, as a tree of typed fields with their docstrings (what a form would ask). A field's `fact` (owning structure and field) identifies the question across rules; its `terms` are the terms that input alone decides, with status and citation. Status external, delegated or open means nothing encoded decides the term yet, so it has to be asked.",
                    input_schema: json!({
                        "type": "object",
                        "required":["rule"],
                        "properties": {
                            "rule": {
                                "type": "string"
                            }
                        }
                    }),
                }, Tool {
                    name: "evaluate",
                    description: INPUT_FORMAT,
                    input_schema: json!({
                        "type": "object",
                        "required":["rule"],
                        "properties": {
                            "rule": {
                                "type": "string"
                            },
                            "inputs": {
                                "type": "object",
                                "additionalProperties": true
                            }
                        }
                    }),
                }];
                Ok(json!({
                    "tools": tools.iter().map(|t| {
                        let mut t: Json = json!(t);
                        if t["name"] == "list_views" {
                            return t;
                        }
                        if let Some(p) = t["inputSchema"]["properties"].as_object_mut() {
                            p.insert("at".into(), json!({
                                "type": "string",
                                "description": "YYYY-MM-DD: the law in force on this date"
                            }));
                            p.insert("bills".into(), json!({
                                "type": "array",
                                "items": {
                                    "type": "string"
                                },
                                "description": "Bill ids to apply to enacted law"
                            }));
                        }
                        return t;
                    }).collect::< Vec < _ >>()
                }))
            },
            "tools/call" => 'call: {
                let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({ }));
                let selected: std::result::Result<&Service, String> = 'select: {
                    let args: &Json = &args;
                    let bills: Vec<&str> =
                        args
                            .get("bills")
                            .and_then(|b| b.as_array())
                            .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
                            .unwrap_or_default();
                    let id = match self.full.with_bills(&bills) {
                        horei_api::Selection::View(v) => Some(v.id.as_str()),
                        horei_api::Selection::Conflict(c) => {
                            break 'select Err(
                                format!("bills {:?} cannot be applied together: {}", c.members, c.reason),
                            )
                        },
                        horei_api::Selection::NotBuilt => {
                            break 'select Err(
                                format!(
                                    "no view of bills {bills:?}; list_views gives the bills and the combinations that exist"
                                ),
                            )
                        },
                        horei_api::Selection::Enacted => {
                            let date =
                                args.get("at").and_then(|a| a.as_str()).map(String::from).unwrap_or_else(today);
                            self.full.in_force(&date).map(|v| v.id.as_str())
                        },
                    };
                    break 'select Ok(match id {
                        Some(id) => self.views.get(id).unwrap_or(self),
                        None => self,
                    });
                };
                let state = match selected {
                    Ok(s) => s,
                    Err(e) => {
                        break 'call Ok(json!({
                            "content":[{
                                "type": "text",
                                "text": e
                            }],
                            "isError": true
                        }));
                    },
                };
                let out = match name {
                    "list_views" => Ok({
                        let view = |v: &horei_api::View| {
                            json!({
                                "id": v.id,
                                "title": v.title,
                                "source": v.source,
                                "date": v.date,
                                "combines": v.combines,
                                "changed": v.decls.iter().map(|d| &d.name).collect::< Vec < _ >>(),
                                "removed": v.removed
                            })
                        };
                        let today = today();
                        json!({
                            "today": today,
                            "in_force_today": self.full.in_force(&today).map(|v| &v.id),
                            "amendments": self.full.views.iter(
                            ).filter(|v| !v.is_pending()).map(view).collect::< Vec < _ >>(),
                            "bills": self.full.bills().map(view).collect::< Vec < _ >>(),
                            "combinations": self.full.views.iter(
                            ).filter(|v| !v.combines.is_empty()).map(view).collect::< Vec < _ >>(),
                            "conflicts": self.full.conflicts,
                        })
                    }),
                    "list_laws" => 'list_laws: {
                        if let Some(i) = state.index.get("instruments") {
                            break 'list_laws Ok(i.clone());
                        }
                        break 'list_laws Ok(json!(state.export.instruments));
                    },
                    "list_rules" => Ok(
                        json!(
                            state
                                .export
                                .decls
                                .iter()
                                .filter(|d| matches!(d.ir, Some(Decl::Function { .. })))
                                .map(|d| json!({
                                    "name": d.name,
                                    "provision": d.provision.as_ref().map(|p| json!({
                                        "law_id": p.instrument.law_id,
                                        "path": p.path()
                                    })),
                                    "term": d.term,
                                    "doc": d.doc
                                }))
                                .collect::<Vec<_>>()
                        ),
                    ),
                    "search" => 'search: {
                        let query: &str = args.get("query").and_then(|q| q.as_str()).unwrap_or("");
                        let law_id = args.get("law_id").and_then(|q| q.as_str());
                        let path = args.get("path").and_then(|q| q.as_str());
                        let limit: usize = args.get("limit").and_then(|l| l.as_u64()).unwrap_or(20) as usize;
                        if let Some(ix) = &state.search {
                            use horei_search::query::{
                                InMemory,
                                Pages,
                                Search,
                                snippet,
                            };

                            let root = &ix.root;
                            let scope = match (law_id, path) {
                                (None, _) => (0, root.count),
                                (Some(l), p) => {
                                    let Some(span) = root.law(l) else {
                                        break 'search Err(format!("unknown law {l}; list_laws gives the laws"));
                                    };
                                    match p.filter(|p| !p.is_empty()) {
                                        None => (span.first, span.end),
                                        Some(p) => {
                                            let Some(tree) = state.laws.get(l) else {
                                                break 'search Err(format!("law {l} has no statute text"));
                                            };
                                            let Some(r) =
                                                horei_search::tree::range(&tree["root"], span.first, p) else {
                                                    break 'search Err(format!("no element {p} in law {l}"));
                                                };
                                            r
                                        },
                                    }
                                },
                            };
                            let mem = InMemory {
                                root: root,
                                postings: &ix.postings,
                                docs: &ix.docs,
                            };
                            let mut pages = Pages::default();
                            let mut hits = Vec::new();
                            for (
                                kind,
                                what,
                            ) in [(horei_search::Kind::Names, "name"), (horei_search::Kind::Text, "text")] {
                                let want = limit.saturating_sub(hits.len());
                                if want == 0 {
                                    break;
                                }
                                let mut s = Search::new(root, kind, query, scope, want);
                                if let Err(e) = s.run(root, &mut pages, |p, i| mem.fetch(p, i)) {
                                    break 'search Err(e);
                                }
                                for h in s.hits {
                                    let (pre, m, post) = snippet(&h.field, h.mark, 40, 80);
                                    let d = h.doc;
                                    let mut hit = json!({
                                        "kind": match d.kind {
                                            horei_search:: DocKind:: Law => "law",
                                            horei_search:: DocKind:: Element => "provision",
                                            horei_search:: DocKind:: Decl => "declaration",
                                        },
                                        "match": what,
                                        "label": d.label,
                                        "context": d.context.join(" › "),
                                        "snippet": format !("{pre}{m}{post}"),
                                    });
                                    if !d.law_id.is_empty() {
                                        hit["law_id"] = json!(d.law_id);
                                    }
                                    if !d.path.is_empty() {
                                        hit["path"] = json!(d.path);
                                    }
                                    if !d.decl.is_empty() {
                                        hit["name"] = json!(d.decl);
                                    }
                                    hits.push(hit);
                                }
                            }
                            break 'search Ok(json!(hits));
                        }
                        if law_id.is_some() {
                            break 'search Err(
                                "this content version has no search index, so search cannot be limited to a law; search without law_id".to_string(),
                            );
                        }
                        let q = query.trim();
                        let mut hits = Vec::new();
                        if q.is_empty() {
                            break 'search Ok(json!(hits));
                        }
                        let ql = q.to_lowercase();
                        for d in &state.export.decls {
                            let mut fields = vec![d.name.clone()];
                            if let Some(t) = &d.term {
                                fields.push(t.source.clone());
                                fields.extend(t.translations.iter().map(|(_, s)| s.clone()));
                            }
                            if let Some(doc) = &d.doc {
                                fields.push(doc.clone());
                            }
                            if let Some(f) = fields.iter().find(|f| f.to_lowercase().contains(&ql)) {
                                hits.push(json!({
                                    "kind": "declaration",
                                    "name": d.name,
                                    "provision": d.provision.as_ref().map(|p| json!({
                                        "law_id": p.instrument.law_id,
                                        "path": p.path()
                                    })),
                                    "snippet": f
                                }));
                            }
                        }

                        fn walk(n: &Json, law_id: &str, ql: &str, hits: &mut Vec<Json>, limit: usize) {
                            if hits.len() >= limit {
                                return;
                            }
                            let texts =
                                ["title", "caption", "text"]
                                    .iter()
                                    .filter_map(|k| n.get(*k).and_then(|v| v.as_str()));
                            for t in texts {
                                if t.to_lowercase().contains(ql) {
                                    if let Some(p) = n.get("path").and_then(|p| p.as_str()) {
                                        hits.push(json!({
                                            "kind": "provision",
                                            "law_id": law_id,
                                            "path": p,
                                            "snippet": t,
                                            "status": n.get("status"),
                                            "decls": n.get("decls")
                                        }));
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

                        for (id, l) in &state.laws {
                            walk(&l["root"], id, &ql, &mut hits, limit);
                        }
                        hits.truncate(limit);
                        break 'search Ok(json!(hits));
                    },
                    "get_provision" => 'get_provision: {
                        let law_id: &str = args.get("law_id").and_then(|q| q.as_str()).unwrap_or("");
                        let path: &str = args.get("path").and_then(|q| q.as_str()).unwrap_or("");
                        let depth: usize = args.get("depth").and_then(|l| l.as_u64()).unwrap_or(2) as usize;
                        let law = match state.laws.get(law_id) {
                            Some(law) => law,
                            None => break 'get_provision Err(format!("unknown law {law_id}; see list_laws")),
                        };

                        fn find<'a>(n: &'a Json, path: &str) -> Option<&'a Json> {
                            if n.get("path").and_then(|p| p.as_str()) == Some(path) {
                                return Some(n);
                            }
                            return n.get("children")?.as_array()?.iter().find_map(|c| find(c, path));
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
                            return o;
                        }

                        let node = match find(&law["root"], path) {
                            Some(node) => node,
                            None => break 'get_provision Err(format!("no element {path} in {law_id}")),
                        };
                        let decls: Vec<Json> =
                            state
                                .export
                                .decls
                                .iter()
                                .filter(
                                    |d| d
                                        .provision
                                        .as_ref()
                                        .map(|p| p.instrument.law_id == law_id && p.path() == path)
                                        .unwrap_or(false),
                                )
                                .map(|d| json!({
                                    "name": d.name,
                                    "kind": d.kind,
                                    "term": d.term,
                                    "doc": d.doc,
                                    "evaluable": matches !(d.ir, Some(Decl::Function { .. }))
                                }))
                                .collect();
                        break 'get_provision Ok(json!({
                            "law_id": law_id,
                            "title": law["title"],
                            "revision_id": law["revision_id"],
                            "element": trim(node, depth),
                            "declarations": decls
                        }));
                    },
                    "get_declaration" => 'get_declaration: {
                        let name: &str = args.get("name").and_then(|q| q.as_str()).unwrap_or("");
                        let d = match state.export.decl(name) {
                            Some(d) => d,
                            None => break 'get_declaration Err(format!("unknown declaration {name}; use search")),
                        };
                        let mut v = json!(d);
                        v["usedBy"] = json!(state.used_by.get(name).cloned().unwrap_or_default());
                        if let Some(p) = &d.provision {
                            v["citation"] = json!({
                                "law_id": p.instrument.law_id,
                                "path": p.path(),
                                "title": p.instrument.title
                            });
                        }
                        break 'get_declaration Ok(v);
                    },
                    "get_form" => {
                        let rule = args.get("rule").and_then(|q| q.as_str()).unwrap_or("");
                        Interpreter::new(&state.export).form(rule).map(|f| json!(f)).map_err(|e| e.to_string())
                    },
                    "evaluate" => (|| {
                        let rule = args.get("rule").and_then(|q| q.as_str()).unwrap_or("");
                        let inputs: BTreeMap<String, Value> =
                            serde_json::from_value(
                                args.get("inputs").cloned().unwrap_or(json!({ })),
                            ).map_err(|e| format!("inputs: {e}. {INPUT_FORMAT}"))?;
                        return Interpreter::new(&state.export)
                            .evaluate(rule, &inputs)
                            .map(|r| json!(r))
                            .map_err(|e| e.to_string());
                    })(),
                    _ => break 'call Err(err(-32602, format!("unknown tool {name}"))),
                };
                break 'call Ok(match out {
                    Ok(v) => {
                        json!({
                            "content":[{
                                "type": "text",
                                "text": serde_json:: to_string_pretty(&v).unwrap()
                            }],
                            "structuredContent": v
                        })
                    },
                    Err(e) => json!({
                        "content":[{
                            "type": "text",
                            "text": e
                        }],
                        "isError": true
                    }),
                });
            },
            "resources/list" => Ok(json!({
                "resources": self.laws.values().map(|l| json!({
                    "uri": format !("horei://law/{}", l["law_id"].as_str().unwrap_or("")),
                    "name": l["title"].as_str().unwrap_or(""),
                    "description": format !(
                        "{} ({})",
                        l["law_num"].as_str().unwrap_or(""),
                        l["revision_id"].as_str().unwrap_or("")
                    ),
                    "mimeType": "application/json"
                })).collect::< Vec < _ >>()
            })),
            "resources/read" => {
                let uri = params.get("uri").and_then(|u| u.as_str()).unwrap_or("");
                match uri.strip_prefix("horei://law/").and_then(|id| self.laws.get(id)) {
                    Some(l) => Ok(json!({
                        "contents":[{
                            "uri": uri,
                            "mimeType": "application/json",
                            "text": l.to_string()
                        }]
                    })),
                    None => Err(err(-32002, format!("unknown resource {uri}"))),
                }
            },
            _ => Err(err(-32601, format!("method not found: {method}"))),
        };
        return Some(match result {
            Ok(r) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": r
            }),
            Err(e) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": e
            }),
        });
    }

    pub fn state(export: Export, files: &BTreeMap<String, Vec<u8>>, prefix: &str) -> Result<Self> {
        let index_path = format!("{prefix}index.json");
        let index: Json =
            serde_json::from_str(text(files, &index_path)?).with_context(|| format!("{index_path} is not JSON"))?;
        let law_dir = format!("{prefix}law/");
        let mut laws = BTreeMap::new();
        for (path, bytes) in files.range(law_dir.clone()..) {
            let Some(name) = path.strip_prefix(&law_dir) else {
                break;
            };
            if name.contains('/') || !name.ends_with(".json") {
                continue;
            }
            let v: Json = serde_json::from_slice(bytes).with_context(|| format!("{path} is not JSON"))?;
            let id =
                v
                    .get("law_id")
                    .and_then(|x| x.as_str())
                    .with_context(|| format!("{path} has no law_id"))?
                    .to_string();
            laws.insert(id, v);
        }
        let search = match files.get(&format!("{prefix}{}", horei_search::ROOT)) {
            None => None,
            Some(root) => {
                let file = |name: &str| {
                    return files
                        .get(&format!("{prefix}{name}"))
                        .cloned()
                        .with_context(|| format!("{prefix}{name} is missing"));
                };
                let root =
                    std::str::from_utf8(root)
                        .map_err(|e| e.to_string())
                        .and_then(horei_search::Root::from_json)
                        .map_err(|e| anyhow::anyhow!("{prefix}{}: {e}", horei_search::ROOT))?;
                Some(SearchIndex {
                    root: root,
                    postings: file(horei_search::POSTINGS)?,
                    docs: file(horei_search::DOCS)?,
                })
            },
        };
        let mut used_by: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for d in &export.decls {
            for dep in &d.deps {
                used_by.entry(dep.clone()).or_default().push(d.name.clone());
            }
        }
        return Ok(Service {
            export: export,
            index: index,
            laws: laws,
            search: search,
            used_by: used_by,
            views: BTreeMap::new(),
            full: Export::default(),
        });
    }
}

pub fn text<'f>(files: &'f BTreeMap<String, Vec<u8>>, path: &str) -> Result<&'f str> {
    let bytes = files.get(path).with_context(|| format!("{path} is missing"))?;
    return std::str::from_utf8(bytes).with_context(|| format!("{path} is not UTF-8"));
}

fn today() -> String {
    let days =
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() / 86_400)
            .unwrap_or(0) as
            i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 {
        mp + 3
    } else {
        mp - 9
    };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[derive(Serialize)]
struct Tool {
    description: &'static str,
    #[serde(rename = "inputSchema")]
    input_schema: Json,
    name: &'static str,
}
