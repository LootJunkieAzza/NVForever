//! radical!'s drawn board motion (#5922): SkateTestOllieBoard (0x7F08) pitches the deck
//! from the ollie's kick, SkateTestBoardTrick (0x7F0E) turns it through a trick and its
//! catch. Both are answered by radical!'s DLL in the original, which is never read
//! (extender-compat.md); what they must do is known only from three places:
//!
//! - The original's DumpDocs lines [observed: observer check
//!   5922-radical-opcodes-and-start]: OllieBoard "board pitch from the kick: time, weight,
//!   then pop time, kick, frequency, damping, largest pitch"; BoardTrick "moves the drawn
//!   deck through a trick and its catch; no actor or physics changes".
//! - How `Radical.esp`'s scripts call them [observed: the scripts decompiled with
//!   `fnvtool script decompile`, radical! 2.2]. The per-frame render script sets the
//!   board's root node `SkateTestBoard_SKT` to the board's yaw and place (SetNifBlock*,
//!   third-person model), then calls OllieBoard during an ollie, or BoardTrick through
//!   its trick-render function, and when either answers 1 adds (0, 0, 0) to the node
//!   (mode 1), so the drawn node is refreshed. The tricks' own curves are in the scripts
//!   (function `sktcurveclock`, 30 samples a second): kickflip roll 0-360 and yaw 0,
//!   pop shove-it yaw 0-180 and roll 0, varial both; rise 0-1.58; pitch 16 down to 0.
//!   BoardTrick's first argument is a mode: 0 reset, 1 capture (the trick starts),
//!   2 draw this roll/yaw/rise/pitch, 3 catch (turn towards the final roll/yaw given),
//!   4 the residual (how far from the final), 5 frozen (a failed trick holds), 6 no
//!   trick, 7 release (the trick is cleared), 8 finish at the final roll/yaw (answers
//!   whether it could), 9 and 10 the drawn roll and yaw. The scripts' constants for the
//!   ollie: kick 600 (×(1 + 0.15 × charge)), frequency 10, damping 0.6, largest pitch 36;
//!   for the catch: assist 0.08, rate 900. The scripts finish the catch (8) and release
//!   (7) in one frame, while the rider's trick clip blends out over 0.08 s; a release
//!   eases the lift down over that blend ([`SETTLE_SECONDS`]), driven by the no-trick
//!   calls (6) the render function makes every frame with the frame's seconds.
//! - `Radical\placeholder_board.nif` [observed: `fnvtool nif scene`]: the root node holds
//!   the deck rig, the wheels (at x ±6.2, y ±18, z −4.5; front at +y, left at −x) and the
//!   trucks, so the whole board turns with the root.
//!
//! - SkateTestGrindBoard mode 3, "air/grab" [observed: the DumpDocs line, "drawn board on
//!   a rail: 0 reset, 1 rail entry, 2 follow the feet, 3 air/grab, 4 neutral"]: the
//!   render script calls it every frame the rider is in the air (locomotion 3, or 14 the
//!   wheel-down spin) with the board bound to the air clip, which only the grab clips,
//!   the spin clips, one air clip and the pose after a rail set; it then refreshes the
//!   node as for the others. In the original the deck stays under the tucked feet there,
//!   both boots on the grip tape, one hand on its edge, pitched 15-20°, and in a melon grab
//!   stands nearly on edge against the shins [observed 2026-12-07: the owner's screenshots,
//!   radical! v33, #6356]. NVForever carries the deck with the feet ([`air_board`]): the
//!   move of a frame of the two feet since they last stood on the deck is the deck's
//!   move. They stand on it as the ollie before pops (its calls before the board turns);
//!   the ollie's own tuck has lifted them by the first call of the spell, so that call is
//!   taken only after no ollie (off a ledge). When the calls stop it settles back over
//!   [`SETTLE_SECONDS`] [design].
//!
//! Everything past that is [design]: the ollie's pitch is a damped spring struck at the
//! pop (`kick` an angular speed in degrees a second, `frequency` in radians a second; with
//! the scripts' values the peak, ~30°, falls just under their largest pitch of 36, which
//! a frequency in hertz would not come near); the ollie turns the board about its rear
//! axle, a trick about the deck's middle; roll is about the board's long axis, yaw about
//! its up axis, pitch nose up; the catch turns at `rate` degrees a second.

use crate::game::Game;
use crate::nif_blocks::{self, ModelView, Mat};
use fnv_script::vm::XVal;
use fnv_sim::FormId;

/// The board's root node under the player (`*_SKT` suffix, as AttachModel names it).
pub const BOARD: &str = "SkateTestBoard_SKT";
/// The model the scripts turn the board in (their SetNifBlock* calls give `pcModel` 1).
const VIEW: ModelView = ModelView::ThirdPerson;
/// The ollie turns the board about its rear axle [design: the tail is popped].
pub const TAIL_PIVOT: [f32; 3] = [0.0, -18.0, -4.5];
/// A trick turns it about the deck's middle [design].
pub const MIDDLE_PIVOT: [f32; 3] = [0.0, 0.0, 0.0];
/// Game units per unit of a trick's rise [hypothesis: the scripts' rise curves peak at
/// 1.0-1.58; this puts the deck under the rider's tucked feet, checked by eye in game].
pub const RISE_UNITS: f64 = 10.0;
/// How near the final roll and yaw a catch must be to finish (mode 8) [observed: the
/// scripts call it only once their residual is 0.5 or less].
const CATCH_DONE: f64 = 0.5;

/// The ollie's defaults when its optional arguments are left out [observed: the values
/// the scripts set in their auxiliary variables].
const OLLIE_DEFAULTS: [f64; 5] = [0.0, 600.0, 10.0, 0.6, 36.0];
/// How long a released trick's lift and pitch take to settle back to none: the time the
/// scripts blend the trick clip out over at release [observed: `skttrickreturn` gives
/// DeactivateAnim the auxiliary `*_SkateTestTrickBlend`, which they set to 0.08], so the
/// deck comes down as the rider's feet do instead of dropping in one frame [design].
pub const SETTLE_SECONDS: f64 = 0.08;

/// How the deck is turned from where the scripts put it: degrees, and rise in the
/// scripts' units ([`RISE_UNITS`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DeckPose {
    pub pitch: f64,
    pub roll: f64,
    pub yaw: f64,
    pub rise: f64,
}

/// What was last written into the board's node, and the place the scripts had put it
/// in, so a frame in which the scripts did not set it again turns it from their place,
/// not from the last turn.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Written {
    base: ([f32; 3], [f32; 3]),
    drawn: ([f32; 3], [f32; 3]),
}

/// The board's motion state (`RadicalCmds::board`). Not saved: a trick or an ollie does
/// not outlive a load.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BoardMotion {
    /// The trick's drawn pose, from capture (mode 1) until reset or release (0, 7).
    pub trick: Option<DeckPose>,
    /// The final roll and yaw of the last catch (mode 3), for the residual (mode 4).
    pub catch_target: Option<(f64, f64)>,
    /// The ollie's pitch last drawn.
    pub ollie_pitch: f64,
    /// A released trick's lift and pitch settling back ([`settle_pose`]): the pose at
    /// release and the seconds since, advanced by the no-trick calls (mode 6).
    pub settle: Option<(DeckPose, f64)>,
    /// The deck carried by the feet in the air (SkateTestGrindBoard 3), while its calls go on.
    pub air: Option<AirBind>,
    /// An air carry settling back once its calls stopped: the last carry and the seconds since.
    pub air_settle: Option<(Carry, f64)>,
    /// The feet as the last ollie popped, still on the deck: where an air spell after it
    /// carries the deck from ([`air_board`]).
    pub pop_feet: Option<Feet>,
    written: Option<Written>,
}

/// The rider's feet in the board's parent's space: the point between them and a frame
/// (columns: from the right foot to the left, then the feet's mean local Z made square
/// to it, then their cross product).
pub type Feet = ([f32; 3], Mat);

/// A move of the board's parent's space: `x -> rot·x + shift`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Carry {
    pub rot: Mat,
    pub shift: [f32; 3],
}

/// An air spell's state: the feet when it began, the last carry, and whether it was
/// drawn since the trick render's last call (which runs after it each frame).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AirBind {
    pub start: Feet,
    pub carry: Carry,
    fresh: bool,
}

/// A released trick's pose `elapsed` seconds after release: its lift and pitch eased to
/// none over `seconds` (smoothstep), its roll and yaw none (a finished trick ends at
/// a whole roll and a half yaw, which draws the board as it lies); `None` once settled.
pub fn settle_pose(start: &DeckPose, elapsed: f64, seconds: f64) -> Option<DeckPose> {
    if seconds <= 0.0 || elapsed >= seconds {
        return None;
    }
    let k = (elapsed / seconds).clamp(0.0, 1.0);
    let keep = 1.0 - k * k * (3.0 - 2.0 * k);
    Some(DeckPose { rise: start.rise * keep, pitch: start.pitch * keep, roll: 0.0, yaw: 0.0 })
}

/// The ollie's pitch (degrees, nose up) at `clock` seconds into the ollie: 0 before the
/// pop, then a damped spring struck with angular speed `kick` (degrees a second) of
/// natural frequency `frequency` (radians a second) and damping ratio `damping`, kept
/// within `max_pitch` (none when 0 or less), times `weight` (0-1) [design].
pub fn ollie_pitch(clock: f64, weight: f64, pop: f64, kick: f64, frequency: f64, damping: f64, max_pitch: f64) -> f64 {
    let tau = clock - pop;
    let weight = weight.clamp(0.0, 1.0);
    if tau <= 0.0 || weight == 0.0 || !tau.is_finite() {
        return 0.0;
    }
    let w = frequency.max(0.01);
    let z = damping.max(0.0);
    let shape = if z < 1.0 {
        let wd = w * (1.0 - z * z).sqrt();
        kick / wd * (-z * w * tau).exp() * (wd * tau).sin()
    } else {
        kick * tau * (-w * tau).exp()
    };
    let shape = if max_pitch > 0.0 { shape.clamp(-max_pitch, max_pitch) } else { shape };
    shape * weight
}

/// One frame of the catch: `current` turned towards `target` by at most `rate × dt`
/// degrees [design].
pub fn catch_step(current: f64, target: f64, dt: f64, rate: f64) -> f64 {
    let err = target - current;
    let step = (rate.abs() * dt.max(0.0)).min(err.abs());
    current + step.copysign(err)
}

fn rx(a: f64) -> Mat {
    let (s, c) = (a.to_radians() as f32).sin_cos();
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}

fn ry(a: f64) -> Mat {
    let (s, c) = (a.to_radians() as f32).sin_cos();
    [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
}

fn rz(a: f64) -> Mat {
    let (s, c) = (a.to_radians() as f32).sin_cos();
    [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
}

/// The turn a pose gives in the board's own space (x right, y front, z up): the roll
/// about the long axis first, then the yaw about the board's up axis, then the pitch
/// raising the nose.
pub fn pose_matrix(pose: &DeckPose) -> Mat {
    nif_blocks::mul(&rx(pose.pitch), &nif_blocks::mul(&rz(pose.yaw), &ry(pose.roll)))
}

/// The node's translation and rotation (degrees, as the mirror holds them) that draw the
/// board placed at `base` turned by `pose` about `pivot` (a point of the board) and
/// lifted by the pose's rise.
pub fn deck_place(base: ([f32; 3], [f32; 3]), pose: &DeckPose, pivot: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let (t, r) = base;
    let m = nif_blocks::drawn(r.map(f32::to_radians));
    let d = pose_matrix(pose);
    let dp = nif_blocks::apply(&d, pivot);
    let off = nif_blocks::apply(&m, [pivot[0] - dp[0], pivot[1] - dp[1], pivot[2] - dp[2]]);
    let lift = (pose.rise * RISE_UNITS) as f32;
    let t = [t[0] + off[0], t[1] + off[1], t[2] + off[2] + lift];
    let r = nif_blocks::extrinsic_angles(&nif_blocks::transpose(&nif_blocks::mul(&m, &d)));
    (t, r)
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
}

/// The place the scripts last put the board in: the node as it is, unless it is still
/// as this module drew it.
fn base(g: &mut Game) -> Option<([f32; 3], [f32; 3])> {
    let now = nif_blocks::local_place(g, FormId::PLAYER_REF, VIEW, BOARD)?;
    Some(match g.radical_cmds.board.written {
        Some(w) if close(w.drawn.0, now.0) && close(w.drawn.1, now.1) => w.base,
        _ => now,
    })
}

/// Draws the board turned by `pose`; whether the board is there.
fn draw(g: &mut Game, pose: &DeckPose, pivot: [f32; 3]) -> bool {
    let Some(b) = base(g) else { return false };
    let drawn = deck_place(b, pose, pivot);
    nif_blocks::set_local_place(g, FormId::PLAYER_REF, VIEW, BOARD, drawn.0, drawn.1);
    g.radical_cmds.board.written = Some(Written { base: b, drawn });
    true
}

/// Puts the board back where the scripts put it.
fn restore(g: &mut Game) {
    if let (Some(b), Some(_)) = (base(g), g.radical_cmds.board.written) {
        nif_blocks::set_local_place(g, FormId::PLAYER_REF, VIEW, BOARD, b.0, b.1);
    }
    g.radical_cmds.board.written = None;
}

fn arg(args: &[XVal], k: usize, dflt: f64) -> f64 {
    match args.get(k) {
        Some(XVal::Num(x)) => *x,
        _ => dflt,
    }
}

/// The node the board and the skeleton hang from [observed: the scripts insert it as
/// Bip01's parent and attach the board to it, `Bip01|^SkateTestLift`].
const LIFT: &str = "SkateTestLift";
const FEET: [&str; 2] = ["Bip01 L Foot", "Bip01 R Foot"];
/// An ollie pitch (degrees) under which the board has not yet turned from the pop.
const POP_STILL: f64 = 0.5;

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn unit(a: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot(a, a).sqrt();
    (l > 1e-4).then(|| a.map(|x| x / l))
}
fn columns(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> Mat {
    [[a[0], b[0], c[0]], [a[1], b[1], c[1]], [a[2], b[2], c[2]]]
}

/// The feet's frame ([`Feet`]) from each foot's place (translation, drawn rotation);
/// `None` when the feet are on one point or their up axis runs along the line between them.
pub fn feet_frame(left: ([f32; 3], Mat), right: ([f32; 3], Mat)) -> Option<Feet> {
    let mid = [0, 1, 2].map(|k| (left.0[k] + right.0[k]) * 0.5);
    let a = unit(sub(left.0, right.0))?;
    let up = [0, 1, 2].map(|k| left.1[k][2] + right.1[k][2]);
    let b = unit(sub(up, a.map(|x| x * dot(up, a))))?;
    Some((mid, columns(a, b, cross(a, b))))
}

/// The move taking the feet from `start` to `now`.
pub fn carry_between(start: &Feet, now: &Feet) -> Carry {
    let rot = nif_blocks::mul(&now.1, &nif_blocks::transpose(&start.1));
    let r0 = nif_blocks::apply(&rot, start.0);
    Carry { rot, shift: sub(now.0, r0) }
}

/// The rotation's axis and angle (radians).
fn axis_angle(m: &Mat) -> ([f32; 3], f32) {
    let c = ((m[0][0] + m[1][1] + m[2][2] - 1.0) * 0.5).clamp(-1.0, 1.0);
    let angle = c.acos();
    let v = [m[2][1] - m[1][2], m[0][2] - m[2][0], m[1][0] - m[0][1]];
    match unit(v) {
        Some(axis) => (axis, angle),
        // No turn, or a half turn: the axis from the matrix's largest diagonal.
        None if angle < 1e-3 => ([0.0, 0.0, 1.0], 0.0),
        None => {
            let k = (0..3).max_by(|&i, &j| m[i][i].total_cmp(&m[j][j])).unwrap_or(0);
            let axis = unit([0, 1, 2].map(|j| m[j][k] + if j == k { 1.0 } else { 0.0 })).unwrap_or([0.0, 0.0, 1.0]);
            (axis, angle)
        }
    }
}

fn axis_rotation(axis: [f32; 3], angle: f32) -> Mat {
    let (s, c) = angle.sin_cos();
    let t = 1.0 - c;
    let [x, y, z] = axis;
    [[t * x * x + c, t * x * y - s * z, t * x * z + s * y], [t * x * y + s * z, t * y * y + c, t * y * z - s * x], [t * x * z - s * y, t * y * z + s * x, t * z * z + c]]
}

/// The node place (translation, angles as the mirror holds them) of the board placed at
/// `base` and carried a share `k` (0 none, 1 all) of `carry`: its turn by that share of
/// the angle, its place that share of the way.
pub fn carried_place(base: ([f32; 3], [f32; 3]), carry: &Carry, k: f32) -> ([f32; 3], [f32; 3]) {
    let m = nif_blocks::drawn(base.1.map(f32::to_radians));
    let (axis, angle) = axis_angle(&carry.rot);
    let rot = axis_rotation(axis, angle * k);
    let full = nif_blocks::apply(&carry.rot, base.0);
    let full = [full[0] + carry.shift[0], full[1] + carry.shift[1], full[2] + carry.shift[2]];
    let t = [0, 1, 2].map(|i| base.0[i] + (full[i] - base.0[i]) * k);
    (t, nif_blocks::extrinsic_angles(&nif_blocks::transpose(&nif_blocks::mul(&rot, &m))))
}

/// Writes a drawn place of the board from base `b`.
fn put(g: &mut Game, b: ([f32; 3], [f32; 3]), drawn: ([f32; 3], [f32; 3])) {
    nif_blocks::set_local_place(g, FormId::PLAYER_REF, VIEW, BOARD, drawn.0, drawn.1);
    g.radical_cmds.board.written = Some(Written { base: b, drawn });
}

fn feet_now(g: &mut Game) -> Option<Feet> {
    let l = nif_blocks::place_under(g, FormId::PLAYER_REF, VIEW, FEET[0], LIFT)?;
    let r = nif_blocks::place_under(g, FormId::PLAYER_REF, VIEW, FEET[1], LIFT)?;
    feet_frame(l, r)
}

/// SkateTestGrindBoard 3, the board in the air (module notes): carries the deck with the
/// feet; 1 when it was drawn.
pub(crate) fn air_board(g: &mut Game) -> f64 {
    let (Some(b), Some(now)) = (base(g), feet_now(g)) else { return 0.0 };
    let m = &mut g.radical_cmds.board;
    // The feet on the deck: as the ollie before popped, else (stepped off a ledge) now.
    let start = match m.air {
        Some(a) => a.start,
        None => m.pop_feet.take().unwrap_or(now),
    };
    let carry = carry_between(&start, &now);
    if tracing::enabled!(target: "fnv_game::radical_board", tracing::Level::DEBUG) {
        let (_, angle) = axis_angle(&carry.rot);
        tracing::debug!(target: "fnv_game::radical_board", "air board{} feet {:?} turn {:.1} shift {:?}", if m.air.is_none() { " bound" } else { "" }, now.0, angle.to_degrees(), carry.shift);
    }
    m.air = Some(AirBind { start, carry, fresh: true });
    m.air_settle = None;
    m.settle = None;
    put(g, b, carried_place(b, &carry, 1.0));
    1.0
}

/// Run by the trick render's call each frame, after SkateTestGrindBoard 3 would have been:
/// an air spell not drawn since the last call has ended and starts settling; a settling
/// one moves on by `dt`. Whether it drew the board.
fn air_frame(g: &mut Game, dt: f64) -> bool {
    let m = &mut g.radical_cmds.board;
    match m.air {
        Some(ref mut a) if a.fresh => {
            a.fresh = false;
            return false;
        }
        Some(a) => {
            tracing::debug!(target: "fnv_game::radical_board", "air board released");
            m.air = None;
            m.air_settle = Some((a.carry, 0.0));
        }
        None => {}
    }
    let Some((carry, elapsed)) = m.air_settle else { return false };
    let elapsed = elapsed + dt.max(0.0);
    let Some(b) = base(g) else { return false };
    if elapsed >= SETTLE_SECONDS {
        g.radical_cmds.board.air_settle = None;
        restore(g);
        return true;
    }
    g.radical_cmds.board.air_settle = Some((carry, elapsed));
    let k = (elapsed / SETTLE_SECONDS).clamp(0.0, 1.0);
    let keep = 1.0 - k * k * (3.0 - 2.0 * k);
    put(g, b, carried_place(b, &carry, keep as f32));
    true
}

/// SkateTestOllieBoard `clock weight [pop kick frequency damping maxPitch]`: 1 when the
/// board was turned.
pub(crate) fn ollie_board(g: &mut Game, args: &[XVal]) -> f64 {
    let a: Vec<f64> = (0..7).map(|k| arg(args, k, if k < 2 { 0.0 } else { OLLIE_DEFAULTS[k - 2] })).collect();
    let pitch = ollie_pitch(a[0], a[1], a[2], a[3], a[4], a[5], a[6]);
    tracing::debug!(target: "fnv_game::radical_board", "ollie board {a:?} -> pitch {pitch:.2}");
    g.radical_cmds.board.ollie_pitch = pitch;
    // Before the pop turns the board the feet stand on it (module notes, the air board).
    if pitch.abs() < POP_STILL {
        g.radical_cmds.board.pop_feet = feet_now(g);
    }
    g.radical_cmds.board.settle = None;
    f64::from(u8::from(draw(g, &DeckPose { pitch, ..DeckPose::default() }, TAIL_PIVOT)))
}

/// SkateTestBoardTrick `mode roll yaw rise pitch dt assist rate` (see the module notes).
pub(crate) fn board_trick(g: &mut Game, args: &[XVal]) -> f64 {
    let mode = arg(args, 0, 0.0) as i64;
    let [roll, yaw, rise, pitch, dt, _assist, rate] = [1, 2, 3, 4, 5, 6, 7].map(|k| arg(args, k, 0.0));
    if !matches!(mode, 4 | 9 | 10) {
        tracing::debug!(target: "fnv_game::radical_board", "board trick {mode} roll {roll:.1} yaw {yaw:.1} rise {rise:.3} pitch {pitch:.2} dt {dt:.3} rate {rate}");
    }
    let present = nif_blocks::local_place(g, FormId::PLAYER_REF, VIEW, BOARD).is_some();
    // The render script makes one call a frame in modes 2, 3, 5 or 6 (the others are
    // its catch, release and queries): that call ends or settles an air spell.
    let air_drew = matches!(mode, 2 | 3 | 5 | 6) && air_frame(g, dt);
    let m = &mut g.radical_cmds.board;
    match mode {
        // A reset puts the board back at once; a release lets the lift settle.
        0 => {
            m.trick = None;
            m.catch_target = None;
            m.settle = None;
            restore(g);
            1.0
        }
        7 => {
            let released = m.trick.take();
            m.catch_target = None;
            m.settle = released.map(|p| (p, 0.0));
            match released.and_then(|p| settle_pose(&p, 0.0, SETTLE_SECONDS)) {
                Some(pose) => {
                    draw(g, &pose, MIDDLE_PIVOT);
                }
                None => restore(g),
            }
            1.0
        }
        1 => {
            m.trick = Some(DeckPose::default());
            m.catch_target = None;
            m.settle = None;
            f64::from(u8::from(present))
        }
        2 => {
            let pose = DeckPose { pitch, roll, yaw, rise };
            m.trick = Some(pose);
            f64::from(u8::from(draw(g, &pose, MIDDLE_PIVOT)))
        }
        3 => {
            let now = m.trick.unwrap_or_default();
            let pose = DeckPose { pitch, rise, roll: catch_step(now.roll, roll, dt, rate), yaw: catch_step(now.yaw, yaw, dt, rate) };
            m.trick = Some(pose);
            m.catch_target = Some((roll, yaw));
            f64::from(u8::from(draw(g, &pose, MIDDLE_PIVOT)))
        }
        4 => match (m.trick, m.catch_target) {
            (Some(p), Some((r, y))) => (r - p.roll).abs().max((y - p.yaw).abs()),
            _ => 0.0,
        },
        5 => match m.trick {
            Some(pose) => f64::from(u8::from(draw(g, &pose, MIDDLE_PIVOT))),
            None => f64::from(u8::from(present)),
        },
        6 if air_drew => 1.0,
        6 => {
            if let Some((start, elapsed)) = m.settle {
                let elapsed = elapsed + dt.max(0.0);
                match settle_pose(&start, elapsed, SETTLE_SECONDS) {
                    Some(pose) => {
                        m.settle = Some((start, elapsed));
                        draw(g, &pose, MIDDLE_PIVOT);
                    }
                    None => {
                        m.settle = None;
                        restore(g);
                    }
                }
            }
            f64::from(u8::from(present))
        }
        8 => {
            let now = m.trick.unwrap_or_default();
            if (roll - now.roll).abs().max((yaw - now.yaw).abs()) > CATCH_DONE {
                return 0.0;
            }
            let pose = DeckPose { roll, yaw, ..now };
            m.trick = Some(pose);
            f64::from(u8::from(draw(g, &pose, MIDDLE_PIVOT)))
        }
        9 => m.trick.map_or(0.0, |p| p.roll),
        10 => m.trick.map_or(0.0, |p| p.yaw),
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
    }

    /// Where a point of the board is drawn in its parent's space.
    fn point(place: ([f32; 3], [f32; 3]), p: [f32; 3]) -> [f32; 3] {
        let m = nif_blocks::drawn(place.1.map(f32::to_radians));
        let q = nif_blocks::apply(&m, p);
        [q[0] + place.0[0], q[1] + place.0[1], q[2] + place.0[2]]
    }

    #[test]
    fn ollie_pitch_is_a_damped_kick_under_the_largest_pitch() {
        let at = |t| ollie_pitch(t, 1.0, 0.2, 600.0, 10.0, 0.6, 36.0);
        assert_eq!(at(0.1), 0.0, "nothing before the pop");
        let peak = (0..60).map(|i| at(0.2 + f64::from(i) / 120.0)).fold(0.0, f64::max);
        assert!((25.0..36.0).contains(&peak), "peak {peak}");
        // The nose comes back down: the spring settles.
        assert!(at(1.5).abs() < 1.0);
        // A harder kick is held at the largest pitch; a half weight halves it.
        let hard = (0..60).map(|i| ollie_pitch(0.2 + f64::from(i) / 120.0, 1.0, 0.2, 2000.0, 10.0, 0.6, 36.0)).fold(0.0, f64::max);
        assert_eq!(hard, 36.0);
        assert!((ollie_pitch(0.3, 0.5, 0.2, 600.0, 10.0, 0.6, 36.0) * 2.0 - at(0.3)).abs() < 1e-9);
    }

    #[test]
    fn ollie_lifts_the_nose_about_the_tail() {
        let base = ([1.0, 2.0, 0.0], [0.0, 0.0, 0.0]);
        let place = deck_place(base, &DeckPose { pitch: 30.0, ..DeckPose::default() }, TAIL_PIVOT);
        // The rear axle stays put; the front axle rises.
        assert!(near(point(place, TAIL_PIVOT), point(base, TAIL_PIVOT)));
        let front = point(place, [0.0, 18.0, -4.5]);
        // 36 units from the rear axle at 30°: 18 up.
        assert!((front[2] - (-4.5 + 18.0)).abs() < 1e-3, "front {front:?}");
    }

    #[test]
    fn kickflip_rolls_the_deck_a_full_turn_and_shuvit_spins_it_half() {
        let base = ([0.0, 0.0, 0.0], [0.0, 0.0, 40.0]);
        let left = [-6.2, 0.0, 0.0];
        let half_flip = deck_place(base, &DeckPose { roll: 180.0, ..DeckPose::default() }, MIDDLE_PIVOT);
        // Half way the deck is upside down: its left edge is on the right, its top below.
        let up = point(half_flip, [0.0, 0.0, 1.0]);
        assert!(up[2] < -0.99, "up {up:?}");
        assert!(near(point(half_flip, left), point(base, [6.2, 0.0, 0.0])));
        let flip = deck_place(base, &DeckPose { roll: 360.0, ..DeckPose::default() }, MIDDLE_PIVOT);
        assert!(near(point(flip, left), point(base, left)));
        // The shove-it turns the board end for end, flat.
        let shuv = deck_place(base, &DeckPose { yaw: 180.0, ..DeckPose::default() }, MIDDLE_PIVOT);
        assert!(near(point(shuv, [0.0, 18.0, -4.5]), point(base, [0.0, -18.0, -4.5])));
        assert!(near(point(shuv, [0.0, 0.0, 1.0]), point(base, [0.0, 0.0, 1.0])));
        let quarter = deck_place(base, &DeckPose { yaw: 90.0, ..DeckPose::default() }, MIDDLE_PIVOT);
        assert!(!near(point(quarter, [0.0, 18.0, 0.0]), point(base, [0.0, 18.0, 0.0])));
        // A rise lifts the whole deck.
        let risen = deck_place(base, &DeckPose { rise: 1.5, ..DeckPose::default() }, MIDDLE_PIVOT);
        assert!((risen.0[2] - 15.0).abs() < 1e-4);
    }

    #[test]
    fn a_released_trick_settles_its_lift_instead_of_dropping() {
        let start = DeckPose { rise: 1.55, pitch: 2.0, roll: 360.0, yaw: 180.0 };
        let at = |t| settle_pose(&start, t, SETTLE_SECONDS);
        // At release the deck is still up, its turn already whole.
        assert_eq!(at(0.0), Some(DeckPose { rise: 1.55, pitch: 2.0, roll: 0.0, yaw: 0.0 }));
        // It comes down over the clip's blend, never rising, and is gone after it.
        let rises: Vec<f64> = (0..=4).map(|i| at(f64::from(i) * 0.016).map_or(0.0, |p| p.rise)).collect();
        assert!(rises.windows(2).all(|w| w[1] < w[0]), "{rises:?}");
        assert!(rises[1] > 1.2, "no drop in the first frame: {rises:?}");
        assert!((at(SETTLE_SECONDS / 2.0).unwrap().rise - 0.775).abs() < 1e-9);
        assert_eq!(at(SETTLE_SECONDS), None);
    }

    #[test]
    fn catch_turns_towards_the_final_at_the_rate() {
        assert_eq!(catch_step(320.0, 360.0, 0.02, 900.0), 338.0);
        assert_eq!(catch_step(355.0, 360.0, 0.02, 900.0), 360.0);
        assert_eq!(catch_step(190.0, 180.0, 0.02, 900.0), 180.0);
    }

    /// #6356: the deck in the air keeps its place on the feet as they rise and tilt
    /// (a grab tucks them up and turns them), and none of the carry is left at k = 0.
    #[test]
    fn the_air_board_moves_with_the_feet() {
        let foot = |p: [f32; 3], pitch: f64| (p, rx(pitch));
        // Standing on the deck: feet 9 apart along the board, 6 above its root.
        let start = feet_frame(foot([0.0, 9.0, 6.0], 0.0), foot([0.0, -9.0, 6.0], 0.0)).unwrap();
        // Tucked: lifted 12, pitched 30° nose down about the board's cross axis.
        let lift = |p: [f32; 3]| {
            let q = nif_blocks::apply(&rx(-30.0), p);
            [q[0], q[1], q[2] + 12.0]
        };
        let now = feet_frame(foot(lift([0.0, 9.0, 6.0]), -30.0), foot(lift([0.0, -9.0, 6.0]), -30.0)).unwrap();
        let carry = carry_between(&start, &now);
        let base = ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]);
        let drawn = carried_place(base, &carry, 1.0);
        // Every point of the board moved as the feet did: the nose, the tail, the root.
        for p in [[0.0, 18.0, -4.5], [0.0, -18.0, -4.5], [6.2, 0.0, 0.0]] {
            assert!(near(point(drawn, p), lift(p)), "{p:?}: {:?} vs {:?}", point(drawn, p), lift(p));
        }
        let none = carried_place(base, &carry, 0.0);
        assert!(near(none.0, base.0) && near(none.1, base.1));
        // Half settled: half the lift at the root.
        assert!((carried_place(base, &carry, 0.5).0[2] - 6.0).abs() < 0.5);
        // Feet on one point give no frame.
        assert!(feet_frame(foot([1.0, 2.0, 3.0], 0.0), foot([1.0, 2.0, 3.0], 0.0)).is_none());
    }
}
