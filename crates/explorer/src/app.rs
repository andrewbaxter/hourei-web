mod concept;

#[cfg(test)]
mod result_tests {
    use {
        horei_api::{
            Date,
            Value,
        },
        std::collections::BTreeMap,
        super::value_text,
    };

    #[test]
    fn formats_every_concrete_result_type() {
        assert_eq!(value_text(&Value::Nat(0u64.into())), "0");
        assert_eq!(value_text(&Value::Int((-2).into())), "-2");
        assert_eq!(value_text(&Value::Rat("1/20".parse().unwrap())), "1/20");
        assert_eq!(value_text(&Value::Some(Box::new(Value::Nat(42u64.into())))), "42");
        assert_eq!(value_text(&Value::Date(Date {
            year: 2026,
            month: 12,
            day: 5,
        })), "2026-12-05");
        assert_eq!(value_text(&Value::List(vec![Value::Bool(true), Value::None, Value::Ctor {
            ty: "«種別»".into(),
            name: "«内国法人»".into(),
            args: vec![],
        },])), "[true, none, «内国法人»]");
        assert_eq!(value_text(&Value::Ctor {
            ty: "«支払い»".into(),
            name: "分割".into(),
            args: vec![Value::Nat(1200u64.into()), Value::Nat(3u64.into())],
        }), "分割(1200, 3)");
        assert_eq!(value_text(&Value::Record {
            ty: "«結果»".into(),
            fields: BTreeMap::from([("amount".into(), Value::Nat(0u64.into())), ("due".into(), Value::Bool(false)),]),
        }), "{amount: 0, due: false}");
    }

    #[test]
    fn unknown_is_not_a_concrete_value() {
        assert_eq!(value_text(&Value::Unknown), "unknown");
    }
}
mod search;

use {
    crate::js::{
        El,
        self,
        style_export::*,
    },
    horei_api::{
        Decl,
        Export,
        FieldKind,
        FormField,
        TermStatus,
        Value,
    },
    horei_eval::Interpreter,
    serde_json::Value as Json,
    std::{
        cell::{
            Cell,
            RefCell,
        },
        collections::{
            BTreeMap,
            BTreeSet,
        },
        rc::Rc,
    },
    wasm_bindgen::{
        JsCast,
        prelude::*,
    },
};

thread_local!{
    static ROOT: RefCell<Option<Rc<Root>>> = const {
        RefCell::new(None)
    };
    static DATA: RefCell<Option<Rc<Data>>> = const {
        RefCell::new(None)
    };
    static QUERY: RefCell<String> = const {
        RefCell::new(String::new())
    };
}

thread_local!{
    static SHOWN_ARTICLE: RefCell<Option<String>> = const {
        RefCell::new(None)
    };
}

thread_local!{
    static CONTENT: RefCell<Option<(String, ContentStatus)>> = const {
        RefCell::new(None)
    };
}

fn article_target(full: &str) -> Option<(String, String)> {
    let (hash, query) = full.split_once('?').unwrap_or((full, ""));
    let rest = hash.strip_prefix("#/law/")?;
    let (law_id, path) = rest.split_once('/')?;
    let path: Vec<String> =
        path.split('/').map(|p| js_sys::decode_uri_component(p).map(String::from).unwrap_or_default()).collect();
    return Some((format!("{law_id}/{}?{query}", path[0]), path.join("/")));
}

#[derive(Default)]
struct Asked {
    loading: Cell<bool>,
    show_all: Cell<bool>,
    touched: RefCell<BTreeSet<String>>,
}

fn build(export: Export, index: Json, dir: String) -> Data {
    let mut by_name = BTreeMap::new();
    let mut short_names: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut used_by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut terms = Vec::new();
    for (i, d) in export.decls.iter().enumerate() {
        by_name.insert(d.name.clone(), i);
        short_names.entry(short(&d.name).to_string()).or_default().push(d.name.clone());
        for dep in &d.deps {
            used_by.entry(dep.clone()).or_default().push(d.name.clone());
        }
        if let Some(term) = &d.term {
            terms.push((term.source.clone(), d.name.clone()));
        }
    }
    terms.sort_by_key(|(s, _)| std::cmp::Reverse(s.chars().count()));
    let mut defines_into: BTreeMap<String, Vec<(String, horei_api::Definition)>> = BTreeMap::new();
    let mut applied_by: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    let mut part_of_index: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for d in &export.decls {
        for def in &d.defines {
            defines_into.entry(def.name.clone()).or_default().push((d.name.clone(), def.clone()));
        }
        if let Some(a) = &d.applies {
            applied_by.entry((a.law_id.clone(), a.path.clone())).or_default().push(d.name.clone());
        }
        for p in concept::part_of(&export, &by_name, d) {
            part_of_index.entry((p.law_id, p.path)).or_default().push(d.name.clone());
        }
    }
    let mut vectors_by_fn: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, v) in export.vectors.iter().enumerate() {
        vectors_by_fn.entry(v.fn_.clone()).or_default().push(i);
    }
    return Data {
        defines_into: defines_into,
        applied_by: applied_by,
        part_of_index: part_of_index,
        vectors_by_fn: vectors_by_fn,
        index: index,
        export: export,
        by_name: by_name,
        short_names: short_names,
        used_by: used_by,
        terms: terms,
        laws: RefCell::new(BTreeMap::new()),
        dir: dir,
        view: None,
        amended: BTreeSet::new(),
        added: BTreeSet::new(),
        search: RefCell::new(None),
    };
}

fn children(n: &Json) -> Vec<&Json> {
    return n.get("children").and_then(|c| c.as_array()).map(|a| a.iter().collect()).unwrap_or_default();
}

#[derive(Clone, Default, PartialEq)]
struct Choice {
    at: Option<String>,
    bills: Vec<String>,
}

impl Choice {
    fn query(&self) -> String {
        let mut parts = Vec::new();
        if !self.bills.is_empty() {
            parts.push(format!("bills={}", js_sys::encode_uri_component(&self.bills.join(","))));
        } else if let Some(at) = &self.at {
            parts.push(format!("at={}", js_sys::encode_uri_component(at)));
        }
        return if parts.is_empty() {
            String::new()
        } else {
            format!("?{}", parts.join("&"))
        };
    }
}

fn code(s: &str) -> El {
    return leaf_code_inline(LeafCodeInlineArgs { text: s.into() }).root;
}

fn concept_href(name: &str) -> String {
    return page_href(&format!("concept/{}", js_sys::encode_uri_component(name)));
}

async fn content_status() -> Result<ContentStatus, JsValue> {
    let text = js::fetch_text("content/latest.json").await?;
    return serde_json::from_str(&text).map_err(|e| JsValue::from_str(&format!("content/latest.json: {e}")));
}

fn content_url(rel: &str) -> String {
    let id = CONTENT.with(|c| c.borrow().as_ref().map(|(id, _)| id.clone())).expect("content loaded");
    format!("content/{id}/{rel}")
}

#[derive(Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContentStatus {
    error: Option<String>,
    id: Option<String>,
    ir_version: Option<u32>,
    site_version: Option<u32>,
}

struct Data {
    added: BTreeSet<String>,
    amended: BTreeSet<String>,
    applied_by: BTreeMap<(String, String), Vec<String>>,
    by_name: BTreeMap<String, usize>,
    defines_into: BTreeMap<String, Vec<(String, horei_api::Definition)>>,
    dir: String,
    export: Export,
    index: Json,
    laws: RefCell<BTreeMap<String, Rc<Json>>>,
    part_of_index: BTreeMap<(String, String), Vec<String>>,
    search: RefCell<Option<Rc<search::Index>>>,
    short_names: BTreeMap<String, Vec<String>>,
    terms: Vec<(String, String)>,
    used_by: BTreeMap<String, Vec<String>>,
    vectors_by_fn: BTreeMap<String, Vec<usize>>,
    view: Option<horei_api::View>,
}

impl Data {
    fn decl(&self, name: &str) -> Option<&horei_api::DeclExport> {
        return self.by_name.get(name).map(|&i| &self.export.decls[i]);
    }

    fn has_snapshot(&self, law_id: &str) -> bool {
        return self.instruments().iter().any(|i| i.get("law_id").and_then(|x| x.as_str()) == Some(law_id));
    }

    fn instruments(&self) -> Vec<&Json> {
        return self
            .index
            .get("instruments")
            .and_then(|i| i.as_array())
            .map(|a| a.iter().collect())
            .unwrap_or_default();
    }

    async fn law(&self, law_id: &str) -> Result<Rc<Json>, JsValue> {
        if let Some(l) = self.laws.borrow().get(law_id) {
            return Ok(l.clone());
        }
        let text = js::fetch_text(&content_url(&format!("{}law/{law_id}.json", self.dir))).await?;
        let v: Json = serde_json::from_str(&text).map_err(|e| JsValue::from_str(&e.to_string()))?;
        let rc = Rc::new(v);
        self.laws.borrow_mut().insert(law_id.to_string(), rc.clone());
        return Ok(rc);
    }

    fn part_of(&self, decl: &horei_api::DeclExport) -> Vec<concept::PartOf> {
        return concept::part_of(&self.export, &self.by_name, decl);
    }
}

fn data() -> Rc<Data> {
    return DATA.with(|d| d.borrow().clone()).expect("data loaded");
}

fn descendant_decls(n: &Json, out: &mut Vec<String>) {
    for c in children(n) {
        out.extend(own_decls(c));
        descendant_decls(c, out);
    }
}

fn egov_href(law_id: &str) -> String {
    format!("https://laws.e-gov.go.jp/law/{law_id}")
}

fn fill_content_notice(el: &El) {
    el.set_inner_html("");
    let Some((shown, status)) = CONTENT.with(|c| c.borrow().clone()) else {
        return;
    };
    if status.id.as_deref().is_some_and(|id| id != shown) {
        el.append_child(&text(&format!("{} ", t("contentNew")))).unwrap();
        let reload = link(&t("reload"), "#");
        js::on(&reload, "click", |ev| {
            ev.prevent_default();
            js::window().location().reload().expect("reloading the page");
        });
        el.append_child(&reload).unwrap();
    }
    if let Some(e) = &status.error {
        el.append_child(&note(&format!("{} ({e})", t("contentStale")))).unwrap();
    }
}

fn find<'a>(n: &'a Json, path: &str) -> Option<&'a Json> {
    if n.get("path").and_then(|p| p.as_str()) == Some(path) {
        return Some(n);
    }
    return children(n).into_iter().find_map(|c| find(c, path));
}

fn form_href(name: &str) -> String {
    return page_href(&format!("form/{}", js_sys::encode_uri_component(name)));
}

fn form_href_with(name: &str, inputs: &BTreeMap<String, Value>) -> String {
    let base = form_href(name);
    if inputs.is_empty() {
        return base;
    }
    return with_param(base, "in", &serde_json::to_string(inputs).unwrap_or_default());
}

struct FormState {
    inputs: RefCell<BTreeMap<String, Value>>,
}

fn go(path: &str, choice: &Choice) {
    let _ = js::window().location().set_hash(&format!("/{path}{}", choice.query()));
}

fn inline(children: Vec<El>) -> El {
    return cont_inline(ContInlineArgs { children: children }).root;
}

fn kind_label(kind: &str) -> String {
    let en = js::locale_en();
    return match kind {
        "constitution" => {
            if en {
                "Constitution"
            } else {
                "憲法"
            }
        },
        "act" => {
            if en {
                "Act"
            } else {
                "法律"
            }
        },
        "cabinetOrder" => {
            if en {
                "Cabinet Order"
            } else {
                "政令"
            }
        },
        "ordinance" => {
            if en {
                "Ordinance"
            } else {
                "府省令"
            }
        },
        "rule" => {
            if en {
                "Rule"
            } else {
                "規則"
            }
        },
        "publicNotice" => {
            if en {
                "Public Notice"
            } else {
                "告示"
            }
        },
        "localOrdinance" => {
            if en {
                "Local Ordinance"
            } else {
                "条例"
            }
        },
        "adminGuidance" => {
            if en {
                "Administrative guidance"
            } else {
                "行政指導"
            }
        },
        "caseLaw" => {
            if en {
                "Case law"
            } else {
                "判例"
            }
        },
        other => other,
    }.to_string();
}

fn law_href(law_id: &str, path: Option<&str>) -> String {
    return match path {
        Some(p) => page_href(&format!("law/{law_id}/{p}")),
        None => page_href(&format!("law/{law_id}")),
    };
}

fn link(text: &str, href: &str) -> El {
    return leaf_link(LeafLinkArgs {
        text: text.into(),
        href: href.into(),
        title: None,
    }).root;
}

fn link_code(name: &str) -> El {
    let a = leaf_link(LeafLinkArgs {
        text: String::new(),
        href: concept_href(name),
        title: None,
    }).root;
    a.append_child(&code(name)).unwrap();
    return a;
}

fn link_lean(d: &Data, src: &str, self_name: &str) -> Vec<El> {
    let mut out = Vec::new();
    let mut rest = src;
    while let Some(start) = rest.find('«') {
        let after = &rest[start..];
        let Some(end) = after.find('»') else {
            break
        };
        let token = &after[..end + '»'.len_utf8()];
        out.push(text(&rest[..start]));
        match d.short_names.get(token) {
            Some(c) if c.len() == 1 && c[0] != self_name => {
                out.push(link(token, &concept_href(&c[0])))
            },
            _ => out.push(text(token)),
        }
        rest = &after[end + '»'.len_utf8()..];
    }
    out.push(text(rest));
    return out;
}

fn node_label(n: &Json) -> String {
    return ["title", "caption"]
        .iter()
        .filter_map(|k| n.get(*k).and_then(|v| v.as_str()))
        .collect::<Vec<_>>()
        .join("　");
}

fn note(s: &str) -> El {
    return leaf_note(LeafNoteArgs { text: s.into() }).root;
}

fn note_inline(s: &str) -> El {
    return leaf_pill(LeafPillArgs {
        text: s.into(),
        title: None,
    }).root;
}

fn own_decls(n: &Json) -> Vec<String> {
    return n.get("decls").and_then(|x| x.as_array()).map(|a| {
        return a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
    }).unwrap_or_default();
}

fn page_href(path: &str) -> String {
    format!("#/{path}{}", QUERY.with(|q| q.borrow().clone()))
}

fn par(children: Vec<El>) -> El {
    return cont_par(ContParArgs { children: children }).root;
}

fn provision_link(p: &horei_api::Provision) -> El {
    let path = p.path();
    let title = if p.instrument.title.is_empty() {
        p.instrument.law_id.clone()
    } else {
        p.instrument.title.clone()
    };
    if !data().has_snapshot(&p.instrument.law_id) {
        return inline(
            vec![
                link(&format!("{title} {path}"), &egov_href(&p.instrument.law_id)),
                text(" "),
                note_inline(&t("notInCorpus")),
            ],
        );
    }
    return link(&format!("{title} {path}"), &law_href(&p.instrument.law_id, Some(&path)));
}

type Redraw = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

fn render_field(
    d: &Rc<Data>,
    asked: &Rc<Asked>,
    f: &FormField,
    path: &str,
    initial: Option<&Value>,
    set: Setter,
) -> El {
    let initial = initial.filter(|v| !matches!(v, Value::Unknown)).cloned();
    let set: Setter = if matches!(f.kind, FieldKind::Record { .. }) {
        set
    } else {
        let (asked, path) = (asked.clone(), path.to_string());
        Rc::new(move |v| {
            asked.touched.borrow_mut().insert(path.clone());
            set(v)
        })
    };
    let control: El = match &f.kind {
        FieldKind::Bool => {
            let sel = {
                let set = set.clone();
                select(&[("true", t("yes")), ("false", t("no"))], true, move |v| {
                    set(match v.as_str() {
                        "true" => Some(Value::Bool(true)),
                        "false" => Some(Value::Bool(false)),
                        _ => None,
                    })
                })
            };
            if let Some(Value::Bool(b)) = initial {
                js::set_input_value(&sel, &b.to_string());
                set(Some(Value::Bool(b)));
            }
            sel
        },
        FieldKind::Nat | FieldKind::Int | FieldKind::Rat => {
            let numeric_kind = f.kind.clone();
            let placeholder = match f.kind {
                FieldKind::Rat => "integer, decimal, or numerator/denominator",
                _ => "integer",
            };
            let i = input_text(InputTextArgs {
                kind: "text".into(),
                placeholder: Some(placeholder.into()),
                value: None,
                size: 0.0,
            }).root;
            if let Some(v @ (Value::Nat(_) | Value::Int(_) | Value::Rat(_))) = &initial {
                js::set_input_value(&i, &value_text(v));
                set(Some(v.clone()));
            }
            let i2 = i.clone();
            js::on(&i, "input", move |_| {
                let value = js::input_value(&i2);
                let value = value.trim();
                set(match numeric_kind {
                    FieldKind::Nat => value.parse().ok().map(Value::Nat),
                    FieldKind::Int => value.parse().ok().map(Value::Int),
                    FieldKind::Rat => value.parse().ok().map(Value::Rat),
                    _ => unreachable!(),
                })
            });
            i
        },
        FieldKind::Date => {
            let i = input_text(InputTextArgs {
                kind: "date".into(),
                placeholder: None,
                value: None,
                size: 0.0,
            }).root;
            if let Some(Value::Date(v)) = &initial {
                js::set_input_value(&i, &value_text(&Value::Date(*v)));
                set(Some(Value::Date(*v)));
            }
            let i2 = i.clone();
            js::on(&i, "input", move |_| {
                let v = js::input_value(&i2);
                let parts: Vec<u64> = v.split('-').filter_map(|p| p.parse().ok()).collect();
                set(if parts.len() == 3 {
                    Some(Value::Date(horei_api::Date {
                        year: parts[0],
                        month: parts[1],
                        day: parts[2],
                    }))
                } else {
                    None
                });
            });
            i
        },
        FieldKind::Enum { ty, args, ctors } => {
            let ty = ty.clone();
            let args = args.clone();
            let opts: Vec<(&str, String)> = ctors.iter().map(|c| {
                return (
                    c.name.as_str(),
                    c.doc.as_ref().map(|doc| format!("{} — {doc}", c.name)).unwrap_or_else(|| c.name.clone()),
                );
            }).collect();
            let selected = Rc::new(RefCell::new(String::new()));
            let values: Rc<RefCell<Vec<Option<Value>>>> = Rc::new(RefCell::new(Vec::new()));
            let sub = stack(vec![]);
            let emit: Rc<dyn Fn()> = {
                let (set, ty, selected, values) = (set.clone(), ty.clone(), selected.clone(), values.clone());
                Rc::new(move || {
                    let name = selected.borrow().clone();
                    set(if name.is_empty() {
                        None
                    } else {
                        Some(Value::Ctor {
                            ty: ty.clone(),
                            name: name,
                            args: values
                                .borrow()
                                .iter()
                                .map(|value| value.clone().unwrap_or(Value::Unknown))
                                .collect(),
                        })
                    })
                })
            };
            let choose: Rc<dyn Fn(String, Vec<Value>)> = {
                let (d, asked, ctors, selected, values, sub, emit, path, args) =
                    (
                        d.clone(),
                        asked.clone(),
                        ctors.clone(),
                        selected.clone(),
                        values.clone(),
                        sub.clone(),
                        emit.clone(),
                        path.to_string(),
                        args.clone(),
                    );
                Rc::new(move |name: String, init: Vec<Value>| {
                    *selected.borrow_mut() = name.clone();
                    let field_count =
                        ctors.iter().find(|ctor| ctor.name == name).map(|ctor| ctor.fields.len()).unwrap_or(0);
                    *values.borrow_mut() = vec![
                        None;
                        field_count
                    ];
                    sub.set_inner_html("");
                    if !name.is_empty() {
                        match Interpreter::new(&d.export).constructor_form(&ty, &args, &name) {
                            Ok(fields) => {
                                for (i, field) in fields.into_iter().enumerate() {
                                    let (values, emit) = (values.clone(), emit.clone());
                                    let set_field: Setter = Rc::new(move |value| {
                                        if let Some(slot) = values.borrow_mut().get_mut(i) {
                                            *slot = value;
                                        }
                                        emit();
                                    });
                                    sub
                                        .append_child(
                                            &render_field(
                                                &d,
                                                &asked,
                                                &field,
                                                &format!("{path}[{i}]"),
                                                init.get(i),
                                                set_field,
                                            ),
                                        )
                                        .unwrap();
                                }
                            },
                            Err(error) => {
                                sub.append_child(&leaf_pre(LeafPreArgs { text: error.to_string() }).root).unwrap();
                            },
                        }
                    }
                    emit();
                })
            };
            let sel = {
                let choose = choose.clone();
                select(&opts, true, move |name| choose(name, Vec::new()))
            };
            if let Some(Value::Ctor { name, args, .. }) = initial {
                js::set_input_value(&sel, &name);
                choose(name, args);
            }
            cont_control_group(ContControlGroupArgs { children: vec![sel, sub] }).root
        },
        FieldKind::Option { inner } => {
            let inner_val: Rc<RefCell<Option<Value>>> = Rc::new(RefCell::new(None));
            let mode: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
            let sub = stack(vec![]);
            js::set_hidden(&sub, true);
            let emit: Rc<dyn Fn()> = {
                let (set, inner_val, mode) = (set.clone(), inner_val.clone(), mode.clone());
                Rc::new(move || match mode.borrow().as_str() {
                    "none" => set(Some(Value::None)),
                    "some" => set(
                        Some(Value::Some(Box::new(inner_val.borrow().clone().unwrap_or(Value::Unknown)))),
                    ),
                    _ => set(None),
                })
            };
            let sel = {
                let (sub, mode, emit) = (sub.clone(), mode.clone(), emit.clone());
                select(&[("none", t("optNone")), ("some", t("optSome"))], true, move |v| {
                    js::set_hidden(&sub, v != "some");
                    *mode.borrow_mut() = v;
                    emit();
                })
            };
            let inner_set: Setter = {
                let (inner_val, emit) = (inner_val.clone(), emit.clone());
                Rc::new(move |v| {
                    *inner_val.borrow_mut() = v;
                    emit();
                })
            };
            let inner_initial = match &initial {
                Some(Value::Some(v)) => Some(&**v),
                _ => None,
            };
            sub.append_child(&render_field(d, asked, inner, &format!("{path}?"), inner_initial, inner_set)).unwrap();
            let initial_mode = match &initial {
                Some(Value::None) => Some("none"),
                Some(Value::Some(_)) => Some("some"),
                _ => None,
            };
            if let Some(m) = initial_mode {
                js::set_input_value(&sel, m);
                js::set_hidden(&sub, m != "some");
                *mode.borrow_mut() = m.to_string();
                emit();
            }
            cont_control_group(ContControlGroupArgs { children: vec![sel, sub] }).root
        },
        FieldKind::List { elem } => {
            let items: Rc<RefCell<Vec<Option<Value>>>> = Rc::new(RefCell::new(Vec::new()));
            let known = Rc::new(RefCell::new(false));
            let editor = cont_list_editor(ContListEditorArgs { add_label: t("add") });
            js::set_hidden(&editor.root, true);
            let emit: Rc<dyn Fn()> = {
                let (set, items, known) = (set.clone(), items.clone(), known.clone());
                Rc::new(move || {
                    if *known.borrow() {
                        set(
                            Some(
                                Value::List(
                                    items.borrow().iter().map(|v| v.clone().unwrap_or(Value::Unknown)).collect(),
                                ),
                            ),
                        )
                    } else {
                        set(None)
                    }
                })
            };
            let redraw: Redraw = Rc::new(RefCell::new(None));
            {
                let (d, asked, elem, f_name, path, items, emit, redraw_ref, items_el) =
                    (
                        d.clone(),
                        asked.clone(),
                        (**elem).clone(),
                        f.name.clone(),
                        path.to_string(),
                        items.clone(),
                        emit.clone(),
                        redraw.clone(),
                        editor.items.clone(),
                    );
                let f = Rc::new(move || {
                    items_el.set_inner_html("");
                    let n = items.borrow().len();
                    for i in 0 .. n {
                        let (items_i, emit_i) = (items.clone(), emit.clone());
                        let set_i: Setter = Rc::new(move |v| {
                            if let Some(slot) = items_i.borrow_mut().get_mut(i) {
                                *slot = v;
                            }
                            emit_i();
                        });
                        let mut sub = elem.clone();
                        sub.name = format!("{f_name}[{i}]");
                        let current = items.borrow()[i].clone();
                        let body = render_field(&d, &asked, &sub, &format!("{path}[{i}]"), current.as_ref(), set_i);
                        let row = cont_list_row(ContListRowArgs {
                            remove_label: t("remove"),
                            body: body,
                        });
                        let (items_r, emit_r, redraw_r) = (items.clone(), emit.clone(), redraw_ref.clone());
                        js::on(&row.remove, "click", move |_| {
                            items_r.borrow_mut().remove(i);
                            if let Some(r) = redraw_r.borrow().clone() {
                                r();
                            }
                            emit_r();
                        });
                        items_el.append_child(&row.root).unwrap();
                    }
                });
                *redraw.borrow_mut() = Some(f);
            }
            {
                let (items, emit, redraw) = (items.clone(), emit.clone(), redraw.clone());
                js::on(&editor.add, "click", move |_| {
                    items.borrow_mut().push(None);
                    if let Some(r) = redraw.borrow().clone() {
                        r();
                    }
                    emit();
                });
            }
            let sel = {
                let (root, known, emit) = (editor.root.clone(), known.clone(), emit.clone());
                select(&[("known", t("known"))], true, move |v| {
                    *known.borrow_mut() = v == "known";
                    js::set_hidden(&root, v != "known");
                    emit();
                })
            };
            if let Some(Value::List(xs)) = initial {
                js::set_input_value(&sel, "known");
                js::set_hidden(&editor.root, false);
                *known.borrow_mut() = true;
                *items.borrow_mut() = xs.into_iter().map(Some).collect();
                if let Some(r) = redraw.borrow().clone() {
                    r();
                }
                emit();
            }
            cont_control_group(ContControlGroupArgs { children: vec![sel, editor.root] }).root
        },
        FieldKind::Record { ty, fields } => {
            let values: Rc<RefCell<BTreeMap<String, Value>>> = Rc::new(RefCell::new(BTreeMap::new()));
            let ty = ty.clone();
            let emit: Rc<dyn Fn()> = {
                let (set, values, ty) = (set.clone(), values.clone(), ty.clone());
                Rc::new(move || {
                    set(Some(Value::Record {
                        ty: ty.clone(),
                        fields: values.borrow().clone(),
                    }))
                })
            };
            let mut kids = Vec::new();
            for sub in fields {
                let (values, emit, key) = (values.clone(), emit.clone(), sub.name.clone());
                let set_sub: Setter = Rc::new(move |v| {
                    match v {
                        Some(v) => values.borrow_mut().insert(key.clone(), v),
                        None => values.borrow_mut().remove(&key),
                    };
                    emit();
                });
                let sub_initial = match &initial {
                    Some(Value::Record { fields, .. }) => fields.get(&sub.name),
                    _ => None,
                };
                kids.push(render_field(d, asked, sub, &format!("{path}.{}", sub.name), sub_initial, set_sub));
            }
            emit();
            return cont_fieldset(ContFieldsetArgs {
                legend: f.name.clone(),
                tag: Some(ty),
                doc: f.doc.clone(),
                children: kids,
                path: path.to_string(),
            }).root;
        },
    };
    let source = f.fact.as_ref().map(|fact| {
        let mut parts =
            vec![
                text(&format!("{}: ", t("declaredIn"))),
                link_code(&fact.owner),
                code(&format!(".{}", fact.field)),
            ];
        if let Some(p) = d.decl(&fact.owner).and_then(|o| o.provision.as_ref()) {
            parts.push(text(" — "));
            parts.push(provision_link(p));
        }
        return inline(parts);
    });
    return cont_form_field(ContFormFieldArgs {
        name: f.name.clone(),
        doc: f.doc.clone(),
        terms: f.terms.iter().enumerate().map(|(i, ft)| {
            let last = !f.terms[i + 1..].iter().any(|later| later.term.status == ft.term.status);
            return term_card(&ft.decl, &ft.term, ft.provision.as_ref(), last);
        }).collect(),
        source: source,
        control: control,
        path: path.to_string(),
    }).root;
}

struct Root {
    export: Export,
    index: Json,
    views: RefCell<BTreeMap<String, Rc<Data>>>,
}

impl Root { }

async fn route() {
    let mut full = js::window().location().hash().unwrap_or_default();
    if let Some(rest) = full.strip_prefix("#/decl/") {
        full = format!("#/concept/{rest}");
        js::set_hash_quietly(&full, false);
    }
    if let Some((key, path)) = article_target(&full) {
        if SHOWN_ARTICLE.with(|s| s.borrow().as_deref() == Some(key.as_str())) {
            let class = class_selected(ClassSelectedArgs {}).value;
            if let Ok(list) = js::document().query_selector_all(&format!(".{class}")) {
                for i in 0 .. list.length() {
                    if let Some(el) = list.get(i).and_then(|n| n.dyn_into::<El>().ok()) {
                        js::set_class(&el, &class, false);
                    }
                }
            }
            if let Some(el) = js::document().get_element_by_id(&format!("p-{path}")) {
                js::set_class(&el, &class, true);
                el.scroll_into_view();
            }
            return;
        }
    }
    {
        let old = js::PAGE_CLOSURES.with(|c| std::mem::take(&mut *c.borrow_mut()));
        js::LAST_PAGE_CLOSURES.with(|c| *c.borrow_mut() = old);
    }
    let root = ROOT.with(|r| r.borrow().clone()).expect("root loaded");
    let (hash, choice) = match full.split_once('?') {
        Some((h, q)) => (h.to_string(), {
            let query: &str = q;
            let mut c = Choice::default();
            for pair in query.split('&') {
                let Some((k, v)) = pair.split_once('=') else {
                    continue;
                };
                let v = js_sys::decode_uri_component(v).map(String::from).unwrap_or_default();
                match k {
                    "at" if !v.is_empty() => c.at = Some(v),
                    "bills" => {
                        c.bills = v.split(',').filter(|b| !b.is_empty()).map(String::from).collect()
                    },
                    _ => { },
                }
            }
            c
        }),
        None => (full.clone(), Choice::default()),
    };
    let q = full.split_once('?').and_then(|(_, qs)| search::param(qs, "q")).unwrap_or_default();
    let mark = full.split_once('?').and_then(|(_, qs)| search::param(qs, "mark")).unwrap_or_default();
    let form_inputs: BTreeMap<String, Value> =
        full
            .split_once('?')
            .and_then(|(_, qs)| search::param(qs, "in"))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
    QUERY.with(|q| *q.borrow_mut() = choice.query());
    let shown = 'resolve: {
        let export: &Export = &root.export;
        let choice: &Choice = &choice;
        if !choice.bills.is_empty() {
            let bills: Vec<&str> = choice.bills.iter().map(String::as_str).collect();
            match export.with_bills(&bills) {
                horei_api::Selection::View(v) => break 'resolve Shown::View(Some(v.id.clone())),
                horei_api::Selection::Conflict(c) => break 'resolve Shown::Conflict(c.clone()),
                horei_api::Selection::NotBuilt => break 'resolve Shown::NotBuilt,
                horei_api::Selection::Enacted => { },
            }
        }
        let date = choice.at.clone().unwrap_or_else(today);
        break 'resolve Shown::View(export.in_force(&date).map(|v| v.id.clone()));
    };
    let view = match &shown {
        Shown::View(v) => v.clone(),
        _ => root.export.in_force("9999-12-31").map(|v| v.id.clone()),
    };
    let view_data: Result<Rc<Data>, JsValue> = async {
        let view: Option<&str> = view.as_deref();
        let key = view.unwrap_or("");
        if let Some(d) = root.views.borrow().get(key) {
            return Ok::<Rc<Data>, JsValue>(d.clone());
        }
        let d = match view.and_then(|id| root.export.views.iter().find(|v| v.id == id)) {
            Some(v) => {
                let dir = format!("view/{}/", js_sys::encode_uri_component(&v.id));
                let text = js::fetch_text(&content_url(&format!("{dir}index.json"))).await?;
                let index: Json = serde_json::from_str(&text).map_err(|e| JsValue::from_str(&e.to_string()))?;
                let export = root.export.view(&v.id).expect("view exists");
                let mut d = build(export, index, dir);
                for decl in &v.decls {
                    match root.export.decl(&decl.name) {
                        Some(base) if base.source != decl.source => {
                            d.amended.insert(decl.name.clone());
                        },
                        None => {
                            d.added.insert(decl.name.clone());
                        },
                        _ => { },
                    }
                }
                d.view = Some(v.clone());
                d
            },
            None => build(Export {
                views: Vec::new(),
                conflicts: Vec::new(),
                ..root.export.clone()
            }, root.index.clone(), String::new()),
        };
        let d = Rc::new(d);
        root.views.borrow_mut().insert(key.to_string(), d.clone());
        return Ok(d);
    }.await;
    let d = match view_data {
        Ok(d) => d,
        Err(e) => {
            let body = js::document().body().expect("body");
            body.set_inner_html("");
            body.append_child(&leaf_pre(LeafPreArgs { text: format!("{e:?}") }).root).unwrap();
            return;
        },
    };
    DATA.with(|s| *s.borrow_mut() = Some(d.clone()));
    let path = hash.trim_start_matches('#').trim_start_matches('/').to_string();
    let bar = 'view_bar: {
        let root: &Root = &root;
        let d: &Data = &d;
        let choice: &Choice = &choice;
        let shown: &Shown = &shown;
        let path: &str = &path;
        if root.export.views.is_empty() {
            break 'view_bar None;
        }
        let date = input_text(InputTextArgs {
            kind: "date".into(),
            placeholder: None,
            value: Some(choice.at.clone().unwrap_or_else(today)),
            size: 0.0,
        }).root;
        {
            let path = path.to_string();
            let el = date.clone();
            js::on(&date, "change", move |_| {
                let v = js::input_value(&el);
                let at = Some(v).filter(|v| !v.is_empty() && *v != today());
                go(&path, &Choice {
                    at: at,
                    bills: Vec::new(),
                });
            });
        }
        let mut bills: Vec<&horei_api::View> = root.export.bills().collect();
        bills.sort_by(|a, b| a.id.cmp(&b.id));
        let checks: Vec<El> = bills.iter().map(|b| {
            let c = input_check(InputCheckArgs {
                label: b.title.clone(),
                checked: choice.bills.contains(&b.id),
            });
            let path = path.to_string();
            let id = b.id.clone();
            let current = choice.clone();
            js::on(&c.input, "change", move |_| {
                let mut next = current.clone();
                if next.bills.contains(&id) {
                    next.bills.retain(|x| x != &id);
                } else {
                    next.bills.push(id.clone());
                    next.bills.sort();
                }
                go(&path, &next);
            });
            return c.root;
        }).collect();
        let summary = match &d.view {
            None => t("stateBase"),
            Some(v) => match &v.date {
                Some(date) => format!("{date} {}: {}", t("stateFrom"), v.title),
                None => format!("{} {}", t("stateBills"), v.title),
            },
        };
        let detail = d.view.as_ref().map(|v| {
            let mut parts =
                vec![
                    format!("{} {}", t("amended"), d.amended.len()),
                    format!("{} {}", t("added"), d.added.len()),
                    format!("{} {}", t("repealed"), v.removed.len()),
                ];
            if v.is_pending() {
                parts.push(t("billsNote"));
            }
            return parts.join(" · ");
        });
        let warning = match shown {
            Shown::Conflict(c) => Some(format!("{}: {}", t("conflict"), c.reason)),
            Shown::NotBuilt => Some(t("notBuilt")),
            Shown::View(_) => None,
        };
        break 'view_bar Some(cont_view_bar(ContViewBarArgs {
            date_label: t("asOf"),
            date: date,
            bills_label: t("bills"),
            bills: checks,
            summary: summary,
            detail: detail,
            warning: warning,
        }).root);
    };
    let parts: Vec<String> = hash.trim_start_matches('#').trim_start_matches('/').split('/').map(|p| {
        return js_sys::decode_uri_component(p).map(String::from).unwrap_or_default();
    }).collect();
    let mut crumbs = vec![link(&t("laws"), &page_href(""))];
    let status = {
        let el = inline(vec![]);
        el.set_id("content-status");
        fill_content_notice(&el);
        el
    };
    let body = match parts.first().map(String::as_str) {
        None | Some("") => {
            let d: &Data = &d;
            let rows: Vec<Vec<El>> = d
                .instruments()
                .iter()
                .map(|i| {
                    let id = i["law_id"].as_str().unwrap_or("");
                    let title = i["title"].as_str().filter(|s| !s.is_empty()).unwrap_or(id);
                    vec![
                        link(title, &law_href(id, None)),
                        text(&i.get("kind").and_then(|k| k.as_str()).map(kind_label).unwrap_or_default()),
                        code(i["revision_id"].as_str().unwrap_or("")),
                        {
                            let i: &Json = i;
                            let (cited, covered, partial, none) = {
                                let c = |k: &str| {
                                    return i
                                        .get("counts")
                                        .and_then(|c| c.get(k))
                                        .and_then(|v| v.as_f64())
                                        .unwrap_or(0.0);
                                };
                                (c("cited"), c("covered"), c("partial"), c("none"))
                            };
                            let title =
                                format!(
                                    "{}: {cited}, {}: {covered}, {}: {partial}, {}: {none}",
                                    t("cited"),
                                    t("covered"),
                                    t("partial"),
                                    t("none")
                                );
                            inline(
                                vec![
                                    leaf_coverage_bar(LeafCoverageBarArgs {
                                        cited: cited,
                                        covered: covered,
                                        partial: partial,
                                        none: none,
                                        title: title,
                                    }).root,
                                    text(" "),
                                    note_inline(
                                        &format!("{}+{}/{}", cited, covered, cited + covered + partial + none),
                                    ),
                                ],
                            )
                        },
                        text(&i.get("decls").and_then(|x| x.as_u64()).unwrap_or(0).to_string()),
                    ]
                })
                .chain(
                    d
                        .index
                        .get("unpinned")
                        .and_then(|i| i.as_array())
                        .map(|a| a.iter().collect::<Vec<&Json>>())
                        .unwrap_or_default()
                        .iter()
                        .map(|i| {
                            let id = i["law_id"].as_str().unwrap_or("");
                            let title = i["title"].as_str().filter(|s| !s.is_empty()).unwrap_or(id);
                            vec![
                                link(title, &egov_href(id)),
                                text(&i.get("kind").and_then(|k| k.as_str()).map(kind_label).unwrap_or_default()),
                                note_inline(&t("notInCorpus")),
                                note_inline(&t("external")),
                                text(&i.get("decls").and_then(|x| x.as_u64()).unwrap_or(0).to_string()),
                            ]
                        }),
                )
                .collect();
            let table = cont_table(ContTableArgs {
                headers: vec![t("laws"), String::new(), "e-Gov".into(), t("coverage"), t("decls")],
                rows: rows,
            }).root;
            let totals =
                format!(
                    "{} {}, {} {}",
                    d.index.get("decls").and_then(|x| x.as_u64()).unwrap_or(0),
                    t("decls"),
                    d.index.get("vectors").and_then(|x| x.as_u64()).unwrap_or(0),
                    t("vectors")
                );
            let mut top = vec![page_title(PageTitleArgs {
                title: t("laws"),
                subtitle: None,
            }).root, table, note(&totals)];
            if d.instruments().iter().any(|i| i.get("enacted_text").and_then(|x| x.as_bool()) == Some(true)) {
                top.push(note(&t("enactedText")));
            }
            let changes = 'view_changes: {
                let Some(v) = d.view.as_ref() else {
                    break 'view_changes None;
                };
                let mut names: Vec<(&String, String)> =
                    d
                        .amended
                        .iter()
                        .map(|n| (n, t("amended")))
                        .chain(d.added.iter().map(|n| (n, t("added"))))
                        .collect();
                names.sort();
                let mut out = vec![cont_link_list(ContLinkListArgs {
                    hrefs: names.iter().map(|(n, _)| concept_href(n)).collect(),
                    texts: names.iter().map(|(n, _)| short(n).to_string()).collect(),
                    notes: names.iter().map(|(n, _)| d.decl(n).and_then(term_text).unwrap_or_default()).collect(),
                    pill_texts: names.iter().map(|(_, label)| label.clone()).collect(),
                    pill_hrefs: names.iter().map(|(n, _)| concept_href(n)).collect(),
                }).root];
                if !v.removed.is_empty() {
                    let mut line = vec![text(&format!("{}: ", t("repealed")))];
                    for (i, n) in v.removed.iter().enumerate() {
                        if i > 0 {
                            line.push(text("、"));
                        }
                        line.push(code(short(n)));
                    }
                    out.push(par(line));
                }
                let rebuilt = v.decls.len() - d.amended.len() - d.added.len();
                if rebuilt > 0 {
                    out.push(note(&format!("{rebuilt} {}", t("rebuilt"))));
                }
                if !v.failed.is_empty() {
                    out.push(note(&format!("{} ({})", t("brokenTests"), v.failed.len())));
                    for f in v.failed.iter().filter(|f| !f.reason.ends_with("which does not hold under this view")) {
                        let first = f.source.lines().next().unwrap_or("");
                        let why = f.reason.lines().take(3).collect::<Vec<_>>().join(" ");
                        out.push(par(vec![code(first), text(" — "), text(&why)]));
                    }
                }
                break 'view_changes Some(stack(out));
            };
            if let Some(changes) = changes {
                top.push(section(&t("changesHere"), changes));
            }
            top.push(
                par(vec![link(&t("ai"), &page_href("ai")), text(" · "), link(&t("mcp"), &page_href("mcp"))]),
            );
            stack(top)
        },
        Some("law") if parts.len() >= 2 => {
            match d.law(&parts[1]).await {
                Ok(law) => {
                    {
                        let tree = concept::Tree::new(&law);
                        let chain =
                            parts
                                .get(2)
                                .and_then(|article| tree.chain(article))
                                .map(|c| c.to_vec())
                                .unwrap_or_default();
                        crumbs.extend(concept::placement_crumbs(&d, &concept::Placement::Law {
                            law_id: parts[1].clone(),
                            chain: chain,
                        }));
                    }
                    if parts.len() >= 3 {
                        let path = parts[2..].join("/");
                        let mark: &str = &mark;
                        let mut base: BTreeMap<String, String> = BTreeMap::new();
                        if d.view.is_some() {
                            let base_law: Option<Json> =
                                js::fetch_text(&content_url(&format!("law/{}.json", parts[1])))
                                    .await
                                    .ok()
                                    .and_then(|s| serde_json::from_str(&s).ok());
                            let mut todo: Vec<&Json> = base_law.iter().map(|l| &l["root"]).collect();
                            while let Some(n) = todo.pop() {
                                if let (Some(p), Some(s)) =
                                    (
                                        n.get("path").and_then(|x| x.as_str()),
                                        n.get("text").and_then(|x| x.as_str()),
                                    ) {
                                    base.insert(p.to_string(), s.to_string());
                                }
                                todo.extend(children(n));
                            }
                        }
                        'view_article: {
                            let d: &Rc<Data> = &d;
                            let law_id: &str = &parts[1];
                            let law: &Json = &law;
                            let path: &str = &path;
                            let article = path.split('/').next().unwrap_or(path);
                            let Some(node) = find(&law["root"], article) else {
                                break 'view_article note(&format!("{}: {path}", t("notFound")));
                            };

                            fn render(
                                d: &Rc<Data>,
                                law_id: &str,
                                n: &Json,
                                inherited: &[String],
                                selected: &str,
                                mark: &str,
                                base: &BTreeMap<String, String>,
                            ) -> El {
                                let path = n.get("path").and_then(|p| p.as_str()).map(str::to_string);
                                let status = n.get("status").and_then(|s| s.as_str()).unwrap_or("").to_string();
                                let own = own_decls(n);
                                let decls: Vec<String> = if !own.is_empty() {
                                    own.clone()
                                } else if status == "covered" {
                                    inherited.to_vec()
                                } else {
                                    let mut v = Vec::new();
                                    descendant_decls(n, &mut v);
                                    v
                                };
                                let (button, panel, anchor, id) = match &path {
                                    Some(p) => {
                                        let panel = cont_lean_panel(ContLeanPanelArgs {}).root;
                                        let btn = input_provision_button(InputProvisionButtonArgs {
                                            status: status.clone(),
                                            count: own.len() as f64,
                                            path: p.clone(),
                                            label: match status.as_str() {
                                                "cited" => format!("{}: {} ({})", t("lean"), t("cited"), own.len()),
                                                "covered" | "partial" => format!("{}: {}", t("lean"), t(&status)),
                                                _ => t("none"),
                                            },
                                        }).root;
                                        let filled = Rc::new(RefCell::new(false));
                                        let (d2, panel2, decls2, p2) =
                                            (d.clone(), panel.clone(), decls.clone(), p.clone());
                                        js::on(&btn, "click", move |_| {
                                            if !*filled.borrow() {
                                                *filled.borrow_mut() = true;
                                                if decls2.is_empty() {
                                                    panel2
                                                        .append_child(
                                                            &par(
                                                                vec![
                                                                    text(&t("notYet")),
                                                                    text(" "),
                                                                    code(&format!("@[provision \"{p2}\"]")),
                                                                ],
                                                            ),
                                                        )
                                                        .unwrap();
                                                } else {
                                                    for name in &decls2 {
                                                        let card = 'decl_card: {
                                                            let d: &Data = &d2;
                                                            let Some(decl) = d.decl(name) else {
                                                                break 'decl_card note(&format!("{name}?"));
                                                            };
                                                            let mut header =
                                                                vec![link_code(name), leaf_pill(LeafPillArgs {
                                                                    text: decl.kind.clone(),
                                                                    title: None,
                                                                }).root];
                                                            if matches!(decl.ir, Some(Decl::Function { .. })) {
                                                                header.push(leaf_pill_link(LeafPillLinkArgs {
                                                                    text: t("form"),
                                                                    href: form_href(name),
                                                                }).root);
                                                            }
                                                            let src =
                                                                decl
                                                                    .source
                                                                    .clone()
                                                                    .unwrap_or_else(|| decl.type_.clone());
                                                            break 'decl_card cont_decl_card(ContDeclCardArgs {
                                                                header: header,
                                                                body: leaf_code_block(
                                                                    LeafCodeBlockArgs {
                                                                        children: link_lean(d, &src, name),
                                                                    },
                                                                ).root,
                                                            }).root;
                                                        };
                                                        panel2.append_child(&card).unwrap();
                                                    }
                                                }
                                            }
                                            let hidden_class = class_hidden(ClassHiddenArgs {}).value;
                                            js::set_hidden(&panel2, !panel2.class_list().contains(&hidden_class));
                                        });
                                        (
                                            Some(btn),
                                            Some(panel),
                                            Some(
                                                leaf_anchor(
                                                    LeafAnchorArgs { href: law_href(law_id, Some(p)) },
                                                ).root,
                                            ),
                                            Some(format!("p-{p}")),
                                        )
                                    },
                                    None => (None, None, None, None),
                                };
                                let title = node_label(n);
                                let body_text =
                                    n.get("text").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(|s| {
                                        let old = match &path {
                                            Some(p) if !base.is_empty() => Some(
                                                base.get(p).map(String::as_str).unwrap_or(""),
                                            ),
                                            _ => None,
                                        };
                                        if let Some(old) = old.filter(|old| *old != s) {
                                            let (a, b): (Vec<char>, Vec<char>) =
                                                (old.chars().collect(), s.chars().collect());
                                            let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
                                            let suf =
                                                a[pre..]
                                                    .iter()
                                                    .rev()
                                                    .zip(b[pre..].iter().rev())
                                                    .take_while(|(x, y)| x == y)
                                                    .count();
                                            let piece = |c: &[char]| c.iter().collect::<String>();
                                            return inline(vec![text(&piece(&b[..pre])), leaf_edit(LeafEditArgs {
                                                inserted: false,
                                                text: piece(&a[pre .. a.len() - suf]),
                                            }).root, leaf_edit(LeafEditArgs {
                                                inserted: true,
                                                text: piece(&b[pre .. b.len() - suf]),
                                            }).root, text(&piece(&b[b.len() - suf..]))]);
                                        }
                                        let links: Vec<&Json> =
                                            n
                                                .get("links")
                                                .and_then(|l| l.as_array())
                                                .map(|a| a.iter().collect())
                                                .unwrap_or_default();
                                        let d: &Data = d;

                                        fn flush(buf: &mut String, out: &mut Vec<El>) {
                                            if !buf.is_empty() {
                                                out.push(text(buf));
                                                buf.clear();
                                            }
                                        }

                                        let chars: Vec<char> = s.chars().collect();
                                        let mut refs: Vec<(usize, usize, String, String)> = Vec::new();
                                        for l in &links {
                                            let (Some(start), Some(len), Some(law_id), Some(path)) =
                                                (
                                                    l.get("start").and_then(|x| x.as_u64()),
                                                    l.get("len").and_then(|x| x.as_u64()),
                                                    l.get("law_id").and_then(|x| x.as_str()),
                                                    l.get("path").and_then(|x| x.as_str()),
                                                ) else {
                                                    continue
                                                };
                                            let href = if d.has_snapshot(law_id) {
                                                law_href(law_id, Some(path))
                                            } else {
                                                egov_href(law_id)
                                            };
                                            refs.push(
                                                (
                                                    start as usize,
                                                    len as usize,
                                                    href,
                                                    format!("{} {path}", concept::law_title(d, law_id)),
                                                ),
                                            );
                                        }
                                        let mut phrases: Vec<(usize, usize, bool)> = Vec::new();
                                        let mut at = 0;
                                        while at < chars.len() {
                                            let rest: String = chars[at..].iter().collect();
                                            match ["内閣府令・財務省令", "主務省令", "内閣府令", "財務省令", "政令", "省令"]
                                                .iter()
                                                .find(|x| rest.starts_with(&format!("{x}で定める"))) {
                                                Some(x) => {
                                                    let len = x.chars().count() + 4;
                                                    phrases.push((at, len, *x == "政令"));
                                                    at += len;
                                                },
                                                None => at += 1,
                                            }
                                        }

                                        struct Filled {
                                            cabinet: Vec<bool>,
                                            href: String,
                                            source: Vec<char>,
                                            title: String,
                                            words: Vec<char>,
                                        }

                                        let mut filled: Vec<Filled> = Vec::new();
                                        for o in &own {
                                            let suppliers: Vec<&String> =
                                                d
                                                    .defines_into
                                                    .get(o.as_str())
                                                    .map(Vec::as_slice)
                                                    .unwrap_or_default()
                                                    .iter()
                                                    .filter(|(_, def)| def.role == horei_api::DefinitionRole::FillIn)
                                                    .map(|(s, _)| s)
                                                    .collect();
                                            let places: BTreeSet<(String, String, bool)> =
                                                suppliers
                                                    .iter()
                                                    .filter_map(|s| d.decl(s)?.provision.as_ref())
                                                    .map(
                                                        |p| (
                                                            p.instrument.law_id.clone(),
                                                            p.path(),
                                                            p.instrument.kind == horei_api::SourceKind::CabinetOrder,
                                                        ),
                                                    )
                                                    .collect();
                                            if places.is_empty() {
                                                continue;
                                            }
                                            let href = match places.iter().next() {
                                                Some((law_id, path, _)) if
                                                    places.len() == 1 && d.has_snapshot(law_id) => {
                                                    law_href(law_id, Some(path))
                                                },
                                                _ => concept_href(o),
                                            };
                                            let title =
                                                format!(
                                                    "{} {}",
                                                    t("filledBy"),
                                                    suppliers
                                                        .iter()
                                                        .map(|s| concept::cite_label(d, s))
                                                        .collect::<BTreeSet<_>>()
                                                        .into_iter()
                                                        .collect::<Vec<_>>()
                                                        .join(", "),
                                                );
                                            filled.push(Filled {
                                                source: d
                                                    .decl(o)
                                                    .and_then(|x| x.term.as_ref())
                                                    .map(|x| x.source.chars().collect())
                                                    .unwrap_or_default(),
                                                href: href,
                                                title: title,
                                                cabinet: places.iter().map(|x| x.2).collect(),
                                                words: std::iter::once(o.as_str())
                                                    .chain(suppliers.iter().map(|s| s.as_str()))
                                                    .map(short)
                                                    .collect::<Vec<_>>()
                                                    .join("|")
                                                    .chars()
                                                    .collect(),
                                            });
                                        }
                                        let mut owner: Vec<Option<usize>> = vec![
                                            None;
                                            phrases.len()
                                        ];
                                        for (k, Filled { source, .. }) in filled.iter().enumerate() {
                                            if source.is_empty() {
                                                continue;
                                            }
                                            for start in 0 ..= chars.len().saturating_sub(source.len()) {
                                                if chars[start .. start + source.len()] != source[..] {
                                                    continue;
                                                }
                                                for (j, (at, len, _)) in phrases.iter().enumerate() {
                                                    if *at >= start && at + len <= start + source.len() {
                                                        owner[j] = Some(k);
                                                    }
                                                }
                                            }
                                        }
                                        let claimed = owner.clone();
                                        for (j, (at, len, cabinet)) in phrases.iter().enumerate() {
                                            if owner[j].is_some() {
                                                continue;
                                            }
                                            let candidates: Vec<usize> =
                                                (0 .. filled.len())
                                                    .filter(|k| filled[*k].cabinet.contains(cabinet))
                                                    .collect();
                                            let after = &chars[at + len .. (at + len + 20).min(chars.len())];
                                            let score = |k: usize| {
                                                let words = &filled[k].words;
                                                return (1 ..= after.len())
                                                    .take_while(|n| words.windows(*n).any(|w| w == &after[..*n]))
                                                    .last()
                                                    .unwrap_or(0);
                                            };
                                            let best = candidates.iter().map(|k| score(*k)).max().unwrap_or(0);
                                            let top: Vec<usize> =
                                                candidates.iter().copied().filter(|k| score(*k) == best).collect();
                                            let unclaimed: Vec<usize> =
                                                candidates
                                                    .iter()
                                                    .copied()
                                                    .filter(|k| !claimed.contains(&Some(*k)))
                                                    .collect();
                                            owner[j] = match (&top[..], &unclaimed[..]) {
                                                ([k], _) if best >= 2 => Some(*k),
                                                (_, [k]) => Some(*k),
                                                _ => None,
                                            };
                                        }
                                        for (j, (at, len, _)) in phrases.iter().enumerate() {
                                            let Some(k) = owner[j] else {
                                                continue
                                            };
                                            if refs.iter().all(|x| x.0 + x.1 <= *at || at + len <= x.0) {
                                                refs.push(
                                                    (*at, *len, filled[k].href.clone(), filled[k].title.clone()),
                                                );
                                            }
                                        }
                                        refs.sort();
                                        let mut out = Vec::new();
                                        let mut buf = String::new();
                                        let mut i = 0;
                                        let mut r = 0;
                                        while i < chars.len() {
                                            while r < refs.len() && refs[r].0 < i {
                                                r += 1;
                                            }
                                            if let Some((start, len, href, title)) =
                                                refs.get(r).filter(|x| x.0 == i && x.1 > 0) {
                                                let end = (start + len).min(chars.len());
                                                flush(&mut buf, &mut out);
                                                out.push(leaf_ref_link(LeafRefLinkArgs {
                                                    text: chars[i .. end].iter().collect(),
                                                    href: href.clone(),
                                                    title: Some(title.clone()),
                                                }).root);
                                                i = end;
                                                r += 1;
                                                continue;
                                            }
                                            let rest: String = chars[i..].iter().collect();
                                            if !mark.is_empty() && rest.starts_with(mark) {
                                                flush(&mut buf, &mut out);
                                                out.push(leaf_mark(LeafMarkArgs { text: mark.to_string() }).root);
                                                i += mark.chars().count();
                                                continue;
                                            }
                                            if let Some((term, name)) =
                                                d.terms.iter().find(|(term, _)| rest.starts_with(term.as_str())) {
                                                let end = i + term.chars().count();
                                                let inner = refs[r..].iter().take_while(|x| x.0 < end).count();
                                                if refs[r .. r + inner].iter().all(|x| x.0 + x.1 <= end) {
                                                    flush(&mut buf, &mut out);
                                                    let piece =
                                                        |from: usize, to: usize| leaf_term_link(LeafTermLinkArgs {
                                                            text: chars[from .. to].iter().collect(),
                                                            href: concept_href(name),
                                                            title: name.clone(),
                                                        }).root;
                                                    for (start, len, href, title) in &refs[r .. r + inner] {
                                                        if *start > i {
                                                            out.push(piece(i, *start));
                                                        }
                                                        out.push(leaf_ref_link(LeafRefLinkArgs {
                                                            text: chars[*start .. start + len].iter().collect(),
                                                            href: href.clone(),
                                                            title: Some(title.clone()),
                                                        }).root);
                                                        i = start + len;
                                                    }
                                                    if i < end {
                                                        out.push(piece(i, end));
                                                    }
                                                    i = end;
                                                    r += inner;
                                                    continue;
                                                }
                                            }
                                            buf.push(chars[i]);
                                            i += 1;
                                        }
                                        flush(&mut buf, &mut out);
                                        return inline(out);
                                    });
                                let pills = match &path {
                                    Some(p) => 'statement_pills: {
                                        let d: &Data = d;
                                        let path: &str = p;
                                        let own: &[String] = &own;
                                        const SHOWN: usize = 3;
                                        let pill_link = |label: String, href: String| {
                                            return leaf_pill_link(LeafPillLinkArgs {
                                                text: label,
                                                href: href,
                                            }).root;
                                        };
                                        let capped = |out: &mut Vec<El>, mut items: Vec<(String, String)>| {
                                            let mut seen = BTreeSet::new();
                                            items.retain(|(label, _)| seen.insert(label.clone()));
                                            for (label, href) in items.iter().take(SHOWN) {
                                                out.push(pill_link(label.clone(), href.clone()));
                                            }
                                            if items.len() > SHOWN {
                                                out.push(note_inline(&format!("+{}", items.len() - SHOWN)));
                                            }
                                        };
                                        let quoted = |name: &str| {
                                            let title = concept::concept_title(d, name);
                                            return if title.starts_with('«') {
                                                title
                                            } else {
                                                format!("«{title}»")
                                            };
                                        };
                                        let mut out = Vec::new();
                                        let users: Vec<&String> =
                                            d
                                                .part_of_index
                                                .get(&(law_id.to_string(), path.to_string()))
                                                .map(|v| v.iter().filter(|u| !own.contains(u)).collect())
                                                .unwrap_or_default();
                                        capped(
                                            &mut out,
                                            users
                                                .iter()
                                                .map(
                                                    |u| (format!("{} {}", t("partOf"), quoted(u)), concept_href(u)),
                                                )
                                                .collect(),
                                        );
                                        let (mut filled, mut defines, mut open, mut examples) =
                                            (Vec::new(), Vec::new(), false, Vec::new());
                                        for o in own {
                                            let Some(decl) = d.decl(o) else {
                                                continue
                                            };
                                            let into =
                                                d
                                                    .defines_into
                                                    .get(o.as_str())
                                                    .map(Vec::as_slice)
                                                    .unwrap_or_default();
                                            for (supplier, def) in into {
                                                let key = match def.role {
                                                    horei_api::DefinitionRole::FillIn => "filledBy",
                                                    horei_api::DefinitionRole::Reading => "readBy",
                                                };
                                                filled.push(
                                                    (
                                                        format!("{} {}", t(key), concept::cite_label(d, supplier)),
                                                        concept_href(supplier),
                                                    ),
                                                );
                                            }
                                            open |=
                                                into.is_empty() &&
                                                    decl
                                                        .term
                                                        .as_ref()
                                                        .is_some_and(|x| x.status == TermStatus::Delegated);
                                            for def in &decl.defines {
                                                let key = match (def.role, def.part) {
                                                    (horei_api::DefinitionRole::Reading, _) => "reads",
                                                    (horei_api::DefinitionRole::FillIn, true) => "definesPart",
                                                    (horei_api::DefinitionRole::FillIn, false) => "defines",
                                                };
                                                defines.push(
                                                    (
                                                        format!("{} {}", t(key), quoted(&def.name)),
                                                        concept_href(&def.name),
                                                    ),
                                                );
                                            }
                                            let n = d.vectors_by_fn.get(o.as_str()).map(Vec::len).unwrap_or(0);
                                            if n > 0 {
                                                examples.push((n, concept_href(o)));
                                            }
                                        }
                                        capped(&mut out, filled);
                                        if open {
                                            out.push(note_inline(&t("openInput")));
                                        }
                                        capped(&mut out, defines);
                                        let applied: Vec<(String, String)> =
                                            d
                                                .applied_by
                                                .get(&(law_id.to_string(), path.to_string()))
                                                .map(Vec::as_slice)
                                                .unwrap_or_default()
                                                .iter()
                                                .map(
                                                    |a| (
                                                        format!("{} {}", t("appliedBy"), concept::cite_label(d, a)),
                                                        concept_href(a),
                                                    ),
                                                )
                                                .collect();
                                        capped(&mut out, applied);
                                        if let Some((_, href)) = examples.first() {
                                            let total: usize = examples.iter().map(|(n, _)| n).sum();
                                            out.push(pill_link(format!("{} {total}", t("examples")), href.clone()));
                                        }
                                        break 'statement_pills out;
                                    },
                                    None => vec![],
                                };
                                let pass_down: Vec<String> = if own.is_empty() {
                                    inherited.to_vec()
                                } else {
                                    own.clone()
                                };
                                let kids =
                                    children(n)
                                        .into_iter()
                                        .map(|c| render(d, law_id, c, &pass_down, selected, mark, base))
                                        .collect();
                                return cont_statute_element(ContStatuteElementArgs {
                                    status: status,
                                    id: id,
                                    button: button,
                                    title_href: path
                                        .as_ref()
                                        .filter(|_| !title.is_empty())
                                        .map(|p| law_href(law_id, Some(p))),
                                    anchor: if title.is_empty() {
                                        anchor
                                    } else {
                                        None
                                    },
                                    title: if title.is_empty() {
                                        None
                                    } else {
                                        Some(title)
                                    },
                                    text: body_text,
                                    pills: pills,
                                    selected: path.as_deref() == Some(selected),
                                    panel: panel,
                                    children: kids,
                                }).root;
                            }

                            let mut out = vec![page_title(PageTitleArgs {
                                title: law["title"].as_str().unwrap_or("").into(),
                                subtitle: Some(
                                    link(law["law_num"].as_str().unwrap_or(""), &law_href(law_id, None)),
                                ),
                            }).root, render(d, law_id, node, &[], path, mark, &base)];
                            let tree = concept::Tree::new(law);
                            if let Some(g) = concept::glossary(d, law_id, &tree, Some(article)) {
                                out.push(g);
                            }
                            break 'view_article stack(out);
                        }
                    } else {
                        let law_id: &str = &parts[1];
                        let law: &Json = &law;

                        fn build(law_id: &str, n: &Json) -> El {
                            let label = node_label(n);
                            let tag = n.get("tag").and_then(|x| x.as_str()).unwrap_or("");
                            if tag == "Article" || tag.starts_with("Appdx") {
                                let status = n.get("status").and_then(|s| s.as_str()).unwrap_or("none");
                                let path = n.get("path").and_then(|p| p.as_str());
                                let lab =
                                    inline(
                                        vec![
                                            leaf_status_dot(LeafStatusDotArgs { status: status.into() }).root,
                                            link(if label.is_empty() {
                                                n["tag"].as_str().unwrap_or("")
                                            } else {
                                                &label
                                            }, &law_href(law_id, path)),
                                        ],
                                    );
                                return cont_toc_node(ContTocNodeArgs {
                                    label: lab,
                                    children: vec![],
                                    container: false,
                                }).root;
                            }
                            let kids =
                                children(n)
                                    .into_iter()
                                    .filter(|c| c.get("tag").and_then(|x| x.as_str()) != Some("Paragraph"))
                                    .map(|c| build(law_id, c))
                                    .collect();
                            return cont_toc_node(ContTocNodeArgs {
                                label: text(if label.is_empty() {
                                    n["tag"].as_str().unwrap_or("")
                                } else {
                                    &label
                                }),
                                children: kids,
                                container: true,
                            }).root;
                        }

                        let subtitle =
                            inline(
                                vec![
                                    text(law["law_num"].as_str().unwrap_or("")),
                                    text(" · "),
                                    code(law["revision_id"].as_str().unwrap_or("")),
                                ],
                            );
                        let mut out =
                            vec![
                                page_title(PageTitleArgs {
                                    title: law["title"].as_str().unwrap_or("").into(),
                                    subtitle: Some(subtitle),
                                }).root,
                                cont_toc_root(
                                    ContTocRootArgs {
                                        children: children(&law["root"])
                                            .into_iter()
                                            .map(|c| build(law_id, c))
                                            .collect(),
                                    },
                                ).root,
                            ];
                        let tree = concept::Tree::new(law);
                        if let Some(g) = concept::glossary(&d, law_id, &tree, None) {
                            out.insert(1, g);
                        }
                        stack(out)
                    }
                },
                Err(e) => {
                    crumbs.push(link(&parts[1], &law_href(&parts[1], None)));
                    leaf_pre(LeafPreArgs { text: format!("{e:?}") }).root
                },
            }
        },
        Some("concept") if parts.len() >= 2 => concept::view_concept(&d, &parts[1], &mut crumbs).await,
        Some("form") if parts.len() >= 2 => {
            crumbs.extend(concept::concept_crumbs(&d, &parts[1]).await);
            crumbs.push(link(&t("form"), &form_href(&parts[1])));
            'view_form: {
                let d: &Rc<Data> = &d;
                let name: &str = &parts[1];
                let Some(decl) = d.decl(name) else {
                    break 'view_form note(&format!("{}: {name}", t("notFound")));
                };
                let schema = match Interpreter::new(&d.export).form(name) {
                    Ok(s) => s,
                    Err(e) => {
                        break 'view_form leaf_pre(LeafPreArgs { text: e.to_string() }).root;
                    },
                };
                let state = Rc::new(FormState { inputs: RefCell::new(BTreeMap::new()) });
                let asked = Rc::new(Asked::default());
                let result_slot = stack(vec![]);
                let fields = stack(vec![]);
                let refresh: Rc<dyn Fn()> = {
                    let (d, state, result_slot, fields, name, asked) =
                        (
                            d.clone(),
                            state.clone(),
                            result_slot.clone(),
                            fields.clone(),
                            name.to_string(),
                            asked.clone(),
                        );
                    Rc::new(move || {
                        js::set_hash_quietly(&form_href_with(&name, &state.inputs.borrow()), false);
                        let r = Interpreter::new(&d.export).evaluate(&name, &state.inputs.borrow());
                        result_slot.set_inner_html("");
                        let needed_class = class_needed(ClassNeededArgs {}).value;
                        match r {
                            Err(e) => result_slot
                                .append_child(&leaf_pre(LeafPreArgs { text: e.to_string() }).root)
                                .map(|_| ())
                                .unwrap(),
                            Ok(ev) => {
                                let next: Vec<String> = ev.next.iter().map(ToString::to_string).collect();
                                let show_all = asked.show_all.get();
                                let touched = asked.touched.borrow();
                                if let Ok(list) = fields.query_selector_all("[data-path]") {
                                    for i in 0 .. list.length() {
                                        if let Some(el) = list.get(i).and_then(|n| n.dyn_into::<El>().ok()) {
                                            let p = el.get_attribute("data-path").unwrap_or_default();
                                            js::set_class(&el, &needed_class, next.contains(&p));
                                            let shown = show_all || next.iter().chain(touched.iter()).any(|q| {
                                                let (inner, outer): (&str, &str) = (q, &p);
                                                return inner
                                                    .strip_prefix(outer)
                                                    .map(
                                                        |rest| rest.is_empty() || rest.starts_with(['.', '[', '?']),
                                                    )
                                                    .unwrap_or(false);
                                            });
                                            js::set_hidden(&el, !shown);
                                        }
                                    }
                                }
                                let (state_s, title) = match &ev.value {
                                    Value::Bool(true) => ("true", t("true")),
                                    Value::Bool(false) => ("false", t("false")),
                                    Value::Unknown => ("unknown", t("unknownResult")),
                                    Value::None => ("na", t("notApplicable")),
                                    value => ("value", value_text(value)),
                                };
                                let mut lines = Vec::new();
                                if state_s == "unknown" && !next.is_empty() {
                                    let mut parts = vec![text(&format!("{}: ", t("next")))];
                                    for (i, p) in next.iter().enumerate() {
                                        if i > 0 {
                                            parts.push(text(", "));
                                        }
                                        parts.push(code(p));
                                    }
                                    lines.push(inline(parts));
                                    let later = ev.needed.len().saturating_sub(next.len());
                                    if later > 0 {
                                        lines.push(text(&format!("+{later} {}", t("remaining"))));
                                    }
                                }
                                let mut parts = vec![text(&format!("{}: ", t("consulted")))];
                                for (i, c) in ev.consulted.iter().enumerate() {
                                    if i > 0 {
                                        parts.push(text(", "));
                                    }
                                    parts.push(link(short(c), &concept_href(c)));
                                }
                                lines.push(inline(parts));
                                result_slot.append_child(&leaf_result_box(LeafResultBoxArgs {
                                    state: state_s.into(),
                                    title: format!("{}: {title}", t("result")),
                                    lines: lines,
                                }).root).unwrap();
                            },
                        }
                    })
                };
                asked.loading.set(true);
                for f in &schema {
                    let (state2, refresh2, asked2, pname) =
                        (state.clone(), refresh.clone(), asked.clone(), f.name.clone());
                    let set: Setter = Rc::new(move |v| {
                        match v {
                            Some(v) => state2.inputs.borrow_mut().insert(pname.clone(), v),
                            None => state2.inputs.borrow_mut().remove(&pname),
                        };
                        if !asked2.loading.get() {
                            refresh2();
                        }
                    });
                    fields
                        .append_child(&render_field(d, &asked, f, &f.name, form_inputs.get(&f.name), set))
                        .unwrap();
                }
                asked.loading.set(false);
                refresh();
                let toggle = input_button(InputButtonArgs {
                    text: t("showAll"),
                    primary: false,
                }).root;
                {
                    let (asked, refresh, toggle2) = (asked.clone(), refresh.clone(), toggle.clone());
                    js::on(&toggle, "click", move |_| {
                        asked.show_all.set(!asked.show_all.get());
                        toggle2.set_text_content(Some(&t(if asked.show_all.get() {
                            "showAsked"
                        } else {
                            "showAll"
                        })));
                        refresh();
                    });
                }
                let mut subtitle = vec![code(name)];
                if let Some(p) = &decl.provision {
                    subtitle.push(text(" "));
                    subtitle.push(provision_link(p));
                }
                let mut out = vec![page_title(PageTitleArgs {
                    title: concept::concept_title(d, name),
                    subtitle: Some(inline(subtitle)),
                }).root];
                if let Some(doc) = &decl.doc {
                    out.push(par(vec![text(doc)]));
                }
                if let Some(term) = &decl.term {
                    out.push(term_card(name, term, None, true));
                }
                out.push(result_slot);
                out.push(note(&t("formIntro")));
                out.push(fields);
                out.push(par(vec![toggle]));
                break 'view_form stack(out);
            }
        },
        Some("mcp") => {
            crumbs.push(link(&t("mcp"), &page_href("mcp")));
            {
                let default_url =
                    format!(
                        "{}mcp",
                        js::window()
                            .location()
                            .href()
                            .unwrap_or_default()
                            .split('#')
                            .next()
                            .unwrap_or("")
                            .to_string()
                            .rsplit_once('/')
                            .map(|(a, _)| format!("{a}/"))
                            .unwrap_or_default()
                    );
                let url = input_text(InputTextArgs {
                    kind: "url".into(),
                    placeholder: None,
                    value: Some(default_url),
                    size: 60.0,
                }).root;
                let links = par(vec![]);
                let config = leaf_pre(LeafPreArgs { text: String::new() }).root;
                let render: Rc<dyn Fn()> = {
                    let (url, links, config) = (url.clone(), links.clone(), config.clone());
                    Rc::new(move || {
                        let u = js::input_value(&url).trim().to_string();
                        let vscode = format!("vscode:mcp/install?{}", js_sys::encode_uri_component(&serde_json::json!({
                            "name": "horei",
                            "type": "http",
                            "url": u
                        }).to_string()));
                        let cursor =
                            format!(
                                "cursor://anysphere.cursor-deeplink/mcp/install?name=horei&config={}",
                                js::window().btoa(&serde_json::json!({
                                    "url": u
                                }).to_string()).unwrap_or_default()
                            );
                        let claude_code = format!("claude mcp add --transport http horei {u}");
                        links.set_inner_html("");
                        for el in [leaf_action_link(LeafActionLinkArgs {
                            text: "VS Code".into(),
                            href: vscode,
                        }).root, text(" "), leaf_action_link(LeafActionLinkArgs {
                            text: "Cursor".into(),
                            href: cursor,
                        }).root, text(" "), code(&claude_code)] {
                            links.append_child(&el).unwrap();
                        }
                        config.set_text_content(Some(&serde_json::to_string_pretty(&serde_json::json!({
                            "mcpServers": {
                                "horei": {
                                    "type": "http",
                                    "url": u
                                }
                            }
                        })).unwrap()));
                    })
                };
                {
                    let render = render.clone();
                    js::on(&url, "input", move |_| render());
                }
                render();
                let local = serde_json::to_string_pretty(&serde_json::json!({
                    "mcpServers": {
                        "horei": {
                            "command": "horei-server",
                            "args":["--data", "/path/to/site/data", "mcp-stdio"]
                        }
                    }
                })).unwrap();
                stack(
                    vec![
                        page_title(PageTitleArgs {
                            title: t("mcp"),
                            subtitle: None,
                        }).root,
                        par(vec![text(&t("mcpIntro"))]),
                        section(&t("mcpHosted"), stack(vec![par(vec![leaf_labelled(LeafLabelledArgs {
                            label: t("mcpUrl"),
                            control: url,
                        }).root]), links, note(&t("mcpClaudeDesktop")), note(&t("mcpOther")), config])),
                        section(
                            &t("mcpLocal"),
                            stack(
                                vec![
                                    note(&t("mcpLocalIntro")),
                                    leaf_pre(
                                        LeafPreArgs {
                                            text: "nix build .#horei   # or: cargo build -p horei-server\ncargo run -p horei -- site    # writes site/data\nhorei-server --data site/data mcp-stdio".into(),
                                        },
                                    ).root,
                                    leaf_pre(LeafPreArgs { text: local }).root,
                                ],
                            ),
                        ),
                    ],
                )
            }
        },
        Some("ai") => {
            crumbs.push(link(&t("ai"), &page_href("ai")));
            let mut failed = Vec::new();
            for i in d.instruments() {
                if let Some(id) = i.get("law_id").and_then(|x| x.as_str()) {
                    if let Err(e) = d.law(id).await {
                        failed.push(format!("{id}: {}", js::error_text(&e)));
                    }
                }
            }
            if failed.is_empty() {
                view_ai(&d)
            } else {
                stack(
                    vec![
                        leaf_pre(LeafPreArgs { text: format!("{}:\n{}", t("lawsFailed"), failed.join("\n")) }).root,
                        view_ai(&d),
                    ],
                )
            }
        },
        _ => note(&t("notFound")),
    };
    let b = input_search(InputSearchArgs {
        placeholder: t("search"),
        value: q.to_string(),
        clear_label: t("searchClear"),
    });
    let input = b.input.clone();
    js::on(&b.input, "input", move |_| {
        let q = js::input_value(&input);
        let Some(state) = search::current() else {
            return
        };
        if q.trim().is_empty() {
            search::end();
            return;
        }
        let searching =
            js::window()
                .location()
                .hash()
                .unwrap_or_default()
                .split_once('?')
                .and_then(|(_, qs)| search::param(qs, "q"))
                .is_some();
        js::set_hash_quietly(&search::hash_of(&state.path, &q), !searching);
        if !searching {
            state.pushed.set(true);
        }
        wasm_bindgen_futures::spawn_local(search::show(q));
    });
    js::on(&b.clear, "click", |_| search::end());
    js::on(&b.input, "keydown", |ev| {
        if let Some(k) = ev.dyn_ref::<web_sys::KeyboardEvent>() {
            if k.key() == "Escape" {
                search::end();
            }
        }
    });
    let (search_box, search_input) = (b.root, b.input);
    let slot = stack(vec![]);
    if q.trim().is_empty() {
        slot.append_child(&body).unwrap();
    }
    let page = page_main(PageMainArgs {
        crumbs: crumbs,
        search: search_box,
        status: status,
        bar: bar,
        body: slot.clone(),
        footer: t("footer"),
        footer_link_text: "GitHub".into(),
        footer_link_href: "https://github.com/andrewbaxter/hourei".into(),
    }).root;
    let doc_body = js::document().body().expect("body");
    doc_body.set_inner_html("");
    doc_body.append_child(&page).unwrap();
    js::window().scroll_to_with_x_and_y(0.0, 0.0);
    let state = Rc::new(search::PageState {
        path: path.clone(),
        slot: slot,
        page: body,
        input: search_input,
        pushed: Cell::new(false),
    });
    search::PAGE.with(|p| *p.borrow_mut() = Some(state.clone()));
    if !q.trim().is_empty() {
        js::focus_end(&state.input);
        wasm_bindgen_futures::spawn_local(search::show(q.clone()));
    } else if search::FOCUS.with(|f| f.replace(false)) {
        js::focus_end(&state.input);
    }
    SHOWN_ARTICLE.with(|s| *s.borrow_mut() = article_target(&full).map(|(key, _)| key));
    if let Some(target) =
        hash.rsplit('/').next().filter(|_| parts.first().map(String::as_str) == Some("law") && parts.len() >= 3) {
        let _ = target;
        if let Some(el) = js::document().get_element_by_id(&format!("p-{}", parts[2..].join("/"))) {
            el.scroll_into_view();
        }
    }
}

fn section(title: &str, body: El) -> El {
    return cont_section(ContSectionArgs {
        title: title.into(),
        body: body,
    }).root;
}

fn select(values: &[(&str, String)], unknown: bool, on_change: impl Fn(String) + 'static) -> El {
    let sel = input_select(InputSelectArgs {
        values: values.iter().map(|(v, _)| v.to_string()).collect(),
        labels: values.iter().map(|(_, l)| l.clone()).collect(),
        unknown_label: if unknown {
            Some(t("unknown"))
        } else {
            None
        },
    }).root;
    let sel2 = sel.clone();
    js::on(&sel, "change", move |_| on_change(js::input_value(&sel2)));
    return sel;
}

type Setter = Rc<dyn Fn(Option<Value>)>;

fn short(name: &str) -> &str {
    return name.rsplit('.').next().unwrap_or(name);
}

enum Shown {
    Conflict(horei_api::Conflict),
    NotBuilt,
    View(Option<String>),
}

fn stack(children: Vec<El>) -> El {
    return cont_stack(ContStackArgs { children: children }).root;
}

#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&wasm_bindgen::JsValue::from_str(&info.to_string()));
    }));
    wasm_bindgen_futures::spawn_local(async move {
        let body = js::document().body().expect("body");
        body.set_inner_html("");
        body.append_child(&note(&t("loading"))).unwrap();
        let loaded: Result<Root, JsValue> = async {
            let status = content_status().await?;
            let Some(id) = status.id.clone() else {
                return Err(
                    JsValue::from_str(
                        &format!(
                            "No corpus content is available: {}",
                            status.error.as_deref().unwrap_or("the server gave no reason")
                        ),
                    ),
                );
            };
            if let Some(v) = status.ir_version.filter(|v| *v > horei_api::IR_VERSION) {
                return Err(
                    JsValue::from_str(
                        &format!(
                            "The content is in export format {v}, but this page reads up to {}; reload to get the newer page.",
                            horei_api::IR_VERSION
                        ),
                    ),
                );
            }
            if let Some(v) = status.site_version.filter(|v| *v > horei_api::SITE_VERSION) {
                return Err(
                    JsValue::from_str(
                        &format!(
                            "The content is in data format {v}, but this page reads up to {}; reload to get the newer page.",
                            horei_api::SITE_VERSION
                        ),
                    ),
                );
            }
            CONTENT.with(|c| *c.borrow_mut() = Some((id, status)));
            wasm_bindgen_futures::spawn_local(async {
                let keep = search::cache_name();
                let Ok(storage) = js::window().caches() else {
                    return;
                };
                let Ok(names) = wasm_bindgen_futures::JsFuture::from(storage.keys()).await else {
                    return;
                };
                for name in js_sys::Array::from(&names).iter().filter_map(|n| n.as_string()) {
                    if name.starts_with("horei-search-") && name != keep {
                        let _ = wasm_bindgen_futures::JsFuture::from(storage.delete(&name)).await;
                    }
                }
            });
            let index_text = js::fetch_text(&content_url("index.json")).await?;
            let corpus_text = js::fetch_text(&content_url("corpus.json")).await?;
            let index: Json = serde_json::from_str(&index_text).map_err(|e| JsValue::from_str(&e.to_string()))?;
            let export = Export::from_json(&corpus_text).map_err(|e| JsValue::from_str(&e.to_string()))?;
            return Ok(Root {
                index: index,
                export: export,
                views: RefCell::new(BTreeMap::new()),
            });
        }.await;
        match loaded {
            Ok(r) => ROOT.with(|s| *s.borrow_mut() = Some(Rc::new(r))),
            Err(e) => {
                body.set_inner_html("");
                body.append_child(&leaf_pre(LeafPreArgs { text: js::error_text(&e) }).root).unwrap();
                return;
            },
        }
        wasm_bindgen_futures::spawn_local(async {
            loop {
                {
                    let ms: i32 = 5 * 60 * 1000;
                    let p = js_sys::Promise::new(&mut |resolve, _| {
                        js::window()
                            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms)
                            .expect("setTimeout");
                    });
                    wasm_bindgen_futures::JsFuture::from(p).await.expect("a timer promise only resolves");
                }
                let update = content_status().await;
                let failure = match update {
                    Ok(status) => {
                        CONTENT.with(|c| {
                            if let Some((_, s)) = c.borrow_mut().as_mut() {
                                *s = status;
                            }
                        });
                        None
                    },
                    Err(e) => Some(format!("{}: {}", t("contentCheckFailed"), js::error_text(&e))),
                };
                if let Some(el) = js::document().get_element_by_id("content-status") {
                    fill_content_notice(&el);
                    if let Some(f) = failure {
                        el.append_child(&note(&f)).unwrap();
                    }
                }
            }
        });
        {
            let target: &web_sys::EventTarget = &js::window();
            let event: &str = "hashchange";
            let f = |_: web_sys::Event| {
                wasm_bindgen_futures::spawn_local(route())
            };
            let c = js::Listener::new(f);
            target.add_event_listener_with_callback(event, c.as_ref().unchecked_ref()).expect("listener");
            js::APP_CLOSURES.with(|v| v.borrow_mut().push(c));
        }
        route().await;
    });
}

fn t(key: &str) -> String {
    let en = js::locale_en();
    let s = match key {
        "footer" => {
            if en {
                "Japanese law encoded in Lean 4; every definition is tied to an article, paragraph or item of the e-Gov XML."
            } else {
                "Lean 4 で符号化した日本法。各定義は e-Gov 法令 XML の条・項・号に対応する。"
            }
        },
        "laws" => {
            if en {
                "Laws"
            } else {
                "法令"
            }
        },
        "decls" => {
            if en {
                "concepts"
            } else {
                "概念"
            }
        },
        "vectors" => {
            if en {
                "test cases"
            } else {
                "検証ケース"
            }
        },
        "coverage" => {
            if en {
                "coverage"
            } else {
                "符号化率"
            }
        },
        "cited" => {
            if en {
                "cited"
            } else {
                "直接引用"
            }
        },
        "covered" => {
            if en {
                "covered by parent"
            } else {
                "上位で引用"
            }
        },
        "partial" => {
            if en {
                "partly cited"
            } else {
                "一部引用"
            }
        },
        "none" => {
            if en {
                "not encoded"
            } else {
                "未符号化"
            }
        },
        "lean" => "Lean",
        "notYet" => {
            if en {
                "This provision is not encoded yet."
            } else {
                "この条項はまだ符号化されていません。"
            }
        },
        "provision" => {
            if en {
                "Provision"
            } else {
                "条項"
            }
        },
        "term" => {
            if en {
                "Term"
            } else {
                "用語"
            }
        },
        "applies" => {
            if en {
                "Applies (準用)"
            } else {
                "準用"
            }
        },
        "module" => {
            if en {
                "Module"
            } else {
                "モジュール"
            }
        },
        "kind" => {
            if en {
                "Kind"
            } else {
                "種別"
            }
        },
        "deps" => {
            if en {
                "Uses"
            } else {
                "使っている概念"
            }
        },
        "usedBy" => {
            if en {
                "Used by"
            } else {
                "この概念を使う概念"
            }
        },
        "source" => {
            if en {
                "Lean source"
            } else {
                "Lean ソース"
            }
        },
        "form" => {
            if en {
                "Evaluate"
            } else {
                "判定フォーム"
            }
        },
        "openForm" => {
            if en {
                "Evaluate this rule"
            } else {
                "この規定を判定する"
            }
        },
        "noIr" => {
            if en {
                "not evaluable"
            } else {
                "評価不可"
            }
        },
        "result" => {
            if en {
                "Result"
            } else {
                "結果"
            }
        },
        "true" => {
            if en {
                "Applies (true)"
            } else {
                "該当する（真）"
            }
        },
        "false" => {
            if en {
                "Does not apply (false)"
            } else {
                "該当しない（偽）"
            }
        },
        "unknownResult" => {
            if en {
                "More information needed"
            } else {
                "追加の情報が必要です"
            }
        },
        "notApplicable" => {
            if en {
                "N/A under the encoded rules"
            } else {
                "符号化済みの規則では対象外"
            }
        },
        "needed" => {
            if en {
                "Waiting for input"
            } else {
                "入力待ち"
            }
        },
        "consulted" => {
            if en {
                "Rules consulted"
            } else {
                "参照した規定"
            }
        },
        "unknown" => {
            if en {
                "unknown"
            } else {
                "未入力"
            }
        },
        "yes" => {
            if en {
                "yes"
            } else {
                "はい"
            }
        },
        "no" => {
            if en {
                "no"
            } else {
                "いいえ"
            }
        },
        "optNone" => {
            if en {
                "none"
            } else {
                "なし"
            }
        },
        "optSome" => {
            if en {
                "present"
            } else {
                "あり"
            }
        },
        "add" => {
            if en {
                "add"
            } else {
                "追加"
            }
        },
        "remove" => {
            if en {
                "remove"
            } else {
                "削除"
            }
        },
        "known" => {
            if en {
                "enter"
            } else {
                "入力する"
            }
        },
        "open" => {
            if en {
                "open-textured"
            } else {
                "不確定概念"
            }
        },
        "delegated" => {
            if en {
                "delegated"
            } else {
                "委任事項"
            }
        },
        "defined" => {
            if en {
                "defined"
            } else {
                "定義語"
            }
        },
        "mcp" => {
            if en {
                "AI integration (MCP)"
            } else {
                "AI 連携 (MCP)"
            }
        },
        "mcpIntro" => {
            if en {
                "An MCP server over this corpus lets an AI assistant search statutes, read provisions with citations, inspect the Lean, and evaluate rules."
            } else {
                "この法令コーパスを AI アシスタントから使うための MCP サーバー。検索・条文取得・Lean 定義の参照・規定の判定ができます。"
            }
        },
        "mcpUrl" => {
            if en {
                "Server URL"
            } else {
                "サーバー URL"
            }
        },
        "mcpHosted" => {
            if en {
                "Connect to the hosted server"
            } else {
                "ホスト版に接続"
            }
        },
        "mcpLocal" => {
            if en {
                "Run locally"
            } else {
                "ローカルで実行"
            }
        },
        "mcpLocalIntro" => {
            if en {
                "Build the repository and start it over stdio."
            } else {
                "リポジトリをビルドし、stdio で起動します。"
            }
        },
        "mcpClaudeDesktop" => {
            if en {
                "Claude Desktop / claude.ai: Settings → Connectors → Add custom connector → paste the URL above."
            } else {
                "Claude Desktop / claude.ai: 設定 → コネクタ → カスタムコネクタを追加 → 上の URL を貼り付け。"
            }
        },
        "mcpOther" => {
            if en {
                "Other clients: paste this configuration."
            } else {
                "その他のクライアント: 以下の設定を貼り付け。"
            }
        },
        "copy" => {
            if en {
                "copy"
            } else {
                "コピー"
            }
        },
        "ai" => {
            if en {
                "AI assistant (bring your own key)"
            } else {
                "AI アシスタント (自分のキーで)"
            }
        },
        "aiIntro" => {
            if en {
                "Enter an Anthropic API key and Claude is called directly from this page. The key lives only until the tab closes; the tools (search, provisions, evaluation) all run in the browser. Usage is billed to your key."
            } else {
                "Anthropic API キーを入力すると、このページから直接 Claude を呼び出します。キーはタブを閉じるまでだけ保持され、ツール（検索・条文・判定）はすべてブラウザ内で実行されます。利用料金はご自身のキーに課金されます。"
            }
        },
        "aiPlaceholder" => {
            if en {
                "Ask a question (Ctrl+Enter to send)"
            } else {
                "質問を入力（Ctrl+Enter で送信）"
            }
        },
        "send" => {
            if en {
                "Send"
            } else {
                "送信"
            }
        },
        "you" => {
            if en {
                "You"
            } else {
                "あなた"
            }
        },
        "aiNoKey" => {
            if en {
                "Enter an API key first."
            } else {
                "API キーを入力してください。"
            }
        },
        "loading" => {
            if en {
                "loading…"
            } else {
                "読み込み中…"
            }
        },
        "contentStale" => {
            if en {
                "The latest published content cannot be shown; this is an earlier version."
            } else {
                "最新の公開内容を表示できません。表示しているのは以前の版です。"
            }
        },
        "contentNew" => {
            if en {
                "Newer content has been published."
            } else {
                "新しい内容が公開されました。"
            }
        },
        "contentCheckFailed" => {
            if en {
                "Checking for newer content failed"
            } else {
                "新しい内容の確認に失敗しました"
            }
        },
        "reload" => {
            if en {
                "Reload"
            } else {
                "再読み込み"
            }
        },
        "lawsFailed" => {
            if en {
                "Some statutes could not be loaded, so the assistant cannot search them"
            } else {
                "一部の法令を読み込めなかったため、アシスタントはそれらを検索できません"
            }
        },
        "search" => {
            if en {
                "Search"
            } else {
                "検索"
            }
        },
        "searchClear" => {
            if en {
                "Clear the search"
            } else {
                "検索をやめる"
            }
        },
        "searchNames" => {
            if en {
                "Names"
            } else {
                "名前"
            }
        },
        "searchText" => {
            if en {
                "Text"
            } else {
                "本文"
            }
        },
        "searchMore" => {
            if en {
                "More"
            } else {
                "さらに表示"
            }
        },
        "searchNone" => {
            if en {
                "No matches."
            } else {
                "該当なし。"
            }
        },
        "searchTooShort" => {
            if en {
                "Text is searched for two characters or more."
            } else {
                "本文は2文字以上で検索します。"
            }
        },
        "searchIn" => {
            if en {
                "Searching in"
            } else {
                "検索範囲"
            }
        },
        "searchAll" => {
            if en {
                "search all laws"
            } else {
                "すべての法令を検索"
            }
        },
        "searchUnavailable" => {
            if en {
                "Search is not available for this content"
            } else {
                "このコンテンツでは検索を利用できません"
            }
        },
        "searchLaw" => {
            if en {
                "law"
            } else {
                "法令"
            }
        },
        "searchDecl" => {
            if en {
                "concept"
            } else {
                "概念"
            }
        },
        "appliedBy" => {
            if en {
                "applied by"
            } else {
                "準用元"
            }
        },
        "definedBy" => {
            if en {
                "Defined by"
            } else {
                "定める条項"
            }
        },
        "defines" => {
            if en {
                "defines"
            } else {
                "定める"
            }
        },
        "definesHeading" => {
            if en {
                "Defines"
            } else {
                "定める概念"
            }
        },
        "definesPart" => {
            if en {
                "defines part of"
            } else {
                "一部を定める"
            }
        },
        "examples" => {
            if en {
                "Examples"
            } else {
                "検証ケース"
            }
        },
        "filledBy" => {
            if en {
                "filled in by"
            } else {
                "委任先"
            }
        },
        "filledInBy" => {
            if en {
                "Filled in by"
            } else {
                "委任先の定め"
            }
        },
        "glossary" => {
            if en {
                "Glossary"
            } else {
                "用語集"
            }
        },
        "inPart" => {
            if en {
                "in part"
            } else {
                "一部"
            }
        },
        "library" => {
            if en {
                "Library"
            } else {
                "ライブラリ"
            }
        },
        "openInput" => {
            if en {
                "open input"
            } else {
                "未定の入力"
            }
        },
        "openInputNote" => {
            if en {
                "Nothing encoded fills this in yet, so the form asks for it as an input."
            } else {
                "委任先が未符号化のため、判定フォームでは入力として尋ねます。"
            }
        },
        "partOf" => {
            if en {
                "part of"
            } else {
                "一部をなす"
            }
        },
        "readBy" => {
            if en {
                "read by"
            } else {
                "解釈"
            }
        },
        "readingBy" => {
            if en {
                "Readings by authorities"
            } else {
                "当局の解釈"
            }
        },
        "readingNotLaw" => {
            if en {
                "an authority's reading, not law"
            } else {
                "当局の解釈であり法令ではない"
            }
        },
        "reads" => {
            if en {
                "reads"
            } else {
                "解釈する"
            }
        },
        "via" => {
            if en {
                "via"
            } else {
                "経由"
            }
        },
        "wholeLaw" => {
            if en {
                "Whole law"
            } else {
                "法令全体"
            }
        },
        "notFound" => {
            if en {
                "not found"
            } else {
                "見つかりません"
            }
        },
        "external" => {
            if en {
                "external"
            } else {
                "外部用語"
            }
        },
        "termNoteExternal" => {
            if en {
                "Not defined by the law that uses it. Its own law is not encoded yet, so it is asked directly; once that law is encoded, the finer questions take its place."
            } else {
                "これを用いる法令には定義がない用語。根拠となる法令が未符号化のため直接お尋ねします。符号化されれば、より細かい質問に置き換わります。"
            }
        },
        "termNoteDelegated" => {
            if en {
                "Left to another instrument (a Cabinet Order or Ordinance) that is not encoded yet, so it is asked directly."
            } else {
                "他の法令（政令・府省令）に委任されており、委任先が未符号化のため直接お尋ねします。"
            }
        },
        "termNoteOpen" => {
            if en {
                "The law leaves this to judgment. No answer can be derived, so it is asked directly."
            } else {
                "法令が判断に委ねている概念。答えを導けないため直接お尋ねします。"
            }
        },
        "notInCorpus" => {
            if en {
                "not in the corpus yet"
            } else {
                "未収録"
            }
        },
        "declaredIn" => {
            if en {
                "Asked as"
            } else {
                "質問の出所"
            }
        },
        "next" => {
            if en {
                "Next questions"
            } else {
                "次の質問"
            }
        },
        "remaining" => {
            if en {
                "inputs may still matter"
            } else {
                "件の入力が結論に関わる可能性があります"
            }
        },
        "showAll" => {
            if en {
                "Show every input"
            } else {
                "すべての入力を表示"
            }
        },
        "showAsked" => {
            if en {
                "Show only what is asked"
            } else {
                "質問中の入力のみ表示"
            }
        },
        "formIntro" => {
            if en {
                "Only the questions that can still change the result are shown. A question that depends on an earlier answer appears once that answer is given."
            } else {
                "結論を左右しうる質問だけを表示します。前の回答に依存する質問は、その回答の後に現れます。"
            }
        },
        "asOf" => {
            if en {
                "Law as of"
            } else {
                "基準日"
            }
        },
        "bills" => {
            if en {
                "Bills"
            } else {
                "法案"
            }
        },
        "stateBase" => {
            if en {
                "The law as first encoded"
            } else {
                "最初に符号化した時点の法令"
            }
        },
        "stateFrom" => {
            if en {
                "in force from"
            } else {
                "施行"
            }
        },
        "stateBills" => {
            if en {
                "Enacted law with"
            } else {
                "成立済みの法令 + 法案:"
            }
        },
        "billsNote" => {
            if en {
                "Bills are applied to enacted law as it will stand once every amendment already passed has taken effect; the date is not used."
            } else {
                "法案は、成立済みの改正がすべて施行された後の法令に適用します（基準日は使いません）。"
            }
        },
        "conflict" => {
            if en {
                "These bills cannot be applied together"
            } else {
                "これらの法案は同時に適用できません"
            }
        },
        "notBuilt" => {
            if en {
                "This combination of bills has not been built; showing enacted law."
            } else {
                "この法案の組み合わせは構築されていません。成立済みの法令を表示します。"
            }
        },
        "changesHere" => {
            if en {
                "What differs here"
            } else {
                "この時点での相違"
            }
        },
        "amended" => {
            if en {
                "amended"
            } else {
                "改正"
            }
        },
        "added" => {
            if en {
                "added"
            } else {
                "新設"
            }
        },
        "repealed" => {
            if en {
                "repealed"
            } else {
                "廃止"
            }
        },
        "rebuilt" => {
            if en {
                "concepts rebuilt because something they use changed"
            } else {
                "依存先の変更に伴い再構築された概念"
            }
        },
        "brokenTests" => {
            if en {
                "Tests written for the earlier law that no longer hold"
            } else {
                "以前の法令に対するテストのうち成立しなくなったもの"
            }
        },
        "amendedNote" => {
            if en {
                "This concept differs from the law as first encoded."
            } else {
                "この概念は最初に符号化した時点の法令と異なります。"
            }
        },
        "enactedText" => {
            if en {
                "text of the enacted law; the bill's text is not published"
            } else {
                "成立済みの条文を表示（法案の条文は未公布）"
            }
        },
        _ => key,
    };
    return s.to_string();
}

fn term_card(decl: &str, term: &horei_api::Term, provision: Option<&horei_api::Provision>, explain: bool) -> El {
    let key: &'static str = match term.status {
        TermStatus::Defined => "defined",
        TermStatus::OpenTextured => "open",
        TermStatus::Delegated => "delegated",
        TermStatus::External => "external",
    };
    let note = match term.status {
        _ if !explain => None,
        TermStatus::Defined => None,
        TermStatus::OpenTextured => Some(t("termNoteOpen")),
        TermStatus::Delegated => Some(t("termNoteDelegated")),
        TermStatus::External => Some(t("termNoteExternal")),
    };
    return leaf_term_card(LeafTermCardArgs {
        term: term.source.clone(),
        translation: term
            .translations
            .iter()
            .find(|(l, _)| l == "en")
            .or_else(|| term.translations.first())
            .map(|(_, s)| s.clone()),
        href: concept_href(decl),
        status: key.into(),
        status_label: t(key),
        cite: provision.map(provision_link),
        note: note,
    }).root;
}

fn term_text(d: &horei_api::DeclExport) -> Option<String> {
    let term = d.term.as_ref()?;
    if js::locale_en() {
        if let Some((_, s)) = term.translations.iter().find(|(l, _)| l == "en") {
            return Some(s.clone());
        }
    }
    return Some(term.source.clone());
}

fn text(s: &str) -> El {
    return leaf_text(LeafTextArgs { text: s.to_string() }).root;
}

fn today() -> String {
    let d = js_sys::Date::new_0();
    format!("{:04}-{:02}-{:02}", d.get_full_year(), d.get_month() + 1, d.get_date())
}

fn value_text(value: &Value) -> String {
    return match value {
        Value::Unknown => "unknown".into(),
        Value::Bool(v) => v.to_string(),
        Value::Nat(v) => v.to_string(),
        Value::Int(v) => v.to_string(),
        Value::Rat(v) => v.to_string(),
        Value::Date(v) => format!("{:04}-{:02}-{:02}", v.year, v.month, v.day),
        Value::None => "none".into(),
        Value::Some(v) => value_text(v),
        Value::List(values) => format!("[{}]", values.iter().map(value_text).collect::<Vec<_>>().join(", ")),
        Value::Ctor { name, args, .. } if args.is_empty() => name.clone(),
        Value::Ctor { name, args, .. } => format!(
            "{}({})",
            name,
            args.iter().map(value_text).collect::<Vec<_>>().join(", ")
        ),
        Value::Record { fields, .. } => format!(
            "{{{}}}",
            fields.iter().map(|(name, value)| format!("{name}: {}", value_text(value))).collect::<Vec<_>>().join(", ")
        ),
    };
}

fn view_ai(d: &Rc<Data>) -> El {
    let key = input_text(InputTextArgs {
        kind: "password".into(),
        placeholder: Some("sk-ant-…".into()),
        value: js::session_get("anthropic-key"),
        size: 40.0,
    }).root;
    let models = ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5", "claude-fable-5-1"];
    let model = input_select(InputSelectArgs {
        values: models.iter().map(|m| m.to_string()).collect(),
        labels: models.iter().map(|m| m.to_string()).collect(),
        unknown_label: None,
    }).root;
    if let Some(m) = js::session_get("anthropic-model") {
        let (el, v): (&El, &str) = (&model, &m);
        if let Some(i) = el.dyn_ref::<web_sys::HtmlInputElement>() {
            i.set_value(v);
        } else if let Some(s) = el.dyn_ref::<web_sys::HtmlSelectElement>() {
            s.set_value(v);
        } else if let Some(t) = el.dyn_ref::<web_sys::HtmlTextAreaElement>() {
            t.set_value(v);
        }
    }
    let log = stack(vec![]);
    js::set_class(&log, &class_chat_log(ClassChatLogArgs {}).value, true);
    let input = input_text_area(InputTextAreaArgs {
        placeholder: t("aiPlaceholder"),
        rows: 3.0,
    }).root;
    let send = input_button(InputButtonArgs {
        text: t("send"),
        primary: true,
    }).root;
    let status = text("");
    let chat = cont_chat(ContChatArgs {
        controls: vec![leaf_labelled(LeafLabelledArgs {
            label: "API key".into(),
            control: key.clone(),
        }).root, leaf_labelled(LeafLabelledArgs {
            label: "model".into(),
            control: model.clone(),
        }).root],
        log: log.clone(),
        input: input.clone(),
        send: send.clone(),
        status: status.clone(),
    }).root;
    let laws_titles: Vec<String> = d.instruments().iter().map(|i| {
        format!(
            "{} (law_id {}, revision {})",
            i["title"].as_str().unwrap_or(""),
            i["law_id"].as_str().unwrap_or(""),
            i["revision_id"].as_str().unwrap_or("")
        )
    }).collect();
    let system =
        format!(
            "You are the assistant of a Japanese-law explorer whose statutes are encoded in Lean 4, one definition per provision. Laws loaded: {}. {}\n\
Answer from the tools, not from memory: search or get_provision for statute text, get_declaration for the Lean, get_form then evaluate to decide a rule on given facts. An input's \"terms\" in get_form are the terms that input alone decides; status external, delegated or open means nothing encoded decides the term, so ask the user and say which it is. Every legal statement must cite law_id and path and give the link as \"#/law/<law_id>/<path>\"; concepts (declarations) link as \"#/concept/<name>\". When evaluate returns unknown, ask the user for the inputs under \"next\" (those under \"needed\" but not \"next\" depend on answers still missing), then evaluate again. Unknown is not false, zero or none. A top-level none is a known N/A result when the definition gives it that meaning; qualify it as being under the selected encoded rules, especially when relevant law is not encoded yet. Say when something is not encoded yet rather than guessing. Reply in the user's language; keep Japanese statutory terms in Japanese with a gloss.",
            laws_titles.join("; "),
            match &d.view {
                None => String::new(),
                Some(v) => format!(
                    "The tools answer from the state of the law the user selected at the top of the page, not from the law as first encoded: {} ({}). Say so when it matters.",
                    v.title,
                    v.date.clone().unwrap_or_else(|| "bills, not enacted".into())
                ),
            }
        );
    let d2 = d.clone();
    let call_tool =
        Closure::<dyn FnMut(String, String) -> Result<String, JsValue>>::new(move |name: String, input: String| {
            let input: Json = serde_json::from_str(&input).map_err(|e| JsValue::from_str(&e.to_string()))?;
            let result = (|| -> Result<Json, String> {
                let d: &Data = &d2;
                let name: &str = &name;
                let input: &Json = &input;
                let prov = |x: &horei_api::DeclExport| {
                    return x.provision.as_ref().map(|p| serde_json::json!({
                        "law_id": p.instrument.law_id,
                        "path": p.path()
                    }));
                };
                let laws = d.laws.borrow();
                return match name {
                    "list_laws" => Ok(d.index.get("instruments").cloned().unwrap_or(Json::Null)),
                    "list_rules" => Ok(
                        Json::Array(
                            d
                                .export
                                .decls
                                .iter()
                                .filter(|x| matches!(x.ir, Some(Decl::Function { .. })))
                                .map(|x| serde_json::json!({
                                    "name": x.name,
                                    "provision": prov(x),
                                    "term": x.term,
                                    "doc": x.doc
                                }))
                                .collect(),
                        ),
                    ),
                    "search" => {
                        let q = input.get("query").and_then(|q| q.as_str()).unwrap_or("").to_lowercase();
                        let limit = input.get("limit").and_then(|l| l.as_u64()).unwrap_or(20) as usize;
                        let mut hits = Vec::new();
                        if q.trim().is_empty() {
                            return Ok(Json::Array(hits));
                        }
                        for x in &d.export.decls {
                            let mut fields = vec![x.name.clone()];
                            if let Some(term) = &x.term {
                                fields.push(term.source.clone());
                                fields.extend(term.translations.iter().map(|(_, s)| s.clone()));
                            }
                            if let Some(doc) = &x.doc {
                                fields.push(doc.clone());
                            }
                            if let Some(f) = fields.iter().find(|f| f.to_lowercase().contains(&q)) {
                                hits.push(serde_json::json!({
                                    "kind": "declaration",
                                    "name": x.name,
                                    "provision": prov(x),
                                    "snippet": f
                                }));
                            }
                        }

                        fn walk(n: &Json, law_id: &str, q: &str, hits: &mut Vec<Json>, limit: usize) {
                            if hits.len() >= limit {
                                return;
                            }
                            for k in ["title", "caption", "text"] {
                                if let Some(s) = n.get(k).and_then(|v| v.as_str()) {
                                    if s.to_lowercase().contains(q) {
                                        if let Some(p) = n.get("path").and_then(|p| p.as_str()) {
                                            hits.push(serde_json::json!({
                                                "kind": "provision",
                                                "law_id": law_id,
                                                "path": p,
                                                "snippet": s,
                                                "status": n.get("status"),
                                                "decls": n.get("decls"),
                                                "link": format !("#/law/{law_id}/{p}")
                                            }));
                                        }
                                        break;
                                    }
                                }
                            }
                            for c in children(n) {
                                walk(c, law_id, q, hits, limit);
                            }
                        }

                        for (id, l) in laws.iter() {
                            walk(&l["root"], id, &q, &mut hits, limit);
                        }
                        hits.truncate(limit);
                        Ok(Json::Array(hits))
                    },
                    "get_provision" => {
                        let law_id = input.get("law_id").and_then(|q| q.as_str()).unwrap_or("");
                        let path = input.get("path").and_then(|q| q.as_str()).unwrap_or("");
                        let depth = input.get("depth").and_then(|l| l.as_u64()).unwrap_or(2) as usize;
                        let law = laws.get(law_id).ok_or_else(|| format!("unknown law {law_id}; see list_laws"))?;
                        let node = find(&law["root"], path).ok_or_else(|| format!("no element {path} in {law_id}"))?;

                        fn trim(n: &Json, depth: usize) -> Json {
                            let mut o = n.clone();
                            if let Some(obj) = o.as_object_mut() {
                                if depth == 0 {
                                    obj.remove("children");
                                } else if let Some(cs) = obj.get("children").and_then(|c| c.as_array()).cloned() {
                                    obj.insert(
                                        "children".into(),
                                        Json::Array(cs.iter().map(|c| trim(c, depth - 1)).collect()),
                                    );
                                }
                            }
                            return o;
                        }

                        let declarations: Vec<Json> =
                            d
                                .export
                                .decls
                                .iter()
                                .filter(
                                    |x| x
                                        .provision
                                        .as_ref()
                                        .map(|p| p.instrument.law_id == law_id && p.path() == path)
                                        .unwrap_or(false),
                                )
                                .map(|x| serde_json::json!({
                                    "name": x.name,
                                    "kind": x.kind,
                                    "term": x.term,
                                    "doc": x.doc,
                                    "evaluable": matches !(x.ir, Some(Decl::Function { .. }))
                                }))
                                .collect();
                        Ok(serde_json::json!({
                            "law_id": law_id,
                            "title": law["title"],
                            "revision_id": law["revision_id"],
                            "element": trim(node, depth),
                            "declarations": declarations,
                            "link": format !("#/law/{law_id}/{path}")
                        }))
                    },
                    "get_declaration" => {
                        let name = input.get("name").and_then(|q| q.as_str()).unwrap_or("");
                        let x = d.decl(name).ok_or_else(|| format!("unknown declaration {name}; use search"))?;
                        let mut v = serde_json::to_value(x).map_err(|e| e.to_string())?;
                        v["usedBy"] = serde_json::json!(d.used_by.get(name).cloned().unwrap_or_default());
                        v["citation"] = prov(x).unwrap_or(Json::Null);
                        v["link"] = Json::String(concept_href(name));
                        Ok(v)
                    },
                    "get_form" => {
                        let rule = input.get("rule").and_then(|q| q.as_str()).unwrap_or("");
                        Interpreter::new(&d.export)
                            .form(rule)
                            .map(|f| serde_json::json!(f))
                            .map_err(|e| e.to_string())
                    },
                    "evaluate" => {
                        let rule = input.get("rule").and_then(|q| q.as_str()).unwrap_or("");
                        let inputs: BTreeMap<String, Value> =
                            serde_json::from_value(
                                input.get("inputs").cloned().unwrap_or(serde_json::json!({ })),
                            ).map_err(|e| format!("inputs: {e}"))?;
                        Interpreter::new(&d.export)
                            .evaluate(rule, &inputs)
                            .map(|r| serde_json::json!(r))
                            .map_err(|e| e.to_string())
                    },
                    _ => Err(format!("unknown tool {name}")),
                };
            })();
            return result.map(|v| v.to_string()).map_err(|e| JsValue::from_str(&e));
        });
    let make_message = Closure::<dyn FnMut(String, String) -> El>::new(|role: String, body_text: String| {
        let body = text(&body_text);
        return leaf_chat_message(LeafChatMessageArgs {
            who: if role == "user" {
                t("you")
            } else {
                "Claude".into()
            },
            role: role,
            body: body,
        }).root;
    });
    let make_tool_note = Closure::<dyn FnMut(String) -> El>::new(|s: String| {
        return leaf_chat_tool_note(LeafChatToolNoteArgs { text: s }).root;
    });
    let make_link = Closure::<dyn FnMut(String) -> El>::new(|href: String| link(&href, &href));
    let opts = js_sys::Object::new();
    for (
        k,
        v,
    ) in [
        ("key", JsValue::from(&key)),
        ("model", JsValue::from(&model)),
        ("log", JsValue::from(&log)),
        ("input", JsValue::from(&input)),
        ("send", JsValue::from(&send)),
        ("status", JsValue::from(&status)),
    ] {
        js::js_set(&opts, k, v);
    }
    js::js_set(&opts, "system", JsValue::from_str(&system));
    js::js_set(
        &opts,
        "tools",
        JsValue::from_str(
            r#"[
 {"name":"list_laws","description":"Laws in the corpus with e-Gov IDs, pinned revision and how many elements are encoded.","input_schema":{"type":"object","properties":{}}},
 {"name":"list_rules","description":"Rules that can be evaluated: name, provision cited, term and translations.","input_schema":{"type":"object","properties":{}}},
 {"name":"search","description":"Search statute text (titles, captions, sentences) and declarations (names, terms, translations, docstrings). Returns provisions with citation paths and declarations with names.","input_schema":{"type":"object","required":["query"],"properties":{"query":{"type":"string"},"limit":{"type":"integer","default":20}}}},
 {"name":"get_provision","description":"One element of a law by citation path (e.g. law_id 356AC0000000059, path 52_61_5/1/1/3): its text, children, and the declarations that encode it.","input_schema":{"type":"object","required":["law_id","path"],"properties":{"law_id":{"type":"string"},"path":{"type":"string"},"depth":{"type":"integer","default":2}}}},
 {"name":"get_declaration","description":"A Lean declaration by full name: citation, term, docstring, Lean source, IR, dependencies and the declarations using it.","input_schema":{"type":"object","required":["name"],"properties":{"name":{"type":"string"}}}},
 {"name":"get_form","description":"The inputs a rule needs, as a tree of typed fields with docstrings. A field's `fact` (owning structure and field) identifies the question across rules; its `terms` are the terms that input alone decides, with status and citation.","input_schema":{"type":"object","required":["rule"],"properties":{"rule":{"type":"string"}}}},
 {"name":"evaluate","description":"Evaluate a rule. Inputs are keyed by parameter name. Values: {\"bool\":true}, {\"nat\":\"5\"}, {\"int\":\"-2\"}, {\"rat\":\"1/20\"} or {\"rat\":\"0.05\"}, {\"date\":{\"year\":2026,\"month\":12,\"day\":4}}, \"none\", {\"some\":V}, {\"list\":[V,...]}, {\"ctor\":{\"ty\":T,\"name\":N,\"args\":[V,...]}}, {\"record\":{\"ty\":T,\"fields\":{F:V,...}}}. Numeric strings are arbitrary precision and exact; outputs always use them. Legacy small JSON numbers are accepted as numeric inputs. Omit a parameter or field, or pass \"unknown\", for inputs you do not know; the result is then unknown and lists the inputs that still matter under \"needed\", and under \"next\" the ones to ask now (the rest wait on those answers). Unknown means more information is needed: never treat it as false, zero or none. A top-level none is a known absence of a result (N/A) when the function's legal definition specifies that meaning. Qualify N/A as being under the selected encoded rules, especially when relevant law is not encoded yet.","input_schema":{"type":"object","required":["rule"],"properties":{"rule":{"type":"string"},"inputs":{"type":"object","additionalProperties":true}}}}
]"#,
        ),
    );
    js::js_set(&opts, "callTool", call_tool.as_ref().clone());
    js::js_set(&opts, "makeMessage", make_message.as_ref().clone());
    js::js_set(&opts, "makeToolNote", make_tool_note.as_ref().clone());
    js::js_set(&opts, "makeLink", make_link.as_ref().clone());
    js::js_set(&opts, "noKeyMessage", JsValue::from_str(&t("aiNoKey")));
    call_tool.forget();
    make_message.forget();
    make_tool_note.forget();
    make_link.forget();
    let ai = js::js_get(&js::window(), "horeiAi");
    if let Ok(start) = js::js_get(&ai, "start").dyn_into::<js_sys::Function>() {
        let _ = start.call1(&ai, &opts);
    } else {
        status.set_text_content(Some("ai.js not loaded"));
    }
    return stack(vec![page_title(PageTitleArgs {
        title: t("ai"),
        subtitle: None,
    }).root, note(&t("aiIntro")), chat]);
}

fn with_param(href: String, key: &str, value: &str) -> String {
    let sep = if href.contains('?') {
        '&'
    } else {
        '?'
    };
    return format!("{href}{sep}{key}={}", js_sys::encode_uri_component(value));
}
