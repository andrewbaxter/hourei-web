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
    pub(super) fn concept(d: &Data, r: &horei_search::page::Ref) -> Self {
        let title = concept::ref_title(r);
        let mut text = vec![title, concept::cite_label(d, r), r.name.clone()];
        if let Some(term) = &r.term {
            text.push(term.source.clone());
            text.extend(term.translations.iter().map(|(_, s)| s.clone()));
        }
        return Entry {
            item: Item::Concept(Box::new(r.clone())),
            text: text.join("\n").to_lowercase(),
        };
    }

    pub(super) fn element(el: El, text: &str) -> Self {
        return Entry {
            item: Item::Element(el),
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
    Concept(Box<horei_search::page::Ref>),
    Element(El),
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
    let d = data();
    return stack(entries.iter().map(|e| match &e.item {
        Item::Element(el) => el.clone(),
        Item::Concept(r) => {
            let from = 'place_link: {
                if r.place.law_id.is_empty() {
                    break 'place_link text(&t("library"));
                }
                let label = concept::cite_label(&d, r);
                match r.place.path() {
                    Some(p) => concept::statement_link(&d, &label, &r.place.law_id, p),
                    None if d.has_snapshot(&r.place.law_id) => link(&label, &law_href(&r.place.law_id, None)),
                    None => inline(
                        vec![
                            link(&label, &egov_href(&r.place.law_id)),
                            text(" "),
                            note_inline(&t("notInCorpus")),
                        ],
                    ),
                }
            };
            entry(Some(link(&concept::ref_title(r), &concept_href(&r.name))), vec![(t("from"), from)])
        },
    }).collect());
}

pub(super) struct Scope {
    pub(super) entries: Vec<Entry>,
    pub(super) label: String,
}
