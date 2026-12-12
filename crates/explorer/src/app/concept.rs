#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_concept_spanning_laws_stays_with_its_declaration() {
        let (e, by_name) =
            export(
                vec![
                    decl("壬", Some(("X", "3", Some(1))), false, &["癸"]),
                    decl("癸", Some(("Y", "1", None)), false, &[]),
                ],
            );
        let d = &e.decls[by_name["壬"]];
        let parts = part_of(&e, &by_name, d);
        assert_eq!(placement_law(d, &parts).as_deref(), Some("X"));
        let (e, by_name) =
            export(vec![decl("子", None, false, &["癸"]), decl("癸", Some(("Y", "1", None)), false, &[])]);
        let d = &e.decls[by_name["子"]];
        assert_eq!(placement_law(d, &part_of(&e, &by_name, d)).as_deref(), Some("Y"));
    }

    #[test]
    fn a_definition_is_scoped_where_it_says() {
        let law = law();
        let tree = Tree::new(&law);
        let (e, by_name) =
            export(
                vec![
                    decl("甲", Some(("X", "2", Some(1))), true, &[]),
                    decl("丙", Some(("X", "2", Some(2))), true, &[]),
                ],
            );
        let scope = |name: &str| {
            let d = &e.decls[by_name[name]];
            let parts = part_of(&e, &by_name, d);
            return scope_chain(&tree, "X", d, &parts).iter().map(|n| step_label(n)).collect::<Vec<_>>();
        };
        assert_eq!(scope("甲"), Vec::<String>::new());
        assert_eq!(scope("丙"), ["", "第一章"]);
    }

    #[test]
    fn a_rule_is_placed_at_the_lowest_element_holding_what_it_is_part_of() {
        let law = law();
        let tree = Tree::new(&law);
        let (e, by_name) =
            export(
                vec![
                    decl("戊", Some(("X", "3", Some(1))), false, &["庚", "甲"]),
                    decl("庚", Some(("X", "3", Some(2))), false, &[]),
                    decl("甲", Some(("X", "2", Some(1))), true, &[]),
                ],
            );
        let d = &e.decls[by_name["戊"]];
        let parts = part_of(&e, &by_name, d);
        let cited: Vec<(&str, Option<&str>)> =
            parts.iter().map(|p| (p.path.as_str(), p.via.as_deref())).collect();
        assert_eq!(cited, [("3/1", None), ("3/2", Some("庚"))]);
        let chain = scope_chain(&tree, "X", d, &parts);
        assert_eq!(chain.last().and_then(|n| n.get("path")).and_then(|p| p.as_str()), Some("3"));
    }

    fn decl(name: &str, cites: Option<(&str, &str, Option<u64>)>, term: bool, deps: &[&str]) -> DeclExport {
        let provision = cites.map(|(law, article, paragraph)| {
            return serde_json::json!({
                "instrument": {
                    "kind": "act",
                    "lawId": law,
                    "revisionId": "r"
                },
                "article": article,
                "paragraph": paragraph,
            });
        });
        let term = term.then(|| serde_json::json!({
            "source": name,
            "status": "defined"
        }));
        return serde_json::from_value(serde_json::json!({
            "name": name,
            "module": "Law.LX.Art2",
            "kind": "def",
            "type": "Prop",
            "provision": provision,
            "term": term,
            "deps": deps,
        })).unwrap();
    }

    fn export(decls: Vec<DeclExport>) -> (Export, BTreeMap<String, usize>) {
        let by_name = decls.iter().enumerate().map(|(i, d)| (d.name.clone(), i)).collect();
        return (Export {
            decls: decls,
            ..Default::default()
        }, by_name);
    }

    fn law() -> Json {
        let para = |path: &str, num: &str, text: &str| serde_json::json!({
            "tag": "Paragraph",
            "path": path,
            "num": num,
            "text": text,
        });
        return serde_json::json!({
            "root": {
                "tag": "LawBody",
                "children":[{
                    "tag": "MainProvision",
                    "children":[{
                        "tag": "Chapter",
                        "title": "第一章",
                        "children":[{
                            "tag": "Article",
                            "path": "2",
                            "title": "第二条",
                            "children":[
                                para("2/1", "1", "この法律において「甲」とは、乙をいう。"),
                                para("2/2", "2", "この章において「丙」とは、丁をいう。"),
                            ]
                        }, {
                            "tag": "Article",
                            "path": "3",
                            "title": "第三条",
                            "children":[para("3/1", "1", "戊は、己とする。"), para("3/2", "2", "庚は、辛とする。"),]
                        },]
                    },]
                },]
            }
        });
    }
}

use {
    horei_api::{
        DeclExport,
        DefinitionRole,
    },
    super::*,
};

pub(super) fn cite_label(d: &Data, name: &str) -> String {
    return match d.decl(name).and_then(|x| x.provision.as_ref()) {
        Some(p) => format!("{} {}", law_title(d, &p.instrument.law_id), p.path()),
        None => short(name).to_string(),
    };
}

pub(super) async fn concept_crumbs(d: &Rc<Data>, name: &str) -> Vec<El> {
    let Some(decl) = d.decl(name) else {
        return vec![text(short(name))];
    };
    let parts = d.part_of(decl);
    let placed_in = placement_law(decl, &parts);
    let law = match &placed_in {
        Some(id) if d.has_snapshot(id) => d.law(id).await.ok(),
        _ => None,
    };
    let tree = law.as_deref().map(Tree::new);
    let placement = match &placed_in {
        None => Placement::Library,
        Some(law_id) => Placement::Law {
            law_id: law_id.clone(),
            chain: tree.as_ref().map(|tree| scope_chain(tree, law_id, decl, &parts)).unwrap_or_default(),
        },
    };
    let mut out = placement_crumbs(d, &placement);
    out.push(link(&concept_title(d, name), &concept_href(name)));
    return out;
}

pub(super) fn concept_title(d: &Data, name: &str) -> String {
    return d.decl(name).and_then(term_text).unwrap_or_else(|| short(name).to_string());
}

pub(super) fn glossary(d: &Data, law_id: &str, tree: &Tree<'_>, within: Option<&str>) -> Option<El> {
    let mut groups: BTreeMap<(Vec<usize>, Vec<String>), Vec<&DeclExport>> = BTreeMap::new();
    for decl in d.export.decls.iter().filter(|x| x.term.is_some()) {
        let parts = d.part_of(decl);
        if placement_law(decl, &parts).as_deref() != Some(law_id) {
            continue;
        }
        let chain = scope_chain(tree, law_id, decl, &parts);
        let article = chain.iter().position(|n| n.get("tag").and_then(|x| x.as_str()) == Some("Article"));
        let key = match (within, article) {
            (None, None) => (
                chain
                    .windows(2)
                    .map(|w| children(w[0]).iter().position(|c| std::ptr::eq(*c, w[1])).unwrap_or(0))
                    .collect(),
                chain.iter().map(|n| step_label(n)).filter(|l| !l.is_empty()).collect(),
            ),
            (Some(a), Some(i)) if chain[i].get("path").and_then(|p| p.as_str()) == Some(a) => (vec![], vec![]),
            _ => continue,
        };
        groups.entry(key).or_default().push(decl);
    }
    if groups.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    for ((_, key), mut decls) in groups {
        decls.sort_by(|a, b| a.term.as_ref().map(|t| &t.source).cmp(&b.term.as_ref().map(|t| &t.source)));
        let cards: Vec<El> =
            decls
                .iter()
                .filter_map(|decl| decl.term.as_ref().map(|term| term_card(&decl.name, term, None, false)))
                .collect();
        if within.is_none() {
            out.push(cont_details(ContDetailsArgs {
                summary: format!("{} ({})", if key.is_empty() {
                    t("wholeLaw")
                } else {
                    key.join(" › ")
                }, cards.len()),
                body: stack(cards),
                open: false,
            }).root);
        } else {
            out.extend(cards);
        }
    }
    return Some(section(&t("glossary"), stack(out)));
}

pub(super) fn law_title(d: &Data, law_id: &str) -> String {
    return d
        .export
        .instruments
        .iter()
        .find(|i| i.law_id == law_id)
        .map(|i| i.title.clone())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| law_id.to_string());
}

pub(super) fn part_of(export: &Export, by_name: &BTreeMap<String, usize>, decl: &DeclExport) -> Vec<PartOf> {
    let mut out: Vec<PartOf> = Vec::new();
    let mut add = |p: &horei_api::Provision, via: Option<&String>| {
        let path = p.path();
        if !out.iter().any(|o| o.law_id == p.instrument.law_id && o.path == path) {
            out.push(PartOf {
                law_id: p.instrument.law_id.clone(),
                path: path,
                via: via.cloned(),
            });
        }
    };
    if let Some(p) = &decl.provision {
        add(p, None);
    }
    for dep in &decl.deps {
        let Some(x) = by_name.get(dep).map(|&i| &export.decls[i]) else {
            continue
        };
        if x.term.is_some() {
            continue;
        }
        if let Some(p) = &x.provision {
            add(p, Some(dep));
        }
    }
    return out;
}

pub(super) struct PartOf {
    pub law_id: String,
    pub path: String,
    pub via: Option<String>,
}

pub(super) enum Placement<'a> {
    Law {
        chain: Vec<&'a Json>,
        law_id: String,
    },
    Library,
}

pub(super) fn placement_crumbs(d: &Data, placement: &Placement<'_>) -> Vec<El> {
    return match placement {
        Placement::Library => vec![text(&t("library"))],
        Placement::Law { law_id, chain } => {
            let mut out = vec![link(&law_title(d, law_id), &law_href(law_id, None))];
            for n in chain {
                let label = step_label(n);
                if label.is_empty() {
                    continue;
                }
                let path = n.get("path").and_then(|p| p.as_str());
                out.push(link(&label, &law_href(law_id, path)));
            }
            out
        },
    };
}

pub(super) fn placement_law(decl: &DeclExport, parts: &[PartOf]) -> Option<String> {
    if let Some(first) = parts.first() {
        if parts.iter().all(|p| p.law_id == first.law_id) {
            return Some(first.law_id.clone());
        }
    }
    if let Some(p) = &decl.provision {
        return Some(p.instrument.law_id.clone());
    }
    let rest = decl.module.strip_prefix("Law.L")?;
    return rest.split('.').next().map(str::to_string);
}

pub(super) fn scope_chain<'a>(tree: &Tree<'a>, law_id: &str, decl: &DeclExport, parts: &[PartOf]) -> Vec<&'a Json> {
    if decl.term.is_some() {
        if let Some(chain) =
            decl
                .provision
                .as_ref()
                .filter(|p| p.instrument.law_id == law_id)
                .and_then(|p| tree.chain(&p.path())) {
            for (i, n) in chain.iter().enumerate().rev() {
                let s = n.get("text").and_then(|x| x.as_str()).unwrap_or("");
                let found =
                    [
                        ("この法律において", None),
                        ("この政令において", None),
                        ("この府令において", None),
                        ("この省令において", None),
                        ("この命令において", None),
                        ("この規則において", None),
                        ("この編において", Some("Part")),
                        ("この章において", Some("Chapter")),
                        ("この節において", Some("Section")),
                        ("この款において", Some("Subsection")),
                        ("この目において", Some("Division")),
                        ("この条において", Some("Article")),
                        ("この項において", Some("Paragraph")),
                        ("この号において", Some("Item")),
                    ]
                        .iter()
                        .filter_map(|(phrase, tag)| s.find(phrase).map(|at| (at, *tag)))
                        .min_by_key(|(at, _)| *at);
                if let Some((_, tag)) = found {
                    match tag {
                        None => return vec![],
                        Some(tag) => {
                            if let Some(j) =
                                chain[..=i]
                                    .iter()
                                    .rposition(|a| a.get("tag").and_then(|x| x.as_str()) == Some(tag)) {
                                return chain[..=j].to_vec();
                            }
                        },
                    }
                    break;
                }
                if n.get("tag").and_then(|x| x.as_str()) == Some("Article") {
                    break;
                }
            }
        }
    }
    if !parts.is_empty() && parts.iter().all(|p| p.law_id == law_id) {
        let chains: Vec<&[&Json]> = parts.iter().filter_map(|p| tree.chain(&p.path)).collect();
        if let Some(first) = chains.first() {
            let mut n = first.len();
            for c in &chains[1..] {
                n = n.min(first.iter().zip(c.iter()).take_while(|(a, b)| std::ptr::eq(**a, **b)).count());
            }
            return first[..n].to_vec();
        }
    }
    if parts.is_empty() {
        let article = decl.module.rsplit('.').next().and_then(|m| m.strip_prefix("Art"));
        if let Some(chain) = article.and_then(|a| tree.chain(a)) {
            return chain.to_vec();
        }
    }
    return vec![];
}

fn step_label(n: &Json) -> String {
    let tag = n.get("tag").and_then(|x| x.as_str()).unwrap_or("");
    let title = n.get("title").and_then(|x| x.as_str()).unwrap_or("");
    let num = n.get("num").and_then(|x| x.as_str()).unwrap_or("");
    return match tag {
        "Paragraph" => format!("第{num}項"),
        "Item" if !title.is_empty() => format!("第{title}号"),
        "MainProvision" => String::new(),
        _ if !title.is_empty() => title.to_string(),
        _ => node_label(n),
    };
}

pub(super) struct Tree<'a> {
    chains: BTreeMap<&'a str, Vec<&'a Json>>,
}

impl<'a> Tree<'a> {
    pub fn chain(&self, path: &str) -> Option<&[&'a Json]> {
        return self.chains.get(path).map(Vec::as_slice);
    }

    pub fn new(law: &'a Json) -> Self {
        fn walk<'a>(n: &'a Json, stack: &mut Vec<&'a Json>, out: &mut BTreeMap<&'a str, Vec<&'a Json>>) {
            stack.push(n);
            if let Some(p) = n.get("path").and_then(|p| p.as_str()) {
                out.insert(p, stack.clone());
            }
            for c in children(n) {
                walk(c, stack, out);
            }
            stack.pop();
        }

        let mut chains = BTreeMap::new();
        for c in children(&law["root"]) {
            walk(c, &mut Vec::new(), &mut chains);
        }
        return Tree { chains: chains };
    }
}

pub(super) async fn view_concept(d: &Rc<Data>, name: &str, crumbs: &mut Vec<El>) -> El {
    let Some(decl) = d.decl(name) else {
        crumbs.push(text(short(name)));
        return note(&format!("{}: {name}", t("notFound")));
    };
    crumbs.extend(concept_crumbs(d, name).await);
    let parts = d.part_of(decl);
    let mut laws: BTreeMap<String, Rc<Json>> = BTreeMap::new();
    let used = d.used_by.get(name).cloned().unwrap_or_default();
    let user_laws =
        used
            .iter()
            .filter_map(|u| d.decl(u).and_then(|x| x.provision.as_ref()))
            .map(|p| p.instrument.law_id.clone());
    for law_id in parts.iter().map(|p| p.law_id.clone()).chain(user_laws) {
        if laws.contains_key(&law_id) || !d.has_snapshot(&law_id) {
            continue;
        }
        if let Ok(law) = d.law(&law_id).await {
            laws.insert(law_id, law);
        }
    }
    let trees: BTreeMap<&str, Tree<'_>> = laws.iter().map(|(id, law)| (id.as_str(), Tree::new(law))).collect();
    let title = concept_title(d, name);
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
        title: title.clone(),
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
        out.push(term_card(name, term, None, !d.defines_into.contains_key(name)));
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
    if !parts.is_empty() {
        let quotes = parts.iter().map(|p| {
            let node = trees.get(p.law_id.as_str()).and_then(|tree| tree.chain(&p.path)).and_then(|c| c.last());
            let label = format!("{} {}", law_title(d, &p.law_id), p.path);
            let cite = if d.has_snapshot(&p.law_id) {
                link(&label, &law_href(&p.law_id, Some(&p.path)))
            } else {
                inline(vec![link(&label, &egov_href(&p.law_id)), text(" "), note_inline(&t("notInCorpus"))])
            };
            return leaf_quote(LeafQuoteArgs {
                cite: cite,
                text: node
                    .and_then(|n| n.get("text"))
                    .and_then(|x| x.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                note: p.via.as_ref().map(|v| inline(vec![text(&format!("{} ", t("via"))), link_code(v)])),
            }).root;
        }).collect();
        out.push(section(&t("definedBy"), stack(quotes)));
    }
    let edge_list = |items: Vec<(String, Option<String>)>| {
        let names: Vec<&String> = items.iter().map(|(n, _)| n).collect();
        return cont_link_list(ContLinkListArgs {
            hrefs: names.iter().map(|n| concept_href(n)).collect(),
            texts: names.iter().map(|n| concept_title(d, n)).collect(),
            notes: names.iter().map(|n| cite_label(d, n)).collect(),
            pill_texts: items.iter().map(|(_, p)| p.clone().unwrap_or_default()).collect(),
            pill_hrefs: items.iter().map(|_| String::new()).collect(),
        }).root;
    };
    let into = d.defines_into.get(name).map(Vec::as_slice).unwrap_or_default();
    for (role, key) in [(DefinitionRole::FillIn, "filledInBy"), (DefinitionRole::Reading, "readingBy")] {
        let items: Vec<(String, Option<String>)> =
            into
                .iter()
                .filter(|(_, def)| def.role == role)
                .map(|(s, def)| (s.clone(), def.part.then(|| t("inPart"))))
                .collect();
        if !items.is_empty() {
            out.push(section(&t(key), edge_list(items)));
        }
    }
    if into.is_empty() && decl.term.as_ref().is_some_and(|x| x.status == TermStatus::Delegated) {
        out.push(section(&t("filledInBy"), note(&t("openInputNote"))));
    }
    if !decl.defines.is_empty() {
        out.push(
            section(
                &t("definesHeading"),
                edge_list(
                    decl.defines.iter().map(|def| (def.name.clone(), def.part.then(|| t("inPart")))).collect(),
                ),
            ),
        );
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
    let folded: BTreeSet<&str> = parts.iter().filter_map(|p| p.via.as_deref()).collect();
    let uses: Vec<(String, Option<String>)> =
        decl.deps.iter().filter(|x| !folded.contains(x.as_str())).map(|x| (x.clone(), None)).collect();
    if !uses.is_empty() {
        out.push(section(&t("deps"), edge_list(uses)));
    }
    if !used.is_empty() {
        let mut groups: BTreeMap<(String, Vec<u64>, String), Vec<String>> = BTreeMap::new();
        for u in &used {
            let key = match d.decl(u).and_then(|x| x.provision.as_ref()) {
                Some(p) => {
                    let path = p.path();
                    let article = path.split('/').next().unwrap_or("").to_string();
                    let order = article.split('_').map(|x| x.parse().unwrap_or(u64::MAX)).collect();
                    let title =
                        trees
                            .get(p.instrument.law_id.as_str())
                            .and_then(|tree| tree.chain(&article))
                            .and_then(|c| c.last())
                            .and_then(|n| n.get("title"))
                            .and_then(|x| x.as_str())
                            .map(str::to_string)
                            .unwrap_or(article);
                    (p.instrument.law_id.clone(), order, format!("{} {title}", law_title(d, &p.instrument.law_id)))
                },
                None => (String::new(), vec![], t("library")),
            };
            groups.entry(key).or_default().push(u.clone());
        }
        let open = used.len() <= 20;
        let body = groups.into_iter().map(|((_, _, key), names)| {
            return cont_details(ContDetailsArgs {
                summary: format!("{key} ({})", names.len()),
                body: edge_list(names.into_iter().map(|n| (n, None)).collect()),
                open: open,
            }).root;
        }).collect();
        out.push(section(&format!("{} ({})", t("usedBy"), used.len()), stack(body)));
    }
    if let Some(ix) = d.vectors_by_fn.get(name) {
        let interp = Interpreter::new(&d.export);
        let rows = ix.iter().filter_map(|&i| d.export.vectors.get(i)).map(|v| {
            let first = v.source.lines().next().unwrap_or("").to_string();
            let mut line = vec![code(&first)];
            if let Ok(inputs) = interp.inputs_of(name, &v.args) {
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
        section(&t("source"), leaf_code_block(LeafCodeBlockArgs { children: link_lean(d, &src, name) }).root),
    );
    out.push(note(&format!("{}{}", decl.module, decl.range.map(|(a, _)| format!(":{a}")).unwrap_or_default())));
    return stack(out);
}
