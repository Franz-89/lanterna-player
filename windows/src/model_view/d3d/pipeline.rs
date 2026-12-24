//! The shaders and the fixed state of the model renderer. The bytecode is compiled by
//! `windows/build.rs` from the same WGSL as the OpenGL renderer; nothing compiles at run time.

use super::{D3dError, ctx};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD,
    D3D11_BLEND_SRC_ALPHA, D3D11_BLEND_ZERO, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_LESS,
    D3D11_CULL_NONE, D3D11_DEPTH_STENCIL_DESC, D3D11_DEPTH_WRITE_MASK_ALL,
    D3D11_DEPTH_WRITE_MASK_ZERO, D3D11_FILL_SOLID, D3D11_FILL_WIREFRAME, D3D11_INPUT_ELEMENT_DESC,
    D3D11_INPUT_PER_INSTANCE_DATA, D3D11_INPUT_PER_VERTEX_DATA, D3D11_RASTERIZER_DESC,
    D3D11_RENDER_TARGET_BLEND_DESC, ID3D11BlendState, ID3D11DepthStencilState, ID3D11Device,
    ID3D11InputLayout, ID3D11PixelShader, ID3D11RasterizerState, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_R8G8B8A8_SNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R32G32_FLOAT,
    DXGI_FORMAT_R32G32B32_FLOAT,
};
use windows::core::PCSTR;

static VERTEX_BYTECODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/model_vs.dxbc"));
static PIXEL_BYTECODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/model_ps.dxbc"));
static POINT_VERTEX_BYTECODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/points_vs.dxbc"));
static POINT_PIXEL_BYTECODE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/points_ps.dxbc"));

pub(super) struct Pipeline {
    pub vertex_shader: ID3D11VertexShader,
    pub pixel_shader: ID3D11PixelShader,
    pub layout: ID3D11InputLayout,
    /// The points of a cloud: a quad per instance (`point_vs` and `point_fs`).
    pub point_vertex_shader: ID3D11VertexShader,
    pub point_pixel_shader: ID3D11PixelShader,
    pub point_layout: ID3D11InputLayout,
    /// Triangles, no culling (the shader lights the side that faces the eye).
    pub solid: ID3D11RasterizerState,
    /// Triangles pushed back a little: the faces of the wireframe, which only fill the depth buffer.
    pub solid_biased: ID3D11RasterizerState,
    /// The edges of the triangles.
    pub wire: ID3D11RasterizerState,
    pub opaque: ID3D11BlendState,
    /// Nothing is written to the colour target.
    pub no_color: ID3D11BlendState,
    /// Straight alpha over the colour, the alpha channel kept.
    pub alpha: ID3D11BlendState,
    pub depth_write: ID3D11DepthStencilState,
    pub depth_test: ID3D11DepthStencilState,
}

fn created<T>(what: &str, r: windows::core::Result<()>, out: Option<T>) -> Result<T, D3dError> {
    ctx(what, r)?;
    out.ok_or_else(|| D3dError::Failed(format!("{what}: no object")))
}

impl Pipeline {
    pub fn new(device: &ID3D11Device) -> Result<Self, D3dError> {
        // SAFETY: each descriptor and out pointer lives through its call.
        unsafe {
            let mut vs = None;
            let r = device.CreateVertexShader(VERTEX_BYTECODE, None, Some(&mut vs));
            let vertex_shader = created("create the vertex shader", r, vs)?;
            let mut ps = None;
            let r = device.CreatePixelShader(PIXEL_BYTECODE, None, Some(&mut ps));
            let pixel_shader = created("create the pixel shader", r, ps)?;

            let element = |name: &'static [u8], index: u32, format, offset: u32, per_instance| {
                D3D11_INPUT_ELEMENT_DESC {
                    SemanticName: PCSTR(name.as_ptr()),
                    SemanticIndex: index,
                    Format: format,
                    InputSlot: 0,
                    AlignedByteOffset: offset,
                    InputSlotClass: if per_instance {
                        D3D11_INPUT_PER_INSTANCE_DATA
                    } else {
                        D3D11_INPUT_PER_VERTEX_DATA
                    },
                    InstanceDataStepRate: u32::from(per_instance),
                }
            };
            // The semantic of the generated HLSL is `LOC0`..`LOC3`.
            let elements = [
                element(b"LOC\0", 0, DXGI_FORMAT_R32G32B32_FLOAT, 0, false),
                element(b"LOC\0", 1, DXGI_FORMAT_R32G32B32_FLOAT, 12, false),
                element(b"LOC\0", 2, DXGI_FORMAT_R32G32_FLOAT, 24, false),
                element(b"LOC\0", 3, DXGI_FORMAT_R8G8B8A8_UNORM, 32, false),
            ];
            let mut layout = None;
            let r = device.CreateInputLayout(&elements, VERTEX_BYTECODE, Some(&mut layout));
            let layout = created("create the input layout", r, layout)?;

            // A point: position, colour, normal, one per instance (`Point` of core).
            let point_elements = [
                element(b"LOC\0", 0, DXGI_FORMAT_R32G32B32_FLOAT, 0, true),
                element(b"LOC\0", 1, DXGI_FORMAT_R8G8B8A8_UNORM, 12, true),
                element(b"LOC\0", 2, DXGI_FORMAT_R8G8B8A8_SNORM, 16, true),
            ];
            let mut point_layout = None;
            let r = device.CreateInputLayout(
                &point_elements,
                POINT_VERTEX_BYTECODE,
                Some(&mut point_layout),
            );
            let point_layout = created("create the input layout of the points", r, point_layout)?;
            let mut pvs = None;
            let r = device.CreateVertexShader(POINT_VERTEX_BYTECODE, None, Some(&mut pvs));
            let point_vertex_shader = created("create the vertex shader of the points", r, pvs)?;
            let mut pps = None;
            let r = device.CreatePixelShader(POINT_PIXEL_BYTECODE, None, Some(&mut pps));
            let point_pixel_shader = created("create the pixel shader of the points", r, pps)?;

            let raster = |fill, bias: i32, slope: f32| -> Result<ID3D11RasterizerState, D3dError> {
                let desc = D3D11_RASTERIZER_DESC {
                    FillMode: fill,
                    CullMode: D3D11_CULL_NONE,
                    FrontCounterClockwise: false.into(),
                    DepthBias: bias,
                    DepthBiasClamp: 0.0,
                    SlopeScaledDepthBias: slope,
                    DepthClipEnable: true.into(),
                    ScissorEnable: false.into(),
                    MultisampleEnable: true.into(),
                    AntialiasedLineEnable: false.into(),
                };
                let mut state = None;
                let r = device.CreateRasterizerState(&desc, Some(&mut state));
                created("create a rasterizer state", r, state)
            };
            let solid = raster(D3D11_FILL_SOLID, 0, 0.0)?;
            // The same offset as the OpenGL renderer's `polygon_offset(1, 1)`.
            let solid_biased = raster(D3D11_FILL_SOLID, 1, 1.0)?;
            let wire = raster(D3D11_FILL_WIREFRAME, 0, 0.0)?;

            let blend = |mask: u8, enable: bool| -> Result<ID3D11BlendState, D3dError> {
                let target = D3D11_RENDER_TARGET_BLEND_DESC {
                    BlendEnable: enable.into(),
                    SrcBlend: D3D11_BLEND_SRC_ALPHA,
                    DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                    BlendOp: D3D11_BLEND_OP_ADD,
                    SrcBlendAlpha: D3D11_BLEND_ZERO,
                    DestBlendAlpha: D3D11_BLEND_ONE,
                    BlendOpAlpha: D3D11_BLEND_OP_ADD,
                    RenderTargetWriteMask: mask,
                };
                let desc = D3D11_BLEND_DESC {
                    AlphaToCoverageEnable: false.into(),
                    IndependentBlendEnable: false.into(),
                    RenderTarget: [target; 8],
                };
                let mut state = None;
                let r = device.CreateBlendState(&desc, Some(&mut state));
                created("create a blend state", r, state)
            };
            let opaque = blend(D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8, false)?;
            let no_color = blend(0, false)?;
            let alpha = blend(D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8, true)?;

            let depth = |mask| -> Result<ID3D11DepthStencilState, D3dError> {
                let desc = D3D11_DEPTH_STENCIL_DESC {
                    DepthEnable: true.into(),
                    DepthWriteMask: mask,
                    DepthFunc: D3D11_COMPARISON_LESS,
                    ..Default::default()
                };
                let mut state = None;
                let r = device.CreateDepthStencilState(&desc, Some(&mut state));
                created("create a depth state", r, state)
            };
            let depth_write = depth(D3D11_DEPTH_WRITE_MASK_ALL)?;
            let depth_test = depth(D3D11_DEPTH_WRITE_MASK_ZERO)?;

            Ok(Self {
                vertex_shader,
                pixel_shader,
                layout,
                point_vertex_shader,
                point_pixel_shader,
                point_layout,
                solid,
                solid_biased,
                wire,
                opaque,
                no_color,
                alpha,
                depth_write,
                depth_test,
            })
        }
    }
}
