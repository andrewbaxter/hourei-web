use {
    horei_api::DefinitionRole,
    horei_search::page::{
        Card,
        Place,
        Ref,
        Step,
    },
    super::*,
};

pub(super) fn cite_label(d: &Data, r: &Ref) -> String {
    if r.place.law_id.is_empty() {
        return short(&r.name).to_string();
    }
    return match r.place.path() {
        Some(p) => format!("{} {p}", law_title(d, &r.place.law_id)),
        None => law_title(d, &r.place.law_id),
    };
}

pub(super) fn defined_entries(d: &Data, card: &Card, decl: &horei_api::DeclExport) -> Vec<list::Entry> {
    let mut out = Vec::new();
    for q in &card.quotes {
        let label = format!("{} {}", law_title(d, &q.law_id), q.path);
        out.push(list::Entry::quote(leaf_quote(LeafQuoteArgs {
            cite: statement_link(d, &label, &q.law_id, &q.path),
            text: q.text.clone(),
            note: None,
        }).root, &format!("{label}\n{}", q.text.as_deref().unwrap_or(""))));
    }
    if let Some(a) = &decl.applies {
        let label = format!("{} {}", law_title(d, &a.law_id), a.path);
        let readings: Vec<String> = a.readings.iter().map(|(from, to)| format!("「{from}」→「{to}」")).collect();
        let readings = readings.join("　");
        out.push(list::Entry::quote(leaf_quote(LeafQuoteArgs {
            cite: statement_link(d, &label, &a.law_id, &a.path),
            text: (!readings.is_empty()).then(|| readings.clone()),
            note: Some(note_inline(&t("applies"))),
        }).root, &format!("{label}\n{readings}\n{}", t("applies"))));
    }
    let mut refs: Vec<(Ref, Option<String>)> = card.uses.iter().map(|r| (r.clone(), None)).collect();
    for x in &card.defined_by {
        let pill = Some(match (x.role, x.part) {
            (DefinitionRole::Reading, _) => t("readingPill"),
            (DefinitionRole::FillIn, false) => t("fillsIn"),
            (DefinitionRole::FillIn, true) => t("fillsInPart"),
        });
        match refs.iter_mut().find(|(r, _)| r.name == x.r.name) {
            Some(row) => row.1 = pill,
            None => refs.push((x.r.clone(), pill)),
        }
    }
    out.extend(sorted(refs).into_iter().map(|(r, pill)| list::Entry::concept(d, &r, pill)));
    return out;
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

pub(super) fn sorted<T>(mut items: Vec<(Ref, T)>) -> Vec<(Ref, T)> {
    items.sort_by(|(a, _), (b, _)| {
        return (&a.place.law_id, &a.place.order, &a.name).cmp(&(&b.place.law_id, &b.place.order, &b.name));
    });
    return items;
}

fn statement_link(d: &Data, label: &str, law_id: &str, path: &str) -> El {
    if d.has_snapshot(law_id) {
        return link(label, &law_href(law_id, Some(path)));
    }
    return inline(vec![link(label, &egov_href(law_id)), text(" "), note_inline(&t("notInCorpus"))]);
}

pub(super) fn status_note(status: TermStatus) -> Option<String> {
    return match status {
        TermStatus::Defined => None,
        TermStatus::OpenTextured => Some(t("termNoteOpen")),
        TermStatus::Delegated => Some(t("termNoteDelegated")),
        TermStatus::External => Some(t("termNoteExternal")),
    };
}

pub(super) fn steps_crumbs(d: &Data, law_id: &str, steps: &[Step]) -> Vec<El> {
    let mut out = vec![link(&law_title(d, law_id), &law_href(law_id, None))];
    for s in steps.iter().filter(|s| !s.label.is_empty()) {
        out.push(link(&s.label, &law_href(law_id, s.path.as_deref())));
    }
    return out;
}

pub(super) fn used_entries(d: &Data, card: &Card) -> Vec<list::Entry> {
    let mut users: Vec<(Ref, Option<String>)> = card.used_by.iter().map(|r| (r.clone(), None)).collect();
    for x in &card.defines {
        let pill = Some(t(if x.part {
            "filledHerePart"
        } else {
            "filledHere"
        }));
        match users.iter_mut().find(|(r, _)| r.name == x.r.name) {
            Some(row) => row.1 = pill,
            None => users.push((x.r.clone(), pill)),
        }
    }
    return sorted(users).into_iter().map(|(r, pill)| list::Entry::concept(d, &r, pill)).collect();
}
