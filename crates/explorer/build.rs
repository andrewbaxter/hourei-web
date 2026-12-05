//! Describes the presentation components once and generates both sides of the
//! contract: Rust functions (`$OUT_DIR/style_export.rs`, `include!`d by
//! `src/js.rs`) that call `window.horeiPresentation.<name>(args)`, and the
//! TypeScript declaration (`style_export.d.ts`) that `site/style.js` and
//! `site/style_test.js` are checked against. The declaration is also written
//! into `site/` when that directory is writable, and a test fails when the
//! committed copy is stale.

use std::fmt::Write as _;
use std::path::Path;

#[derive(Clone, Copy)]
enum Ty {
    Str,
    OptStr,
    Bool,
    Num,
    El,
    OptEl,
    ArrEl,
    Arr2El,
    ArrStr,
}

impl Ty {
    fn rust(self) -> &'static str {
        match self {
            Ty::Str => "String",
            Ty::OptStr => "Option<String>",
            Ty::Bool => "bool",
            Ty::Num => "f64",
            Ty::El => "El",
            Ty::OptEl => "Option<El>",
            Ty::ArrEl => "Vec<El>",
            Ty::Arr2El => "Vec<Vec<El>>",
            Ty::ArrStr => "Vec<String>",
        }
    }
    fn ts(self) -> (&'static str, bool) {
        match self {
            Ty::Str => ("string", false),
            Ty::OptStr => ("string", true),
            Ty::Bool => ("boolean", false),
            Ty::Num => ("number", false),
            Ty::El => ("HTMLElement", false),
            Ty::OptEl => ("HTMLElement", true),
            Ty::ArrEl => ("HTMLElement[]", false),
            Ty::Arr2El => ("HTMLElement[][]", false),
            Ty::ArrStr => ("string[]", false),
        }
    }
    /// Expression converting a Rust value `v` of this type to a JsValue.
    fn to_js(self, v: &str) -> String {
        match self {
            Ty::Str => format!("JsValue::from_str(&{v})"),
            Ty::OptStr => format!("match &{v} {{ Some(s) => JsValue::from_str(s), None => JsValue::UNDEFINED }}"),
            Ty::Bool => format!("JsValue::from_bool({v})"),
            Ty::Num => format!("JsValue::from_f64({v})"),
            Ty::El => format!("JsValue::from(&{v})"),
            Ty::OptEl => format!("match &{v} {{ Some(e) => JsValue::from(e), None => JsValue::UNDEFINED }}"),
            Ty::ArrEl => format!("{v}.iter().map(JsValue::from).collect::<js_sys::Array>().into()"),
            Ty::Arr2El => format!("{v}.iter().map(|r| JsValue::from(r.iter().map(JsValue::from).collect::<js_sys::Array>())).collect::<js_sys::Array>().into()"),
            Ty::ArrStr => format!("{v}.iter().map(|s| JsValue::from_str(s)).collect::<js_sys::Array>().into()"),
        }
    }
}

struct Func {
    name: &'static str,
    args: &'static [(&'static str, Ty)],
    /// Extra returns besides `root`; element or string.
    rets: &'static [(&'static str, Ty)],
}

use Ty::*;

/// The whole presentation vocabulary. Keep groups small and names regular:
/// `cont*` lays out, `leaf*` shows one thing, `input*` collects, `page*` is a
/// screen-level frame.
#[rustfmt::skip]
const FUNCS: &[Func] = &[
    // ---- page frame
    Func { name: "pageMain", args: &[("crumbs", ArrEl), ("status", El), ("bar", OptEl), ("body", El), ("footer", Str), ("footerLinkText", Str), ("footerLinkHref", Str)], rets: &[] },
    // Which state of the law the page shows: a date, and bills to apply.
    Func { name: "contViewBar", args: &[("dateLabel", Str), ("date", El), ("billsLabel", Str), ("bills", ArrEl), ("summary", Str), ("detail", OptStr), ("warning", OptStr)], rets: &[] },
    Func { name: "inputCheck", args: &[("label", Str), ("checked", Bool)], rets: &[("input", El)] },
    Func { name: "pageTitle", args: &[("title", Str), ("subtitle", OptEl)], rets: &[] },
    Func { name: "contSection", args: &[("title", Str), ("body", El)], rets: &[] },
    Func { name: "contPar", args: &[("children", ArrEl)], rets: &[] },
    Func { name: "contStack", args: &[("children", ArrEl)], rets: &[] },
    Func { name: "contInline", args: &[("children", ArrEl)], rets: &[] },
    // A column of controls that keep their natural width (contStack stretches).
    Func { name: "contControlGroup", args: &[("children", ArrEl)], rets: &[] },
    // ---- text and links
    Func { name: "leafText", args: &[("text", Str)], rets: &[] },
    Func { name: "leafNote", args: &[("text", Str)], rets: &[] },
    Func { name: "leafLink", args: &[("text", Str), ("href", Str), ("title", OptStr)], rets: &[] },
    Func { name: "leafTermLink", args: &[("text", Str), ("href", Str), ("title", Str)], rets: &[] },
    Func { name: "leafAnchor", args: &[("href", Str)], rets: &[] },
    Func { name: "leafPill", args: &[("text", Str), ("title", OptStr)], rets: &[] },
    Func { name: "leafPillLink", args: &[("text", Str), ("href", Str)], rets: &[] },
    // A term wherever it appears (declaration page, form question, lists): the source term linked to
    // its definition, translation, status and citation. status: defined, open, delegated, external.
    // note says what the status means for the reader (who decides the term, why it is asked directly).
    Func { name: "leafTermCard", args: &[("term", Str), ("translation", OptStr), ("href", Str), ("status", Str), ("statusLabel", Str), ("cite", OptEl), ("note", OptStr)], rets: &[] },
    Func { name: "leafCodeInline", args: &[("text", Str)], rets: &[] },
    Func { name: "leafCodeBlock", args: &[("children", ArrEl)], rets: &[] },
    Func { name: "leafPre", args: &[("text", Str)], rets: &[] },
    // ---- buttons
    Func { name: "inputButton", args: &[("text", Str), ("primary", Bool)], rets: &[] },
    // status: cited (count own declarations), covered (an ancestor is cited), partial (descendants are), none
    Func { name: "inputProvisionButton", args: &[("status", Str), ("count", Num), ("path", Str), ("labelLean", Str), ("labelUnencoded", Str)], rets: &[] },
    Func { name: "leafActionLink", args: &[("text", Str), ("href", Str)], rets: &[] },
    // ---- data display
    Func { name: "leafCoverageBar", args: &[("cited", Num), ("covered", Num), ("partial", Num), ("none", Num), ("title", Str)], rets: &[] },
    Func { name: "leafStatusDot", args: &[("status", Str)], rets: &[] },
    Func { name: "contTable", args: &[("headers", ArrStr), ("rows", Arr2El)], rets: &[] },
    Func { name: "contMetaGrid", args: &[("labels", ArrStr), ("values", ArrEl)], rets: &[] },
    Func { name: "contLinkList", args: &[("hrefs", ArrStr), ("texts", ArrStr), ("notes", ArrStr), ("pillTexts", ArrStr), ("pillHrefs", ArrStr)], rets: &[] },
    // ---- statute
    Func { name: "contTocNode", args: &[("label", El), ("children", ArrEl), ("container", Bool)], rets: &[] },
    Func { name: "contTocRoot", args: &[("children", ArrEl)], rets: &[] },
    Func { name: "contStatuteElement", args: &[("status", Str), ("id", OptStr), ("button", OptEl), ("title", OptStr), ("text", OptEl), ("anchor", OptEl), ("panel", OptEl), ("children", ArrEl)], rets: &[] },
    Func { name: "contLeanPanel", args: &[], rets: &[] },
    Func { name: "contDeclCard", args: &[("header", ArrEl), ("body", El)], rets: &[] },
    // ---- graph
    Func { name: "leafDepGraph", args: &[("depLabels", ArrStr), ("depHrefs", ArrStr), ("center", Str), ("centerHref", Str), ("usedLabels", ArrStr), ("usedHrefs", ArrStr)], rets: &[] },
    // ---- forms
    // terms: the leafTermCards of terms this input alone decides; source: where the input is declared.
    Func { name: "contFormField", args: &[("name", Str), ("doc", OptStr), ("terms", ArrEl), ("source", OptEl), ("control", El), ("path", Str)], rets: &[] },
    Func { name: "inputSelect", args: &[("values", ArrStr), ("labels", ArrStr), ("unknownLabel", OptStr)], rets: &[] },
    Func { name: "inputText", args: &[("kind", Str), ("placeholder", OptStr), ("value", OptStr), ("size", Num)], rets: &[] },
    Func { name: "inputTextArea", args: &[("placeholder", Str), ("rows", Num)], rets: &[] },
    Func { name: "contFieldset", args: &[("legend", Str), ("tag", OptStr), ("doc", OptStr), ("children", ArrEl), ("path", Str)], rets: &[] },
    Func { name: "contListEditor", args: &[("addLabel", Str)], rets: &[("items", El), ("add", El)] },
    Func { name: "contListRow", args: &[("removeLabel", Str), ("body", El)], rets: &[("remove", El)] },
    Func { name: "leafResultBox", args: &[("state", Str), ("title", Str), ("lines", ArrEl)], rets: &[] },
    Func { name: "classNeeded", args: &[], rets: &[("value", Str)] },
    Func { name: "classHidden", args: &[], rets: &[("value", Str)] },
    Func { name: "classChatLog", args: &[], rets: &[("value", Str)] },
    // ---- chat
    Func { name: "contChat", args: &[("controls", ArrEl), ("log", El), ("input", El), ("send", El), ("status", El)], rets: &[] },
    Func { name: "leafChatMessage", args: &[("role", Str), ("who", Str), ("body", El)], rets: &[] },
    Func { name: "leafChatToolNote", args: &[("text", Str)], rets: &[] },
    Func { name: "leafLabelled", args: &[("label", Str), ("control", El)], rets: &[] },
];

fn pascal(s: &str) -> String {
    let mut out = String::new();
    let mut up = true;
    for c in s.chars() {
        if c == '_' {
            up = true;
        } else if up {
            out.extend(c.to_uppercase());
            up = false;
        } else {
            out.push(c);
        }
    }
    out
}

fn snake(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_uppercase() {
            out.push('_');
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn main() {
    let mut rs = String::from("// Generated by build.rs from FUNCS; do not edit.\n\n");
    let mut ts = String::from("// Generated by crates/explorer/build.rs from FUNCS; do not edit.\n// The Rust application calls these through window.horeiPresentation.\ndeclare type Presentation = {\n");
    for f in FUNCS {
        let p = pascal(f.name);
        // Rust args struct
        writeln!(rs, "pub struct {p}Args {{").unwrap();
        for (a, t) in f.args {
            writeln!(rs, "    pub {}: {},", snake(a), t.rust()).unwrap();
        }
        rs.push_str("}\n");
        writeln!(rs, "pub struct {p}Ret {{").unwrap();
        if !f.rets.iter().any(|(n, _)| *n == "value") {
            rs.push_str("    pub root: El,\n");
        }
        for (r, t) in f.rets {
            writeln!(rs, "    pub {}: {},", snake(r), t.rust()).unwrap();
        }
        rs.push_str("}\n");
        writeln!(
            rs,
            "#[allow(unused_variables)]\npub fn {}(args: {p}Args) -> {p}Ret {{",
            snake(f.name)
        )
        .unwrap();
        rs.push_str("    let obj = js_sys::Object::new();\n");
        for (a, t) in f.args {
            writeln!(
                rs,
                "    js_set(&obj, \"{a}\", {});",
                t.to_js(&format!("args.{}", snake(a)))
            )
            .unwrap();
        }
        writeln!(rs, "    let ret = js_present(\"{}\", &obj);", f.name).unwrap();
        writeln!(rs, "    {p}Ret {{").unwrap();
        if !f.rets.iter().any(|(n, _)| *n == "value") {
            rs.push_str("        root: js_get_el(&ret, \"root\"),\n");
        }
        for (r, t) in f.rets {
            match t {
                Ty::El => writeln!(rs, "        {}: js_get_el(&ret, \"{r}\"),", snake(r)).unwrap(),
                Ty::Str => {
                    writeln!(rs, "        {}: js_get_str(&ret, \"{r}\"),", snake(r)).unwrap()
                }
                _ => panic!("return {r} of {} must be an element or a string", f.name),
            }
        }
        rs.push_str("    }\n}\n\n");
        // TS
        let args: Vec<String> = f
            .args
            .iter()
            .map(|(a, t)| {
                let (ty, opt) = t.ts();
                format!("{a}{}: {ty}", if opt { "?" } else { "" })
            })
            .collect();
        let mut rets: Vec<String> = Vec::new();
        if !f.rets.iter().any(|(n, _)| *n == "value") {
            rets.push("root: HTMLElement".into());
        }
        for (r, t) in f.rets {
            rets.push(format!("{r}: {}", t.ts().0));
        }
        writeln!(
            ts,
            "  {}: (args: {{ {} }}) => {{ {} }};",
            f.name,
            args.join(", "),
            rets.join(", ")
        )
        .unwrap();
    }
    ts.push_str("};\n");

    let out = std::env::var("OUT_DIR").unwrap();
    std::fs::write(Path::new(&out).join("style_export.rs"), &rs).unwrap();
    std::fs::write(Path::new(&out).join("style_export.d.ts"), &ts).unwrap();
    // Best effort: keep the committed declaration current when the tree is writable.
    let site = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap())
        .join("../../site/style_export.d.ts");
    if std::fs::read_to_string(&site).ok().as_deref() != Some(ts.as_str()) {
        let _ = std::fs::write(&site, &ts);
    }
    println!("cargo:rerun-if-changed=build.rs");
}
