mod concept;
mod list;
mod relational;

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
    fn shown_lean_drops_docs_and_attributes() {
        let src =
            "/-- 第一項: この法律は、\n  目的とする。 -/\n@[provision \"1\", term \"a]b\"]\nstructure «S» where\n  /-- 第二項 -/\n  «f» : Bool\n  @[simp] «g» : Nat";
        assert_eq!(super::shown_lean(src), "structure «S» where\n  «f» : Bool\n  «g» : Nat");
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
        Instrument,
        Value,
    },
    horei_eval::{
        Facts,
        Interpreter,
    },
    horei_search::decls::{
        Loaded,
        Record,
    },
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
        sync::Arc,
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

const SITE_NAME: &str = "法令 in Lean";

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
    touched: RefCell<BTreeSet<String>>,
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
    articles: RefCell<BTreeMap<String, Rc<horei_search::page::ArticlePage>>>,
    card_pages: RefCell<BTreeMap<usize, Rc<Vec<u8>>>>,
    cards: RefCell<Option<Rc<horei_search::decls::Root>>>,
    changed: usize,
    decls: horei_search::decls::Root,
    dir: String,
    facts: RefCell<Option<Rc<Facts>>>,
    index: Json,
    invariants: RefCell<Option<Rc<BTreeMap<String, Vec<String>>>>>,
    loaded: RefCell<Loaded>,
    registered: Vec<Instrument>,
    search: RefCell<Option<Rc<search::Index>>>,
    view: Option<horei_api::View>,
}

impl Data {
    async fn article(&self, law_id: &str, article: &str) -> Result<Rc<horei_search::page::ArticlePage>, JsValue> {
        let key = format!("{law_id}/{article}");
        if let Some(a) = self.articles.borrow().get(&key) {
            return Ok(a.clone());
        }
        let file =
            horei_search::page::article_file(
                law_id,
                &js_sys::encode_uri_component(article).as_string().unwrap_or_default(),
            );
        let text = js::fetch_text(&content_url(&format!("{}{file}", self.dir))).await?;
        let page: horei_search::page::ArticlePage =
            serde_json::from_str(&text).map_err(|e| JsValue::from_str(&format!("{file}: {e}")))?;
        let page = Rc::new(page);
        self.articles.borrow_mut().insert(key, page.clone());
        return Ok(page);
    }

    async fn card(&self, name: &str) -> Result<Option<horei_search::page::Card>, JsValue> {
        let fail = |e: String| JsValue::from_str(&e);
        let cached = self.cards.borrow().clone();
        let root = match cached {
            Some(r) => r,
            None => {
                let text =
                    js::fetch_text(&content_url(&format!("{}{}", self.dir, horei_search::page::CARDS_ROOT))).await?;
                let r = Rc::new(horei_search::decls::Root::from_json(&text).map_err(fail)?);
                *self.cards.borrow_mut() = Some(r.clone());
                r
            },
        };
        let Some(p) = root.page_of(name) else {
            return Ok(None);
        };
        let cached = self.card_pages.borrow().get(&p).cloned();
        let page = match cached {
            Some(b) => b,
            None => {
                let (a, b) = root.range(p);
                let url = content_url(&format!("{}{}", self.dir, horei_search::page::CARDS_PAGES));
                let cache = search::cache().await;
                let bytes = Rc::new(js::fetch_range(&url, a, b, cache.as_ref()).await?);
                self.card_pages.borrow_mut().insert(p, bytes.clone());
                bytes
            },
        };
        return horei_search::page::card_in(&page, name).map_err(fail);
    }

    fn decl(&self, name: &str) -> Option<Arc<Record>> {
        return self.record(name).ok().flatten();
    }

    async fn ensure(&self, names: &[&str], closure: bool) -> Result<(), JsValue> {
        let url = content_url(&format!("{}{}", self.dir, horei_search::decls::PAGES));
        let cache = search::cache().await;
        loop {
            let missing = self.loaded.borrow().missing(&self.decls, names, closure);
            if missing.is_empty() {
                return Ok(());
            }
            let fetched = futures_util::future::join_all(missing.iter().map(|&p| {
                let (a, b) = self.decls.range(p);
                return js::fetch_range(&url, a, b, cache.as_ref());
            })).await;
            let mut loaded = self.loaded.borrow_mut();
            for (p, bytes) in missing.into_iter().zip(fetched) {
                loaded.add(p, &bytes?).map_err(|e| JsValue::from_str(&e))?;
            }
        }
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

    fn interpret<
        T,
        E: ToString,
    >(&self, roots: &[&str], f: impl FnOnce(&Interpreter) -> Result<T, E>) -> Result<T, String> {
        let loaded = self.loaded.borrow();
        let facts = self.facts.borrow().clone();
        let interpreter =
            Interpreter::with_decls(
                loaded.closure(&self.decls, roots)?,
                facts.as_deref().unwrap_or(&horei_eval::NO_FACTS),
            );
        return f(&interpreter).map_err(|e| e.to_string());
    }

    fn record(&self, name: &str) -> Result<Option<Arc<Record>>, String> {
        return self.loaded.borrow().get(&self.decls, name).map(|r| r.cloned());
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

fn entry(name: Option<El>, rows: Vec<(String, El)>) -> El {
    let (labels, values) = rows.into_iter().unzip();
    return leaf_entry(LeafEntryArgs {
        name: name,
        labels: labels,
        values: values,
    }).root;
}

fn field_labels(fields: &[FormField]) -> Vec<String> {
    fn group_type(k: &FieldKind) -> Option<&str> {
        return match k {
            FieldKind::Record { ty, .. } => Some(ty),
            FieldKind::Option { inner } => group_type(&inner.kind),
            FieldKind::List { elem } => group_type(&elem.kind),
            _ => None,
        };
    }

    let base = |f: &FormField| -> String {
        let (name, index) = match f.name.strip_suffix(']').and_then(|x| x.rsplit_once('[')) {
            Some((n, i)) => (n, i.parse::<usize>().ok()),
            None => (f.name.as_str(), None),
        };
        let name = match group_type(&f.kind) {
            Some(ty) if name.is_ascii() => concept::bare_name(ty),
            _ => concept::bare_name(name),
        };
        return match index {
            Some(i) => format!("{name} #{}", i + 1),
            None => name,
        };
    };
    let bases: Vec<String> = fields.iter().map(base).collect();
    return fields.iter().zip(&bases).map(|(f, b)| {
        if f.name.is_ascii() && bases.iter().filter(|x| *x == b).count() > 1 {
            return format!("{b} ({})", f.name);
        }
        return b.clone();
    }).collect();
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

struct FormState {
    inputs: RefCell<BTreeMap<String, Value>>,
}

fn glossary(terms: &[horei_search::page::Gloss], label: &str) -> Option<El> {
    if terms.is_empty() {
        return None;
    }
    return Some(cont_details(ContDetailsArgs {
        summary: label.to_string(),
        body: stack(
            terms
                .iter()
                .map(|e| entry(Some(link(&concept::term_name(&e.term), &concept_href(&e.name))), vec![]))
                .collect(),
        ),
        open: false,
    }).root);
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

type Redraw = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

fn render_field(
    d: &Rc<Data>,
    asked: &Rc<Asked>,
    f: &FormField,
    scope: &Scope,
    path: &str,
    initial: Option<&Value>,
    set: Setter,
) -> El {
    let (label, context) = scope.names.split_last().expect("a field has a name");
    let label = label.as_str();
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
                return (c.name.as_str(), concept::bare_name(&c.name));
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
                let scope = scope.clone();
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
                        match d.interpret(&[&ty], |i| i.constructor_form(&ty, &args, &name)) {
                            Ok(fields) => {
                                let labels = field_labels(&fields);
                                for (i, field) in fields.into_iter().enumerate() {
                                    let (values, emit) = (values.clone(), emit.clone());
                                    let set_field: Setter = Rc::new(move |value| {
                                        if let Some(slot) = values.borrow_mut().get_mut(i) {
                                            *slot = value;
                                        }
                                        emit();
                                    });
                                    sub.append_child(&render_field(&d, &asked, &field, &Scope {
                                        names: scope.names.iter().cloned().chain([labels[i].clone()]).collect(),
                                        ..scope.clone()
                                    }, &format!("{path}[{i}]"), init.get(i), set_field)).unwrap();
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
            sub
                .append_child(&render_field(d, asked, inner, scope, &format!("{path}?"), inner_initial, inner_set))
                .unwrap();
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
                let scope = Scope {
                    names: context.to_vec(),
                    ..scope.clone()
                };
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
                        let sub_label = field_labels(std::slice::from_ref(&sub)).remove(0);
                        let body = render_field(&d, &asked, &sub, &Scope {
                            names: scope.names.iter().cloned().chain([sub_label]).collect(),
                            ..scope.clone()
                        }, &format!("{path}[{i}]"), current.as_ref(), set_i);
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
        FieldKind::Ref { kind, party } => 'control: {
            let Some(ents) = relational::ENTITIES.with(|e| e.borrow().clone()) else {
                break 'control note(kind);
            };
            if *party {
                ents.parties.borrow_mut().insert(kind.to_string());
            }
            ents.relabel();
            let mut known: Vec<(String, String)> =
                ents
                    .named
                    .borrow()
                    .iter()
                    .filter(|(_, (_, k))| k == kind)
                    .map(|(id, (label, _))| (id.to_string(), label.clone()))
                    .collect();
            known.extend(
                ents
                    .kinds
                    .borrow()
                    .iter()
                    .filter(|(_, k)| *k == kind)
                    .map(|(id, _)| (id.to_string(), ents.label(*id))),
            );
            let new_label = if js::locale_en() {
                format!("another ({})", concept::bare_name(kind))
            } else {
                format!("その他の{}", concept::bare_name(kind))
            };
            let mut opts: Vec<(&str, String)> = known.iter().map(|(v, l)| (v.as_str(), l.clone())).collect();
            opts.push(("new", new_label));
            let sel_slot: Rc<RefCell<Option<El>>> = Rc::new(RefCell::new(None));
            let sel = {
                let (ents, kind, set, sel_slot) = (ents.clone(), kind.to_string(), set.clone(), sel_slot.clone());
                select(&opts, true, move |v| {
                    if v != "new" {
                        set(v.parse::<u64>().ok().map(relational::ref_value));
                        return;
                    }
                    let id = ents.kinds.borrow().keys().next_back().map(|k| k + 1).unwrap_or(0);
                    ents.kinds.borrow_mut().insert(id, kind.clone());
                    ents.relabel();
                    if let Some(sel) = sel_slot.borrow().as_ref() {
                        if let Ok(o) = js::document().create_element("option") {
                            let _ = o.set_attribute("value", &id.to_string());
                            o.set_text_content(Some(&ents.label(id)));
                            let _ = sel.append_child(&o);
                        }
                        js::set_input_value(sel, &id.to_string());
                    }
                    set(Some(relational::ref_value(id)));
                    if let Some(f) = ents.changed.borrow().clone() {
                        f();
                    }
                })
            };
            *sel_slot.borrow_mut() = Some(sel.clone());
            if let Some(id) = initial.as_ref().and_then(relational::ref_id) {
                js::set_input_value(&sel, &id.to_string());
                set(Some(relational::ref_value(id)));
            }
            sel
        },
        FieldKind::Sum { left, right } => {
            let side_val: Rc<RefCell<Option<Value>>> = Rc::new(RefCell::new(None));
            let mode: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
            let subs = [stack(vec![]), stack(vec![])];
            for sub in &subs {
                js::set_hidden(sub, true);
            }
            let emit: Rc<dyn Fn()> = {
                let (set, side_val, mode) = (set.clone(), side_val.clone(), mode.clone());
                Rc::new(move || {
                    let name = mode.borrow().clone();
                    if name.is_empty() {
                        return set(None);
                    }
                    return set(Some(Value::Ctor {
                        ty: horei_eval::SUM.into(),
                        name: name,
                        args: vec![side_val.borrow().clone().unwrap_or(Value::Unknown)],
                    }));
                })
            };
            let side_label = |g: &FormField, fallback: &str| -> String {
                let direct: Vec<&horei_api::FieldTerm> = g.terms.iter().filter(|x| x.direct).collect();
                return match direct.as_slice() {
                    [only] => concept::term_name(&only.term),
                    _ => match &g.kind {
                        FieldKind::Record { ty, .. } | FieldKind::Enum { ty, .. } => concept::bare_name(
                            ty,
                        ).to_string(),
                        FieldKind::Ref { kind, .. } => concept::bare_name(kind).to_string(),
                        _ => t(fallback),
                    },
                };
            };
            let sel = {
                let (subs, mode, emit) = (subs.clone(), mode.clone(), emit.clone());
                select(
                    &[
                        (left.name.as_str(), side_label(left, "sumLeft")),
                        (right.name.as_str(), side_label(right, "sumRight")),
                    ],
                    true,
                    move |v| {
                        js::set_hidden(&subs[0], v != "inl");
                        js::set_hidden(&subs[1], v != "inr");
                        *mode.borrow_mut() = if v == "inl" || v == "inr" {
                            v
                        } else {
                            String::new()
                        };
                        emit();
                    },
                )
            };
            let initial_side = match &initial {
                Some(Value::Ctor { name, args, .. }) if name == "inl" || name == "inr" => Some(
                    (name.clone(), args.first().cloned()),
                ),
                _ => None,
            };
            for (sub, g) in subs.iter().zip([&**left, &**right]) {
                let side_set: Setter = {
                    let (side_val, emit, mode, name) =
                        (side_val.clone(), emit.clone(), mode.clone(), g.name.clone());
                    Rc::new(move |v| {
                        if *mode.borrow() != name {
                            return;
                        }
                        *side_val.borrow_mut() = v;
                        emit();
                    })
                };
                let side_initial = match &initial_side {
                    Some((name, v)) if *name == g.name => v.as_ref(),
                    _ => None,
                };
                let sub_label = side_label(g, if g.name == "inl" {
                    "sumLeft"
                } else {
                    "sumRight"
                });
                if let Some((name, _)) = &initial_side {
                    *mode.borrow_mut() = name.clone();
                }
                sub.append_child(&render_field(d, asked, g, &Scope {
                    names: scope.names.iter().cloned().chain([sub_label]).collect(),
                    ..scope.clone()
                }, &format!("{path}.{}", g.name), side_initial, side_set)).unwrap();
            }
            if let Some((name, _)) = &initial_side {
                js::set_input_value(&sel, name);
                js::set_hidden(&subs[0], name != "inl");
                js::set_hidden(&subs[1], name != "inr");
                *mode.borrow_mut() = name.clone();
                emit();
            }
            cont_control_group(ContControlGroupArgs { children: vec![sel, subs[0].clone(), subs[1].clone()] }).root
        },
        FieldKind::Table { args, value } => {
            let rows: Rc<RefCell<Vec<(Vec<Option<Value>>, Option<Value>)>>> =
                Rc::new(RefCell::new(Vec::new()));
            let known = Rc::new(RefCell::new(false));
            let editor = cont_list_editor(ContListEditorArgs { add_label: t("add") });
            js::set_hidden(&editor.root, true);
            let arg_of = |v: &Value| -> Option<horei_api::AppArg> {
                if let Some(id) = relational::ref_id(v) {
                    return Some(horei_api::AppArg::Ref(id));
                }
                if matches!(v, Value::Unknown) {
                    return None;
                }
                return serde_json::to_string(v).ok().map(horei_api::AppArg::Value);
            };
            let emit: Rc<dyn Fn()> = {
                let (set, rows, known) = (set.clone(), rows.clone(), known.clone());
                Rc::new(move || {
                    if !*known.borrow() {
                        return set(None);
                    }
                    let mut out = Vec::new();
                    for (args, v) in rows.borrow().iter() {
                        let Some(args) =
                            args.iter().map(|a| a.as_ref().and_then(arg_of)).collect::<Option<Vec<_>>>() else {
                                continue;
                            };
                        out.push(horei_api::TableRow {
                            args: args,
                            value: v.clone().unwrap_or(Value::Unknown),
                        });
                    }
                    return set(Some(Value::Table { rows: out }));
                })
            };
            let redraw: Redraw = Rc::new(RefCell::new(None));
            {
                let scope = Scope {
                    names: context.to_vec(),
                    ..scope.clone()
                };
                let (d, asked, args, value, f_name, path, rows, emit, redraw_ref, items_el) =
                    (
                        d.clone(),
                        asked.clone(),
                        args.clone(),
                        (**value).clone(),
                        f.name.clone(),
                        path.to_string(),
                        rows.clone(),
                        emit.clone(),
                        redraw.clone(),
                        editor.items.clone(),
                    );
                let f = Rc::new(move || {
                    items_el.set_inner_html("");
                    let n = rows.borrow().len();
                    for i in 0 .. n {
                        let mut kids = Vec::new();
                        let arg_labels = field_labels(&args);
                        for (j, (arg, arg_label)) in args.iter().zip(&arg_labels).enumerate() {
                            let (rows_j, emit_j) = (rows.clone(), emit.clone());
                            let set_j: Setter = Rc::new(move |v| {
                                if let Some((slots, _)) = rows_j.borrow_mut().get_mut(i) {
                                    if let Some(slot) = slots.get_mut(j) {
                                        *slot = v;
                                    }
                                }
                                emit_j();
                            });
                            let current = rows.borrow()[i].0.get(j).cloned().flatten();
                            kids.push(render_field(&d, &asked, arg, &Scope {
                                names: scope.names.iter().cloned().chain([arg_label.clone()]).collect(),
                                ..scope.clone()
                            }, &format!("{path}[{i}].{j}"), current.as_ref(), set_j));
                        }
                        let (rows_v, emit_v) = (rows.clone(), emit.clone());
                        let set_v: Setter = Rc::new(move |v| {
                            if let Some((_, slot)) = rows_v.borrow_mut().get_mut(i) {
                                *slot = v;
                            }
                            emit_v();
                        });
                        let mut sub = value.clone();
                        sub.name = format!("{f_name}[{i}]");
                        let current = rows.borrow()[i].1.clone();
                        let sub_label = field_labels(std::slice::from_ref(&sub)).remove(0);
                        kids.push(render_field(&d, &asked, &sub, &Scope {
                            names: scope.names.iter().cloned().chain([sub_label]).collect(),
                            ..scope.clone()
                        }, &format!("{path}[{i}]"), current.as_ref(), set_v));
                        let row = cont_list_row(ContListRowArgs {
                            remove_label: t("remove"),
                            body: stack(kids),
                        });
                        let (rows_r, emit_r, redraw_r) = (rows.clone(), emit.clone(), redraw_ref.clone());
                        js::on(&row.remove, "click", move |_| {
                            rows_r.borrow_mut().remove(i);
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
                let (rows, emit, redraw, n) = (rows.clone(), emit.clone(), redraw.clone(), args.len());
                js::on(&editor.add, "click", move |_| {
                    rows.borrow_mut().push((vec![
                        None;
                        n
                    ], None));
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
            if let Some(Value::Table { rows: initial_rows }) = initial {
                js::set_input_value(&sel, "known");
                js::set_hidden(&editor.root, false);
                *known.borrow_mut() = true;
                *rows.borrow_mut() = initial_rows.into_iter().map(|r| {
                    let args = r.args.iter().map(|a| match a {
                        horei_api::AppArg::Ref(id) => Some(relational::ref_value(*id)),
                        horei_api::AppArg::Value(s) => serde_json::from_str::<Value>(s).ok(),
                    }).collect();
                    return (args, Some(r.value));
                }).collect();
                if let Some(r) = redraw.borrow().clone() {
                    r();
                }
                emit();
            }
            cont_control_group(ContControlGroupArgs { children: vec![sel, editor.root] }).root
        },
        FieldKind::Record { ty, fields, term } => {
            let index =
                path
                    .strip_suffix(']')
                    .and_then(|p| p.rsplit_once('['))
                    .and_then(|(_, i)| i.parse::<usize>().ok())
                    .map(|i| i + 1);
            let subject = match term {
                Some(t) => Some(
                    format!("{}{}", concept::term_name(t), index.map(|i| format!(" #{i}")).unwrap_or_default()),
                ),
                None => scope.subject.clone(),
            };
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
            let labels = field_labels(fields);
            for (sub, sub_label) in fields.iter().zip(&labels) {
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
                kids.push(render_field(d, asked, sub, &Scope {
                    names: scope.names.iter().cloned().chain([sub_label.clone()]).collect(),
                    party: scope.party.clone(),
                    subject: subject.clone(),
                }, &format!("{path}.{}", sub.name), sub_initial, set_sub));
            }
            emit();
            let group = stack(kids);
            group.set_attribute("data-path", path).unwrap();
            return group;
        },
    };
    let term =
        |ft: &horei_api::FieldTerm| inline(vec![link(&concept::term_name(&ft.term), &concept_href(&ft.decl))]);
    let direct: Vec<&horei_api::FieldTerm> = f.terms.iter().filter(|x| x.direct).collect();
    let asked_as = match direct.as_slice() {
        [only] => Some(only.decl.clone()),
        _ => None,
    };
    let heading = match direct.as_slice() {
        [only] => {
            let en = js::locale_en();
            let mut kind = &f.kind;
            while let FieldKind::Option { inner } = kind {
                kind = &inner.kind;
            }
            let last = only.term.source.chars().last().unwrap_or(' ');
            let shape = match kind {
                FieldKind::Bool if ('\u{3041}' ..= '\u{3096}').contains(&last) && last != 'の' => "predicate",
                FieldKind::Bool => "noun",
                FieldKind::Date => "date",
                FieldKind::Enum { .. } => "which",
                FieldKind::List { .. } => "list",
                _ => "value",
            };
            let of_party = scope.subject.is_some() && scope.subject == scope.party;
            let s = scope.subject.as_ref().map(|s| if en && !of_party {
                format!("the {s}")
            } else {
                s.clone()
            });
            let (pre, post): (String, String) = match (&only.term.actor, en, shape, s) {
                (Some(actor), true, "predicate" | "noun", s) => (
                    format!("{}is it true that {actor} ", s.map(|s| format!("Regarding {s}: ")).unwrap_or_default()),
                    "?".into(),
                ),
                (Some(actor), true, _, s) => (
                    format!("{}what is the ", s.map(|s| format!("Regarding {s}: ")).unwrap_or_default()),
                    format!(" (by {actor})?"),
                ),
                (Some(actor), false, shape, s) => (
                    format!("{}{actor}が", s.map(|s| format!("{s}について、")).unwrap_or_default()),
                    match shape {
                        "date" => "はいつか。",
                        "which" => "はどれか。",
                        "list" => "をすべて挙げてください（挙げたものがすべてであるとして判断します）。",
                        "predicate" | "noun" => "か。",
                        _ => "は？",
                    }.into(),
                ),
                (None, en, shape, s) => match (en, shape, s) {
                    (true, "predicate", Some(s)) => (format!("Is it true that {s} "), "?".into()),
                    (true, "predicate", None) => ("Is this the case: ".into(), "?".into()),
                    (true, "noun", Some(s)) => (format!("Does {s} fall under "), "?".into()),
                    (true, "noun", None) => ("Does ".into(), " apply?".into()),
                    (true, "which", Some(s)) => ("Which ".into(), format!(" applies to {s}?")),
                    (true, "which", None) => ("Which ".into(), " applies?".into()),
                    (true, "list", Some(s)) => (
                        "List all ".into(),
                        format!(" of {s} (every one: the answer is taken as complete)."),
                    ),
                    (true, "list", None) => (
                        "List all ".into(),
                        " (every one: the answer is taken as complete).".into(),
                    ),
                    (true, _, Some(s)) => (format!("What is {s}'s "), "?".into()),
                    (true, _, None) => ("What is the ".into(), "?".into()),
                    (false, "predicate", s) => (s.map(|s| format!("{s}は、")).unwrap_or_default(), "か。".into()),
                    (false, "noun", s) => (s.map(|s| format!("{s}は、")).unwrap_or_default(), "に該当するか。".into()),
                    (false, shape, s) => (s.map(|s| format!("{s}の")).unwrap_or_default(), match shape {
                        "date" => "はいつか。",
                        "which" => "はどれか。",
                        "list" => "をすべて挙げてください（挙げたものがすべてであるとして判断します）。",
                        _ => "は？",
                    }.into()),
                },
            };
            inline(
                vec![text(&pre), link(&concept::term_name(&only.term), &concept_href(&only.decl)), text(&post)],
            )
        },
        _ => text(label),
    };
    let mut rows = Vec::new();
    for ft in f.terms.iter().filter(|x| asked_as.as_ref() != Some(&x.decl)) {
        rows.push((t("concept"), term(ft)));
    }
    let mut provisions: Vec<horei_api::Provision> = Vec::new();
    for p in f.terms.iter().filter_map(|ft| ft.provision.clone()) {
        if !provisions.contains(&p) {
            provisions.push(p);
        }
    }
    if provisions.is_empty() {
        provisions.extend(
            f.fact.as_ref().and_then(|fact| d.decl(&fact.owner)).and_then(|o| o.decl.provision.clone()),
        );
    }
    for p in provisions {
        let path = p.path();
        let title = if p.instrument.title.is_empty() {
            p.instrument.law_id.clone()
        } else {
            p.instrument.title.clone()
        };
        let source = if d.has_snapshot(&p.instrument.law_id) {
            link(&format!("{title} {path}"), &law_href(&p.instrument.law_id, Some(&path)))
        } else {
            inline(
                vec![
                    link(&format!("{title} {path}"), &egov_href(&p.instrument.law_id)),
                    text(" "),
                    note_inline(&t("notInCorpus")),
                ],
            )
        };
        let quote = inline(vec![]);
        let (d, q, p2) = (d.clone(), quote.clone(), p.clone());
        wasm_bindgen_futures::spawn_local(async move {
            if !d.has_snapshot(&p2.instrument.law_id) {
                return;
            }
            let path = p2.path();
            let article = path.split('/').next().unwrap_or(&path).to_string();
            let Ok(page) = d.article(&p2.instrument.law_id, &article).await else {
                return
            };
            let Some(x) = find(&page.root, &path).and_then(|n| n.get("text")).and_then(|x| x.as_str()) else {
                return
            };
            if !x.is_empty() {
                q.append_child(&leaf_quote_text(LeafQuoteTextArgs { text: x.to_string() }).root).unwrap();
            }
        });
        rows.push((t("from"), stack(vec![source, quote])));
    }
    return cont_form_field(ContFormFieldArgs {
        context: match (&scope.party, asked_as.is_some()) {
            (Some(p), true) if scope.subject.as_ref() != Some(p) => Some(format!("{}: {p}", t("about"))),
            (_, true) => None,
            (_, false) => (!context.is_empty()).then(|| format!("{}: {}", t("about"), context.join(" › "))),
        },
        heading: heading,
        details: if rows.is_empty() {
            vec![]
        } else {
            vec![entry(None, rows)]
        },
        control: control,
        path: path.to_string(),
    }).root;
}

struct Root {
    index: Json,
    outline: Export,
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
    let query: &str = full.split_once('?').map(|(_, qs)| qs).unwrap_or("");
    let q = search::param(query, "q").unwrap_or_default();
    let mark = full.split_once('?').and_then(|(_, qs)| search::param(qs, "mark")).unwrap_or_default();
    let form_inputs: BTreeMap<String, Value> =
        full
            .split_once('?')
            .and_then(|(_, qs)| search::param(qs, "in"))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
    QUERY.with(|q| *q.borrow_mut() = choice.query());
    let shown = 'resolve: {
        let export: &Export = &root.outline;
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
        _ => root.outline.in_force("9999-12-31").map(|v| v.id.clone()),
    };
    let view_data: Result<Rc<Data>, JsValue> = async {
        let view: Option<&str> = view.as_deref();
        let key = view.unwrap_or("");
        if let Some(d) = root.views.borrow().get(key) {
            return Ok::<Rc<Data>, JsValue>(d.clone());
        }
        let d = Rc::new(async {
            let root: &Root = &root;
            let view: Option<&horei_api::View> =
                view.and_then(|id| root.outline.views.iter().find(|v| v.id == id));
            let fail = |e: String| JsValue::from_str(&e);
            let dir = match view {
                Some(v) => format!("view/{}/", js_sys::encode_uri_component(&v.id)),
                None => String::new(),
            };
            let index: Json = match view {
                Some(_) => serde_json::from_str(
                    &js::fetch_text(&content_url(&format!("{dir}index.json"))).await?,
                ).map_err(|e| fail(e.to_string()))?,
                None => root.index.clone(),
            };
            let decls =
                horei_search::decls::Root::from_json(
                    &js::fetch_text(&content_url(&format!("{dir}{}", horei_search::decls::ROOT))).await?,
                ).map_err(fail)?;
            let changes = view.and_then(|v| {
                return root
                    .index
                    .get("views")?
                    .as_array()?
                    .iter()
                    .find(|e| e.get("id").and_then(|i| i.as_str()) == Some(v.id.as_str()));
            });
            let names = |key: &str| -> BTreeSet<String> {
                return changes
                    .and_then(|c| c.get(key))
                    .and_then(|a| a.as_array())
                    .map(|a| a.iter().filter_map(|n| n.as_str().map(String::from)).collect())
                    .unwrap_or_default();
            };
            return Ok::<Data, JsValue>(Data {
                amended: names("amended"),
                added: names("added"),
                changed: names("changed_decls").len(),
                registered: view.map(|v| v.instruments.clone()).unwrap_or_else(|| root.outline.instruments.clone()),
                index: index,
                decls: decls,
                facts: RefCell::new(None),
                invariants: RefCell::new(None),
                loaded: RefCell::new(Loaded::default()),
                articles: RefCell::new(BTreeMap::new()),
                card_pages: RefCell::new(BTreeMap::new()),
                cards: RefCell::new(None),
                dir: dir,
                view: view.cloned(),
                search: RefCell::new(None),
            });
        }.await?);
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
        if root.outline.views.is_empty() {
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
        let mut bills: Vec<&horei_api::View> = root.outline.bills().collect();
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
    let mut doc_title: Option<String> = None;
    list::CURRENT.with(|c| *c.borrow_mut() = None);
    let status = {
        let el = inline(vec![]);
        el.set_id("content-status");
        fill_content_notice(&el);
        el
    };
    let body = match parts.first().map(String::as_str) {
        None | Some("") => {
            crumbs.clear();
            let d: &Data = &d;
            let changed: Vec<&str> = d.amended.iter().chain(d.added.iter()).map(String::as_str).collect();
            let unloaded = d.ensure(&changed, false).await.err();
            let rows: Vec<Vec<El>> = d
                .instruments()
                .iter()
                .map(|i| {
                    let id = i["law_id"].as_str().unwrap_or("");
                    let title = i["title"].as_str().filter(|s| !s.is_empty()).unwrap_or(id);
                    let c = |k: &str| {
                        return i.get("counts").and_then(|c| c.get(k)).and_then(|v| v.as_u64()).unwrap_or(0);
                    };
                    let done = c("cited") + c("covered");
                    let total = done + c("partial") + c("none");
                    vec![
                        link(title, &law_href(id, None)),
                        text(&i.get("kind").and_then(|k| k.as_str()).map(kind_label).unwrap_or_default()),
                        code(i["revision_id"].as_str().unwrap_or("")),
                        leaf_coverage_bar(LeafCoverageBarArgs {
                            done: done as f64,
                            total: total as f64,
                        }).root,
                        text(&format!("{done} / {total}")),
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
                                text(""),
                                text(&format!("0 / {}", t("unknownTotal"))),
                            ]
                        }),
                )
                .collect();
            let table = cont_table(ContTableArgs {
                headers: vec![t("law"), String::new(), "e-Gov".into(), t("coverage"), String::new()],
                rows: rows,
            }).root;
            let mut top = vec![page_title(PageTitleArgs {
                title: t("laws"),
                subtitle: None,
            }).root, table];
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
                let mut out: Vec<El> = names.iter().map(|(n, change)| {
                    let title = match d.decl(n).and_then(|r| r.decl.term.clone()) {
                        Some(term) => concept::term_name(&term),
                        None => concept::bare_name(n),
                    };
                    return entry(Some(link(&title, &concept_href(n))), vec![(t("change"), text(change))]);
                }).collect();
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
                let rebuilt = d.changed.saturating_sub(d.amended.len() + d.added.len());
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
            if let Some(e) = unloaded {
                top.push(note(&js::error_text(&e)));
            }
            top.push(par(vec![link(&t("mcp"), &page_href("mcp"))]));
            stack(top)
        },
        Some("law") if parts.len() >= 2 => 'view_law: {
            let d: &Rc<Data> = &d;
            let law_id: &str = &parts[1];
            if parts.len() < 3 {
                doc_title = Some(concept::law_title(d, law_id));
                let file = horei_search::page::law_file(law_id);
                let page: horei_search::page::LawPage =
                    match js::fetch_text(&content_url(&format!("{}{file}", d.dir))).await {
                        Ok(text) => match serde_json::from_str(&text) {
                            Ok(p) => p,
                            Err(e) => break 'view_law note(&format!("{file}: {e}")),
                        },
                        Err(e) => break 'view_law note(&js::error_text(&e)),
                    };

                fn build(law_id: &str, n: &horei_search::page::Toc) -> El {
                    if n.status.is_some() {
                        let lab =
                            inline(
                                vec![
                                    leaf_status_dot(
                                        LeafStatusDotArgs { status: n.status.clone().unwrap_or_default() },
                                    ).root,
                                    link(&n.label, &law_href(law_id, n.path.as_deref())),
                                ],
                            );
                        return cont_toc_node(ContTocNodeArgs {
                            label: lab,
                            terms: glossary(&n.terms, &t("glossary")),
                            children: vec![],
                            container: false,
                        }).root;
                    }
                    return cont_toc_node(ContTocNodeArgs {
                        label: text(&n.label),
                        terms: glossary(&n.terms, &t("glossary")),
                        children: n.children.iter().map(|c| build(law_id, c)).collect(),
                        container: true,
                    }).root;
                }

                let subtitle = inline(vec![text(&page.law_num), text(" · "), code(&page.revision_id)]);
                let mut out =
                    vec![
                        page_title(PageTitleArgs {
                            title: page.title.clone(),
                            subtitle: Some(subtitle),
                        }).root,
                        cont_toc_root(
                            ContTocRootArgs { children: page.toc.iter().map(|c| build(law_id, c)).collect() },
                        ).root,
                    ];
                if let Some(whole) = glossary(&page.terms, &format!("{} · {}", t("glossary"), t("wholeLaw"))) {
                    out.insert(1, whole);
                }
                break 'view_law stack(out);
            }
            let path = parts[2..].join("/");
            let article = path.split('/').next().unwrap_or(&path).to_string();
            let page = match d.article(law_id, &article).await {
                Ok(p) => p,
                Err(e) => {
                    crumbs.push(link(&concept::law_title(d, law_id), &law_href(law_id, None)));
                    break 'view_law note(&js::error_text(&e));
                },
            };
            let parents = page.crumbs.split_last().map(|(_, p)| p).unwrap_or(&[]);
            crumbs.extend(concept::steps_crumbs(d, law_id, parents));
            doc_title =
                Some(
                    page
                        .crumbs
                        .last()
                        .map(|s| format!("{} · {}", s.label, concept::law_title(d, law_id)))
                        .unwrap_or_else(|| concept::law_title(d, law_id)),
                );
            let mark: &str = &mark;
            let mut base: BTreeMap<String, String> = BTreeMap::new();
            if d.view.is_some() {
                let file =
                    horei_search::page::article_file(
                        law_id,
                        &js_sys::encode_uri_component(&article).as_string().unwrap_or_default(),
                    );
                let base_page: Option<horei_search::page::ArticlePage> =
                    js::fetch_text(&content_url(&file)).await.ok().and_then(|s| serde_json::from_str(&s).ok());
                let mut todo: Vec<&Json> = base_page.iter().map(|p| &p.root).collect();
                while let Some(n) = todo.pop() {
                    if let (Some(p), Some(s)) =
                        (n.get("path").and_then(|x| x.as_str()), n.get("text").and_then(|x| x.as_str())) {
                        base.insert(p.to_string(), s.to_string());
                    }
                    todo.extend(children(n));
                }
            }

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
                            path: p.clone(),
                            label: match status.as_str() {
                                "cited" => format!("{}: {}", t("lean"), t("cited")),
                                "covered" | "partial" => format!("{}: {}", t("lean"), t(&status)),
                                _ => t("none"),
                            },
                        }).root;
                        let filled = Rc::new(RefCell::new(false));
                        let (d2, panel2, decls2, p2) = (d.clone(), panel.clone(), decls.clone(), p.clone());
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
                                    let (d3, panel3, decls3) = (d2.clone(), panel2.clone(), decls2.clone());
                                    wasm_bindgen_futures::spawn_local(async move {
                                        let names: Vec<&str> = decls3.iter().map(String::as_str).collect();
                                        if let Err(e) = d3.ensure(&names, false).await {
                                            panel3.append_child(&note(&js::error_text(&e))).unwrap();
                                            return;
                                        }
                                        for name in &decls3 {
                                            let card = 'decl_card: {
                                                let Some(r) = d3.decl(name) else {
                                                    break 'decl_card note(&format!("{name}?"));
                                                };
                                                let decl = &r.decl;
                                                let src = decl.source.clone().unwrap_or_else(|| decl.type_.clone());
                                                let shown = shown_lean(&src);
                                                let mut short_names: BTreeMap<&str, BTreeSet<&str>> =
                                                    BTreeMap::new();
                                                for n in r
                                                    .refs
                                                    .iter()
                                                    .chain(r.decl.deps.iter())
                                                    .chain([&r.decl.name]) {
                                                    short_names.entry(short(n)).or_default().insert(n);
                                                }
                                                let mut out = Vec::new();
                                                let mut rest = shown.as_str();
                                                while let Some(start) = rest.find('«') {
                                                    let after = &rest[start..];
                                                    let Some(end) = after.find('»') else {
                                                        break
                                                    };
                                                    let token = &after[..end + '»'.len_utf8()];
                                                    out.push(text(&rest[..start]));
                                                    match short_names
                                                        .get(token)
                                                        .filter(|c| c.len() == 1)
                                                        .and_then(|c| c.first()) {
                                                        Some(full) => out.push(link(token, &concept_href(full))),
                                                        None => out.push(text(token)),
                                                    }
                                                    rest = &after[end + '»'.len_utf8()..];
                                                }
                                                out.push(text(rest));
                                                break 'decl_card cont_decl_card(
                                                    ContDeclCardArgs {
                                                        body: leaf_code_block(
                                                            LeafCodeBlockArgs { children: out },
                                                        ).root,
                                                    },
                                                ).root;
                                            };
                                            panel3.append_child(&card).unwrap();
                                        }
                                    });
                                }
                            }
                            let hidden_class = class_hidden(ClassHiddenArgs {}).value;
                            js::set_hidden(&panel2, !panel2.class_list().contains(&hidden_class));
                        });
                        (
                            Some(btn),
                            Some(panel),
                            Some(leaf_anchor(LeafAnchorArgs { href: law_href(law_id, Some(p)) }).root),
                            Some(format!("p-{p}")),
                        )
                    },
                    None => (None, None, None, None),
                };
                let title =
                    ["title", "caption"]
                        .iter()
                        .filter_map(|k| n.get(*k).and_then(|v| v.as_str()))
                        .collect::<Vec<_>>()
                        .join("　");
                let body_text = n.get("text").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(|s| {
                    let old = match &path {
                        Some(p) if !base.is_empty() => Some(base.get(p).map(String::as_str).unwrap_or("")),
                        _ => None,
                    };
                    if let Some(old) = old.filter(|old| *old != s) {
                        let (a, b): (Vec<char>, Vec<char>) = (old.chars().collect(), s.chars().collect());
                        let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
                        let suf =
                            a[pre..].iter().rev().zip(b[pre..].iter().rev()).take_while(|(x, y)| x == y).count();
                        let piece = |c: &[char]| c.iter().collect::<String>();
                        return inline(vec![text(&piece(&b[..pre])), leaf_edit(LeafEditArgs {
                            inserted: false,
                            text: piece(&a[pre .. a.len() - suf]),
                        }).root, leaf_edit(LeafEditArgs {
                            inserted: true,
                            text: piece(&b[pre .. b.len() - suf]),
                        }).root, text(&piece(&b[b.len() - suf..]))]);
                    }
                    let d: &Data = d;
                    let spans: Vec<horei_search::page::Span> =
                        n.get("spans").and_then(|x| serde_json::from_value(x.clone()).ok()).unwrap_or_default();
                    let terms: Vec<horei_search::page::Span> =
                        n.get("terms").and_then(|x| serde_json::from_value(x.clone()).ok()).unwrap_or_default();

                    fn flush(buf: &mut String, out: &mut Vec<El>) {
                        if !buf.is_empty() {
                            out.push(text(buf));
                            buf.clear();
                        }
                    }

                    let chars: Vec<char> = s.chars().collect();
                    let refs: Vec<(usize, usize, String, String)> = spans.iter().map(|x| {
                        let by =
                            || format!(
                                "{} {}",
                                t("filledBy"),
                                x
                                    .by
                                    .iter()
                                    .map(|r| concept::cite_label(d, r))
                                    .collect::<BTreeSet<_>>()
                                    .into_iter()
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            );
                        let (href, title) = if !x.concept.is_empty() {
                            (concept_href(&x.concept), by())
                        } else {
                            (if d.has_snapshot(&x.law_id) {
                                law_href(&x.law_id, Some(&x.path))
                            } else {
                                egov_href(&x.law_id)
                            }, if x.by.is_empty() {
                                format!("{} {}", concept::law_title(d, &x.law_id), x.path)
                            } else {
                                by()
                            })
                        };
                        return (x.start, x.len, href, title);
                    }).collect();
                    let mut out = Vec::new();
                    let mut buf = String::new();
                    let mut i = 0;
                    let mut r = 0;
                    let mut k = 0;
                    while i < chars.len() {
                        while r < refs.len() && refs[r].0 < i {
                            r += 1;
                        }
                        while k < terms.len() && terms[k].start < i {
                            k += 1;
                        }
                        if let Some((start, len, href, title)) = refs.get(r).filter(|x| x.0 == i && x.1 > 0) {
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
                        if let Some(term) = terms.get(k).filter(|x| x.start == i && x.len > 0) {
                            let end = (i + term.len).min(chars.len());
                            let inner = refs[r..].iter().take_while(|x| x.0 < end).count();
                            flush(&mut buf, &mut out);
                            let piece = |from: usize, to: usize| leaf_term_link(LeafTermLinkArgs {
                                text: chars[from .. to].iter().collect(),
                                href: concept_href(&term.concept),
                                title: term.concept.clone(),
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
                            k += 1;
                            continue;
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
                        let pills: horei_search::page::Pills =
                            n
                                .get("pills")
                                .and_then(|x| serde_json::from_value(x.clone()).ok())
                                .unwrap_or_default();
                        let edges_href = |list: &str| page_href(&format!("{list}/{law_id}/{p}"));
                        let pill_link = |label: String, href: String| {
                            return leaf_pill_link(LeafPillLinkArgs {
                                text: label,
                                href: href,
                            }).root;
                        };
                        let capped =
                            |
                                out: &mut Vec<El>,
                                mut items: Vec<(String, String)>,
                                more: usize,
                                more_href: Option<&str>,
                            | {
                                let mut seen = BTreeSet::new();
                                items.retain(|(label, _)| seen.insert(label.clone()));
                                for (label, href) in items.iter().take(horei_search::page::SHOWN) {
                                    out.push(pill_link(label.clone(), href.clone()));
                                }
                                let rest = items.len().saturating_sub(horei_search::page::SHOWN) + more;
                                if rest > 0 {
                                    let label = "…".to_string();
                                    out.push(match more_href {
                                        Some(href) => pill_link(label, href.to_string()),
                                        None => note_inline(&label),
                                    });
                                }
                            };
                        let mut out = Vec::new();
                        capped(&mut out, pills.filled.iter().map(|x| {
                            let key = match x.role {
                                horei_api::DefinitionRole::FillIn => "filledBy",
                                horei_api::DefinitionRole::Reading => "readBy",
                            };
                            return (format!("{} {}", t(key), concept::cite_label(d, &x.r)), concept_href(&x.r.name));
                        }).collect(), 0, None);
                        if pills.open {
                            out.push(note_inline(&t("openInput")));
                        }
                        capped(&mut out, pills.defines.iter().map(|x| {
                            let key = match x.role {
                                horei_api::DefinitionRole::Reading => "reads",
                                horei_api::DefinitionRole::FillIn => "defines",
                            };
                            return (format!("{} {}", t(key), concept::ref_title(&x.r)), concept_href(&x.r.name));
                        }).collect(), 0, None);
                        capped(
                            &mut out,
                            pills
                                .applied_by
                                .iter()
                                .map(
                                    |r| (
                                        format!("{} {}", t("appliedBy"), concept::cite_label(d, r)),
                                        concept_href(&r.name),
                                    ),
                                )
                                .collect(),
                            pills.applied_by_more,
                            Some(&edges_href("applied-by")),
                        );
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
                    anchor: anchor,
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

            let mut out = Vec::new();
            out.extend(glossary(&page.glossary, &t("glossary")));
            out.push(render(d, law_id, &page.root, &[], &path, mark, &base));
            stack(out)
        },
        Some("concept") if parts.len() >= 2 => 'view_concept: {
            let d: &Rc<Data> = &d;
            let name: &str = &parts[1];
            let (card, ensured) = futures_util::future::join(d.card(name), d.ensure(&[name], false)).await;
            if let Err(e) = ensured {
                break 'view_concept note(&js::error_text(&e));
            }
            let record = match d.record(name) {
                Ok(Some(r)) => r,
                Ok(None) => break 'view_concept note(&format!("{}: {name}", t("notFound"))),
                Err(e) => break 'view_concept note(&e),
            };
            let card: horei_search::page::Card = match card {
                Ok(Some(c)) => c,
                Ok(None) => break 'view_concept note(&format!("{}: {name}", t("notFound"))),
                Err(e) => break 'view_concept note(&js::error_text(&e)),
            };
            let decl = &record.decl;
            let this = horei_search::page::Ref {
                name: name.to_string(),
                place: card.place.clone(),
                term: decl.term.clone(),
            };
            crumbs.extend(concept::place_crumbs(d, &card.place));
            let title = concept::ref_title(&this);
            let list_href = |key: &str| page_href(&format!("concept/{}/{key}", js_sys::encode_uri_component(name)));
            if let Some(key) = parts.get(2).map(String::as_str) {
                let (heading, entries) = match key {
                    "defined-by" => (t("definedBy"), concept::defined_entries(d, &card, decl)),
                    "refers-to" => (t("refersTo"), concept::refers_entries(d, &card)),
                    "used-by" => (t("usedBy"), concept::used_entries(d, &card)),
                    "interpretations" => (t("interpretations"), concept::interpretation_entries(d, &card)),
                    _ => break 'view_concept note(&format!("{}: {key}", t("notFound"))),
                };
                crumbs.push(link(&title, &concept_href(name)));
                doc_title = Some(format!("{heading} · {title}"));
                break 'view_concept list::page(&heading, format!("{heading} · {title}"), entries);
            }
            let mut subtitle = Vec::new();
            if let Some(p) = &decl.provision {
                if matches!(p.instrument.kind, horei_api::SourceKind::AdminGuidance | horei_api::SourceKind::CaseLaw) {
                    subtitle.push(leaf_pill(LeafPillArgs {
                        text: kind_label(
                            &serde_json::to_value(p.instrument.kind)
                                .ok()
                                .and_then(|v| v.as_str().map(str::to_string))
                                .unwrap_or_default(),
                        ),
                        title: Some(t("readingNotLaw")),
                    }).root);
                }
            }
            let mut out = vec![page_title(PageTitleArgs {
                title: title.clone(),
                subtitle: (!subtitle.is_empty()).then(|| inline(subtitle)),
            }).root];
            if d.amended.contains(name) || d.added.contains(name) {
                out.push(note(&format!("{} — {}", if d.added.contains(name) {
                    t("added")
                } else {
                    t("amended")
                }, t("amendedNote"))));
            }
            if matches!(decl.ir, Some(Decl::Function { .. })) {
                out.push(par(vec![leaf_action_link(LeafActionLinkArgs {
                    text: t("openForm"),
                    href: form_href(name),
                }).root]));
            }
            out.extend(
                list::preview(&t("definedBy"), &concept::defined_entries(d, &card, decl), &list_href("defined-by")),
            );
            out.extend(
                list::preview(&t("refersTo"), &concept::refers_entries(d, &card), &list_href("refers-to")),
            );
            out.extend(list::preview(&t("usedBy"), &concept::used_entries(d, &card), &list_href("used-by")));
            out.extend(
                list::preview(
                    &t("interpretations"),
                    &concept::interpretation_entries(d, &card),
                    &list_href("interpretations"),
                ),
            );
            if let Some(e) = &decl.ir_error {
                out.push(par(vec![text(&format!("{}: ", t("noIr"))), code(e)]));
            }
            stack(out)
        },
        Some("applied-by") if parts.len() >= 3 => 'view_edges: {
            let d: &Rc<Data> = &d;
            let law_id: &str = &parts[1];
            let path: &str = &parts[2..].join("/");
            let article = path.split('/').next().unwrap_or(path);
            let page = match d.article(law_id, article).await {
                Ok(p) => p,
                Err(e) => {
                    crumbs.push(link(&concept::law_title(d, law_id), &law_href(law_id, None)));
                    break 'view_edges note(&js::error_text(&e));
                },
            };
            crumbs.extend(concept::steps_crumbs(d, law_id, &page.crumbs));
            let statement = format!("{} {path}", concept::law_title(d, law_id));
            if path.contains('/') {
                crumbs.push(link(&statement, &law_href(law_id, Some(path))));
            }
            let Some(node) = find(&page.root, path) else {
                break 'view_edges note(&format!("{}: {path}", t("notFound")));
            };
            let pills: horei_search::page::Pills =
                node.get("pills").and_then(|x| serde_json::from_value(x.clone()).ok()).unwrap_or_default();
            let mut refs = pills.applied_by.clone();
            if pills.applied_by_more > 0 {
                let file =
                    horei_search::page::edges_file(
                        law_id,
                        &path
                            .split('/')
                            .map(|x| js_sys::encode_uri_component(x).as_string().unwrap_or_default())
                            .collect::<Vec<_>>()
                            .join("/"),
                    );
                let full: Result<horei_search::page::EdgesPage, String> =
                    match js::fetch_text(&content_url(&format!("{}{file}", d.dir))).await {
                        Ok(text) => serde_json::from_str(&text).map_err(|e| e.to_string()),
                        Err(e) => Err(js::error_text(&e)),
                    };
                match full {
                    Ok(full) => {
                        if !full.applied_by.is_empty() {
                            refs = full.applied_by;
                        }
                    },
                    Err(e) => break 'view_edges note(&e),
                }
            }
            let heading = t("appliedByHeading");
            doc_title = Some(format!("{heading} · {statement}"));
            let entries = concept::sorted(refs).iter().map(|r| list::Entry::concept(d, r)).collect();
            list::page(&heading, format!("{heading} · {statement}"), entries)
        },
        Some("form") if parts.len() >= 2 => {
            let concept_title = match d.card(&parts[1]).await {
                Ok(Some(card)) => {
                    crumbs.extend(concept::place_crumbs(&d, &card.place));
                    concept::ref_title(&horei_search::page::Ref {
                        name: parts[1].clone(),
                        place: card.place.clone(),
                        term: card.term.clone(),
                    })
                },
                _ => short(&parts[1]).to_string(),
            };
            crumbs.push(link(&concept_title, &concept_href(&parts[1])));
            doc_title = Some(format!("{} · {concept_title}", t("form")));
            'view_form: {
                let d: &Rc<Data> = &d;
                let name: &str = &parts[1];
                let ensured: Result<(), JsValue> = async {
                    d.ensure(&[name], true).await?;
                    if d.invariants.borrow().is_none() {
                        let text =
                            js::fetch_text(
                                &content_url(&format!("{}{}", d.dir, horei_search::decls::INVARIANTS)),
                            ).await?;
                        let invariants =
                            horei_search::decls::invariants_from_json(&text).map_err(|e| JsValue::from_str(&e))?;
                        *d.invariants.borrow_mut() = Some(Rc::new(invariants));
                    }
                    if d.facts.borrow().is_some() {
                        return Ok(());
                    }
                    let text =
                        js::fetch_text(&content_url(&format!("{}{}", d.dir, horei_search::decls::FACTS))).await?;
                    let facts = horei_search::decls::facts_from_json(&text).map_err(|e| JsValue::from_str(&e))?;
                    *d.facts.borrow_mut() = Some(Rc::new(facts));
                    return Ok(());
                }.await;
                if let Err(e) = ensured {
                    break 'view_form note(&js::error_text(&e));
                }
                match d.record(name) {
                    Ok(Some(_)) => { },
                    Ok(None) => break 'view_form note(&format!("{}: {name}", t("notFound"))),
                    Err(e) => break 'view_form note(&e),
                }
                match d.interpret(&[name], |i| i.relational(name)) {
                    Ok(Some(params)) => {
                        let kinds: BTreeMap<u64, String> =
                            search::param(query, "ent")
                                .and_then(|s| serde_json::from_str(&s).ok())
                                .unwrap_or_default();
                        let mut invariants: Vec<String> = Vec::new();
                        if let Some(index) = d.invariants.borrow().clone() {
                            for p in &params {
                                let horei_api::RelParam::Situation { ty, .. } = p else {
                                    continue;
                                };
                                let mut types = vec![ty.clone()];
                                if let Some(r) = d.decl(ty) {
                                    types.extend(r.decl.parents.iter().cloned());
                                }
                                for ty in types {
                                    invariants.extend(index.get(&ty).into_iter().flatten().cloned());
                                }
                            }
                        }
                        invariants.sort();
                        invariants.dedup();
                        let names: Vec<&str> = invariants.iter().map(String::as_str).collect();
                        if let Err(e) = d.ensure(&names, true).await {
                            break 'view_form note(&js::error_text(&e));
                        }
                        break 'view_form relational::form(
                            d,
                            name,
                            &concept_title,
                            params,
                            form_inputs.clone(),
                            kinds,
                            invariants,
                        );
                    },
                    Ok(None) => { },
                    Err(e) => break 'view_form leaf_pre(LeafPreArgs { text: e }).root,
                }
                let schema = match d.interpret(&[name], |i| i.form(name)) {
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
                        let inputs = state.inputs.borrow();
                        js::set_hash_quietly(&if inputs.is_empty() {
                            form_href(&name)
                        } else {
                            with_param(
                                form_href(&name),
                                "in",
                                &serde_json::to_string(&*inputs).unwrap_or_default(),
                            )
                        }, false);
                        drop(inputs);
                        let r = d.interpret(&[&name], |i| i.evaluate(&name, &state.inputs.borrow()));
                        result_slot.set_inner_html("");
                        let needed_class = class_needed(ClassNeededArgs {}).value;
                        match r {
                            Err(e) => result_slot
                                .append_child(&leaf_pre(LeafPreArgs { text: e.to_string() }).root)
                                .map(|_| ())
                                .unwrap(),
                            Ok(ev) => {
                                let next: Vec<String> = ev.next.iter().map(ToString::to_string).collect();
                                let touched = asked.touched.borrow();
                                if let Ok(list) = fields.query_selector_all("[data-path]") {
                                    for i in 0 .. list.length() {
                                        if let Some(el) = list.get(i).and_then(|n| n.dyn_into::<El>().ok()) {
                                            let p = el.get_attribute("data-path").unwrap_or_default();
                                            js::set_class(&el, &needed_class, next.contains(&p));
                                            let shown = next.iter().chain(touched.iter()).any(|q| {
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
                                let title = match &ev.value {
                                    Value::Unknown => t("completeAll"),
                                    Value::Bool(true) => format!("{}: {}", t("result"), t("true")),
                                    Value::Bool(false) => format!("{}: {}", t("result"), t("false")),
                                    Value::None => format!("{}: {}", t("result"), t("notApplicable")),
                                    value => format!("{}: {}", t("result"), value_text(value)),
                                };
                                let state_s = match &ev.value {
                                    Value::Bool(true) => "true",
                                    Value::Bool(false) => "false",
                                    Value::Unknown => "unknown",
                                    Value::None => "na",
                                    _ => "value",
                                };
                                result_slot.append_child(&leaf_result_box(LeafResultBoxArgs {
                                    state: state_s.into(),
                                    title: title,
                                }).root).unwrap();
                            },
                        }
                    })
                };
                asked.loading.set(true);
                let labels = field_labels(&schema);
                for (f, label) in schema.iter().zip(&labels) {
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
                    fields.append_child(&render_field(d, &asked, f, &Scope {
                        names: vec![label.clone()],
                        party: None,
                        subject: None,
                    }, &f.name, form_inputs.get(&f.name), set)).unwrap();
                }
                asked.loading.set(false);
                refresh();
                let mut out = vec![page_title(PageTitleArgs {
                    title: if js::locale_en() {
                        format!("Evaluate {concept_title}")
                    } else {
                        format!("{concept_title}の判定")
                    },
                    subtitle: None,
                }).root];
                out.push(fields);
                out.push(result_slot);
                break 'view_form stack(out);
            }
        },
        Some("mcp") => {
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
        source_href: "https://github.com/andrewbaxter/hourei".into(),
    }).root;
    let doc_body = js::document().body().expect("body");
    doc_body.set_inner_html("");
    doc_body.append_child(&page).unwrap();
    {
        let heading =
            js::document()
                .query_selector("main h1")
                .ok()
                .flatten()
                .and_then(|h| h.text_content())
                .filter(|s| !s.is_empty());
        js::document().set_title(&match doc_title.or(heading) {
            Some(name) if !parts.first().is_none_or(|p| p.is_empty()) => format!("{name} · {SITE_NAME}"),
            _ => SITE_NAME.to_string(),
        });
    }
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

#[derive(Clone)]
struct Scope {
    names: Vec<String>,
    party: Option<String>,
    subject: Option<String>,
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

fn shown_lean(src: &str) -> String {
    let mut out = String::new();
    let mut rest = src;
    loop {
        let doc = rest.find("/--");
        let attr = rest.find("@[");
        let (start, end) = match (doc, attr) {
            (Some(d), a) if a.is_none_or(|a| d < a) => {
                let Some(len) = rest[d..].find("-/") else {
                    break
                };
                (d, d + len + "-/".len())
            },
            (_, Some(a)) => {
                let mut in_str = false;
                let mut escaped = false;
                let mut close = None;
                for (i, c) in rest[a + "@[".len()..].char_indices() {
                    if in_str {
                        if escaped {
                            escaped = false;
                        } else if c == '\\' {
                            escaped = true;
                        } else if c == '"' {
                            in_str = false;
                        }
                    } else if c == '"' {
                        in_str = true;
                    } else if c == ']' {
                        close = Some(a + "@[".len() + i + 1);
                        break;
                    }
                }
                let Some(close) = close else {
                    break
                };
                (a, close)
            },
            _ => break,
        };
        let line_start = rest[..start].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let mut end = end;
        let blank_before = rest[line_start .. start].trim().is_empty();
        let tail = &rest[end..];
        let line_end = tail.find('\n').unwrap_or(tail.len());
        if blank_before && tail[..line_end].trim().is_empty() {
            out.push_str(&rest[..line_start]);
            end += (line_end + 1).min(tail.len());
        } else {
            out.push_str(&rest[..start]);
            end += tail.len() - tail.trim_start_matches([' ', '\t']).len();
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    return out;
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
            let outline_text = js::fetch_text(&content_url("outline.json")).await?;
            let index: Json = serde_json::from_str(&index_text).map_err(|e| JsValue::from_str(&e.to_string()))?;
            let outline = Export::from_json(&outline_text).map_err(|e| JsValue::from_str(&e.to_string()))?;
            return Ok(Root {
                index: index,
                outline: outline,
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
        "law" => {
            if en {
                "Law"
            } else {
                "法令"
            }
        },
        "from" => {
            if en {
                "From"
            } else {
                "出典"
            }
        },
        "text" => {
            if en {
                "Text"
            } else {
                "本文"
            }
        },
        "change" => {
            if en {
                "Change"
            } else {
                "変更"
            }
        },
        "unknownTotal" => {
            if en {
                "unknown"
            } else {
                "不明"
            }
        },
        "completeAll" => {
            if en {
                "Complete all questions above"
            } else {
                "上の質問すべてに回答してください"
            }
        },
        "about" => {
            if en {
                "About"
            } else {
                "対象"
            }
        },
        "concept" => {
            if en {
                "Concept"
            } else {
                "概念"
            }
        },
        "interpretations" => {
            if en {
                "Non-binding interpretations"
            } else {
                "拘束力のない解釈"
            }
        },
        "where" => {
            if en {
                "where"
            } else {
                "読替え:"
            }
        },
        "whereIs" => {
            if en {
                " is "
            } else {
                "→"
            }
        },
        "parties" => {
            if en {
                "Parties"
            } else {
                "当事者"
            }
        },
        "thisIsMe" => {
            if en {
                "This is me"
            } else {
                "これは自分"
            }
        },
        "notMe" => {
            if en {
                "Not me"
            } else {
                "自分ではない"
            }
        },
        "you" => {
            if en {
                "you"
            } else {
                "自分"
            }
        },
        "laws" => {
            if en {
                "Laws"
            } else {
                "法令"
            }
        },
        "coverage" => {
            if en {
                "Coverage"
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
        "showAllEntries" => {
            if en {
                "Show all"
            } else {
                "すべて表示"
            }
        },
        "refersTo" => {
            if en {
                "Refers to"
            } else {
                "この概念が参照する概念"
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
        "notApplicable" => {
            if en {
                "N/A under the encoded rules"
            } else {
                "符号化済みの規則では対象外"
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
        "sumLeft" => {
            if en {
                "the former"
            } else {
                "前者"
            }
        },
        "sumRight" => {
            if en {
                "the latter"
            } else {
                "後者"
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
        "filledBy" => {
            if en {
                "filled in by"
            } else {
                "委任先"
            }
        },
        "glossary" => {
            if en {
                "Glossary"
            } else {
                "用語集"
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
        "appliedByHeading" => {
            if en {
                "Applied by"
            } else {
                "この規定を準用する規定"
            }
        },
        "readBy" => {
            if en {
                "read by"
            } else {
                "解釈"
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
        "notInCorpus" => {
            if en {
                "not in the corpus yet"
            } else {
                "未収録"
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
        Value::Table { rows } => format!(
            "{{{}}}",
            rows.iter().map(|r| format!("{:?}: {}", r.args, value_text(&r.value))).collect::<Vec<_>>().join(", ")
        ),
    };
}

fn with_param(href: String, key: &str, value: &str) -> String {
    let sep = if href.contains('?') {
        '&'
    } else {
        '?'
    };
    return format!("{href}{sep}{key}={}", js_sys::encode_uri_component(value));
}
