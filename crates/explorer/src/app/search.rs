use {
    horei_search::{
        DocKind,
        Kind,
        Root,
        query::{
            Pages,
            Search,
            Skip,
            snippet,
        },
    },
    super::*,
};

thread_local!{
    pub(super) static PAGE: RefCell<Option<Rc<PageState>>> = const {
        RefCell::new(None)
    };
    static GENERATION: Cell<u64> = const {
        Cell::new(0)
    };
    pub(super) static FOCUS: Cell<bool> = const {
        Cell::new(false)
    };
}

pub(super) const BATCH: usize = 20;

pub(super) async fn cache() -> Option<web_sys::Cache> {
    let storage = js::window().caches().ok()?;
    return wasm_bindgen_futures::JsFuture::from(storage.open(&cache_name())).await.ok()?.dyn_into().ok();
}

pub(super) fn cache_name() -> String {
    let id = CONTENT.with(|c| c.borrow().as_ref().map(|(id, _)| id.clone())).unwrap_or_default();
    return format!("horei-search-{id}");
}

pub(super) fn current() -> Option<Rc<PageState>> {
    return PAGE.with(|p| p.borrow().clone());
}

fn draw(ix: Rc<Index>, search: Rc<RefCell<Search>>, list: El, generation: u64) {
    list.set_inner_html("");
    let s = search.borrow();
    if let Some(Skip::TooShort) = s.skipped {
        list.append_child(&note(&t("searchTooShort"))).unwrap();
        return;
    }
    if s.hits.is_empty() {
        list.append_child(&note(&t("searchNone"))).unwrap();
        return;
    }
    for h in &s.hits {
        let d = &h.doc;
        let href = match d.kind {
            DocKind::Decl if !d.decl.is_empty() => concept_href(&d.decl),
            _ if d.law_id.is_empty() => page_href(""),
            _ => {
                let (_, matched, _) = snippet(&h.field, h.mark, 0, 0);
                with_param(law_href(&d.law_id, Some(d.path.as_str()).filter(|p| !p.is_empty())), "mark", &matched)
            },
        };
        let mut context = d.context.clone();
        let label = match (d.label.is_empty(), context.pop()) {
            (false, last) => {
                context.extend(last);
                d.label.clone()
            },
            (true, Some(heading)) => heading,
            (true, None) => d.tag.clone(),
        };
        let (lb, lm, la, tb, tm, ta) = if h.field == label {
            let (b, m, a) = snippet(&h.field, h.mark, usize::MAX, usize::MAX);
            (b, m, a, String::new(), String::new(), String::new())
        } else {
            let (b, m, a) = snippet(&h.field, h.mark, 30, 60);
            (label, String::new(), String::new(), b, m, a)
        };
        let el = leaf_search_hit(LeafSearchHitArgs {
            href: href,
            context: context.join(" › "),
            label_before: lb,
            label_mark: lm,
            label_after: la,
            text_before: tb,
            text_mark: tm,
            text_after: ta,
            pill: match d.kind {
                DocKind::Law => Some(t("searchLaw")),
                DocKind::Decl => Some(t("searchDecl")),
                DocKind::Element => None,
            },
        }).root;
        list.append_child(&el).unwrap();
    }
    if !s.exhausted {
        let more = input_button(InputButtonArgs {
            text: t("searchMore"),
            primary: false,
        }).root;
        let (ix, search, l) = (ix.clone(), search.clone(), list.clone());
        js::on(&more, "click", move |_| {
            search.borrow_mut().want += BATCH;
            let (ix, search, list) = (ix.clone(), search.clone(), l.clone());
            wasm_bindgen_futures::spawn_local(async move {
                match run(&ix, &search, || stale(generation)).await {
                    Ok(true) => draw(ix, search, list, generation),
                    Ok(false) => { },
                    Err(e) => {
                        list.append_child(&note(&js::error_text(&e))).unwrap();
                    },
                }
            });
        });
        list.append_child(&par(vec![more])).unwrap();
    }
}

pub(super) fn end() {
    let Some(state) = current() else {
        return
    };
    GENERATION.with(|g| g.set(g.get() + 1));
    if state.pushed.get() {
        FOCUS.with(|f| f.set(true));
        let _ = js::window().history().and_then(|h| h.back());
        return;
    }
    js::set_hash_quietly(&hash_of(&state.path, ""), false);
    if let Some(i) = state.input.dyn_ref::<web_sys::HtmlInputElement>() {
        i.set_value("");
    }
    state.slot.set_inner_html("");
    state.slot.append_child(&state.page).unwrap();
    js::focus_end(&state.input);
}

pub(super) fn hash_of(path: &str, q: &str) -> String {
    let base = QUERY.with(|q| q.borrow().clone());
    if q.is_empty() {
        return format!("#/{path}{base}");
    }
    let q = js_sys::encode_uri_component(q);
    return if base.is_empty() {
        format!("#/{path}?q={q}")
    } else {
        format!("#/{path}{base}&q={q}")
    };
}

pub(super) struct Index {
    cache: Option<web_sys::Cache>,
    docs_url: String,
    pages: RefCell<Pages>,
    postings_url: String,
    pub(super) root: Root,
}

pub(super) struct PageState {
    pub(super) input: El,
    pub(super) page: El,
    pub(super) path: String,
    pub(super) pushed: Cell<bool>,
    pub(super) slot: El,
}

pub(super) fn param(query: &str, key: &str) -> Option<String> {
    return query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        return (k == key).then(|| {
            return js_sys::decode_uri_component(&v.replace('+', " ")).map(String::from).unwrap_or_default();
        });
    });
}

pub(super) async fn run(ix: &Index, search: &RefCell<Search>, stale: impl Fn() -> bool) -> Result<bool, JsValue> {
    loop {
        let need = search.borrow_mut().step(&ix.root, &ix.pages.borrow());
        let Some(need) = need else {
            return Ok(true)
        };
        let postings = need.postings.iter().map(|&p| {
            let (a, b) = ix.root.postings_range(p);
            return js::fetch_range(&ix.postings_url, a, b, ix.cache.as_ref());
        });
        let docs = need.docs.iter().map(|&p| {
            let (a, b) = ix.root.docs_range(p);
            return js::fetch_range(&ix.docs_url, a, b, ix.cache.as_ref());
        });
        let (postings, docs) =
            futures_util::future::join(
                futures_util::future::join_all(postings),
                futures_util::future::join_all(docs),
            ).await;
        if stale() {
            return Ok(false);
        }
        let mut pages = ix.pages.borrow_mut();
        for (p, bytes) in need.postings.iter().zip(postings) {
            pages.add_postings(*p, &bytes?).map_err(|e| JsValue::from_str(&e))?;
        }
        for (p, bytes) in need.docs.iter().zip(docs) {
            pages.add_docs(*p, &bytes?).map_err(|e| JsValue::from_str(&e))?;
        }
    }
}

pub(super) async fn show(q: String) {
    let generation = GENERATION.with(|g| {
        g.set(g.get() + 1);
        return g.get();
    });
    let Some(state) = current() else {
        return
    };
    if let Some(scope) = list::CURRENT.with(|c| c.borrow().clone()) {
        let lower = q.to_lowercase();
        let words: Vec<&str> = lower.split_whitespace().collect();
        let matching: Vec<usize> =
            (0 .. scope.entries.len())
                .filter(|&i| words.iter().all(|w| scope.entries[i].text.contains(w)))
                .collect();
        let body = if matching.is_empty() {
            note(&t("searchNone"))
        } else {
            list::growing(scope.clone(), Rc::new(matching))
        };
        state.slot.set_inner_html("");
        state.slot.append_child(&stack(vec![within(&scope.label, q.trim()), body])).unwrap();
        return;
    }
    let d = data();
    let fail = |state: &PageState, e: String| {
        state.slot.set_inner_html("");
        state.slot.append_child(&note(&e)).unwrap();
    };
    let existing = d.search.borrow().clone();
    let ix: Result<Rc<Index>, JsValue> = match existing {
        Some(ix) => Ok(ix),
        None => async {
            let text = js::fetch_text(&content_url(&format!("{}{}", d.dir, horei_search::ROOT))).await?;
            let root = Root::from_json(&text).map_err(|e| JsValue::from_str(&e))?;
            let ix = Rc::new(Index {
                root: root,
                pages: RefCell::new(Pages::default()),
                postings_url: content_url(&format!("{}{}", d.dir, horei_search::POSTINGS)),
                docs_url: content_url(&format!("{}{}", d.dir, horei_search::DOCS)),
                cache: cache().await,
            });
            *d.search.borrow_mut() = Some(ix.clone());
            return Ok(ix);
        }.await,
    };
    let ix = match ix {
        Ok(ix) => ix,
        Err(e) => {
            if !stale(generation) {
                fail(&state, format!("{} ({})", t("searchUnavailable"), js::error_text(&e)));
            }
            return;
        },
    };
    let scope: Result<((u32, u32), Option<String>), String> = async {
        let all = ((0, ix.root.count), None);
        let path = &state.path;
        let parts: Vec<String> = path.split('/').map(|p| {
            return js_sys::decode_uri_component(p).map(String::from).unwrap_or_default();
        }).collect();
        if parts.first().map(String::as_str) != Some("law") || parts.len() < 2 {
            return Ok(all);
        }
        let law_id = &parts[1];
        let Some(span) = ix.root.law(law_id) else {
            return Ok(all);
        };
        let Some(article) = parts.get(2) else {
            return Ok(((span.first, span.end), Some(span.title.clone())));
        };
        let page = d.article(law_id, article).await.map_err(|e| js::error_text(&e))?;
        let label = page.crumbs.last().map(|s| s.label.clone()).unwrap_or_else(|| article.clone());
        return Ok((page.search, Some(format!("{} › {label}", span.title))));
    }.await;
    let (range, within) = match scope {
        Ok(s) => s,
        Err(e) => {
            if !stale(generation) {
                fail(&state, e);
            }
            return;
        },
    };
    let names = Rc::new(RefCell::new(Search::new(&ix.root, Kind::Names, &q, range, BATCH)));
    let in_text = Rc::new(RefCell::new(Search::new(&ix.root, Kind::Text, &q, range, BATCH)));
    for s in [&names, &in_text] {
        match run(&ix, s, || stale(generation)).await {
            Ok(true) => { },
            Ok(false) => return,
            Err(e) => {
                if !stale(generation) {
                    fail(&state, js::error_text(&e));
                }
                return;
            },
        }
    }
    if stale(generation) {
        return;
    }
    let mut parts = Vec::new();
    if let Some(w) = within {
        parts.push(self::within(&w, &q));
    }
    for (title, s) in [(t("searchNames"), names), (t("searchText"), in_text)] {
        let list = stack(vec![]);
        draw(ix.clone(), s, list.clone(), generation);
        parts.push(section(&title, list));
    }
    state.slot.set_inner_html("");
    state.slot.append_child(&stack(parts)).unwrap();
}

fn stale(generation: u64) -> bool {
    return GENERATION.with(|g| g.get()) != generation;
}

fn within(label: &str, q: &str) -> El {
    return par(vec![text(&format!("{}: {label} · ", t("searchIn"))), link(&t("searchAll"), &hash_of("", q))]);
}
