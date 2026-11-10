//! The capability vocabulary: one variant per behavior difference between
//! tiers. F2-M2 added the first variant (limit removal); `profiles.rs`
//! answers it per tier, and the matrix test in `mod.rs` pins every tier's
//! decision. Vanilla's profile stays empty (the capability is defined but
//! not enabled at this tier); the Boom row answers the F2-M3 set.
//!
//! ## The F2-M3-T3 behavior branches (annex §3.4 table)
//!
//! Two flag families: `[BoomEngine]` variants gate Boom's
//! `demo_compatibility` sites (always on at the Boom tier -- Boom-format
//! demos force that flag false, `boom g_game.c:1993`), and `[G]` variants
//! gate Boom's `compatibility`-byte sites (the demo header's byte 7; the
//! query additionally reads `boom_bug_compat()`). Vanilla's arm of every
//! query is the current code; the Boom arm cites its reference line in
//! the query doc.
//!
//! ## The F2-M4-T3 MBF branches
//!
//! The `Mbf*` variants gate MBF-tier behavior. `MbfCompVector` plus the
//! knob capabilities (`MbfDogs`, `MbfDogJump`, `MbfAiOptions`) key the
//! gate-C queries, which read the demo-latched comp[32] vector and AI
//! knob bytes (`queries.rs` carries the Boom-two-boolean layering
//! verdict). The remaining `Mbf*` variants (friends, engine fixes,
//! door-stuck) land with their F2-M4-T4/T5 consumer sites.

/// One behavior capability that tiers may disagree on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Feature
{
    /// Logical engine limits read the `compat::limits` queries instead of
    /// the hardcoded caps; the Boom profile returns the removed values --
    /// the pool-growth activations are F2-M3-T4. Vanilla keeps every cap
    /// (visplane HOM, plats `I_Error`, the spechit store bound + trample):
    /// vanilla demo synchronization requires them.
    LimitRemoval,
    /// The killough per-class RNG drives simulation draws: Boom's seeded
    /// LCG set (49 frozen classes + `pr_misc` + `pr_all_in_one`,
    /// `boom m_random.c:73-133`) replaces the vanilla rndtable walk, each
    /// call site drawing from its Boom RNG class. Vanilla keeps the
    /// `dtmc::random_advance` rndtable path byte-identical -- the whole
    /// golden suite pins it (F2-M3-T2; the callsite classification is the
    /// task report's completeness table).
    BoomRng,
    /// [BoomEngine] Sector-height changes propagate through a periphery
    /// scan of the sector's touching-thing list instead of the vanilla
    /// blockmap sweep (`boom p_map.c:1644-1681` `P_CheckSector`), which
    /// changes crusher damage order/timing. The faithful arm needs Boom's
    /// msecnode `touching_thinglist` infrastructure (p_map.c:1690-1900 +
    /// `mobj_t`/`sector_t` fields) -- the branch is deferred behind the
    /// documented desync window until that port lands (F2-M3-T3 report).
    BoomSectorCheck,
    /// [BoomEngine] The blockmap linedef scan skips the leading 0
    /// delimiter (`boom p_maputl.c:385-390`); vanilla reads it as linedef
    /// 0 once per `validcount` pass. Boom demos rely on the skip.
    BoomBlockmapSkip,
    /// [BoomEngine] Sky-wall hits do not stop the trace by sky-wall
    /// presence alone: hitscan puffs stop only when the impact z is above
    /// the back sector's ceiling (`boom p_map.c:1229-1230`), and sky-backed
    /// missiles vanish only above it too (`boom p_mobj.c:213-221`).
    /// Vanilla stops on the sky ceilingpic alone.
    BoomSkyHit,
    /// [BoomEngine] Use traversals continue past linedefs carrying
    /// `ML_PASSUSE` (0x0200) instead of stopping on the first special
    /// (`boom p_map.c:1384-1388`).
    BoomPassUse,
    /// [BoomEngine] `P_HitSlideLine`'s diagonal-wall projection adds 10 to
    /// the move angle before computing `deltaangle`, killough 3/2/98 --
    /// "prevents sudden path reversal due to rounding error"
    /// (`boom p_map.c:1048-1052`, `mbf p_map.c:1083-1086`). The upstream
    /// gate is `!demo_compatibility`: live for every Boom-format demo
    /// (the flag is forced false there, `boom g_game.c:1993`), off at the
    /// vanilla tier. The increment can cross a `finecosine` bin boundary,
    /// so a Boom demo whose player slides along a DIAGONAL wall replays a
    /// different projected momentum -- the F2-M4-T5 ledgered Boom-era
    /// delta, landed F3-B (task 3).
    BoomSlideRound,
    /// [G] `twoSided`/`getNextSector` answer true two-sidedness (real
    /// sidedefs / backsector identity) instead of the `ML_TWOSIDED` flag
    /// (`boom p_spec.c:226-263`). Every surrounding sweep inherits the
    /// fix through these two queries.
    BoomTrueTwoSided,
    /// [G] Height-overflow-safe finder initial values and targets:
    /// `P_FindHighestFloorSurrounding` starts at -32000
    /// (`boom p_spec.c:313-316`), `P_FindLowestCeilingSurrounding` at
    /// 32000 (`:470-474`), `P_FindHighestCeilingSurrounding` at -32000
    /// (`:505-509`), the shortest-texture finders start at
    /// 32000 << FRACBITS (`:543-544`, `:582-586`), and `raiseToTexture`
    /// clamps its target to 32000 << FRACBITS with the texture-0 scan
    /// fix (`boom p_floor.c:555-604`). The upstream gate is the
    /// `compatibility` BYTE everywhere (`boom g_game.c:1993-1994` latches
    /// it from the demo header), which the generalized movers at the
    /// Boom tier reach through the shortest-texture sentinels too.
    BoomHeightInits,
    /// [G] Archvile resurrects restore the corpse's `info->height` and
    /// `info->radius` (the Ghost-monster fix) instead of the vanilla
    /// `height <<= 2` probe and leave-behind (`boom p_enemy.c:980-992,
    /// 1054-1062`).
    BoomVileGhostFix,
    /// [G] The Pain Elemental's 20-skull census is skipped: skulls spawn
    /// regardless of the count already on the level
    /// (`boom p_enemy.c:1290-1308`).
    BoomPainSkulls,
    /// [G] Lost Soul spawn checks the line between shooter and spawn spot
    /// (`Check_Sides`) and kills out-of-bounds spawns instead of the
    /// vanilla `P_TryMove` fallback (`boom p_enemy.c:1323-1345`).
    BoomSkullWall,
    /// [G] Doors: the double-closing sound of blazing doors is removed
    /// (`boom p_doors.c:143`) and tagged manual doors drive their tagged
    /// sectors' lights at open/close completion (`boom p_doors.c:172-191,
    /// 251-273`).
    BoomDoorLight,
    /// [G] God mode is 100%: the `CF_GODMODE` cheat blocks any damage,
    /// not just damage < 1000 (`boom p_inter.c:754-759`), and the
    /// death-exit sector (special 11) stops stripping the cheat (`boom
    /// p_spec.c:2196-2200` -- the strip runs only under Boom's
    /// `compatibility` switch, byte 1).
    BoomGodMode,
    /// The lost-soul floor bounce sits BEFORE the `momz < 0` zero arm in
    /// `P_ZMovement`: Boom 2.02 carries the fixed placement unconditionally
    /// (`boom p_mobj.c:346-347`, where the bounce can actually fire) and
    /// MBF inherits it; dsda selects the same answer through
    /// `comp[comp_soul]` (`p_mobj.c:941-951` -- comp_soul is 0 at the Boom
    /// tier, so the fixed arm always fires). Vanilla keeps the
    /// gameversion-dependent placement (the v1.9 post-zero bug shape vs the
    /// 1.10 pre-zero fix), which is the consumer's own gate.
    BoomSoulFix,
    /// The sight ray runs through the killough blockmap path traverse
    /// (`P_SightPathTraverse`, prboom-era `p_sight.c:257-373`) instead of
    /// the vanilla BSP walk (`P_CrossBSPNode`). Boom 2.02 itself still
    /// walks the BSP, but the matured oracle (and the reference demo
    /// recordings) run the path traverse at every complevel, so the
    /// algorithm is demo-visible; vanilla keeps the BSP walk.
    BoomPrBoomSight,
    /// Tier-keyed (dsda `comp_floors` fix level 7: byte-INDEPENDENT --
    /// both references agree the clamp is on for the whole Boom tier,
    /// annex §3.2). Moving floors clamp against the sector's ceiling and
    /// ceilings against the floor (`boom p_floor.c:106-112, 150-157`), a
    /// lowering floor no longer stops on things (`:85-102`), and a
    /// raising floor always restores before reporting `crushed`
    /// (`:126-142`). The `P_CheckSector` swap inside these arms is
    /// [`Feature::BoomSectorCheck`]'s deferred window.
    BoomFloorClamp,
    /// [G] A monster whose move is blocked by a usable door special may
    /// retry: the use-triggered door opens and `P_Move` succeeds with a
    /// 3-of-4 `pr_trywalk` draw instead of failing outright
    /// (`boom p_enemy.c:271`; the draw only fires when the retry arm is
    /// live -- RNG class table D row 1). Vanilla returns the bare `good`
    /// flag.
    BoomDoorStuck,
    /// [G] Stair builders increment the step height only for steps that
    /// are actually started (after the busy check, not before it) --
    /// Boom's `compatibility`-byte arm (`boom p_floor.c:782-790`).
    /// Vanilla increments before the busy check, so a skipped step
    /// double-steps the whole rest of the stair.
    BoomStairs,
    /// [BoomEngine] Stair builders initialize the thinker's `crush`
    /// field from the stair type (`boom p_floor.c:739-745, 807`;
    /// `build8` -> false, `turbo16` -> true). The upstream gate is
    /// `demo_compatibility` -- byte-INDEPENDENT (always false at the
    /// Boom tier, `boom g_game.c:1993`), unlike the stepsize order that
    /// stays on [`Feature::BoomStairs`]. Vanilla leaves `crush`
    /// uninitialized at this site.
    BoomStairCrush,
    /// [G] Zero-tag lines are restricted: walkover/use/shoot dispatch
    /// refuses lines with tag 0 unless their special is on the
    /// zero-tag-allowed list (`boom p_spec.c:964-1023`, call sites
    /// `p_spec.c:1232`, `:2091`, `p_switch.c:359`). Vanilla lets tag-0
    /// lines dispatch onto sector 0.
    BoomZeroTags,
    /// [BoomEngine] Sector busy checks classify by thinker class
    /// (`floordata`/`ceilingdata`/`lightingdata`,
    /// `boom p_spec.c:933-953`) instead of vanilla's single
    /// `specialdata` any-thinker pointer. The faithful arm needs Boom's
    /// sector_t pointer split -- the branch is deferred behind the
    /// documented desync window until that reform lands (F2-M3-T3
    /// report); the capability reserves the name.
    BoomSectorActive,
    /// [BoomEngine] `P_CheckAmmo` does not switch weapons when out of
    /// ammo: `pendingweapon` stays untouched and the weapon-lowering
    /// psprite is not started (`boom p_pspr.c:250-262`); the switch
    /// belongs to `G_BuildTiccmd` (recording-side, not simulated during
    /// playback). Vanilla switches here and now.
    BoomCheckAmmoNoSwitch,
    /// [BoomEngine] Nightmare/fast-parm state halving skips `tics == 1`
    /// states (1 -> 0 would spin cycles) instead of halving blindly
    /// (`boom g_game.c:1636-1646`).
    BoomFastParms,
    /// [BoomEngine] The finale accelerates on attack/use presses
    /// (`WI_checkForAccelerate`) and the text scroll speed follows
    /// `Get_TextSpeed()` (NEWTEXTSPEED after acceleration) instead of the
    /// vanilla constant rate and button-skip
    /// (`boom f_finale.c:229-234, 245-287`). The gate arms F_Ticker's
    /// poll of the shared accelerate surface -- the flag + poll are
    /// Boom globals defined in wi_stuff (`boom wi_stuff.c:296, 1645`),
    /// unified there in F3-B item 6 -- while wi_stuff's own ticker
    /// caller (`boom wi_stuff.c:1697`) is the vanilla call site and
    /// stays unconditional at every tier.
    BoomFinale,
    /// [BoomEngine] The variable-friction engine (phares 3/98): linedef
    /// type 223 computes a friction/movefactor pair from its length
    /// (`boom p_spec.c:2873-2899`) and drives the per-sector
    /// `T_Friction` thinkers (`:2823-2845`) whose values reach the
    /// movement code through the thing friction fields -- the XY
    /// deceleration arm (`boom p_mobj.c:275-294`, the phares 9/10/98
    /// "did you go anywhere" wall-stuck probe), `P_GetMoveFactor`'s
    /// player-thrust multiplier (`boom p_map.c:128-170`), the ice bob
    /// sub-clamp (`boom p_user.c:97-104`) and the icy-slide bounce
    /// (`boom p_map.c:792-800`). Runtime-gated by DATA everywhere the
    /// reference gates it: the demo header's `variable_friction` option
    /// byte plus the `compatibility` byte / `boom_bug_compat` state -- a
    /// demo recorded with the byte off (and every vanilla session, which
    /// has no options block at all) keeps the frozen vanilla arms. MBF's
    /// sector-value model (killough 8/28/98 -- `P_GetFriction`/`P_GetMoveFactor`,
    /// `mbf p_map.c:134-200`, `mbf p_spec.c:2739-2796`) replaces the
    /// thinker arm at demo version 203 and rides
    /// [`Feature::MbfEngineFixes`] for the 203-only shapes.
    BoomFriction,
    /// [BoomEngine, LIVE] Generalized line specials (Boom's
    /// `P_GenLine`/`genlin` family): the decode (`compat::genlin`, item
    /// 1a) and the dispatch (`doom::p_genlin`, item 1b) are ported; the
    /// query `generalized_specials()` gates the walk/use/shoot ladders
    /// exactly where the reference gates on `!demo_compatibility`
    /// (`boom p_spec.c:1115`, `:1979`, `p_switch.c:231`). The F2-M3-T5
    /// desync window is closed at the line-special surface (residuals
    /// in compat/mod.rs).
    GeneralizedSpecials,
    /// MBF's RNG extension (F2-M4-T2): the 12 appended classes
    /// `pr_opendoor`..`pr_defect` widen the frozen Boom enum 50 -> 62
    /// (`mbf m_random.h:110-121`; `pr_targetsearch`/`pr_threshold` are
    /// reserved -- no reference call site), and the demo-insurance
    /// shuffle's tic anchor switches from `levelstarttic` to killough's
    /// `basetic` (`mbf m_random.c:112-115`). Purely additive at the seed
    /// chain: `M_ClearRandom`'s `rngseed*2+1; *= 69069` loop just runs 12
    /// steps further (`mbf m_random.c:127-134`), so every Boom-tier
    /// sequence is byte-identical -- the prefix-stability pin in
    /// `m_random/boom.rs` is the proof. The class consumers (the
    /// friend/enemy AI draws) land F2-M4-T4.
    MbfRngClasses,
    /// MBF's demo-carried comp[32] vector (F2-M4-T3): the 19 named flags
    /// (`mbf doomstat.h:92-113`) plus 13 reserved slots, latched from the
    /// v203 options block (block offsets [26..58], `mbf g_game.c:2208-2212`)
    /// and read ONLY through the per-bit gate-C queries -- the vector is
    /// demo DATA (`compat::demo::mbf_comp`), never 32 Complevel variants
    /// (report §3.8). MBF's default row is all zero, reproducing exactly
    /// the Boom byte-0 arms the M3 branch sites already ship; an MBF demo
    /// may flip any flag per demo.
    MbfCompVector,
    /// MBF's helper-dog spawn knob (F2-M4-T3): the `dogs` options byte
    /// (`mbf g_game.c:2173`) -- dogs spawn at player starts 2..dogs+1
    /// with `players[].secretcount` as the one-per-player marker (`mbf
    /// p_mobj.c:982-989`, a dtmc-pinned surface). The spawn site is
    /// F2-M4-T4; the `dogs_allowed()` query reads the knob byte.
    MbfDogs,
    /// MBF's dog ledge-jump knob (F2-M4-T3): the `dog_jumping` options
    /// byte (`mbf g_game.c:2201`) -- dogs jump down ledges onto a close
    /// target, `dropoff = 2` within 144 units on `pr_dropoff < 235`
    /// (`mbf p_enemy.c:447-457`). The chase site is F2-M4-T4; the
    /// `dog_jumping()` query reads the knob byte.
    MbfDogJump,
    /// MBF's AI option knobs (F2-M4-T3): monster backing, hazard
    /// avoidance, sector friction, friend help, dropoff climb symmetry
    /// (`monkeys`), infighting and the distfriend keep-distance -- the
    /// knob bytes of the v203 options block (report §3.3). Each knob's
    /// branch consumes a distinct RNG class (report §3.5); the p_enemy
    /// sites land F2-M4-T4 behind this capability, keyed by the
    /// `monsters_back_out()` / `avoid_hazards()` / `monsters_obey_friction()`
    /// / `help_friends()` / `monkeys()` / `infighting_style()` /
    /// `friend_distance()` gate-C queries.
    MbfAiOptions,
    /// MBF's friend/enemy infrastructure (F2-M4-T4): the `MF_FRIEND`
    /// mobj flag (`mbf p_mobj.h:203`) with its lifecycle (players always
    /// friends at 203, old-demo clears, `MTF_FRIEND` mapthing transfer
    /// `mbf p_mobj.c:1066-1075`, resurrection/spawn inheritance), the
    /// friend/enemy class threads of the thinker traversal (`mbf
    /// p_tick.h:48-53` `th_friends`/`th_enemies`, `mbf p_tick.c:77-98`
    /// `P_UpdateThinker`), and the MBF target search that walks them
    /// (`PIT_FindTarget` / `P_LookForMonsters` / `P_LookForTargets` /
    /// `P_HelpFriend`, mbf p_enemy.c:729-981). The chase-side consumers
    /// (the restructured `A_Look`/`A_Chase`/`P_NewChaseDir` and the AI
    /// knob draws) land in the same task behind this capability and
    /// [`Feature::MbfAiOptions`].
    MbfFriends,
    /// The unconditional MBF-tier engine fixes (F2-M4-T5, report §3.6):
    /// the archvile fog y-coordinate fix (`mbf p_enemy.c:1713-1716` --
    /// the vanilla pass writes the target's x for the y argument, the
    /// catalog's fire-coordinate bug), the player unstick (`tmunstuck`,
    /// `mbf p_map.c:647-650` plus the three escape arms in
    /// `PIT_CheckLine`/`try_move`), the split large-move `P_TryMove`
    /// (`mbf p_mobj.c:181` -- large NEGATIVE displacements sub-step
    /// too, the Mancubus fireball through-wall fix) and the icy-slide
    /// proximity threshold (`mbf p_map.c:1000-1010` -- at 203 the icy
    /// bounce requires a momentum above `4*FRACUNIT`, Boom's arm is the
    /// compatibility byte). Vanilla/Boom keep their byte-identical arms
    /// at every site; the icy floor's friction reads are the T_Friction
    /// window stubs (the icy arms are provably unreached until that
    /// subsystem lands).
    MbfEngineFixes,
    /// MBF's door-stuck retry coin (F2-M4-T5): `P_Move`'s spechit tail
    /// answers `good && (comp[comp_doorstuck] || ((pr_opendoor >= 230)
    /// ^ (good & 1)))` with the blocking-line bit classification (`mbf
    /// p_enemy.c:408-417`), replacing Boom's `pr_trywalk & 3` arm
    /// (`boom p_enemy.c:271`) at this tier; `comp_doorstuck` set
    /// restores the bare-`good` vanilla answer (the handoff row
    /// `door_stuck -> comp_doorstuck (13)`). The draw is T2's
    /// `pr_opendoor` class -- its first consumer. Vanilla/Boom arms
    /// untouched.
    MbfDoorStuck,
    /// The MBF-era DeHacked codepointer family (F3-C C3-T7c3): the base
    /// `deh_bexptrs[]` rows past vanilla's `A_BrainExplode` -- killough's
    /// `A_Detonate`/`A_Mushroom` and the 11/98 batch -- run at runtime.
    /// dsda gates the whole family below LxDoom
    /// (`p_enemy.c:3056-3058`, `compatibility_level <
    /// lxdoom_1_compatibility` -> return, the
    /// `PC_APPLY_MBF_CODEPOINTERS_TO_ANY_COMPLEVEL` force-apply runtime
    /// option aside), and at this tree's tier set the reference enum
    /// (`doomtype.h:120-135`) puts Vanilla (doom2_19) and Boom
    /// (boom_202) below lxdoom_1 while MBF/MBF21 sort above it -- so the
    /// capability rides the Mbf and Mbf21 profiles and the gate is the
    /// reference's observable there. Resolution of the names in the deh
    /// applier stays tier-blind (the C3 decision); this gates only the
    /// bodies.
    MbfDehCodepointers,
    /// Boom's predefined translucent-sprite table (the PrBoom/dsda
    /// `deh_changeCompTranslucency` pass, `d_deh.c:1587-1638`): at every
    /// tier from Boom up the 17 predefined types (`MT_FIRE`..`MT_MEGA`,
    /// `d_deh.c:1592-1596`) carry `MF_TRANSLUCENT` (dsda's bit value
    /// 0x40000000, `p_mobj.h:211`) unless a patch authored that thing's
    /// `Bits` (the `edited_mobjinfo_bits` guard, `d_deh.c:1606/1612`).
    /// The bit is simulation-visible through the flags word (save/load,
    /// hashes) though the renderer has no translucent arm here. Vanilla
    /// keeps the tables clean -- Boom 2.02 bakes the same flags into
    /// `info.c` at all its complevels, and Chocolate/Vanilla carry none.
    BoomTranslucency,
    /// [BoomEngine, LIVE] killough 3/16/98 + 4/11/98: the `PIT_CheckThing`
    /// tail's two-clause pass-through (`boom p_map.c:468-469`, dsda
    /// `p_map.c:1182-1183`). At Vanilla the moving-thing clause is dead
    /// (`demo_compatibility` short-circuits, Chocolate `p_map.c:384`), so
    /// a solid thing blocks regardless of the mover; at Boom+ a
    /// NON-solid mover (a corpse, whose death cleared `MF_SOLID`) passes
    /// through solid obstacles, letting it keep momentum across a
    /// blocked-looking contact. The difference is simulation-visible:
    /// without it a killed enemy stops dead against the next monster
    /// instead of sliding (the Lunatic `luall-1917` tic-208 zombie
    /// divergence).
    BoomNonSolidMoverPassThrough,
}

/// Every capability, in definition order.
pub const ALL: &[Feature] =
    &[
        Feature::LimitRemoval,
        Feature::BoomRng,
        Feature::BoomSectorCheck,
        Feature::BoomBlockmapSkip,
        Feature::BoomSkyHit,
        Feature::BoomPassUse,
        Feature::BoomSlideRound,
        Feature::BoomTrueTwoSided,
        Feature::BoomHeightInits,
        Feature::BoomVileGhostFix,
        Feature::BoomPainSkulls,
        Feature::BoomSkullWall,
        Feature::BoomDoorLight,
        Feature::BoomGodMode,
        Feature::BoomFloorClamp,
        Feature::BoomDoorStuck,
        Feature::BoomStairs,
        Feature::BoomStairCrush,
        Feature::BoomZeroTags,
        Feature::BoomSectorActive,
        Feature::BoomCheckAmmoNoSwitch,
        Feature::BoomFastParms,
        Feature::BoomFinale,
        Feature::BoomFriction,
        Feature::GeneralizedSpecials,
        Feature::MbfRngClasses,
        Feature::MbfCompVector,
        Feature::MbfDogs,
        Feature::MbfDogJump,
        Feature::MbfAiOptions,
        Feature::MbfFriends,
        Feature::MbfEngineFixes,
        Feature::MbfDoorStuck,
        Feature::MbfDehCodepointers,
        Feature::BoomTranslucency,
        Feature::BoomNonSolidMoverPassThrough,
        // The 11-07 campaign rows: the soul-bounce placement and the
        // reentrant prboom sight (Boom-family tiers).
        Feature::BoomSoulFix,
        Feature::BoomPrBoomSight,
    ];
