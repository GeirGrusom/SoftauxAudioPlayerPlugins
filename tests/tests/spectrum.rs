//! The spectrum analyser's plugin package, run by the player's
//! Visualization Host: frames are drawn for spectra that are known, and
//! pixels are read back.
//!
//! The tests need a GPU, or a software one such as Mesa's lavapipe.

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use softaux_plugin_host::bindings::types::ParamValue;
use softaux_plugin_host::component::check_component;
use softaux_plugin_host::engine;
use softaux_plugin_host::host_state::Assets;
use softaux_plugin_host::manifest::{ParamKind, PluginKind};
use softaux_plugin_host::package::{Package, PackageLimits, read_package};
use softaux_plugin_host::sandbox::{InstanceConfig, PluginRuntime};
use softaux_plugin_tests::SPECTRUM_PACKAGE;
use softaux_visualization_host::bindings::gpu::GpuTextureFormat;
use softaux_visualization_host::gpu::{self, GpuState, virtual_features, virtual_limits};
use softaux_visualization_host::visualizer::{
    AudioFrame, FrameInfo, SurfaceInfo, Visualizer, VisualizerTimes,
};
use wasmtime::component::Component;

const BARS: u32 = 0;
const LINE: u32 = 1;
const HEAT_MAP: u32 = 2;
const GRID: u32 = 3;

/// The target is as wide as the heat map has columns, so that a column is a
/// pixel, and 128 pixels tall: two for each point of pitch.
const WIDTH: u32 = 512;
const HEIGHT: u32 = 128;

const RATE: u32 = 48_000;
/// The number of values in the spectrum the host gives.
const VALUES: usize = 1025;

/// The background, as the shader's colour comes out in eight bits.
const BACKGROUND: [u8; 3] = [9, 11, 18];

fn package() -> Package {
    read_package(Cursor::new(SPECTRUM_PACKAGE), &PackageLimits::default()).unwrap()
}

/// The analyser running on a device, and a target to draw into.
struct Rig {
    device: wgpu::Device,
    queue: wgpu::Queue,
    visualizer: Visualizer,
    target: wgpu::Texture,
    /// The seconds since it was started that the next frame is told.
    time: f64,
}

fn target(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

fn surface(width: u32, height: u32) -> SurfaceInfo {
    SurfaceInfo {
        width,
        height,
        scale: 1.0,
        format: GpuTextureFormat::Rgba8unorm,
    }
}

/// Starts the analyser in a style, as the player's host starts a
/// visualizer, with the memory its manifest asks for.
fn rig(style: u32) -> Rig {
    let package = package();
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("a GPU, or a software one such as lavapipe, is there to test with");
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("test device"),
        required_features: virtual_features(),
        required_limits: virtual_limits(),
        ..Default::default()
    }))
    .expect("the adapter gives a device with WebGPU's default limits");
    let runtime = Arc::new(
        PluginRuntime::with_visualizer_imports(engine::new().unwrap(), &gpu::add_to_linker)
            .unwrap(),
    );
    let component = Component::new(runtime.engine(), &package.component).unwrap();
    let mib = 1024 * 1024;
    // Limits no call of a well-behaved plugin comes near, however busy the
    // machine is with other tests.
    let patient = VisualizerTimes {
        setup: Duration::from_secs(120),
        control: Duration::from_secs(120),
        frame: Duration::from_secs(120),
    };
    let visualizer = Visualizer::start(
        &runtime,
        &component,
        InstanceConfig {
            kind: PluginKind::Visualizer,
            plugin: None,
            memory_ceiling: package.manifest.memory_mib.unwrap() as usize * mib,
            assets: Assets::none(),
        },
        GpuState::new(
            device.clone(),
            queue.clone(),
            u64::from(package.manifest.gpu_memory_mib.unwrap()) * mib as u64,
        ),
        surface(WIDTH, HEIGHT),
        &[ParamValue::Choice(style)],
        patient,
    )
    .unwrap();
    let target = target(&device, WIDTH, HEIGHT);
    Rig {
        device,
        queue,
        visualizer,
        target,
        time: 0.0,
    }
}

/// A spectrum that is `magnitude` at every frequency.
fn flat(magnitude: f32) -> Vec<f32> {
    vec![magnitude; VALUES]
}

/// A spectrum that is at full scale at the value nearest `frequency` and
/// nothing elsewhere.
fn tone(frequency: f32) -> Vec<f32> {
    let mut spectrum = vec![0.0; VALUES];
    let step = RATE as f32 / 2.0 / (VALUES - 1) as f32;
    spectrum[(frequency / step).round() as usize] = 1.0;
    spectrum
}

/// The magnitude that is `level` of the way up the analyser's range.
fn magnitude_of(level: f32) -> f32 {
    10f32.powf((level - 1.0) * 72.0 / 20.0)
}

/// Where a frequency is across the picture, from 0 at the left to 1.
fn across(frequency: f32) -> f32 {
    (frequency / 20.0).ln() / (20_000.0f32 / 20.0).ln()
}

/// Where the middle of the bar that shows a frequency is across the
/// picture.
fn bar_of(frequency: f32) -> f32 {
    ((across(frequency) * 32.0).floor() + 0.5) / 32.0
}

impl Rig {
    /// Draws a frame for this spectrum, `seconds` after the frame before.
    fn frame(&mut self, spectrum: &[f32], seconds: f64) {
        let view = self
            .target
            .create_view(&wgpu::TextureViewDescriptor::default());
        let info = FrameInfo {
            time: self.time,
            delta: seconds,
            playing: true,
            position_seconds: 0.0,
        };
        let audio = AudioFrame {
            sample_rate: RATE,
            channels: 2,
            waveform: Vec::new(),
            spectrum: spectrum.to_vec(),
            bands: Vec::new(),
            peak: vec![0.0; 2],
            rms: vec![0.0; 2],
        };
        self.visualizer.frame(info, &audio, view).unwrap();
    }

    /// The colour of a pixel of the target, counted from the top left.
    fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            // One row of one pixel; rows are padded to 256 bytes.
            size: 256,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.target,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(1),
                },
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..4);
        slice.map_async(wgpu::MapMode::Read, |result| {
            result.expect("the buffer maps")
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("the device finishes the copy");
        let pixel = slice.get_mapped_range().expect("the range is mapped");
        [pixel[0], pixel[1], pixel[2]]
    }

    /// The colour at a place given as the listener sees it: `x` from 0 at
    /// the left to 1, `height` from 0 at the bottom to 1.
    fn at(&self, x: f32, height: f32) -> [u8; 3] {
        let column = ((x * WIDTH as f32) as u32).min(WIDTH - 1);
        let row = (((1.0 - height) * HEIGHT as f32) as u32).min(HEIGHT - 1);
        self.pixel(column, row)
    }

    /// Whether a place shows something other than the background. A GPU
    /// may round a colour either way, so the background is within one.
    fn lit(&self, x: f32, height: f32) -> bool {
        let pixel = self.at(x, height);
        (0..3).any(|channel| pixel[channel].abs_diff(BACKGROUND[channel]) > 1)
    }

    /// The calls of the plugin that were not valid, by the function called.
    fn invalid_calls(&mut self) -> Vec<&'static str> {
        self.visualizer
            .gpu()
            .recent_errors()
            .map(|error| error.call)
            .collect()
    }
}

// The package.

// nornheim: SOFT-53
#[test]
fn package_declares_a_visualizer_with_a_style_of_bars_line_heat_map_or_grid() {
    let manifest = package().manifest;

    let params: Vec<(&str, &ParamKind)> = manifest
        .params
        .iter()
        .map(|param| (param.id.as_str(), &param.kind))
        .collect();
    assert_eq!(
        (manifest.kind, params),
        (
            PluginKind::Visualizer,
            vec![(
                "style",
                &ParamKind::Enum {
                    choices: vec![
                        "bars".into(),
                        "line".into(),
                        "heat-map".into(),
                        "grid".into()
                    ],
                    default: 0,
                }
            )]
        )
    );
}

// nornheim: SOFT-53
#[test]
fn packaged_component_passes_the_hosts_check_of_its_world() {
    let package = package();

    assert_eq!(
        check_component(&package.manifest, &package.component),
        Ok(())
    );
}

// Bars.

// nornheim: SOFT-53
#[test]
fn bar_of_a_loud_pitch_is_lit_at_its_foot() {
    let mut rig = rig(BARS);

    rig.frame(&tone(1000.0), 0.0);

    assert!(rig.lit(bar_of(1000.0), 0.05));
}

// nornheim: SOFT-53
#[test]
fn bar_of_a_quiet_pitch_is_background_at_its_foot() {
    let mut rig = rig(BARS);

    rig.frame(&tone(1000.0), 0.0);

    assert_eq!(rig.at(bar_of(100.0), 0.05), BACKGROUND);
}

/// The middle of the bar at the middle of the picture: bar 16 of 32.
const A_BAR: f32 = 16.5 / 32.0;

// nornheim: SOFT-53
#[test]
fn bar_at_half_level_is_lit_just_below_half_the_height() {
    let mut rig = rig(BARS);

    rig.frame(&flat(magnitude_of(0.5)), 0.0);

    assert!(rig.lit(A_BAR, 0.47));
}

// nornheim: SOFT-53
#[test]
fn bar_at_half_level_is_background_just_above_half_the_height() {
    let mut rig = rig(BARS);

    rig.frame(&flat(magnitude_of(0.5)), 0.0);

    assert_eq!(rig.at(A_BAR, 0.53), BACKGROUND);
}

// nornheim: SOFT-53
#[test]
fn space_between_two_bars_is_background() {
    let mut rig = rig(BARS);

    rig.frame(&flat(1.0), 0.0);

    // The edge between bars 16 and 17.
    assert_eq!(rig.at(17.0 / 32.0 + 0.001, 0.5), BACKGROUND);
}

// Line.

// nornheim: SOFT-53
#[test]
fn line_is_drawn_at_the_height_of_the_level() {
    let mut rig = rig(LINE);

    rig.frame(&flat(magnitude_of(0.5)), 0.0);

    // The line's colour is that of its level: half way up the ramp.
    let line = rig.at(0.4, 0.5);
    let filled_below = rig.at(0.4, 0.3);
    assert!(line != filled_below && rig.lit(0.4, 0.5));
}

// nornheim: SOFT-53
#[test]
fn above_the_line_is_background() {
    let mut rig = rig(LINE);

    rig.frame(&flat(magnitude_of(0.5)), 0.0);

    assert_eq!(rig.at(0.4, 0.7), BACKGROUND);
}

// nornheim: SOFT-53
#[test]
fn under_the_line_is_filled() {
    let mut rig = rig(LINE);

    rig.frame(&flat(magnitude_of(0.5)), 0.0);

    assert!(rig.lit(0.4, 0.3));
}

// nornheim: SOFT-53
#[test]
fn line_of_a_loud_pitch_is_high_at_that_pitch_and_at_the_bottom_elsewhere() {
    let mut rig = rig(LINE);

    rig.frame(&tone(1000.0), 0.0);

    // The point of 1 kHz is at the top; two octaves down nothing sounds.
    assert_eq!(
        (rig.lit(across(1000.0), 0.6), rig.lit(across(250.0), 0.6)),
        (true, false)
    );
}

// Heat map.

/// The right edge of the picture, and one and two columns to its left.
const NEWEST: u32 = WIDTH - 1;

// nornheim: SOFT-53
#[test]
fn heat_map_shows_the_newest_frame_at_its_right_edge() {
    let mut rig = rig(HEAT_MAP);

    rig.frame(&flat(1.0), 0.0);

    assert!(rig.lit(1.0, 0.5));
}

// nornheim: SOFT-53
#[test]
fn heat_map_left_of_the_newest_frame_is_the_silence_before_it() {
    let mut rig = rig(HEAT_MAP);

    rig.frame(&flat(1.0), 0.0);

    assert_eq!(rig.pixel(NEWEST - 1, HEIGHT / 2), BACKGROUND);
}

// nornheim: SOFT-53
#[test]
fn heat_map_has_pitch_from_the_bottom_up() {
    let mut rig = rig(HEAT_MAP);

    rig.frame(&tone(1000.0), 0.0);

    // 1 kHz is a little over half way up; a quarter of the way up is 112 Hz.
    assert_eq!(
        (rig.lit(1.0, across(1000.0)), rig.lit(1.0, 0.25)),
        (true, false)
    );
}

// nornheim: SOFT-53
#[test]
fn heat_map_moves_a_frame_one_column_left_with_the_next_frame() {
    let mut rig = rig(HEAT_MAP);
    rig.frame(&flat(1.0), 0.0);
    let loud = rig.pixel(NEWEST, HEIGHT / 2);

    // Silence, long enough after for the levels to have fallen to nothing.
    rig.frame(&flat(0.0), 5.0);

    assert_eq!(
        (
            rig.pixel(NEWEST - 1, HEIGHT / 2),
            rig.pixel(NEWEST, HEIGHT / 2)
        ),
        (loud, BACKGROUND)
    );
}

// The grid.

/// Where the grid's dot for a point of pitch in a row is on the target, as
/// the shader places it: the row counted from the newest, which may be part
/// of the way to the next row, the level it stands at, and the seconds the
/// grid has turned for. In pixels from the top left.
fn dot_at(point: u32, row: f32, level: f32, seconds: f32) -> (u32, u32) {
    let (tilt, distance, focal) = (0.6f32, 3.4f32, 3.2f32);
    let x = point as f32 / 63.0 * 2.0 - 1.0;
    let y = level * 0.8;
    let z = 1.0 - row / 64.0 * 2.0;
    let turn = seconds * 0.35;
    let turned_x = x * turn.cos() + z * turn.sin();
    let turned_z = z * turn.cos() - x * turn.sin();
    let seen_y = y * tilt.cos() - turned_z * tilt.sin();
    let seen_z = y * tilt.sin() + turned_z * tilt.cos();
    let depth = distance - seen_z;
    let aspect = WIDTH as f32 / HEIGHT as f32;
    let across = turned_x / aspect * focal / depth;
    let up = (seen_y - 0.15) * focal / depth;
    (
        ((across + 1.0) / 2.0 * WIDTH as f32) as u32,
        ((1.0 - up) / 2.0 * HEIGHT as f32) as u32,
    )
}

impl Rig {
    /// Whether the grid's dot for a point of pitch in a row is drawn where
    /// it would be at this level.
    fn dot_is_lit(&self, point: u32, row: f32, level: f32) -> bool {
        let (x, y) = dot_at(point, row, level, self.time as f32);
        self.pixel(x, y) != BACKGROUND
    }
}

/// A grid whose four newest frames are of this spectrum: a row of the grid
/// is every fourth frame, so the fourth is the first to be the front row.
fn grid_after_four_frames_of(spectrum: &[f32]) -> Rig {
    let mut rig = rig(GRID);
    for _ in 0..4 {
        rig.frame(spectrum, 0.0);
    }
    rig
}

// nornheim: SOFT-53
#[test]
fn grid_of_silence_has_a_dot_for_a_point_on_the_ground() {
    let rig = grid_after_four_frames_of(&flat(0.0));

    assert!(rig.dot_is_lit(20, 30.0, 0.0));
}

// nornheim: SOFT-53
#[test]
fn target_beyond_the_grid_is_background() {
    let rig = grid_after_four_frames_of(&flat(0.0));

    assert_eq!(rig.pixel(2, 2), BACKGROUND);
}

// nornheim: SOFT-53
#[test]
fn front_row_of_the_grid_stands_at_the_level_of_the_newest_frame() {
    let rig = grid_after_four_frames_of(&flat(1.0));

    assert!(rig.dot_is_lit(32, 0.0, 1.0));
}

// nornheim: SOFT-53
#[test]
fn grid_loud_in_every_row_has_left_the_ground() {
    // 256 frames fill the 64 rows. The front row is the lowest on the
    // target, so where it stood on the ground nothing is left.
    let mut rig = rig(GRID);
    for _ in 0..256 {
        rig.frame(&flat(1.0), 0.0);
    }

    assert!(!rig.dot_is_lit(32, 0.0, 0.0));
}

// nornheim: SOFT-53
#[test]
fn row_behind_the_front_of_the_grid_is_of_the_frames_before() {
    // Silence was before the four loud frames: the second row is on the
    // ground.
    let rig = grid_after_four_frames_of(&flat(1.0));

    assert!(rig.dot_is_lit(32, 1.0, 0.0));
}

// nornheim: SOFT-53
#[test]
fn grid_has_pitch_across_it() {
    let rig = grid_after_four_frames_of(&tone(1000.0));

    // The point of 1 kHz is number 36 of 64; number 10 is 59 Hz.
    assert_eq!(
        (rig.dot_is_lit(36, 0.0, 1.0), rig.dot_is_lit(10, 0.0, 0.0)),
        (true, true)
    );
}

// nornheim: SOFT-53
#[test]
fn rows_of_the_grid_slide_back_a_quarter_of_the_way_with_each_frame() {
    let mut rig = grid_after_four_frames_of(&flat(1.0));

    rig.frame(&flat(1.0), 0.0);

    // The loud row that was at the front is a quarter of a row back.
    assert!(rig.dot_is_lit(32, 0.25, 1.0));
}

// nornheim: SOFT-53
#[test]
fn grid_has_turned_with_the_time_the_frame_is_told() {
    let mut rig = rig(GRID);
    rig.time = 2.0;
    for _ in 0..4 {
        rig.frame(&flat(1.0), 0.0);
    }

    // A corner of the front row, where the grid has turned by 0.7 radians,
    // and where that corner was before it turned.
    let before = dot_at(63, 0.0, 1.0, 0.0);
    assert_eq!(
        (
            rig.dot_is_lit(63, 0.0, 1.0),
            rig.pixel(before.0, before.1) != BACKGROUND
        ),
        (true, false)
    );
}

// nornheim: SOFT-53
#[test]
fn style_changed_to_grid_shows_the_frames_drawn_before_the_change() {
    let mut rig = rig(BARS);
    for _ in 0..3 {
        rig.frame(&flat(1.0), 0.0);
    }

    rig.visualizer
        .set_param(0, ParamValue::Choice(GRID))
        .unwrap();
    rig.frame(&flat(1.0), 0.0);

    assert!(rig.dot_is_lit(32, 0.0, 1.0));
}

// nornheim: SOFT-53
#[test]
fn drawing_the_grid_makes_no_call_that_is_not_valid() {
    let mut rig = rig(GRID);
    rig.frame(&flat(0.5), 0.016);
    rig.visualizer.resize(surface(300, 200)).unwrap();
    rig.target = target(&rig.device, 300, 200);

    rig.frame(&flat(0.5), 0.016);

    assert_eq!(rig.invalid_calls(), [""; 0]);
}

// The style.

// nornheim: SOFT-53
#[test]
fn style_changed_to_line_draws_the_next_frame_as_a_line() {
    let mut rig = rig(BARS);
    rig.frame(&flat(magnitude_of(0.5)), 0.0);

    rig.visualizer
        .set_param(0, ParamValue::Choice(LINE))
        .unwrap();
    rig.frame(&flat(magnitude_of(0.5)), 0.0);

    // In bars the space between two bars is background from top to bottom;
    // the line runs through it.
    assert!(rig.lit(17.0 / 32.0 + 0.001, 0.5));
}

// nornheim: SOFT-53
#[test]
fn style_changed_to_heat_map_shows_the_frames_drawn_before_the_change() {
    let mut rig = rig(BARS);
    rig.frame(&flat(1.0), 0.0);
    rig.frame(&flat(0.0), 5.0);

    rig.visualizer
        .set_param(0, ParamValue::Choice(HEAT_MAP))
        .unwrap();
    rig.frame(&flat(0.0), 5.0);

    // The loud frame was two frames ago.
    assert!(
        rig.pixel(NEWEST - 2, HEIGHT / 2) != BACKGROUND
            && rig.pixel(NEWEST - 1, HEIGHT / 2) == BACKGROUND
    );
}

// nornheim: SOFT-53
#[test]
fn changing_the_style_makes_no_call_that_is_not_valid() {
    let mut rig = rig(BARS);
    for style in [LINE, HEAT_MAP, GRID, BARS] {
        rig.visualizer
            .set_param(0, ParamValue::Choice(style))
            .unwrap();
        rig.frame(&flat(0.5), 0.016);
    }

    assert_eq!(rig.invalid_calls(), [""; 0]);
}

// Silence, a resize, and what the plugin holds.

// nornheim: SOFT-53
#[test]
fn bars_fall_to_the_background_when_the_sound_stops() {
    let mut rig = rig(BARS);
    rig.frame(&flat(1.0), 0.0);

    rig.frame(&flat(0.0), 5.0);

    assert_eq!(rig.at(A_BAR, 0.05), BACKGROUND);
}

// nornheim: SOFT-53
#[test]
fn bars_have_fallen_half_way_after_half_the_time_the_fall_takes() {
    let mut rig = rig(BARS);
    rig.frame(&flat(1.0), 0.0);

    rig.frame(&flat(0.0), 0.3);

    assert_eq!((rig.lit(A_BAR, 0.47), rig.lit(A_BAR, 0.53)), (true, false));
}

// nornheim: SOFT-53
#[test]
fn frame_after_a_resize_fills_the_new_target_to_its_far_corner() {
    let mut rig = rig(BARS);
    rig.frame(&flat(1.0), 0.0);

    rig.visualizer.resize(surface(300, 200)).unwrap();
    rig.target = target(&rig.device, 300, 200);
    rig.frame(&flat(1.0), 0.0);

    // The last bar is lit to the top; its middle is 4.7 pixels from the
    // right edge of a target 300 wide.
    assert!(rig.pixel(295, 2) != BACKGROUND && rig.pixel(295, 197) != BACKGROUND);
}

// nornheim: SOFT-53
#[test]
fn frame_after_a_resize_makes_no_call_that_is_not_valid() {
    let mut rig = rig(HEAT_MAP);
    rig.frame(&flat(1.0), 0.0);

    rig.visualizer.resize(surface(300, 200)).unwrap();
    rig.target = target(&rig.device, 300, 200);
    rig.frame(&flat(1.0), 0.0);

    assert_eq!(rig.invalid_calls(), [""; 0]);
}

// nornheim: SOFT-53
#[test]
fn plugin_holds_the_same_gpu_memory_after_a_hundred_frames_as_after_the_first() {
    let mut rig = rig(HEAT_MAP);
    rig.frame(&flat(0.5), 0.016);
    let after_the_first = rig.visualizer.gpu().memory_used();

    for _ in 0..100 {
        rig.frame(&flat(0.5), 0.016);
    }

    assert_eq!(rig.visualizer.gpu().memory_used(), after_the_first);
}

// nornheim: SOFT-53
#[test]
fn plugin_holds_the_same_number_of_gpu_objects_after_a_hundred_frames_as_after_the_first() {
    let mut rig = rig(BARS);
    rig.frame(&flat(0.5), 0.016);
    let after_the_first = rig.visualizer.gpu().objects();

    for _ in 0..100 {
        rig.frame(&flat(0.5), 0.016);
    }

    assert_eq!(rig.visualizer.gpu().objects(), after_the_first);
}
