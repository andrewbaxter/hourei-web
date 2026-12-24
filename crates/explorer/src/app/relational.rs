use {
    horei_api::{
        AppArg,
        FactQuestion,
        InputPath,
        PathSeg,
        RelParam,
        TableRow,
    },
    super::*,
};

thread_local!{
    pub(super) static ENTITIES: RefCell<Option<Rc<Entities>>> = const {
        RefCell::new(None)
    };
}

const PROFILE: &str = "horei-profile-facts";
const REF: &str = horei_eval::REF;

fn answered(inputs: &BTreeMap<String, Value>) -> Vec<(InputPath, String, String, Vec<AppArg>, Value)> {
    let mut out = Vec::new();
    let mut todo: Vec<(InputPath, String, &Value)> =
        inputs.iter().map(|(k, v)| (InputPath::root(k), String::new(), v)).collect();
    todo.reverse();
    while let Some((path, owner, v)) = todo.pop() {
        match v {
            Value::Record { ty, fields } => {
                for (f, x) in fields.iter().rev() {
                    todo.push((path.child(PathSeg::Field(f.clone())), ty.clone(), x));
                }
            },
            Value::Table { rows } => {
                let field = match path.0.last() {
                    Some(PathSeg::Field(f)) => f.clone(),
                    _ => continue,
                };
                for r in rows {
                    if !matches!(r.value, Value::Unknown) {
                        out.push(
                            (
                                path.child(PathSeg::App(r.args.clone())),
                                owner.clone(),
                                field.clone(),
                                r.args.clone(),
                                r.value.clone(),
                            ),
                        );
                    }
                }
            },
            _ => { },
        }
    }
    return out;
}

pub(super) struct Entities {
    pub(super) changed: RefCell<Option<Rc<dyn Fn()>>>,
    pub(super) kinds: RefCell<BTreeMap<u64, String>>,
    labels: RefCell<BTreeMap<u64, String>>,
    pub(super) named: RefCell<BTreeMap<u64, (String, String)>>,
    pub(super) parties: RefCell<BTreeSet<String>>,
}

impl Entities {
    fn arg_label(&self, a: &AppArg) -> String {
        return match a {
            AppArg::Ref(id) => self.label(*id),
            AppArg::Value(json) => serde_json::from_str::<Value>(json)
                .map(|v| value_text(&v))
                .unwrap_or_else(|_| json.clone()),
        };
    }

    pub(super) fn label(&self, id: u64) -> String {
        if let Some((label, _)) = self.named.borrow().get(&id) {
            return label.clone();
        }
        return self.labels.borrow().get(&id).cloned().unwrap_or_else(|| format!("#{id}"));
    }

    pub(super) fn relabel(&self) {
        let parties = self.parties.borrow();
        let mut out = BTreeMap::new();
        let mut people = 0;
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for (id, kind) in self.kinds.borrow().iter() {
            let label = if parties.contains(kind) {
                people += 1;
                let i = people - 1;
                let base = char::from(b'A' + (i % 26) as u8);
                if i < 26 {
                    base.to_string()
                } else {
                    format!("{base}{}", i / 26)
                }
            } else {
                let n = counts.entry(kind.as_str()).or_insert(0);
                *n += 1;
                format!("{} {n}", concept::bare_name(kind))
            };
            out.insert(*id, label);
        }
        drop(parties);
        *self.labels.borrow_mut() = out;
    }
}

struct Form {
    asked: Rc<Asked>,
    d: Rc<Data>,
    ents: Rc<Entities>,
    inputs: RefCell<BTreeMap<String, Value>>,
    me_key: String,
    name: String,
    params: Vec<RelParam>,
    parties: El,
    questions: El,
    result: El,
    roots: Vec<String>,
    shown: RefCell<Vec<String>>,
}

impl Form {
    fn href(&self) -> String {
        let inputs = self.inputs.borrow();
        let mut href = form_href(&self.name);
        if !inputs.is_empty() {
            href = with_param(href, "in", &serde_json::to_string(&*inputs).unwrap_or_default());
        }
        href = with_param(href, "ent", &serde_json::to_string(&*self.ents.kinds.borrow()).unwrap_or_default());
        return href;
    }

    fn me(&self) -> Option<(String, u64)> {
        let p = js::local_get(&self.me_key)?;
        let id = self.inputs.borrow().get(&p).and_then(ref_id)?;
        return Some((p, id));
    }
}

pub(super) fn form(
    d: &Rc<Data>,
    name: &str,
    title: &str,
    params: Vec<RelParam>,
    initial: BTreeMap<String, Value>,
    kinds: BTreeMap<u64, String>,
    invariants: Vec<String>,
) -> El {
    let ents = Rc::new(Entities {
        kinds: RefCell::new(kinds),
        named: RefCell::new(BTreeMap::new()),
        parties: RefCell::new(BTreeSet::new()),
        labels: RefCell::new(BTreeMap::new()),
        changed: RefCell::new(None),
    });
    let mut inputs = initial;
    let mut id = 0u64;
    for p in &params {
        if let RelParam::Entity { name, kind, party } = p {
            ents.kinds.borrow_mut().insert(id, kind.clone());
            if *party {
                ents.parties.borrow_mut().insert(kind.clone());
            }
            inputs.insert(name.clone(), ref_value(id));
            id += 1;
        }
    }
    for kind in ents.kinds.borrow().values() {
        if d.decl(kind).is_some_and(|r| r.decl.party) {
            ents.parties.borrow_mut().insert(kind.clone());
        }
    }
    for (id, decl, kind) in d.interpret(&[name], |i| Ok::<_, String>(i.named_entities())).unwrap_or_default() {
        let label =
            d
                .decl(&decl)
                .and_then(|r| r.decl.term.as_ref().map(concept::term_name))
                .unwrap_or_else(|| concept::bare_name(&decl));
        ents.named.borrow_mut().insert(id, (label, kind));
    }
    ents.relabel();
    ENTITIES.with(|e| *e.borrow_mut() = Some(ents.clone()));
    let this = Rc::new(Form {
        d: d.clone(),
        name: name.to_string(),
        params: params.clone(),
        ents: ents.clone(),
        inputs: RefCell::new(inputs),
        asked: Rc::new(Asked::default()),
        shown: RefCell::new(Vec::new()),
        questions: stack(vec![]),
        parties: stack(vec![]),
        result: stack(vec![]),
        roots: std::iter::once(name.to_string()).chain(invariants).collect(),
        me_key: format!("horei-me:{name}"),
    });
    let refresh_slot: Redraw = Rc::new(RefCell::new(None));
    let refresh: Rc<dyn Fn()> = {
        let (this, slot) = (this.clone(), refresh_slot.clone());
        Rc::new(move || {
            let Some(refresh) = slot.borrow().clone() else {
                return;
            };
            let en = js::locale_en();
            this.ents.relabel();
            if let Some((_, me)) = this.me() {
                let mut profile: BTreeMap<String, Value> =
                    js::local_get(PROFILE).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
                for (_, owner, field, args, value) in answered(&this.inputs.borrow()) {
                    if args == [AppArg::Ref(me)] {
                        profile.insert(format!("{owner}.{field}"), value);
                    }
                }
                js::local_set(PROFILE, Some(&serde_json::to_string(&profile).unwrap_or_default()));
            }
            js::set_hash_quietly(&this.href(), false);
            let roots: Vec<&str> = this.roots.iter().map(String::as_str).collect();
            let r = this.d.interpret(&roots, |i| i.evaluate(&this.name, &this.inputs.borrow()));
            this.result.set_inner_html("");
            let ev = match r {
                Ok(ev) => ev,
                Err(e) => {
                    this.result.append_child(&leaf_pre(LeafPreArgs { text: e }).root).unwrap();
                    return;
                },
            };
            let violations: Vec<horei_eval::InvariantResult> =
                this
                    .d
                    .interpret(&roots, |i| i.check_invariants(&this.name, &this.inputs.borrow()))
                    .map(|v| v.into_iter().filter(|c| !c.holds).collect())
                    .unwrap_or_default();
            for v in &violations {
                let who: Vec<String> = v.args.iter().map(|(_, id)| this.ents.label(*id)).collect();
                let what = concept::bare_name(&v.decl);
                let msg = if en {
                    format!("The facts contradict each other: {what} does not hold for {}", who.join(", "))
                } else {
                    format!("事実が互いに矛盾しています：{}について「{what}」が成り立ちません", who.join("、"))
                };
                this.result.append_child(&note(&msg)).unwrap();
            }
            let mut roots: Vec<InputPath> = answered(&this.inputs.borrow()).into_iter().map(|a| a.0).collect();
            roots.extend(ev.next.iter().filter_map(|p| {
                let i = p.0.iter().position(|s| matches!(s, PathSeg::App(_)))?;
                return Some(InputPath(p.0[..=i].to_vec()));
            }));
            for root in roots {
                let key = root.to_string();
                if this.shown.borrow().contains(&key) {
                    continue;
                }
                this.shown.borrow_mut().push(key);
                this.asked.loading.set(true);
                let el = match this.d.interpret(&[&this.name], |i| i.question(&this.name, &root)) {
                    Err(e) => leaf_pre(LeafPreArgs { text: e }).root,
                    Ok(q) => {
                        let q: FactQuestion = q;
                        let labels: Vec<String> = q.args.iter().map(|(a, _)| this.ents.arg_label(a)).collect();
                        let subject = if q.arg_names.iter().all(Option::is_some) && labels.len() > 1 {
                            q
                                .arg_names
                                .iter()
                                .zip(&labels)
                                .map(|(n, l)| format!("{} {l}", concept::bare_name(n.as_deref().unwrap_or(""))))
                                .collect::<Vec<_>>()
                                .join(if en {
                                    ", "
                                } else {
                                    "、"
                                })
                        } else {
                            labels.join(if en {
                                " and "
                            } else {
                                "・"
                            })
                        };
                        let field = q.field.clone();
                        let initial = get_fact(&this.inputs.borrow(), &root).cloned();
                        let set: Setter = {
                            let (this, root, records, refresh) =
                                (this.clone(), root.clone(), q.records.clone(), refresh.clone());
                            Rc::new(move |v| {
                                set_fact(&mut this.inputs.borrow_mut(), &root, &records, v);
                                if !this.asked.loading.get() {
                                    refresh();
                                }
                            })
                        };
                        let bare = concept::bare_name(&field.name);
                        let label = if en {
                            format!("{bare} of {subject}")
                        } else {
                            format!("{subject}の{bare}")
                        };
                        render_field(&this.d, &this.asked, &field, &Scope {
                            names: vec![label],
                            party: Some(subject.clone()),
                            subject: Some(subject),
                        }, &root.to_string(), initial.as_ref(), set)
                    },
                };
                this.asked.loading.set(false);
                this.questions.append_child(&el).unwrap();
            }
            let next: Vec<String> = ev.next.iter().map(ToString::to_string).collect();
            let kept: Vec<String> =
                answered(&this.inputs.borrow())
                    .into_iter()
                    .map(|a| a.0.to_string())
                    .chain(this.asked.touched.borrow().iter().cloned())
                    .collect();
            let needed_class = class_needed(ClassNeededArgs {}).value;
            if let Ok(list) = this.questions.query_selector_all("[data-path]") {
                for i in 0 .. list.length() {
                    if let Some(el) = list.get(i).and_then(|n| n.dyn_into::<El>().ok()) {
                        let p = el.get_attribute("data-path").unwrap_or_default();
                        js::set_class(&el, &needed_class, next.contains(&p));
                        let shown = next.iter().chain(kept.iter()).any(|q| {
                            return q
                                .strip_prefix(p.as_str())
                                .map(|rest| rest.is_empty() || rest.starts_with(['.', '[', '?', '(']))
                                .unwrap_or(false);
                        });
                        js::set_hidden(&el, !shown);
                    }
                }
            }
            this.parties.set_inner_html("");
            let me = this.me();
            let inputs = this.inputs.borrow().clone();
            let mut rows = Vec::new();
            let mut placed = BTreeSet::new();
            for p in &this.params {
                let RelParam::Entity { name, party, .. } = p else {
                    continue;
                };
                let Some(id) = inputs.get(name).and_then(ref_id) else {
                    continue;
                };
                placed.insert(id);
                let mut row = vec![text(&format!("{} — {}", this.ents.label(id), concept::bare_name(name)))];
                if *party {
                    let mine = me.as_ref().is_some_and(|(p, _)| p == name);
                    if mine {
                        row.push(text(" "));
                        row.push(note_inline(&t("you")));
                    }
                    let button = input_button(InputButtonArgs {
                        text: t(if mine {
                            "notMe"
                        } else {
                            "thisIsMe"
                        }),
                        primary: false,
                    }).root;
                    let (this, pname) = (this.clone(), name.clone());
                    js::on(&button, "click", move |_| {
                        if mine {
                            js::local_set(&this.me_key, None);
                        } else {
                            js::local_set(&this.me_key, Some(&pname));
                            let situation = this.params.iter().find_map(|p| match p {
                                RelParam::Situation { name, ty } => Some((name.clone(), ty.clone())),
                                _ => None,
                            });
                            let kind = this.ents.kinds.borrow().get(&id).cloned();
                            if let (Some((root, ty)), Some(kind)) = (situation, kind) {
                                let profile: BTreeMap<String, Value> =
                                    js::local_get(PROFILE)
                                        .and_then(|s| serde_json::from_str(&s).ok())
                                        .unwrap_or_default();
                                let facts =
                                    this
                                        .d
                                        .interpret(&[&this.name], |i| Ok::<_, String>(i.situation_facts(&ty)))
                                        .unwrap_or_default();
                                let mut inputs = this.inputs.borrow_mut();
                                for horei_eval::SituationFact { path, fact, kinds } in facts {
                                    if kinds != [kind.clone()] {
                                        continue;
                                    }
                                    let Some(v) = profile.get(&format!("{}.{}", fact.owner, fact.field)) else {
                                        continue;
                                    };
                                    let mut segs = vec![PathSeg::Field(root.clone())];
                                    segs.extend(path.iter().map(|(f, _)| PathSeg::Field(f.clone())));
                                    segs.push(PathSeg::App(vec![AppArg::Ref(id)]));
                                    let p = InputPath(segs);
                                    if get_fact(&inputs, &p).is_none() {
                                        let records: Vec<String> =
                                            path.iter().map(|(_, owner)| owner.clone()).collect();
                                        set_fact(&mut inputs, &p, &records, Some(v.clone()));
                                    }
                                }
                            }
                        }
                        js::set_hash_quietly(&this.href(), false);
                        wasm_bindgen_futures::spawn_local(route());
                    });
                    row.push(text(" "));
                    row.push(button);
                }
                rows.push(par(row));
            }
            let mut origin: BTreeMap<u64, String> = BTreeMap::new();
            for (_, _, field, args, value) in answered(&inputs) {
                let mut found = Vec::new();
                refs_in(&value, &mut found);
                let of = args.iter().map(|a| this.ents.arg_label(a)).collect::<Vec<_>>().join("・");
                for r in found {
                    origin.entry(r).or_insert_with(|| if en {
                        format!("{} of {of}", concept::bare_name(&field))
                    } else {
                        format!("{of}の{}", concept::bare_name(&field))
                    });
                }
            }
            for id in this.ents.kinds.borrow().keys() {
                if placed.contains(id) {
                    continue;
                }
                let desc = origin.get(id).cloned().unwrap_or_default();
                rows.push(par(vec![text(&format!("{} — {desc}", this.ents.label(*id)))]));
            }
            if !rows.is_empty() {
                this.parties.append_child(&section(&t("parties"), stack(rows))).unwrap();
            }
            let state_s = match &ev.value {
                Value::Bool(true) => "true",
                Value::Bool(false) => "false",
                Value::Unknown => "unknown",
                Value::None => "na",
                _ => "value",
            };
            let duty = match &ev.value {
                Value::Some(inner) => match &**inner {
                    Value::Record { ty, fields } if ty == "Horei.Duty" => Some(fields),
                    _ => None,
                },
                _ => None,
            };
            let title = match (duty, &ev.value) {
                (Some(fields), _) => {
                    let get = |k: &str| fields.get(k).cloned().unwrap_or(Value::Unknown);
                    let (obligor, owed, deadline) =
                        (
                            party_text(&get("obligor"), &this.ents, en),
                            party_text(&get("owedTo"), &this.ents, en),
                            value_text(&get("deadline")),
                        );
                    if en {
                        format!("{}: a duty arises — {obligor} owes it to {owed} ({deadline})", t("result"))
                    } else {
                        format!("{}: 義務が生じる — {obligor}が{owed}に対して負う（{deadline}）", t("result"))
                    }
                },
                (None, Value::Unknown) => t("completeAll"),
                (None, Value::Bool(true)) => format!("{}: {}", t("result"), t("true")),
                (None, Value::Bool(false)) => format!("{}: {}", t("result"), t("false")),
                (None, Value::None) => format!("{}: {}", t("result"), t("notApplicable")),
                (None, value) => format!("{}: {}", t("result"), value_text(value)),
            };
            if violations.is_empty() {
                this.result.append_child(&leaf_result_box(LeafResultBoxArgs {
                    state: state_s.into(),
                    title: title,
                }).root).unwrap();
            }
        })
    };
    *refresh_slot.borrow_mut() = Some(refresh.clone());
    *ents.changed.borrow_mut() = Some(refresh.clone());
    let values = stack(vec![]);
    for p in &params {
        let RelParam::Value { field } = p else {
            continue;
        };
        let (this2, refresh2, pname) = (this.clone(), refresh.clone(), field.name.clone());
        let set: Setter = Rc::new(move |v| {
            match v {
                Some(v) => this2.inputs.borrow_mut().insert(pname.clone(), v),
                None => this2.inputs.borrow_mut().remove(&pname),
            };
            if !this2.asked.loading.get() {
                refresh2();
            }
        });
        let initial = this.inputs.borrow().get(&field.name).cloned();
        this.asked.loading.set(true);
        values.append_child(&render_field(d, &this.asked, field, &Scope {
            names: vec![field.name.clone()],
            party: None,
            subject: None,
        }, &field.name, initial.as_ref(), set)).unwrap();
        this.asked.loading.set(false);
    }
    refresh();
    return stack(vec![page_title(PageTitleArgs {
        title: if js::locale_en() {
            format!("Evaluate {title}")
        } else {
            format!("{title}の判定")
        },
        subtitle: None,
    }).root, this.parties.clone(), values, this.questions.clone(), this.result.clone()]);
}

fn get_fact<'v>(inputs: &'v BTreeMap<String, Value>, path: &InputPath) -> Option<&'v Value> {
    let Some(PathSeg::Field(root)) = path.0.first() else {
        return None;
    };
    let mut v = inputs.get(root)?;
    for seg in &path.0[1..] {
        v = match (seg, v) {
            (PathSeg::Field(f), Value::Record { fields, .. }) => fields.get(f)?,
            (PathSeg::App(ids), Value::Table { rows }) => &rows.iter().find(|r| &r.args == ids)?.value,
            _ => return None,
        };
    }
    return Some(v);
}

fn party_text(v: &Value, ents: &Entities, en: bool) -> String {
    if matches!(v, Value::Unknown) {
        return t("unknownTotal");
    }
    let Value::Ctor { name, args, .. } = v else {
        return value_text(v);
    };
    return match (name.as_str(), args.first().and_then(ref_id)) {
        ("person" | "organ", Some(id)) => ents.label(id),
        ("person" | "organ", None) => t("unknownTotal"),
        _ => if en {
            "no one in particular".into()
        } else {
            "特定の者なし".into()
        },
    };
}

pub(super) fn ref_id(v: &Value) -> Option<u64> {
    let Value::Record { ty, fields } = v else {
        return None;
    };
    if ty != REF {
        return None;
    }
    let Some(Value::Nat(n)) = fields.get("id") else {
        return None;
    };
    return n.to_string().parse().ok();
}

pub(super) fn ref_value(id: u64) -> Value {
    return Value::Record {
        ty: REF.into(),
        fields: [("id".to_string(), Value::Nat(id.into()))].into(),
    };
}

fn refs_in(v: &Value, out: &mut Vec<u64>) {
    if let Some(id) = ref_id(v) {
        out.push(id);
        return;
    }
    match v {
        Value::List(xs) | Value::Ctor { args: xs, .. } => xs.iter().for_each(|x| refs_in(x, out)),
        Value::Some(x) => refs_in(x, out),
        Value::Record { fields, .. } => fields.values().for_each(|x| refs_in(x, out)),
        _ => { },
    }
}

fn set_fact(inputs: &mut BTreeMap<String, Value>, path: &InputPath, records: &[String], value: Option<Value>) {
    let segs = &path.0;
    let Some(PathSeg::Field(root)) = segs.first() else {
        return;
    };
    let Some(root_ty) = records.first() else {
        return;
    };
    let mut slot: &mut Value = inputs.entry(root.clone()).or_insert_with(|| Value::Record {
        ty: root_ty.clone(),
        fields: BTreeMap::new(),
    });
    let mut k = 0;
    for (i, seg) in segs.iter().enumerate().skip(1) {
        match seg {
            PathSeg::Field(f) => {
                let Value::Record { fields, .. } = slot else {
                    return;
                };
                k += 1;
                let table = matches!(segs.get(i + 1), Some(PathSeg::App(_)));
                let ty = records.get(k).cloned().unwrap_or_default();
                slot = fields.entry(f.clone()).or_insert_with(|| if table {
                    Value::Table { rows: vec![] }
                } else {
                    Value::Record {
                        ty: ty,
                        fields: BTreeMap::new(),
                    }
                });
            },
            PathSeg::App(ids) => {
                let Value::Table { rows } = slot else {
                    return;
                };
                rows.retain(|r| &r.args != ids);
                if let Some(v) = value {
                    rows.push(TableRow {
                        args: ids.clone(),
                        value: v,
                    });
                    rows.sort_by(|a, b| a.args.cmp(&b.args));
                }
                return;
            },
            _ => return,
        }
    }
}
