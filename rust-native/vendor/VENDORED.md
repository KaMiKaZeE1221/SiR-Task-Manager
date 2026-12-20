# Vendored eframe 0.38.1

This is [eframe](https://crates.io/crates/eframe) 0.38.1 (MIT OR Apache-2.0, by Emil Ernerfeldt and the egui contributors), used through `[patch.crates-io]` in `native/Cargo.toml`.

The only change is an added Direct3D 11 renderer for Windows, enabled by the `d3d11` feature and chosen with `Renderer::D3d11`:

- `src/native/d3d11_painter.rs`: draws egui output exactly like `egui_glow` (same shader math, blending and dithering).
- `src/native/d3d11_integration.rs`: the winit integration, adapted from `wgpu_integration.rs`.
- Small additions in `src/epi.rs`, `src/lib.rs`, `src/native/run.rs`, `src/native/mod.rs` and `Cargo.toml` to wire it in.

It exists because the OpenGL driver alone takes about 85 MB of video memory on AMD GPUs, where a D3D11 device takes a few MB.
When updating eframe, copy the new release over this folder and reapply those changes.
