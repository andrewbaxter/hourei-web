use {
    horei_api::{
        Decl,
        DeclExport,
        Export,
        Expr,
        Instrument,
        Param,
        Provision,
        SourceKind,
        Ty,
        View,
    },
    serde_json::json,
    std::path::Path,
};

pub const VIEW: &str = "令和六年改正";

fn decl(name: &str, body: Expr, deps: &[&str], source: &str, path: Option<&str>) -> DeclExport {
    return DeclExport {
        applies: None,
        defaulted: vec![],
        defines: vec![],
        deps: deps.iter().map(|d| d.to_string()).collect(),
        doc: Some(format!("doc of {name}")),
        entity: false,
        invariant: false,
        ir: Some(Decl::Function {
            params: vec![Param {
                name: "x".into(),
                ty: Ty::Bool,
            }],
            ret: Ty::Bool,
            body: body,
        }),
        ir_error: None,
        kind: "def".into(),
        module: "Law.L1".into(),
        name: name.into(),
        party: false,
        parents: vec![],
        situation: false,
        provision: path.map(|p| Provision {
            instrument: instrument(),
            article: p.into(),
            paragraph: None,
            item: None,
            subitems: vec![],
        }),
        range: None,
        source: Some(source.into()),
        term: None,
        type_: "Bool → Bool".into(),
    };
}

pub fn export() -> Export {
    let var = || Expr::Var { name: "x".into() };
    let inner = decl("«銀行法».«g»", var(), &[], "def «g» (x : Bool) := x", None);
    let outer = decl("«銀行法».«f»", Expr::Call {
        fn_: "«銀行法».«g»".into(),
        args: vec![var()],
    }, &["«銀行法».«g»"], "def «f» (x : Bool) := «g» x", Some("2"));
    let amended =
        decl("«銀行法».«f»", Expr::Not { operand: Box::new(var()) }, &[], "def «f» (x : Bool) := ¬x", Some("2"));
    return Export {
        instruments: vec![instrument()],
        decls: vec![inner, outer],
        views: vec![View {
            id: VIEW.into(),
            source: "X".into(),
            title: "改正".into(),
            date: Some("2000-01-01".into()),
            decls: vec![amended],
            instruments: vec![instrument()],
            members: vec![VIEW.into()],
            combines: vec![],
            removed: vec![],
            failed: vec![],
            vectors: vec![],
        }],
        ..Export::default()
    };
}

fn instrument() -> Instrument {
    return Instrument {
        kind: SourceKind::Act,
        law_id: "L1".into(),
        revision_id: "r".into(),
        title: "銀行法".into(),
    };
}

pub fn law() -> serde_json::Value {
    return json!({
        "law_id": "L1",
        "title": "銀行法",
        "law_num": "昭和五十六年法律第五十九号",
        "revision_id": "r",
        "root": {
            "tag": "LawBody",
            "title": "銀行法",
            "children":[{
                "tag": "Article",
                "path": "1",
                "title": "第一条",
                "caption": "（目的）",
                "children":[{
                    "tag": "Paragraph",
                    "path": "1/1",
                    "text": "この法律は、銀行の業務の公共性にかんがみ、信用を維持する。"
                }]
            }, {
                "tag": "Article",
                "path": "2",
                "title": "第二条",
                "caption": "（定義等）",
                "decls":["«銀行法».«f»"],
                "children":[{
                    "tag": "Paragraph",
                    "path": "2/1",
                    "text": "この法律において「銀行」とは、内閣総理大臣の免許を受けた者をいう。"
                }]
            },]
        }
    });
}

pub fn tempdir(name: &str) -> std::path::PathBuf {
    let p =
        std
        ::env
        ::temp_dir().join(
            format!(
                "horei-server-{name}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
            ),
        );
    std::fs::create_dir_all(&p).unwrap();
    return p;
}

pub fn write(out: &Path, pages: usize) {
    let export = export();
    let dir = |out: &Path, export: &Export| {
        std::fs::create_dir_all(out.join("law")).unwrap();
        let law = law();
        std::fs::write(out.join("law/L1.json"), serde_json::to_vec(&law).unwrap()).unwrap();
        std::fs::write(out.join("index.json"), serde_json::to_vec(&json!({
            "instruments":[{
                "law_id": "L1",
                "law_num": law["law_num"],
                "revision_id": "r",
                "title": "銀行法"
            }],
            "views": export.views.iter().map(|v| json!({
                "id": v.id,
                "changed_decls": v.decls.iter().map(|d| &d.name).collect::< Vec < _ >>()
            })).collect::< Vec < _ >>()
        })).unwrap()).unwrap();
        horei_search::write::build(std::slice::from_ref(&law), export).write(out).unwrap();
        horei_search::decls::build_with(export, &horei_eval::facts(&export.decls), pages).write(out).unwrap();
    };
    dir(out, &export);
    dir(&out.join("view").join(VIEW), &export.view(VIEW).unwrap());
    std::fs::write(out.join("outline.json"), serde_json::to_vec(&export.outline()).unwrap()).unwrap();
    std::fs::write(out.join("format.json"), serde_json::to_vec(&json!({
        "siteVersion": horei_api:: SITE_VERSION
    })).unwrap()).unwrap();
}
