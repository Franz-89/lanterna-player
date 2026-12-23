//! The textures of the model on the GPU: the one-texel placeholders that stand in for a slot, the
//! upload of a decoded texture in the format its role asks for, and the samplers.

use super::{D3dError, MAX_TEXTURE_SIDE, ctx};
use lanterna_core::model3d::{DecodedTexture, Placeholder, Wrap, fit_to_limit};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_COMPARISON_NEVER,
    D3D11_FILTER_ANISOTROPIC, D3D11_RESOURCE_MISC_GENERATE_MIPS, D3D11_SAMPLER_DESC,
    D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE_ADDRESS_MIRROR,
    D3D11_TEXTURE_ADDRESS_MODE, D3D11_TEXTURE_ADDRESS_WRAP, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_IMMUTABLE, ID3D11Device, ID3D11DeviceContext,
    ID3D11SamplerState, ID3D11ShaderResourceView,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_SAMPLE_DESC,
};

/// Anisotropic filtering: the GL renderer asks for the same.
const ANISOTROPY: u32 = 8;

const WRAPS: [Wrap; 3] = [Wrap::Repeat, Wrap::Clamp, Wrap::Mirror];

/// The sampler (index into [`create_samplers`]) of a wrap pair.
pub(super) fn sampler_index(s: Wrap, t: Wrap) -> usize {
    let at = |w: Wrap| WRAPS.iter().position(|&x| x == w).unwrap_or(0);
    at(s) * 3 + at(t)
}

fn address(w: Wrap) -> D3D11_TEXTURE_ADDRESS_MODE {
    match w {
        Wrap::Repeat => D3D11_TEXTURE_ADDRESS_WRAP,
        Wrap::Clamp => D3D11_TEXTURE_ADDRESS_CLAMP,
        Wrap::Mirror => D3D11_TEXTURE_ADDRESS_MIRROR,
    }
}

fn sampler(device: &ID3D11Device, s: Wrap, t: Wrap) -> Result<ID3D11SamplerState, D3dError> {
    let desc = D3D11_SAMPLER_DESC {
        Filter: D3D11_FILTER_ANISOTROPIC,
        AddressU: address(s),
        AddressV: address(t),
        AddressW: D3D11_TEXTURE_ADDRESS_WRAP,
        MipLODBias: 0.0,
        MaxAnisotropy: ANISOTROPY,
        ComparisonFunc: D3D11_COMPARISON_NEVER,
        BorderColor: [0.0; 4],
        MinLOD: 0.0,
        MaxLOD: f32::MAX,
    };
    let mut out = None;
    // SAFETY: descriptor and out pointer live through the call.
    ctx("create a sampler", unsafe {
        device.CreateSamplerState(&desc, Some(&mut out))
    })?;
    out.ok_or_else(|| D3dError::Failed("create a sampler: no sampler".into()))
}

/// The nine combinations of the wrap modes, indexed by [`sampler_index`].
pub(super) fn create_samplers(device: &ID3D11Device) -> Result<Vec<ID3D11SamplerState>, D3dError> {
    let mut samplers = Vec::with_capacity(9);
    for s in WRAPS {
        for t in WRAPS {
            samplers.push(sampler(device, s, t)?);
        }
    }
    Ok(samplers)
}

fn view_of(
    device: &ID3D11Device,
    what: &str,
    texture: &windows::Win32::Graphics::Direct3D11::ID3D11Texture2D,
) -> Result<ID3D11ShaderResourceView, D3dError> {
    let mut view = None;
    // SAFETY: the texture belongs to `device`; the out pointer lives through the call.
    ctx(what, unsafe {
        device.CreateShaderResourceView(texture, None, Some(&mut view))
    })?;
    view.ok_or_else(|| D3dError::Failed(format!("{what}: no view")))
}

/// The one-texel textures of [`Placeholder`], in the order of `Placeholder::ALL`.
pub(super) struct Placeholders([ID3D11ShaderResourceView; 4]);

impl Placeholders {
    pub fn create(device: &ID3D11Device) -> Result<Self, D3dError> {
        let mut views = Vec::with_capacity(4);
        for p in Placeholder::ALL {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: 1,
                Height: 1,
                MipLevels: 1,
                ArraySize: 1,
                // Not sRGB: the flat normal and the data texels must reach the shader as they are.
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_IMMUTABLE,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            };
            let texel = p.texel();
            let data = D3D11_SUBRESOURCE_DATA {
                pSysMem: texel.as_ptr().cast(),
                SysMemPitch: 4,
                SysMemSlicePitch: 0,
            };
            let mut texture = None;
            // SAFETY: the texel lives through the call.
            ctx("create a placeholder texture", unsafe {
                device.CreateTexture2D(&desc, Some(&data), Some(&mut texture))
            })?;
            let texture =
                texture.ok_or_else(|| D3dError::Failed("no placeholder texture".into()))?;
            views.push(view_of(device, "create a placeholder view", &texture)?);
        }
        let views: [ID3D11ShaderResourceView; 4] = views
            .try_into()
            .map_err(|_| D3dError::Failed("the placeholder textures".into()))?;
        Ok(Self(views))
    }

    pub fn get(&self, placeholder: Placeholder) -> &ID3D11ShaderResourceView {
        let at = Placeholder::ALL
            .iter()
            .position(|&p| p == placeholder)
            .unwrap_or(0);
        &self.0[at]
    }
}

/// Uploads one decoded texture with mipmaps: `R8G8B8A8_UNORM_SRGB` when `srgb` (colour and glow),
/// `R8G8B8A8_UNORM` otherwise (relief, metal, shadows). A texture the GPU cannot take is shrunk, not
/// left out. `index` only names the texture in errors.
pub(super) fn upload(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    index: usize,
    texture: &DecodedTexture,
    srgb: bool,
) -> Result<ID3D11ShaderResourceView, D3dError> {
    let (w, h) = (texture.width as usize, texture.height as usize);
    if w == 0
        || h == 0
        || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(texture.rgba.len())
    {
        return Err(D3dError::Failed(format!(
            "texture {index}: the pixels do not match {w} x {h}"
        )));
    }
    let shrunk = fit_to_limit(texture, MAX_TEXTURE_SIDE);
    let texture = shrunk.as_ref().unwrap_or(texture);
    let what = format!("texture {index}");
    let format: DXGI_FORMAT = if srgb {
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
    } else {
        DXGI_FORMAT_R8G8B8A8_UNORM
    };
    let desc = D3D11_TEXTURE2D_DESC {
        Width: texture.width,
        Height: texture.height,
        // 0 asks for the whole chain; `GenerateMips` fills it.
        MipLevels: 0,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
    };
    let mut created = None;
    // SAFETY: descriptor, pixels (rows top to bottom, `width * 4` bytes each, checked above) and
    // out pointers live through the calls; the context is the renderer's.
    unsafe {
        ctx(
            &what,
            device.CreateTexture2D(&desc, None, Some(&mut created)),
        )?;
        let created = created.ok_or_else(|| D3dError::Failed(format!("{what}: no texture")))?;
        context.UpdateSubresource(
            &created,
            0,
            None,
            texture.rgba.as_ptr().cast(),
            texture.width * 4,
            0,
        );
        let view = view_of(device, &what, &created)?;
        context.GenerateMips(&view);
        Ok(view)
    }
}
