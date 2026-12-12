#[cfg(test)]
mod tests;

use {
    crate::content::{
        Dir,
        Files,
        Version,
    },
    horei_api::{
        Decl,
        Value,
    },
    horei_eval::Interpreter,
    horei_search::decls::Loaded,
    serde::Serialize,
    serde_json::{
        Value as Json,
        json,
        value::RawValue,
    },
    std::{
        collections::BTreeMap,
        sync::Arc,
    },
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
const RULES_MAX: u64 = 1000;
const RULES_PAGE: u64 = 200;

fn err(code: i64, message: impl ToString) -> Json {
    json!({
        "code": code,
        "message": message.to_string()
    })
}

fn has_law(dir: &Dir, law_id: &str) -> bool {
    return dir
        .index
        .get("instruments")
        .and_then(|i| i.as_array())
        .is_some_and(|a| a.iter().any(|i| i.get("law_id").and_then(|x| x.as_str()) == Some(law_id)));
}

fn raw(v: Json) -> std::result::Result<Box<RawValue>, Json> {
    return Ok(serde_json::value::to_raw_value(&v).expect("JSON serializes"));
}

pub struct Service<'a> {
    pub files: &'a Files,
    pub version: &'a Version,
}

impl Service<'_> {
    async fn decls(&self, dir: &Dir, names: &[&str], closure: bool) -> Result<Loaded, String> {
        let key = self.version.key(&format!("{}{}", dir.prefix, horei_search::decls::PAGES));
        let mut loaded = Loaded::default();
        loop {
            let missing = loaded.missing(&dir.decls, names, closure);
            if missing.is_empty() {
                return Ok(loaded);
            }
            let fetched = futures_util::future::try_join_all(missing.iter().map(|&p| {
                let (a, b) = dir.decls.range(p);
                return self.range(&key, a, b);
            })).await?;
            for (p, bytes) in missing.into_iter().zip(fetched) {
                loaded.add(p, &bytes)?;
            }
        }
    }

    pub async fn handle(&self, msg: &Json) -> Option<Box<RawValue>> {
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(json!({ }));
        if method.starts_with("notifications/") || (id.is_none() && !method.is_empty()) {
            return None;
        }
        let id = id?;
        let result: std::result::Result<Box<RawValue>, Json> = match method {
            "initialize" => raw(json!({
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
            "ping" => raw(json!({ })),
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
                    description: "Rules that can be evaluated: name, provision cited, term and translations. There are many: give law_id to list one law's, and page with offset and limit; `total` is how many match.",
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "law_id": {
                                "type": "string",
                                "description": "Only rules citing this law"
                            },
                            "offset": {
                                "type": "integer",
                                "default": 0
                            },
                            "limit": {
                                "type": "integer",
                                "default": RULES_PAGE,
                                "maximum": RULES_MAX
                            }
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
                raw(json!({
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
                let _permit =
                    self.files.tool_calls.acquire().await.expect("the tool-call semaphore is never closed");
                let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({ }));
                let outline = &self.version.outline;
                let selected: std::result::Result<&Dir, String> = 'select: {
                    let args: &Json = &args;
                    let bills: Vec<&str> =
                        args
                            .get("bills")
                            .and_then(|b| b.as_array())
                            .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
                            .unwrap_or_default();
                    let id = match outline.with_bills(&bills) {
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
                            outline.in_force(&date).map(|v| v.id.as_str())
                        },
                    };
                    break 'select Ok(
                        id
                            .and_then(|id| self.version.dirs.get(&format!("view/{id}/")))
                            .unwrap_or_else(|| self.version.base()),
                    );
                };
                let dir = match selected {
                    Ok(s) => s,
                    Err(e) => {
                        break 'call raw(json!({
                            "content":[{
                                "type": "text",
                                "text": e
                            }],
                            "isError": true
                        }));
                    },
                };
                let out: std::result::Result<Box<RawValue>, String> = match name {
                    "get_form" => 'get_form: {
                        let rule = args.get("rule").and_then(|q| q.as_str()).unwrap_or("");
                        let loaded = match self.decls(dir, &[rule], true).await {
                            Ok(l) => l,
                            Err(e) => break 'get_form Err(e),
                        };
                        let closure = match loaded.closure(&dir.decls, &[rule]) {
                            Ok(c) => c,
                            Err(e) => break 'get_form Err(e),
                        };
                        Interpreter::with_decls(closure, &dir.facts)
                            .form(rule)
                            .map(|f| serde_json::value::to_raw_value(&f).expect("results serialize"))
                            .map_err(|e| e.to_string())
                    },
                    "evaluate" => 'evaluate: {
                        let rule = args.get("rule").and_then(|q| q.as_str()).unwrap_or("");
                        let inputs: BTreeMap<String, Value> =
                            match serde_json::from_value(args.get("inputs").cloned().unwrap_or(json!({ }))) {
                                Ok(i) => i,
                                Err(e) => break 'evaluate Err(format!("inputs: {e}. {INPUT_FORMAT}")),
                            };
                        let loaded = match self.decls(dir, &[rule], true).await {
                            Ok(l) => l,
                            Err(e) => break 'evaluate Err(e),
                        };
                        let closure = match loaded.closure(&dir.decls, &[rule]) {
                            Ok(c) => c,
                            Err(e) => break 'evaluate Err(e),
                        };
                        Interpreter::with_decls(closure, &dir.facts)
                            .evaluate(rule, &inputs)
                            .map(|r| serde_json::value::to_raw_value(&r).expect("results serialize"))
                            .map_err(|e| e.to_string())
                    },
                    _ => match name {
                        "list_views" => Ok({
                            let mut changed: BTreeMap<&str, &Json> = BTreeMap::new();
                            for v in self
                                .version
                                .base()
                                .index
                                .get("views")
                                .and_then(|v| v.as_array())
                                .into_iter()
                                .flatten() {
                                if let (Some(id), Some(names)) =
                                    (v.get("id").and_then(|i| i.as_str()), v.get("changed_decls")) {
                                    changed.insert(id, names);
                                }
                            }
                            let view = |v: &horei_api::View| {
                                json!({
                                    "id": v.id,
                                    "title": v.title,
                                    "source": v.source,
                                    "date": v.date,
                                    "combines": v.combines,
                                    "changed": changed.get(v.id.as_str()),
                                    "removed": v.removed
                                })
                            };
                            let today = today();
                            json!({
                                "today": today,
                                "in_force_today": outline.in_force(&today).map(|v| &v.id),
                                "amendments": outline.views.iter(
                                ).filter(|v| !v.is_pending()).map(view).collect::< Vec < _ >>(),
                                "bills": outline.bills().map(view).collect::< Vec < _ >>(),
                                "combinations": outline.views.iter(
                                ).filter(|v| !v.combines.is_empty()).map(view).collect::< Vec < _ >>(),
                                "conflicts": outline.conflicts,
                            })
                        }),
                        "list_laws" => Ok(dir.index.get("instruments").cloned().unwrap_or_else(|| json!([]))),
                        "list_rules" => 'list_rules: {
                            let law_id = args.get("law_id").and_then(|l| l.as_str());
                            let offset = args.get("offset").and_then(|o| o.as_u64()).unwrap_or(0) as usize;
                            let limit =
                                args.get("limit").and_then(|l| l.as_u64()).unwrap_or(RULES_PAGE).min(RULES_MAX) as
                                    usize;
                            let bytes = match self.whole(dir, horei_search::decls::RULES).await {
                                Ok(b) => b,
                                Err(e) => break 'list_rules Err(e),
                            };
                            horei_search::decls::rules_page(
                                &bytes,
                                law_id,
                                offset,
                                limit,
                            ).map(|(total, rules)| json!({
                                "total": total,
                                "offset": offset,
                                "rules": rules
                            }))
                        },
                        "search" => 'search: {
                            let query: &str = args.get("query").and_then(|q| q.as_str()).unwrap_or("");
                            let law_id = args.get("law_id").and_then(|q| q.as_str());
                            let path = args.get("path").and_then(|q| q.as_str());
                            let limit: usize = args.get("limit").and_then(|l| l.as_u64()).unwrap_or(20) as usize;

                            use horei_search::query::{
                                Pages,
                                Search,
                                snippet,
                            };

                            let root = &dir.search;
                            let scope = match (law_id, path) {
                                (None, _) => (0, root.count),
                                (Some(l), p) => {
                                    let Some(span) = root.law(l) else {
                                        break 'search Err(format!("unknown law {l}; list_laws gives the laws"));
                                    };
                                    match p.filter(|p| !p.is_empty()) {
                                        None => (span.first, span.end),
                                        Some(p) => {
                                            let tree = match self.law(dir, l).await {
                                                Ok(t) => t,
                                                Err(_) => break 'search Err(format!("law {l} has no statute text")),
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
                            let postings = self.version.key(&format!("{}{}", dir.prefix, horei_search::POSTINGS));
                            let docs = self.version.key(&format!("{}{}", dir.prefix, horei_search::DOCS));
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
                                while let Some(need) = s.step(root, &pages) {
                                    let got_postings =
                                        futures_util::future::try_join_all(need.postings.iter().map(|&p| {
                                            let (a, b) = root.postings_range(p);
                                            return self.range(&postings, a, b);
                                        }));
                                    let got_docs = futures_util::future::try_join_all(need.docs.iter().map(|&p| {
                                        let (a, b) = root.docs_range(p);
                                        return self.range(&docs, a, b);
                                    }));
                                    let (got_postings, got_docs) =
                                        match futures_util::future::try_join(got_postings, got_docs).await {
                                            Ok(got) => got,
                                            Err(e) => break 'search Err(e),
                                        };
                                    for (p, bytes) in need.postings.iter().zip(got_postings) {
                                        if let Err(e) = pages.add_postings(*p, &bytes) {
                                            break 'search Err(e);
                                        }
                                    }
                                    for (p, bytes) in need.docs.iter().zip(got_docs) {
                                        if let Err(e) = pages.add_docs(*p, &bytes) {
                                            break 'search Err(e);
                                        }
                                    }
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
                        },
                        "get_provision" => 'get_provision: {
                            let law_id: &str = args.get("law_id").and_then(|q| q.as_str()).unwrap_or("");
                            let path: &str = args.get("path").and_then(|q| q.as_str()).unwrap_or("");
                            let depth: usize = args.get("depth").and_then(|l| l.as_u64()).unwrap_or(2) as usize;
                            let law = match self.law(dir, law_id).await {
                                Ok(law) => law,
                                Err(e) => break 'get_provision Err(e),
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
                                    } else if let Some(cs) =
                                        obj.get("children").and_then(|c| c.as_array()).cloned() {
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
                            let names: Vec<&str> =
                                node
                                    .get("decls")
                                    .and_then(|d| d.as_array())
                                    .map(|a| a.iter().filter_map(|n| n.as_str()).collect())
                                    .unwrap_or_default();
                            let loaded = match self.decls(dir, &names, false).await {
                                Ok(l) => l,
                                Err(e) => break 'get_provision Err(e),
                            };
                            let mut decls: Vec<Json> = Vec::new();
                            for n in &names {
                                let d = match loaded.get(&dir.decls, n) {
                                    Ok(Some(r)) => &r.decl,
                                    Ok(None) => continue,
                                    Err(e) => break 'get_provision Err(e),
                                };
                                decls.push(json!({
                                    "name": d.name,
                                    "kind": d.kind,
                                    "term": d.term,
                                    "doc": d.doc,
                                    "evaluable": matches !(d.ir, Some(Decl::Function { .. }))
                                }));
                            }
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
                            let loaded = match self.decls(dir, &[name], false).await {
                                Ok(l) => l,
                                Err(e) => break 'get_declaration Err(e),
                            };
                            let r = match loaded.get(&dir.decls, name) {
                                Ok(Some(r)) => r,
                                Ok(None) => break 'get_declaration Err(
                                    format!("unknown declaration {name}; use search"),
                                ),
                                Err(e) => break 'get_declaration Err(e),
                            };
                            let d = &r.decl;
                            let mut v = json!(d);
                            v["usedBy"] = json!(r.used_by);
                            if let Some(p) = &d.provision {
                                v["citation"] = json!({
                                    "law_id": p.instrument.law_id,
                                    "path": p.path(),
                                    "title": p.instrument.title
                                });
                            }
                            break 'get_declaration Ok(v);
                        },
                        _ => break 'call Err(err(-32602, format!("unknown tool {name}"))),
                    }.map(|v: Json| serde_json::value::to_raw_value(&v).expect("results serialize")),
                };

                #[derive(Serialize)]
                #[serde(rename_all = "camelCase")]
                struct Done<'a> {
                    content: [Json; 0],
                    structured_content: &'a RawValue,
                }

                break 'call match out {
                    Ok(v) => Ok(serde_json::value::to_raw_value(&Done {
                        content: [],
                        structured_content: &v,
                    }).expect("tool results serialize")),
                    Err(e) => raw(json!({
                        "content":[{
                            "type": "text",
                            "text": e
                        }],
                        "isError": true
                    })),
                };
            },
            "resources/list" => raw(json!({
                "resources": self.version.base(
                ).index.get("instruments").and_then(|i| i.as_array()).map(|a| a.iter().map(|l| json!({
                    "uri": format !("horei://law/{}", l["law_id"].as_str().unwrap_or("")),
                    "name": l["title"].as_str().unwrap_or(""),
                    "description": format !(
                        "{} ({})",
                        l["law_num"].as_str().unwrap_or(""),
                        l["revision_id"].as_str().unwrap_or("")
                    ),
                    "mimeType": "application/json"
                })).collect::<Vec<_>>()).unwrap_or_default()
            })),
            "resources/read" => 'read: {
                let uri = params.get("uri").and_then(|u| u.as_str()).unwrap_or("");
                let Some(law_id) = uri.strip_prefix("horei://law/") else {
                    break 'read Err(err(-32002, format!("unknown resource {uri}")));
                };
                let base = self.version.base();
                if !has_law(base, law_id) {
                    break 'read Err(err(-32002, format!("unknown resource {uri}")));
                }
                match self.whole(base, &format!("law/{law_id}.json")).await {
                    Ok(bytes) => raw(json!({
                        "contents":[{
                            "uri": uri,
                            "mimeType": "application/json",
                            "text": String:: from_utf8_lossy(&bytes)
                        }]
                    })),
                    Err(e) => Err(err(-32603, e)),
                }
            },
            _ => Err(err(-32601, format!("method not found: {method}"))),
        };

        #[derive(Serialize)]
        struct Reply<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            error: Option<&'a Json>,
            id: &'a Json,
            jsonrpc: &'static str,
            #[serde(skip_serializing_if = "Option::is_none")]
            result: Option<&'a RawValue>,
        }

        let (result, error) = match &result {
            Ok(r) => (Some(&**r), None),
            Err(e) => (None, Some(e)),
        };
        return Some(serde_json::value::to_raw_value(&Reply {
            jsonrpc: "2.0",
            id: &id,
            result: result,
            error: error,
        }).expect("replies serialize"));
    }

    async fn law(&self, dir: &Dir, law_id: &str) -> Result<Json, String> {
        if !has_law(dir, law_id) {
            return Err(format!("unknown law {law_id}; see list_laws"));
        }
        let bytes = self.whole(dir, &format!("law/{law_id}.json")).await?;
        return serde_json::from_slice(&bytes).map_err(|e| format!("law/{law_id}.json: {e}"));
    }

    async fn range(&self, key: &str, start: u64, end: u64) -> Result<Arc<Vec<u8>>, String> {
        return match self.files.range(key, start, end).await {
            Ok(Some(b)) => Ok(b),
            Ok(None) => Err(format!("{key} is missing")),
            Err(e) => Err(format!("{e:#}")),
        };
    }

    async fn whole(&self, dir: &Dir, file: &str) -> Result<Arc<Vec<u8>>, String> {
        let key = self.version.key(&format!("{}{file}", dir.prefix));
        return match self.files.whole(&key, false).await {
            Ok(Some(b)) => Ok(b),
            Ok(None) => Err(format!("{key} is missing")),
            Err(e) => Err(format!("{e:#}")),
        };
    }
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
