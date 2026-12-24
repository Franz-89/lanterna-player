//! The points of a cloud on the GPU: one instance buffer of core's `Point`s, drawn as a strip of 4
//! vertices per point by `point_vs` and `point_fs`, with the frame block at `b0` and the cloud block
//! at `b2`.

use super::pipeline::Pipeline;
use super::{D3dError, ctx};
use lanterna_core::model3d::shader::CloudUniforms;
use lanterna_core::model3d::{CloudInfo, ModelFrame, Point};
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_VERTEX_BUFFER, D3D11_BUFFER_DESC,
    D3D11_CPU_ACCESS_WRITE, D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE,
    D3D11_SUBRESOURCE_DATA, D3D11_USAGE_DYNAMIC, D3D11_USAGE_IMMUTABLE, ID3D11Buffer, ID3D11Device,
    ID3D11DeviceContext,
};

const POINT_BYTES: usize = size_of::<Point>();
/// Points per buffer: 80 MB, well inside what a Direct3D 11 device must take for one resource.
const CHUNK_POINTS: usize = 4 << 20;

/// The dynamic constant buffer of the cloud block (`b2`).
pub(super) fn create_block(device: &ID3D11Device) -> Result<ID3D11Buffer, D3dError> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: CloudUniforms::SIZE as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        ..Default::default()
    };
    let mut buffer = None;
    // SAFETY: `desc` and the out pointer live through the call.
    ctx("cloud constants", unsafe {
        device.CreateBuffer(&desc, None, Some(&mut buffer))
    })?;
    buffer.ok_or_else(|| D3dError::Failed("cloud constants: no buffer".into()))
}

/// The points of the loaded scene, in buffers of `CHUNK_POINTS` (one resource has a size limit).
pub(super) struct GpuCloud {
    chunks: Vec<(ID3D11Buffer, usize)>,
    info: CloudInfo,
    total: usize,
}

impl GpuCloud {
    pub fn upload(
        device: &ID3D11Device,
        points: &[Point],
        info: CloudInfo,
    ) -> Result<Self, D3dError> {
        let chunks = points
            .chunks(CHUNK_POINTS)
            .map(|piece| {
                let desc = D3D11_BUFFER_DESC {
                    ByteWidth: (piece.len() * POINT_BYTES) as u32,
                    Usage: D3D11_USAGE_IMMUTABLE,
                    BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
                    ..Default::default()
                };
                let data = D3D11_SUBRESOURCE_DATA {
                    pSysMem: piece.as_ptr().cast(),
                    SysMemPitch: 0,
                    SysMemSlicePitch: 0,
                };
                let mut buffer = None;
                // SAFETY: `piece` lives through the call and holds `ByteWidth` bytes of plain data.
                ctx("the points", unsafe {
                    device.CreateBuffer(&desc, Some(&data), Some(&mut buffer))
                })?;
                let buffer =
                    buffer.ok_or_else(|| D3dError::Failed("the points: no buffer".into()))?;
                Ok((buffer, piece.len()))
            })
            .collect::<Result<Vec<_>, D3dError>>()?;
        Ok(Self {
            chunks,
            info,
            total: points.len(),
        })
    }

    /// Draws the points the frame asks for. Leaves the input assembler, the shaders and the cloud
    /// block set for points: the caller binds its own state again for what follows.
    pub fn draw(
        &self,
        context: &ID3D11DeviceContext,
        p: &Pipeline,
        block: &ID3D11Buffer,
        frame: &ModelFrame,
        size: (u32, u32),
    ) -> Result<(), D3dError> {
        let (uniforms, count) = CloudUniforms::new(frame, &self.info, self.total, size);
        // SAFETY: every object belongs to the device of `context`; the mapped block is
        // `CloudUniforms::SIZE` bytes.
        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx(
                "map the cloud constants",
                context.Map(block, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped)),
            )?;
            std::ptr::copy_nonoverlapping(
                uniforms.as_bytes().as_ptr(),
                mapped.pData.cast::<u8>(),
                CloudUniforms::SIZE,
            );
            context.Unmap(block, 0);

            context.RSSetState(&p.solid);
            context.OMSetBlendState(&p.opaque, None, u32::MAX);
            context.OMSetDepthStencilState(&p.depth_write, 0);
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            context.IASetInputLayout(&p.point_layout);
            context.VSSetShader(&p.point_vertex_shader, None);
            context.PSSetShader(&p.point_pixel_shader, None);
            context.VSSetConstantBuffers(2, Some(&[Some(block.clone())]));
            // The first `count` points: whole buffers, then the head of the next one.
            let (stride, offset) = (POINT_BYTES as u32, 0u32);
            let mut left = count;
            for (buffer, len) in &self.chunks {
                if left == 0 {
                    break;
                }
                let take = left.min(*len);
                context.IASetVertexBuffers(
                    0,
                    1,
                    Some(&Some(buffer.clone())),
                    Some(&stride),
                    Some(&offset),
                );
                context.DrawInstanced(4, take as u32, 0, 0);
                left -= take;
            }
        }
        Ok(())
    }
}
