//! The generalized mover spawners: one per base range, each decoding its
//! raw special through `compat::genlin` and configuring the graduated
//! mover thinkers with the reference's exact parameters -- bit-exact
//! with `reference/boom/src/p_genlin.c` and `P_CanUnlockGenDoor`
//! (`boom p_spec.c:784-920`), under the documented deltas in the module
//! root (the `specialdata` busy-check window, the dropped `oldspecial`
//! dead stores, the gen-ceiling target ternary adjudication).

#![allow(non_upper_case_globals, non_snake_case)]

use std::ffi::{c_char, c_int, c_void};
use std::ptr;

use crate::doom::c_ffi as cffi;
use crate::doom::compat::genlin::{
    self, CeilingChange, CeilingSpec, CeilingTarget, CrusherSpec, Direction, DoorDelay, DoorKind,
    DoorSpec, FloorChange, FloorSpec, FloorTarget, GenKind, KeyKind, LiftDelay, LiftTarget,
    LiftSpec, Speed, StairsSpec, Trigger,
};
use crate::doom::d_player::PlayerT;
// The card-index layout of `player_t.cards` -- p_doors' shared
// constants (`p_doors/state.rs`, widened to `pub(crate)` so this is
// the single copy in the tree).
use crate::doom::p_doors::state::{
    it_blueskull, it_bluecard, it_redcard, it_redskull, it_yellowcard, it_yellowskull,
};
use crate::doom::m_fixed::{fixed_t, FRACBITS, FRACUNIT};
use crate::doom::m_random::{P_Random_class, PrClass};
use crate::doom::p_ceilng::{
    ceiling_t, genCeiling, genCeilingChg, genCeilingChg0, genCeilingChgT, genCrusher,
    genSilentCrusher, P_ActivateInStasisCeiling, P_AddActiveCeiling, T_MoveCeiling, CEILSPEED,
};
use crate::doom::p_doors::{
    vld_genBlazeCdO, vld_genBlazeClose, vld_genBlazeOpen, vld_genBlazeRaise, vld_genCdO,
    vld_genClose, vld_genOpen, vld_genRaise, vldoor_t, DEH_String, T_VerticalDoor, VDOORSPEED,
    VDOORWAIT,
};
use crate::doom::p_floor::{
    floor_genBuildStair, floor_genFloor, floor_genFloorChg, floor_genFloorChg0,
    floor_genFloorChgT, floormove_t, stairlock, FLOORSPEED, T_MoveFloor,
};
use crate::doom::p_lights::{line_t, sector_t};
use crate::doom::p_plats::{
    down, genLift, genPerpetual, plat_t, P_ActivateInStasis, P_AddActivePlat, T_PlatRaise,
    PLATSPEED, PLATWAIT,
};
use crate::doom::p_setup::sectors;
use crate::doom::p_spec::{
    P_FindHighestCeilingSurrounding, P_FindHighestFloorSurrounding,
    P_FindLowestCeilingSurrounding, P_FindLowestFloorSurrounding, P_FindModelCeilingSector,
    P_FindModelFloorSector, P_FindNextHighestCeiling, P_FindNextHighestFloor,
    P_FindNextLowestCeiling, P_FindNextLowestFloor, P_FindSectorFromLineTag,
    P_FindShortestTextureAround, P_FindShortestUpperAround,
};
use crate::doom::p_tick::P_AddThinker;
use crate::doom::s_sound::S_StartSound;
use crate::doom::sounds::Sfx;
use crate::doom::z_zone::{Z_Malloc, PU_LEVSPEC};

/// The line sector-tag walk (`P_FindSectorFromLineTag`) takes the
/// `c_ffi` mirror; the two `line_t` shapes are `#[repr(C)]` identical
/// (the cast every mover module makes).
fn tag_scan(line: *mut line_t, start: c_int) -> c_int
{
    unsafe { P_FindSectorFromLineTag(line as *mut cffi::line_t, start) }
}

/// The `manual` trigger test shared by every spawner (`Trig==PushOnce ||
/// Trig==PushMany`, `boom p_genlin.c:83` etc.): the push classes act on
/// the line's BACK sector only.
fn manual_trigger(trigger: Trigger) -> bool { matches!(trigger, Trigger::PushOnce | Trigger::PushMany) }

/// Allocate a zeroed `PU_LEVSPEC` thinker of `T` (the C's
/// `Z_Malloc(sizeof, PU_LEVSPEC, 0)`; this tree's `Z_Malloc` zero-fills,
/// which the graduated movers already rely on).
fn alloc_thinker<T>(size: usize) -> *mut T
{
    unsafe { Z_Malloc(size as c_int, PU_LEVSPEC, ptr::null_mut()) as *mut T }
}

// ! The busy check reads this tree's single `specialdata` -- the
// ! reference reads Boom's per-class `floordata`/`ceilingdata` split
// ! (`P_SectorActive`, boom p_spec.c:933-953); the vanilla check is the
// ! documented `BoomSectorActive` window shape (module root).
unsafe fn sector_busy(sec: *mut sector_t) -> bool { !(*sec).specialdata.is_null() }

//* --- EV_DoGenFloor (boom p_genlin.c:59-247) ------------------------------

/// Handle generalized floor types. Returns 1 when a thinker was created.
///
/// # Safety
///
/// `line` must be a valid linedef of the loaded map; the generalized
/// dispatch ladders gate the call on a decoded `Floor` kind.
pub unsafe extern "C" fn do_gen_floor(line: *mut line_t) -> c_int
{
    let Some(gl) = genlin::decode((*line).special) else { return 0; };
    let GenKind::Floor(spec) = gl.kind else { return 0; };

    let mut rtn: c_int = 0;

    if manual_trigger(gl.trigger)
    {
        let sec = (*line).backsector;
        if sec.is_null() { return rtn; }
        let secnum = (sec as *mut cffi::sector_t).offset_from(sectors) as c_int;
        if sector_busy(sec) { return rtn; }
        return start_gen_floor(line, sec, secnum, &spec) as c_int;
    }

    let mut secnum: c_int = -1;
    while { secnum = tag_scan(line, secnum); secnum } >= 0
    {
        let sec = sectors.offset(secnum as isize) as *mut sector_t;
        if sector_busy(sec) { continue; }
        if start_gen_floor(line, sec, secnum, &spec) { rtn = 1; }
    }
    rtn
}

/// Configure one generalized floor step (`boom p_genlin.c:98-244`):
/// thinker, speeds 1/2/4/8 x `FLOORSPEED`, the eight destination
/// targets, and the texture/type change selection over the model
/// sector. True when the thinker was created (the caller already passed
/// the busy gate).
unsafe fn start_gen_floor(line: *mut line_t, sec: *mut sector_t, secnum: c_int, spec: &FloorSpec) -> bool
{
    let csec = sec as *mut cffi::sector_t;
    let floor = alloc_thinker::<floormove_t>(size_of::<floormove_t>());
    P_AddThinker(&mut (*floor).thinker);
    (*sec).specialdata = floor as *mut c_void;
    (*floor).thinker.function.acp1 = Some(core::mem::transmute::<
        unsafe extern "C" fn(*mut floormove_t),
        unsafe extern "C" fn(*mut c_void),
    >(T_MoveFloor));
    (*floor).crush = spec.crush as c_int;
    (*floor).direction = match spec.direction { Direction::Up => 1, Direction::Down => -1 };
    (*floor).sector = sec;
    (*floor).texture = (*sec).floorpic;
    (*floor).newspecial = (*sec).special as c_int;
    (*floor).r#type = floor_genFloor;

    (*floor).speed = match spec.speed
    {
        Speed::Slow => FLOORSPEED,
        Speed::Normal => FLOORSPEED * 2,
        Speed::Fast => FLOORSPEED * 4,
        Speed::Turbo => FLOORSPEED * 8,
    };

    // The destination height (boom p_genlin.c:143-181).
    (*floor).floordestheight = match spec.target
    {
        FloorTarget::ToHighestNeighborFloor => P_FindHighestFloorSurrounding(csec),
        FloorTarget::ToLowestNeighborFloor => P_FindLowestFloorSurrounding(csec),
        FloorTarget::ToNextNeighborFloor =>
        {
            match spec.direction
            {
                Direction::Up => P_FindNextHighestFloor(csec, (*sec).floorheight),
                Direction::Down => P_FindNextLowestFloor(csec, (*sec).floorheight),
            }
        }
        FloorTarget::ToLowestNeighborCeiling => P_FindLowestCeilingSurrounding(csec),
        FloorTarget::ToCeiling => (*sec).ceilingheight,
        FloorTarget::ByShortestLowerTexture =>
        {
            // jff 3/13/98: clamp the integral destination at +/-32000
            // against height wraparound (boom p_genlin.c:163-169).
            let dest = ((*sec).floorheight >> FRACBITS)
                + (*floor).direction * (P_FindShortestTextureAround(secnum) >> FRACBITS);
            dest.clamp(-32000, 32000) << FRACBITS
        }
        FloorTarget::By24 => (*sec).floorheight + (*floor).direction * 24 * FRACUNIT,
        FloorTarget::By32 => (*sec).floorheight + (*floor).direction * 32 * FRACUNIT,
    };

    // The texture/type change selection (boom p_genlin.c:184-243).
    apply_floor_change(line, floor, secnum, spec);

    true
}

/// The floor change/model pair (`boom p_genlin.c:184-243`): a numeric
/// model finds the donor sector at the destination height (the
/// ceiling-model targets read the model CEILING sector, jff 5/23/98), a
/// trigger model reads the line's front sector. No model found leaves
/// the plain `genFloor` (the C's type switch sits inside `if (sec)`).
unsafe fn apply_floor_change(line: *mut line_t, floor: *mut floormove_t, secnum: c_int, spec: &FloorSpec)
{
    let chg_type: c_int = match spec.change
    {
        FloorChange::None => return,
        FloorChange::TextureAndZeroType => floor_genFloorChg0,
        FloorChange::TextureOnly => floor_genFloorChg,
        FloorChange::TextureAndType => floor_genFloorChgT,
    };

    if spec.model == genlin::Model::Numeric
    {
        let model = if matches!(spec.target, FloorTarget::ToLowestNeighborCeiling | FloorTarget::ToCeiling)
        {
            P_FindModelCeilingSector((*floor).floordestheight, secnum)
        }
        else
        {
            P_FindModelFloorSector((*floor).floordestheight, secnum)
        };
        if model.is_null() { return; }
        (*floor).texture = (*model).floorpic;
        match spec.change
        {
            FloorChange::TextureAndZeroType => { (*floor).newspecial = 0; }
            FloorChange::TextureAndType => { (*floor).newspecial = (*model).special as c_int; }
            _ => {}
        }
    }
    else
    {
        let front = (*line).frontsector;
        (*floor).texture = (*front).floorpic;
        match spec.change
        {
            FloorChange::TextureAndZeroType => { (*floor).newspecial = 0; }
            FloorChange::TextureAndType => { (*floor).newspecial = (*front).special as c_int; }
            _ => {}
        }
    }
    (*floor).r#type = chg_type;
}

//* --- EV_DoGenCeiling (boom p_genlin.c:261-455) ---------------------------

/// Handle generalized ceiling types. Returns 1 when a thinker was created.
///
/// # Safety
///
/// `line` must be a valid linedef of the loaded map; the dispatch
/// ladders gate the call on a decoded `Ceiling` kind.
pub unsafe extern "C" fn do_gen_ceiling(line: *mut line_t) -> c_int
{
    let Some(gl) = genlin::decode((*line).special) else { return 0; };
    let GenKind::Ceiling(spec) = gl.kind else { return 0; };

    let mut rtn: c_int = 0;

    if manual_trigger(gl.trigger)
    {
        let sec = (*line).backsector;
        if sec.is_null() { return rtn; }
        let secnum = (sec as *mut cffi::sector_t).offset_from(sectors) as c_int;
        if sector_busy(sec) { return rtn; }
        return start_gen_ceiling(line, sec, secnum, &spec) as c_int;
    }

    let mut secnum: c_int = -1;
    while { secnum = tag_scan(line, secnum); secnum } >= 0
    {
        let sec = sectors.offset(secnum as isize) as *mut sector_t;
        if sector_busy(sec) { continue; }
        if start_gen_ceiling(line, sec, secnum, &spec) { rtn = 1; }
    }
    rtn
}

/// Configure one generalized ceiling (`boom p_genlin.c:301-452`).
unsafe fn start_gen_ceiling(line: *mut line_t, sec: *mut sector_t, secnum: c_int, spec: &CeilingSpec) -> bool
{
    let csec = sec as *mut cffi::sector_t;
    let ceiling = alloc_thinker::<ceiling_t>(size_of::<ceiling_t>());
    P_AddThinker(&mut (*ceiling).thinker);
    (*sec).specialdata = ceiling as *mut c_void;
    (*ceiling).thinker.function.acp1 = Some(core::mem::transmute::<
        unsafe extern "C" fn(*mut ceiling_t),
        unsafe extern "C" fn(*mut c_void),
    >(T_MoveCeiling));
    (*ceiling).crush = spec.crush as c_int;
    (*ceiling).direction = match spec.direction { Direction::Up => 1, Direction::Down => -1 };
    (*ceiling).sector = sec;
    (*ceiling).texture = (*sec).ceilingpic;
    (*ceiling).newspecial = (*sec).special as c_int;
    (*ceiling).tag = (*sec).tag as c_int;
    (*ceiling).r#type = genCeiling;

    (*ceiling).speed = match spec.speed
    {
        Speed::Slow => CEILSPEED,
        Speed::Normal => CEILSPEED * 2,
        Speed::Fast => CEILSPEED * 4,
        Speed::Turbo => CEILSPEED * 8,
    };

    // The destination height (boom p_genlin.c:347-386).
    let targheight = match spec.target
    {
        CeilingTarget::ToHighestNeighborCeiling => P_FindHighestCeilingSurrounding(csec),
        CeilingTarget::ToLowestNeighborCeiling => P_FindLowestCeilingSurrounding(csec),
        CeilingTarget::ToNextNeighborCeiling =>
        {
            match spec.direction
            {
                Direction::Up => P_FindNextHighestCeiling(csec, (*sec).ceilingheight),
                Direction::Down => P_FindNextLowestCeiling(csec, (*sec).ceilingheight),
            }
        }
        CeilingTarget::ToHighestNeighborFloor => P_FindHighestFloorSurrounding(csec),
        CeilingTarget::ToFloor => (*sec).floorheight,
        CeilingTarget::ByShortestUpperTexture =>
        {
            // The +/-32000 clamp, boom p_genlin.c:368-374.
            let dest = ((*sec).ceilingheight >> FRACBITS)
                + (*ceiling).direction * (P_FindShortestUpperAround(secnum) >> FRACBITS);
            dest.clamp(-32000, 32000) << FRACBITS
        }
        CeilingTarget::By24 => (*sec).ceilingheight + (*ceiling).direction * 24 * FRACUNIT,
        CeilingTarget::By32 => (*sec).ceilingheight + (*ceiling).direction * 32 * FRACUNIT,
    };

    // boom p_genlin.c:387 -- the GNU-C ternary only ever assigns the
    // down arm; both mature ports re-adjudicate it to assign the chosen
    // side (module-root note), and this port follows them.
    match spec.direction
    {
        Direction::Up => { (*ceiling).topheight = targheight; }
        Direction::Down => { (*ceiling).bottomheight = targheight; }
    }

    // The texture/type change selection (boom p_genlin.c:390-450): a
    // floor-model target reads the model FLOOR sector at the target
    // height, everything else the model ceiling sector (jff 5/23/98).
    if spec.change != CeilingChange::None
    {
        if spec.model == genlin::Model::Numeric
        {
            let model = if matches!(spec.target, CeilingTarget::ToHighestNeighborFloor | CeilingTarget::ToFloor)
            {
                P_FindModelFloorSector(targheight, secnum)
            }
            else
            {
                P_FindModelCeilingSector(targheight, secnum)
            };
            if !model.is_null()
            {
                (*ceiling).texture = (*model).ceilingpic;
                match spec.change
                {
                    CeilingChange::TextureAndZeroType => { (*ceiling).newspecial = 0; (*ceiling).r#type = genCeilingChg0; }
                    CeilingChange::TextureAndType => { (*ceiling).newspecial = (*model).special as c_int; (*ceiling).r#type = genCeilingChgT; }
                    CeilingChange::TextureOnly => { (*ceiling).r#type = genCeilingChg; }
                    CeilingChange::None => {}
                }
            }
        }
        else
        {
            let front = (*line).frontsector;
            (*ceiling).texture = (*front).ceilingpic;
            match spec.change
            {
                CeilingChange::TextureAndZeroType => { (*ceiling).newspecial = 0; (*ceiling).r#type = genCeilingChg0; }
                CeilingChange::TextureAndType => { (*ceiling).newspecial = (*front).special as c_int; (*ceiling).r#type = genCeilingChgT; }
                CeilingChange::TextureOnly => { (*ceiling).r#type = genCeilingChg; }
                CeilingChange::None => {}
            }
        }
    }

    P_AddActiveCeiling(ceiling);
    true
}

//* --- EV_DoGenLift (boom p_genlin.c:465-604) ------------------------------

/// Handle generalized lift types. Returns 1 when a thinker was created.
///
/// # Safety
///
/// `line` must be a valid linedef of the loaded map; the dispatch
/// ladders gate the call on a decoded `Lift` kind.
pub unsafe extern "C" fn do_gen_lift(line: *mut line_t) -> c_int
{
    let Some(gl) = genlin::decode((*line).special) else { return 0; };
    let GenKind::Lift(spec) = gl.kind else { return 0; };

    let mut rtn: c_int = 0;

    // The perpetual target reactivates in-stasis lifts under this line's
    // tag first (boom p_genlin.c:487-488).
    if spec.target == LiftTarget::PerpetualLowToHigh
    {
        P_ActivateInStasis((*line).tag as c_int);
    }

    if manual_trigger(gl.trigger)
    {
        let sec = (*line).backsector;
        if sec.is_null() { return rtn; }
        if sector_busy(sec) { return rtn; }
        return start_gen_lift(line, sec, &spec) as c_int;
    }

    let mut secnum: c_int = -1;
    while { secnum = tag_scan(line, secnum); secnum } >= 0
    {
        let sec = sectors.offset(secnum as isize) as *mut sector_t;
        if sector_busy(sec) { continue; }
        if start_gen_lift(line, sec, &spec) { rtn = 1; }
    }
    rtn
}

/// Configure one generalized lift plat (`boom p_genlin.c:506-601`).
unsafe fn start_gen_lift(line: *mut line_t, sec: *mut sector_t, spec: &LiftSpec) -> bool
{
    let csec = sec as *mut cffi::sector_t;
    let plat = alloc_thinker::<plat_t>(size_of::<plat_t>());
    P_AddThinker(&mut (*plat).thinker);
    (*plat).sector = sec;
    (*sec).specialdata = plat as *mut c_void;
    (*plat).thinker.function.acp1 = Some(core::mem::transmute::<
        unsafe extern "C" fn(*mut plat_t),
        unsafe extern "C" fn(*mut c_void),
    >(T_PlatRaise));
    (*plat).crush = 0;
    (*plat).tag = (*line).tag as c_int;

    (*plat).r#type = genLift;
    (*plat).high = (*sec).floorheight;
    (*plat).status = down;

    // The destination heights (boom p_genlin.c:532-559).
    match spec.target
    {
        LiftTarget::ToLowestNeighborFloor =>
        {
            (*plat).low = P_FindLowestFloorSurrounding(csec);
            if (*plat).low > (*sec).floorheight { (*plat).low = (*sec).floorheight; }
        }
        LiftTarget::ToNextLowestNeighborFloor =>
        {
            (*plat).low = P_FindNextLowestFloor(csec, (*sec).floorheight);
        }
        LiftTarget::ToLowestNeighborCeiling =>
        {
            (*plat).low = P_FindLowestCeilingSurrounding(csec);
            if (*plat).low > (*sec).floorheight { (*plat).low = (*sec).floorheight; }
        }
        LiftTarget::PerpetualLowToHigh =>
        {
            (*plat).r#type = genPerpetual;
            (*plat).low = P_FindLowestFloorSurrounding(csec);
            if (*plat).low > (*sec).floorheight { (*plat).low = (*sec).floorheight; }
            (*plat).high = P_FindHighestFloorSurrounding(csec);
            if (*plat).high < (*sec).floorheight { (*plat).high = (*sec).floorheight; }
            (*plat).status = P_Random_class(PrClass::GenLift) & 1;
        }
    }

    // Lifts move at 2/4/8/16 x PLATSPEED (boom p_genlin.c:562-578).
    (*plat).speed = match spec.speed
    {
        Speed::Slow => PLATSPEED * 2,
        Speed::Normal => PLATSPEED * 4,
        Speed::Fast => PLATSPEED * 8,
        Speed::Turbo => PLATSPEED * 16,
    };

    // The pre-return delay (boom p_genlin.c:581-595).
    (*plat).wait = match spec.delay
    {
        // ! The C's `1*35` literal (boom p_genlin.c:584); the no-effect
        // ! multiplication is reduced to `35` (the 1a `(0 << 5)` precedent).
        LiftDelay::Sec1 => 35,
        LiftDelay::Sec3 => PLATWAIT * 35,
        LiftDelay::Sec5 => 5 * 35,
        LiftDelay::Sec10 => 10 * 35,
    };

    S_StartSound(&(*sec).soundorg as *const [u8; 40] as *mut c_void, Sfx::Pstart as c_int);
    P_AddActivePlat(plat);
    true
}

//* --- EV_DoGenStairs (boom p_genlin.c:614-801) ----------------------------

/// Handle generalized stair building. Returns 1 when a thinker was
/// created; a successful activation flips the raw special's direction
/// bit so a retriggerable line builds the other way next time
/// (`boom p_genlin.c:797-799`).
///
/// # Safety
///
/// `line` must be a valid linedef of the loaded map; the dispatch
/// ladders gate the call on a decoded `Stairs` kind.
pub unsafe extern "C" fn do_gen_stairs(line: *mut line_t) -> c_int
{
    let Some(gl) = genlin::decode((*line).special) else { return 0; };
    let GenKind::Stairs(spec) = gl.kind else { return 0; };

    let mut rtn: c_int = 0;

    if manual_trigger(gl.trigger)
    {
        let sec = (*line).backsector;
        if sec.is_null() { return rtn; }
        let secnum = (sec as *mut cffi::sector_t).offset_from(sectors) as c_int;
        if sector_busy(sec) || stairlock::step_locked(secnum as usize) { return rtn; }
        return start_gen_stairs(sec, secnum, &spec) as c_int;
    }

    let mut secnum: c_int = -1;
    while { secnum = tag_scan(line, secnum); secnum } >= 0
    {
        let sec = sectors.offset(secnum as isize) as *mut sector_t;
        if sector_busy(sec) || stairlock::step_locked(secnum as usize) { continue; }
        if start_gen_stairs(sec, secnum, &spec) { rtn = 1; }
    }

    // Retriggerable generalized stairs build up or down alternately --
    // the flip lands on the RAW special (the direction bit is runtime
    // state invisible to the decode; `compat/genlin.rs` STAIR_DIRECTION),
    // unconditional on the trigger class (observable only for the
    // retriggerable classes: the once-triggers clear the special at the
    // dispatch afterwards).
    if rtn != 0
    {
        (*line).special ^= genlin::STAIR_DIRECTION as i16;
    }
    rtn
}

/// Start one generalized stair at `sec` and chain across the matching
/// floor textures (`boom p_genlin.c:664-795`).
unsafe fn start_gen_stairs(sec: *mut sector_t, secnum: c_int, spec: &StairsSpec) -> bool
{
    // The build speed (boom p_genlin.c:686-701) and step size (:704-719).
    let speed: fixed_t = match spec.speed
    {
        Speed::Slow => FLOORSPEED / 4,
        Speed::Normal => FLOORSPEED / 2,
        Speed::Fast => FLOORSPEED * 2,
        Speed::Turbo => FLOORSPEED * 4,
    };
    let stairsize: fixed_t = match spec.step
    {
        genlin::StairStep::Steps4 => 4 * FRACUNIT,
        genlin::StairStep::Steps8 => 8 * FRACUNIT,
        genlin::StairStep::Steps16 => 16 * FRACUNIT,
        genlin::StairStep::Steps24 => 24 * FRACUNIT,
    };
    let direction: c_int = match spec.direction { Direction::Up => 1, Direction::Down => -1 };

    // First step (boom p_genlin.c:676-730).
    let mut floor = alloc_thinker::<floormove_t>(size_of::<floormove_t>());
    P_AddThinker(&mut (*floor).thinker);
    (*sec).specialdata = floor as *mut c_void;
    (*floor).thinker.function.acp1 = Some(core::mem::transmute::<
        unsafe extern "C" fn(*mut floormove_t),
        unsafe extern "C" fn(*mut c_void),
    >(T_MoveFloor));
    (*floor).direction = direction;
    (*floor).sector = sec;
    (*floor).speed = speed;
    let mut height: fixed_t = (*sec).floorheight + direction * stairsize;
    (*floor).floordestheight = height;
    let texture = (*sec).floorpic;
    (*floor).crush = 0;
    (*floor).r#type = floor_genBuildStair; // jff 3/31/98: do not leave uninited

    stairlock::lock_start(secnum as usize);

    let mut cur_sec = sec;
    let mut cur_secnum = secnum;

    // Find the next sector to raise: a two-sided line whose FRONT side
    // is the current sector, crossing to the back sector (matching the
    // floor texture unless StairIgnore) (`boom p_genlin.c:736-792`).
    loop
    {
        let mut ok = false;
        for i in 0..(*cur_sec).linecount
        {
            let l = *(*cur_sec).lines.offset(i as isize);
            if (*l).backsector.is_null() { continue; }

            let front = (*l).frontsector;
            if cur_secnum != (front as *mut cffi::sector_t).offset_from(sectors) as c_int { continue; }

            let tsec = (*l).backsector;
            let newsecnum = (tsec as *mut cffi::sector_t).offset_from(sectors) as c_int;

            if !spec.ignore_textures && (*tsec).floorpic != texture { continue; }

            // The reference's demo-compatibility stepsize order is dead
            // here: generalized stairs only run when generalized
            // specials do (`!demo_compatibility`), so the increment
            // stays AFTER the busy check (boom p_genlin.c:756-764).
            if sector_busy(tsec) || stairlock::step_locked(newsecnum as usize) { continue; }
            height += direction * stairsize;

            // Link the chain in both directions and lock the new step
            // (boom p_genlin.c:766-772).
            stairlock::link_step(cur_secnum as usize, newsecnum as usize);

            cur_sec = tsec;
            cur_secnum = newsecnum;
            floor = alloc_thinker::<floormove_t>(size_of::<floormove_t>());
            P_AddThinker(&mut (*floor).thinker);
            (*cur_sec).specialdata = floor as *mut c_void;
            (*floor).thinker.function.acp1 = Some(core::mem::transmute::<
                unsafe extern "C" fn(*mut floormove_t),
                unsafe extern "C" fn(*mut c_void),
            >(T_MoveFloor));
            (*floor).direction = direction;
            (*floor).sector = cur_sec;
            (*floor).speed = speed;
            (*floor).floordestheight = height;
            (*floor).crush = 0;
            (*floor).r#type = floor_genBuildStair;

            ok = true;
            break;
        }
        if !ok { break; }
    }

    true
}

//* --- EV_DoGenCrusher (boom p_genlin.c:811-898) ---------------------------

/// Handle generalized crusher types. Returns 1 when a thinker was
/// created OR an in-stasis crusher reactivated (jff 4/5/98).
///
/// # Safety
///
/// `line` must be a valid linedef of the loaded map; the dispatch
/// ladders gate the call on a decoded `Crusher` kind.
pub unsafe extern "C" fn do_gen_crusher(line: *mut line_t) -> c_int
{
    let Some(gl) = genlin::decode((*line).special) else { return 0; };
    let GenKind::Crusher(spec) = gl.kind else { return 0; };

    // Reactivate in-stasis ceilings under the tag first; the result
    // seeds rtn (boom p_genlin.c:827-829).
    let mut rtn = P_ActivateInStasisCeiling(line);

    if manual_trigger(gl.trigger)
    {
        let sec = (*line).backsector;
        if sec.is_null() { return rtn; }
        if sector_busy(sec) { return rtn; }
        return start_gen_crusher(sec, &spec) as c_int;
    }

    let mut secnum: c_int = -1;
    while { secnum = tag_scan(line, secnum); secnum } >= 0
    {
        let sec = sectors.offset(secnum as isize) as *mut sector_t;
        if sector_busy(sec) { continue; }
        if start_gen_crusher(sec, &spec) { rtn = 1; }
    }
    rtn
}

/// Configure one generalized crusher ceiling (`boom p_genlin.c:848-895`).
unsafe fn start_gen_crusher(sec: *mut sector_t, spec: &CrusherSpec) -> bool
{
    let ceiling = alloc_thinker::<ceiling_t>(size_of::<ceiling_t>());
    P_AddThinker(&mut (*ceiling).thinker);
    (*sec).specialdata = ceiling as *mut c_void;
    (*ceiling).thinker.function.acp1 = Some(core::mem::transmute::<
        unsafe extern "C" fn(*mut ceiling_t),
        unsafe extern "C" fn(*mut c_void),
    >(T_MoveCeiling));
    (*ceiling).crush = 1;
    (*ceiling).direction = -1;
    (*ceiling).sector = sec;
    (*ceiling).texture = (*sec).ceilingpic;
    (*ceiling).newspecial = (*sec).special as c_int;
    (*ceiling).tag = (*sec).tag as c_int;
    (*ceiling).r#type = if spec.silent { genSilentCrusher } else { genCrusher };
    (*ceiling).topheight = (*sec).ceilingheight;
    (*ceiling).bottomheight = (*sec).floorheight + (8 * FRACUNIT);

    (*ceiling).speed = match spec.speed
    {
        Speed::Slow => CEILSPEED,
        Speed::Normal => CEILSPEED * 2,
        Speed::Fast => CEILSPEED * 4,
        Speed::Turbo => CEILSPEED * 8,
    };
    (*ceiling).oldspeed = (*ceiling).speed;

    P_AddActiveCeiling(ceiling);
    true
}

//* --- EV_DoGenLockedDoor (boom p_genlin.c:908-1000) -----------------------

/// Handle generalized locked door types (the key check ran at the
/// dispatch ladder through [`can_unlock_gen_door`]). Returns 1 when a
/// thinker was created.
///
/// # Safety
///
/// `line` must be a valid linedef of the loaded map; the dispatch
/// ladders gate the call on a decoded `LockedDoor` kind.
pub unsafe extern "C" fn do_gen_locked_door(line: *mut line_t) -> c_int
{
    let Some(gl) = genlin::decode((*line).special) else { return 0; };
    let GenKind::LockedDoor(spec) = gl.kind else { return 0; };

    let mut rtn: c_int = 0;

    if manual_trigger(gl.trigger)
    {
        let sec = (*line).backsector;
        if sec.is_null() { return rtn; }
        if sector_busy(sec) { return rtn; }
        return start_gen_locked_door(sec, line, &spec) as c_int;
    }

    let mut secnum: c_int = -1;
    while { secnum = tag_scan(line, secnum); secnum } >= 0
    {
        let sec = sectors.offset(secnum as isize) as *mut sector_t;
        if sector_busy(sec) { continue; }
        if start_gen_locked_door(sec, line, &spec) { rtn = 1; }
    }
    rtn
}

/// Configure one generalized locked door (`boom p_genlin.c:943-998`):
/// `LockedKind` picks open-and-stay vs open-wait-CLOSE (the corrected
/// 1a doc claim -- the C maps Kind=0 to `genRaise`, which closes after
/// the wait, `boom p_genlin.c:972-987`).
unsafe fn start_gen_locked_door(sec: *mut sector_t, line: *mut line_t, spec: &genlin::LockedDoorSpec) -> bool
{
    let csec = sec as *mut cffi::sector_t;
    let door = alloc_thinker::<vldoor_t>(size_of::<vldoor_t>());
    P_AddThinker(&mut (*door).thinker);
    (*sec).specialdata = door as *mut c_void;
    (*door).thinker.function.acp1 = Some(core::mem::transmute::<
        unsafe extern "C" fn(*mut vldoor_t),
        unsafe extern "C" fn(*mut c_void),
    >(T_VerticalDoor));
    (*door).sector = sec;
    (*door).topwait = VDOORWAIT;
    (*door).line = line;
    (*door).topheight = P_FindLowestCeilingSurrounding(csec);
    (*door).topheight -= 4 * FRACUNIT;
    (*door).direction = 1;

    let fast = matches!(spec.speed, Speed::Fast | Speed::Turbo);
    (*door).r#type = match (spec.open_stay, fast)
    {
        (false, false) => vld_genRaise,
        (false, true) => vld_genBlazeRaise,
        (true, false) => vld_genOpen,
        (true, true) => vld_genBlazeOpen,
    };
    (*door).speed = match spec.speed
    {
        Speed::Slow => VDOORSPEED,
        Speed::Normal => VDOORSPEED * 2,
        Speed::Fast => VDOORSPEED * 4,
        Speed::Turbo => VDOORSPEED * 8,
    };

    // killough 4/15/98: the opening sound follows the speed
    // (boom p_genlin.c:990-994).
    let sfx = if (*door).speed >= VDOORSPEED * 4 { Sfx::Bdopn } else { Sfx::Doropn };
    S_StartSound(&(*sec).soundorg as *const [u8; 40] as *mut c_void, sfx as c_int);
    true
}

//* --- EV_DoGenDoor (boom p_genlin.c:1010-1142) ----------------------------

/// Handle generalized door types. Returns 1 when a thinker was created.
///
/// # Safety
///
/// `line` must be a valid linedef of the loaded map; the dispatch
/// ladders gate the call on a decoded `Door` kind.
pub unsafe extern "C" fn do_gen_door(line: *mut line_t) -> c_int
{
    let Some(gl) = genlin::decode((*line).special) else { return 0; };
    let GenKind::Door(spec) = gl.kind else { return 0; };

    let mut rtn: c_int = 0;

    if manual_trigger(gl.trigger)
    {
        let sec = (*line).backsector;
        if sec.is_null() { return rtn; }
        if sector_busy(sec) { return rtn; }
        return start_gen_door(sec, line, &spec) as c_int;
    }

    let mut secnum: c_int = -1;
    while { secnum = tag_scan(line, secnum); secnum } >= 0
    {
        let sec = sectors.offset(secnum as isize) as *mut sector_t;
        if sector_busy(sec) { continue; }
        if start_gen_door(sec, line, &spec) { rtn = 1; }
    }
    rtn
}

/// Configure one generalized door (`boom p_genlin.c:1047-1140`).
unsafe fn start_gen_door(sec: *mut sector_t, line: *mut line_t, spec: &DoorSpec) -> bool
{
    let csec = sec as *mut cffi::sector_t;
    let door = alloc_thinker::<vldoor_t>(size_of::<vldoor_t>());
    P_AddThinker(&mut (*door).thinker);
    (*sec).specialdata = door as *mut c_void;
    (*door).thinker.function.acp1 = Some(core::mem::transmute::<
        unsafe extern "C" fn(*mut vldoor_t),
        unsafe extern "C" fn(*mut c_void),
    >(T_VerticalDoor));
    (*door).sector = sec;

    // The open/close wait (boom p_genlin.c:1066-1081).
    (*door).topwait = match spec.delay
    {
        DoorDelay::Sec1 => 35,
        DoorDelay::Sec4 => VDOORWAIT,
        DoorDelay::Sec9 => 2 * VDOORWAIT,
        DoorDelay::Sec30 => 7 * VDOORWAIT,
    };

    // The motion speed (boom p_genlin.c:1084-1099).
    (*door).speed = match spec.speed
    {
        Speed::Slow => VDOORSPEED,
        Speed::Normal => VDOORSPEED * 2,
        Speed::Fast => VDOORSPEED * 4,
        Speed::Turbo => VDOORSPEED * 8,
    };
    (*door).line = line;

    // The kind, its target height, and its sound (boom p_genlin.c:1102-1137).
    let fast = matches!(spec.speed, Speed::Fast | Speed::Turbo);
    match spec.kind
    {
        DoorKind::OpenThenClose =>
        {
            (*door).direction = 1;
            (*door).topheight = P_FindLowestCeilingSurrounding(csec);
            (*door).topheight -= 4 * FRACUNIT;
            if (*door).topheight != (*sec).ceilingheight
            {
                S_StartSound(&(*sec).soundorg as *const [u8; 40] as *mut c_void, Sfx::Bdopn as c_int);
            }
            (*door).r#type = if fast { vld_genBlazeRaise } else { vld_genRaise };
        }
        DoorKind::OpenStay =>
        {
            (*door).direction = 1;
            (*door).topheight = P_FindLowestCeilingSurrounding(csec);
            (*door).topheight -= 4 * FRACUNIT;
            if (*door).topheight != (*sec).ceilingheight
            {
                S_StartSound(&(*sec).soundorg as *const [u8; 40] as *mut c_void, Sfx::Bdopn as c_int);
            }
            (*door).r#type = if fast { vld_genBlazeOpen } else { vld_genOpen };
        }
        DoorKind::CloseThenOpen =>
        {
            (*door).topheight = (*sec).ceilingheight;
            (*door).direction = -1;
            S_StartSound(&(*sec).soundorg as *const [u8; 40] as *mut c_void, Sfx::Dorcls as c_int);
            (*door).r#type = if fast { vld_genBlazeCdO } else { vld_genCdO };
        }
        DoorKind::CloseStay =>
        {
            (*door).topheight = P_FindLowestCeilingSurrounding(csec);
            (*door).topheight -= 4 * FRACUNIT;
            (*door).direction = -1;
            S_StartSound(&(*sec).soundorg as *const [u8; 40] as *mut c_void, Sfx::Dorcls as c_int);
            (*door).r#type = if fast { vld_genBlazeClose } else { vld_genClose };
        }
    }
    true
}

//* --- P_CanUnlockGenDoor (boom p_spec.c:784-920) --------------------------

//* The generalized locked-door messages (boom d_englsh.h:141-151) -- the
//* jff 02/05/98 card/skull-specific extensions beyond p_doors' vanilla
//* trio. Every message rides the shared `[STRINGS]` seam (`DEH_String`).
const PD_ANY: *mut c_char = c"Any key will open this door".as_ptr().cast_mut();
const PD_ALL3: *mut c_char = c"You need all three keys to open this door".as_ptr().cast_mut();
const PD_ALL6: *mut c_char = c"You need all six keys to open this door".as_ptr().cast_mut();
const PD_BLUEC: *mut c_char = c"You need a blue card to open this door".as_ptr().cast_mut();
const PD_REDC: *mut c_char = c"You need a red card to open this door".as_ptr().cast_mut();
const PD_YELLOWC: *mut c_char = c"You need a yellow card to open this door".as_ptr().cast_mut();
const PD_BLUES: *mut c_char = c"You need a blue skull to open this door".as_ptr().cast_mut();
const PD_REDS: *mut c_char = c"You need a red skull to open this door".as_ptr().cast_mut();
const PD_YELLOWS: *mut c_char = c"You need a yellow skull to open this door".as_ptr().cast_mut();
const PD_BLUEK: *mut c_char = c"You need a blue key to open this door".as_ptr().cast_mut();
const PD_REDK: *mut c_char = c"You need a red key to open this door".as_ptr().cast_mut();
const PD_YELLOWK: *mut c_char = c"You need a yellow key to open this door".as_ptr().cast_mut();

/// Whether `player` holds the keys generalized locked door `line`
/// requires; on refusal the player message is set and `sfx_oof` plays
/// at the player (`boom p_spec.c:784-920`).
///
/// # Safety
///
/// `line` must decode to a `LockedDoor` kind and `player` must be a
/// valid, non-null pointer.
pub unsafe extern "C" fn can_unlock_gen_door(line: *mut line_t, player: *mut PlayerT) -> bool
{
    let Some(gl) = genlin::decode((*line).special) else { return false; };
    let GenKind::LockedDoor(spec) = gl.kind else { return false; };

    let skulliscard = spec.keys_distinguished;
    let cards = (*player).cards;

    match spec.key
    {
        KeyKind::Any =>
        {
            if cards[it_redcard] == 0
                && cards[it_redskull] == 0
                && cards[it_bluecard] == 0
                && cards[it_blueskull] == 0
                && cards[it_yellowcard] == 0
                && cards[it_yellowskull] == 0
            {
                refuse(player, PD_ANY);
                return false;
            }
        }
        KeyKind::RedCard =>
        {
            if cards[it_redcard] == 0 && (!skulliscard || cards[it_redskull] == 0)
            {
                refuse(player, if skulliscard { PD_REDK } else { PD_REDC });
                return false;
            }
        }
        KeyKind::BlueCard =>
        {
            if cards[it_bluecard] == 0 && (!skulliscard || cards[it_blueskull] == 0)
            {
                refuse(player, if skulliscard { PD_BLUEK } else { PD_BLUEC });
                return false;
            }
        }
        KeyKind::YellowCard =>
        {
            if cards[it_yellowcard] == 0 && (!skulliscard || cards[it_yellowskull] == 0)
            {
                refuse(player, if skulliscard { PD_YELLOWK } else { PD_YELLOWC });
                return false;
            }
        }
        KeyKind::RedSkull =>
        {
            if cards[it_redskull] == 0 && (!skulliscard || cards[it_redcard] == 0)
            {
                refuse(player, if skulliscard { PD_REDK } else { PD_REDS });
                return false;
            }
        }
        KeyKind::BlueSkull =>
        {
            if cards[it_blueskull] == 0 && (!skulliscard || cards[it_bluecard] == 0)
            {
                refuse(player, if skulliscard { PD_BLUEK } else { PD_BLUES });
                return false;
            }
        }
        KeyKind::YellowSkull =>
        {
            if cards[it_yellowskull] == 0 && (!skulliscard || cards[it_yellowcard] == 0)
            {
                refuse(player, if skulliscard { PD_YELLOWK } else { PD_YELLOWS });
                return false;
            }
        }
        KeyKind::All =>
        {
            if !skulliscard
                && (cards[it_redcard] == 0
                    || cards[it_redskull] == 0
                    || cards[it_bluecard] == 0
                    || cards[it_blueskull] == 0
                    || cards[it_yellowcard] == 0
                    || cards[it_yellowskull] == 0)
            {
                refuse(player, PD_ALL6);
                return false;
            }
            if skulliscard
                && ((cards[it_redcard] == 0 && cards[it_redskull] == 0)
                    || (cards[it_bluecard] == 0 && cards[it_blueskull] == 0)
                    || (cards[it_yellowcard] == 0 && cards[it_yellowskull] == 0))
            {
                refuse(player, PD_ALL3);
                return false;
            }
        }
    }
    true
}

/// The shared refusal arm: message + the oof sound AT THE PLAYER (the
/// C's `S_StartSound(player->mo, sfx_oof)`, killough 3/20/98).
unsafe fn refuse(player: *mut PlayerT, msg: *mut c_char)
{
    (*player).message = DEH_String(msg);
    S_StartSound((*player).mo as *mut c_void, Sfx::Oof as c_int);
}
