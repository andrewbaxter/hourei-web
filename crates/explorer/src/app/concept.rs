use {
    horei_api::DefinitionRole,
    horei_search::page::{
        Card,
        Place,
        Ref,
        Step,
        Typed,
    },
    super::*,
};

pub(super) fn by_article(d: &Data, heading: &str, refs: &[Ref]) -> El {
    let mut groups: BTreeMap<Vec<String>, Vec<&Ref>> = BTreeMap::new();
    for r in refs {
        let key =
            std::iter::once(r.place.law_id.clone())
                .chain(r.place.article().1.iter().map(|s| s.label.clone()).filter(|l| !l.is_empty()))
                .collect();
        groups.entry(key).or_default().push(r);
    }
    let mut groups: Vec<Vec<&Ref>> = groups.into_values().collect();
    groups.sort_by_key(|g| (g[0].place.law_id.clone(), g.iter().map(|r| r.place.article().0).min()));
    let open = refs.len() <= 20;
    let body = groups.into_iter().map(|refs| {
        let place = &refs[0].place;
        let label = if place.law_id.is_empty() {
            t("library")
        } else {
            std::iter::once(law_title(d, &place.law_id))
                .chain(place.article().1.iter().map(|s| s.label.clone()).filter(|l| !l.is_empty()))
                .collect::<Vec<_>>()
                .join(" › ")
        };
        return cont_details(ContDetailsArgs {
            summary: format!("{label} ({})", refs.len()),
            body: edge_list(d, refs.into_iter().map(|r| (r, None)).collect()),
            open: open,
        }).root;
    }).collect();
    return section(&format!("{heading} ({})", refs.len()), stack(body));
}

pub(super) fn cite_label(d: &Data, r: &Ref) -> String {
    if r.place.law_id.is_empty() {
        return short(&r.name).to_string();
    }
    return match r.place.path() {
        Some(p) => format!("{} {p}", law_title(d, &r.place.law_id)),
        None => law_title(d, &r.place.law_id),
    };
}

fn edge_list(d: &Data, items: Vec<(&Ref, Option<String>)>) -> El {
    return cont_link_list(ContLinkListArgs {
        hrefs: items.iter().map(|(r, _)| concept_href(&r.name)).collect(),
        texts: items.iter().map(|(r, _)| ref_title(r)).collect(),
        notes: items.iter().map(|(r, _)| cite_label(d, r)).collect(),
        pill_texts: items.iter().map(|(_, p)| p.clone().unwrap_or_default()).collect(),
        pill_hrefs: items.iter().map(|_| String::new()).collect(),
    }).root;
}

pub(super) fn law_title(d: &Data, law_id: &str) -> String {
    return d
        .registered
        .iter()
        .find(|i| i.law_id == law_id)
        .map(|i| i.title.clone())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| law_id.to_string());
}

pub(super) fn place_crumbs(d: &Data, place: &Place) -> Vec<El> {
    if place.law_id.is_empty() {
        return vec![text(&t("library"))];
    }
    return steps_crumbs(d, &place.law_id, &place.steps);
}

pub(super) fn ref_title(r: &Ref) -> String {
    let Some(term) = &r.term else {
        return short(&r.name).to_string();
    };
    if js::locale_en() {
        if let Some((_, s)) = term.translations.iter().find(|(l, _)| l == "en") {
            return s.clone();
        }
    }
    return term.source.clone();
}

pub(super) fn steps_crumbs(d: &Data, law_id: &str, steps: &[Step]) -> Vec<El> {
    let mut out = vec![link(&law_title(d, law_id), &law_href(law_id, None))];
    for s in steps.iter().filter(|s| !s.label.is_empty()) {
        out.push(link(&s.label, &law_href(law_id, s.path.as_deref())));
    }
    return out;
}

pub(super) async fn view_concept(d: &Rc<Data>, name: &str, crumbs: &mut Vec<El>) -> El {
    let (card, ensured) = futures_util::future::join(d.card(name), d.ensure(&[name], false)).await;
    let failed = |crumbs: &mut Vec<El>, e: String| {
        crumbs.push(text(short(name)));
        return note(&e);
    };
    if let Err(e) = ensured {
        return failed(crumbs, js::error_text(&e));
    }
    let record = match d.record(name) {
        Ok(Some(r)) => r,
        Ok(None) => return failed(crumbs, format!("{}: {name}", t("notFound"))),
        Err(e) => return failed(crumbs, e),
    };
    let card: Card = match card {
        Ok(Some(c)) => c,
        Ok(None) => return failed(crumbs, format!("{}: {name}", t("notFound"))),
        Err(e) => return failed(crumbs, js::error_text(&e)),
    };
    let decl = &record.decl;
    let this = Ref {
        name: name.to_string(),
        place: card.place.clone(),
        term: decl.term.clone(),
    };
    crumbs.extend(place_crumbs(d, &card.place));
    crumbs.push(link(&ref_title(&this), &concept_href(name)));
    let mut pills = vec![code(name), text(" ")];
    let kind = match (&decl.ir, &decl.ir_error) {
        (Some(Decl::Function { .. }), _) => "function".to_string(),
        (Some(Decl::Structure { .. }), _) => "structure".to_string(),
        (Some(Decl::Enum { .. }), _) => "enum".to_string(),
        _ => decl.kind.clone(),
    };
    pills.push(note_inline(&kind));
    if let Some(p) = &decl.provision {
        let reading =
            matches!(p.instrument.kind, horei_api::SourceKind::AdminGuidance | horei_api::SourceKind::CaseLaw);
        pills.push(leaf_pill(LeafPillArgs {
            text: kind_label(
                &serde_json::to_value(p.instrument.kind)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_default(),
            ),
            title: reading.then(|| t("readingNotLaw")),
        }).root);
    }
    let mut out = vec![page_title(PageTitleArgs {
        title: ref_title(&this),
        subtitle: Some(inline(pills)),
    }).root];
    if d.amended.contains(name) || d.added.contains(name) {
        out.push(note(&format!("{} — {}", if d.added.contains(name) {
            t("added")
        } else {
            t("amended")
        }, t("amendedNote"))));
    }
    if let Some(term) = &decl.term {
        out.push(term_card(name, term, None, card.defined_by.is_empty()));
    }
    if let Some(doc) = &decl.doc {
        out.push(par(vec![text(doc)]));
    }
    if matches!(decl.ir, Some(Decl::Function { .. })) {
        out.push(par(vec![leaf_action_link(LeafActionLinkArgs {
            text: t("openForm"),
            href: form_href(name),
        }).root]));
    }
    if !card.quotes.is_empty() {
        let quotes = card.quotes.iter().map(|q| {
            let label = format!("{} {}", law_title(d, &q.law_id), q.path);
            let cite = if d.has_snapshot(&q.law_id) {
                link(&label, &law_href(&q.law_id, Some(&q.path)))
            } else {
                inline(vec![link(&label, &egov_href(&q.law_id)), text(" "), note_inline(&t("notInCorpus"))])
            };
            return leaf_quote(LeafQuoteArgs {
                cite: cite,
                text: q.text.clone(),
                note: q.via.as_ref().map(|v| inline(vec![text(&format!("{} ", t("via"))), link_code(v)])),
            }).root;
        }).collect();
        out.push(section(&t("definedBy"), stack(quotes)));
    }

    fn typed(items: &[Typed], role: Option<DefinitionRole>) -> Vec<(&Ref, Option<String>)> {
        return items
            .iter()
            .filter(|x| role.is_none_or(|r| x.role == r))
            .map(|x| (&x.r, x.part.then(|| t("inPart"))))
            .collect();
    }

    for (role, key) in [(DefinitionRole::FillIn, "filledInBy"), (DefinitionRole::Reading, "readingBy")] {
        let items = typed(&card.defined_by, Some(role));
        if !items.is_empty() {
            out.push(section(&t(key), edge_list(d, items)));
        }
    }
    if card.defined_by.is_empty() && decl.term.as_ref().is_some_and(|x| x.status == TermStatus::Delegated) {
        out.push(section(&t("filledInBy"), note(&t("openInputNote"))));
    }
    if !card.defines.is_empty() {
        out.push(section(&t("definesHeading"), edge_list(d, typed(&card.defines, None))));
    }
    if let Some(a) = &decl.applies {
        let label = format!("{} {}", law_title(d, &a.law_id), a.path);
        let mut value = vec![if d.has_snapshot(&a.law_id) {
            link(&label, &law_href(&a.law_id, Some(&a.path)))
        } else {
            link(&label, &egov_href(&a.law_id))
        }];
        for (from, to) in &a.readings {
            value.push(text(&format!("　「{from}」→「{to}」")));
        }
        out.push(section(&t("applies"), inline(value)));
    }
    if !card.uses.is_empty() {
        out.push(section(&t("deps"), edge_list(d, card.uses.iter().map(|r| (r, None)).collect())));
    }
    if !card.used_by.is_empty() {
        out.push(by_article(d, &t("usedBy"), &card.used_by));
    }
    if !record.vectors.is_empty() {
        let ready = d.ensure_rule(name).await.is_ok();
        let rows = record.vectors.iter().map(|v| {
            let first = v.source.lines().next().unwrap_or("").to_string();
            let mut line = vec![code(&first)];
            if let Some(inputs) =
                ready.then(|| d.interpret(&[name], |i| i.inputs_of(name, &v.args)).ok()).flatten() {
                line.push(text(" "));
                line.push(leaf_pill_link(LeafPillLinkArgs {
                    text: t("openForm"),
                    href: form_href_with(name, &inputs),
                }).root);
            }
            return par(line);
        }).collect();
        out.push(section(&t("examples"), stack(rows)));
    }
    if let Some(e) = &decl.ir_error {
        out.push(par(vec![text(&format!("{}: ", t("noIr"))), code(e)]));
    }
    let src = decl.source.clone().unwrap_or_else(|| decl.type_.clone());
    out.push(
        section(&t("source"), leaf_code_block(LeafCodeBlockArgs { children: link_lean(&record, &src) }).root),
    );
    out.push(note(&format!("{}{}", decl.module, decl.range.map(|(a, _)| format!(":{a}")).unwrap_or_default())));
    return stack(out);
}
