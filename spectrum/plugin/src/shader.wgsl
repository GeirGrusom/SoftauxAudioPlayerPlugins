// The spectrum analyser's shader.
//
// Bars, the line and the heat map are drawn by a triangle that covers the
// target, with a colour for each pixel worked out from where the pixel is.
// The grid is drawn as points: a dot for each point of pitch in each of a
// number of past moments, placed in space and seen from a camera.

struct Uniforms {
    // The target's size in pixels.
    size: vec2<f32>,
    // 0: bars, 1: line, 2: heat map, 3: grid.
    style: u32,
    // The column of the history that holds the newest levels.
    newest: u32,
    // Seconds since the visualizer was started, and three numbers unused.
    time: vec4<f32>,
    // The 64 levels, four to a vector, from the lowest pitch up.
    levels: array<vec4<f32>, 16>,
}

@group(0) @binding(0) var<uniform> uniforms: Uniforms;
// The levels of the last frames: a column a frame, a row a point of pitch.
@group(0) @binding(1) var history: texture_2d<f32>;

const POINTS: u32 = 64u;
const BARS: u32 = 32u;
const BACKGROUND: vec3<f32> = vec3<f32>(0.035, 0.043, 0.071);

@vertex
fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    var corners = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(3.0, 1.0),
    );
    return vec4<f32>(corners[index], 0.0, 1.0);
}

fn level(point: u32) -> f32 {
    let at = min(point, POINTS - 1u);
    return uniforms.levels[at / 4u][at % 4u];
}

// The colour of a loudness from 0 to 1: dark and cool when quiet, bright
// and warm when loud.
fn ramp(loudness: f32) -> vec3<f32> {
    let cool = vec3<f32>(0.10, 0.22, 0.55);
    let mid = vec3<f32>(0.10, 0.75, 0.70);
    let warm = vec3<f32>(0.98, 0.82, 0.25);
    let hot = vec3<f32>(1.00, 0.35, 0.20);
    let t = clamp(loudness, 0.0, 1.0);
    if t < 0.4 {
        return mix(cool, mid, t / 0.4);
    }
    if t < 0.8 {
        return mix(mid, warm, (t - 0.4) / 0.4);
    }
    return mix(warm, hot, (t - 0.8) / 0.2);
}

// x runs from 0 at the left to 1 at the right, y from 0 at the bottom to 1
// at the top.
fn bars(x: f32, y: f32) -> vec3<f32> {
    let place = x * f32(BARS);
    let bar = min(u32(place), BARS - 1u);
    let height = max(level(bar * 2u), level(bar * 2u + 1u));
    // A tenth of a bar's width is left free on either side of it.
    let within = fract(place);
    if within < 0.1 || within > 0.9 || y >= height {
        return BACKGROUND;
    }
    return ramp(y);
}

fn line(x: f32, y: f32) -> vec3<f32> {
    let place = x * f32(POINTS - 1u);
    let point = u32(place);
    let height = mix(level(point), level(point + 1u), fract(place));
    // The line is three pixels thick; under it the area is filled faintly.
    let distance = abs(y - height) * uniforms.size.y;
    if distance < 1.5 {
        return ramp(height);
    }
    if y < height {
        return mix(BACKGROUND, ramp(height), 0.25);
    }
    return BACKGROUND;
}

fn heat_map(x: f32, y: f32) -> vec3<f32> {
    let columns = textureDimensions(history).x;
    // The right edge is the newest column; a column further left is a frame
    // older.
    let age = min(u32((1.0 - x) * f32(columns)), columns - 1u);
    let column = (uniforms.newest + columns - age) % columns;
    let row = min(u32(y * f32(POINTS)), POINTS - 1u);
    let loudness = textureLoad(history, vec2<u32>(column, row), 0).r;
    return mix(BACKGROUND, ramp(loudness), smoothstep(0.0, 0.15, loudness));
}

@fragment
fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let x = position.x / uniforms.size.x;
    let y = 1.0 - position.y / uniforms.size.y;
    var colour = BACKGROUND;
    switch uniforms.style {
        case 1u: {
            colour = line(x, y);
        }
        case 2u: {
            colour = heat_map(x, y);
        }
        default: {
            colour = bars(x, y);
        }
    }
    return vec4<f32>(colour, 1.0);
}

// The grid: the heat map as a landscape of points. Pitch runs across it,
// time runs into it, and a point stands as high as its moment was loud at
// its pitch. The whole of it turns slowly.

// How many moments deep the grid is, and how many frames apart they are.
const GRID_ROWS: u32 = 64u;
const GRID_STEP: u32 = 4u;
// Radians a second.
const GRID_TURN: f32 = 0.35;
// How far the camera looks down on the grid, in radians, how far away it
// is, and how strongly it magnifies.
const GRID_TILT: f32 = 0.6;
const GRID_DISTANCE: f32 = 3.4;
const GRID_FOCAL: f32 = 3.2;
// How high a point at full level stands; the grid is 2 wide and 2 deep.
const GRID_HEIGHT: f32 = 0.8;
// The radius of a dot at the middle of the grid, as a part of the target's
// height, and the least it is in pixels.
const GRID_DOT: f32 = 0.0035;
const GRID_DOT_LEAST: f32 = 1.2;
const GRID_QUIET: vec3<f32> = vec3<f32>(0.10, 0.15, 0.26);

struct GridVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) colour: vec3<f32>,
    // Where in the dot's square this corner is, from -1 to 1 either way.
    @location(1) corner: vec2<f32>,
}

@vertex
fn grid_vertex(@builtin(vertex_index) index: u32) -> GridVertex {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, 1.0),
    );
    let corner = corners[index % 6u];
    let which = index / 6u;
    let point = which % POINTS;
    let row = which / POINTS;

    // A row keeps the moment it shows while it moves back: the rows are the
    // history's every fourth column, and between two of those frames they
    // slide a quarter of the way to the next row each frame.
    let columns = textureDimensions(history).x;
    let front = uniforms.newest - uniforms.newest % GRID_STEP;
    let column = (front + columns - row * GRID_STEP) % columns;
    let slide = f32(uniforms.newest % GRID_STEP) / f32(GRID_STEP);
    let loudness = textureLoad(history, vec2<u32>(column, point), 0).r;
    let age = (f32(row) + slide) / f32(GRID_ROWS);

    // In the grid's own space: x across, y up, z towards the newest moment.
    let x = f32(point) / f32(POINTS - 1u) * 2.0 - 1.0;
    let y = loudness * GRID_HEIGHT;
    let z = 1.0 - age * 2.0;
    // Turned about the upright axis, then tipped towards the camera, which
    // looks along z from in front.
    let turn = uniforms.time.x * GRID_TURN;
    let turned_x = x * cos(turn) + z * sin(turn);
    let turned_z = z * cos(turn) - x * sin(turn);
    let seen_y = y * cos(GRID_TILT) - turned_z * sin(GRID_TILT);
    let seen_z = y * sin(GRID_TILT) + turned_z * cos(GRID_TILT);
    let depth = GRID_DISTANCE - seen_z;
    // The grid is drawn to fill a target 1.6 times as wide as it is tall,
    // or wider; in a narrower one it is made smaller, so that its corners
    // stay inside as it turns.
    let aspect = uniforms.size.x / uniforms.size.y;
    let fit = min(1.0, aspect / 1.6);
    let centre = vec2<f32>(turned_x / aspect, seen_y - 0.15) * fit * GRID_FOCAL / depth;
    // A dot is larger the nearer it is.
    let radius = max(GRID_DOT * uniforms.size.y, GRID_DOT_LEAST) * GRID_DISTANCE / depth;

    var out: GridVertex;
    out.position = vec4<f32>(centre + corner * radius * 2.0 / uniforms.size, 0.5, 1.0);
    // Loud is bright and warm; a quiet point is a faint dot, so that the
    // grid is there to see when nothing sounds. Older moments are dimmer.
    let colour = mix(GRID_QUIET, ramp(loudness), smoothstep(0.0, 0.25, loudness));
    out.colour = colour * mix(1.0, 0.45, age);
    out.corner = corner;
    return out;
}

@fragment
fn grid_fragment(in: GridVertex) -> @location(0) vec4<f32> {
    if dot(in.corner, in.corner) > 1.0 {
        discard;
    }
    return vec4<f32>(in.colour, 1.0);
}
