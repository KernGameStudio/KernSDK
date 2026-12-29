pub mod kdb;
pub mod stats;
pub mod ws;
#[cfg(target_family = "wasm")]
mod plugin;

#[cfg(target_family = "wasm")]
wit_bindgen::generate!({
    path: "wit",
    world: "psys-world-v4-canopusconnect",
    generate_all,
    pub_export_macro: true,
});
