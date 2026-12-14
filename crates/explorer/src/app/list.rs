use super::*;

thread_local!{
    pub(super) static CURRENT: RefCell<Option<Rc<Scope>>> = const {
        RefCell::new(None)
    };
}

pub(super) const PREVIEW: usize = 10;

fn counted(heading: &str, n: usize) -> String {
    if n > 1 {
        return format!("{heading} ({n})");
    }
    return heading.to_string();
}

pub(super) struct Entry {
    item: Item,
    pub(super) text: String,
}

impl Entry {
    pub(super) fn concept(d: &Data, r: &horei_search::page::Ref, pill: Option<String>) -> Self {
        let title = concept::ref_title(r);
        let place = concept::cite_label(d, r);
        let mut text = vec![title.clone(), place.clone(), r.name.clone()];
        if let Some(term) = &r.term {
            text.push(term.source.clone());
            text.extend(term.translations.iter().map(|(_, s)| s.clone()));
        }
        text.extend(pill.clone());
        return Entry {
            item: Item::Concept {
                href: concept_href(&r.name),
                title: title,
                place: place,
                pill: pill,
            },
            text: text.join("\n").to_lowercase(),
        };
    }

    pub(super) fn quote(el: El, text: &str) -> Self {
        return Entry {
            item: Item::Quote(el),
            text: text.to_lowercase(),
        };
    }
}

pub(super) fn growing(scope: Rc<Scope>, shown: Rc<Vec<usize>>) -> El {
    let out = stack(vec![]);
    let count = Rc::new(Cell::new(0usize));
    let draw: Redraw = Rc::new(RefCell::new(None));
    let weak = Rc::downgrade(&draw);
    let f: Rc<dyn Fn()> = {
        let (out, count) = (out.clone(), count.clone());
        Rc::new(move || {
            let n = (count.get() + search::BATCH).min(shown.len());
            count.set(n);
            out.set_inner_html("");
            let entries: Vec<&Entry> = shown[..n].iter().map(|&i| &scope.entries[i]).collect();
            out.append_child(&render(&entries)).unwrap();
            if n < shown.len() {
                let more = input_button(InputButtonArgs {
                    text: t("searchMore"),
                    primary: false,
                }).root;
                if let Some(draw) = weak.upgrade() {
                    js::on(&more, "click", move |_| {
                        let f = draw.borrow().clone();
                        if let Some(f) = f {
                            f();
                        }
                    });
                }
                out.append_child(&par(vec![more])).unwrap();
            }
        })
    };
    *draw.borrow_mut() = Some(f.clone());
    f();
    return out;
}

enum Item {
    Concept {
        href: String,
        title: String,
        place: String,
        pill: Option<String>,
    },
    Quote(El),
}

pub(super) fn page(heading: &str, label: String, entries: Vec<Entry>) -> El {
    let n = entries.len();
    let scope = Rc::new(Scope {
        label: label,
        entries: entries,
    });
    CURRENT.with(|c| *c.borrow_mut() = Some(scope.clone()));
    let all = (0 .. n).collect();
    return stack(vec![page_title(PageTitleArgs {
        title: counted(heading, n),
        subtitle: None,
    }).root, growing(scope, Rc::new(all))]);
}

pub(super) fn preview(heading: &str, entries: &[Entry], all_href: &str) -> Option<El> {
    if entries.is_empty() {
        return None;
    }
    let shown: Vec<&Entry> = entries.iter().take(PREVIEW).collect();
    let mut body = vec![render(&shown)];
    if entries.len() > PREVIEW {
        body.push(par(vec![link(&format!("{} ({})", t("showAllEntries"), entries.len()), all_href)]));
    }
    return Some(section(&counted(heading, entries.len()), stack(body)));
}

fn render(entries: &[&Entry]) -> El {
    let mut out = Vec::new();
    let mut run: Vec<(&str, &str, &str, Option<&str>)> = Vec::new();
    let flush = |run: &mut Vec<(&str, &str, &str, Option<&str>)>, out: &mut Vec<El>| {
        if run.is_empty() {
            return;
        }
        out.push(cont_link_list(ContLinkListArgs {
            hrefs: run.iter().map(|x| x.0.to_string()).collect(),
            texts: run.iter().map(|x| x.1.to_string()).collect(),
            notes: run.iter().map(|x| x.2.to_string()).collect(),
            pill_texts: run.iter().map(|x| x.3.unwrap_or_default().to_string()).collect(),
            pill_hrefs: run.iter().map(|_| String::new()).collect(),
        }).root);
        run.clear();
    };
    for e in entries {
        match &e.item {
            Item::Quote(el) => {
                flush(&mut run, &mut out);
                out.push(el.clone());
            },
            Item::Concept { href, title, place, pill } => run.push((href, title, place, pill.as_deref())),
        }
    }
    flush(&mut run, &mut out);
    return stack(out);
}

pub(super) struct Scope {
    pub(super) entries: Vec<Entry>,
    pub(super) label: String,
}
