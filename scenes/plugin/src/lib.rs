//! The scene visualizer plugin for the Softaux Audio Player.
//!
//! It draws scenes that move with the music. There is one so far: a bunch
//! of tentacles that grow from one point, sway with what plays, and glow.
//! What the music is doing is worked out in the `softaux-scenes-motion`
//! crate and where the tentacles are in `softaux-scenes-tentacles`; this
//! crate is the visualizer contract of `softaux:plugin` over them, and the
//! drawing.
//!
//! A frame is drawn in passes, all by the one shader module,
//! `shader.wgsl`: the tentacles into a picture of the plugin's own, that
//! picture made a quarter of its size, the small picture blurred across and
//! down twice over, and the picture with the blur added as its glow put on
//! the target. The pipelines are made in `init` and `resize`.

use std::cell::RefCell;

use bindings::exports::softaux::plugin::visualizer::{AudioFrame, FrameInfo, Guest, SurfaceInfo};
use bindings::softaux::plugin::gpu::{
    GpuAddressMode, GpuBindGroup, GpuBindGroupDescriptor, GpuBindGroupEntry, GpuBindingResource,
    GpuBuffer, GpuBufferDescriptor, GpuBufferUsage, GpuColor, GpuColorTargetState,
    GpuCommandEncoder, GpuCompareFunction, GpuDepthStencilState, GpuDevice, GpuExtent3D,
    GpuFilterMode, GpuFragmentState, GpuLayoutMode, GpuLoadOp, GpuQueue,
    GpuRenderPassColorAttachment, GpuRenderPassDepthStencilAttachment, GpuRenderPassDescriptor,
    GpuRenderPipeline, GpuRenderPipelineDescriptor, GpuSampler, GpuSamplerDescriptor,
    GpuShaderModuleDescriptor, GpuStoreOp, GpuTexture, GpuTextureDescriptor, GpuTextureFormat,
    GpuTextureUsage, GpuTextureView, GpuVertexState,
};
use bindings::softaux::plugin::types::{ParamValue, PluginError, TrackInfo};
use softaux_scenes_motion::Follower;
use softaux_scenes_tentacles::{Camera, JOINTS, Point, Pulse, TENTACLES, Tentacles, kicks};

const SHADER: &str = include_str!("shader.wgsl");

/// The index of the strength parameter, the only one, in the manifest.
const PARAM_STRENGTH: u32 = 0;

/// The most pixels the tentacles are drawn at: those of a picture 1920 by
/// 1080. A larger target is drawn at this and made larger, which a scene
/// of glowing shapes loses little by, and which keeps the graphics memory
/// the same on a very large screen.
const MOST_PIXELS: f32 = 1920.0 * 1080.0;

/// How many times smaller, each way, the picture that is blurred is.
const GLOW_SMALLER: u32 = 4;

/// The format of the plugin's own pictures: one that holds colours
/// brighter than white, which are what glow most.
const BRIGHT: GpuTextureFormat = GpuTextureFormat::Rgba16float;

const DEPTH: GpuTextureFormat = GpuTextureFormat::Depth24plus;

/// The size of what the shader reads of the scene: the camera's matrix,
/// where it is, four numbers of how the scene looks, and the joints.
const SCENE_BYTES: usize = 64 + 16 + 16 + TENTACLES * JOINTS * 16;

/// How fast the scene goes through the round of colours, in turns a
/// second.
const COLOUR_SPEED: f32 = 0.02;

/// The four pipelines, which are made for the target's format.
struct Pipelines {
    tentacles: GpuRenderPipeline,
    smaller: GpuRenderPipeline,
    blur: GpuRenderPipeline,
    last: GpuRenderPipeline,
}

/// The plugin's own pictures, which are made for the target's size, and
/// what each pass reads bound as its pipeline expects it.
struct Pictures {
    sharp: GpuTexture,
    depth: GpuTexture,
    /// The small picture, and a second to blur into and back from.
    small: [GpuTexture; 2],
    of_scene: GpuBindGroup,
    of_smaller: GpuBindGroup,
    of_blur_across: GpuBindGroup,
    of_blur_down: GpuBindGroup,
    of_last: GpuBindGroup,
}

struct State {
    device: GpuDevice,
    queue: GpuQueue,
    pipelines: Pipelines,
    pictures: Pictures,
    scene: GpuBuffer,
    /// The step of the blur across, and of the blur down.
    blur_steps: [GpuBuffer; 2],
    sampler: GpuSampler,
    camera: Camera,
    follower: Follower,
    tentacles: Tentacles,
    pulse: Pulse,
    joints: Vec<Point>,
    /// Where in the round of colours the scene is, in turns.
    colour: f32,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn pipelines(device: &GpuDevice, format: GpuTextureFormat) -> Pipelines {
    let module = device.create_shader_module(&GpuShaderModuleDescriptor {
        code: SHADER.to_owned(),
        label: Some("scenes".to_owned()),
    });
    let pipeline = |vertex: &str,
                    fragment: &str,
                    format: GpuTextureFormat,
                    depth: Option<GpuDepthStencilState>| {
        device.create_render_pipeline(GpuRenderPipelineDescriptor {
            vertex: GpuVertexState {
                buffers: None,
                module: &module,
                entry_point: Some(vertex.to_owned()),
                constants: None,
            },
            primitive: None,
            depth_stencil: depth,
            multisample: None,
            fragment: Some(GpuFragmentState {
                targets: vec![Some(GpuColorTargetState {
                    format,
                    blend: None,
                    write_mask: None,
                })],
                module: &module,
                entry_point: Some(fragment.to_owned()),
                constants: None,
            }),
            layout: GpuLayoutMode::Auto,
            label: Some(format!("scenes {fragment}")),
        })
    };
    Pipelines {
        // A tentacle in front of another hides it.
        tentacles: pipeline(
            "tentacle_vertex",
            "tentacle_fragment",
            BRIGHT,
            Some(GpuDepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(GpuCompareFunction::Less),
                stencil_front: None,
                stencil_back: None,
                stencil_read_mask: None,
                stencil_write_mask: None,
                depth_bias: None,
                depth_bias_slope_scale: None,
                depth_bias_clamp: None,
            }),
        ),
        smaller: pipeline("whole_vertex", "smaller_fragment", BRIGHT, None),
        blur: pipeline("whole_vertex", "blur_fragment", BRIGHT, None),
        last: pipeline("whole_vertex", "final_fragment", format, None),
    }
}

/// The size the tentacles are drawn at for a target of this size: the
/// target's, or the same shape with no more than [`MOST_PIXELS`].
fn drawn_size(width: u32, height: u32) -> (u32, u32) {
    let (width, height) = (width.max(1), height.max(1));
    let pixels = width as f32 * height as f32;
    if pixels <= MOST_PIXELS {
        return (width, height);
    }
    let smaller = (MOST_PIXELS / pixels).sqrt();
    (
        ((width as f32 * smaller) as u32).max(1),
        ((height as f32 * smaller) as u32).max(1),
    )
}

fn texture(
    device: &GpuDevice,
    (width, height): (u32, u32),
    format: GpuTextureFormat,
    usage: GpuTextureUsage,
    label: &str,
) -> GpuTexture {
    device.create_texture(&GpuTextureDescriptor {
        size: GpuExtent3D {
            width,
            height: Some(height),
            depth_or_array_layers: None,
        },
        mip_level_count: None,
        sample_count: None,
        dimension: None,
        format,
        usage,
        view_formats: None,
        texture_binding_view_dimension: None,
        label: Some(label.to_owned()),
    })
}

/// Makes the plugin's own pictures for a target of this size, and binds
/// what each pass reads. The step of each blur is written to its buffer.
fn pictures(
    device: &GpuDevice,
    queue: &GpuQueue,
    pipelines: &Pipelines,
    scene: &GpuBuffer,
    blur_steps: &[GpuBuffer; 2],
    sampler: &GpuSampler,
    surface: &SurfaceInfo,
) -> Pictures {
    let size = drawn_size(surface.width, surface.height);
    let small_size = (
        (size.0 / GLOW_SMALLER).max(1),
        (size.1 / GLOW_SMALLER).max(1),
    );
    let drawn_and_read = GpuTextureUsage::RENDER_ATTACHMENT | GpuTextureUsage::TEXTURE_BINDING;
    let sharp = texture(device, size, BRIGHT, drawn_and_read, "scenes picture");
    let depth = texture(
        device,
        size,
        DEPTH,
        GpuTextureUsage::RENDER_ATTACHMENT,
        "scenes depth",
    );
    let small = [
        texture(device, small_size, BRIGHT, drawn_and_read, "scenes glow"),
        texture(device, small_size, BRIGHT, drawn_and_read, "scenes blur"),
    ];
    let steps = [
        [1.0 / small_size.0 as f32, 0.0],
        [0.0, 1.0 / small_size.1 as f32],
    ];
    for (buffer, [x, y]) in blur_steps.iter().zip(steps) {
        let mut bytes = Vec::with_capacity(16);
        bytes.extend(x.to_le_bytes());
        bytes.extend(y.to_le_bytes());
        bytes.extend([0; 8]);
        // A write the host refuses shows as a glow that is not blurred.
        let _ = queue.write_buffer_with_copy(buffer, 0, &bytes, None, None);
    }

    // A layout is its pipeline's own: what its shaders read, and no more.
    let bound = |pipeline: &GpuRenderPipeline, entries: Vec<GpuBindGroupEntry<'_>>| {
        device.create_bind_group(&GpuBindGroupDescriptor {
            layout: &pipeline.get_bind_group_layout(0),
            entries,
            label: None,
        })
    };
    fn read(binding: u32, picture: &GpuTextureView) -> GpuBindGroupEntry<'_> {
        GpuBindGroupEntry {
            binding,
            resource: GpuBindingResource::GpuTextureView(picture),
        }
    }
    fn step(buffer: &GpuBuffer) -> GpuBindGroupEntry<'_> {
        GpuBindGroupEntry {
            binding: 4,
            resource: GpuBindingResource::GpuBuffer(buffer),
        }
    }
    let smoothly = || GpuBindGroupEntry {
        binding: 2,
        resource: GpuBindingResource::GpuSampler(sampler),
    };
    let sharp_view = sharp.create_view(None);
    let small_views = [small[0].create_view(None), small[1].create_view(None)];
    let of_scene = bound(
        &pipelines.tentacles,
        vec![GpuBindGroupEntry {
            binding: 0,
            resource: GpuBindingResource::GpuBuffer(scene),
        }],
    );
    let of_smaller = bound(&pipelines.smaller, vec![read(1, &sharp_view), smoothly()]);
    let of_blur_across = bound(
        &pipelines.blur,
        vec![read(1, &small_views[0]), smoothly(), step(&blur_steps[0])],
    );
    let of_blur_down = bound(
        &pipelines.blur,
        vec![read(1, &small_views[1]), smoothly(), step(&blur_steps[1])],
    );
    let of_last = bound(
        &pipelines.last,
        vec![read(1, &sharp_view), smoothly(), read(3, &small_views[0])],
    );
    Pictures {
        sharp,
        depth,
        small,
        of_scene,
        of_smaller,
        of_blur_across,
        of_blur_down,
        of_last,
    }
}

impl Pictures {
    /// Gives back the graphics memory of the pictures, which a target of
    /// another size has no use for.
    fn destroy(&self) {
        self.sharp.destroy();
        self.depth.destroy();
        self.small[0].destroy();
        self.small[1].destroy();
    }
}

fn apply(state: &mut State, param: u32, value: &ParamValue) {
    if let (PARAM_STRENGTH, ParamValue::Number(strength)) = (param, value)
        && strength.is_finite()
    {
        state.tentacles.strength = strength.clamp(0.0, 2.0);
    }
}

/// Draws a triangle over the whole of `into` with a pipeline, which reads
/// what is bound for it.
fn whole(
    encoder: &GpuCommandEncoder,
    into: &GpuTextureView,
    pipeline: &GpuRenderPipeline,
    bound: &GpuBindGroup,
) {
    let pass = encoder.begin_render_pass(&GpuRenderPassDescriptor {
        color_attachments: vec![Some(GpuRenderPassColorAttachment {
            view: into,
            depth_slice: None,
            resolve_target: None,
            clear_value: Some(BLACK),
            load_op: GpuLoadOp::Clear,
            store_op: GpuStoreOp::Store,
        })],
        depth_stencil_attachment: None,
        max_draw_count: None,
        label: None,
    });
    pass.set_pipeline(pipeline);
    let _ = pass.set_bind_group(0, Some(bound), None, None, None);
    pass.draw(3, None, None, None);
    pass.end();
}

/// What is behind the tentacles: nothing.
const BLACK: GpuColor = GpuColor {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 1.0,
};

impl State {
    /// What the shader reads of the scene this frame, as the bytes of its
    /// uniform block.
    fn scene_bytes(&self, level: f32) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(SCENE_BYTES);
        let mut put = |values: &[f32]| {
            for value in values {
                bytes.extend(value.to_le_bytes());
            }
        };
        put(&self.camera.view_projection);
        let [x, y, z] = self.camera.eye;
        put(&[x, y, z, 1.0]);
        // The pulse of a beat is the music's doing, and is as strong as the
        // listener has set the music's doing to be.
        let pulse = self.pulse.strength * self.tentacles.strength.clamp(0.0, 1.0);
        put(&[level, self.pulse.along, pulse, self.colour]);
        for [x, y, z] in &self.joints {
            put(&[*x, *y, *z, 1.0]);
        }
        bytes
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
        let uniform = |size: usize, label: &str| {
            device.create_buffer(&GpuBufferDescriptor {
                size: size as u64,
                usage: GpuBufferUsage::UNIFORM | GpuBufferUsage::COPY_DST,
                label: Some(label.to_owned()),
            })
        };
        let scene = uniform(SCENE_BYTES, "scenes scene");
        let blur_steps = [
            uniform(16, "scenes blur across"),
            uniform(16, "scenes blur down"),
        ];
        let edge = Some(GpuAddressMode::ClampToEdge);
        let sampler = device.create_sampler(Some(&GpuSamplerDescriptor {
            address_mode_u: edge,
            address_mode_v: edge,
            address_mode_w: edge,
            mag_filter: Some(GpuFilterMode::Linear),
            min_filter: Some(GpuFilterMode::Linear),
            mipmap_filter: None,
            lod_min_clamp: None,
            lod_max_clamp: None,
            compare: None,
            max_anisotropy: None,
            label: Some("scenes smooth".to_owned()),
        }));
        let pipelines = pipelines(&device, surface.format);
        let pictures = pictures(
            &device,
            &queue,
            &pipelines,
            &scene,
            &blur_steps,
            &sampler,
            &surface,
        );
        let mut state = State {
            device,
            queue,
            pipelines,
            pictures,
            scene,
            blur_steps,
            sampler,
            camera: Camera::new(surface.width.max(1) as f32 / surface.height.max(1) as f32),
            follower: Follower::new(),
            tentacles: Tentacles::new(),
            pulse: Pulse::new(),
            joints: vec![[0.0; 3]; TENTACLES * JOINTS],
            colour: 0.0,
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
            // The target may have another format now, and what is bound for
            // an old pipeline does not fit a new one. The movement goes on
            // from where it was.
            state.pictures.destroy();
            state.pipelines = pipelines(&state.device, surface.format);
            state.pictures = pictures(
                &state.device,
                &state.queue,
                &state.pipelines,
                &state.scene,
                &state.blur_steps,
                &state.sampler,
                &surface,
            );
            state.camera = Camera::new(surface.width.max(1) as f32 / surface.height.max(1) as f32);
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
            let seconds = info.delta as f32;
            let motion = state.follower.advance(&audio.bands, &audio.rms, seconds);
            let kicks = kicks(&audio.waveform, audio.channels);
            state.tentacles.advance(&motion, kicks, seconds);
            state.pulse.advance(&motion, seconds);
            state.tentacles.joints(&motion, &mut state.joints);
            if seconds.is_finite() && seconds > 0.0 {
                state.colour = (state.colour + seconds * COLOUR_SPEED).fract();
            }
            let level = (state.tentacles.strength * motion.level).clamp(0.0, 1.0);
            // A write the host refuses shows as a picture that stands still.
            let _ = state.queue.write_buffer_with_copy(
                &state.scene,
                0,
                &state.scene_bytes(level),
                None,
                None,
            );

            let pictures = &state.pictures;
            let sharp = pictures.sharp.create_view(None);
            let depth = pictures.depth.create_view(None);
            let small = [
                pictures.small[0].create_view(None),
                pictures.small[1].create_view(None),
            ];
            let encoder = state.device.create_command_encoder(None);
            let pass = encoder.begin_render_pass(&GpuRenderPassDescriptor {
                color_attachments: vec![Some(GpuRenderPassColorAttachment {
                    view: &sharp,
                    depth_slice: None,
                    resolve_target: None,
                    clear_value: Some(BLACK),
                    load_op: GpuLoadOp::Clear,
                    store_op: GpuStoreOp::Store,
                })],
                depth_stencil_attachment: Some(GpuRenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_clear_value: Some(1.0),
                    depth_load_op: Some(GpuLoadOp::Clear),
                    depth_store_op: Some(GpuStoreOp::Discard),
                    depth_read_only: None,
                    stencil_clear_value: None,
                    stencil_load_op: None,
                    stencil_store_op: None,
                    stencil_read_only: None,
                }),
                max_draw_count: None,
                label: None,
            });
            pass.set_pipeline(&state.pipelines.tentacles);
            let _ = pass.set_bind_group(0, Some(&pictures.of_scene), None, None, None);
            // Six corners for each stretch between two joints.
            pass.draw(6, Some((TENTACLES * (JOINTS - 1)) as u32), None, None);
            pass.end();

            let pipelines = &state.pipelines;
            whole(
                &encoder,
                &small[0],
                &pipelines.smaller,
                &pictures.of_smaller,
            );
            // Blurred twice over, which spreads the glow wider and rounder
            // than one blur of the same cost would.
            for _ in 0..2 {
                whole(
                    &encoder,
                    &small[1],
                    &pipelines.blur,
                    &pictures.of_blur_across,
                );
                whole(&encoder, &small[0], &pipelines.blur, &pictures.of_blur_down);
            }
            whole(&encoder, target, &pipelines.last, &pictures.of_last);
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
