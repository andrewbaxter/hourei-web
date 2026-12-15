pub mod style_export {
    use {
        super::{
            El,
            js_get_el,
            js_get_str,
            js_present,
            js_set,
        },
        wasm_bindgen::JsValue,
    };

    include!(concat!(env!("OUT_DIR"), "/style_export.rs"));
}

use {
    std::cell::RefCell,
    wasm_bindgen::{
        JsCast,
        prelude::*,
    },
};

thread_local!{
    pub static PAGE_CLOSURES: RefCell<Vec<Listener>> = const {
        RefCell::new(Vec::new())
    };
    pub static LAST_PAGE_CLOSURES: RefCell<Vec<Listener>> = const {
        RefCell::new(Vec::new())
    };
    pub static APP_CLOSURES: RefCell<Vec<Listener>> = const {
        RefCell::new(Vec::new())
    };
}

pub fn document() -> web_sys::Document {
    return window().document().expect("document");
}

pub type El = web_sys::Element;

pub fn error_text(e: &JsValue) -> String {
    if let Some(s) = e.as_string() {
        return s;
    }
    if let Some(err) = e.dyn_ref::<js_sys::Error>() {
        return String::from(err.message());
    }
    format!("{e:?}")
}

pub async fn fetch_range(
    url: &str,
    start: u64,
    end: u64,
    cache: Option<&web_sys::Cache>,
) -> Result<Vec<u8>, JsValue> {
    let key = format!("{url}?bytes={start}-{end}");
    if let Some(c) = cache {
        if let Ok(hit) = wasm_bindgen_futures::JsFuture::from(c.match_with_str(&key)).await {
            if let Ok(resp) = hit.dyn_into::<web_sys::Response>() {
                if let Ok(bytes) = response_bytes(&resp).await {
                    return Ok(bytes);
                }
            }
        }
    }
    let headers = web_sys::Headers::new()?;
    headers.set("Range", &format!("bytes={start}-{}", end.saturating_sub(1)))?;
    let init = web_sys::RequestInit::new();
    init.set_headers_headers(&headers);
    let req = web_sys::Request::new_with_str_and_init(url, &init)?;
    let resp: web_sys::Response =
        wasm_bindgen_futures::JsFuture::from(window().fetch_with_request(&req)).await?.dyn_into()?;
    let mut bytes = match resp.status() {
        206 => response_bytes(&resp).await?,
        200 => {
            let all = response_bytes(&resp).await?;
            all
                .get(start as usize .. end as usize)
                .ok_or_else(|| JsValue::from_str(&format!("{url} is shorter than {end} bytes")))?
                .to_vec()
        },
        s => return Err(JsValue::from_str(&format!("{s} {url}"))),
    };
    if bytes.len() as u64 != end - start {
        return Err(JsValue::from_str(&format!("{url}: asked for {} bytes, got {}", end - start, bytes.len())));
    }
    if let Some(c) = cache {
        if let Ok(r) = web_sys::Response::new_with_opt_u8_array(Some(&mut bytes)) {
            let _ = wasm_bindgen_futures::JsFuture::from(c.put_with_str(&key, &r)).await;
        }
    }
    return Ok(bytes);
}

pub async fn fetch_text(url: &str) -> Result<String, JsValue> {
    let resp = wasm_bindgen_futures::JsFuture::from(window().fetch_with_str(url)).await?;
    let resp: web_sys::Response = resp.dyn_into()?;
    if !resp.ok() {
        return Err(JsValue::from_str(&format!("{} {}", resp.status(), url)));
    }
    let text = wasm_bindgen_futures::JsFuture::from(resp.text()?).await?;
    return Ok(text.as_string().unwrap_or_default());
}

pub fn focus_end(el: &El) {
    if let Some(i) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        let _ = i.focus();
        let n = i.value().chars().count() as u32;
        let _ = i.set_selection_range(n, n);
    }
}

pub fn input_value(el: &El) -> String {
    if let Some(i) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        return i.value();
    }
    if let Some(s) = el.dyn_ref::<web_sys::HtmlSelectElement>() {
        return s.value();
    }
    if let Some(t) = el.dyn_ref::<web_sys::HtmlTextAreaElement>() {
        return t.value();
    }
    return String::new();
}

pub fn js_get(obj: &JsValue, key: &str) -> JsValue {
    return js_sys::Reflect::get(obj, &JsValue::from_str(key)).expect("get");
}

pub fn js_get_el(obj: &JsValue, key: &str) -> El {
    return js_get(obj, key)
        .dyn_into::<El>()
        .unwrap_or_else(|v| panic!("presentation returned non-element for {key}: {v:?}"));
}

pub fn js_get_str(obj: &JsValue, key: &str) -> String {
    return js_get(obj, key).as_string().unwrap_or_else(|| panic!("presentation returned non-string for {key}"));
}

pub fn js_present(name: &str, args: &js_sys::Object) -> JsValue {
    let pres = js_get(&window(), "horeiPresentation");
    let f =
        js_get(&pres, name)
            .dyn_into::<js_sys::Function>()
            .unwrap_or_else(|_| panic!("presentation has no component {name}"));
    return f.call1(&pres, args).unwrap_or_else(|e| panic!("presentation.{name} threw: {e:?}"));
}

pub fn js_set(obj: &js_sys::Object, key: &str, v: JsValue) {
    js_sys::Reflect::set(obj, &JsValue::from_str(key), &v).expect("set");
}

pub type Listener = Closure<dyn FnMut(web_sys::Event)>;

pub fn local_get(key: &str) -> Option<String> {
    return window().local_storage().ok().flatten().and_then(|s| s.get_item(key).ok().flatten());
}

pub fn local_set(key: &str, value: Option<&str>) {
    if let Some(s) = window().local_storage().ok().flatten() {
        let _ = match value {
            Some(v) => s.set_item(key, v),
            None => s.remove_item(key),
        };
    }
}

pub fn locale_en() -> bool {
    return window().navigator().language().map(|l| l.to_lowercase().starts_with("en")).unwrap_or(false);
}

pub fn on(target: &El, event: &str, f: impl FnMut(web_sys::Event) + 'static) {
    let c = Listener::new(f);
    target.add_event_listener_with_callback(event, c.as_ref().unchecked_ref()).expect("listener");
    PAGE_CLOSURES.with(|v| v.borrow_mut().push(c));
}

async fn response_bytes(resp: &web_sys::Response) -> Result<Vec<u8>, JsValue> {
    let buf = wasm_bindgen_futures::JsFuture::from(resp.array_buffer()?).await?;
    return Ok(js_sys::Uint8Array::new(&buf).to_vec());
}

pub fn set_class(el: &El, class: &str, on: bool) {
    let _ = if on {
        el.class_list().add_1(class)
    } else {
        el.class_list().remove_1(class)
    };
}

pub fn set_hash_quietly(hash: &str, push: bool) {
    let Ok(history) = window().history() else {
        return;
    };
    let url = format!("{}{hash}", window().location().href().unwrap_or_default().split('#').next().unwrap_or(""));
    let _ = if push {
        history.push_state_with_url(&JsValue::NULL, "", Some(&url))
    } else {
        history.replace_state_with_url(&JsValue::NULL, "", Some(&url))
    };
}

pub fn set_hidden(el: &El, hidden: bool) {
    let class = style_export::class_hidden(style_export::ClassHiddenArgs {}).value;
    let _ = if hidden {
        el.class_list().add_1(&class)
    } else {
        el.class_list().remove_1(&class)
    };
}

pub fn set_input_value(el: &El, value: &str) {
    if let Some(i) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        i.set_value(value);
    } else if let Some(s) = el.dyn_ref::<web_sys::HtmlSelectElement>() {
        s.set_value(value);
    } else if let Some(t) = el.dyn_ref::<web_sys::HtmlTextAreaElement>() {
        t.set_value(value);
    }
}

pub fn window() -> web_sys::Window {
    return web_sys::window().expect("window");
}
