//! Browser persistence (`SaveStore` over `localStorage`) and lightweight DOM `HudOverlay` helper (Faz T7).

use serde::de::DeserializeOwned;
use serde::Serialize;
use wasm_bindgen::JsCast;

/// Namespaced JSON key-value persistence backed by browser `localStorage`.
#[derive(Debug, Clone)]
pub struct SaveStore {
    prefix: String,
}

impl SaveStore {
    pub fn new(namespace: &str) -> Self {
        Self {
            prefix: format!("p3ge:{namespace}:"),
        }
    }

    fn full_key(&self, key: &str) -> String {
        format!("{}{}", self.prefix, key)
    }

    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }

    pub fn save_raw(&self, key: &str, value: &str) -> bool {
        Self::storage()
            .and_then(|s| s.set_item(&self.full_key(key), value).ok())
            .is_some()
    }

    pub fn load_raw(&self, key: &str) -> Option<String> {
        Self::storage()?.get_item(&self.full_key(key)).ok()?
    }

    pub fn remove(&self, key: &str) -> bool {
        Self::storage()
            .and_then(|s| s.remove_item(&self.full_key(key)).ok())
            .is_some()
    }

    pub fn has_key(&self, key: &str) -> bool {
        self.load_raw(key).is_some()
    }

    pub fn save_json<T: Serialize>(&self, key: &str, value: &T) -> bool {
        match serde_json::to_string(value) {
            Ok(raw) => self.save_raw(key, &raw),
            Err(_) => false,
        }
    }

    pub fn load_json<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let raw = self.load_raw(key)?;
        serde_json::from_str(&raw).ok()
    }
}

/// Minimal DOM HUD helper for updating overlay text and panel visibility by element ID.
#[derive(Debug, Default, Clone, Copy)]
pub struct HudOverlay;

impl HudOverlay {
    pub fn set_text(element_id: &str, text: &str) {
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            if let Some(el) = doc.get_element_by_id(element_id) {
                el.set_text_content(Some(text));
            }
        }
    }

    pub fn set_visible(element_id: &str, visible: bool) {
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            if let Some(el) = doc.get_element_by_id(element_id) {
                if let Ok(html) = el.dyn_into::<web_sys::HtmlElement>() {
                    html.set_hidden(!visible);
                }
            }
        }
    }
}
