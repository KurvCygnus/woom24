//! The spawn pair: `A_SpawnObject` (the generic offset/angle/
//! velocity spawner with its missile/bouncer target-tracer wiring)
//! and `A_MonsterProjectile` (the generic monster missile attack
//! with the finetangent pitch and the always-set tracer) -- the dsda
//! ports split out of the mbf21 campaign module (F10 per-mechanism
//! anatomy).

use std::os::raw::c_int;

use crate::doom::compat::queries::mbf21_codepointers;

use crate::doom::info::{MF_BOUNCES, MF_MISSILE, MobjInfo, NUMMOBJTYPES};

use crate::doom::m_fixed::{fixed_t, FixedMul};

use crate::doom::p_mobj::{P_SpawnMissile, P_SpawnMobj};

use crate::doom::p_telept::mobj_t;

use crate::doom::tables::{finecosine, finesine, ANG90, ANGLETOFINESHIFT};


use super::{deg_to_bam, deg_to_slope, state_args};

//* --- Batch 4: the spawn/attack five (landed half: rows 0-1) ---------------
//* `A_SpawnObject` / `A_MonsterProjectile` (dsda `p_enemy.c:3197-3316`,
//* spec.md:225-269). The attack triple stays pending -- see the module
//* doc's batch-4 note for the RNG-class and radius-attack blockers.
/// `A_SpawnObject` (dsda `p_enemy.c:3208-3265`), the generic spawner:
/// spawns the `args[0]` thing at the caller's position plus the
/// angle-rotated `args[2]/args[3]` xy offset and the plain `args[4]` z
/// offset, faces it along the caller's angle plus `args[1]` degrees
/// ([`deg_to_bam`]), sets the rotated `args[5]/args[6]` and the plain
/// `args[7]` velocity, and wires `target`/`tracer` when the spawnee is
/// a missile or bouncer (spec.md:236-241: copied from a missile/bouncer
/// spawner, monster-fired wiring otherwise). The reference's
/// dont-inherit-friendliness hack of A_Spawn is deliberately absent
/// (`p_enemy.c:3263-3265`).
///
/// # Safety
///
/// `actor` must be non-null with valid `info` and `state`; the zone
/// heap must be initialised (the shared spawn path runs inside it).
#[doc(alias = "A_SpawnObject")]
#[export_name = "A_SpawnObject"]
pub unsafe extern "C" fn action_spawn_object(actor: *mut mobj_t)
{
    if !mbf21_codepointers() || actor.is_null() { return; }

    let args = state_args(actor);

    // The reference's own inert arm (p_enemy.c:3213): an UNSET (zero)
    // type arg never spawns -- the row default leaves every state whose
    // patch never authored a type inert, exactly like the reference.
    if args[0] == 0 { return; }

    // ! The type arg is the deh numbering (1-based; the TI translation
    // is the identity on this tree's fixed table, `deh/apply.rs`
    // post-pass) and the reference subtracts the marker off with no
    // range check (p_enemy.c:3218 `type = args[0] - 1` -- an
    // out-of-table value is straight `mobjinfo[]` indexing UB there).
    // This port refuses the spawn for anything outside the table;
    // every in-table value is bit-exact.
    let type_ = (args[0] - 1) as c_int;

    if !(0..NUMMOBJTYPES as c_int).contains(&type_) { return; }

    let angle = args[1] as c_int;
    let ofs_x = args[2] as c_int;
    let ofs_y = args[3] as c_int;
    let ofs_z = args[4] as c_int;
    let vel_x = args[5] as c_int;
    let vel_y = args[6] as c_int;
    let vel_z = args[7] as c_int;

    // Calculate position offsets (p_enemy.c:3244-3247).
    let an = (*actor).angle.wrapping_add(deg_to_bam(angle));
    let fan = (an >> ANGLETOFINESHIFT) as usize;
    let cos = *finecosine.0.add(fan);
    let sin = finesine[fan];
    let dx  = FixedMul(ofs_x, cos) - FixedMul(ofs_y, sin);
    let dy  = FixedMul(ofs_x, sin) + FixedMul(ofs_y, cos);

    // Spawn it, yo (p_enemy.c:3250). The reference's null arm
    // (`if (!mo) return`) is structurally dead here: this tree's
    // `P_SpawnMobj` never returns null (PU_LEVEL `Z_Malloc`), so the
    // guard would be unreachable.
    let mo = P_SpawnMobj((*actor).x + dx, (*actor).y + dy, (*actor).z + ofs_z, type_);

    // Angle dangle (p_enemy.c:3253).
    (*mo).angle = an;

    // Set velocity (p_enemy.c:3256-3259).
    (*mo).momx = FixedMul(vel_x, cos) - FixedMul(vel_y, sin);
    (*mo).momy = FixedMul(vel_x, sin) + FixedMul(vel_y, cos);
    (*mo).momz = vel_z;

    // If spawned object is a missile, set target+tracer
    // (p_enemy.c:3261-3275). The reference routes both stores through
    // `P_SetTarget` (`p_tick.c:220-226`) -- a refcount bookkeeping
    // wrapper (`thinker.references`) this tree does not carry; on a
    // FRESH spawn both slots start null, so the store IS the whole
    // observable (the batch-1 field-write precedent).
    let missile = MF_MISSILE | MF_BOUNCES;

    if ((*((*mo).info as *mut MobjInfo)).flags & missile) != 0
    {
        // If spawner is also a missile, copy 'em...
        if ((*((*actor).info as *mut MobjInfo)).flags & missile) != 0
        {
            (*mo).target = (*actor).target;
            (*mo).tracer = (*actor).tracer;
        }
        // ...otherwise, set 'em as if a monster fired 'em.
        else
        {
            (*mo).target = actor;
            (*mo).tracer = (*actor).target;
        }
    }
}

/// `A_MonsterProjectile` (dsda `p_enemy.c:3276-3316`), the generic
/// monster projectile attack: faces the target, spawns the `args[0]`
/// missile via the shared [`P_SpawnMissile`], re-aims it by
/// `args[1]` degrees, tilts `momz` by the `args[2]` finetangent pitch
/// ([`deg_to_slope`], the developer annex's approximation mandate,
/// `developer_spec.md:255`), offsets the spawn position by `args[3]`
/// side-steps and `args[4]` z steps, and ALWAYS sets the spawnee's
/// `tracer` to the caller's target (spec.md:267 -- generic seeker
/// support).
///
/// # Safety
///
/// `actor` must be non-null with a non-null live `target`, valid `info`
/// and `state`; the zone heap must be initialised.
#[doc(alias = "A_MonsterProjectile")]
#[export_name = "A_MonsterProjectile"]
pub unsafe extern "C" fn action_monster_projectile(actor: *mut mobj_t)
{
    // The reference's guard order (p_enemy.c:3285): tier, target, then
    // the unset-type inert arm.
    if !mbf21_codepointers() || actor.is_null() || (*actor).target.is_null() { return; }

    let args = state_args(actor);

    if args[0] == 0 { return; }

    // ! Same deh-numbered type arg as [`action_spawn_object`]
    // (p_enemy.c:3294 `type = args[0] - 1`, no range check in the
    // reference) -- refuse the out-of-table spawn instead of indexing.
    let type_ = (args[0] - 1) as c_int;

    if !(0..NUMMOBJTYPES as c_int).contains(&type_) { return; }

    let angle = args[1] as c_int;
    let pitch       = args[2] as c_int;
    let spawnofs_xy = args[3] as c_int;
    let spawnofs_z  = args[4] as c_int;

    super::super::attacks::action_face_target(actor);

    let mo = P_SpawnMissile(actor, (*actor).target, type_);

    // The reference's null arm (p_enemy.c:3298) -- structurally dead on
    // this tree's spawn path (it never returns null).
    if mo.is_null() { return; }

    // Adjust angle (p_enemy.c:3300-3303): re-aim, then recompute xy
    // momentum from the missile's own speed at the NEW angle.
    (*mo).angle = (*mo).angle.wrapping_add(deg_to_bam(angle));

    let an = ((*mo).angle >> ANGLETOFINESHIFT) as usize;

    (*mo).momx = FixedMul((*((*mo).info as *mut MobjInfo)).speed as fixed_t, *finecosine.0.add(an));
    (*mo).momy = FixedMul((*((*mo).info as *mut MobjInfo)).speed as fixed_t, finesine[an]);

    // Adjust pitch (p_enemy.c:3305-3306), approximated via the
    // finetangent table -- the annex mandate quoted on [`deg_to_slope`].
    (*mo).momz += FixedMul((*((*mo).info as *mut MobjInfo)).speed as fixed_t, deg_to_slope(pitch));

    // Adjust position (p_enemy.c:3308-3312): the xy offset steps
    // SIDEWAYS relative to the CALLER's facing (angle - ANG90), the z
    // offset is plain units.
    let an = (((*actor).angle.wrapping_sub(ANG90)) >> ANGLETOFINESHIFT) as usize;

    (*mo).x += FixedMul(spawnofs_xy, *finecosine.0.add(an));
    (*mo).y += FixedMul(spawnofs_xy, finesine[an]);
    (*mo).z += spawnofs_z;

    // Always set the 'tracer' field, so this pointer can be used to
    // fire seeker missiles at will (p_enemy.c:3314-3315; the
    // P_SetTarget note on the spawner twin applies).
    (*mo).tracer = (*actor).target;
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------
#[cfg(test)]
mod tests
{
    use super::*;

    use super::super::fixed_to_angle;

    use super::super::test_support::{arm_args, boot_spawn_engine_once, mobj, World};

    use crate::doom::compat::complevel::{set_live_complevel, Complevel};

    use crate::doom::deh::mbf21::STATE_EXT;

    use crate::doom::info::{MT_BFG, MT_TROOP, S_VILE_HEAL1, states};

    use crate::doom::m_fixed::FRACUNIT;

    use crate::doom::p_setup::blocklinks;

    use crate::doom::tables::{finetangent, finecosine, finesine, ANG45, ANG90, ANGLETOFINESHIFT};

    /// A_SpawnObject's geometry (dsda p_enemy.c:3244-3259): a
    /// north-facing offset places the spawnee one forward-step along
    /// the actor's angle + args[1] degrees (90 here, exact via the
    /// division form), aims it, and sets the rotated xy velocity plus
    /// the plain z velocity.
    #[test]
    fn spawn_object_places_aims_and_propels_the_spawnee()
    {
        boot_spawn_engine_once();

        let _world = World::install();

        // The spawn path draws lastlook -- snapshot the cursors so the
        // sibling tests keep their chains.
        let prnd_before = unsafe { crate::doom::m_random::prndindex };
        let rnd_before = unsafe { crate::doom::m_random::rndindex };

        unsafe
        {
            let actor = mobj();
            (*actor).angle = 0; // facing east
            (*actor).x = 192 * FRACUNIT;
            (*actor).y = 192 * FRACUNIT;
            arm_args(
                actor,
                S_VILE_HEAL1,
                [
                    MT_TROOP as i64 + 1,   // deh number of the imp
                    90 * FRACUNIT as i64,  // 90 degrees left of the facing
                    16 * FRACUNIT as i64,  // forward offset
                    0,                     // side offset
                    8 * FRACUNIT as i64,   // z offset
                    2 * FRACUNIT as i64,   // forward velocity
                    0,                     // side velocity
                    -FRACUNIT as i64,      // z velocity
                ]
            );

            action_spawn_object(actor);

            // The spawnee joined cell (1,1) -- the actor sits mid-cell
            // with margin, because the vendor cos sample at the exact
            // quadrant is -25 (not 0), and a cell-edge actor would push
            // the spawn a block over.
            let mo = *blocklinks.offset(5) as *mut mobj_t;

            assert!(!mo.is_null(), "the spawnee exists");
            assert!(!std::ptr::eq(mo, actor), "it is a fresh thing, not the actor");
            assert_eq!((*mo).mobjtype, MT_TROOP, "the deh number decoded to the imp");
            // angle + 90 degrees; forward offsets rotate with it: the
            // 16-unit forward step lands due NORTH of the actor.
            assert_eq!((*mo).angle, ANG90);
            let fan = (ANG90 >> ANGLETOFINESHIFT) as usize;
            assert_eq!((*mo).x, 192 * FRACUNIT + FixedMul(16 * FRACUNIT, *finecosine.0.add(fan)));
            assert_eq!((*mo).y, 192 * FRACUNIT + FixedMul(16 * FRACUNIT, finesine[fan]));
            assert_eq!((*mo).z, 8 * FRACUNIT, "the z offset is plain units");
            // Velocity rotates the same way.
            assert_eq!((*mo).momx, FixedMul(2 * FRACUNIT, *finecosine.0.add(fan)));
            assert_eq!((*mo).momy, FixedMul(2 * FRACUNIT, finesine[fan]));
            assert_eq!((*mo).momz, -FRACUNIT);
            // The imp is not a missile: no target/tracer wiring.
            assert!((*mo).target.is_null() && (*mo).tracer.is_null());
        }

        unsafe
        {
            crate::doom::m_random::prndindex = prnd_before;
            crate::doom::m_random::rndindex = rnd_before;
        }
    }

    /// A_SpawnObject's missile wiring (dsda p_enemy.c:3261-3275): a
    /// missile spawnee of a NON-missile actor gets the monster-fired
    /// pointers (target = the actor, tracer = the actor's target); a
    /// missile SPOWNER copies its own pair. The zero type arg stays
    /// inert (the reference's own guard, p_enemy.c:3213).
    #[test]
    fn spawn_object_wires_missile_target_tracer_both_arms()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        let prnd_before = unsafe { crate::doom::m_random::prndindex };
        let rnd_before = unsafe { crate::doom::m_random::rndindex };

        unsafe
        {
            let actor = mobj();
            let mark = mobj();
            let rides = mobj();
            (*actor).target = mark;
            (*actor).tracer = rides;
            arm_args(
                actor,
                S_VILE_HEAL1,
                [MT_BFG as i64 + 1, 0, 0, 0, 0, 0, 0, 0] // the BFG ball is a missile
            );

            // Monster-fired wiring. The BFG ball is MF_NOBLOCKMAP, so
            // the spawnee is read as the freshest thinker.
            action_spawn_object(actor);

            let mo = crate::doom::p_tick::thinkercap.prev as *mut mobj_t;

            assert!(!mo.is_null() && !std::ptr::eq(mo, actor));
            assert_eq!((*mo).target, actor, "the spawner becomes the target");
            assert_eq!((*mo).tracer, mark, "the spawner's target becomes the tracer");

            // Missile-spawner copy wiring: the fabricated actor's info
            // record carries MF_MISSILE this round (the info pointer is
            // the rich MobjInfo allocation behind the mirror alias).
            (*((*actor).info as *mut MobjInfo)).flags = MF_MISSILE;
            action_spawn_object(actor);

            let mo2 = crate::doom::p_tick::thinkercap.prev as *mut mobj_t;

            assert!(!mo2.is_null() && !std::ptr::eq(mo2, mo), "the second spawnee exists");
            assert_eq!((*mo2).target, mark, "the missile spawner's target copies");
            assert_eq!((*mo2).tracer, rides, "the missile spawner's tracer copies");

            // Zero type arg: inert, no spawn (no lastlook draw).
            arm_args(actor, S_VILE_HEAL1, [0, 0, 0, 0, 0, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_spawn_object(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after, before, "the zero-type arm never spawns");
        }

        unsafe
        {
            crate::doom::m_random::prndindex = prnd_before;
            crate::doom::m_random::rndindex = rnd_before;
        }

        let _ = &mut world;
    }

    /// A_SpawnObject's guards: an out-of-table type arg is reference UB
    /// (p_enemy.c:3218 indexes mobjinfo unchecked) and is refused here;
    /// below the tier the body no-ops even with a valid type; a null
    /// actor is the safe no-op.
    #[test]
    fn spawn_object_guards_the_type_arg_and_the_tier()
    {
        boot_spawn_engine_once();

        let _world = World::install();

        let prnd_before = unsafe { crate::doom::m_random::prndindex };
        let rnd_before = unsafe { crate::doom::m_random::rndindex };

        unsafe
        {
            // Past the table (deh number NUMMOBJTYPES+1 -> index
            // NUMMOBJTYPES) and negative (the patch wrote -1).
            for bad in [NUMMOBJTYPES as i64 + 1, -1]
            {
                let actor = mobj();
                arm_args(actor, S_VILE_HEAL1, [bad, 0, 0, 0, 0, 0, 0, 0]);
                let before = crate::doom::m_random::rndindex;
                action_spawn_object(actor);
                let after = crate::doom::m_random::rndindex;
                assert_eq!(
                    after,
                    before,
                    "the out-of-table type {bad} never spawns"
                );
            }
        }

        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            let actor = mobj();
            arm_args(actor, S_VILE_HEAL1, [MT_TROOP as i64 + 1, 0, 0, 0, 0, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_spawn_object(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after, before, "below the tier: no spawn");
            action_spawn_object(std::ptr::null_mut());
        }

        unsafe
        {
            crate::doom::m_random::prndindex = prnd_before;
            crate::doom::m_random::rndindex = rnd_before;
        }
    }

    /// A_MonsterProjectile end to end (dsda p_enemy.c:3285-3315): the
    /// shared P_SpawnMissile launch, the finetangent pitch tilt
    /// (developer_spec.md:255 -- the approximation, not true 3D), the
    /// sideways offset measured from the CALLER's facing (angle -
    /// ANG90), and the always-set tracer.
    #[test]
    fn monster_projectile_flies_with_the_finetangent_pitch()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        let prnd_before = unsafe { crate::doom::m_random::prndindex };
        let rnd_before = unsafe { crate::doom::m_random::rndindex };

        unsafe
        {
            // A real room height: the launch probe (check_missile_spawn)
            // height-checks against the fabricated sector, whose zeroed
            // ceiling would explode the missile on the spot.
            world._sector_box[0].ceilingheight = 128 * FRACUNIT;
            let actor = mobj();
            let target = mobj();
            (*target).x = 1000 * FRACUNIT; // due east of the actor
            (*actor).target = target;
            // args: BFG ball, no re-aim, 1 fixed degree of pitch,
            // 8 units of side offset, 5 units of z offset.
            arm_args(
                actor,
                S_VILE_HEAL1,
                [MT_BFG as i64 + 1, 0, FRACUNIT as i64, 8 * FRACUNIT as i64, 5 * FRACUNIT as i64, 0, 0, 0]
            );

            action_monster_projectile(actor);

            // The missile is the FRESHEST thinker (P_AddThinker appends
            // at the cap's tail; the BFG ball is MF_NOBLOCKMAP, so it
            // never joins the blockmap cells).
            let mo = crate::doom::p_tick::thinkercap.prev as *mut mobj_t;

            assert!(!mo.is_null() && !std::ptr::eq(mo, actor));
            assert_eq!((*actor).angle, 0, "A_FaceTarget squared up");
            assert_eq!((*mo).mobjtype, MT_BFG);
            assert_eq!((*mo).target, actor, "the shared spawner credits the actor");
            assert_eq!((*mo).tracer, target, "the tracer is ALWAYS the caller's target");

            // No re-aim: the launch angle stands (R_PointToAngle2 at a
            // due-east target is 0), and the body recomputed xy momentum
            // from the missile's OWN info speed at that angle. The
            // vendor fine-table samples ride along (sin[0] = 25,
            // cos[0] = 65535 -- the tables carry no exact-0/peak
            // sample).
            let speed = (*((*mo).info as *mut MobjInfo)).speed as fixed_t;
            assert_eq!((*mo).angle, 0);
            assert_eq!((*mo).momx, FixedMul(speed, *finecosine.0.add(0)));
            assert_eq!((*mo).momy, FixedMul(speed, finesine[0]));

            // The pitch: momz = launch momz (0, level shot) plus
            // speed * finetangent[(ANG90 - 1 degree BAM) >> shift] --
            // the annex approximation.
            let pitch_idx =
                ((ANG90 as c_int - fixed_to_angle(FRACUNIT) as c_int) >> ANGLETOFINESHIFT) as usize;
            assert_eq!((*mo).momz, FixedMul(speed, finetangent[pitch_idx]));

            // The xy offset steps SIDEWAYS from the caller's facing
            // (angle - ANG90), after check_missile_spawn's half-momentum
            // probe advance.
            let side = ((0u32.wrapping_sub(ANG90)) >> ANGLETOFINESHIFT) as usize;
            assert_eq!(
                (*mo).x,
                (FixedMul(speed, *finecosine.0.add(0)) >> 1) +
                    FixedMul(8 * FRACUNIT, *finecosine.0.add(side)),
                "the sideways offset runs along the caller's angle - ANG90"
            );
            assert_eq!(
                (*mo).y,
                (FixedMul(speed, finesine[0]) >> 1) + FixedMul(8 * FRACUNIT, finesine[side])
            );
            assert_eq!((*mo).z, 32 * FRACUNIT + 5 * FRACUNIT, "the z offset is plain units");
        }

        unsafe
        {
            crate::doom::m_random::prndindex = prnd_before;
            crate::doom::m_random::rndindex = rnd_before;
        }

        let _ = &mut world;
    }

    /// A_MonsterProjectile's re-aim and guards: args[1] degrees rotate
    /// the missile's angle AND recompute its xy momentum at the new
    /// angle (p_enemy.c:3300-3303); the null-target arm, the zero-type
    /// inert arm and the out-of-table type all refuse before any spawn;
    /// below the tier the body no-ops.
    #[test]
    fn monster_projectile_reaims_and_guards()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        let prnd_before = unsafe { crate::doom::m_random::prndindex };
        let rnd_before = unsafe { crate::doom::m_random::rndindex };

        unsafe
        {
            // The launch probe needs a room (see the flight test).
            world._sector_box[0].ceilingheight = 128 * FRACUNIT;
            let actor = mobj();
            let target = mobj();
            (*target).x = 1000 * FRACUNIT;
            (*actor).target = target;

            // Null target: the reference's own guard (p_enemy.c:3285).
            (*actor).target = std::ptr::null_mut();
            arm_args(
                actor,
                S_VILE_HEAL1,
                [MT_BFG as i64 + 1, 45 * FRACUNIT as i64, 0, 0, 0, 0, 0, 0]
            );
            let before = crate::doom::m_random::rndindex;
            action_monster_projectile(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after, before, "null target: no launch");

            // Zero type: the inert arm.
            (*actor).target = target;
            arm_args(actor, S_VILE_HEAL1, [0, 0, 0, 0, 0, 0, 0, 0]);
            action_monster_projectile(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after, before, "zero type: no launch");

            // Out-of-table type: the UB pocket refused.
            arm_args(actor, S_VILE_HEAL1, [NUMMOBJTYPES as i64 + 1, 0, 0, 0, 0, 0, 0, 0]);
            action_monster_projectile(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after, before, "bad type: no launch");

            // The re-aim: face east, fire 45 degrees left, momentum
            // recomputed from the MISSILE's speed at the new angle.
            arm_args(
                actor,
                S_VILE_HEAL1,
                [MT_BFG as i64 + 1, 45 * FRACUNIT as i64, 0, 0, 0, 0, 0, 0]
            );
            action_monster_projectile(actor);

            // The freshest thinker is this launch (the cap's tail;
            // NOBLOCKMAP: no blockmap head to read).
            let mo = crate::doom::p_tick::thinkercap.prev as *mut mobj_t;

            assert!(!mo.is_null());
            assert_eq!((*mo).angle, ANG45, "45 degrees via the exact division form");
            let an = (ANG45 >> ANGLETOFINESHIFT) as usize;
            let speed = (*((*mo).info as *mut MobjInfo)).speed as fixed_t;
            assert_eq!((*mo).momx, FixedMul(speed, *finecosine.0.add(an)));
            assert_eq!((*mo).momy, FixedMul(speed, finesine[an]));
        }

        set_live_complevel(Complevel::Vanilla);

        unsafe
        {
            let actor = mobj();
            let target = mobj();
            (*target).x = 1000 * FRACUNIT;
            (*actor).target = target;
            arm_args(actor, S_VILE_HEAL1, [MT_BFG as i64 + 1, 0, 0, 0, 0, 0, 0, 0]);
            let before = crate::doom::m_random::rndindex;
            action_monster_projectile(actor);
            let after = crate::doom::m_random::rndindex;
            assert_eq!(after, before, "below the tier: no launch");
        }

        unsafe
        {
            crate::doom::m_random::prndindex = prnd_before;
            crate::doom::m_random::rndindex = rnd_before;
        }

        let _ = &mut world;
    }

    /// THE TI-arg translation pin, end to end: a real patch writes the
    /// deh NUMBER (imp = 12, 1-based) through `Args1`, the post-pass
    /// leaves it verbatim (the identity translation on this tree's
    /// fixed table, `deh/apply.rs`), resolution lands the row-0 body,
    /// and the body's `args[0] - 1` spawns exactly the imp -- patch
    /// deh-num to spawned type with no intermediate renumbering.
    #[test]
    fn ti_arg_translation_end_to_end_spawn_the_patched_type()
    {
        boot_spawn_engine_once();

        let mut world = World::install();

        let prnd_before = unsafe { crate::doom::m_random::prndindex };
        let rnd_before = unsafe { crate::doom::m_random::rndindex };

        let patch = b"Frame 6\nArgs1 = 12\n\n[CODEPTR]\nFRAME 6 = A_SpawnObject\n";
        let doc = crate::doom::deh::parse_document("ti-e2e", patch);

        assert!(
            doc.mutations.iter().all(|m| !matches!(m, crate::doom::deh::DehMutation::Unknown(_))),
            "the mbf21 patch fell into the raw capture"
        );
        crate::doom::deh::apply_document(&doc, false, &mut |_file, _notext| false);
        crate::doom::deh::apply::post_process_deh();

        unsafe
        {
            // Resolution landed the row-0 body at apply time, tier-blind.
            let row = &crate::doom::deh::mbf21::MBF21_BEXPTRS[0];
            let body: Option<unsafe extern "C" fn()> = std::mem::transmute(row.action);
            assert!(
                std::ptr::fn_addr_eq(
                    std::ptr::addr_of!(states[6].action).read().unwrap(),
                    body.unwrap()
                ),
                "FRAME 6 resolved to the A_SpawnObject body"
            );
            // The identity translation: the deh number rides verbatim.
            assert_eq!(STATE_EXT[6].args[0], 12, "the deh number is untranslated");

            let actor = mobj();
            (*actor).state = std::ptr::addr_of!(states[6]) as *mut crate::doom::p_telept::state_t;
            action_spawn_object(actor);

            let mo = std::ptr::addr_of!(*blocklinks).read() as *mut mobj_t;

            assert_eq!((*mo).mobjtype, MT_TROOP, "deh 12 - 1 = the imp index");
        }

        unsafe
        {
            crate::doom::m_random::prndindex = prnd_before;
            crate::doom::m_random::rndindex = rnd_before;
        }

        let _ = &mut world;
    }
}
