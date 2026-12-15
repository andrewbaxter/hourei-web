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

pub(super) fn bare_name(name: &str) -> String {
    let s = short(name);
    return s.strip_prefix('«').and_then(|x| x.strip_suffix('»')).unwrap_or(s).to_string();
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

pub(super) fn coverage_mark(encoded: bool) -> El {
    let (status, label) = if encoded {
        ("cited", t("encoded"))
    } else {
        ("none", t("none"))
    };
    return inline(vec![leaf_status_dot(LeafStatusDotArgs { status: status.into() }).root, text(&label)]);
}

pub(super) fn defined_entries(d: &Data, card: &Card, decl: &horei_api::DeclExport) -> Vec<list::Entry> {
    let mut out = Vec::new();
    let applied = decl.applies.as_ref();
    let wording = match applied {
        Some(a) if !a.readings.is_empty() => {
            let parts: Vec<String> =
                a.readings.iter().map(|(from, to)| format!("「{from}」{}「{to}」", t("whereIs"))).collect();
            format!("({} {})", t("where"), parts.join(", "))
        },
        _ => String::new(),
    };
    let is_applied = |law_id: &str, path: &str| applied.is_some_and(|a| a.law_id == law_id && a.path == path);
    let from = |label: &str, law_id: &str, path: &str| {
        let mut parts = vec![statement_link(d, label, law_id, path)];
        if is_applied(law_id, path) && !wording.is_empty() {
            parts.push(text(&format!(" {wording}")));
        }
        return inline(parts);
    };
    for q in &card.quotes {
        let label = format!("{} {}", law_title(d, &q.law_id), q.path);
        let mut rows = vec![(t("from"), from(&label, &q.law_id, &q.path))];
        rows.extend(q.text.as_ref().map(|x| (t("text"), text(x))));
        out.push(
            list::Entry::element(
                entry(None, rows),
                &format!("{label}\n{}\n{wording}", q.text.as_deref().unwrap_or("")),
            ),
        );
    }
    if let Some(a) = applied.filter(|a| !card.quotes.iter().any(|q| q.law_id == a.law_id && q.path == a.path)) {
        let label = format!("{} {}", law_title(d, &a.law_id), a.path);
        out.push(
            list::Entry::element(
                entry(None, vec![(t("from"), from(&label, &a.law_id, &a.path))]),
                &format!("{label}\n{wording}"),
            ),
        );
    }
    let mut refs: Vec<Ref> = card.uses.clone();
    for x in card.defined_by.iter().filter(|x| x.role == DefinitionRole::FillIn) {
        if !refs.iter().any(|r| r.name == x.r.name) {
            refs.push(x.r.clone());
        }
    }
    out.extend(sorted(refs).iter().map(|r| list::Entry::concept(d, r)));
    return out;
}

pub(super) fn interpretation_entries(d: &Data, card: &Card) -> Vec<list::Entry> {
    let refs: Vec<Ref> =
        card.defined_by.iter().filter(|x| x.role == DefinitionRole::Reading).map(|x| x.r.clone()).collect();
    return sorted(refs).iter().map(|r| list::Entry::concept(d, r)).collect();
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
    return match &r.term {
        Some(term) => term_name(term),
        None => bare_name(&r.name),
    };
}

pub(super) fn sorted(mut items: Vec<Ref>) -> Vec<Ref> {
    items.sort_by(|a, b| {
        return (&a.place.law_id, &a.place.order, &a.name).cmp(&(&b.place.law_id, &b.place.order, &b.name));
    });
    return items;
}

pub(super) fn statement_link(d: &Data, label: &str, law_id: &str, path: &str) -> El {
    if d.has_snapshot(law_id) {
        return link(label, &law_href(law_id, Some(path)));
    }
    return inline(vec![link(label, &egov_href(law_id)), text(" "), note_inline(&t("notInCorpus"))]);
}

pub(super) fn steps_crumbs(d: &Data, law_id: &str, steps: &[Step]) -> Vec<El> {
    let mut out = vec![link(&law_title(d, law_id), &law_href(law_id, None))];
    for s in steps.iter().filter(|s| !s.label.is_empty()) {
        out.push(link(&s.label, &law_href(law_id, s.path.as_deref())));
    }
    return out;
}

pub(super) fn term_name(term: &horei_api::Term) -> String {
    let original = match &term.context {
        Some(c) => format!("{}（{c}）", term.source),
        None => term.source.clone(),
    };
    if js::locale_en() {
        if let Some((_, s)) = term.translations.iter().find(|(l, s)| l == "en" && *s != term.source) {
            return format!("{s} ({original})");
        }
    }
    return original;
}

pub(super) fn used_entries(d: &Data, card: &Card) -> Vec<list::Entry> {
    let mut users: Vec<Ref> = card.used_by.clone();
    for x in &card.defines {
        if !users.iter().any(|r| r.name == x.r.name) {
            users.push(x.r.clone());
        }
    }
    return sorted(users).iter().map(|r| list::Entry::concept(d, r)).collect();
}
