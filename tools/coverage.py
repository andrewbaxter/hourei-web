#!/usr/bin/env python3
"""Coverage report: which elements of a pinned e-Gov snapshot are cited by the
Lean corpus export, and which are not.

Usage: coverage.py <snapshot.xml> <corpus.json> [--article PREFIX] [--json OUT]

An element counts as covered when a declaration cites it or any element below
it (citing a paragraph covers its items). Elements above a cited one (the
article of a cited paragraph) count as partially covered.
"""
import argparse
import json
import signal
import sys
import xml.etree.ElementTree as ET

LEVELS = ["Article", "Paragraph", "Item", "Subitem1", "Subitem2", "Subitem3"]


def elements(xml_path):
    """Yield (path, text) for every article/paragraph/item/subitem in MainProvision."""
    root = ET.parse(xml_path).getroot()
    main = root.find(".//MainProvision")
    law_id = root.findtext(".//law_info/law_id")

    def text(e, tag):
        sent = e.find("ParagraphSentence" if tag == "Paragraph" else tag + "Sentence")
        return "".join(sent.itertext()).strip() if sent is not None else ""

    def walk(e, prefix):
        for child in e:
            tag = child.tag
            if tag in LEVELS:
                path = child.get("Num") if tag == "Article" else prefix + "/" + child.get("Num")
                yield path, tag, text(child, tag) if tag != "Article" else "".join(child.find("ArticleCaption").itertext()) if child.find("ArticleCaption") is not None else ""
                yield from walk(child, path)
            else:
                yield from walk(child, prefix)

    return law_id, list(walk(main, ""))


def cited_paths(corpus_path, law_id):
    d = json.load(open(corpus_path, encoding="utf-8"))
    out = {}
    for decl in d["decls"]:
        p = decl.get("provision")
        if not p or p["instrument"]["lawId"] != law_id:
            continue
        parts = [p["article"]]
        if p["paragraph"] is not None:
            parts.append(str(p["paragraph"]))
        if p["item"] is not None:
            parts.append(str(p["item"]))
        parts += [str(s) for s in p["subitems"]]
        out.setdefault("/".join(parts), []).append(decl["name"])
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("snapshot")
    ap.add_argument("corpus")
    ap.add_argument("--article", default="", help="only report articles with this Num prefix")
    ap.add_argument("--json", help="write machine-readable report here")
    a = ap.parse_args()

    law_id, elems = elements(a.snapshot)
    cited = cited_paths(a.corpus, law_id)
    unknown = [c for c in cited if c not in {p for p, _, _ in elems}]

    rows = []
    for path, tag, txt in elems:
        if a.article and not path.split("/")[0].startswith(a.article):
            continue
        direct = cited.get(path, [])
        below = any(c.startswith(path + "/") for c in cited)
        above = any(path.startswith(c + "/") for c in cited)
        status = "cited" if direct else "covered" if above else "partial" if below else "none"
        rows.append({"path": path, "level": tag, "status": status, "decls": direct, "text": txt[:60]})

    counts = {}
    for r in rows:
        counts[r["status"]] = counts.get(r["status"], 0) + 1
    print(f"law {law_id}: {len(rows)} elements; " + ", ".join(f"{k}={v}" for k, v in sorted(counts.items())))
    if unknown:
        print("CITATIONS THAT MATCH NO ELEMENT (check these):", file=sys.stderr)
        for c in unknown:
            print("  ", c, cited[c], file=sys.stderr)
    for r in rows:
        mark = {"cited": "●", "covered": "○", "partial": "◐", "none": "·"}[r["status"]]
        print(f"{mark} {r['path']:22} {r['level']:9} {r['text']}")
    if a.json:
        json.dump({"law_id": law_id, "counts": counts, "elements": rows, "unknown_citations": unknown},
                  open(a.json, "w", encoding="utf-8"), ensure_ascii=False, indent=1)
    return 1 if unknown else 0


if __name__ == "__main__":
    signal.signal(signal.SIGPIPE, signal.SIG_DFL)
    sys.exit(main())
