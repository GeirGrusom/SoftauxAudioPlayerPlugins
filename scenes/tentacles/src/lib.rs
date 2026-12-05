//! The shape of the tentacle scene: where every joint of every tentacle is
//! in one frame, from the time and from what the music is doing.
//!
//! A tentacle is a chain of joints that starts at the centre. Each joint is
//! one step from the joint before, in the direction of the step before
//! turned a little. How much it is turned is a wave that travels from the
//! root to the tip, so a small turn near the root swings the whole
//! tentacle and the wave is seen running outward.
//!
//! Nothing is drawn here. This is arithmetic of the Softaux scene
//! visualizer plugin, kept apart from the plugin so that it builds and is
//! tested natively. It uses no `unsafe`.

use std::f32::consts::{PI, TAU};

use softaux_scenes_motion::Motion;

/// A point or a direction in the scene. The centre is the origin.
pub type Point = [f32; 3];

/// How many tentacles there are.
pub const TENTACLES: usize = 24;

/// How many joints a tentacle has, the one at the centre included.
pub const JOINTS: usize = 48;

/// How long a tentacle is when the sound is at its loudest. The scene is
/// drawn so that this fits in view.
pub const REACH: f32 = 1.0;

/// The part of [`REACH`] a tentacle has in silence.
pub const REACH_AT_REST: f32 = 0.7;

/// The most a joint turns from the wave, in radians, when the tentacles
/// sway by themselves and nothing is heard.
pub const SWAY: f32 = 0.02;

/// What a bass at its loudest adds to that, at a strength of 1.
pub const BASS_BEND: f32 = 0.04;

/// The most a joint at the tip turns from the ripple, with the treble at
/// its loudest and a strength of 1.
pub const TREBLE_RIPPLE: f32 = 0.12;

/// How long a movement made at the root takes to reach the tip. This is
/// what makes the tentacles swim: a joint does what the joint before it
/// did a moment ago.
pub const TRAVEL_SECONDS: f32 = 1.2;

/// The time from one joint doing something to the next doing it.
pub const STEP_SECONDS: f32 = TRAVEL_SECONDS / (JOINTS - 1) as f32;

/// How many strokes a second the roots make in silence.
pub const STROKE_SPEED: f32 = 0.8;

/// What a middle at its loudest adds to that, at a strength of 1.
pub const MIDDLE_SPEED: f32 = 0.7;

/// How fast the roots sway the other way, as a part of the speed of the
/// stroke. Not a simple part of it, so that the two do not fall in step.
pub const SIDE_SPEED: f32 = 0.77;

/// The most a joint turns from the sound's own wave, when that is at its
/// largest and the strength is 1.
pub const KICK_BEND: f32 = 0.06;

/// How many times larger the sound's wave is taken to be than it is: the
/// slow part of it, which is what is used, is small.
pub const KICK_GAIN: f32 = 4.0;

/// How many ripples there are along a tentacle at once.
pub const RIPPLES_ALONG: f32 = 7.0;

/// How fast the ripple travels, in turns of its phase a second.
pub const RIPPLE_SPEED: f32 = 1.7;

/// How fast the whole bunch turns about the upright axis, in turns a
/// second.
pub const TURN_SPEED: f32 = 0.02;

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalized(a: Point) -> Point {
    let length = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    [a[0] / length, a[1] / length, a[2] / length]
}

/// `a * x + b * y`.
fn mix(a: Point, x: f32, b: Point, y: f32) -> Point {
    [
        a[0] * x + b[0] * y,
        a[1] * x + b[1] * y,
        a[2] * x + b[2] * y,
    ]
}

/// The direction a tentacle leaves the centre in, before the bunch is
/// turned: `tentacle` of [`TENTACLES`], spread evenly over the sphere along
/// a spiral from its top to its bottom.
pub fn root(tentacle: usize) -> Point {
    // The golden angle, which keeps the turns of the spiral apart.
    let golden = PI * (3.0 - 5f32.sqrt());
    let height = 1.0 - 2.0 * (tentacle as f32 + 0.5) / TENTACLES as f32;
    let radius = (1.0 - height * height).sqrt();
    let around = golden * tentacle as f32;
    [radius * around.cos(), height, radius * around.sin()]
}

/// Which way the sound's own wave pushes just now: two numbers from -1 to
/// 1, for the two ways a tentacle bends. Each is the mean of the newest
/// quarter of a channel of the waveform, which leaves the slow part of the
/// wave, the bass, with the sign it has at this moment. Sound of one
/// channel gives the second number from the quarter before.
///
/// `waveform` holds the newest frames of each channel, channel after
/// channel, as a visualizer is given them.
pub fn kicks(waveform: &[f32], channels: u32) -> [f32; 2] {
    let channels = channels.max(1) as usize;
    let frames = waveform.len() / channels;
    let quarter = frames / 4;
    if quarter == 0 {
        return [0.0; 2];
    }
    let mean = |samples: &[f32]| {
        let mean = samples.iter().sum::<f32>() / samples.len() as f32;
        if mean.is_finite() {
            (mean * KICK_GAIN).clamp(-1.0, 1.0)
        } else {
            0.0
        }
    };
    let first = &waveform[..frames];
    let newest = mean(&first[frames - quarter..]);
    let other = if channels > 1 {
        mean(&waveform[2 * frames - quarter..2 * frames])
    } else {
        mean(&first[frames - 2 * quarter..frames - quarter])
    };
    [newest, other]
}

/// What the roots did at one moment: the stroke one way and the sway the
/// other, each as the sine and cosine of where it was in its round times
/// how large it was, so that each tentacle can take it at its own place in
/// the round; and the push of the sound's wave, both ways.
type Moment = [f32; 6];

/// Where the tentacles are in their movement. It goes forward with time,
/// faster where the music says so, and never jumps.
///
/// The roots move, and every joint further out does what the joint before
/// it did [`STEP_SECONDS`] earlier. So a stroke made at the root runs out
/// along the tentacle, and a loud moment is seen passing from the centre
/// to the tips.
#[derive(Debug, Clone, PartialEq)]
pub struct Tentacles {
    /// How far the tentacles bend when nothing is heard: [`SWAY`] unless
    /// set otherwise. At 0 they are straight in silence.
    pub sway: f32,
    /// How strongly the music moves them: the listener's setting. At 0 it
    /// does not.
    pub strength: f32,
    /// Where the stroke is in its round, in turns, and the sway the other
    /// way.
    stroke: f32,
    side: f32,
    /// The phase of the ripple, in turns.
    ripple: f32,
    /// How far the bunch has turned, in turns.
    turn: f32,
    /// What the roots did, newest first, a step apart: one moment more
    /// than there are joints, so that there is one either side of every
    /// joint's place in time.
    moments: [Moment; JOINTS + 1],
    /// The time since the newest moment.
    since: f32,
}

impl Default for Tentacles {
    fn default() -> Self {
        Self::new()
    }
}

impl Tentacles {
    /// Tentacles at the start of their movement, which have been still.
    pub fn new() -> Self {
        Self {
            sway: SWAY,
            strength: 1.0,
            stroke: 0.0,
            side: 0.0,
            ripple: 0.0,
            turn: 0.0,
            moments: [[0.0; 6]; JOINTS + 1],
            since: 0.0,
        }
    }

    /// Moves on by one frame of `seconds`, with the music as it is and the
    /// sound's wave pushing as [`kicks`] says.
    pub fn advance(&mut self, motion: &Motion, kicks: [f32; 2], seconds: f32) {
        if !seconds.is_finite() || seconds <= 0.0 {
            return;
        }
        // Phases are kept within one turn, so that they stay exact however
        // long the scene runs. Each is used only as a whole angle, so a
        // phase passing from one turn to the next is not seen.
        self.ripple = (self.ripple + seconds * RIPPLE_SPEED).fract();
        self.turn = (self.turn + seconds * TURN_SPEED).fract();

        let speed = STROKE_SPEED + self.strength * motion.middle * MIDDLE_SPEED;
        let size = self.sway + self.strength * motion.bass * BASS_BEND;
        let push = self.strength * KICK_BEND;
        // The roots move in steps of the same length whatever the time
        // from frame to frame is, and no more of them at once than there
        // are joints to pass them on to.
        self.since += seconds.min(TRAVEL_SECONDS);
        while self.since >= STEP_SECONDS {
            self.since -= STEP_SECONDS;
            self.stroke = (self.stroke + STEP_SECONDS * speed).fract();
            self.side = (self.side + STEP_SECONDS * speed * SIDE_SPEED).fract();
            let (stroke_sin, stroke_cos) = (self.stroke * TAU).sin_cos();
            let (side_sin, side_cos) = (self.side * TAU).sin_cos();
            self.moments.copy_within(..JOINTS, 1);
            self.moments[0] = [
                size * stroke_sin,
                size * stroke_cos,
                size * side_sin,
                size * side_cos,
                push * kicks[0],
                push * kicks[1],
            ];
        }
    }

    /// How long a tentacle is with the music as it is.
    pub fn reach(&self, motion: &Motion) -> f32 {
        let grown = (self.strength * motion.level).clamp(0.0, 1.0);
        REACH * (REACH_AT_REST + (1.0 - REACH_AT_REST) * grown)
    }

    /// The direction `tentacle` leaves the centre in, with the bunch
    /// turned as far as it has come.
    pub fn root(&self, tentacle: usize) -> Point {
        let [x, y, z] = root(tentacle);
        let (sin, cos) = (self.turn * TAU).sin_cos();
        [x * cos + z * sin, y, z * cos - x * sin]
    }

    /// What the roots did as many steps ago as `joint` is joints from the
    /// root: between two moments, by how long ago the newest was.
    fn moment(&self, joint: usize) -> Moment {
        let newer = self.moments[joint - 1];
        let older = self.moments[joint];
        let towards_newer = self.since / STEP_SECONDS;
        std::array::from_fn(|part| older[part] + (newer[part] - older[part]) * towards_newer)
    }

    /// Writes the joints of every tentacle to `joints`: those of the first
    /// tentacle from its root to its tip, then those of the second, and so
    /// on. `joints` holds [`TENTACLES`] times [`JOINTS`] points.
    ///
    /// # Panics
    ///
    /// When `joints` is of another length.
    pub fn joints(&self, motion: &Motion, joints: &mut [Point]) {
        assert_eq!(joints.len(), TENTACLES * JOINTS);
        let step = self.reach(motion) / (JOINTS - 1) as f32;
        let ripple = self.strength * motion.treble * TREBLE_RIPPLE;
        let moments: [Moment; JOINTS] = std::array::from_fn(|joint| {
            if joint == 0 {
                [0.0; 6]
            } else {
                self.moment(joint)
            }
        });
        let (tentacles, _) = joints.as_chunks_mut::<JOINTS>();
        for (tentacle, joints) in tentacles.iter_mut().enumerate() {
            // The tentacle's own place in the round, so that no two move
            // alike. The golden ratio's fraction spreads them evenly.
            let own = (tentacle as f32 * 0.618_034).fract();
            let (own_sin, own_cos) = (own * TAU).sin_cos();
            let mut forward = self.root(tentacle);
            // Two directions square to the tentacle and to each other,
            // which it bends towards.
            let aside = if forward[1].abs() < 0.9 {
                [0.0, 1.0, 0.0]
            } else {
                [1.0, 0.0, 0.0]
            };
            let mut right = normalized(cross(aside, forward));
            let mut up = cross(forward, right);
            let mut at = [0.0; 3];
            joints[0] = at;
            for (joint, place) in joints.iter_mut().enumerate().skip(1) {
                let along = joint as f32 / (JOINTS - 1) as f32;
                let [stroke_sin, stroke_cos, side_sin, side_cos, kick_a, kick_b] = moments[joint];
                let fine = TAU * (self.ripple + own * 3.0 - along * RIPPLES_ALONG);
                // The ripple is at the tips: it grows with the square of
                // how far along the joint is.
                let fine_size = ripple * along * along;
                // The stroke and the sway at the tentacle's own place in
                // their rounds, and the wave's push turned its own way.
                let towards_up = stroke_sin * own_cos + stroke_cos * own_sin + kick_a * own_cos
                    - kick_b * own_sin
                    + fine_size * fine.sin();
                let towards_right = side_cos * own_cos - side_sin * own_sin
                    + kick_a * own_sin
                    + kick_b * own_cos
                    + fine_size * fine.cos();

                let (sin, cos) = towards_up.sin_cos();
                (forward, up) = (mix(forward, cos, up, sin), mix(up, cos, forward, -sin));
                let (sin, cos) = towards_right.sin_cos();
                forward = mix(forward, cos, right, sin);
                // Turning by turning leaves the three a hair off being of
                // length one and square to each other. They are made so
                // again here, with the direction to the right worked out
                // anew from the other two, so that it does not add up
                // along the tentacle.
                forward = normalized(forward);
                right = normalized(cross(up, forward));
                up = cross(forward, right);

                at = mix(at, 1.0, forward, step);
                *place = at;
            }
        }
    }
}

/// How long the pulse of a beat takes from the centre to the tips.
pub const PULSE_SECONDS: f32 = 0.6;

/// The pulse a beat sends out along the tentacles: it starts at the centre
/// at full strength and has faded when it reaches the tips.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pulse {
    /// How far along the tentacles it is, from 0 at the centre to 1 at the
    /// tips.
    pub along: f32,
    /// How strong it is, from 1 when it starts to 0 when it is gone.
    pub strength: f32,
}

impl Default for Pulse {
    fn default() -> Self {
        Self::new()
    }
}

impl Pulse {
    /// No pulse: one that has run out.
    pub fn new() -> Self {
        Self {
            along: 1.0,
            strength: 0.0,
        }
    }

    /// Moves on by one frame of `seconds`. A beat at its height, which is
    /// a frame in which the bass jumped, starts the pulse again from the
    /// centre.
    pub fn advance(&mut self, motion: &Motion, seconds: f32) {
        if motion.beat >= 1.0 {
            *self = Self {
                along: 0.0,
                strength: 1.0,
            };
        } else if seconds.is_finite() && seconds > 0.0 {
            self.along = (self.along + seconds / PULSE_SECONDS).min(1.0);
            self.strength = 1.0 - self.along;
        }
    }
}

/// The height of what the camera sees, as an angle in radians.
pub const FIELD_OF_VIEW: f32 = PI / 4.0;

/// How much room there is round the tentacles at their longest, as a part
/// of their reach.
pub const MARGIN: f32 = 0.05;

/// How far above the centre's level the camera is, as a part of how far
/// away it is.
pub const CAMERA_HEIGHT: f32 = 0.1;

/// The nearest and the furthest the camera draws, as parts of and times
/// its distance from the centre.
const NEAR: f32 = 0.1;
const FAR: f32 = 3.0;

/// Where the camera is and how it turns the scene into a picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// Where the camera is.
    pub eye: Point,
    /// The matrix that takes a point of the scene to where it is in the
    /// picture, column after column: x and y from -1 to 1 once divided by
    /// w, with y up, and depth from 0 at the nearest to 1.
    pub view_projection: [f32; 16],
}

impl Camera {
    /// The camera for a picture `aspect` times as wide as it is tall. It
    /// looks at the centre from the front and a little above, from far
    /// enough that the tentacles at their longest fit both ways.
    pub fn new(aspect: f32) -> Self {
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            1.0
        };
        let half = (FIELD_OF_VIEW / 2.0).tan();
        // A narrow picture sees less to the sides, and is what decides.
        let distance = REACH * (1.0 + MARGIN) / (half * aspect.min(1.0));
        let eye = [0.0, distance * CAMERA_HEIGHT, distance];
        let length = distance * (1.0 + CAMERA_HEIGHT * CAMERA_HEIGHT).sqrt();

        // The camera's own three directions: backward is from the centre
        // to the eye.
        let backward = normalized(eye);
        let right = normalized(cross([0.0, 1.0, 0.0], backward));
        let up = cross(backward, right);
        let (near, far) = (length * NEAR, length * FAR);
        let (sx, sy) = (1.0 / (half * aspect), 1.0 / half);
        // Depth: -near becomes 0 and -far becomes 1.
        let (a, b) = (far / (near - far), near * far / (near - far));
        // The scene as the camera sees it: z is how far in front of it a
        // point is, negated.
        let seen = |axis: usize| [right[axis], up[axis], backward[axis]];
        let column = |[x, y, z]: Point| [sx * x, sy * y, a * z, -z];
        let from_eye = [-dot(right, eye), -dot(up, eye), -dot(backward, eye)];
        let [c0, c1, c2] = [0, 1, 2].map(|axis| column(seen(axis)));
        let [x, y, z] = from_eye;
        let c3 = [sx * x, sy * y, a * z + b, -z];
        let mut view_projection = [0.0; 16];
        for (index, value) in [c0, c1, c2, c3].into_iter().flatten().enumerate() {
            view_projection[index] = value;
        }
        Self {
            eye,
            view_projection,
        }
    }

    /// Where a point of the scene is in the picture: x from -1 at the left
    /// to 1, y from -1 at the bottom to 1, and its depth from 0 to 1.
    pub fn place(&self, [x, y, z]: Point) -> Point {
        let m = &self.view_projection;
        let row = |r: usize| m[r] * x + m[4 + r] * y + m[8 + r] * z + m[12 + r];
        let w = row(3);
        [row(0) / w, row(1) / w, row(2) / w]
    }
}

fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[cfg(test)]
mod tests {
    use super::*;

    const SILENCE: Motion = Motion {
        bass: 0.0,
        middle: 0.0,
        treble: 0.0,
        level: 0.0,
        beat: 0.0,
    };

    fn with_bass(bass: f32) -> Motion {
        Motion { bass, ..SILENCE }
    }

    fn joints_of(tentacles: &Tentacles, motion: &Motion) -> Vec<Point> {
        let mut joints = vec![[0.0; 3]; TENTACLES * JOINTS];
        tentacles.joints(motion, &mut joints);
        joints
    }

    /// The time from one frame to the next.
    const FRAME: f32 = 1.0 / 60.0;

    /// No push from the sound's wave.
    const STILL: [f32; 2] = [0.0; 2];

    /// Moves tentacles on for `seconds`, a frame at a time.
    fn run(tentacles: &mut Tentacles, motion: &Motion, kicks: [f32; 2], seconds: f32) {
        for _ in 0..(seconds / FRAME).round() as usize {
            tentacles.advance(motion, kicks, FRAME);
        }
    }

    /// Tentacles that have moved for `seconds` in silence.
    fn after(seconds: f32) -> Tentacles {
        let mut tentacles = Tentacles::new();
        run(&mut tentacles, &SILENCE, STILL, seconds);
        tentacles
    }

    /// Tentacles that have moved for `seconds` with this music.
    fn after_music(motion: &Motion, seconds: f32) -> Tentacles {
        let mut tentacles = Tentacles::new();
        run(&mut tentacles, motion, STILL, seconds);
        tentacles
    }

    fn tips(tentacles: &Tentacles, motion: &Motion) -> Vec<Point> {
        joints_of(tentacles, motion)
            .chunks(JOINTS)
            .map(|tentacle| tentacle[JOINTS - 1])
            .collect()
    }

    fn distance(a: Point, b: Point) -> f32 {
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }

    /// How far the tips are, taken together, from where they would be were
    /// the tentacles straight.
    fn tips_off_straight(tentacles: &Tentacles, motion: &Motion) -> f32 {
        let joints = joints_of(tentacles, motion);
        let reach = tentacles.reach(motion);
        (0..TENTACLES)
            .map(|tentacle| {
                let straight = mix([0.0; 3], 0.0, tentacles.root(tentacle), reach);
                distance(joints[tentacle * JOINTS + JOINTS - 1], straight)
            })
            .sum()
    }

    // nornheim: SOFT-92/AC1
    #[test]
    fn first_joint_of_every_tentacle_is_at_the_centre() {
        let joints = joints_of(&after(3.0), &with_bass(1.0));

        let roots: Vec<Point> = joints.chunks(JOINTS).map(|tentacle| tentacle[0]).collect();

        assert_eq!(roots, vec![[0.0; 3]; TENTACLES]);
    }

    // nornheim: SOFT-92/AC1
    #[test]
    fn every_joint_is_one_step_from_the_joint_before_it() {
        let tentacles = after(3.0);
        let motion = Motion {
            bass: 1.0,
            middle: 1.0,
            treble: 1.0,
            level: 0.5,
            beat: 1.0,
        };
        let step = tentacles.reach(&motion) / (JOINTS - 1) as f32;

        let joints = joints_of(&tentacles, &motion);

        let furthest_off = joints
            .chunks(JOINTS)
            .flat_map(|tentacle| tentacle.windows(2))
            .map(|pair| (distance(pair[0], pair[1]) - step).abs())
            .fold(0.0, f32::max);
        assert!(furthest_off < 1e-5, "{furthest_off}");
    }

    // nornheim: SOFT-92/AC2
    #[test]
    fn tentacles_that_do_not_sway_are_straight_along_their_roots_in_silence() {
        let mut tentacles = Tentacles::new();
        tentacles.sway = 0.0;

        run(&mut tentacles, &SILENCE, STILL, 3.0);

        let off = tips_off_straight(&tentacles, &SILENCE);
        assert!(off < 1e-4, "{off}");
    }

    // nornheim: SOFT-92/AC3
    #[test]
    fn tips_are_further_from_straight_with_more_bass() {
        let half = tips_off_straight(&after_music(&with_bass(0.5), 3.0), &SILENCE);
        let full = tips_off_straight(&after_music(&with_bass(1.0), 3.0), &SILENCE);

        assert!(full > half * 1.2, "half {half}, full {full}");
    }

    #[test]
    fn tentacles_at_a_strength_of_zero_move_with_music_as_they_do_in_silence() {
        let loud = Motion {
            bass: 1.0,
            middle: 1.0,
            treble: 1.0,
            level: 1.0,
            beat: 1.0,
        };
        let mut unmoved = Tentacles::new();
        unmoved.strength = 0.0;

        run(&mut unmoved, &loud, [1.0, -1.0], 3.0);

        assert_eq!(joints_of(&unmoved, &loud), joints_of(&after(3.0), &SILENCE));
    }

    // The swimming.

    #[test]
    fn bend_made_at_the_root_has_not_reached_the_tip_after_half_the_time_it_takes() {
        let mut tentacles = Tentacles::new();
        tentacles.sway = 0.0;

        run(&mut tentacles, &with_bass(1.0), STILL, TRAVEL_SECONDS / 2.0);

        // The outer half is still straight: its joints are in one line.
        let joints = joints_of(&tentacles, &SILENCE);
        let [middle, tip] = [JOINTS / 2 + 2, JOINTS - 1].map(|joint| joints[joint]);
        let before_tip = joints[JOINTS - 2];
        let run_of_outer_half = distance(middle, tip);
        let steps = (JOINTS - 1 - (JOINTS / 2 + 2)) as f32 * distance(before_tip, tip);
        assert!(
            (run_of_outer_half - steps).abs() < 1e-4,
            "{run_of_outer_half} {steps}"
        );
    }

    #[test]
    fn bend_made_at_the_root_has_reached_the_tip_after_the_time_it_takes() {
        let mut tentacles = Tentacles::new();
        tentacles.sway = 0.0;

        run(&mut tentacles, &with_bass(1.0), STILL, TRAVEL_SECONDS + 0.1);

        let joints = joints_of(&tentacles, &SILENCE);
        let [middle, tip] = [JOINTS / 2 + 2, JOINTS - 1].map(|joint| joints[joint]);
        let steps = (JOINTS - 1 - (JOINTS / 2 + 2)) as f32 * distance(joints[JOINTS - 2], tip);
        assert!(
            distance(middle, tip) < steps - 1e-3,
            "{} {steps}",
            distance(middle, tip)
        );
    }

    #[test]
    fn tips_never_move_far_from_one_frame_to_the_next_in_a_minute() {
        let music = Motion {
            bass: 0.8,
            middle: 0.6,
            treble: 0.4,
            level: 0.7,
            beat: 0.0,
        };
        let mut tentacles = Tentacles::new();
        let mut before = tips(&tentacles, &music);
        let mut furthest = 0.0f32;

        for _ in 0..3600 {
            tentacles.advance(&music, STILL, FRAME);
            let now = tips(&tentacles, &music);
            for (a, b) in before.iter().zip(&now) {
                furthest = furthest.max(distance(*a, *b));
            }
            before = now;
        }

        // A tip that swims moves a small part of the tentacle's length in
        // a frame. One that jumps moves a large part of it.
        assert!(furthest < 0.05, "{furthest}");
    }

    #[test]
    fn push_of_the_sounds_wave_bends_tentacles_that_do_not_sway() {
        let mut tentacles = Tentacles::new();
        tentacles.sway = 0.0;

        run(&mut tentacles, &SILENCE, [1.0, 0.0], 2.0);

        let off = tips_off_straight(&tentacles, &SILENCE);
        assert!(off > 1.0, "{off}");
    }

    #[test]
    fn slow_wave_in_the_newest_of_the_sound_pushes_the_way_it_points() {
        // Two channels of eight frames: the first ends high, the second low.
        let waveform = [
            0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.1, 0.1, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -0.1, -0.1,
        ];

        let [first, second] = kicks(&waveform, 2);

        assert!(
            (first - 0.1 * KICK_GAIN).abs() < 1e-6 && (second + 0.1 * KICK_GAIN).abs() < 1e-6,
            "{first} {second}"
        );
    }

    #[test]
    fn sound_of_one_channel_pushes_the_second_way_by_the_quarter_before_the_newest() {
        let waveform = [0.0, 0.0, 0.0, 0.0, -0.1, -0.1, 0.1, 0.1];

        let [first, second] = kicks(&waveform, 1);

        assert!(
            (first - 0.1 * KICK_GAIN).abs() < 1e-6 && (second + 0.1 * KICK_GAIN).abs() < 1e-6,
            "{first} {second}"
        );
    }

    #[test]
    fn fast_wave_that_is_as_much_up_as_down_pushes_neither_way() {
        let waveform = [1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0];

        assert_eq!(kicks(&waveform, 1), [0.0, 0.0]);
    }

    #[test]
    fn no_sound_at_all_pushes_neither_way() {
        assert_eq!(kicks(&[], 2), [0.0, 0.0]);
    }

    #[test]
    fn wave_larger_than_full_scale_pushes_no_more_than_fully() {
        assert_eq!(kicks(&[9.0; 8], 1), [1.0, 1.0]);
    }

    // nornheim: SOFT-92/AC4
    #[test]
    fn no_two_roots_are_within_half_a_radian_of_each_other() {
        let closest = (0..TENTACLES)
            .flat_map(|a| (0..a).map(move |b| (a, b)))
            .map(|(a, b)| dot(root(a), root(b)).clamp(-1.0, 1.0).acos())
            .fold(f32::MAX, f32::min);

        assert!(closest > 0.5, "{closest}");
    }

    #[test]
    fn every_root_is_a_direction_of_length_one() {
        let furthest_off = (0..TENTACLES)
            .map(|tentacle| (dot(root(tentacle), root(tentacle)).sqrt() - 1.0).abs())
            .fold(0.0, f32::max);

        assert!(furthest_off < 1e-6, "{furthest_off}");
    }

    // nornheim: SOFT-92/AC5
    #[test]
    fn tips_have_moved_after_a_second_of_silence() {
        let moved: f32 = joints_of(&after(1.0), &SILENCE)
            .chunks(JOINTS)
            .zip(joints_of(&after(2.0), &SILENCE).chunks(JOINTS))
            .map(|(before, after)| distance(before[JOINTS - 1], after[JOINTS - 1]))
            .sum();

        assert!(moved > 0.5, "{moved}");
    }

    #[test]
    fn tentacles_are_as_long_as_their_reach_at_rest_in_silence() {
        assert_eq!(Tentacles::new().reach(&SILENCE), REACH * REACH_AT_REST);
    }

    #[test]
    fn tentacles_reach_their_whole_length_at_the_loudest() {
        let loud = Motion {
            level: 1.0,
            ..SILENCE
        };

        assert_eq!(Tentacles::new().reach(&loud), REACH);
    }

    #[test]
    fn no_joint_is_further_from_the_centre_than_the_reach() {
        let tentacles = after(3.0);
        let loud = Motion {
            bass: 1.0,
            middle: 1.0,
            treble: 1.0,
            level: 1.0,
            beat: 1.0,
        };

        let furthest = joints_of(&tentacles, &loud)
            .into_iter()
            .map(|joint| distance(joint, [0.0; 3]))
            .fold(0.0, f32::max);

        assert!(furthest <= REACH + 1e-5, "{furthest}");
    }

    #[test]
    fn roots_stroke_faster_with_more_in_the_middle() {
        let middle = Motion {
            middle: 1.0,
            ..SILENCE
        };

        let quiet = after(0.5);
        let busy = after_music(&middle, 0.5);

        assert!(
            busy.stroke > quiet.stroke * 1.5,
            "{} {}",
            busy.stroke,
            quiet.stroke
        );
    }

    #[test]
    fn tentacles_move_the_same_in_a_second_whatever_the_frames_are() {
        let mut slow = Tentacles::new();
        let mut fast = Tentacles::new();

        for _ in 0..30 {
            slow.advance(&SILENCE, STILL, 1.0 / 30.0);
        }
        for _ in 0..120 {
            fast.advance(&SILENCE, STILL, 1.0 / 120.0);
        }

        let apart = tips(&slow, &SILENCE)
            .iter()
            .zip(&tips(&fast, &SILENCE))
            .map(|(a, b)| distance(*a, *b))
            .fold(0.0, f32::max);
        assert!(apart < 1e-3, "{apart}");
    }

    #[test]
    fn frame_whose_time_is_not_a_number_leaves_the_tentacles_where_they_were() {
        let mut tentacles = after(1.0);
        let before = tentacles.clone();

        tentacles.advance(&SILENCE, STILL, f32::NAN);

        assert_eq!(tentacles, before);
    }

    fn beat() -> Motion {
        Motion {
            beat: 1.0,
            ..SILENCE
        }
    }

    // nornheim: SOFT-93/AC3
    #[test]
    fn pulse_starts_at_the_centre_at_full_strength_on_a_beat() {
        let mut pulse = Pulse::new();

        pulse.advance(&beat(), 1.0 / 60.0);

        assert_eq!(
            pulse,
            Pulse {
                along: 0.0,
                strength: 1.0
            }
        );
    }

    #[test]
    fn pulse_is_halfway_out_at_half_strength_after_half_its_time() {
        let mut pulse = Pulse::new();
        pulse.advance(&beat(), 1.0 / 60.0);

        pulse.advance(&SILENCE, PULSE_SECONDS / 2.0);

        assert_eq!(
            pulse,
            Pulse {
                along: 0.5,
                strength: 0.5
            }
        );
    }

    #[test]
    fn pulse_is_at_the_tips_and_gone_after_its_time() {
        let mut pulse = Pulse::new();
        pulse.advance(&beat(), 1.0 / 60.0);

        pulse.advance(&SILENCE, PULSE_SECONDS * 2.0);

        assert_eq!(pulse, Pulse::new());
    }

    #[test]
    fn beat_that_is_falling_away_leaves_the_pulse_running() {
        let mut pulse = Pulse::new();
        pulse.advance(&beat(), 1.0 / 60.0);
        let fading = Motion {
            beat: 0.9,
            ..SILENCE
        };

        pulse.advance(&fading, PULSE_SECONDS / 2.0);

        assert_eq!(pulse.along, 0.5);
    }

    #[test]
    fn centre_is_in_the_middle_of_the_picture_across() {
        let [x, _, _] = Camera::new(16.0 / 9.0).place([0.0; 3]);

        assert!(x.abs() < 1e-6, "{x}");
    }

    // nornheim: SOFT-93/AC6
    #[test]
    fn tip_of_a_tentacle_at_its_longest_is_inside_a_wide_picture() {
        let camera = Camera::new(16.0 / 9.0);

        let furthest = [[REACH, 0.0, 0.0], [0.0, REACH, 0.0], [0.0, -REACH, 0.0]]
            .map(|tip| camera.place(tip))
            .into_iter()
            .flat_map(|[x, y, _]| [x.abs(), y.abs()])
            .fold(0.0, f32::max);

        assert!(0.7 < furthest && furthest < 1.0, "{furthest}");
    }

    // nornheim: SOFT-93/AC6
    #[test]
    fn tip_of_a_tentacle_at_its_longest_is_inside_a_narrow_picture() {
        let camera = Camera::new(0.5);

        let [x, _, _] = camera.place([REACH, 0.0, 0.0]);

        assert!(0.7 < x && x < 1.0, "{x}");
    }

    #[test]
    fn point_to_the_right_of_the_centre_is_to_the_right_in_the_picture() {
        let [x, _, _] = Camera::new(1.0).place([0.5, 0.0, 0.0]);

        assert!(x > 0.1, "{x}");
    }

    #[test]
    fn point_above_the_centre_is_above_it_in_the_picture() {
        let camera = Camera::new(1.0);

        let above = camera.place([0.0, 0.5, 0.0])[1] - camera.place([0.0; 3])[1];

        assert!(above > 0.1, "{above}");
    }

    #[test]
    fn point_nearer_the_camera_has_the_smaller_depth() {
        let camera = Camera::new(1.0);

        let near = camera.place([0.0, 0.0, REACH])[2];
        let far = camera.place([0.0, 0.0, -REACH])[2];

        assert!(0.0 < near && near < far && far < 1.0, "{near} {far}");
    }

    #[test]
    fn picture_whose_shape_is_not_a_number_is_taken_as_square() {
        assert_eq!(Camera::new(f32::NAN), Camera::new(1.0));
    }
}
