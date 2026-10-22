//! The F3-B item 1b conformance suite: the three dispatch ladders driven
//! over synthetic maps -- per-kind dispatch (the mover + the reference
//! parameters), the tag / monster / ML_SECRET / trigger-class gates, the
//! gun-lift no-tag exemption, the walk-ladder-has-no-crusher fact, the
//! retriggerable-stairs raw-special direction flip, and the
//! no-capability fall-through (the pre-1b behavior at Vanilla).

#![allow(non_snake_case)]

use std::ffi::c_int;
use std::ffi::c_void;

use crate::doom::c_ffi::{self, LinedefFlag, mobj_t};
use crate::doom::compat::complevel::{set_live_complevel, Complevel};
use crate::doom::compat::demo::{clear_boom_demo_state, latch_boom_demo_state};
use crate::doom::compat::genlin::{
    self, CeilingChange, CeilingSpec, CeilingTarget, CrusherSpec, Direction, DoorDelay, DoorKind,
    DoorSpec, FloorChange, FloorSpec, FloorTarget, GenKind, KeyKind, LiftDelay, LiftSpec,
    LiftTarget, LockedDoorSpec, Model, Speed, StairStep, Trigger, STAIR_DIRECTION,
};
use crate::doom::d_player::{consoleplayer, players, PlayerT};
use crate::doom::m_fixed::FRACUNIT;
use crate::doom::p_ceilng::{ceiling_t, genCeiling, genCrusher};
use crate::doom::p_doors::{vld_genRaise, vldoor_t};
use crate::doom::p_floor::{floor_genBuildStair, floor_genFloor, floormove_t, FLOORSPEED};
use crate::doom::p_plats::{genLift, plat_t, PLATSPEED};
use crate::doom::p_setup::{lines, numlines, numsides, numsectors, sectors, sides};
use crate::doom::p_spec::crossline::{cross_special_line, shoot_special_line};
use crate::doom::p_switch::use_lines::P_UseSpecialLine;
use crate::doom::p_tick::P_InitThinkers;
use crate::doom::s_sound::S_Init;
use crate::doom::violations::ENGINE_STATICS_TEST_LOCK;
use crate::doom::z_zone::Z_Init;

/// One-time engine boot for the dispatch drives: the Zone (the spawners
/// `Z_Malloc` their thinkers), the thinker list, and the sound pool (the
/// gen door/lift spawners play their reference sounds;
/// `I_PrecacheSounds` is a stub without a backend and the mixer stays
/// silent). `pub(crate)` for cross-module test reuse (the p_doors C3-T7c
/// reversal drives ride the same boot).
pub(crate) fn boot_engine_once()
{
    static BOOT: std::sync::Once = std::sync::Once::new();
    BOOT.call_once(|| unsafe
    {
        Z_Init();
        P_InitThinkers();
        S_Init(15, 15);
        // The sound path's distance listener: a leaked zeroed mobj.
        let mo: &'static mut mobj_t = Box::leak(Box::new(std::mem::zeroed()));
        players[0].mo = mo as *mut c_ffi::mobj_t as *mut crate::doom::d_player::mobj_t;
        consoleplayer = 0;
    });
}

/// The F2-M3 latch discipline: at Boom with the fixes byte 0 (the
/// gate-B finders answer the Boom sentinels), matching a Boom-format
/// demo session.
fn latch_boom()
{
    set_live_complevel(Complevel::Boom);
    latch_boom_demo_state(false, Default::default());
}

fn to_vanilla()
{
    set_live_complevel(Complevel::Vanilla);
    clear_boom_demo_state();
}

/// Pack a canonical generalized special through the 1a codec.
fn pack(trigger: Trigger, kind: GenKind) -> i16
{
    genlin::encode(&genlin::GenLine { trigger, kind })
}

fn floor_by24_up(trigger: Trigger, change: FloorChange, model: Model) -> i16
{
    pack(
        trigger,
        GenKind::Floor(FloorSpec
        {
            crush: false,
            change,
            model,
            target: FloorTarget::By24,
            direction: Direction::Up,
            speed: Speed::Normal,
        })
    )
}

/// Synthetic map: sector 0 tagged `tag` (the trigger target), sector 1
/// chained behind it for the stair walk. The trigger line is
/// `lines[0]`; `lines[1]` is two-sided front=s0/back=s1. Fresh
/// `specialdata` per instance; the p_setup globals install on build and
/// restore on drop. `pub(crate)` for cross-module test reuse (the p_doors
/// C3-T7c reversal drives wire their own thinkers into the map).
pub(crate) struct GenFixture
{
    sec_storage: Vec<c_ffi::sector_t>,
    line_storage: Vec<c_ffi::line_t>,
    side_storage: Vec<c_ffi::side_t>,
    line_ptrs: Vec<*mut c_void>,
    before: (
        *mut c_ffi::sector_t,
        c_int,
        *mut c_ffi::line_t,
        c_int,
        *mut c_ffi::side_t,
        c_int,
    ),
}

impl GenFixture
{
    /// Installs the synthetic map under the caller's engine-statics lock.
    pub(crate) unsafe fn new(tag: i16) -> Self
    {
        // Every synthetic map is a fresh level: the stair-chain lock
        // side-car rewinds with it (the P_SpawnSpecials reset site), and
        // the sound path gets a fresh leaked listener mobj (the
        // spawners' reference sounds measure against `players[0].mo`).
        crate::doom::p_floor::stairlock::reset();
        let listener: &'static mut mobj_t = Box::leak(Box::new(std::mem::zeroed()));
        players[0].mo = listener as *mut c_ffi::mobj_t as *mut crate::doom::d_player::mobj_t;
        let mut sec_storage: Vec<c_ffi::sector_t> = (0..2).map(|_| std::mem::zeroed()).collect();
        let mut line_storage: Vec<c_ffi::line_t> = (0..2).map(|_| std::mem::zeroed()).collect();
        // The switch-texture path reads sides[line->sidenum[0]] (the
        // sidenums stay 0/1); two zeroed sidedefs stand in for them.
        let mut side_storage: Vec<c_ffi::side_t> = (0..2).map(|_| std::mem::zeroed()).collect();
        let mut line_ptrs: Vec<*mut c_void> = Vec::with_capacity(2);

        let s0 = &mut sec_storage[0] as *mut c_ffi::sector_t;
        let s1 = &mut sec_storage[1] as *mut c_ffi::sector_t;
        (*s0).tag = tag;
        (*s0).floorheight = 64 * FRACUNIT;
        (*s0).ceilingheight = 128 * FRACUNIT;
        (*s1).floorheight = 64 * FRACUNIT;
        (*s1).ceilingheight = 128 * FRACUNIT;

        // Trigger line: special/tag set per test by `trigger_line`.
        let trigger = &mut line_storage[0] as *mut c_ffi::line_t;
        (*trigger).tag = tag;
        (*trigger).frontsector = s0 as *mut _;
        (*trigger).backsector = s1 as *mut _;
        line_ptrs.push(trigger as *mut c_void);

        // The two-sided chain line (front = s0 so the stair walk crosses
        // to s1).
        let chain = &mut line_storage[1] as *mut c_ffi::line_t;
        (*chain).flags = LinedefFlag::TWOSIDED as i16;
        (*chain).frontsector = s0 as *mut _;
        (*chain).backsector = s1 as *mut _;
        line_ptrs.push(chain as *mut c_void);

        (*s0).linecount = 2;
        (*s0).lines = line_ptrs.as_mut_ptr().cast();
        (*s1).linecount = 1;
        (*s1).lines = line_ptrs.as_mut_ptr().add(1).cast();

        let before = (
            std::ptr::addr_of!(sectors).read(),
            std::ptr::addr_of!(numsectors).read(),
            std::ptr::addr_of!(lines).read(),
            std::ptr::addr_of!(numlines).read(),
            std::ptr::addr_of!(sides).read(),
            std::ptr::addr_of!(numsides).read(),
        );
        sectors = sec_storage.as_mut_ptr();
        numsectors = sec_storage.len() as c_int;
        lines = line_storage.as_mut_ptr();
        numlines = line_storage.len() as c_int;
        sides = side_storage.as_mut_ptr();
        numsides = side_storage.len() as c_int;

        GenFixture { sec_storage, line_storage, side_storage, line_ptrs, before }
    }

    unsafe fn restore(
        before: (
            *mut c_ffi::sector_t,
            c_int,
            *mut c_ffi::line_t,
            c_int,
            *mut c_ffi::side_t,
            c_int,
        )
    )
    {
        sectors = before.0;
        numsectors = before.1;
        lines = before.2;
        numlines = before.3;
        sides = before.4;
        numsides = before.5;
    }

    pub(crate) unsafe fn trigger_line(&mut self, special: i16, tag: i16) -> *mut crate::doom::p_lights::line_t
    {
        self.line_storage[0].special = special;
        self.line_storage[0].tag = tag;
        self.line_ptrs[0] as *mut crate::doom::p_lights::line_t
    }

    /// The backing `sector_t` of fixture sector `i` (cross-module test
    /// reuse: the p_doors C3-T7c reversal drives write `specialdata` and
    /// read the mover fields directly).
    pub(crate) unsafe fn sector(&mut self, i: usize) -> *mut c_ffi::sector_t
        { self.sec_storage.as_mut_ptr().add(i) }

    /// The backing `side_t` of fixture sidedef `i` (the p_doors drives
    /// point `sides[sidenum]` at the fixture sector).
    pub(crate) unsafe fn side(&mut self, i: usize) -> *mut c_ffi::side_t
        { self.side_storage.as_mut_ptr().add(i) }

    unsafe fn busy(&self, i: usize) -> *mut c_void { self.sec_storage[i].specialdata }

    unsafe fn raw_special(&self) -> i16 { self.line_storage[0].special }
}

impl Drop for GenFixture
{
    fn drop(&mut self)
    {
        unsafe
        {
            Self::restore(self.before);
            // The engine-wide tables the drives touched rewind with the
            // synthetic level (the P_SpawnSpecials reset shape): the
            // active-mover tables, the sound listener, and the stair
            // chain. The Z_Malloc'd thinkers themselves stay in the
            // global list unreferenced -- the same leak shape the
            // graduated mover tests carry.
            for i in 0..c_ffi::MAXPLATS as usize
            {
                crate::doom::p_plats::activeplats[i] = std::ptr::null_mut();
            }
            for i in 0..c_ffi::MAXCEILINGS as usize
            {
                crate::doom::p_ceilng::activeceilings[i] = std::ptr::null_mut();
            }
            players[0].mo = std::ptr::null_mut();
            crate::doom::p_floor::stairlock::reset();
        }
    }
}

/// A player mobj (the ladders' `thing->player` probe). `pub(crate)` for
/// cross-module test reuse.
pub(crate) fn player_thing() -> &'static mut mobj_t
{
    let mo: &'static mut mobj_t = Box::leak(Box::new(unsafe { std::mem::zeroed() }));
    let p: &'static mut PlayerT = Box::leak(Box::new(unsafe { std::mem::zeroed() }));
    mo.player = p as *mut PlayerT as *mut c_void;
    p.mo = mo as *mut c_ffi::mobj_t as *mut crate::doom::d_player::mobj_t;
    mo
}

/// A monster mobj (null player). `pub(crate)` for cross-module test reuse.
pub(crate) fn monster_thing() -> &'static mut mobj_t
{
    let mo: &'static mut mobj_t = Box::leak(Box::new(unsafe { std::mem::zeroed() }));
    mo.player = std::ptr::null_mut();
    mo
}

/// The walk ladder drives every kind to its mover with the reference's
/// parameters, clears the once-trigger on success, and -- below mbf21 --
/// leaves a walk-triggered crusher untouched (the Boom walk ladder has
/// no crusher arm, boom p_spec.c:1122-1183).
#[test]
fn walk_ladder_dispatches_each_kind()
{
    let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    boot_engine_once();
    latch_boom();

    unsafe
    {
        // FLOOR: by-24 up at normal speed -> floormove_t; W1 clears.
        let mut fx = GenFixture::new(7);
        let _line = fx.trigger_line(floor_by24_up(Trigger::WalkOnce, FloorChange::None, Model::Trigger), 7);
        cross_special_line(0, 0, player_thing());
        let f = fx.busy(0) as *mut floormove_t;
        assert!(!f.is_null(), "the generalized floor starts");
        assert_eq!((*f).r#type, floor_genFloor);
        assert_eq!((*f).floordestheight, 64 * FRACUNIT + 24 * FRACUNIT);
        assert_eq!((*f).direction, 1);
        assert_eq!((*f).speed, FLOORSPEED * 2);
        assert_eq!(fx.raw_special(), 0, "W1 clears on success");
        drop(fx);

        // CEILING: by-24 down -> ceiling_t genCeiling.
        let mut fx = GenFixture::new(7);
        let special = pack(
            Trigger::WalkOnce,
            GenKind::Ceiling(CeilingSpec
            {
                crush: false,
                change: CeilingChange::None,
                model: Model::Trigger,
                target: CeilingTarget::By24,
                direction: Direction::Down,
                speed: Speed::Normal,
            })
        );
        let _line = fx.trigger_line(special, 7);
        cross_special_line(0, 0, player_thing());
        let c = fx.busy(0) as *mut ceiling_t;
        assert!(!c.is_null(), "the generalized ceiling starts");
        assert_eq!((*c).r#type, genCeiling);
        assert_eq!((*c).direction, -1);
        assert_eq!((*c).bottomheight, 128 * FRACUNIT - 24 * FRACUNIT);
        drop(fx);

        // DOOR: open-wait-close (genRaise), the Sec4 wait.
        let mut fx = GenFixture::new(7);
        let special = pack(
            Trigger::WalkOnce,
            GenKind::Door(DoorSpec
            {
                monster: false,
                kind: DoorKind::OpenThenClose,
                delay: DoorDelay::Sec4,
                speed: Speed::Slow,
            })
        );
        let _line = fx.trigger_line(special, 7);
        cross_special_line(0, 0, player_thing());
        let d = fx.busy(0) as *mut vldoor_t;
        assert!(!d.is_null(), "the generalized door starts");
        assert_eq!((*d).r#type, vld_genRaise);
        assert_eq!((*d).topwait, 150, "VDOORWAIT (boom p_genlin.c:1073)");
        assert_eq!((*d).direction, 1);
        drop(fx);

        // LIFT: down to the lowest neighbor floor, the Sec3 delay.
        let mut fx = GenFixture::new(7);
        let special = pack(
            Trigger::WalkOnce,
            GenKind::Lift(LiftSpec
            {
                monster: false,
                target: LiftTarget::ToLowestNeighborFloor,
                delay: LiftDelay::Sec3,
                speed: Speed::Slow,
            })
        );
        let _line = fx.trigger_line(special, 7);
        cross_special_line(0, 0, player_thing());
        let p = fx.busy(0) as *mut plat_t;
        assert!(!p.is_null(), "the generalized lift starts");
        assert_eq!((*p).r#type, genLift);
        assert_eq!((*p).wait, 105, "PLATWAIT*35 (boom p_genlin.c:587)");
        assert_eq!((*p).speed, PLATSPEED * 2);
        assert_eq!((*p).high, 64 * FRACUNIT);
        drop(fx);

        // STAIRS: the chain covers s0 and s1; the W1 clear lands after
        // the raw-special direction flip (which dies with the clear).
        let mut fx = GenFixture::new(7);
        let special = pack(
            Trigger::WalkOnce,
            GenKind::Stairs(genlin::StairsSpec
            {
                monster: false,
                ignore_textures: true,
                direction: Direction::Up,
                step: StairStep::Steps8,
                speed: Speed::Slow,
            })
        );
        let _line = fx.trigger_line(special, 7);
        cross_special_line(0, 0, player_thing());
        let f0 = fx.busy(0) as *mut floormove_t;
        let f1 = fx.busy(1) as *mut floormove_t;
        assert!(!f0.is_null() && !f1.is_null(), "the stair chain builds s0+s1");
        assert_eq!((*f0).r#type, floor_genBuildStair);
        assert_eq!((*f0).floordestheight, 64 * FRACUNIT + 8 * FRACUNIT);
        assert_eq!((*f1).floordestheight, 64 * FRACUNIT + 16 * FRACUNIT);
        assert_eq!(fx.raw_special(), 0, "W1 stairs clear");
        drop(fx);

        // WALK CRUSHER (Boom, the frozen tier behavior): the walk ladder
        // has no crusher arm at this tier -- the special falls through
        // to the classic dispatch and survives untouched with no
        // thinker.
        let mut fx = GenFixture::new(7);
        let special = pack(
            Trigger::WalkOnce,
            GenKind::Crusher(CrusherSpec { monster: false, silent: false, speed: Speed::Slow })
        );
        let _line = fx.trigger_line(special, 7);
        cross_special_line(0, 0, player_thing());
        assert!(fx.busy(0).is_null(), "walk crushers do not start");
        assert_eq!(fx.raw_special(), special, "the untouched special falls through");
    }

    to_vanilla();
}

/// The mbf21 walk-crusher arm (T8a audit row 8; dsda commit 76776f72,
/// `p_spec.c:1709-1719`, the arm gated `mbf21 &&` there): at the tier the
/// W1 crusher dispatches through the stairs-arm gates (StairMonster for
/// monsters, the tag-0 reject) and starts the `genCrusher` ceiling, W1
/// clearing on success. Below the tier the identical inputs stay on the
/// cited Boom bug -- no start, the special survives the fall-through.
#[test]
fn walk_crusher_fires_only_at_mbf21()
{
    let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    boot_engine_once();

    unsafe
    {
        let w1_crusher = |silent: bool| pack(
            Trigger::WalkOnce,
            GenKind::Crusher(CrusherSpec { monster: false, silent, speed: Speed::Slow })
        );

        // FROZEN HALF: the identical inputs at Vanilla, Boom and Mbf. No
        // thinker starts; the raw special survives (the classic dispatch
        // matched nothing).
        for tier in [Complevel::Vanilla, Complevel::Boom, Complevel::Mbf]
        {
            match tier
            {
                Complevel::Vanilla => to_vanilla(),
                Complevel::Boom => latch_boom(),
                _ =>
                {
                    set_live_complevel(Complevel::Mbf);
                    latch_boom_demo_state(false, Default::default());
                }
            }
            let mut fx = GenFixture::new(7);
            let special = w1_crusher(false);
            let _line = fx.trigger_line(special, 7);
            cross_special_line(0, 0, player_thing());
            assert!(fx.busy(0).is_null(), "{tier:?}: the Boom-bug walk ladder has no crusher arm");
            assert_eq!(fx.raw_special(), special, "{tier:?}: the special survives");
            drop(fx);
        }

        // MBF21: the arm dispatches; the W1 special clears on success.
        set_live_complevel(Complevel::Mbf21);
        clear_boom_demo_state();
        let mut fx = GenFixture::new(7);
        let special = w1_crusher(false);
        let _line = fx.trigger_line(special, 7);
        cross_special_line(0, 0, player_thing());
        let c = fx.busy(0) as *mut ceiling_t;
        assert!(!c.is_null(), "mbf21: the walk crusher starts");
        assert_eq!((*c).r#type, genCrusher, "mbf21: the gen-crusher ceiling");
        assert_eq!((*c).direction, -1, "mbf21: crushers start down");
        assert_eq!(fx.raw_special(), 0, "mbf21: W1 clears on success");
        drop(fx);

        // WR crusher: dispatches and stays armed.
        let mut fx = GenFixture::new(7);
        let special = pack(
            Trigger::WalkMany,
            GenKind::Crusher(CrusherSpec { monster: false, silent: false, speed: Speed::Slow })
        );
        let _line = fx.trigger_line(special, 7);
        cross_special_line(0, 0, player_thing());
        assert!(!fx.busy(0).is_null(), "mbf21: the retriggerable crusher starts");
        assert_eq!(fx.raw_special(), special, "mbf21: WR stays armed");
        drop(fx);

        // MONSTER GATE (dsda :1714-1716): the StairMonster bit clear
        // refuses monsters -- the reference returned before any
        // dispatch, so nothing is consumed: no mover, the special stays
        // armed.
        let mut fx = GenFixture::new(7);
        let special = w1_crusher(false);
        let _line = fx.trigger_line(special, 7);
        cross_special_line(0, 0, monster_thing());
        assert!(fx.busy(0).is_null(), "mbf21: the monster-less crusher refuses monsters");
        assert_eq!(fx.raw_special(), special, "mbf21: the refused special stays armed");
        drop(fx);

        let mut fx = GenFixture::new(7);
        let special = pack(
            Trigger::WalkMany,
            GenKind::Crusher(CrusherSpec { monster: true, silent: false, speed: Speed::Slow })
        );
        let _line = fx.trigger_line(special, 7);
        cross_special_line(0, 0, monster_thing());
        assert!(!fx.busy(0).is_null(), "mbf21: the monster-enabled crusher opens to monsters");
        drop(fx);

        // TAG-0 REJECT (dsda :1717-1718): all walk generalized types
        // require tag.
        let mut fx = GenFixture::new(0);
        let special = w1_crusher(false);
        let _line = fx.trigger_line(special, 0);
        cross_special_line(0, 0, player_thing());
        assert!(fx.busy(0).is_null(), "mbf21: the tag-0 walk crusher is refused");
        assert_eq!(fx.raw_special(), special);
        drop(fx);
    }

    to_vanilla();
}

/// The walk ladder's gates: the all-tag rule, the floor/ceiling monster
/// predicate, the door monster + ML_SECRET pair, and the locked-door
/// player-only rule.
#[test]
fn walk_ladder_gates()
{
    let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    boot_engine_once();
    latch_boom();

    unsafe
    {
        // TAG: a tag-0 W1 floor is refused (all walk generalized types
        // require tag, boom p_spec.c:1127).
        let mut fx = GenFixture::new(0);
        let special = floor_by24_up(Trigger::WalkOnce, FloorChange::None, Model::Trigger);
        let _line = fx.trigger_line(special, 0);
        cross_special_line(0, 0, player_thing());
        assert!(fx.busy(0).is_null(), "tag-0 walk floor refused");
        assert_eq!(fx.raw_special(), special);
        drop(fx);

        // MONSTER FLOOR GATE: change bits set -> refused; change none +
        // numeric model -> allowed (boom p_spec.c:1124-1126).
        let mut fx = GenFixture::new(7);
        let special = floor_by24_up(Trigger::WalkMany, FloorChange::TextureOnly, Model::Numeric);
        let _line = fx.trigger_line(special, 7);
        cross_special_line(0, 0, monster_thing());
        assert!(fx.busy(0).is_null(), "monster refused on a change floor");
        drop(fx);

        let mut fx = GenFixture::new(7);
        let special = floor_by24_up(Trigger::WalkMany, FloorChange::None, Model::Numeric);
        let _line = fx.trigger_line(special, 7);
        cross_special_line(0, 0, monster_thing());
        assert!(!fx.busy(0).is_null(), "monster allowed on the allow-monster shape");
        drop(fx);

        // DOOR: monster bit clear -> refused; set + ML_SECRET -> refused;
        // set + plain -> allowed (boom p_spec.c:1144-1147).
        let door = |monster: bool| pack(
            Trigger::WalkMany,
            GenKind::Door(DoorSpec
            {
                monster,
                kind: DoorKind::OpenStay,
                delay: DoorDelay::Sec1,
                speed: Speed::Slow,
            })
        );
        let mut fx = GenFixture::new(7);
        let _line = fx.trigger_line(door(false), 7);
        cross_special_line(0, 0, monster_thing());
        assert!(fx.busy(0).is_null(), "monster-less door refuses monsters");
        drop(fx);

        let mut fx = GenFixture::new(7);
        let line = fx.trigger_line(door(true), 7);
        (*line).flags |= LinedefFlag::SECRET as i16;
        cross_special_line(0, 0, monster_thing());
        assert!(fx.busy(0).is_null(), "ML_SECRET bars monsters");
        drop(fx);

        let mut fx = GenFixture::new(7);
        let _line = fx.trigger_line(door(true), 7);
        cross_special_line(0, 0, monster_thing());
        assert!(!fx.busy(0).is_null(), "the monster-enabled door opens");
        drop(fx);

        // LOCKED: monsters never unlock (boom p_spec.c:1156).
        let mut fx = GenFixture::new(7);
        let special = pack(
            Trigger::WalkMany,
            GenKind::LockedDoor(LockedDoorSpec
            {
                keys_distinguished: false,
                open_stay: false,
                key: KeyKind::Any,
                speed: Speed::Slow,
            })
        );
        let _line = fx.trigger_line(special, 7);
        cross_special_line(0, 0, monster_thing());
        assert!(fx.busy(0).is_null(), "monsters cannot unlock");
        drop(fx);
    }

    to_vanilla();
}

/// The locked-door trigger-class restriction at the walk site: only
/// W1/WR reach the key check; a switch-bit locked door crossing is
/// refused unconsumed. The key check reports the reference message and
/// refuses the keyless player; `LockedKind` = 0 maps to `genRaise` (the
/// corrected 1a doc claim).
#[test]
fn walk_locked_door_class_and_key_rules()
{
    let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    boot_engine_once();
    latch_boom();

    unsafe
    {
        let locked = |trigger| pack(
            trigger,
            GenKind::LockedDoor(LockedDoorSpec
            {
                keys_distinguished: true,
                open_stay: false,
                key: KeyKind::RedCard,
                speed: Speed::Slow,
            })
        );

        // A SWITCH-bit locked door walked over: refused untouched.
        let mut fx = GenFixture::new(7);
        let special = locked(Trigger::SwitchOnce);
        let _line = fx.trigger_line(special, 7);
        cross_special_line(0, 0, player_thing());
        assert!(fx.busy(0).is_null(), "walk refuses non-walk locked doors");
        assert_eq!(fx.raw_special(), special);
        drop(fx);

        // A W1 locked door vs a keyless player: the key check refuses
        // with the red-KEY message (skulls distinguished ->
        // skulliscard = 1 -> s_PD_REDK, boom p_spec.c:817).
        let mut fx = GenFixture::new(7);
        let special = locked(Trigger::WalkOnce);
        let _line = fx.trigger_line(special, 7);
        let mo = player_thing();
        let p = mo.player as *mut PlayerT;
        cross_special_line(0, 0, mo);
        assert!(fx.busy(0).is_null(), "keyless player refused");
        assert_eq!(fx.raw_special(), special);
        let msg = std::ffi::CStr::from_ptr((*p).message).to_bytes();
        assert_eq!(msg, b"You need a red key to open this door");
        drop(fx);

        // Carrying the red card opens the door; Kind=0 -> genRaise.
        let mut fx = GenFixture::new(7);
        let _line = fx.trigger_line(locked(Trigger::WalkOnce), 7);
        let mo = player_thing();
        let p = mo.player as *mut PlayerT;
        (*p).cards[2] = 1; // it_redcard
        cross_special_line(0, 0, mo);
        let d = fx.busy(0) as *mut vldoor_t;
        assert!(!d.is_null(), "the red card unlocks");
        assert_eq!((*d).r#type, vld_genRaise, "Kind=0 maps to genRaise (open-wait-close)");
    }

    to_vanilla();
}

/// The gun ladder: the LIFT no-tag exemption (the one walk/gun kind that
/// fires on a tag-0 line, boom p_spec.c:2034-2040), the crusher arm,
/// and the locked-door gun-class restriction.
#[test]
fn shoot_ladder_rules()
{
    let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    boot_engine_once();
    latch_boom();

    unsafe
    {
        // G1 floor, tag 0: refused (gun floors require tag).
        let mut fx = GenFixture::new(0);
        let special = floor_by24_up(Trigger::GunOnce, FloorChange::None, Model::Trigger);
        let line = fx.trigger_line(special, 0);
        shoot_special_line(player_thing(), line as *mut c_ffi::line_t);
        assert!(fx.busy(0).is_null(), "tag-0 gun floor refused");
        drop(fx);

        // G1 LIFT, tag 0: the exemption fires it.
        let mut fx = GenFixture::new(0);
        let special = pack(
            Trigger::GunOnce,
            GenKind::Lift(LiftSpec
            {
                monster: false,
                target: LiftTarget::ToLowestNeighborFloor,
                delay: LiftDelay::Sec1,
                speed: Speed::Slow,
            })
        );
        let line = fx.trigger_line(special, 0);
        shoot_special_line(player_thing(), line as *mut c_ffi::line_t);
        let p = fx.busy(0) as *mut plat_t;
        assert!(!p.is_null(), "the gun-lift no-tag exemption");
        drop(fx);

        // GR crusher: the gun ladder HAS the crusher arm.
        let mut fx = GenFixture::new(7);
        let special = pack(
            Trigger::GunMany,
            GenKind::Crusher(CrusherSpec { monster: false, silent: false, speed: Speed::Normal })
        );
        let line = fx.trigger_line(special, 7);
        shoot_special_line(player_thing(), line as *mut c_ffi::line_t);
        let c = fx.busy(0) as *mut ceiling_t;
        assert!(!c.is_null(), "the generalized crusher starts");
        assert_eq!((*c).r#type, genCrusher);
        assert_eq!((*c).oldspeed, (*c).speed, "the crusher speed memory");
        assert_eq!((*c).direction, -1, "crushers start down");
        drop(fx);

        // A SWITCH-bit locked door shot: the gun ladder admits only the
        // gun classes (boom p_spec.c:2022-2028) and stays unconsumed.
        let mut fx = GenFixture::new(7);
        let special = pack(
            Trigger::SwitchOnce,
            GenKind::LockedDoor(LockedDoorSpec
            {
                keys_distinguished: false,
                open_stay: true,
                key: KeyKind::Any,
                speed: Speed::Slow,
            })
        );
        let line = fx.trigger_line(special, 7);
        shoot_special_line(player_thing(), line as *mut c_ffi::line_t);
        assert!(fx.busy(0).is_null(), "non-gun locked doors refuse shots");
        assert_eq!(fx.raw_special(), special);
        drop(fx);
    }

    to_vanilla();
}

/// The use/push ladder: the non-manual tag rule (tag-0 admitted only for
/// the push classes, p_switch.c:243-244), the back-sector manual action,
/// the retriggerable non-clear, and the refused use answering 0.
#[test]
fn use_ladder_rules()
{
    let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    boot_engine_once();
    latch_boom();

    unsafe
    {
        // S1 floor with a tag: starts; the use answers 1.
        let mut fx = GenFixture::new(7);
        let special = floor_by24_up(Trigger::SwitchOnce, FloorChange::None, Model::Trigger);
        let line = fx.trigger_line(special, 7);
        let r = P_UseSpecialLine(player_thing() as *mut mobj_t as *mut c_void, line, 0);
        assert_eq!(r, 1, "the generalized use consumed the line");
        assert!(!fx.busy(0).is_null(), "the switch floor starts");
        drop(fx);

        // S1 floor tag-0: the non-manual rule refuses (answers 0).
        let mut fx = GenFixture::new(0);
        let special = floor_by24_up(Trigger::SwitchOnce, FloorChange::None, Model::Trigger);
        let line = fx.trigger_line(special, 0);
        let r = P_UseSpecialLine(player_thing() as *mut mobj_t as *mut c_void, line, 0);
        assert_eq!(r, 0, "tag-0 non-manual use refused");
        assert!(fx.busy(0).is_null());
        drop(fx);

        // P1 floor tag-0: the manual exemption acts on the BACK sector
        // only, and the once-clear fires on success.
        let mut fx = GenFixture::new(0);
        let special = floor_by24_up(Trigger::PushOnce, FloorChange::None, Model::Trigger);
        let line = fx.trigger_line(special, 0);
        let r = P_UseSpecialLine(player_thing() as *mut mobj_t as *mut c_void, line, 0);
        assert_eq!(r, 1, "the manual use consumed the line");
        assert!(fx.busy(0).is_null(), "the front sector is untouched");
        let f = fx.busy(1) as *mut floormove_t;
        assert!(!f.is_null(), "the back sector moved");
        assert_eq!(fx.raw_special(), 0, "P1 clears on success");
        drop(fx);

        // SR floor with a tag: retriggerable, the special stays armed.
        let mut fx = GenFixture::new(7);
        let special = floor_by24_up(Trigger::SwitchMany, FloorChange::None, Model::Trigger);
        let line = fx.trigger_line(special, 7);
        P_UseSpecialLine(player_thing() as *mut mobj_t as *mut c_void, line, 0);
        assert_eq!(fx.raw_special(), special, "SR stays armed");
        drop(fx);

        // The retriggerable STAIRS flip (boom p_genlin.c:797-799): the
        // first use builds up and flips the RAW special's direction bit;
        // a second line activation with the flipped special builds DOWN
        // and flips it back (the alternation).
        let mut fx = GenFixture::new(7);
        let special = pack(
            Trigger::SwitchMany,
            GenKind::Stairs(genlin::StairsSpec
            {
                monster: false,
                ignore_textures: true,
                direction: Direction::Up,
                step: StairStep::Steps8,
                speed: Speed::Slow,
            })
        );
        let line = fx.trigger_line(special, 7);
        P_UseSpecialLine(player_thing() as *mut mobj_t as *mut c_void, line, 0);
        let f0 = fx.busy(0) as *mut floormove_t;
        assert_eq!((*f0).direction, 1, "first build goes up");
        assert_eq!(fx.raw_special(), special ^ STAIR_DIRECTION as i16, "the flip");
        drop(fx);

        let mut fx = GenFixture::new(7);
        let flipped = special ^ STAIR_DIRECTION as i16;
        let line = fx.trigger_line(flipped, 7);
        P_UseSpecialLine(player_thing() as *mut mobj_t as *mut c_void, line, 0);
        let f0 = fx.busy(0) as *mut floormove_t;
        assert_eq!((*f0).direction, -1, "the flipped bit builds down");
        assert_eq!((*f0).floordestheight, 64 * FRACUNIT - 8 * FRACUNIT);
        assert_eq!(fx.raw_special(), special, "the flip alternates back");
        drop(fx);
    }

    to_vanilla();
}

/// The capability gate IS the integration: without
/// `GeneralizedSpecials` (Vanilla), a generalized number keeps the
/// pre-1b fall-through at every site -- no thinker, no clear, and the
/// use site answers 1 (the classic tail).
#[test]
fn no_capability_fall_through_keeps_the_pre_1b_behavior()
{
    let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    boot_engine_once();
    to_vanilla();

    unsafe
    {
        let special = floor_by24_up(Trigger::WalkOnce, FloorChange::None, Model::Trigger);

        // WALK: no mover, special intact.
        let mut fx = GenFixture::new(7);
        let _line = fx.trigger_line(special, 7);
        cross_special_line(0, 0, player_thing());
        assert!(fx.busy(0).is_null(), "vanilla walk never starts generalized movers");
        assert_eq!(fx.raw_special(), special);
        drop(fx);

        // SHOOT: no mover.
        let mut fx = GenFixture::new(7);
        let line = fx.trigger_line(special, 7);
        shoot_special_line(player_thing(), line as *mut c_ffi::line_t);
        assert!(fx.busy(0).is_null());
        drop(fx);

        // USE: the classic tail answers 1; no mover; no clear.
        let mut fx = GenFixture::new(7);
        let line = fx.trigger_line(special, 7);
        let r = P_UseSpecialLine(player_thing() as *mut mobj_t as *mut c_void, line, 0);
        assert_eq!(r, 1, "the vanilla use tail answers true");
        assert!(fx.busy(0).is_null());
        assert_eq!(fx.raw_special(), special);
        drop(fx);
    }

    latch_boom();
    to_vanilla();
}

/// The F3-B 1b review MINOR-1 shape: the use ladder's decoded-but-
/// wrong-class arm answers REFUSED (p_switch.c:328-330 `default:
/// return false`) instead of falling through -- a walk/gun-class
/// generalized number pressed with Use stops the use-ray exactly where
/// Boom's does (`PTR_UseTraverse` continues only on 0) -- while a
/// non-generalized special keeps the decode-fail fall-through into the
/// classic tail.
#[test]
fn use_ladder_wrong_class_refuses_and_decode_fail_falls_through()
{
    let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    boot_engine_once();
    latch_boom();

    unsafe
    {
        // A W1 (walk-class) generalized floor pressed with Use by a
        // player: the ladder decodes it, admits it past the tag rule
        // (tag != 0), sets the line function -- and the trigger switch's
        // default arm answers 0. The classic tail must NOT run.
        let mut fx = GenFixture::new(7);
        let special = floor_by24_up(Trigger::WalkOnce, FloorChange::None, Model::Trigger);
        let line = fx.trigger_line(special, 7);
        let r = P_UseSpecialLine(player_thing() as *mut mobj_t as *mut c_void, line, 0);
        assert_eq!(r, 0, "the wrong-class use is refused, not fallen through");
        assert!(fx.busy(0).is_null(), "no mover starts");
        assert!(fx.busy(1).is_null());
        assert_eq!(fx.raw_special(), special, "the special stays armed");
        drop(fx);

        // The decode-FAIL path keeps falling through: a non-generalized
        // number (special 1, the manual door) reaches the classic
        // dispatch at Boom and opens it there.
        let mut fx = GenFixture::new(0);
        // EV_VerticalDoor resolves its sector through the BACK sidedef
        // (sidenum[1]); point side 0 at s1 like a real map's sidedef.
        let s1 = &mut fx.sec_storage[1] as *mut c_ffi::sector_t;
        fx.side_storage[0].sector = s1;
        let line = fx.trigger_line(1, 0);
        let r = P_UseSpecialLine(player_thing() as *mut mobj_t as *mut c_void, line, 0);
        assert_eq!(r, 1, "the classic tail answers 1");
        let d = fx.busy(1) as *mut vldoor_t;
        assert!(!d.is_null(), "the manual door opened through the classic tail");
        assert_eq!((*d).direction, 1, "the door thinker is the opening vld_normal door");
    }

    to_vanilla();
}

/// The F3-B 1b review MAJOR-1 end-to-end: the generalized floor's
/// FbyST destination keys on the compatibility BYTE through the
/// shortest-texture sentinel (boom p_spec.c:543-544, the byte latched
/// from the demo header at g_game.c:1993-1994) -- byte 0 feeds the
/// `32000 << FRACBITS` sentinel into the +/-32000 clamp
/// (p_genlin.c:163-169), byte 1 the MAXINT one (MAXINT>>FRACBITS =
/// 32767), so the SAME geometry (no qualifying texture, origin height
/// nonzero) yields DIFFERENT destinations.
#[test]
fn gen_fbyst_destination_keys_on_the_compatibility_byte()
{
    let _g = ENGINE_STATICS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    boot_engine_once();

    let special = pack(
        Trigger::SwitchOnce,
        GenKind::Floor(FloorSpec
        {
            crush: false,
            change: FloorChange::None,
            model: Model::Trigger,
            target: FloorTarget::ByShortestLowerTexture,
            direction: Direction::Up,
            speed: Speed::Normal,
        })
    );

    unsafe
    {
        // Byte 0: dest = -100 + 32000 = 31900 -- below the clamp.
        latch_boom();
        let mut fx = GenFixture::new(7);
        fx.sec_storage[0].floorheight = -100 * FRACUNIT;
        let line = fx.trigger_line(special, 7);
        let r = P_UseSpecialLine(player_thing() as *mut mobj_t as *mut c_void, line, 0);
        assert_eq!(r, 1);
        let f = fx.busy(0) as *mut floormove_t;
        assert!(!f.is_null());
        assert_eq!(
            (*f).floordestheight,
            31900 << crate::doom::m_fixed::FRACBITS,
            "byte 0: the 32000-quotient sentinel rides unclamped"
        );
        drop(fx);

        // Byte 1: dest = -100 + 32767 = 32667 -- the clamp pins it to
        // exactly +32000. (The pre-review code computed 31900 here too;
        // the divergence is the MAJOR-1 window.)
        latch_boom_demo_state(true, Default::default());
        let mut fx = GenFixture::new(7);
        fx.sec_storage[0].floorheight = -100 * FRACUNIT;
        let line = fx.trigger_line(special, 7);
        let r = P_UseSpecialLine(player_thing() as *mut mobj_t as *mut c_void, line, 0);
        assert_eq!(r, 1);
        let f = fx.busy(0) as *mut floormove_t;
        assert!(!f.is_null());
        assert_eq!(
            (*f).floordestheight,
            32000 << crate::doom::m_fixed::FRACBITS,
            "byte 1: the MAXINT>>FRACBITS = 32767 quotient clamps to 32000"
        );
        drop(fx);
    }

    to_vanilla();
}
