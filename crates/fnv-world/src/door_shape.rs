//! A door's bounds when its DOOR record leaves them out, for seamless doors
//! (docs/design/seamless-doors.md §3, #5771).
//!
//! A door's frame (`crate::doorway::door_frame`) and its generated swing are read from its
//! record's object bounds (OBND, model space). Many load doors have an empty OBND (all its
//! values 0), most of them doors drawn static and cloth flaps: of the load doors on links
//! with an interior, `woodshackdooralt.nif` 34, the office doors drawn static
//! (`offdoormetalframestatic.nif` 26, `offdoorwoodstatic.nif` 10, `offdoorwoodframestatic.nif`
//! 9, `offdoormetalstatic.nif` 7), `doortentaltnv.nif` 6 and `nvgomorrahdoor01.nif` 4; and
//! some a flat one that measures nothing of their model: `WastelandMarqueeDoor01`'s (32
//! doors) is 31 by 0 by 50, 127 off to the side of the cloth flap its model draws 104 wide
//! and 160 high [observed: `fnvtool sim seamless-doors`, the DOOR records and the models,
//! FalloutNV.esm and its five story and weapon masters, 2026-12-05]. For those the bounds of
//! the model itself stand in ([`door_bounds`]), as the record would hold them had they been
//! measured [hypothesis: the editor fills OBND from the model's geometry, and an empty or flat
//! one was never measured].

/// Model-space bounds (min, max), as OBND holds them.
pub type Bounds = ([f32; 3], [f32; 3]);

/// The bounds' extent along each axis.
fn extents(b: Bounds) -> [f32; 3] {
    [0, 1, 2].map(|k| b.1[k] - b.0[k])
}

/// Whether a record's OBND `b` measures its door: a finite extent along each of the three
/// axes. An empty OBND (all zeros) does not, nor a flat one (see the module's note).
pub fn measures(b: Bounds) -> bool {
    extents(b).iter().all(|x| x.is_finite() && *x > 0.0)
}

/// Whether a model's own bounds `b` span a door: a height and a width (its longer horizontal
/// extent), every extent finite and none negative. A flat model (a cloth flap drawn as one
/// plane) spans one.
pub fn spans(b: Bounds) -> bool {
    let e = extents(b);
    e.iter().all(|x| x.is_finite() && *x >= 0.0) && e[2] > 0.0 && e[0].max(e[1]) > 0.0
}

/// [design, #5771] The bounds a door's frame and swing are read from: its record's (`record`)
/// when they measure it ([`measures`]), else its model's own (`model`, [`spans`]): the bounds
/// of the shapes it draws at rest (the shapes it hides, its editor markers and its helper
/// shapes left out: nvforever's renderer and `fnvtool sim seamless-doors`), or where the
/// drawing is not at hand, of its collision (nvf-play's physics, a few units inside the
/// drawing); else none.
pub fn door_bounds(record: Option<Bounds>, model: Option<Bounds>) -> Option<Bounds> {
    record.filter(|&b| measures(b)).or(model.filter(|&b| spans(b)))
}

/// Why a door with an interior on a side keeps the short fade instead of being walked
/// through [owner 2026-12-05: ladders, sewer lids, floor hatches and cellar doors, doors placed
/// leaning, elevators and the Legion's tent keep it]: the original shows its loading screen as E
/// is pressed on such a door, and nothing in the data shows the player climbing, stooping or
/// riding through it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FadeException {
    /// A ladder's end, a lid, a hatch or a cellar door: going through means climbing
    /// ([`fade_exception`]).
    Climb,
    /// A door placed leaning over: its up more than `crate::doorway::UPRIGHT_MIN` allows off
    /// the upright, less than [`LYING_COS`] off.
    Leaning,
    /// An elevator's door: going through means a ride ([`model_fade_exception`]).
    Elevator,
    /// The Legion's tent entrance, the whole tent its door model ([`model_fade_exception`]).
    Tent,
}

impl FadeException {
    /// How `fnvtool sim seamless-doors` and the design notes name it.
    pub fn label(self) -> &'static str {
        match self {
            FadeException::Climb => "climb (fade)",
            FadeException::Leaning => "leaning (fade)",
            FadeException::Elevator => "elevator (fade)",
            FadeException::Tent => "tent (fade)",
        }
    }
}

/// The door models of the masters' elevators: every DOOR record naming one of them (16) is
/// named as an elevator's ("Elevator", "Elevator Door", Dead Money's "Vault Elevator" and
/// "Suites Elevator": HotelElevatorDoor01 and 02, GomorraElevatorDoor, Lucky38ElevatorDoor,
/// WeatherStationElevatorDoor, VTopsPresidentialDoor, NVDLC01ElevatorVaultLevel, …) and opens
/// with `DRSElevatorHotelOpen` [observed: `fnvtool sim door-models`, `esm decode`,
/// FalloutNV.esm and DeadMoney.esm, 2026-12-05].
pub const ELEVATOR_MODELS: [&str; 4] = ["hotelelevatordoor01.nif", "hotelelevatordoor02.nif", "nvlucky38elevatordoor.nif", "nvdlc01elevatordoor01.nif"];
/// The Legion's tent entrance, the whole tent (327 by 326 by 208) drawn as the door, its DOOR
/// records (CLTentFullDoorCH1, VHDLegionLegateTentExtDoor) named "Tent Flap" [observed:
/// `fnvtool sim door-models`, `sim seamless-doors`, 2026-12-05].
pub const WHOLE_TENT_MODELS: [&str; 1] = ["cl_tentdoorloadch01.nif"];

/// [owner 2026-12-05] The fade exception a door's model alone makes (`model`: its path, as its
/// DOOR record names it, any case and either slash): an elevator's door ([`ELEVATOR_MODELS`]:
/// the owner, "elevators take the short fade, like ladders", neither swinging nor sliding) or
/// the Legion's whole tent ([`WHOLE_TENT_MODELS`]).
pub fn model_fade_exception(model: &str) -> Option<FadeException> {
    let name = model.rsplit(['\\', '/']).next().unwrap_or(model);
    let is = |list: &[&str]| list.iter().any(|m| m.eq_ignore_ascii_case(name));
    if is(&ELEVATOR_MODELS) {
        Some(FadeException::Elevator)
    } else if is(&WHOLE_TENT_MODELS) {
        Some(FadeException::Tent)
    } else {
        None
    }
}

/// A door whose up leans this far from upright or further (the cosine of 45°) lies: a hatch
/// or a lid placed along the floor or the ceiling [design, #5771].
pub const LYING_COS: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// An upright door whose bounds are less high than this share of their narrower horizontal
/// extent is a lid modelled lying (a sewer lid), and one higher than this many times their
/// wider one is a ladder [design, #5771].
pub const LID_HEIGHT: f32 = 0.6;
pub const LADDER_HEIGHT: f32 = 2.5;

/// [design, #5771] Whether a door placed turned by `rot` (radians, as placed), with the
/// bounds `bounds` (model space, [`door_bounds`]), is one the owner keeps fading
/// ([`FadeException`]), by its model's own up (a door is modelled standing, a lid or a hatch
/// lying): lying ([`LYING_COS`]: a lid stood up in a wall is still a lid), or upright and
/// modelled as a lid or a ladder ([`LID_HEIGHT`], [`LADDER_HEIGHT`]), it is climbed; leaning,
/// it leans. `None` for an upright door shaped as a door, or one whose bounds are not known.
pub fn fade_exception(rot: [f32; 3], bounds: Option<Bounds>) -> Option<FadeException> {
    judged(rot, bounds, 2)
}

/// [design, #5771] [`fade_exception`] for a door whose model draws nothing but darkness
/// (`crate::opening::shows_nothing`), by its face instead: the two longer axes of its bounds,
/// the more upright of them its up (model up without bounds). Such a model may be placed
/// turned so that its own up lies along the ground and still stand as an opening
/// (`crate::opening::opening_frame`); its face lying, it is climbed.
pub fn face_fade_exception(rot: [f32; 3], bounds: Option<Bounds>) -> Option<FadeException> {
    let r = crate::transform::ref_rotation(rot);
    let up = bounds.map(extents).map_or(2, |e| {
        let thin = (0..3).min_by(|&a, &b| e[a].total_cmp(&e[b])).unwrap_or(2);
        (0..3).filter(|&k| k != thin).max_by(|&a, &b| r[6 + a].abs().total_cmp(&r[6 + b].abs())).unwrap_or(2)
    });
    judged(rot, bounds, up)
}

/// The fade exception of a door whose up is its model axis `up` ([`fade_exception`]).
fn judged(rot: [f32; 3], bounds: Option<Bounds>, up: usize) -> Option<FadeException> {
    // How upright model axis `up` stands: the z of the rotation's column `up`.
    let upright = crate::transform::ref_rotation(rot)[6 + up].abs();
    if upright <= LYING_COS {
        return Some(FadeException::Climb);
    }
    if upright < crate::doorway::UPRIGHT_MIN {
        return Some(FadeException::Leaning);
    }
    let e = extents(bounds?);
    let (a, b) = match up {
        0 => (e[1], e[2]),
        1 => (e[0], e[2]),
        _ => (e[0], e[1]),
    };
    (e[up] < LID_HEIGHT * a.min(b) || e[up] > LADDER_HEIGHT * a.max(b)).then_some(FadeException::Climb)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #5771: a record's bounds win when they measure the door; an empty OBND, a flat one
    /// (WastelandMarqueeDoor01's, off to the side of its model) or none gives the model's
    /// own, a flat model's included; nothing that spans it, nothing.
    #[test]
    fn a_door_takes_its_models_bounds_when_its_record_has_none() {
        let record = ([-7.1, -45.3, -71.6], [2.8, 45.3, 71.6]);
        let drawn = ([-8.0, -64.0, 0.0], [8.0, 64.0, 176.0]);
        let flap = ([0.0, -52.0, -80.0], [0.0, 52.0, 80.0]);
        let marquee_record = ([-15.0, 127.0, -124.0], [16.0, 127.0, -74.0]);
        assert_eq!(door_bounds(Some(record), Some(drawn)), Some(record));
        assert_eq!(door_bounds(Some(([0.0; 3], [0.0; 3])), Some(drawn)), Some(drawn), "an empty OBND");
        assert_eq!(door_bounds(Some(marquee_record), Some(flap)), Some(flap), "a flat OBND, a flat model");
        assert_eq!(door_bounds(None, Some(flap)), Some(flap));
        assert_eq!(door_bounds(Some(([0.0; 3], [0.0; 3])), None), None);
        assert_eq!(door_bounds(None, Some(([0.0; 3], [5.0, 5.0, 0.0]))), None, "no height");
        assert!(!spans(([1.0, 0.0, 0.0], [0.0, 1.0, 1.0])), "a negative extent");
    }

    /// #5771: by its model's up, a door lying along the floor, a lid (modelled lying, placed
    /// flat or stood up in a wall) or a ladder is climbed; one leaning over leans; an upright
    /// door, a flat cloth flap included, is neither.
    #[test]
    fn ladders_lids_hatches_climb_and_leaning_doors_lean() {
        use std::f32::consts::FRAC_PI_2;
        let door = Some(([-8.0, -64.0, 0.0], [8.0, 64.0, 176.0]));
        let flap = Some(([0.0, -52.0, -80.0], [0.0, 52.0, 80.0]));
        let lid = Some(([-40.0, -40.0, -3.0], [40.0, 40.0, 3.0]));
        let ladder = Some(([-20.0, -6.0, 0.0], [20.0, 6.0, 420.0]));
        assert_eq!(fade_exception([0.0; 3], door), None);
        assert_eq!(fade_exception([0.0; 3], flap), None, "flat, upright");
        assert_eq!(fade_exception([0.0, 0.0, 2.0], door), None, "turned about the upright only");
        assert_eq!(fade_exception([0.0; 3], lid), Some(FadeException::Climb), "a lid modelled lying");
        assert_eq!(fade_exception([FRAC_PI_2, 0.0, 0.0], lid), Some(FadeException::Climb), "the same lid stood up in a wall");
        assert_eq!(fade_exception([0.0; 3], ladder), Some(FadeException::Climb));
        assert_eq!(fade_exception([FRAC_PI_2, 0.0, 0.0], door), Some(FadeException::Climb), "lying");
        assert_eq!(fade_exception([0.44, 0.0, 0.0], door), Some(FadeException::Leaning), "25 degrees over");
        assert_eq!(fade_exception([0.0; 3], None), None);
    }

    /// #5771: by its face, an invisible door placed turned so that its model's up lies along
    /// the ground stands; one whose face lies is climbed, one whose face leans leans.
    #[test]
    fn an_invisible_door_is_judged_by_its_face() {
        use std::f32::consts::FRAC_PI_2;
        // An invisible cave door 66 deep (x) by 512 by 512.
        let cave = Some(([-16.0, -256.0, 0.0], [50.0, 256.0, 512.0]));
        assert_eq!(face_fade_exception([0.0; 3], cave), None);
        assert_eq!(face_fade_exception([FRAC_PI_2, 0.0, 0.0], cave), None, "its y up: its face still stands");
        assert_eq!(fade_exception([FRAC_PI_2, 0.0, 0.0], cave), Some(FadeException::Climb), "by its model's up it would lie");
        assert_eq!(face_fade_exception([0.0, FRAC_PI_2, 0.0], cave), Some(FadeException::Climb), "its face lying");
        assert_eq!(face_fade_exception([0.0, 0.44, 0.0], cave), Some(FadeException::Leaning), "its face 25 degrees over");
        assert_eq!(face_fade_exception([1.2, 0.0, 0.0], None), Some(FadeException::Climb), "no bounds: by its model's up");
    }

    /// #5771: an elevator's door model and the Legion's whole tent fade by their model alone,
    /// as their records name them (any case, either slash); a tent's flap that swings does not.
    #[test]
    fn elevators_and_the_whole_tent_fade_by_their_model() {
        assert_eq!(model_fade_exception("Architecture\\Urban\\HotelRoof\\HotelElevatorDoor01.NIF"), Some(FadeException::Elevator));
        assert_eq!(model_fade_exception("meshes/dungeons/nvlucky38/nvlucky38elevatordoor.nif"), Some(FadeException::Elevator));
        assert_eq!(model_fade_exception("architecture\\legion\\cl_tentdoorloadch01.nif"), Some(FadeException::Tent));
        assert_eq!(model_fade_exception("architecture\\wasteland\\doors\\doortentaltnv.nif"), None);
        assert_eq!(model_fade_exception("vdoorsliding02.nif"), None);
        assert_eq!((FadeException::Elevator.label(), FadeException::Tent.label()), ("elevator (fade)", "tent (fade)"));
    }
}
