//! NDA Maker: a short mutual NDA as a fillable or final PDF, made in the browser.

pub mod date;
pub mod fonts;
pub mod layout;
pub mod model;
pub mod nda;
pub mod pdf;
pub mod import;
pub mod signature;
#[cfg(target_arch = "wasm32")]
mod web;
