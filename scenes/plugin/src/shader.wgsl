// The scene visualizer's shader.
//
// The tentacles are drawn first, into a picture of the plugin's own that
// can hold colours brighter than white. Each stretch between two joints is
// a strip that faces the camera and is shaded as the round tube it stands
// for. That picture is then made small and blurred, and the blur is added
// back over it as a glow when it is put on the target.

const TENTACLES: u32 = 24u;
const JOINTS: u32 = 48u;
const STRETCHES: u32 = JOINTS - 1u;

// How thick a tentacle is at its root and at its tip, in the scene's own
// measure, where a tentacle at its longest is 1 long.
const THICK: f32 = 0.030;
const THIN: f32 = 0.004;

struct Scene {
    view_projection: mat4x4<f32>,
    // Where the camera is.
    eye: vec4<f32>,
    // x: how loud it is, from 0 to 1. y: how far along the tentacles the
    // pulse of the last beat is. z: how strong that pulse is. w: where in
    // the round of colours the scene is, in turns.
    look: vec4<f32>,
    // The joints, tentacle after tentacle, each from its root to its tip.
    joints: array<vec4<f32>, 1152>,
}

struct Blur {
    // The step from one sample to the next, in parts of the picture.
    step: vec2<f32>,
    unused: vec2<f32>,
}

@group(0) @binding(0) var<uniform> scene: Scene;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var smooth_sampler: sampler;
@group(0) @binding(3) var glow: texture_2d<f32>;
@group(0) @binding(4) var<uniform> blur: Blur;

struct Strip {
    @builtin(position) position: vec4<f32>,
    // From -1 at one edge of the strip to 1 at the other.
    @location(0) across: f32,
    // From 0 at the root to 1 at the tip.
    @location(1) along: f32,
    // The direction across the strip, and the one towards the camera.
    @location(2) side: vec3<f32>,
    @location(3) towards_eye: vec3<f32>,
}

// How strong the pulse of a beat is at a place along a tentacle.
fn pulse_at(along: f32) -> f32 {
    let away = (along - scene.look.y) / 0.09;
    return scene.look.z * exp(-away * away);
}

@vertex
fn tentacle_vertex(
    @builtin(vertex_index) corner: u32,
    @builtin(instance_index) stretch: u32,
) -> Strip {
    // Two triangles: which end of the stretch, and which edge of the strip.
    var ends = array<u32, 6>(0u, 0u, 1u, 1u, 0u, 1u);
    var edges = array<f32, 6>(-1.0, 1.0, -1.0, -1.0, 1.0, 1.0);
    let tentacle = stretch / STRETCHES;
    let joint = stretch % STRETCHES + ends[corner];
    let first = tentacle * JOINTS;
    let here = scene.joints[first + joint].xyz;
    // The way the tentacle runs here: from the joint before to the one
    // after, so that two stretches meet in the same edge.
    let before = scene.joints[first + max(joint, 1u) - 1u].xyz;
    let after = scene.joints[first + min(joint + 1u, JOINTS - 1u)].xyz;
    let run = after - before;
    let towards_eye = normalize(scene.eye.xyz - here);
    let square = cross(run, towards_eye);
    let length = length(square);
    // A tentacle that points straight at the camera has no side to it.
    let side = select(vec3<f32>(1.0, 0.0, 0.0), square / max(length, 1e-9), length > 1e-6);

    let along = f32(joint) / f32(JOINTS - 1u);
    let radius = mix(THICK, THIN, along) * (1.0 + 0.8 * pulse_at(along));

    var strip: Strip;
    strip.position = scene.view_projection * vec4<f32>(here + side * edges[corner] * radius, 1.0);
    strip.across = edges[corner];
    strip.along = along;
    strip.side = side;
    strip.towards_eye = towards_eye;
    return strip;
}

// The colour at a place in the round of colours, in turns.
fn colour_of(turn: f32) -> vec3<f32> {
    let around = 6.2831853 * (turn + vec3<f32>(0.0, 0.33, 0.67));
    return 0.5 + 0.5 * cos(around);
}

@fragment
fn tentacle_fragment(strip: Strip) -> @location(0) vec4<f32> {
    // The strip stands for a round tube: across it the surface turns from
    // facing one side, through facing the camera, to facing the other.
    let across = clamp(strip.across, -1.0, 1.0);
    let facing = sqrt(1.0 - across * across);
    let normal = normalize(strip.side * across + normalize(strip.towards_eye) * facing);
    let light = normalize(vec3<f32>(-0.5, 0.8, 0.6));
    let lit = 0.25 + 0.75 * max(dot(normal, light), 0.0);

    // The colour runs through a third of the round from root to tip.
    let colour = colour_of(scene.look.w + strip.along * 0.33);
    let loud = 0.45 + 0.55 * scene.look.x;
    let pulse = pulse_at(strip.along);
    // What the tube gives off by itself is what glows; the pulse of a beat
    // is brighter than white.
    let shine = colour * (lit * loud + 0.35 * loud) + (colour * 0.6 + 0.4) * pulse * 2.5;
    return vec4<f32>(shine, 1.0);
}

struct Whole {
    @builtin(position) position: vec4<f32>,
    // From 0 at the left to 1, and from 0 at the top to 1.
    @location(0) at: vec2<f32>,
}

// A triangle that covers the whole target.
@vertex
fn whole_vertex(@builtin(vertex_index) index: u32) -> Whole {
    var corners = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(3.0, 1.0),
    );
    var whole: Whole;
    whole.position = vec4<f32>(corners[index], 0.0, 1.0);
    whole.at = vec2<f32>(corners[index].x * 0.5 + 0.5, 0.5 - corners[index].y * 0.5);
    return whole;
}

// The picture at a quarter of its size: each pixel the mean of sixteen.
@fragment
fn smaller_fragment(whole: Whole) -> @location(0) vec4<f32> {
    let pixel = 1.0 / vec2<f32>(textureDimensions(picture));
    var sum = vec3<f32>(0.0);
    sum += textureSampleLevel(picture, smooth_sampler, whole.at + pixel * vec2<f32>(-1.0, -1.0), 0.0).rgb;
    sum += textureSampleLevel(picture, smooth_sampler, whole.at + pixel * vec2<f32>(1.0, -1.0), 0.0).rgb;
    sum += textureSampleLevel(picture, smooth_sampler, whole.at + pixel * vec2<f32>(-1.0, 1.0), 0.0).rgb;
    sum += textureSampleLevel(picture, smooth_sampler, whole.at + pixel * vec2<f32>(1.0, 1.0), 0.0).rgb;
    return vec4<f32>(sum * 0.25, 1.0);
}

// The picture blurred along one direction. Each sample but the middle one
// is taken between two pixels, and so is the mean of both.
@fragment
fn blur_fragment(whole: Whole) -> @location(0) vec4<f32> {
    // A bell curve three pixels wide to either side, eight pixels out.
    var offsets = array<f32, 4>(1.458, 3.404, 5.35, 7.31);
    var weights = array<f32, 4>(0.2333, 0.1360, 0.0513, 0.0127);
    var sum = textureSampleLevel(picture, smooth_sampler, whole.at, 0.0).rgb * 0.1335;
    for (var tap = 0; tap < 4; tap++) {
        let away = blur.step * offsets[tap];
        sum += textureSampleLevel(picture, smooth_sampler, whole.at + away, 0.0).rgb * weights[tap];
        sum += textureSampleLevel(picture, smooth_sampler, whole.at - away, 0.0).rgb * weights[tap];
    }
    return vec4<f32>(sum, 1.0);
}

// The picture with its glow, as the screen shows colours: what is brighter
// than white is brought down softly, not cut off.
@fragment
fn final_fragment(whole: Whole) -> @location(0) vec4<f32> {
    let sharp = textureSampleLevel(picture, smooth_sampler, whole.at, 0.0).rgb;
    let soft = textureSampleLevel(glow, smooth_sampler, whole.at, 0.0).rgb;
    let light = sharp + soft * 1.4;
    let shown = 1.0 - exp(-light * 1.3);
    return vec4<f32>(pow(shown, vec3<f32>(1.0 / 2.2)), 1.0);
}
