//! The Boom generalized line-special codec (F3-B item 1a): the bit-packed
//! layout of `reference/boom/src/p_spec.h:85-189` decoded from a raw line
//! special into a typed descriptor, and re-encoded -- the inverse.
//!
//! A generalized special is a linedef type >= 8192 whose bits independently
//! parameterize one sector mover (boomref §0 "Generalized"): which trigger
//! classes reach it, the mover kind (floor / ceiling / lift / stairs /
//! crusher / door / locked door), and the kind's own fields -- range
//! (target), speed, direction, model, monster-enable, delay, crush, the
//! floor/ceiling texture-and-type-change selectors (the transfer-special
//! bits: they select WHICH sector special/texture the mover transfers, and
//! double as the monster-enable bit when no change is selected,
//! `boom p_spec.c:1125-1126`), and the locked door's key fields.
//!
//! The module is pure data + pure decisions (the `demo` codec pattern):
//! no engine state, no sector access, no dispatch. [`decode`] classifies with
//! Boom's exact base-range ladder (the dispatch walk at
//! `boom p_spec.c:1122-1183` / `:1986-2057` / `p_switch.c:238-306`) and
//! extracts the per-kind fields with the C's own masks/shifts; [`encode`]
//! repacks a descriptor to the canonical special. The dispatch integration
//! itself lives in `doom/p_genlin` (F3-B item 1b): the walk/use/shoot
//! ladders call [`decode`] at the special sites behind
//! [`Feature::GeneralizedSpecials`], and the dispatch-layer gates (the
//! tag rules, the `ML_SECRET` door bar, the locked-door trigger-class
//! restrictions, the raw-special stairs direction flip) live there --
//! this module stays the pure codec layer.
//!
//! ## Tier gating
//!
//! Like the demo codecs, the codec itself is ungated pure code: generalized
//! specials EXIST only at the Boom tier and the capability query
//! (`enabled(Feature::GeneralizedSpecials)`) gates the 1b dispatch
//! ladders (`doom/p_genlin/dispatch.rs`), exactly as upstream gates them
//! behind `!demo_compatibility`
//! (`boom p_spec.c:1115`, `:1979`, `p_switch.c:231`).
//!
//! ## The negative-special artifact
//!
//! Boom's ladder tests `(unsigned)line->special` against the bases
//! (`p_spec.c:1122` etc.), and `line_t.special` is a signed `short` there
//! exactly as it is `i16` here (`p_sight/types.rs`, the `line_t` port).
//! A special with bit 15 set therefore sign-extends into a huge unsigned
//! value and classifies as a FLOOR: fields are read from the low 13 bits
//! regardless (`boom p_genlin.c:67-77` masks after the base subtraction,
//! which cannot borrow across the field bits -- every field mask lies
//! below its base's lowest set bit). [`decode`] reproduces this with the
//! same `i16 -> u32` sign extension, so forged specials `0x8000..0xFFFF`
//! decode exactly as Boom would run them; [`encode`] cannot reproduce
//! those inputs (it emits the canonical `0x6000..0x7FFF` floor form),
//! which the roundtrip tests pin explicitly.

//* --- Base-range ladder (boom p_spec.h:88-97) ----------------------------
//* The kind is decided by which base the special reaches first; the bases
//* order floor > ceiling > door > locked > lift > stairs > crusher. Below
//* GenCrusherBase the special is not generalized at all (the dispatch
//* falls through to the regular/extended switch, boom p_spec.c:1200+).

/// Floor range start (`GenFloorBase`, `boom p_spec.h:88`): `0x6000..=0x7FFF`.
pub const GEN_FLOOR_BASE: u16 = 0x6000;
/// Ceiling range start (`GenCeilingBase`, `boom p_spec.h:89`): `0x4000..=0x5FFF`.
pub const GEN_CEILING_BASE: u16 = 0x4000;
/// Door range start (`GenDoorBase`, `boom p_spec.h:90`): `0x3C00..=0x3FFF`.
pub const GEN_DOOR_BASE: u16 = 0x3C00;
/// Locked-door range start (`GenLockedBase`, `boom p_spec.h:91`): `0x3800..=0x3BFF`.
pub const GEN_LOCKED_BASE: u16 = 0x3800;
/// Lift range start (`GenLiftBase`, `boom p_spec.h:92`): `0x3400..=0x37FF`.
pub const GEN_LIFT_BASE: u16 = 0x3400;
/// Stairs range start (`GenStairsBase`, `boom p_spec.h:93`): `0x3000..=0x33FF`.
pub const GEN_STAIRS_BASE: u16 = 0x3000;
/// Crusher range start (`GenCrusherBase`, `boom p_spec.h:94`): `0x2F80..=0x2FFF`.
/// The lowest generalized value; specials below it are regular/extended.
pub const GEN_CRUSHER_BASE: u16 = 0x2F80;

//* --- Trigger field, common to every kind (boom p_spec.h:96-97) ----------

/// The trigger-class mask (`TriggerType`, `boom p_spec.h:96`): bits 0-2.
pub const TRIGGER_TYPE: u16 = 0x0007;
/// The trigger-class shift (`TriggerTypeShift`, `boom p_spec.h:97`).
pub const TRIGGER_TYPE_SHIFT: u32 = 0;

//* --- Floor fields (boom p_spec.h:101-113) -------------------------------

/// `FloorCrush` (`boom p_spec.h:101`): bit 12.
pub const FLOOR_CRUSH: u16 = 0x1000;
pub const FLOOR_CRUSH_SHIFT: u32 = 12;
/// `FloorChange` (`boom p_spec.h:102`): bits 10-11, the texture/type
/// change selector (the transfer-special bits).
pub const FLOOR_CHANGE: u16 = 0x0C00;
pub const FLOOR_CHANGE_SHIFT: u32 = 10;
/// `FloorTarget` (`boom p_spec.h:103`): bits 7-9, the destination range.
pub const FLOOR_TARGET: u16 = 0x0380;
pub const FLOOR_TARGET_SHIFT: u32 = 7;
/// `FloorDirection` (`boom p_spec.h:104`): bit 6, set = up.
pub const FLOOR_DIRECTION: u16 = 0x0040;
pub const FLOOR_DIRECTION_SHIFT: u32 = 6;
/// `FloorModel` (`boom p_spec.h:105`): bit 5, the change model -- and the
/// monster-enable bit whenever [`FLOOR_CHANGE`] is zero
/// (`boom p_spec.c:1125-1126`).
pub const FLOOR_MODEL: u16 = 0x0020;
pub const FLOOR_MODEL_SHIFT: u32 = 5;
/// `FloorSpeed` (`boom p_spec.h:106`): bits 3-4.
pub const FLOOR_SPEED: u16 = 0x0018;
pub const FLOOR_SPEED_SHIFT: u32 = 3;

//* --- Ceiling fields (boom p_spec.h:117-129): floor's exact layout -------

/// `CeilingCrush` (`boom p_spec.h:117`): bit 12.
pub const CEILING_CRUSH: u16 = 0x1000;
pub const CEILING_CRUSH_SHIFT: u32 = 12;
/// `CeilingChange` (`boom p_spec.h:118`): bits 10-11.
pub const CEILING_CHANGE: u16 = 0x0C00;
pub const CEILING_CHANGE_SHIFT: u32 = 10;
/// `CeilingTarget` (`boom p_spec.h:119`): bits 7-9.
pub const CEILING_TARGET: u16 = 0x0380;
pub const CEILING_TARGET_SHIFT: u32 = 7;
/// `CeilingDirection` (`boom p_spec.h:120`): bit 6, set = up.
pub const CEILING_DIRECTION: u16 = 0x0040;
pub const CEILING_DIRECTION_SHIFT: u32 = 6;
/// `CeilingModel` (`boom p_spec.h:121`): bit 5 -- the monster-enable bit
/// when [`CEILING_CHANGE`] is zero (`boom p_spec.c:1134-1135`).
pub const CEILING_MODEL: u16 = 0x0020;
pub const CEILING_MODEL_SHIFT: u32 = 5;
/// `CeilingSpeed` (`boom p_spec.h:122`): bits 3-4.
pub const CEILING_SPEED: u16 = 0x0018;
pub const CEILING_SPEED_SHIFT: u32 = 3;

//* --- Lift fields (boom p_spec.h:133-141) ---------------------------------

/// `LiftTarget` (`boom p_spec.h:133`): bits 8-9.
pub const LIFT_TARGET: u16 = 0x0300;
pub const LIFT_TARGET_SHIFT: u32 = 8;
/// `LiftDelay` (`boom p_spec.h:134`): bits 6-7.
pub const LIFT_DELAY: u16 = 0x00C0;
pub const LIFT_DELAY_SHIFT: u32 = 6;
/// `LiftMonster` (`boom p_spec.h:135`): bit 5, monsters may activate.
pub const LIFT_MONSTER: u16 = 0x0020;
pub const LIFT_MONSTER_SHIFT: u32 = 5;
/// `LiftSpeed` (`boom p_spec.h:136`): bits 3-4.
pub const LIFT_SPEED: u16 = 0x0018;
pub const LIFT_SPEED_SHIFT: u32 = 3;

//* --- Stairs fields (boom p_spec.h:145-155) -------------------------------

/// `StairIgnore` (`boom p_spec.h:145`): bit 9, ignore floor textures when
/// chaining steps.
pub const STAIR_IGNORE: u16 = 0x0200;
pub const STAIR_IGNORE_SHIFT: u32 = 9;
/// `StairDirection` (`boom p_spec.h:146`): bit 8, set = up. Retriggerable
/// stairs flip this bit per activation at runtime (`boom p_genlin.c:798-799`)
/// -- runtime state, invisible to the decode.
pub const STAIR_DIRECTION: u16 = 0x0100;
pub const STAIR_DIRECTION_SHIFT: u32 = 8;
/// `StairStep` (`boom p_spec.h:147`): bits 6-7, the step size selector.
pub const STAIR_STEP: u16 = 0x00C0;
pub const STAIR_STEP_SHIFT: u32 = 6;
/// `StairMonster` (`boom p_spec.h:148`): bit 5. Boom's gun dispatcher
/// checks the crusher's monster bit by this same name -- identical bit
/// position (`boom p_spec.c:2053` vs `p_spec.h:148`/`:161`).
pub const STAIR_MONSTER: u16 = 0x0020;
pub const STAIR_MONSTER_SHIFT: u32 = 5;
/// `StairSpeed` (`boom p_spec.h:149`): bits 3-4.
pub const STAIR_SPEED: u16 = 0x0018;
pub const STAIR_SPEED_SHIFT: u32 = 3;

//* --- Crusher fields (boom p_spec.h:159-165) ------------------------------

/// `CrusherSilent` (`boom p_spec.h:159`): bit 6, the completely-quiet
/// crusher.
pub const CRUSHER_SILENT: u16 = 0x0040;
pub const CRUSHER_SILENT_SHIFT: u32 = 6;
/// `CrusherMonster` (`boom p_spec.h:160`): bit 5, monsters may activate.
pub const CRUSHER_MONSTER: u16 = 0x0020;
pub const CRUSHER_MONSTER_SHIFT: u32 = 5;
/// `CrusherSpeed` (`boom p_spec.h:161`): bits 3-4.
pub const CRUSHER_SPEED: u16 = 0x0018;
pub const CRUSHER_SPEED_SHIFT: u32 = 3;

//* --- Door fields (boom p_spec.h:169-177) ---------------------------------

/// `DoorDelay` (`boom p_spec.h:169`): bits 8-9, the open/close wait.
pub const DOOR_DELAY: u16 = 0x0300;
pub const DOOR_DELAY_SHIFT: u32 = 8;
/// `DoorMonster` (`boom p_spec.h:170`): bit 7, monsters may activate.
pub const DOOR_MONSTER: u16 = 0x0080;
pub const DOOR_MONSTER_SHIFT: u32 = 7;
/// `DoorKind` (`boom p_spec.h:171`): bits 5-6, the open/close function.
pub const DOOR_KIND: u16 = 0x0060;
pub const DOOR_KIND_SHIFT: u32 = 5;
/// `DoorSpeed` (`boom p_spec.h:172`): bits 3-4.
pub const DOOR_SPEED: u16 = 0x0018;
pub const DOOR_SPEED_SHIFT: u32 = 3;

//* --- Locked-door fields (boom p_spec.h:181-189) --------------------------

/// `LockedNKeys` (`boom p_spec.h:181`): bit 9, cards and skulls are
/// distinguished when set (`skulliscard`, `boom p_spec.c:789`).
pub const LOCKED_NKEYS: u16 = 0x0200;
pub const LOCKED_NKEYS_SHIFT: u32 = 9;
/// `LockedKey` (`boom p_spec.h:182`): bits 6-8, the key kind.
pub const LOCKED_KEY: u16 = 0x01C0;
pub const LOCKED_KEY_SHIFT: u32 = 6;
/// `LockedKind` (`boom p_spec.h:183`): bit 5 -- the only kind bit a
/// locked door has: open-wait-close vs open-and-stay (boomref §1.3
/// lists the function; the C maps Kind=0 to `genRaise`, which opens,
/// waits `topwait`, then closes, `boom p_genlin.c:972-987` +
/// `T_VerticalDoor`'s genRaise arm).
pub const LOCKED_KIND: u16 = 0x0020;
pub const LOCKED_KIND_SHIFT: u32 = 5;
/// `LockedSpeed` (`boom p_spec.h:184`): bits 3-4.
pub const LOCKED_SPEED: u16 = 0x0018;
pub const LOCKED_SPEED_SHIFT: u32 = 3;

//* --- Typed descriptor ----------------------------------------------------
//* One variant per mover kind, fields exactly the C decodes in p_genlin.c.
//* Enum variant ORDER is the C enum order (p_spec.h:193-311) -- decode maps
//* the raw field value by index, so reordering a variant would silently
//* corrupt every decode.

/// A decoded generalized line special: the trigger class plus the kind's
/// own parameterization.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GenLine
{
    /// The trigger class (bits 0-2).
    pub trigger: Trigger,
    /// The mover kind and its fields.
    pub kind: GenKind,
}

/// The generalized mover kinds, one per base range.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GenKind
{
    /// `GenFloorBase` range: a generalized floor mover.
    Floor(FloorSpec),
    /// `GenCeilingBase` range: a generalized ceiling mover.
    Ceiling(CeilingSpec),
    /// `GenLiftBase` range: a generalized lift (platform).
    Lift(LiftSpec),
    /// `GenStairsBase` range: a generalized stair builder.
    Stairs(StairsSpec),
    /// `GenCrusherBase` range: a generalized crusher ceiling.
    Crusher(CrusherSpec),
    /// `GenDoorBase` range: a generalized (unlocked) door.
    Door(DoorSpec),
    /// `GenLockedBase` range: a generalized locked door.
    LockedDoor(LockedDoorSpec),
}

/// The trigger classes (`triggertype_e`, `boom p_spec.h:193-203`) -- the
/// boomref §0 spellings P1/PR/S1/SR/W1/WR/G1/GR.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trigger
{
    /// Walk once (W1).
    WalkOnce,
    /// Walk retriggerable (WR).
    WalkMany,
    /// Switch once (S1).
    SwitchOnce,
    /// Switch retriggerable (SR).
    SwitchMany,
    /// Gun once (G1).
    GunOnce,
    /// Gun retriggerable (GR).
    GunMany,
    /// Push once (P1) -- the manual trigger: acts on the line's back sector.
    PushOnce,
    /// Push retriggerable (PR).
    PushMany,
}

/// The four motion speeds (`motionspeed_e`, `boom p_spec.h:207-213`);
/// each mover scales its base speed by 1/2/4/8 (stairs by 1/4..4,
/// lifts by 2/4/8/16 -- the scaling is the 1b dispatch's business).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Speed
{
    /// SpeedSlow.
    Slow,
    /// SpeedNormal.
    Normal,
    /// SpeedFast.
    Fast,
    /// SpeedTurbo.
    Turbo,
}

/// The motion direction bit (`FloorDirection`/`CeilingDirection`/
/// `StairDirection`, set = up: `floor->direction = Dirn ? 1 : -1`,
/// `boom p_genlin.c:115`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction
{
    /// Bit clear: down.
    Down,
    /// Bit set: up.
    Up,
}

/// The change-model bit (`FloorModel`/`CeilingModel`,
/// `floormodel_t`, `boom p_spec.h:241-245`): which sector donates the
/// texture/special when a change is selected. When NO change is selected
/// the same bit is the monster-enable flag instead
/// (`boom p_spec.c:1125-1126`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Model
{
    /// Trigger model (`FTriggerModel`): the trigger line's front sector.
    Trigger,
    /// Numeric model (`FNumericModel`): the sector at the destination
    /// height across the lowest-numbered two-sided line. When no change
    /// is selected, this bit value doubles as "monsters may activate".
    Numeric,
}

/// The floor's destination range (`floortarget_e`,
/// `boom p_spec.h:217-227`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FloorTarget
{
    /// `FtoHnF`: highest neighbor floor.
    ToHighestNeighborFloor,
    /// `FtoLnF`: lowest neighbor floor.
    ToLowestNeighborFloor,
    /// `FtoNnF`: next neighbor floor (direction-dependent).
    ToNextNeighborFloor,
    /// `FtoLnC`: lowest neighbor ceiling.
    ToLowestNeighborCeiling,
    /// `FtoC`: the sector's own ceiling.
    ToCeiling,
    /// `FbyST`: by the shortest lower texture around.
    ByShortestLowerTexture,
    /// `Fby24`: by 24 units.
    By24,
    /// `Fby32`: by 32 units.
    By32,
}

/// The ceiling's destination range (`ceilingtarget_e`,
/// `boom p_spec.h:249-259`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CeilingTarget
{
    /// `CtoHnC`: highest neighbor ceiling.
    ToHighestNeighborCeiling,
    /// `CtoLnC`: lowest neighbor ceiling.
    ToLowestNeighborCeiling,
    /// `CtoNnC`: next neighbor ceiling (direction-dependent).
    ToNextNeighborCeiling,
    /// `CtoHnF`: highest neighbor floor.
    ToHighestNeighborFloor,
    /// `CtoF`: the sector's own floor.
    ToFloor,
    /// `CbyST`: by the shortest upper texture around.
    ByShortestUpperTexture,
    /// `Cby24`: by 24 units.
    By24,
    /// `Cby32`: by 32 units.
    By32,
}

/// The floor texture/type change selector (`floorchange_e`,
/// `boom p_spec.h:231-237`). These are the transfer-special bits: what
/// the mover copies from the model sector at completion.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FloorChange
{
    /// `FNoChg`: no change -- the model bit is the monster flag instead.
    None,
    /// `FChgZero`: texture copied, sector type zeroed (Tx0).
    TextureAndZeroType,
    /// `FChgTxt`: texture copied, type untouched (Tx).
    TextureOnly,
    /// `FChgTyp`: texture and sector type copied (TxTy).
    TextureAndType,
}

/// The ceiling texture/type change selector (`ceilingchange_e`,
/// `boom p_spec.h:263-269`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CeilingChange
{
    /// `CNoChg`: no change -- the model bit is the monster flag instead.
    None,
    /// `CChgZero`: texture copied, sector type zeroed.
    TextureAndZeroType,
    /// `CChgTxt`: texture copied, type untouched.
    TextureOnly,
    /// `CChgTyp`: texture and sector type copied.
    TextureAndType,
}

/// The lift's destination range (`lifttarget_e`, `boom p_spec.h:281-287`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LiftTarget
{
    /// `F2LnF`: lift to lowest neighbor floor.
    ToLowestNeighborFloor,
    /// `F2NnF`: lift to next lowest neighbor floor.
    ToNextLowestNeighborFloor,
    /// `F2LnC`: lift to lowest neighbor ceiling (clamped to the floor).
    ToLowestNeighborCeiling,
    /// `LnF2HnF`: perpetual lift between lowest and highest neighbor
    /// floors (also reactivates lifts in stasis, `boom p_genlin.c:487-488`).
    PerpetualLowToHigh,
}

/// The lift's wait delay (`boom p_genlin.c:581-595`): 1s / `PLATWAIT`
/// (3s, `boom p_spec.h:55`) / 5s / 10s.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LiftDelay
{
    /// 1 second (35 tics).
    Sec1,
    /// 3 seconds (`PLATWAIT*35` = 105 tics, `boom p_spec.h:55`).
    Sec3,
    /// 5 seconds (175 tics).
    Sec5,
    /// 10 seconds (350 tics).
    Sec10,
}

/// The stair step size (`boom p_genlin.c:704-719`): 4 / 8 / 16 / 24 units.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StairStep
{
    /// 4 units (generalized-only).
    Steps4,
    /// 8 units.
    Steps8,
    /// 16 units.
    Steps16,
    /// 24 units (generalized-only).
    Steps24,
}

/// The generalized door's function (`doorkind_e`,
/// `boom p_spec.h:291-297`; the assignments at
/// `boom p_genlin.c:1104-1137`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DoorKind
{
    /// `OdCDoor`: open, wait, then close.
    OpenThenClose,
    /// `ODoor`: open and stay open.
    OpenStay,
    /// `CdODoor`: close, wait, then open.
    CloseThenOpen,
    /// `CDoor`: close and stay closed.
    CloseStay,
}

/// The door's open/close wait (`boom p_genlin.c:1066-1081`): 35 / 150
/// (`VDOORWAIT`, `boom p_spec.h:51`) / 300 / 1050 tics -- the boomref
/// §1.3 table's 1s/4s/9s/30s columns.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DoorDelay
{
    /// 1 second (35 tics).
    Sec1,
    /// 4 seconds (`VDOORWAIT` = 150 tics, `boom p_spec.h:51`).
    Sec4,
    /// 9 seconds (2*`VDOORWAIT` = 300 tics).
    Sec9,
    /// 30 seconds (7*`VDOORWAIT` = 1050 tics).
    Sec30,
}

/// The locked door's key requirement (`keykind_e`,
/// `boom p_spec.h:299-311`); the unlock predicates live in
/// `P_CanUnlockGenDoor` (`boom p_spec.c:784-920`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyKind
{
    /// `AnyKey`: any of the six keys.
    Any,
    /// `RCard`: red card (or red skull when skulls are not distinguished).
    RedCard,
    /// `BCard`: blue card (or blue skull).
    BlueCard,
    /// `YCard`: yellow card (or yellow skull).
    YellowCard,
    /// `RSkull`: red skull (or red card).
    RedSkull,
    /// `BSkull`: blue skull (or blue card).
    BlueSkull,
    /// `YSkull`: yellow skull (or yellow card).
    YellowSkull,
    /// `AllKeys`: every color -- all six, or one per color when skulls
    /// are not distinguished (the All6/All3 split,
    /// `boom p_spec.c:882-916`).
    All,
}

/// The generalized floor fields (`EV_DoGenFloor`,
/// `boom p_genlin.c:59-77`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FloorSpec
{
    /// Bit 12: the mover crushes.
    pub crush: bool,
    /// Bits 10-11: the texture/type transfer selection.
    pub change: FloorChange,
    /// Bit 5: the change model -- the monster flag while [`FloorChange::None`].
    pub model: Model,
    /// Bits 7-9: the destination range.
    pub target: FloorTarget,
    /// Bit 6: up when set.
    pub direction: Direction,
    /// Bits 3-4: the motion speed.
    pub speed: Speed,
}

/// The generalized ceiling fields (`EV_DoGenCeiling`,
/// `boom p_genlin.c:261-280`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CeilingSpec
{
    /// Bit 12: the mover crushes.
    pub crush: bool,
    /// Bits 10-11: the texture/type transfer selection.
    pub change: CeilingChange,
    /// Bit 5: the change model -- the monster flag while [`CeilingChange::None`].
    pub model: Model,
    /// Bits 7-9: the destination range.
    pub target: CeilingTarget,
    /// Bit 6: up when set.
    pub direction: Direction,
    /// Bits 3-4: the motion speed.
    pub speed: Speed,
}

/// The generalized lift fields (`EV_DoGenLift`,
/// `boom p_genlin.c:465-480`; the monster bit is consumed at the
/// dispatches, `boom p_spec.c:1168-1170` etc.).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LiftSpec
{
    /// Bit 5 (`LiftMonster`): monsters may activate.
    pub monster: bool,
    /// Bits 8-9: the destination range.
    pub target: LiftTarget,
    /// Bits 6-7: the wait delay.
    pub delay: LiftDelay,
    /// Bits 3-4: the motion speed.
    pub speed: Speed,
}

/// The generalized stair-builder fields (`EV_DoGenStairs`,
/// `boom p_genlin.c:614-643`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StairsSpec
{
    /// Bit 5 (`StairMonster`): monsters may activate.
    pub monster: bool,
    /// Bit 9 (`StairIgnore`): chain steps across differing floor textures.
    pub ignore_textures: bool,
    /// Bit 8: build up when set.
    pub direction: Direction,
    /// Bits 6-7: the step size.
    pub step: StairStep,
    /// Bits 3-4: the build speed.
    pub speed: Speed,
}

/// The generalized crusher fields (`EV_DoGenCrusher`,
/// `boom p_genlin.c:811-825`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CrusherSpec
{
    /// Bit 5 (`CrusherMonster`): monsters may activate.
    pub monster: bool,
    /// Bit 6 (`CrusherSilent`): completely quiet.
    pub silent: bool,
    /// Bits 3-4: the crush speed.
    pub speed: Speed,
}

/// The generalized door fields (`EV_DoGenDoor`,
/// `boom p_genlin.c:1010-1024`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DoorSpec
{
    /// Bit 7 (`DoorMonster`): monsters may activate (still barred by
    /// `ML_SECRET` -- a 1b dispatch gate, `boom p_spec.c:1144-1148`).
    pub monster: bool,
    /// Bits 5-6: the open/close function.
    pub kind: DoorKind,
    /// Bits 8-9: the open/close wait.
    pub delay: DoorDelay,
    /// Bits 3-4: the motion speed.
    pub speed: Speed,
}

/// The generalized locked-door fields (`EV_DoGenLockedDoor`,
/// `boom p_genlin.c:908-921`, plus the key fields `P_CanUnlockGenDoor`
/// decodes, `boom p_spec.c:788-792`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LockedDoorSpec
{
    /// Bit 9 (`LockedNKeys`): a card lock refuses the matching skull
    /// (and vice versa) when set; when clear either opens; with
    /// [`KeyKind::All`] the flag picks all-six vs one-per-color.
    pub keys_distinguished: bool,
    /// Bit 5 (`LockedKind`): open and stay when set, open-wait-close
    /// when clear (`boom p_genlin.c:972-987`).
    pub open_stay: bool,
    /// Bits 6-8: the key kind.
    pub key: KeyKind,
    /// Bits 3-4: the motion speed.
    pub speed: Speed,
}

impl FloorSpec
{
    /// Boom's monster gate for generalized floors: monsters may activate
    /// only when no texture/type change is selected AND the model bit is
    /// set -- "FloorModel is 'Allow Monsters' if FloorChange is 0"
    /// (`boom p_spec.c:1124-1126`, the same predicate at the gun
    /// dispatcher `:1988-1990` and the use dispatcher
    /// `p_switch.c:240-242`). 1b consumes this at the dispatch arms.
    pub fn monsters_may_activate(&self) -> bool
    {
        self.change == FloorChange::None && self.model == Model::Numeric
    }
}

impl CeilingSpec
{
    /// Boom's monster gate for generalized ceilings -- the floor
    /// predicate over the ceiling's own bits
    /// (`boom p_spec.c:1133-1135`, `:1998-2000`, `p_switch.c:249-251`).
    pub fn monsters_may_activate(&self) -> bool
    {
        self.change == CeilingChange::None && self.model == Model::Numeric
    }
}

//* --- Decode --------------------------------------------------------------

/// Whether `special` falls in one of Boom's generalized base ranges --
/// the ladder's fall-through answer (`Some` = a generalized dispatch
/// would claim it, `boom p_spec.c:1122-1183`). Negative specials
/// classify as floors per the sign-extension artifact (module doc).
pub fn is_generalized(special: i16) -> bool { decode(special).is_some() }

/// Decode a raw line special into its typed generalized descriptor, or
/// `None` when the special is not generalized (below `GenCrusherBase` in
/// the unsigned ladder -- regular/extended territory). Field extraction
/// masks the raw special directly: every field mask lies below its base's
/// lowest set bit, so Boom's subtract-the-base-then-mask
/// (`boom p_genlin.c:67-77`) cannot differ.
pub fn decode(special: i16) -> Option<GenLine>
{
    let kind = if (special as u32) >= GEN_FLOOR_BASE as u32
    {
        GenKind::Floor(FloorSpec
        {
            crush: bits(special, FLOOR_CRUSH, FLOOR_CRUSH_SHIFT) != 0,
            change: floor_change(bits(special, FLOOR_CHANGE, FLOOR_CHANGE_SHIFT)),
            model: model(bits(special, FLOOR_MODEL, FLOOR_MODEL_SHIFT)),
            target: floor_target(bits(special, FLOOR_TARGET, FLOOR_TARGET_SHIFT)),
            direction: direction(bits(special, FLOOR_DIRECTION, FLOOR_DIRECTION_SHIFT)),
            speed: speed(bits(special, FLOOR_SPEED, FLOOR_SPEED_SHIFT)),
        })
    }
    else if (special as u32) >= GEN_CEILING_BASE as u32
    {
        GenKind::Ceiling(CeilingSpec
        {
            crush: bits(special, CEILING_CRUSH, CEILING_CRUSH_SHIFT) != 0,
            change: ceiling_change(bits(special, CEILING_CHANGE, CEILING_CHANGE_SHIFT)),
            model: model(bits(special, CEILING_MODEL, CEILING_MODEL_SHIFT)),
            target: ceiling_target(bits(special, CEILING_TARGET, CEILING_TARGET_SHIFT)),
            direction: direction(bits(special, CEILING_DIRECTION, CEILING_DIRECTION_SHIFT)),
            speed: speed(bits(special, CEILING_SPEED, CEILING_SPEED_SHIFT)),
        })
    }
    else if (special as u32) >= GEN_DOOR_BASE as u32
    {
        GenKind::Door(DoorSpec
        {
            monster: bits(special, DOOR_MONSTER, DOOR_MONSTER_SHIFT) != 0,
            kind: door_kind(bits(special, DOOR_KIND, DOOR_KIND_SHIFT)),
            delay: door_delay(bits(special, DOOR_DELAY, DOOR_DELAY_SHIFT)),
            speed: speed(bits(special, DOOR_SPEED, DOOR_SPEED_SHIFT)),
        })
    }
    else if (special as u32) >= GEN_LOCKED_BASE as u32
    {
        GenKind::LockedDoor(LockedDoorSpec
        {
            keys_distinguished: bits(special, LOCKED_NKEYS, LOCKED_NKEYS_SHIFT) != 0,
            open_stay: bits(special, LOCKED_KIND, LOCKED_KIND_SHIFT) != 0,
            key: key_kind(bits(special, LOCKED_KEY, LOCKED_KEY_SHIFT)),
            speed: speed(bits(special, LOCKED_SPEED, LOCKED_SPEED_SHIFT)),
        })
    }
    else if (special as u32) >= GEN_LIFT_BASE as u32
    {
        GenKind::Lift(LiftSpec
        {
            monster: bits(special, LIFT_MONSTER, LIFT_MONSTER_SHIFT) != 0,
            target: lift_target(bits(special, LIFT_TARGET, LIFT_TARGET_SHIFT)),
            delay: lift_delay(bits(special, LIFT_DELAY, LIFT_DELAY_SHIFT)),
            speed: speed(bits(special, LIFT_SPEED, LIFT_SPEED_SHIFT)),
        })
    }
    else if (special as u32) >= GEN_STAIRS_BASE as u32
    {
        GenKind::Stairs(StairsSpec
        {
            monster: bits(special, STAIR_MONSTER, STAIR_MONSTER_SHIFT) != 0,
            ignore_textures: bits(special, STAIR_IGNORE, STAIR_IGNORE_SHIFT) != 0,
            direction: direction(bits(special, STAIR_DIRECTION, STAIR_DIRECTION_SHIFT)),
            step: stair_step(bits(special, STAIR_STEP, STAIR_STEP_SHIFT)),
            speed: speed(bits(special, STAIR_SPEED, STAIR_SPEED_SHIFT)),
        })
    }
    else if (special as u32) >= GEN_CRUSHER_BASE as u32
    {
        GenKind::Crusher(CrusherSpec
        {
            monster: bits(special, CRUSHER_MONSTER, CRUSHER_MONSTER_SHIFT) != 0,
            silent: bits(special, CRUSHER_SILENT, CRUSHER_SILENT_SHIFT) != 0,
            speed: speed(bits(special, CRUSHER_SPEED, CRUSHER_SPEED_SHIFT)),
        })
    }
    else
    {
        return None;
    };
    Some(GenLine { trigger: trigger(bits(special, TRIGGER_TYPE, TRIGGER_TYPE_SHIFT)), kind })
}

/// The C's field extractor: `(value & MASK) >> SHIFT` with `value` the
/// (base-subtracted) special (`boom p_genlin.c:71-77`).
fn bits(special: i16, mask: u16, shift: u32) -> u16 { ((special as u16) & mask) >> shift }

fn trigger(raw: u16) -> Trigger
{
    match raw
    {
        0 => Trigger::WalkOnce,
        1 => Trigger::WalkMany,
        2 => Trigger::SwitchOnce,
        3 => Trigger::SwitchMany,
        4 => Trigger::GunOnce,
        5 => Trigger::GunMany,
        6 => Trigger::PushOnce,
        7 => Trigger::PushMany,
        _ => unreachable!(),
    }
}

fn speed(raw: u16) -> Speed
{
    match raw
    {
        0 => Speed::Slow,
        1 => Speed::Normal,
        2 => Speed::Fast,
        3 => Speed::Turbo,
        _ => unreachable!(),
    }
}

fn direction(raw: u16) -> Direction
{
    match raw
    {
        0 => Direction::Down,
        1 => Direction::Up,
        _ => unreachable!(),
    }
}

fn model(raw: u16) -> Model
{
    match raw
    {
        0 => Model::Trigger,
        1 => Model::Numeric,
        _ => unreachable!(),
    }
}

fn floor_target(raw: u16) -> FloorTarget
{
    match raw
    {
        0 => FloorTarget::ToHighestNeighborFloor,
        1 => FloorTarget::ToLowestNeighborFloor,
        2 => FloorTarget::ToNextNeighborFloor,
        3 => FloorTarget::ToLowestNeighborCeiling,
        4 => FloorTarget::ToCeiling,
        5 => FloorTarget::ByShortestLowerTexture,
        6 => FloorTarget::By24,
        7 => FloorTarget::By32,
        _ => unreachable!(),
    }
}

fn floor_change(raw: u16) -> FloorChange
{
    match raw
    {
        0 => FloorChange::None,
        1 => FloorChange::TextureAndZeroType,
        2 => FloorChange::TextureOnly,
        3 => FloorChange::TextureAndType,
        _ => unreachable!(),
    }
}

fn ceiling_target(raw: u16) -> CeilingTarget
{
    match raw
    {
        0 => CeilingTarget::ToHighestNeighborCeiling,
        1 => CeilingTarget::ToLowestNeighborCeiling,
        2 => CeilingTarget::ToNextNeighborCeiling,
        3 => CeilingTarget::ToHighestNeighborFloor,
        4 => CeilingTarget::ToFloor,
        5 => CeilingTarget::ByShortestUpperTexture,
        6 => CeilingTarget::By24,
        7 => CeilingTarget::By32,
        _ => unreachable!(),
    }
}

fn ceiling_change(raw: u16) -> CeilingChange
{
    match raw
    {
        0 => CeilingChange::None,
        1 => CeilingChange::TextureAndZeroType,
        2 => CeilingChange::TextureOnly,
        3 => CeilingChange::TextureAndType,
        _ => unreachable!(),
    }
}

fn lift_target(raw: u16) -> LiftTarget
{
    match raw
    {
        0 => LiftTarget::ToLowestNeighborFloor,
        1 => LiftTarget::ToNextLowestNeighborFloor,
        2 => LiftTarget::ToLowestNeighborCeiling,
        3 => LiftTarget::PerpetualLowToHigh,
        _ => unreachable!(),
    }
}

fn lift_delay(raw: u16) -> LiftDelay
{
    match raw
    {
        0 => LiftDelay::Sec1,
        1 => LiftDelay::Sec3,
        2 => LiftDelay::Sec5,
        3 => LiftDelay::Sec10,
        _ => unreachable!(),
    }
}

fn stair_step(raw: u16) -> StairStep
{
    match raw
    {
        0 => StairStep::Steps4,
        1 => StairStep::Steps8,
        2 => StairStep::Steps16,
        3 => StairStep::Steps24,
        _ => unreachable!(),
    }
}

fn door_kind(raw: u16) -> DoorKind
{
    match raw
    {
        0 => DoorKind::OpenThenClose,
        1 => DoorKind::OpenStay,
        2 => DoorKind::CloseThenOpen,
        3 => DoorKind::CloseStay,
        _ => unreachable!(),
    }
}

fn door_delay(raw: u16) -> DoorDelay
{
    match raw
    {
        0 => DoorDelay::Sec1,
        1 => DoorDelay::Sec4,
        2 => DoorDelay::Sec9,
        3 => DoorDelay::Sec30,
        _ => unreachable!(),
    }
}

fn key_kind(raw: u16) -> KeyKind
{
    match raw
    {
        0 => KeyKind::Any,
        1 => KeyKind::RedCard,
        2 => KeyKind::BlueCard,
        3 => KeyKind::YellowCard,
        4 => KeyKind::RedSkull,
        5 => KeyKind::BlueSkull,
        6 => KeyKind::YellowSkull,
        7 => KeyKind::All,
        _ => unreachable!(),
    }
}

//* --- Encode (the inverse, for tests and future demo tooling) -------------

/// Repack a descriptor to its canonical line special. The canonical form
/// is the unique special in `0x2F80..=0x7FFF` decoding back to `line`
/// (`encode(decode(x)) == x` holds for the whole canonical range; the
/// negative-special artifact inputs above it are not representable --
/// module doc).
pub fn encode(line: &GenLine) -> i16
{
    let (base, fields) = match line.kind
    {
        GenKind::Floor(f) => (
            GEN_FLOOR_BASE,
            flag(f.crush, FLOOR_CRUSH) |
                pick(f.change as u16, FLOOR_CHANGE, FLOOR_CHANGE_SHIFT) |
                pick(f.model as u16, FLOOR_MODEL, FLOOR_MODEL_SHIFT) |
                pick(f.target as u16, FLOOR_TARGET, FLOOR_TARGET_SHIFT) |
                pick(f.direction as u16, FLOOR_DIRECTION, FLOOR_DIRECTION_SHIFT) |
                pick(f.speed as u16, FLOOR_SPEED, FLOOR_SPEED_SHIFT),
        ),
        GenKind::Ceiling(c) => (
            GEN_CEILING_BASE,
            flag(c.crush, CEILING_CRUSH) |
                pick(c.change as u16, CEILING_CHANGE, CEILING_CHANGE_SHIFT) |
                pick(c.model as u16, CEILING_MODEL, CEILING_MODEL_SHIFT) |
                pick(c.target as u16, CEILING_TARGET, CEILING_TARGET_SHIFT) |
                pick(c.direction as u16, CEILING_DIRECTION, CEILING_DIRECTION_SHIFT) |
                pick(c.speed as u16, CEILING_SPEED, CEILING_SPEED_SHIFT),
        ),
        GenKind::Lift(l) => (
            GEN_LIFT_BASE,
            flag(l.monster, LIFT_MONSTER) |
                pick(l.target as u16, LIFT_TARGET, LIFT_TARGET_SHIFT) |
                pick(l.delay as u16, LIFT_DELAY, LIFT_DELAY_SHIFT) |
                pick(l.speed as u16, LIFT_SPEED, LIFT_SPEED_SHIFT),
        ),
        GenKind::Stairs(s) => (
            GEN_STAIRS_BASE,
            flag(s.monster, STAIR_MONSTER) |
                flag(s.ignore_textures, STAIR_IGNORE) |
                pick(s.direction as u16, STAIR_DIRECTION, STAIR_DIRECTION_SHIFT) |
                pick(s.step as u16, STAIR_STEP, STAIR_STEP_SHIFT) |
                pick(s.speed as u16, STAIR_SPEED, STAIR_SPEED_SHIFT),
        ),
        GenKind::Crusher(c) => (
            GEN_CRUSHER_BASE,
            flag(c.monster, CRUSHER_MONSTER) |
                flag(c.silent, CRUSHER_SILENT) |
                pick(c.speed as u16, CRUSHER_SPEED, CRUSHER_SPEED_SHIFT),
        ),
        GenKind::Door(d) => (
            GEN_DOOR_BASE,
            flag(d.monster, DOOR_MONSTER) |
                pick(d.kind as u16, DOOR_KIND, DOOR_KIND_SHIFT) |
                pick(d.delay as u16, DOOR_DELAY, DOOR_DELAY_SHIFT) |
                pick(d.speed as u16, DOOR_SPEED, DOOR_SPEED_SHIFT),
        ),
        GenKind::LockedDoor(l) => (
            GEN_LOCKED_BASE,
            flag(l.keys_distinguished, LOCKED_NKEYS) |
                flag(l.open_stay, LOCKED_KIND) |
                pick(l.key as u16, LOCKED_KEY, LOCKED_KEY_SHIFT) |
                pick(l.speed as u16, LOCKED_SPEED, LOCKED_SPEED_SHIFT),
        ),
    };
    (base | fields | (line.trigger as u16)) as i16
}

/// OR a boolean flag into the packed word. The argument is the
/// single-bit mask itself, not a pre-shifted 1: every flag field here is
/// one bit wide, so the mask IS its placement.
fn flag(set: bool, mask: u16) -> u16
{
    if set { mask } else { 0 }
}

/// Place a raw field value into the packed word at `mask >> shift`.
fn pick(value: u16, mask: u16, shift: u32) -> u16 { (value << shift) & mask }

#[cfg(test)]
mod tests
{
    use super::*;
    use super::super::features::Feature;

    /// The layout constants ARE Boom's defines -- pinned verbatim against
    /// `reference/boom/src/p_spec.h:88-189` so a mistyped hex literal
    /// cannot survive. Every mask/shift pair is exercised by the decode
    /// table and roundtrip tests; this pin is the one-to-one check.
    #[test]
    fn bit_layout_constants_match_boom_defines()
    {
        assert_eq!(GEN_FLOOR_BASE, 0x6000);
        assert_eq!(GEN_CEILING_BASE, 0x4000);
        assert_eq!(GEN_DOOR_BASE, 0x3C00);
        assert_eq!(GEN_LOCKED_BASE, 0x3800);
        assert_eq!(GEN_LIFT_BASE, 0x3400);
        assert_eq!(GEN_STAIRS_BASE, 0x3000);
        assert_eq!(GEN_CRUSHER_BASE, 0x2F80);

        assert_eq!(TRIGGER_TYPE, 0x0007);
        assert_eq!(TRIGGER_TYPE_SHIFT, 0);

        assert_eq!(FLOOR_CRUSH, 0x1000);
        assert_eq!(FLOOR_CRUSH_SHIFT, 12);
        assert_eq!(FLOOR_CHANGE, 0x0C00);
        assert_eq!(FLOOR_CHANGE_SHIFT, 10);
        assert_eq!(FLOOR_TARGET, 0x0380);
        assert_eq!(FLOOR_TARGET_SHIFT, 7);
        assert_eq!(FLOOR_DIRECTION, 0x0040);
        assert_eq!(FLOOR_DIRECTION_SHIFT, 6);
        assert_eq!(FLOOR_MODEL, 0x0020);
        assert_eq!(FLOOR_MODEL_SHIFT, 5);
        assert_eq!(FLOOR_SPEED, 0x0018);
        assert_eq!(FLOOR_SPEED_SHIFT, 3);

        assert_eq!(CEILING_CRUSH, 0x1000);
        assert_eq!(CEILING_CRUSH_SHIFT, 12);
        assert_eq!(CEILING_CHANGE, 0x0C00);
        assert_eq!(CEILING_CHANGE_SHIFT, 10);
        assert_eq!(CEILING_TARGET, 0x0380);
        assert_eq!(CEILING_TARGET_SHIFT, 7);
        assert_eq!(CEILING_DIRECTION, 0x0040);
        assert_eq!(CEILING_DIRECTION_SHIFT, 6);
        assert_eq!(CEILING_MODEL, 0x0020);
        assert_eq!(CEILING_MODEL_SHIFT, 5);
        assert_eq!(CEILING_SPEED, 0x0018);
        assert_eq!(CEILING_SPEED_SHIFT, 3);

        assert_eq!(LIFT_TARGET, 0x0300);
        assert_eq!(LIFT_TARGET_SHIFT, 8);
        assert_eq!(LIFT_DELAY, 0x00C0);
        assert_eq!(LIFT_DELAY_SHIFT, 6);
        assert_eq!(LIFT_MONSTER, 0x0020);
        assert_eq!(LIFT_MONSTER_SHIFT, 5);
        assert_eq!(LIFT_SPEED, 0x0018);
        assert_eq!(LIFT_SPEED_SHIFT, 3);

        assert_eq!(STAIR_IGNORE, 0x0200);
        assert_eq!(STAIR_IGNORE_SHIFT, 9);
        assert_eq!(STAIR_DIRECTION, 0x0100);
        assert_eq!(STAIR_DIRECTION_SHIFT, 8);
        assert_eq!(STAIR_STEP, 0x00C0);
        assert_eq!(STAIR_STEP_SHIFT, 6);
        assert_eq!(STAIR_MONSTER, 0x0020);
        assert_eq!(STAIR_MONSTER_SHIFT, 5);
        assert_eq!(STAIR_SPEED, 0x0018);
        assert_eq!(STAIR_SPEED_SHIFT, 3);

        assert_eq!(CRUSHER_SILENT, 0x0040);
        assert_eq!(CRUSHER_SILENT_SHIFT, 6);
        assert_eq!(CRUSHER_MONSTER, 0x0020);
        assert_eq!(CRUSHER_MONSTER_SHIFT, 5);
        assert_eq!(CRUSHER_SPEED, 0x0018);
        assert_eq!(CRUSHER_SPEED_SHIFT, 3);

        assert_eq!(DOOR_DELAY, 0x0300);
        assert_eq!(DOOR_DELAY_SHIFT, 8);
        assert_eq!(DOOR_MONSTER, 0x0080);
        assert_eq!(DOOR_MONSTER_SHIFT, 7);
        assert_eq!(DOOR_KIND, 0x0060);
        assert_eq!(DOOR_KIND_SHIFT, 5);
        assert_eq!(DOOR_SPEED, 0x0018);
        assert_eq!(DOOR_SPEED_SHIFT, 3);

        assert_eq!(LOCKED_NKEYS, 0x0200);
        assert_eq!(LOCKED_NKEYS_SHIFT, 9);
        assert_eq!(LOCKED_KEY, 0x01C0);
        assert_eq!(LOCKED_KEY_SHIFT, 6);
        assert_eq!(LOCKED_KIND, 0x0020);
        assert_eq!(LOCKED_KIND_SHIFT, 5);
        assert_eq!(LOCKED_SPEED, 0x0018);
        assert_eq!(LOCKED_SPEED_SHIFT, 3);
    }

    /// The decode table: hand-computed vectors per kind -- the range's
    /// bottom edge (base + all field bits clear), the top edge (all field
    /// bits set), and per-field single-bit slices, each checked field by
    /// field. Values verified against the C shifts by hand
    /// (`p_spec.h:101-189`, `p_genlin.c:67-77`).
    #[test]
    fn decode_table_edge_and_slice_vectors()
    {
        // Floor 0x6000: the all-zero field vector. 0x7FFF: every field
        // maxed (trigger 7, speed 3, model 1, dir 1, target 7, change 3,
        // crush 1).
        let floor_min = decode(0x6000).expect("0x6000 is the floor base");
        assert_eq!(floor_min.trigger, Trigger::WalkOnce);
        assert_eq!(
            floor_min.kind,
            GenKind::Floor(FloorSpec
            {
                crush: false,
                change: FloorChange::None,
                model: Model::Trigger,
                target: FloorTarget::ToHighestNeighborFloor,
                direction: Direction::Down,
                speed: Speed::Slow,
            })
        );
        let floor_max = decode(0x7FFF).expect("0x7FFF is the floor top");
        assert_eq!(floor_max.trigger, Trigger::PushMany);
        assert_eq!(
            floor_max.kind,
            GenKind::Floor(FloorSpec
            {
                crush: true,
                change: FloorChange::TextureAndType,
                model: Model::Numeric,
                target: FloorTarget::By32,
                direction: Direction::Up,
                speed: Speed::Turbo,
            })
        );

        // Floor single-field slices: each field walked through every
        // value with all other bits clear (the direction/model/target
        // slices requested by the brief).
        for (raw, target) in
            [
                (0u16, FloorTarget::ToHighestNeighborFloor),
                (1, FloorTarget::ToLowestNeighborFloor),
                (2, FloorTarget::ToNextNeighborFloor),
                (3, FloorTarget::ToLowestNeighborCeiling),
                (4, FloorTarget::ToCeiling),
                (5, FloorTarget::ByShortestLowerTexture),
                (6, FloorTarget::By24),
                (7, FloorTarget::By32),
            ]
        {
            let line = decode((0x6000 | (raw << 7)) as i16).expect("floor target slice");
            let GenKind::Floor(f) = line.kind else { panic!("floor slice decoded {:?}", line.kind) };
            assert_eq!(f.target, target, "floor target slice {raw}");
        }
        for (raw, speed) in
            [(0u16, Speed::Slow), (1, Speed::Normal), (2, Speed::Fast), (3, Speed::Turbo)]
        {
            let line = decode((0x6000 | (raw << 3)) as i16).expect("floor speed slice");
            let GenKind::Floor(f) = line.kind else { panic!("floor slice decoded {:?}", line.kind) };
            assert_eq!(f.speed, speed, "floor speed slice {raw}");
        }
        let line = decode(0x6000 | 0x0040).expect("floor direction slice");
        let GenKind::Floor(f) = line.kind else { panic!("floor slice decoded {:?}", line.kind) };
        assert_eq!(f.direction, Direction::Up);
        let line = decode(0x6000 | 0x0020).expect("floor model slice");
        let GenKind::Floor(f) = line.kind else { panic!("floor slice decoded {:?}", line.kind) };
        assert_eq!(f.model, Model::Numeric);
        let line = decode(0x6000 | 0x1000).expect("floor crush slice");
        let GenKind::Floor(f) = line.kind else { panic!("floor slice decoded {:?}", line.kind) };
        assert!(f.crush);

        // Ceiling 0x4000 / 0x5FFF: same layout, its own target enum.
        let ceiling_min = decode(0x4000).expect("0x4000 is the ceiling base");
        assert_eq!(ceiling_min.trigger, Trigger::WalkOnce);
        assert_eq!(
            ceiling_min.kind,
            GenKind::Ceiling(CeilingSpec
            {
                crush: false,
                change: CeilingChange::None,
                model: Model::Trigger,
                target: CeilingTarget::ToHighestNeighborCeiling,
                direction: Direction::Down,
                speed: Speed::Slow,
            })
        );
        let ceiling_max = decode(0x5FFF).expect("0x5FFF is the ceiling top");
        assert_eq!(ceiling_max.trigger, Trigger::PushMany);
        assert_eq!(
            ceiling_max.kind,
            GenKind::Ceiling(CeilingSpec
            {
                crush: true,
                change: CeilingChange::TextureAndType,
                model: Model::Numeric,
                target: CeilingTarget::By32,
                direction: Direction::Up,
                speed: Speed::Turbo,
            })
        );

        // Door 0x3C00 / 0x3FFF.
        let door_min = decode(0x3C00).expect("0x3C00 is the door base");
        assert_eq!(door_min.trigger, Trigger::WalkOnce);
        assert_eq!(
            door_min.kind,
            GenKind::Door(DoorSpec
            {
                monster: false,
                kind: DoorKind::OpenThenClose,
                delay: DoorDelay::Sec1,
                speed: Speed::Slow,
            })
        );
        let door_max = decode(0x3FFF).expect("0x3FFF is the door top");
        assert_eq!(door_max.trigger, Trigger::PushMany);
        assert_eq!(
            door_max.kind,
            GenKind::Door(DoorSpec
            {
                monster: true,
                kind: DoorKind::CloseStay,
                delay: DoorDelay::Sec30,
                speed: Speed::Turbo,
            })
        );

        // Locked 0x3800 / 0x3BFF.
        let locked_min = decode(0x3800).expect("0x3800 is the locked base");
        assert_eq!(locked_min.trigger, Trigger::WalkOnce);
        assert_eq!(
            locked_min.kind,
            GenKind::LockedDoor(LockedDoorSpec
            {
                keys_distinguished: false,
                open_stay: false,
                key: KeyKind::Any,
                speed: Speed::Slow,
            })
        );
        let locked_max = decode(0x3BFF).expect("0x3BFF is the locked top");
        assert_eq!(locked_max.trigger, Trigger::PushMany);
        assert_eq!(
            locked_max.kind,
            GenKind::LockedDoor(LockedDoorSpec
            {
                keys_distinguished: true,
                open_stay: true,
                key: KeyKind::All,
                speed: Speed::Turbo,
            })
        );

        // Lift 0x3400 / 0x37FF.
        let lift_min = decode(0x3400).expect("0x3400 is the lift base");
        assert_eq!(lift_min.trigger, Trigger::WalkOnce);
        assert_eq!(
            lift_min.kind,
            GenKind::Lift(LiftSpec
            {
                monster: false,
                target: LiftTarget::ToLowestNeighborFloor,
                delay: LiftDelay::Sec1,
                speed: Speed::Slow,
            })
        );
        let lift_max = decode(0x37FF).expect("0x37FF is the lift top");
        assert_eq!(lift_max.trigger, Trigger::PushMany);
        assert_eq!(
            lift_max.kind,
            GenKind::Lift(LiftSpec
            {
                monster: true,
                target: LiftTarget::PerpetualLowToHigh,
                delay: LiftDelay::Sec10,
                speed: Speed::Turbo,
            })
        );

        // Stairs 0x3000 / 0x33FF.
        let stairs_min = decode(0x3000).expect("0x3000 is the stairs base");
        assert_eq!(stairs_min.trigger, Trigger::WalkOnce);
        assert_eq!(
            stairs_min.kind,
            GenKind::Stairs(StairsSpec
            {
                monster: false,
                ignore_textures: false,
                direction: Direction::Down,
                step: StairStep::Steps4,
                speed: Speed::Slow,
            })
        );
        let stairs_max = decode(0x33FF).expect("0x33FF is the stairs top");
        assert_eq!(stairs_max.trigger, Trigger::PushMany);
        assert_eq!(
            stairs_max.kind,
            GenKind::Stairs(StairsSpec
            {
                monster: true,
                ignore_textures: true,
                direction: Direction::Up,
                step: StairStep::Steps24,
                speed: Speed::Turbo,
            })
        );

        // Crusher 0x2F80 / 0x2FFF -- the narrowest range (7 field bits).
        let crusher_min = decode(0x2F80).expect("0x2F80 is the crusher base");
        assert_eq!(crusher_min.trigger, Trigger::WalkOnce);
        assert_eq!(
            crusher_min.kind,
            GenKind::Crusher(CrusherSpec { monster: false, silent: false, speed: Speed::Slow })
        );
        let crusher_max = decode(0x2FFF).expect("0x2FFF is the crusher top");
        assert_eq!(crusher_max.trigger, Trigger::PushMany);
        assert_eq!(
            crusher_max.kind,
            GenKind::Crusher(CrusherSpec { monster: true, silent: true, speed: Speed::Turbo })
        );
    }

    /// Every legal special in the canonical generalized range
    /// `0x2F80..=0x7FFF` roundtrips exactly: `encode(decode(x)) == x`.
    /// Each kind's fields plus its fixed prefix cover all 16 bits, so
    /// this is simultaneously the full kind x direction x model x range
    /// x speed cross product (8192 floors + 8192 ceilings + 4x1024 +
    /// 128 = 20608 specials, boomref §13's stated total).
    #[test]
    fn roundtrip_is_identity_across_the_canonical_range()
    {
        for raw in 0x2F80u16..=0x7FFF
        {
            let special = raw as i16;
            let line = decode(special).unwrap_or_else(|| panic!("{special:#06x} must decode"));
            assert_eq!(encode(&line), special, "roundtrip failed for {special:#06x}");
        }
    }

    /// The stability property over the WHOLE i16 domain (including the
    /// negative artifact region and the non-generalized region):
    /// `decode(encode(decode(x))) == decode(x)` -- encode lands every
    /// decodable input on its canonical representative.
    #[test]
    fn decode_encode_decode_is_stable_across_the_full_domain()
    {
        for raw in 0u16..=0xFFFF
        {
            let special = raw as i16;
            if let Some(line) = decode(special)
            {
                assert_eq!(
                    decode(encode(&line)),
                    Some(line),
                    "stability failed for {special:#06x}"
                );
            }
        }
    }

    /// Boom's ladder artifact: bit-15-set specials sign-extend into the
    /// floor range ((unsigned)special >= GenFloorBase,
    /// `boom p_spec.c:1122`) and decode with the floor fields read from
    /// the low bits (`boom p_genlin.c:67-77` masks them out of the
    /// base-subtracted value). `0xFFFF` = the C's `(unsigned)-1`: floor,
    /// every low field set; the encode lands on the canonical `0x7FFF`.
    #[test]
    fn negative_specials_classify_as_floors_per_the_unsigned_ladder()
    {
        let minus_one = decode(-1).expect("the ladder claims (unsigned)-1 as a floor");
        assert_eq!(minus_one.trigger, Trigger::PushMany);
        assert_eq!(
            minus_one.kind,
            GenKind::Floor(FloorSpec
            {
                crush: true,
                change: FloorChange::TextureAndType,
                model: Model::Numeric,
                target: FloorTarget::By32,
                direction: Direction::Up,
                speed: Speed::Turbo,
            })
        );
        assert_eq!(encode(&minus_one), 0x7FFF, "the canonical floor form");

        // A quieter artifact vector: 0x8000 (the C's SHRT_MIN, `i16::MIN`)
        // reads as a floor with all fields clear but the trigger -- base
        // bits alone do not reach the field masks.
        let minus_k = decode(i16::MIN).expect("0x8000 also classifies as floor");
        assert_eq!(minus_k.trigger, Trigger::WalkOnce);
        assert_eq!(
            minus_k.kind,
            GenKind::Floor(FloorSpec
            {
                crush: false,
                change: FloorChange::None,
                model: Model::Trigger,
                target: FloorTarget::ToHighestNeighborFloor,
                direction: Direction::Down,
                speed: Speed::Slow,
            })
        );
        assert_eq!(encode(&minus_k), 0x6000);

        // The legality predicate agrees with the ladder on the artifact.
        assert!(is_generalized(-1));
        assert!(is_generalized(-0x8000));
    }

    /// Non-generalized specials decode to `None`: everything below
    /// `GenCrusherBase` is regular/extended territory (the dispatch
    /// falls through to the classic switch, `boom p_spec.c:1200+`) --
    /// sampled across the regular range, the extended range
    /// (`boomref` §0: "less than 8192"), and the gap between 8192 and
    /// the crusher base.
    #[test]
    fn non_generalized_specials_are_rejected()
    {
        let rejected =
            [0x0000i16, 0x0001, 0x0007, 0x0064, 0x00FF, 0x00E9, 0x0190, 0x0AFF, 0x1FFF, 0x2000, 0x2F7F];
        for special in rejected
        {
            assert!(decode(special).is_none(), "{special:#06x} must not decode");
            assert!(!is_generalized(special), "{special:#06x} is not generalized");
        }
        // The classic specials the vanilla dispatch owns: open-door 1,
        // lift 10, locked 28, blaze door 117, crusher 6, silent crusher
        // 141, floor-to-nearest 24, scroll 223's cousin 250 -- and the
        // extended transfer family (264 transfer heights).
        let classic = [1i16, 6, 10, 24, 28, 117, 141, 250, 264];
        for special in classic
        {
            assert!(decode(special).is_none(), "classic {special} must not decode");
        }
    }

    /// The transfer-special bits' dual role (the model bit doubles as
    /// monster-enable when no change is selected,
    /// `boom p_spec.c:1124-1126`): the floor/ceiling predicates agree
    /// with the raw-bit predicate `!(change) && model` for every
    /// (change, model) pair, and the explicit monster bits decode
    /// straight for lift/stairs/crusher/door.
    #[test]
    fn monster_gates_follow_the_reference_predicates()
    {
        for change in 0u16..4
        {
            for model in 0u16..2
            {
                let floor_special = 0x6000 | (change << 10) | (model << 5);
                let line = decode(floor_special as i16).expect("floor gate vector");
                let GenKind::Floor(f) = line.kind else { panic!("decoded {:?}", line.kind) };
                let allowed = f.monsters_may_activate();
                assert_eq!(
                    allowed,
                    change == 0 && model == 1,
                    "floor gate at change={change} model={model}"
                );

                let ceiling_special = 0x4000 | (change << 10) | (model << 5);
                let line = decode(ceiling_special as i16).expect("ceiling gate vector");
                let GenKind::Ceiling(c) = line.kind else { panic!("decoded {:?}", line.kind) };
                assert_eq!(
                    c.monsters_may_activate(),
                    change == 0 && model == 1,
                    "ceiling gate at change={change} model={model}"
                );
            }
        }

        // The explicit monster bits: bit 5 for lift/stairs/crusher
        // (the crusher checked through StairMonster's name at the gun
        // dispatcher, same bit -- `boom p_spec.c:2053`), bit 7 for doors.
        let line = decode((0x3400 | LIFT_MONSTER) as i16).expect("lift monster slice");
        let GenKind::Lift(l) = line.kind else { panic!("decoded {:?}", line.kind) };
        assert!(l.monster);
        let line = decode((0x3000 | STAIR_MONSTER) as i16).expect("stair monster slice");
        let GenKind::Stairs(s) = line.kind else { panic!("decoded {:?}", line.kind) };
        assert!(s.monster);
        let line = decode((0x2F80 | CRUSHER_MONSTER) as i16).expect("crusher monster slice");
        let GenKind::Crusher(c) = line.kind else { panic!("decoded {:?}", line.kind) };
        assert!(c.monster);
        let line = decode((0x3C00 | DOOR_MONSTER) as i16).expect("door monster slice");
        let GenKind::Door(d) = line.kind else { panic!("decoded {:?}", line.kind) };
        assert!(d.monster);
    }

    /// The encode side of the table: descriptors built by hand encode to
    /// the expected canonical specials (the inverse of the decode
    /// vectors above, plus a mixed-field door and a perpetual lift).
    #[test]
    fn encode_table_matches_the_canonical_specials()
    {
        assert_eq!(
            encode(&GenLine
            {
                trigger: Trigger::GunMany,
                kind: GenKind::Floor(FloorSpec
                {
                    crush: true,
                    change: FloorChange::TextureOnly,
                    model: Model::Trigger,
                    target: FloorTarget::ToNextNeighborFloor,
                    direction: Direction::Up,
                    speed: Speed::Fast,
                })
            }),
            // ! Model::Trigger contributes 0 (the `(0 << 5)` form trips the no-effect lint).
            0x6000 | 0x1000 | (2 << 10) | (2 << 7) | (1 << 6) | (2 << 3) | 5
        );
        assert_eq!(
            encode(&GenLine
            {
                trigger: Trigger::SwitchOnce,
                kind: GenKind::Lift(LiftSpec
                {
                    monster: true,
                    target: LiftTarget::PerpetualLowToHigh,
                    delay: LiftDelay::Sec5,
                    speed: Speed::Normal,
                })
            }),
            (0x3400 | LIFT_MONSTER | (3 << 8) | (2 << 6) | (1 << 3) | 2) as i16
        );
        assert_eq!(
            encode(&GenLine
            {
                trigger: Trigger::PushOnce,
                kind: GenKind::Door(DoorSpec
                {
                    monster: false,
                    kind: DoorKind::CloseThenOpen,
                    delay: DoorDelay::Sec4,
                    speed: Speed::Fast,
                })
            }),
            0x3C00 | (2 << 5) | (1 << 8) | (2 << 3) | 6
        );
    }

    /// The reserved capability's profile row: dead at Vanilla, live at
    /// Boom/Mbf (the F2-M3 profile rows; the queries.rs matrix still
    /// carries the "no query yet" note -- the capability query lands
    /// with the 1b dispatch arms that consume it). The decode itself is
    /// deliberately ungated pure code (module doc); this pin keeps the
    /// tier story visible in one place.
    #[test]
    fn generalized_specials_capability_follows_the_profile()
    {
        use super::super::complevel::{live_complevel, set_live_complevel, Complevel};
        use super::super::profiles::profile;
        use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;

        let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        set_live_complevel(Complevel::Vanilla);
        assert!(!profile(Complevel::Vanilla).contains(&Feature::GeneralizedSpecials));

        set_live_complevel(Complevel::Boom);
        assert!(profile(Complevel::Boom).contains(&Feature::GeneralizedSpecials));

        set_live_complevel(Complevel::Mbf);
        assert!(profile(Complevel::Mbf).contains(&Feature::GeneralizedSpecials));

        set_live_complevel(Complevel::Vanilla);
        assert!(matches!(live_complevel(), Complevel::Vanilla));
    }
}
