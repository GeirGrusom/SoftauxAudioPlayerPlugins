//! The scene visualizer's plugin package, run by the player's
//! Visualization Host: frames are drawn for sound that is known, and the
//! picture is read back.
//!
//! The tests need a GPU, or a software one such as Mesa's lavapipe.

use std::io::Cursor;
use std::sync::Arc;
use std::time::{Duration, Instant};

use softaux_plugin_host::bindings::types::ParamValue;
use softaux_plugin_host::component::check_component;
use softaux_plugin_host::engine;
use softaux_plugin_host::host_state::Assets;
use softaux_plugin_host::manifest::{ParamKind, PluginKind, Scale};
use softaux_plugin_host::package::{Package, PackageLimits, read_package};
use softaux_plugin_host::sandbox::{InstanceConfig, PluginRuntime};
use softaux_plugin_tests::SCENES_PACKAGE;
use softaux_visualization_host::bindings::gpu::GpuTextureFormat;
use softaux_visualization_host::gpu::{self, GpuState, virtual_features, virtual_limits};
use softaux_visualization_host::visualizer::{
    AudioFrame, FrameInfo, SurfaceInfo, Visualizer, VisualizerTimes,
};
use wasmtime::component::Component;

/// The target: twice as wide as it is tall. A row of it is a whole number
/// of the 256 bytes rows are read back in.
const WIDTH: u32 = 512;
const HEIGHT: u32 = 256;

const RATE: u32 = 48_000;
/// The number of bands the host gives.
const BANDS: usize = 32;

/// The time from one frame to the next.
const FRAME: f64 = 1.0 / 60.0;

fn package() -> Package {
    read_package(Cursor::new(SCENES_PACKAGE), &PackageLimits::default()).unwrap()
}

/// What is heard in a frame.
#[derive(Clone, Copy)]
enum Sound {
    Silence,
    /// A sine at full scale in every band and both channels.
    Loud,
    /// A sine at full scale in the lowest band alone.
    Bass,
}

impl Sound {
    fn frame(self) -> AudioFrame {
        let (bands, rms) = match self {
            Sound::Silence => (vec![0.0; BANDS], 0.0),
            Sound::Loud => (vec![0.5; BANDS], std::f32::consts::FRAC_1_SQRT_2),
            Sound::Bass => {
                let mut bands = vec![0.0; BANDS];
                bands[0] = 0.5;
                (bands, 0.0)
            }
        };
        AudioFrame {
            sample_rate: RATE,
            channels: 2,
            waveform: Vec::new(),
            spectrum: Vec::new(),
            bands,
            peak: vec![rms; 2],
            rms: vec![rms; 2],
        }
    }
}

/// A picture read back: its pixels' red, green and blue, row after row
/// from the top.
struct Picture {
    width: u32,
    height: u32,
    pixels: Vec<[u8; 3]>,
}

impl Picture {
    fn at(&self, x: u32, y: u32) -> [u8; 3] {
        self.pixels[(y * self.width + x) as usize]
    }

    /// How bright a pixel is: the sum of its red, green and blue.
    fn brightness(&self, x: u32, y: u32) -> u32 {
        self.at(x, y).iter().map(|&part| u32::from(part)).sum()
    }

    /// Every pixel with where it is: x, y, and how far it is from the
    /// middle of the picture as a part of the picture's height.
    fn places(&self) -> impl Iterator<Item = (u32, u32, f32)> {
        let (width, height) = (self.width, self.height);
        (0..height).flat_map(move |y| {
            (0..width).map(move |x| {
                let across = x as f32 + 0.5 - width as f32 / 2.0;
                let down = y as f32 + 0.5 - height as f32 / 2.0;
                (x, y, (across * across + down * down).sqrt() / height as f32)
            })
        })
    }

    /// How many pixels further from the middle than `away` show anything
    /// but black. A GPU may round a colour either way, so black is up to 1.
    fn lit_beyond(&self, away: f32) -> usize {
        self.places()
            .filter(|&(x, y, from_middle)| from_middle > away && self.brightness(x, y) > 3)
            .count()
    }

    /// The brightness of all the pixels nearer the middle than `within`,
    /// taken together.
    fn brightness_within(&self, within: f32) -> u32 {
        self.places()
            .filter(|&(_, _, from_middle)| from_middle < within)
            .map(|(x, y, _)| self.brightness(x, y))
            .sum()
    }

    /// How many pixels show anything but black in each quarter of the
    /// picture: top left, top right, bottom left, bottom right.
    fn lit_in_quarters(&self) -> [usize; 4] {
        let mut lit = [0; 4];
        for (x, y, _) in self.places() {
            if self.brightness(x, y) > 3 {
                let quarter =
                    usize::from(x >= self.width / 2) + 2 * usize::from(y >= self.height / 2);
                lit[quarter] += 1;
            }
        }
        lit
    }
}

/// The visualizer running on a device, and a target to draw into.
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

/// Starts the visualizer as the player's host starts one, with the memory
/// its manifest asks for and its strength as the manifest has it.
fn rig() -> Rig {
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
        &[ParamValue::Number(1.0)],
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

impl Rig {
    /// Draws a frame with this sound, a sixtieth of a second after the
    /// frame before.
    fn frame(&mut self, sound: Sound) {
        let view = self
            .target
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.time += FRAME;
        let info = FrameInfo {
            time: self.time,
            delta: FRAME,
            playing: true,
            position_seconds: 0.0,
        };
        self.visualizer.frame(info, &sound.frame(), view).unwrap();
    }

    /// Draws frames with this sound for `seconds`.
    fn frames(&mut self, sound: Sound, seconds: f64) {
        for _ in 0..(seconds / FRAME).round() as usize {
            self.frame(sound);
        }
    }

    /// The target as it is.
    fn picture(&self) -> Picture {
        let (width, height) = (self.target.width(), self.target.height());
        // Rows are read back padded to a whole number of 256 bytes.
        let row = (width * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(row * height),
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
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |result| {
            result.expect("the buffer maps")
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("the device finishes the copy");
        let bytes = slice.get_mapped_range().expect("the range is mapped");
        let pixels = bytes
            .chunks(row as usize)
            .flat_map(|row| row[..width as usize * 4].chunks(4))
            .map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect();
        Picture {
            width,
            height,
            pixels,
        }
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

// nornheim: SOFT-93/AC1
#[test]
fn package_declares_a_visualizer_with_a_strength_from_nought_to_two() {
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
                "strength",
                &ParamKind::Float {
                    min: 0.0,
                    max: 2.0,
                    default: 1.0,
                    scale: Scale::Linear,
                    step: Some(0.05),
                }
            )]
        )
    );
}

// nornheim: SOFT-93/AC1
#[test]
fn packaged_component_passes_the_hosts_check_of_its_world() {
    let package = package();

    assert_eq!(
        check_component(&package.manifest, &package.component),
        Ok(())
    );
}

// The tentacles.

// nornheim: SOFT-93/AC2
#[test]
fn tentacles_reach_further_from_the_middle_with_sound_than_in_silence() {
    let mut quiet = rig();
    let mut loud = rig();

    quiet.frames(Sound::Silence, 0.5);
    loud.frames(Sound::Loud, 0.5);

    // A third of the picture's height from the middle is beyond where the
    // tentacles end in silence.
    let (in_silence, with_sound) = (
        quiet.picture().lit_beyond(0.33),
        loud.picture().lit_beyond(0.33),
    );
    assert!(
        with_sound > in_silence + 500,
        "{with_sound} lit with sound, {in_silence} in silence"
    );
}

#[test]
fn tentacles_are_drawn_in_silence() {
    let mut rig = rig();

    rig.frames(Sound::Silence, 0.1);

    let lit = rig.picture().lit_beyond(0.05);
    assert!(lit > 1000, "{lit}");
}

#[test]
fn tentacles_have_moved_after_a_second_of_silence() {
    let mut rig = rig();
    rig.frames(Sound::Silence, 0.1);
    let before = rig.picture();

    rig.frames(Sound::Silence, 1.0);

    let after = rig.picture();
    let changed = before
        .places()
        .filter(|&(x, y, _)| before.brightness(x, y).abs_diff(after.brightness(x, y)) > 30)
        .count();
    assert!(changed > 300, "{changed}");
}

// nornheim: SOFT-93/AC3
#[test]
fn beat_makes_the_middle_brighter_than_it_was_the_frame_before() {
    let mut rig = rig();
    rig.frames(Sound::Silence, 1.0);
    let before = rig.picture().brightness_within(0.06);

    rig.frame(Sound::Bass);

    let at_the_beat = rig.picture().brightness_within(0.06);
    assert!(
        at_the_beat as f32 > before as f32 * 1.2,
        "{at_the_beat} at the beat, {before} before"
    );
}

// The glow.

// nornheim: SOFT-93/AC4
#[test]
fn pixels_beside_the_brightest_of_a_tentacle_are_lit_and_dimmer_than_it() {
    let mut rig = rig();
    rig.frames(Sound::Loud, 0.5);
    let picture = rig.picture();

    // The brightest pixel away from the middle, where the tentacles are
    // apart, and the darkest of the pixels ten from it in the four
    // directions: further than a tentacle is thick, and within its glow.
    let (x, y, _) = picture
        .places()
        .filter(|&(x, y, from_middle)| {
            from_middle > 0.25 && (10..WIDTH - 10).contains(&x) && (10..HEIGHT - 10).contains(&y)
        })
        .max_by_key(|&(x, y, _)| picture.brightness(x, y))
        .unwrap();
    let brightest = picture.brightness(x, y);
    let beside = [(x - 10, y), (x + 10, y), (x, y - 10), (x, y + 10)]
        .map(|(x, y)| picture.brightness(x, y))
        .into_iter()
        .min()
        .unwrap();

    assert!(
        3 < beside && beside < brightest,
        "{beside} beside, {brightest} at the brightest"
    );
}

// nornheim: SOFT-93/AC5
#[test]
fn corners_of_the_picture_are_black() {
    let mut rig = rig();
    rig.frames(Sound::Loud, 0.5);
    let picture = rig.picture();

    let corners = [
        (0, 0),
        (WIDTH - 1, 0),
        (0, HEIGHT - 1),
        (WIDTH - 1, HEIGHT - 1),
    ]
    .map(|(x, y)| picture.at(x, y));

    assert_eq!(corners, [[0, 0, 0]; 4]);
}

// The target.

// nornheim: SOFT-93/AC6
#[test]
fn tentacles_are_in_every_quarter_of_a_target_of_another_size() {
    let mut rig = rig();
    rig.frames(Sound::Loud, 0.2);
    rig.visualizer.resize(surface(256, 512)).unwrap();
    rig.target = target(&rig.device, 256, 512);

    rig.frames(Sound::Loud, 0.3);

    let fewest = rig.picture().lit_in_quarters().into_iter().min().unwrap();
    assert!(fewest > 500, "{fewest}");
}

// nornheim: SOFT-93/AC7
#[test]
fn drawing_and_resizing_make_no_call_that_is_not_valid() {
    let mut rig = rig();
    rig.frames(Sound::Loud, 0.1);
    rig.visualizer.resize(surface(300, 200)).unwrap();
    rig.target = target(&rig.device, 300, 200);

    rig.frames(Sound::Loud, 0.1);

    assert_eq!(rig.invalid_calls(), [""; 0]);
}

#[test]
fn target_larger_than_the_tentacles_are_drawn_at_is_filled() {
    let mut rig = rig();
    rig.visualizer.resize(surface(2560, 1440)).unwrap();
    rig.target = target(&rig.device, 2560, 1440);

    rig.frames(Sound::Loud, 0.3);

    let fewest = rig.picture().lit_in_quarters().into_iter().min().unwrap();
    assert!(fewest > 10_000, "{fewest}");
}

// The strength.

#[test]
fn tentacles_at_a_strength_of_nought_are_as_in_silence_whatever_plays() {
    let mut quiet = rig();
    let mut unmoved = rig();
    unmoved
        .visualizer
        .set_param(0, ParamValue::Number(0.0))
        .unwrap();

    quiet.frames(Sound::Silence, 0.5);
    unmoved.frames(Sound::Loud, 0.5);

    let (quiet, unmoved) = (quiet.picture(), unmoved.picture());
    let differing = quiet
        .places()
        .filter(|&(x, y, _)| quiet.at(x, y) != unmoved.at(x, y))
        .count();
    assert_eq!(differing, 0);
}

// How long a frame takes.

// nornheim: SOFT-93/AC8
#[test]
#[ignore = "a measurement, which depends on the machine"]
fn frame_takes_the_processor_less_than_the_eight_milliseconds_the_host_allows() {
    let mut rig = rig();
    rig.frames(Sound::Loud, 0.5);

    let mut times: Vec<Duration> = (0..120)
        .map(|_| {
            let started = Instant::now();
            rig.frame(Sound::Loud);
            started.elapsed()
        })
        .collect();
    times.sort();

    // The slowest but a few, which are the machine's and not the plugin's.
    let slow = times[times.len() * 95 / 100];
    println!("median {:?}, slow {slow:?}", times[times.len() / 2]);
    assert!(slow < Duration::from_millis(8), "{slow:?}");
}
