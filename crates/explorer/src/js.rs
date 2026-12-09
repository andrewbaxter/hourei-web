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

pub async fn fetch_text(url: &str) -> Result<String, JsValue> {
    let resp = wasm_bindgen_futures::JsFuture::from(window().fetch_with_str(url)).await?;
    let resp: web_sys::Response = resp.dyn_into()?;
    if !resp.ok() {
        return Err(JsValue::from_str(&format!("{} {}", resp.status(), url)));
    }
    let text = wasm_bindgen_futures::JsFuture::from(resp.text()?).await?;
    return Ok(text.as_string().unwrap_or_default());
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

pub fn locale_en() -> bool {
    return window().navigator().language().map(|l| l.to_lowercase().starts_with("en")).unwrap_or(false);
}

pub fn on(target: &El, event: &str, f: impl FnMut(web_sys::Event) + 'static) {
    let c = Listener::new(f);
    target.add_event_listener_with_callback(event, c.as_ref().unchecked_ref()).expect("listener");
    PAGE_CLOSURES.with(|v| v.borrow_mut().push(c));
}

pub fn session_get(key: &str) -> Option<String> {
    return window().session_storage().ok().flatten().and_then(|s| s.get_item(key).ok().flatten());
}

pub fn set_class(el: &El, class: &str, on: bool) {
    let _ = if on {
        el.class_list().add_1(class)
    } else {
        el.class_list().remove_1(class)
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

pub fn window() -> web_sys::Window {
    return web_sys::window().expect("window");
}
