//! Interop with `site/style.js`. The generated `style_export` module holds one
//! Rust function per presentation component; everything else here is the small
//! amount of DOM plumbing the application needs (events, fetch, storage).

use std::cell::RefCell;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

pub type El = web_sys::Element;

pub mod style_export {
    use super::{js_get_el, js_get_str, js_present, js_set, El};
    use wasm_bindgen::JsValue;
    include!(concat!(env!("OUT_DIR"), "/style_export.rs"));
}

pub fn window() -> web_sys::Window {
    web_sys::window().expect("window")
}

pub fn document() -> web_sys::Document {
    window().document().expect("document")
}

pub fn js_set(obj: &js_sys::Object, key: &str, v: JsValue) {
    js_sys::Reflect::set(obj, &JsValue::from_str(key), &v).expect("set");
}

pub fn js_get(obj: &JsValue, key: &str) -> JsValue {
    js_sys::Reflect::get(obj, &JsValue::from_str(key)).expect("get")
}

pub fn js_get_el(obj: &JsValue, key: &str) -> El {
    js_get(obj, key)
        .dyn_into::<El>()
        .unwrap_or_else(|v| panic!("presentation returned non-element for {key}: {v:?}"))
}

pub fn js_get_str(obj: &JsValue, key: &str) -> String {
    js_get(obj, key)
        .as_string()
        .unwrap_or_else(|| panic!("presentation returned non-string for {key}"))
}

/// Call `window.horeiPresentation.<name>(args)`.
pub fn js_present(name: &str, args: &js_sys::Object) -> JsValue {
    let pres = js_get(&window(), "horeiPresentation");
    let f = js_get(&pres, name)
        .dyn_into::<js_sys::Function>()
        .unwrap_or_else(|_| panic!("presentation has no component {name}"));
    f.call1(&pres, args)
        .unwrap_or_else(|e| panic!("presentation.{name} threw: {e:?}"))
}

type Listener = Closure<dyn FnMut(web_sys::Event)>;

thread_local! {
    /// Closures attached during the current page; dropped when the page changes.
    static PAGE_CLOSURES: RefCell<Vec<Listener>> = const { RefCell::new(Vec::new()) };
    static LAST_PAGE_CLOSURES: RefCell<Vec<Listener>> = const { RefCell::new(Vec::new()) };
    /// Closures that live as long as the app.
    static APP_CLOSURES: RefCell<Vec<Listener>> = const { RefCell::new(Vec::new()) };
}

pub fn clear_page_closures() {
    // The previous page's closures outlive it by one page: a control that
    // navigates is still running its handler, and may get one more event
    // (a date input reports a change as it is removed).
    let old = PAGE_CLOSURES.with(|c| std::mem::take(&mut *c.borrow_mut()));
    LAST_PAGE_CLOSURES.with(|c| *c.borrow_mut() = old);
}

/// Attach a listener whose closure lives until the next page.
pub fn on(target: &El, event: &str, f: impl FnMut(web_sys::Event) + 'static) {
    let c = Listener::new(f);
    target
        .add_event_listener_with_callback(event, c.as_ref().unchecked_ref())
        .expect("listener");
    PAGE_CLOSURES.with(|v| v.borrow_mut().push(c));
}

/// Attach a listener for the lifetime of the app (e.g. hashchange).
pub fn on_app(target: &web_sys::EventTarget, event: &str, f: impl FnMut(web_sys::Event) + 'static) {
    let c = Listener::new(f);
    target
        .add_event_listener_with_callback(event, c.as_ref().unchecked_ref())
        .expect("listener");
    APP_CLOSURES.with(|v| v.borrow_mut().push(c));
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
    String::new()
}

pub fn set_input_value(el: &El, v: &str) {
    if let Some(i) = el.dyn_ref::<web_sys::HtmlInputElement>() {
        i.set_value(v);
    } else if let Some(s) = el.dyn_ref::<web_sys::HtmlSelectElement>() {
        s.set_value(v);
    } else if let Some(t) = el.dyn_ref::<web_sys::HtmlTextAreaElement>() {
        t.set_value(v);
    }
}

pub fn set_hidden(el: &El, hidden: bool) {
    let class = style_export::class_hidden(style_export::ClassHiddenArgs {}).value;
    let _ = if hidden {
        el.class_list().add_1(&class)
    } else {
        el.class_list().remove_1(&class)
    };
}

pub fn set_class(el: &El, class: &str, on: bool) {
    let _ = if on {
        el.class_list().add_1(class)
    } else {
        el.class_list().remove_1(class)
    };
}

pub fn text_node(s: &str) -> El {
    // A span so everything the app passes around is an Element.
    style_export::leaf_text(style_export::LeafTextArgs {
        text: s.to_string(),
    })
    .root
}

/// Wait `ms` milliseconds.
pub async fn sleep_ms(ms: i32) {
    let p = js_sys::Promise::new(&mut |resolve, _| {
        window()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms)
            .expect("setTimeout");
    });
    wasm_bindgen_futures::JsFuture::from(p)
        .await
        .expect("a timer promise only resolves");
}

/// An error from JS (or our own string errors) as readable text.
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
    Ok(text.as_string().unwrap_or_default())
}

pub fn session_get(key: &str) -> Option<String> {
    window()
        .session_storage()
        .ok()
        .flatten()
        .and_then(|s| s.get_item(key).ok().flatten())
}

pub fn locale_en() -> bool {
    window()
        .navigator()
        .language()
        .map(|l| l.to_lowercase().starts_with("en"))
        .unwrap_or(false)
}

pub fn hash() -> String {
    window().location().hash().unwrap_or_default()
}

pub fn href_base() -> String {
    window()
        .location()
        .href()
        .unwrap_or_default()
        .split('#')
        .next()
        .unwrap_or("")
        .to_string()
}
