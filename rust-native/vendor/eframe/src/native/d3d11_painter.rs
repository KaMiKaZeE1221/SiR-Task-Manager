//! A Direct3D 11 painter for egui (vendored addition for SiR Latency Monitor).
//!
//! It draws exactly like `egui_glow`: vertex colours and textures are multiplied in
//! gamma space, the output is premultiplied alpha written to a non-sRGB 8-bit back
//! buffer, and the same interleaved-gradient-noise dithering is applied. The reason
//! to have it at all is memory: an OpenGL context costs a lot of video memory on
//! some drivers (about 85 MB on AMD), where a D3D11 device costs a few MB.

#![allow(unsafe_code)]
#![allow(clippy::undocumented_unsafe_blocks)]

use std::{collections::HashMap, sync::Arc, time::Instant};

use core::mem::offset_of;
use egui::{ViewportId, ViewportIdSet, epaint::Primitive};
use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
use windows::{
    Win32::{
        Foundation::{HMODULE, HWND, RECT},
        Graphics::{
            Direct3D::{
                D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP,
                D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
                D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
                D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Fxc::D3DCompile, ID3DBlob,
            },
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
    },
    core::{Interface as _, PCSTR, s},
};
use winit::window::Window;

#[derive(Debug)]
pub(crate) struct PainterError(pub String);

impl core::fmt::Display for PainterError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Direct3D 11: {}", self.0)
    }
}

impl core::error::Error for PainterError {}

impl From<windows::core::Error> for PainterError {
    fn from(err: windows::core::Error) -> Self {
        Self(err.to_string())
    }
}

impl From<PainterError> for crate::Error {
    fn from(err: PainterError) -> Self {
        Self::AppCreation(Box::new(err))
    }
}

const SHADER: &str = r#"
cbuffer Constants : register(b0) {
    float2 u_screen_size; // in points
    float u_dither;
    float u_height_px;
};

struct VsIn {
    float2 pos : POSITION;
    float2 uv : TEXCOORD0;
    float4 color : COLOR0; // 0-1 sRGB, premultiplied
};

struct PsIn {
    float4 pos : SV_Position;
    float4 color : COLOR0;
    float2 uv : TEXCOORD0;
};

PsIn vs_main(VsIn input) {
    PsIn output;
    output.pos = float4(
        2.0 * input.pos.x / u_screen_size.x - 1.0,
        1.0 - 2.0 * input.pos.y / u_screen_size.y,
        0.0,
        1.0);
    output.color = input.color;
    output.uv = input.uv;
    return output;
}

Texture2D u_texture : register(t0);
SamplerState u_sampler : register(s0);

// Jimenez 2014, "Next Generation Post-Processing in Call of Duty", as in egui_glow.
float interleaved_gradient_noise(float2 n) {
    float f = 0.06711056 * n.x + 0.00583715 * n.y;
    return frac(52.9829189 * frac(f));
}

float4 ps_main(PsIn input) : SV_Target {
    // Multiply in gamma space, like egui_glow.
    float4 color = input.color * u_texture.Sample(u_sampler, input.uv);
    if (u_dither > 0.5) {
        // gl_FragCoord counts rows from the bottom.
        float2 frag_coord = float2(input.pos.x, u_height_px - input.pos.y);
        float noise = (interleaved_gradient_noise(frag_coord) - 0.5) * 0.95;
        color.rgb = color.rgb + noise / 255.0;
    }
    return color;
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct Constants {
    screen_size: [f32; 2],
    dither: f32,
    height_px: f32,
}

struct Texture {
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    size: [usize; 2],
    options: egui::TextureOptions,
    mipmaps: bool,
}

struct Surface {
    window: Arc<Window>,
    /// None while the window is hidden in the tray.
    swap_chain: Option<IDXGISwapChain1>,
    target: Option<ID3D11RenderTargetView>,
    size: [u32; 2],
    /// A frame was presented since the swap chain was made.
    presented: bool,
}

struct GrowBuffer {
    buffer: Option<ID3D11Buffer>,
    capacity: usize,
}

pub struct Painter {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    factory: IDXGIFactory2,
    max_texture_side: usize,
    dithering: bool,

    vertex_shader: ID3D11VertexShader,
    pixel_shader: ID3D11PixelShader,
    input_layout: ID3D11InputLayout,
    constants: ID3D11Buffer,
    blend: ID3D11BlendState,
    raster: ID3D11RasterizerState,
    samplers: HashMap<egui::TextureOptions, ID3D11SamplerState>,

    vertices: GrowBuffer,
    indices: GrowBuffer,

    textures: HashMap<egui::TextureId, Texture>,
    surfaces: HashMap<ViewportId, Surface>,
}

fn create_device() -> Result<(ID3D11Device, ID3D11DeviceContext, D3D_FEATURE_LEVEL), PainterError> {
    let levels = [
        D3D_FEATURE_LEVEL_11_1,
        D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_10_1,
        D3D_FEATURE_LEVEL_10_0,
    ];
    let mut last_err = None;
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        match try_create_device(driver, &levels) {
            Ok(device) => return Ok(device),
            Err(err) => {
                log::warn!("D3D11CreateDevice({driver:?}) failed: {err}");
                last_err = Some(err);
            }
        }
    }
    Err(last_err.map_or_else(|| PainterError("no device".to_owned()), Into::into))
}

fn try_create_device(
    driver: D3D_DRIVER_TYPE,
    levels: &[D3D_FEATURE_LEVEL],
) -> windows::core::Result<(ID3D11Device, ID3D11DeviceContext, D3D_FEATURE_LEVEL)> {
    let mut device = None;
    let mut context = None;
    let mut level = D3D_FEATURE_LEVEL::default();
    unsafe {
        D3D11CreateDevice(
            None,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            Some(levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            Some(&mut level),
            Some(&mut context),
        )?;
    }
    match (device, context) {
        (Some(device), Some(context)) => Ok((device, context, level)),
        _ => Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL)),
    }
}

fn compile(entry: PCSTR, target: PCSTR) -> Result<ID3DBlob, PainterError> {
    let mut code = None;
    let mut errors = None;
    let result = unsafe {
        D3DCompile(
            SHADER.as_ptr().cast(),
            SHADER.len(),
            s!("egui"),
            None,
            None,
            entry,
            target,
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if let Err(err) = result {
        let message = errors
            .map(|blob| unsafe { String::from_utf8_lossy(blob_bytes(&blob)).into_owned() })
            .unwrap_or_default();
        return Err(PainterError(format!("shader compile failed: {err} {message}")));
    }
    code.ok_or_else(|| PainterError("shader compile returned nothing".to_owned()))
}

unsafe fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    unsafe { core::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()) }
}

fn hwnd_of(window: &Window) -> Result<HWND, PainterError> {
    match window.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => Ok(HWND(handle.hwnd.get() as _)),
        _ => Err(PainterError("window has no Win32 handle".to_owned())),
    }
}

fn window_size(window: &Window) -> [u32; 2] {
    let size = window.inner_size();
    [size.width, size.height]
}

impl Painter {
    pub fn new(dithering: bool) -> Result<Self, PainterError> {
        let (device, context, level) = create_device()?;
        let max_texture_side = if level.0 >= D3D_FEATURE_LEVEL_11_0.0 { 16384 } else { 8192 };

        let dxgi_device: IDXGIDevice1 = device.cast()?;
        // Queue at most one frame: less latency and fewer buffers in flight.
        unsafe { dxgi_device.SetMaximumFrameLatency(1)? };
        let factory: IDXGIFactory2 = unsafe { dxgi_device.GetAdapter()?.GetParent()? };

        let vs_blob = compile(s!("vs_main"), s!("vs_4_0"))?;
        let ps_blob = compile(s!("ps_main"), s!("ps_4_0"))?;
        let (vertex_shader, pixel_shader, input_layout) = unsafe {
            let vs_bytes = blob_bytes(&vs_blob);
            let mut vertex_shader = None;
            device.CreateVertexShader(vs_bytes, None, Some(&mut vertex_shader))?;
            let mut pixel_shader = None;
            device.CreatePixelShader(blob_bytes(&ps_blob), None, Some(&mut pixel_shader))?;
            let elements = [
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("POSITION"),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R32G32_FLOAT,
                    InputSlot: 0,
                    AlignedByteOffset: offset_of!(egui::epaint::Vertex, pos) as u32,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("TEXCOORD"),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R32G32_FLOAT,
                    InputSlot: 0,
                    AlignedByteOffset: offset_of!(egui::epaint::Vertex, uv) as u32,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: s!("COLOR"),
                    SemanticIndex: 0,
                    Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                    InputSlot: 0,
                    AlignedByteOffset: offset_of!(egui::epaint::Vertex, color) as u32,
                    InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                    InstanceDataStepRate: 0,
                },
            ];
            let mut input_layout = None;
            device.CreateInputLayout(&elements, vs_bytes, Some(&mut input_layout))?;
            (
                vertex_shader.ok_or_else(|| PainterError("no vertex shader".to_owned()))?,
                pixel_shader.ok_or_else(|| PainterError("no pixel shader".to_owned()))?,
                input_layout.ok_or_else(|| PainterError("no input layout".to_owned()))?,
            )
        };

        let constants = unsafe {
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: core::mem::size_of::<Constants>().next_multiple_of(16) as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                MiscFlags: 0,
                StructureByteStride: 0,
            };
            let mut buffer = None;
            device.CreateBuffer(&desc, None, Some(&mut buffer))?;
            buffer.ok_or_else(|| PainterError("no constant buffer".to_owned()))?
        };

        let blend = unsafe {
            let mut desc = D3D11_BLEND_DESC::default();
            desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                // egui outputs colors with premultiplied alpha:
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                // Same alpha blend as egui_glow:
                SrcBlendAlpha: D3D11_BLEND_INV_DEST_ALPHA,
                DestBlendAlpha: D3D11_BLEND_ONE,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut state = None;
            device.CreateBlendState(&desc, Some(&mut state))?;
            state.ok_or_else(|| PainterError("no blend state".to_owned()))?
        };

        let raster = unsafe {
            let desc = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                // egui outputs meshes in both winding orders.
                CullMode: D3D11_CULL_NONE,
                FrontCounterClockwise: false.into(),
                DepthBias: 0,
                DepthBiasClamp: 0.0,
                SlopeScaledDepthBias: 0.0,
                DepthClipEnable: true.into(),
                ScissorEnable: true.into(),
                MultisampleEnable: false.into(),
                AntialiasedLineEnable: false.into(),
            };
            let mut state = None;
            device.CreateRasterizerState(&desc, Some(&mut state))?;
            state.ok_or_else(|| PainterError("no rasterizer state".to_owned()))?
        };

        Ok(Self {
            device,
            context,
            factory,
            max_texture_side,
            dithering,
            vertex_shader,
            pixel_shader,
            input_layout,
            constants,
            blend,
            raster,
            samplers: HashMap::new(),
            vertices: GrowBuffer { buffer: None, capacity: 0 },
            indices: GrowBuffer { buffer: None, capacity: 0 },
            textures: HashMap::new(),
            surfaces: HashMap::new(),
        })
    }

    pub fn max_texture_side(&self) -> Option<usize> {
        Some(self.max_texture_side)
    }

    /// Attach a window to a viewport (or detach it with `None`).
    pub fn set_window(
        &mut self,
        viewport_id: ViewportId,
        window: Option<Arc<Window>>,
    ) -> Result<(), PainterError> {
        let Some(window) = window else {
            self.surfaces.remove(&viewport_id);
            return Ok(());
        };
        if let Some(surface) = self.surfaces.get(&viewport_id)
            && surface.window.id() == window.id()
        {
            return Ok(());
        }
        let (swap_chain, size) = self.create_swap_chain(&window)?;
        self.surfaces.insert(
            viewport_id,
            Surface {
                window,
                swap_chain: Some(swap_chain),
                target: None,
                size,
                presented: false,
            },
        );
        Ok(())
    }

    fn create_swap_chain(&self, window: &Window) -> Result<(IDXGISwapChain1, [u32; 2]), PainterError> {
        let hwnd = hwnd_of(window)?;
        let [width, height] = window_size(window);
        let size = [width.max(1), height.max(1)];
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size[0],
            Height: size[1],
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_NONE,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: 0,
        };
        let swap_chain = unsafe {
            self.factory
                .CreateSwapChainForHwnd(&self.device, hwnd, &desc, None, None)
                .or_else(|_| {
                    // Older systems without DXGI_SCALING_NONE support for flip model.
                    let desc = DXGI_SWAP_CHAIN_DESC1 { Scaling: DXGI_SCALING_STRETCH, ..desc };
                    self.factory.CreateSwapChainForHwnd(&self.device, hwnd, &desc, None, None)
                })?
        };
        unsafe {
            // We don't do exclusive fullscreen: leave Alt+Enter to the app.
            self.factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER).ok();
        }
        Ok((swap_chain, size))
    }

    /// Releases the swap chain (the window's back buffers) of a viewport whose window
    /// is hidden, e.g. in the tray. It is created again when the window is painted
    /// while visible. Minimized windows keep theirs, for the taskbar preview.
    pub fn release_if_hidden(&mut self, viewport_id: ViewportId) {
        let Some(surface) = self.surfaces.get_mut(&viewport_id) else {
            return;
        };
        if surface.swap_chain.is_none() || surface.window.is_visible() != Some(false) {
            return;
        }
        surface.target = None;
        surface.swap_chain = None;
        unsafe {
            // D3D11 destroys objects lazily: flush so the swap chain really goes
            // (and a new one can be made for the same window later).
            self.context.ClearState();
            self.context.Flush();
        }
    }

    #[expect(clippy::unused_self)]
    pub fn on_window_resize_state_change(&mut self, _viewport_id: ViewportId, _resizing: bool) {}

    pub fn on_window_resized(
        &mut self,
        viewport_id: ViewportId,
        width: core::num::NonZeroU32,
        height: core::num::NonZeroU32,
    ) {
        if let Some(surface) = self.surfaces.get_mut(&viewport_id) {
            Self::resize_surface(surface, [width.get(), height.get()]);
        }
    }

    fn resize_surface(surface: &mut Surface, size: [u32; 2]) {
        if surface.size == size {
            return;
        }
        let Some(swap_chain) = &surface.swap_chain else {
            return; // made at the right size when it is created again
        };
        surface.target = None;
        let result = unsafe {
            swap_chain.ResizeBuffers(
                0,
                size[0],
                size[1],
                DXGI_FORMAT_UNKNOWN,
                DXGI_SWAP_CHAIN_FLAG(0),
            )
        };
        match result {
            Ok(()) => surface.size = size,
            Err(err) => log::warn!("ResizeBuffers failed: {err}"),
        }
    }

    pub fn gc_viewports(&mut self, active_viewports: &ViewportIdSet) {
        self.surfaces.retain(|id, _| active_viewports.contains(id));
    }

    pub fn destroy(&mut self) {
        self.surfaces.clear();
        self.textures.clear();
        unsafe {
            self.context.ClearState();
            self.context.Flush();
        }
    }

    /// Paints a frame and presents it. Returns the seconds spent waiting for vsync.
    #[expect(clippy::too_many_arguments)]
    pub fn paint_and_update_textures(
        &mut self,
        viewport_id: ViewportId,
        pixels_per_point: f32,
        clear_color: [f32; 4],
        clipped_primitives: &[egui::ClippedPrimitive],
        textures_delta: &mut egui::TexturesDelta,
        _capture: Vec<egui::ScreenshotCallback>,
        _window: &Window,
    ) -> f32 {
        #[expect(clippy::iter_over_hash_type)] // Order doesn't matter here
        for (id, image_deltas) in textures_delta.set.drain() {
            for image_delta in image_deltas {
                if let Err(err) = self.set_texture(id, &image_delta) {
                    log::error!("Failed to upload texture {id:?}: {err}");
                }
            }
        }

        let mut vsync_secs = 0.0;
        if let Err(err) = self.paint(viewport_id, pixels_per_point, clear_color, clipped_primitives, &mut vsync_secs) {
            log::error!("Failed to paint: {err}");
        }

        #[expect(clippy::iter_over_hash_type)] // Order doesn't matter here
        for id in textures_delta.free.drain() {
            self.textures.remove(&id);
        }

        vsync_secs
    }

    fn paint(
        &mut self,
        viewport_id: ViewportId,
        pixels_per_point: f32,
        clear_color: [f32; 4],
        clipped_primitives: &[egui::ClippedPrimitive],
        vsync_secs: &mut f32,
    ) -> Result<(), PainterError> {
        let Some(surface) = self.surfaces.get(&viewport_id) else {
            return Ok(());
        };
        // A window hidden in the tray needs no back buffers: free them, and skip
        // drawing frames nobody can see. (Not before the first frame: eframe keeps
        // a new window hidden until that one is painted.)
        if surface.window.is_visible() == Some(false) && surface.presented {
            self.release_if_hidden(viewport_id);
            return Ok(());
        }
        let size = window_size(&surface.window);
        if size[0] == 0 || size[1] == 0 {
            return Ok(()); // minimized
        }
        if surface.swap_chain.is_none() {
            let (swap_chain, new_size) = self.create_swap_chain(&surface.window)?;
            let Some(surface) = self.surfaces.get_mut(&viewport_id) else {
                return Ok(());
            };
            surface.swap_chain = Some(swap_chain);
            surface.size = new_size;
            surface.target = None;
            surface.presented = false;
        }
        let Some(surface) = self.surfaces.get_mut(&viewport_id) else {
            return Ok(());
        };
        Self::resize_surface(surface, size);
        let [width_px, height_px] = surface.size;
        let Some(swap_chain) = surface.swap_chain.clone() else {
            return Ok(());
        };

        if surface.target.is_none() {
            let back_buffer: ID3D11Texture2D = unsafe { swap_chain.GetBuffer(0)? };
            let mut target = None;
            unsafe { self.device.CreateRenderTargetView(&back_buffer, None, Some(&mut target))? };
            surface.target = target;
        }
        surface.presented = true;
        let target = surface.target.clone();

        // Upload all meshes into one vertex and one index buffer.
        let mut vertex_count = 0;
        let mut index_count = 0;
        for primitive in clipped_primitives {
            if let Primitive::Mesh(mesh) = &primitive.primitive {
                vertex_count += mesh.vertices.len();
                index_count += mesh.indices.len();
            }
        }
        let ctx = &self.context;
        unsafe {
            ctx.OMSetRenderTargets(Some(&[target.clone()]), None);
            if let Some(target) = &target {
                ctx.ClearRenderTargetView(target, &clear_color);
            }
        }

        if vertex_count > 0 && index_count > 0 {
            let vertex_size = core::mem::size_of::<egui::epaint::Vertex>();
            Self::ensure_buffer(&self.device, &mut self.vertices, vertex_count * vertex_size, D3D11_BIND_VERTEX_BUFFER)?;
            Self::ensure_buffer(&self.device, &mut self.indices, index_count * 4, D3D11_BIND_INDEX_BUFFER)?;
            let (Some(vertex_buffer), Some(index_buffer)) = (self.vertices.buffer.clone(), self.indices.buffer.clone()) else {
                return Ok(());
            };
            unsafe {
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                ctx.Map(&vertex_buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
                let mut out = mapped.pData.cast::<u8>();
                for primitive in clipped_primitives {
                    if let Primitive::Mesh(mesh) = &primitive.primitive {
                        let bytes: &[u8] = bytemuck::cast_slice(&mesh.vertices);
                        core::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len());
                        out = out.add(bytes.len());
                    }
                }
                ctx.Unmap(&vertex_buffer, 0);

                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                ctx.Map(&index_buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
                let mut out = mapped.pData.cast::<u8>();
                for primitive in clipped_primitives {
                    if let Primitive::Mesh(mesh) = &primitive.primitive {
                        let bytes: &[u8] = bytemuck::cast_slice(&mesh.indices);
                        core::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len());
                        out = out.add(bytes.len());
                    }
                }
                ctx.Unmap(&index_buffer, 0);

                let constants = Constants {
                    screen_size: [width_px as f32 / pixels_per_point, height_px as f32 / pixels_per_point],
                    dither: if self.dithering { 1.0 } else { 0.0 },
                    height_px: height_px as f32,
                };
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                ctx.Map(&self.constants, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
                core::ptr::copy_nonoverlapping(
                    (&raw const constants).cast::<u8>(),
                    mapped.pData.cast::<u8>(),
                    core::mem::size_of::<Constants>(),
                );
                ctx.Unmap(&self.constants, 0);

                ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                    TopLeftX: 0.0,
                    TopLeftY: 0.0,
                    Width: width_px as f32,
                    Height: height_px as f32,
                    MinDepth: 0.0,
                    MaxDepth: 1.0,
                }]));
                ctx.RSSetState(&self.raster);
                ctx.OMSetBlendState(&self.blend, None, 0xffff_ffff);
                ctx.IASetInputLayout(&self.input_layout);
                ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                let stride = vertex_size as u32;
                let offset = 0u32;
                ctx.IASetVertexBuffers(0, 1, Some(&Some(vertex_buffer)), Some(&stride), Some(&offset));
                ctx.IASetIndexBuffer(&index_buffer, DXGI_FORMAT_R32_UINT, 0);
                ctx.VSSetShader(&self.vertex_shader, None);
                ctx.PSSetShader(&self.pixel_shader, None);
                let constant_buffers = [Some(self.constants.clone())];
                ctx.VSSetConstantBuffers(0, Some(&constant_buffers));
                ctx.PSSetConstantBuffers(0, Some(&constant_buffers));
            }

            let mut first_vertex = 0usize;
            let mut first_index = 0usize;
            for egui::ClippedPrimitive { clip_rect, primitive } in clipped_primitives {
                match primitive {
                    Primitive::Mesh(mesh) => {
                        let vertices = mesh.vertices.len();
                        let indices = mesh.indices.len();
                        if let Some(rect) = clip_to_pixels(*clip_rect, pixels_per_point, [width_px, height_px])
                            && let Some(texture) = self.textures.get(&mesh.texture_id)
                        {
                            let sampler = Self::sampler(&self.device, &mut self.samplers, texture.options, texture.mipmaps)?;
                            unsafe {
                                ctx.RSSetScissorRects(Some(&[rect]));
                                ctx.PSSetShaderResources(0, Some(&[Some(texture.view.clone())]));
                                ctx.PSSetSamplers(0, Some(&[Some(sampler)]));
                                ctx.DrawIndexed(indices as u32, first_index as u32, first_vertex as i32);
                            }
                        } else if !self.textures.contains_key(&mesh.texture_id) {
                            log::warn!("Failed to find texture {:?}", mesh.texture_id);
                        }
                        first_vertex += vertices;
                        first_index += indices;
                    }
                    Primitive::Clear(rect) => {
                        if let (Some(target), Some(rect)) = (&target, clip_to_pixels(clip_rect.intersect(*rect), pixels_per_point, [width_px, height_px]))
                            && let Ok(ctx1) = ctx.cast::<ID3D11DeviceContext1>()
                        {
                            unsafe { ctx1.ClearView(target, &[0.0; 4], Some(&[rect])) };
                        }
                    }
                    Primitive::Callback(_) => {
                        log::warn!("Paint callbacks are not supported by the d3d11 painter");
                    }
                }
            }
        }

        let start = Instant::now();
        let result = unsafe { swap_chain.Present(1, DXGI_PRESENT(0)) };
        *vsync_secs = start.elapsed().as_secs_f32();
        unsafe {
            // Unbind the back buffer: flip-model swap chains want it released between frames.
            ctx.OMSetRenderTargets(None, None);
        }
        if result.is_err() {
            log::warn!("Present failed: {result:?}");
        }
        Ok(())
    }

    fn ensure_buffer(
        device: &ID3D11Device,
        buffer: &mut GrowBuffer,
        bytes: usize,
        bind: D3D11_BIND_FLAG,
    ) -> Result<(), PainterError> {
        if buffer.buffer.is_some() && buffer.capacity >= bytes {
            return Ok(());
        }
        let capacity = bytes.next_power_of_two().max(64 * 1024);
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: capacity as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: bind.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            MiscFlags: 0,
            StructureByteStride: 0,
        };
        let mut created = None;
        unsafe { device.CreateBuffer(&desc, None, Some(&mut created))? };
        buffer.buffer = created;
        buffer.capacity = capacity;
        Ok(())
    }

    fn sampler(
        device: &ID3D11Device,
        samplers: &mut HashMap<egui::TextureOptions, ID3D11SamplerState>,
        options: egui::TextureOptions,
        mipmaps: bool,
    ) -> Result<ID3D11SamplerState, PainterError> {
        if let Some(sampler) = samplers.get(&options) {
            return Ok(sampler.clone());
        }
        let linear = |filter: egui::TextureFilter| filter == egui::TextureFilter::Linear;
        let mut filter = 0;
        if linear(options.minification) {
            filter |= 0x10;
        }
        if linear(options.magnification) {
            filter |= 0x4;
        }
        if options.mipmap_mode.is_some_and(linear) {
            filter |= 0x1;
        }
        let address = match options.wrap_mode {
            egui::TextureWrapMode::ClampToEdge => D3D11_TEXTURE_ADDRESS_CLAMP,
            egui::TextureWrapMode::Repeat => D3D11_TEXTURE_ADDRESS_WRAP,
            egui::TextureWrapMode::MirroredRepeat => D3D11_TEXTURE_ADDRESS_MIRROR,
        };
        let desc = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER(filter),
            AddressU: address,
            AddressV: address,
            AddressW: address,
            MipLODBias: 0.0,
            MaxAnisotropy: 1,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            BorderColor: [0.0; 4],
            MinLOD: 0.0,
            MaxLOD: if mipmaps && options.mipmap_mode.is_some() { f32::MAX } else { 0.0 },
        };
        let mut sampler = None;
        unsafe { device.CreateSamplerState(&desc, Some(&mut sampler))? };
        let sampler = sampler.ok_or_else(|| PainterError("no sampler".to_owned()))?;
        samplers.insert(options, sampler.clone());
        Ok(sampler)
    }

    fn set_texture(
        &mut self,
        id: egui::TextureId,
        delta: &egui::epaint::ImageDelta,
    ) -> Result<(), PainterError> {
        let egui::ImageData::Color(image) = &delta.image;
        let [w, h] = image.resolution();
        if w == 0 || h == 0 {
            return Ok(());
        }
        let data: &[u8] = bytemuck::cast_slice(image.pixels());
        let mipmaps = delta.options.mipmap_mode.is_some();

        if let Some([x, y]) = delta.pos {
            let Some(texture) = self.textures.get_mut(&id) else {
                return Err(PainterError(format!("partial update of unknown texture {id:?}")));
            };
            if x + w > texture.size[0] || y + h > texture.size[1] {
                return Err(PainterError("partial update out of bounds".to_owned()));
            }
            texture.options = delta.options;
            let region = D3D11_BOX {
                left: x as u32,
                top: y as u32,
                front: 0,
                right: (x + w) as u32,
                bottom: (y + h) as u32,
                back: 1,
            };
            unsafe {
                self.context.UpdateSubresource(
                    &texture.texture,
                    0,
                    Some(&region),
                    data.as_ptr().cast(),
                    (w * 4) as u32,
                    0,
                );
                if texture.mipmaps {
                    self.context.GenerateMips(&texture.view);
                }
            }
            return Ok(());
        }

        if w > self.max_texture_side || h > self.max_texture_side {
            return Err(PainterError(format!(
                "texture {w}x{h} is larger than the maximum side {}",
                self.max_texture_side
            )));
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w as u32,
            Height: h as u32,
            MipLevels: if mipmaps { 0 } else { 1 },
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: if mipmaps {
                (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32
            } else {
                D3D11_BIND_SHADER_RESOURCE.0 as u32
            },
            CPUAccessFlags: 0,
            MiscFlags: if mipmaps { D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32 } else { 0 },
        };
        let mut texture = None;
        unsafe {
            if mipmaps {
                self.device.CreateTexture2D(&desc, None, Some(&mut texture))?;
            } else {
                let initial = D3D11_SUBRESOURCE_DATA {
                    pSysMem: data.as_ptr().cast(),
                    SysMemPitch: (w * 4) as u32,
                    SysMemSlicePitch: 0,
                };
                self.device.CreateTexture2D(&desc, Some(&initial), Some(&mut texture))?;
            }
        }
        let texture = texture.ok_or_else(|| PainterError("no texture".to_owned()))?;
        let mut view = None;
        unsafe { self.device.CreateShaderResourceView(&texture, None, Some(&mut view))? };
        let view = view.ok_or_else(|| PainterError("no texture view".to_owned()))?;
        if mipmaps {
            unsafe {
                self.context.UpdateSubresource(&texture, 0, None, data.as_ptr().cast(), (w * 4) as u32, 0);
                self.context.GenerateMips(&view);
            }
        }
        self.textures.insert(
            id,
            Texture {
                texture,
                view,
                size: [w, h],
                options: delta.options,
                mipmaps,
            },
        );
        Ok(())
    }
}

/// The clip rectangle in whole pixels, like `egui_glow`'s `set_clip_rect`,
/// or `None` when nothing of it is on screen.
fn clip_to_pixels(clip_rect: egui::Rect, pixels_per_point: f32, [width_px, height_px]: [u32; 2]) -> Option<RECT> {
    let min_x = ((pixels_per_point * clip_rect.min.x).round() as i32).clamp(0, width_px as i32);
    let min_y = ((pixels_per_point * clip_rect.min.y).round() as i32).clamp(0, height_px as i32);
    let max_x = ((pixels_per_point * clip_rect.max.x).round() as i32).clamp(min_x, width_px as i32);
    let max_y = ((pixels_per_point * clip_rect.max.y).round() as i32).clamp(min_y, height_px as i32);
    (max_x > min_x && max_y > min_y).then_some(RECT { left: min_x, top: min_y, right: max_x, bottom: max_y })
}
