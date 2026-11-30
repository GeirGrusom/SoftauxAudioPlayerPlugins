//! The spectrum analyser visualizer plugin for the Softaux Audio Player.
//!
//! It shows how loud the music is at each pitch, as bars, as a line, as a
//! heat map that scrolls with time, or as that heat map made a turning grid
//! of points. The arithmetic from the spectrum to
//! levels is in the `softaux-spectrum-levels` crate; this crate is the
//! visualizer contract of `softaux:plugin` over it, and the drawing.
//!
//! Everything that is drawn is drawn by one shader module, `shader.wgsl`,
//! which is given the levels in a uniform buffer and the levels of the last
//! frames in a texture. Bars, the line and the heat map are one pipeline,
//! and changing between them changes a number the shader reads; the grid is
//! a second pipeline, of points. Both are made in `init` and `resize`.

use std::cell::RefCell;

use bindings::exports::softaux::plugin::visualizer::{AudioFrame, FrameInfo, Guest, SurfaceInfo};
use bindings::softaux::plugin::gpu::{
    GpuBindGroup, GpuBindGroupDescriptor, GpuBindGroupEntry, GpuBindingResource, GpuBlendComponent,
    GpuBlendFactor, GpuBlendOperation, GpuBlendState, GpuBuffer, GpuBufferDescriptor,
    GpuBufferUsage, GpuColor, GpuColorTargetState, GpuDevice, GpuExtent3D, GpuFragmentState,
    GpuLayoutMode, GpuLoadOp, GpuOrigin3D, GpuQueue, GpuRenderPassColorAttachment,
    GpuRenderPassDescriptor, GpuRenderPipeline, GpuRenderPipelineDescriptor,
    GpuShaderModuleDescriptor, GpuStoreOp, GpuTexelCopyBufferLayout, GpuTexelCopyTextureInfo,
    GpuTexture, GpuTextureDescriptor, GpuTextureFormat, GpuTextureUsage, GpuTextureView,
    GpuVertexState,
};
use bindings::softaux::plugin::types::{ParamValue, PluginError, TrackInfo};
use softaux_spectrum_levels::{Levels, POINTS};

const SHADER: &str = include_str!("shader.wgsl");

/// The index of the style parameter, the only one, in the manifest.
const PARAM_STYLE: u32 = 0;

/// How many frames the heat map shows: the width of the history texture.
const HISTORY_COLUMNS: u32 = 512;

/// The size of the uniform buffer: the target's size, the style, the newest
/// column of the history, the time, and the levels.
const UNIFORM_BYTES: usize = 32 + POINTS * 4;

/// The choice of the style parameter that is the grid.
const STYLE_GRID: u32 = 3;

/// How many moments deep the grid is: as in the shader.
const GRID_ROWS: u32 = 64;

/// The background, which the grid is drawn on: as in the shader.
const BACKGROUND: [f64; 3] = [0.035, 0.043, 0.071];

/// A pipeline and the uniform buffer and history bound as its shader
/// expects them.
struct Drawing {
    pipeline: GpuRenderPipeline,
    bind_group: GpuBindGroup,
}

struct State {
    device: GpuDevice,
    queue: GpuQueue,
    /// Bars, the line and the heat map: a triangle over the whole target.
    flat: Drawing,
    /// The grid: six corners for each of its dots.
    grid: Drawing,
    uniforms: GpuBuffer,
    /// The levels of the last frames, a column a frame.
    history: GpuTexture,
    /// The target's size in pixels.
    size: (u32, u32),
    /// The choice of the style parameter, as the shader numbers the styles.
    style: u32,
    levels: Levels,
    /// The column of the history written last.
    newest: u32,
    /// Seconds since the visualizer was started, as the last frame was told.
    time: f32,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Makes the two pipelines for a target of `format`, each with the uniform
/// buffer and the history bound to it.
fn drawings(
    device: &GpuDevice,
    format: GpuTextureFormat,
    uniforms: &GpuBuffer,
    history: &GpuTexture,
) -> (Drawing, Drawing) {
    let module = device.create_shader_module(&GpuShaderModuleDescriptor {
        code: SHADER.to_owned(),
        label: Some("spectrum analyser".to_owned()),
    });
    let drawing = |vertex: &str, fragment: &str, blend: Option<GpuBlendState>| {
        let pipeline = device.create_render_pipeline(GpuRenderPipelineDescriptor {
            vertex: GpuVertexState {
                buffers: None,
                module: &module,
                entry_point: Some(vertex.to_owned()),
                constants: None,
            },
            primitive: None,
            depth_stencil: None,
            multisample: None,
            fragment: Some(GpuFragmentState {
                targets: vec![Some(GpuColorTargetState {
                    format,
                    blend,
                    write_mask: None,
                })],
                module: &module,
                entry_point: Some(fragment.to_owned()),
                constants: None,
            }),
            layout: GpuLayoutMode::Auto,
            label: Some(format!("spectrum analyser {vertex}")),
        });
        // The layout is the pipeline's own: what its shaders read.
        let layout = pipeline.get_bind_group_layout(0);
        let bind_group = device.create_bind_group(&GpuBindGroupDescriptor {
            layout: &layout,
            entries: vec![
                GpuBindGroupEntry {
                    binding: 0,
                    resource: GpuBindingResource::GpuBuffer(uniforms),
                },
                GpuBindGroupEntry {
                    binding: 1,
                    resource: GpuBindingResource::GpuTexture(history),
                },
            ],
            label: None,
        });
        Drawing {
            pipeline,
            bind_group,
        }
    };
    // Where two dots of the grid meet, the brighter shows: the grid has no
    // depth to sort by, and this way the order they are drawn in does not
    // matter.
    let brighter = GpuBlendComponent {
        operation: Some(GpuBlendOperation::Max),
        src_factor: Some(GpuBlendFactor::One),
        dst_factor: Some(GpuBlendFactor::One),
    };
    (
        drawing("vertex", "fragment", None),
        drawing(
            "grid_vertex",
            "grid_fragment",
            Some(GpuBlendState {
                color: brighter,
                alpha: brighter,
            }),
        ),
    )
}

fn apply(state: &mut State, param: u32, value: &ParamValue) {
    if let (PARAM_STYLE, ParamValue::Choice(choice)) = (param, value) {
        state.style = *choice;
    }
}

impl State {
    /// What the shader reads this frame, as the bytes of its uniform block.
    fn uniform_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(UNIFORM_BYTES);
        bytes.extend((self.size.0 as f32).to_le_bytes());
        bytes.extend((self.size.1 as f32).to_le_bytes());
        bytes.extend(self.style.to_le_bytes());
        bytes.extend(self.newest.to_le_bytes());
        bytes.extend(self.time.to_le_bytes());
        bytes.extend([0; 12]);
        for level in self.levels.points() {
            bytes.extend(level.to_le_bytes());
        }
        bytes
    }

    /// Writes this frame's levels into the next column of the history.
    fn remember(&mut self) {
        self.newest = (self.newest + 1) % HISTORY_COLUMNS;
        let column: Vec<u8> = self
            .levels
            .points()
            .iter()
            .map(|level| (level * 255.0).round() as u8)
            .collect();
        self.queue.write_texture_with_copy(
            &GpuTexelCopyTextureInfo {
                texture: &self.history,
                mip_level: None,
                origin: Some(GpuOrigin3D {
                    x: Some(self.newest),
                    y: None,
                    z: None,
                }),
                aspect: None,
            },
            &column,
            GpuTexelCopyBufferLayout {
                offset: None,
                bytes_per_row: Some(1),
                rows_per_image: Some(POINTS as u32),
            },
            GpuExtent3D {
                width: 1,
                height: Some(POINTS as u32),
                depth_or_array_layers: None,
            },
        );
    }
}

struct Plugin;

impl Guest for Plugin {
    fn init(
        device: GpuDevice,
        surface: SurfaceInfo,
        params: Vec<ParamValue>,
    ) -> Result<(), PluginError> {
        let queue = device.queue();
        let uniforms = device.create_buffer(&GpuBufferDescriptor {
            size: UNIFORM_BYTES as u64,
            usage: GpuBufferUsage::UNIFORM | GpuBufferUsage::COPY_DST,
            label: Some("spectrum analyser levels".to_owned()),
        });
        // One byte a texel is enough for a level, and a new texture is all
        // zero: a history of silence.
        let history = device.create_texture(&GpuTextureDescriptor {
            size: GpuExtent3D {
                width: HISTORY_COLUMNS,
                height: Some(POINTS as u32),
                depth_or_array_layers: None,
            },
            mip_level_count: None,
            sample_count: None,
            dimension: None,
            format: GpuTextureFormat::R8unorm,
            usage: GpuTextureUsage::TEXTURE_BINDING | GpuTextureUsage::COPY_DST,
            view_formats: None,
            texture_binding_view_dimension: None,
            label: Some("spectrum analyser history".to_owned()),
        });
        let (flat, grid) = drawings(&device, surface.format, &uniforms, &history);
        let mut state = State {
            device,
            queue,
            flat,
            grid,
            uniforms,
            history,
            size: (surface.width, surface.height),
            style: 0,
            levels: Levels::default(),
            newest: 0,
            time: 0.0,
        };
        for (param, value) in params.iter().enumerate() {
            apply(&mut state, param as u32, value);
        }
        STATE.set(Some(state));
        Ok(())
    }

    fn resize(surface: SurfaceInfo) -> Result<(), PluginError> {
        STATE.with_borrow_mut(|state| {
            let state = state
                .as_mut()
                .ok_or_else(|| PluginError::Failed("not initialized".into()))?;
            // The target may have another format now, and a bind group made
            // for an old pipeline does not fit the new one. The levels and
            // the history are kept.
            (state.flat, state.grid) = drawings(
                &state.device,
                surface.format,
                &state.uniforms,
                &state.history,
            );
            state.size = (surface.width, surface.height);
            Ok(())
        })
    }

    fn track_changed(_track: TrackInfo) {}

    fn set_param(param: u32, value: ParamValue) {
        STATE.with_borrow_mut(|state| {
            if let Some(state) = state {
                apply(state, param, &value);
            }
        });
    }

    fn frame(info: FrameInfo, audio: AudioFrame, target: &GpuTextureView) {
        STATE.with_borrow_mut(|state| {
            let Some(state) = state else { return };
            state
                .levels
                .update(&audio.spectrum, audio.sample_rate, info.delta as f32);
            state.time = info.time as f32;
            // The history is kept in every style, so that the heat map has
            // the last seconds to show the moment it is chosen.
            state.remember();
            // A write the host refuses shows as a picture that stands still.
            let _ = state.queue.write_buffer_with_copy(
                &state.uniforms,
                0,
                &state.uniform_bytes(),
                None,
                None,
            );

            let encoder = state.device.create_command_encoder(None);
            let pass = encoder.begin_render_pass(&GpuRenderPassDescriptor {
                color_attachments: vec![Some(GpuRenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    clear_value: Some(GpuColor {
                        r: BACKGROUND[0],
                        g: BACKGROUND[1],
                        b: BACKGROUND[2],
                        a: 1.0,
                    }),
                    load_op: GpuLoadOp::Clear,
                    store_op: GpuStoreOp::Store,
                })],
                depth_stencil_attachment: None,
                max_draw_count: None,
                label: None,
            });
            // The grid is six corners for each of its dots; everything else
            // is one triangle over the whole target.
            let (drawing, corners) = if state.style == STYLE_GRID {
                (&state.grid, GRID_ROWS * POINTS as u32 * 6)
            } else {
                (&state.flat, 3)
            };
            pass.set_pipeline(&drawing.pipeline);
            let _ = pass.set_bind_group(0, Some(&drawing.bind_group), None, None, None);
            pass.draw(corners, None, None, None);
            pass.end();
            let commands = encoder.finish(None);
            state.queue.submit(&[&commands]);
        });
    }
}

/// The bindings `wit-bindgen` generates for this plugin's world.
mod bindings {
    #![allow(
        unsafe_code,
        clippy::undocumented_unsafe_blocks,
        clippy::missing_safety_doc,
        reason = "generated code that crosses the component boundary, where values are passed as raw pointers and lengths"
    )]

    wit_bindgen::generate!({
    path: "../../wit",
    world: "visualizer-plugin",
    });

    use super::Plugin;

    export!(Plugin);
}
