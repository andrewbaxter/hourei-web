//! Static explorer data: turns pinned e-Gov XML snapshots plus the corpus
//! export into JSON the browser renders without a server.
//!
//! Output layout (under `--out`):
//!
//! ```text
//! index.json          instruments with coverage counts, and unpinned instruments
//! corpus.json         the Lean export, verbatim
//! law/<lawId>.json    the statute as a tree of elements with coverage status
//! ```
//!
//! Coverage follows `tools/coverage.py`: an element is `cited` when a
//! declaration cites it exactly, `covered` when an ancestor is cited, `partial`
//! when a descendant is cited, otherwise `none`.

use anyhow::{bail, Context, Result};
use horei_api::Export;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const CITABLE: [&str; 6] = [
    "Article",
    "Paragraph",
    "Item",
    "Subitem1",
    "Subitem2",
    "Subitem3",
];
const CONTAINERS: [&str; 7] = [
    "Part",
    "Chapter",
    "Section",
    "Subsection",
    "Division",
    "MainProvision",
    "SupplProvision",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Cited,
    Covered,
    Partial,
    None,
}

#[derive(Debug, Serialize)]
pub struct Node {
    pub tag: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub num: Option<String>,
    /// Citation path (`52_61_5/1/1/3`) for citable elements of the main provision.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    /// The element's own sentence text (children's text is in the children).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
    /// Declarations citing exactly this element.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub decls: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
}

#[derive(Debug, Serialize)]
pub struct LawFile {
    pub law_id: String,
    pub revision_id: String,
    pub law_num: String,
    pub title: String,
    /// e-Gov `LawType`, mapped onto `SourceKind` where it fits.
    pub kind: Option<horei_api::SourceKind>,
    pub root: Node,
}

/// e-Gov's `LawType` attribute on `<Law>` → our source tier.
fn kind_of(law_type: &str) -> Option<horei_api::SourceKind> {
    use horei_api::SourceKind::*;
    Some(match law_type {
        "Constitution" => Constitution,
        "Act" => Act,
        "CabinetOrder" => CabinetOrder,
        "ImperialOrder" => CabinetOrder,
        "MinisterialOrdinance" => Ordinance,
        "Rule" => Rule,
        "Misc" => PublicNotice,
        _ => return None,
    })
}

#[derive(Debug, Serialize)]
pub struct IndexEntry {
    pub law_id: String,
    pub revision_id: String,
    pub title: String,
    pub kind: Option<horei_api::SourceKind>,
    pub counts: BTreeMap<Status, usize>,
    pub decls: usize,
}

/// An instrument the corpus names without pinning a revision: the home of
/// placeholder definitions for terms other instruments borrow. It has no
/// snapshot, so no statute text and no coverage.
#[derive(Debug, Serialize)]
pub struct UnpinnedEntry {
    pub law_id: String,
    pub title: String,
    pub kind: horei_api::SourceKind,
    pub decls: usize,
}

#[derive(Debug, Serialize)]
pub struct IndexFile {
    pub generated_from: Vec<String>,
    pub instruments: Vec<IndexEntry>,
    pub unpinned: Vec<UnpinnedEntry>,
    pub decls: usize,
    pub vectors: usize,
}

fn text_of(n: roxmltree::Node) -> String {
    let mut s = String::new();
    for d in n.descendants() {
        if d.is_text() {
            s.push_str(d.text().unwrap_or(""));
        }
    }
    s.trim().to_string()
}

fn child_text(n: roxmltree::Node, tag: &str) -> Option<String> {
    n.children()
        .find(|c| c.has_tag_name(tag))
        .map(text_of)
        .filter(|s| !s.is_empty())
}

struct Builder<'a> {
    cited: &'a BTreeMap<String, Vec<String>>,
    all_paths: BTreeSet<String>,
}

impl Builder<'_> {
    fn status(&self, path: &str) -> Status {
        if self.cited.contains_key(path) {
            Status::Cited
        } else if self
            .cited
            .keys()
            .any(|c| path.starts_with(&format!("{c}/")))
        {
            Status::Covered
        } else if self
            .cited
            .keys()
            .any(|c| c.starts_with(&format!("{path}/")))
        {
            Status::Partial
        } else {
            Status::None
        }
    }

    fn build(&mut self, n: roxmltree::Node, prefix: Option<&str>, in_main: bool) -> Node {
        let tag = n.tag_name().name().to_string();
        let num = n.attribute("Num").map(str::to_string);
        let citable = CITABLE.contains(&tag.as_str());
        let path = if citable && in_main {
            num.as_ref().map(|num| match prefix {
                Some(p) if tag != "Article" => format!("{p}/{num}"),
                _ => num.clone(),
            })
        } else {
            None
        };
        let title = child_text(n, &format!("{tag}Title"))
            .or_else(|| {
                if tag == "Paragraph" {
                    child_text(n, "ParagraphNum")
                } else {
                    None
                }
            })
            .or_else(|| n.attribute("AmendLawNum").map(|s| format!("附則（{s}）")));
        let caption = child_text(n, &format!("{tag}Caption"));
        let text = child_text(n, &format!("{tag}Sentence")).unwrap_or_default();
        let mut children = Vec::new();
        let child_prefix = path.as_deref().or(prefix);
        for c in n.children().filter(|c| c.is_element()) {
            let ct = c.tag_name().name();
            if CITABLE.contains(&ct) || CONTAINERS.contains(&ct) {
                children.push(self.build(c, child_prefix, in_main));
            } else if ct.ends_with("Struct") || ct == "TableStruct" || ct == "List" {
                // tables, lists, figures: keep their text as an untyped child
                let t = text_of(c);
                if !t.is_empty() {
                    children.push(Node {
                        tag: ct.to_string(),
                        num: None,
                        path: None,
                        title: None,
                        caption: None,
                        text: t,
                        status: None,
                        decls: vec![],
                        children: vec![],
                    });
                }
            }
        }
        let (status, decls) = match &path {
            Some(p) => {
                self.all_paths.insert(p.clone());
                (
                    Some(self.status(p)),
                    self.cited.get(p).cloned().unwrap_or_default(),
                )
            }
            None => (None, vec![]),
        };
        Node {
            tag,
            num,
            path,
            title,
            caption,
            text,
            status,
            decls,
            children,
        }
    }
}

/// Parse one snapshot and attach coverage from the export.
pub fn law_file(
    xml: &str,
    export: &Export,
) -> Result<(LawFile, BTreeMap<Status, usize>, Vec<String>)> {
    let doc = roxmltree::Document::parse(xml).context("parsing e-Gov XML")?;
    let root = doc.root_element();
    let find = |tag: &str| root.descendants().find(|d| d.has_tag_name(tag));
    let law_id = find("law_id")
        .map(text_of)
        .context("no law_id in snapshot")?;
    let revision_id = find("law_revision_id").map(text_of).unwrap_or_default();
    let law_num = find("LawNum").map(text_of).unwrap_or_default();
    let title = find("LawTitle").map(text_of).unwrap_or_default();
    let body = find("LawBody").context("no LawBody")?;
    let kind = export
        .instruments
        .iter()
        .find(|i| i.law_id == law_id)
        .map(|i| i.kind)
        .or_else(|| {
            find("Law")
                .and_then(|l| l.attribute("LawType"))
                .and_then(kind_of)
        });

    let mut cited: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for d in &export.decls {
        if let Some(p) = &d.provision {
            if p.instrument.law_id == law_id {
                cited.entry(p.path()).or_default().push(d.name.clone());
            }
        }
    }
    let mut b = Builder {
        cited: &cited,
        all_paths: BTreeSet::new(),
    };
    let mut children = Vec::new();
    for c in body.children().filter(|c| c.is_element()) {
        let t = c.tag_name().name();
        if t == "MainProvision" {
            children.push(b.build(c, None, true));
        } else if t == "SupplProvision" {
            children.push(b.build(c, None, false));
        }
    }
    let root_node = Node {
        tag: "LawBody".into(),
        num: None,
        path: None,
        title: Some(title.clone()),
        caption: None,
        text: String::new(),
        status: None,
        decls: vec![],
        children,
    };
    let mut counts = BTreeMap::new();
    fn count(n: &Node, counts: &mut BTreeMap<Status, usize>) {
        if let Some(s) = n.status {
            *counts.entry(s).or_default() += 1;
        }
        n.children.iter().for_each(|c| count(c, counts));
    }
    count(&root_node, &mut counts);
    let unknown: Vec<String> = cited
        .keys()
        .filter(|c| !b.all_paths.contains(*c))
        .cloned()
        .collect();
    Ok((
        LawFile {
            law_id,
            revision_id,
            law_num,
            title,
            kind,
            root: root_node,
        },
        counts,
        unknown,
    ))
}

/// Generate the whole data directory. Fails when a citation matches no element
/// of its snapshot, since that means an encoding points at nothing.
pub fn generate(snapshots: &Path, corpus: &Path, out: &Path) -> Result<()> {
    let text =
        std::fs::read_to_string(corpus).with_context(|| format!("reading {}", corpus.display()))?;
    let export = Export::from_json(&text).context("corpus.json does not match horei-api")?;
    std::fs::create_dir_all(out.join("law"))?;
    std::fs::write(out.join("corpus.json"), &text)?;

    let mut entries = Vec::new();
    let mut sources = Vec::new();
    let mut problems = Vec::new();
    let mut seen = BTreeSet::new();
    let mut files: Vec<_> = walk_xml(snapshots)?;
    files.sort();
    for f in files {
        let xml = std::fs::read_to_string(&f)?;
        let (law, counts, unknown) =
            law_file(&xml, &export).with_context(|| format!("in {}", f.display()))?;
        if !seen.insert(law.law_id.clone()) {
            bail!(
                "two snapshots for law {}; keep one revision per law",
                law.law_id
            );
        }
        for u in unknown {
            problems.push(format!("{}: citation {u} matches no element", law.law_id));
        }
        let decls = export
            .decls
            .iter()
            .filter(|d| {
                d.provision
                    .as_ref()
                    .map(|p| p.instrument.law_id == law.law_id)
                    .unwrap_or(false)
            })
            .count();
        entries.push(IndexEntry {
            law_id: law.law_id.clone(),
            revision_id: law.revision_id.clone(),
            title: law.title.clone(),
            kind: law.kind,
            counts,
            decls,
        });
        sources.push(f.display().to_string());
        std::fs::write(
            out.join("law").join(format!("{}.json", law.law_id)),
            serde_json::to_string(&law)?,
        )?;
    }
    // Instruments the corpus cites but has no snapshot for are a problem too,
    // unless they are declared unpinned (empty revision): those only hold
    // placeholders for borrowed terms, and their citations cannot be checked.
    let mut unpinned = Vec::new();
    for i in &export.instruments {
        if seen.contains(&i.law_id) {
            continue;
        }
        let decls: Vec<_> = export
            .decls
            .iter()
            .filter(|d| {
                d.provision
                    .as_ref()
                    .map(|p| p.instrument.law_id == i.law_id)
                    .unwrap_or(false)
            })
            .collect();
        if i.revision_id.is_empty() {
            // Anything but structures and external terms would be an
            // encoding of a statute nobody can read here.
            for d in &decls {
                let placeholder = match &d.term {
                    Some(t) => t.status == horei_api::TermStatus::External,
                    None => !matches!(d.ir, Some(horei_api::Decl::Function { .. })),
                };
                if !placeholder {
                    problems.push(format!(
                        "{}: instrument {} ({}) is unpinned, so its rules must be `status \"external\"` terms",
                        d.name, i.law_id, i.title
                    ));
                }
            }
            unpinned.push(UnpinnedEntry {
                law_id: i.law_id.clone(),
                title: i.title.clone(),
                kind: i.kind,
                decls: decls.len(),
            });
        } else {
            problems.push(format!(
                "instrument {} ({}) has no snapshot under {}",
                i.law_id,
                i.title,
                snapshots.display()
            ));
        }
    }
    let index = IndexFile {
        generated_from: sources,
        instruments: entries,
        unpinned,
        decls: export.decls.len(),
        vectors: export.vectors.len(),
    };
    std::fs::write(
        out.join("index.json"),
        serde_json::to_string_pretty(&index)?,
    )?;
    if !problems.is_empty() {
        bail!("{}", problems.join("\n"));
    }
    Ok(())
}

fn walk_xml(dir: &Path) -> Result<Vec<std::path::PathBuf>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let p = e?.path();
        if p.is_dir() {
            out.extend(walk_xml(&p)?);
        } else if p.extension().map(|x| x == "xml").unwrap_or(false) {
            out.push(p);
        }
    }
    Ok(out)
}
