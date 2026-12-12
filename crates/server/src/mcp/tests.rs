use {
    crate::{
        content::Content,
        testdata,
    },
    horei_site::{
        publish::publish,
        store::Store,
    },
    super::*,
};

async fn call(content: &Content, name: &str, args: Json) -> Json {
    let version = content.current().unwrap();
    let s = Service {
        files: &content.files,
        version: &version,
    };
    let r = s.handle(&json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": name,
            "arguments": args
        }
    })).await.unwrap();
    let r: Json = serde_json::from_str(r.get()).unwrap();
    if r["result"]["isError"] == true {
        return json!({
            "error": r["result"]["content"][0]["text"]
        });
    }
    let structured = r["result"]["structuredContent"].clone();
    assert_eq!(r["result"]["content"], json!([]), "results are structured content only");
    return structured;
}

async fn content() -> Content {
    let root = testdata::tempdir("mcp");
    testdata::write(&root.join("data"), 256);
    let bucket = root.join("bucket");
    let store = Store::parse(bucket.to_str().unwrap()).unwrap();
    publish(&store, &root.join("data"), "commit", 3).await.unwrap();
    let content = Content::new(Store::parse(bucket.to_str().unwrap()).unwrap());
    content.start().await.unwrap();
    assert!(content.current().is_some(), "{:?}", content.status());
    return content;
}

#[tokio::test]
async fn declarations_and_rules_come_from_their_pages() {
    let content = content().await;
    let d = call(&content, "get_declaration", json!({
        "name": "«銀行法».«g»",
        "at": "1999-01-01"
    })).await;
    assert_eq!(d["name"], "«銀行法».«g»");
    assert_eq!(d["usedBy"], json!(["«銀行法».«f»"]));
    let d = call(&content, "get_declaration", json!({
        "name": "«銀行法».«f»",
        "at": "1999-01-01"
    })).await;
    assert_eq!(d["citation"]["law_id"], "L1");
    assert_eq!(d["citation"]["path"], "2");
    let missing = call(&content, "get_declaration", json!({
        "name": "«銀行法».«none»"
    })).await;
    assert!(missing["error"].as_str().unwrap().contains("unknown declaration"), "{missing}");
    let rules = call(&content, "list_rules", json!({
        "at": "1999-01-01"
    })).await;
    let names: Vec<&str> = rules["rules"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["«銀行法».«f»", "«銀行法».«g»"]);
    assert_eq!(rules["total"], 2);
    assert_eq!(rules["rules"][0]["provision"], json!({
        "law_id": "L1",
        "path": "2"
    }));
    let cited = call(&content, "list_rules", json!({
        "law_id": "L1",
        "offset": 0,
        "limit": 5
    })).await;
    assert_eq!(cited["total"], 1, "{cited}");
    assert_eq!(cited["rules"][0]["name"], "«銀行法».«f»");
    let second = call(&content, "list_rules", json!({
        "offset": 1,
        "limit": 1
    })).await;
    assert_eq!(second["rules"].as_array().unwrap().len(), 1);
    assert_eq!(second["rules"][0]["name"], "«銀行法».«g»");
    let p = call(&content, "get_provision", json!({
        "law_id": "L1",
        "path": "2",
        "depth": 0
    })).await;
    assert_eq!(p["declarations"][0]["name"], "«銀行法».«f»");
    assert_eq!(p["declarations"][0]["evaluable"], true);
    assert!(p["element"].get("children").is_none());
    let unknown = call(&content, "get_provision", json!({
        "law_id": "../index",
        "path": "1"
    })).await;
    assert!(unknown["error"].as_str().unwrap().contains("unknown law"), "{unknown}");
}

#[tokio::test]
async fn evaluation_loads_the_closure_of_the_selected_state() {
    let content = content().await;
    let eval = async |at: &str, x: bool| {
        return call(&content, "evaluate", json!({
            "rule": "«銀行法».«f»",
            "inputs": {
                "x": {
                    "bool": x
                }
            },
            "at": at
        })).await;
    };
    let before = eval("1999-01-01", true).await;
    assert_eq!(before["value"], json!({
        "bool": true
    }), "{before}");
    assert!(before["consulted"].as_array().unwrap().contains(&json!("«銀行法».«g»")), "{before}");
    let after = eval("2001-01-01", true).await;
    assert_eq!(after["value"], json!({
        "bool": false
    }), "{after}");
    let form = call(&content, "get_form", json!({
        "rule": "«銀行法».«f»"
    })).await;
    assert_eq!(form[0]["name"], "x", "{form}");
    let views = call(&content, "list_views", json!({ })).await;
    assert_eq!(views["amendments"][0]["changed"], json!(["«銀行法».«f»"]), "{views}");
}

#[tokio::test]
async fn resources_list_and_read_laws() {
    let content = content().await;
    let version = content.current().unwrap();
    let s = Service {
        files: &content.files,
        version: &version,
    };
    let r = s.handle(&json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "resources/list"
    })).await.unwrap();
    let r: Json = serde_json::from_str(r.get()).unwrap();
    assert_eq!(r["result"]["resources"][0]["uri"], "horei://law/L1");
    assert_eq!(r["result"]["resources"][0]["description"], "昭和五十六年法律第五十九号 (r)");
    let r = s.handle(&json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "resources/read",
        "params": {
            "uri": "horei://law/L1"
        }
    })).await.unwrap();
    let r: Json = serde_json::from_str(r.get()).unwrap();
    let law: Json = serde_json::from_str(r["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(law, testdata::law());
    let r = s.handle(&json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "resources/read",
        "params": {
            "uri": "horei://law/L2"
        }
    })).await.unwrap();
    let r: Json = serde_json::from_str(r.get()).unwrap();
    assert_eq!(r["error"]["code"], -32002);
}

#[tokio::test]
async fn search_uses_the_index_within_a_scope() {
    let content = content().await;
    let hits = call(&content, "search", json!({
        "query": "第2条"
    })).await;
    assert_eq!(hits.as_array().unwrap().len(), 1, "{hits}");
    assert_eq!(hits[0]["path"], "2");
    assert_eq!(hits[0]["match"], "name");
    let hits = call(&content, "search", json!({
        "query": "この法律"
    })).await;
    assert_eq!(hits.as_array().unwrap().len(), 2, "{hits}");
    let hits = call(&content, "search", json!({
        "query": "この法律",
        "law_id": "L1",
        "path": "2"
    })).await;
    assert_eq!(hits.as_array().unwrap().len(), 1, "{hits}");
    assert_eq!(hits[0]["path"], "2/1");
    assert_eq!(hits[0]["context"], "銀行法 › 第二条　（定義等）");
}
