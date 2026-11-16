# AGENTS.md — woom24

## Project Introduction

**woom24 = W(ASM)oom(ID)24**: a WASM port of Doom (1993), written in Rust, with **ID24** as the long-range
compatibility target. The name is the mission statement, deadpan on purpose:

| Fragment | Meaning |
|---|---|
| **W** | **WASM** — the primary shipping target is a browser, via `wasm32-unknown-unknown`; it is the current core goal and the technical-validation bed. Native desktop (Windows/macOS/Linux) shells already exist for development. |
| **oom** | **(D)oom** — engine work: demo-exact simulation, Boom/MBF-family compatibility. |
| **24** | **ID24** — the compatibility ceiling the project is named after; the roadmap ends there. |

Platform roadmap (decided 2026-09-19): **WASM first** (core goal + technical validation). After the web
target stabilizes, the shell architecture extends to the three desktop platforms (native shells evolve
into shipping targets) and **Android** — Android is a *control wrapper + WebView* embedding the WASM
build, not a separate engine port. All non-web shells stay thin platform layers over the same core.

Status: **spec ①+②+③ implemented (branch `feat/spec2-3`)** — platform layer lives in `shells/native`; audio goes through the `AudioBackend` control plane with native (rodio) and web (Web Audio) backends; `shells/web` ships the wasm shell (CRT/VFS shim, DG_* + rAF loop, Canvas2D/WebGL2 presenters, two-entry contract per "Web Entry Contract"; wasm artifact ≈925 KiB self-contained). c_tests/LP64 policy landed (spec ③): differential suite stays LP64-unix-gated (oracle = compiled C side, see docs/audit-c-long.md), struct-size guards are model-aware. Browser human-pass pending on the user. GitHub-side fork: KurvCygnus/woom24 (origin); upstream: sunsided/room.
This file is the binding contract for any agent working in this
repository. When analyzing, reviewing, or generating code, strictly align with the constraints below.

### Decision Log (agents must not silently decide PENDING rows)

- Complevel tier scoping (2026-10-02, F2-M3): `Complevel::Boom` is **demo-load-scoped** like the `longtics` static -- latched at demo load from the demo header / `-complevel`, cleared at playback end; non-demo play stays `Vanilla`. Tier-gated behavior lives in `doom/compat/` (capability/profile architecture); ported modules branch only through `compat::queries`.
- Complevel tier scoping extended (2026-10-02, F2-M4): `Complevel::Mbf` joins the demo-load-scoped set (203 + `1d 'M' 'B' 'F' e6 00` header / `-complevel mbf`); MBF's comp[32] + AI knobs are demo-carried DATA latched compat-side (gate-C queries), never tier variants.

| Decision | Status |
|---|---|
| Upstream strategy | **DECIDED (2026-09-17)** — fork `sunsided/room` as the implementation base; project inherits GPL-2.0. See "Fork Discipline" below. |
| WAD parsing | **DECIDED (2026-09-17)** — extend room's `w_wad` for compat tiers; borrow browser loading UX from `crustyview`, never a second parser. |
| WASM target | **DECIDED (2026-09-17)** — `wasm32-unknown-unknown` + wasm-bindgen. Doom's ecosystem only touches the platform at the system-I/O boundary, so the pure-Rust target is both the most compatible and a reasonable effort; Emscripten is out. |
| Render backend | **DECIDED (2026-09-17)** — WebGL2 default + Canvas2D baseline; WebGPU as an explicitly experimental backend behind a feature flag (still evolving, non-trivial — worth attempting, never required). All backends sit behind the render trait; core never knows which one runs. |
| Audio stack | **DECIDED (2026-09-17)** — MIDI-first SF2 synthesis with layered fallback: rustysynth + user-supplied SF2 (rustysynth is room's existing pure-Rust synth — it fills the FluidSynth role; the C FluidSynth library conflicts with the no-C-dependencies constraint) → built-in OPL2 emulation (asset-free) → silence. SF2 is loaded via the config UI; nothing is fetched at runtime. |
| Entry API | **DECIDED (2026-09-17)** — two explicitly separated wasm exports; see "Web Entry Contract". |
| Multiplayer | OPTIONAL — deferred; must never shape the core loop (see constraint 5) |
| E2E Infra (F9) | **DECIDED (2026-09-25)** — framebuffer goldens + cross-target gate + CI landed; playwright approved early (M4); Freedoom 0.13.0 vendored via LFS for the CI-only soak (M5). |
| Architecture reform (F10) | **DECIDED (2026-09-25)** — freeze-zone + graduation strategy; upstream policy downgraded to cherry-pick; dtmc admission = "observable behavior belongs to the demo synchronization surface" (extract the qualifying parts, never wholesale moves); dtmc scales file->folder by content. Pilot: m_fixed + w_wad (landed on feat/f10-dtmc-refactor). |
| Working specs policy | **DECIDED (2026-09-26)** — design specs and implementation plans are local-only working documents, git-ignored under `docs/specs/`; the repository carries only distilled, reader-facing docs (DESIGN.md, catalogs, README). AGENTS Documentation Standards reflects this. |
| MBF21 tier scoping (2026-10-04, F3-C C1) | **DECIDED** — `Complevel::Mbf21` joins the demo-load-scoped set (a 221 header routes unconditionally — 221 is exclusively MBF21's byte, dsda g_game.c:3807-3810, no signature look — or `-complevel mbf21`, dsda's own parm value); cleared at playback end like Boom/Mbf. The 25-byte comp wire list translates into MBF's comp[32] at codec time (`compat::demo` `MBF21_COMP_TRANSLATION` = dsda's `mbf21_comp_translation`, options.c:335-363), so the gate-C queries keep one index space; the count byte >25 is the reference's unconditional I_Error, <24/<25 backfill voodooscroller=1 / reservedlineflag=0. 221 tics are always the 5-byte longtics shape (no button extensions); the recording arm latches dsda's shorttics input quantization unless `-longtics`. The OPTIONS lump (mbf21/docs/options.md) feeds the mbf21 session store at boot; the mbf21 default row is dsda's `default_latest_options`. Derived from `reference/mbf21/docs/developer_spec.md:480-578` + `reference/dsda-doom/prboom2/src/g_game.c:3384-3424, 3807-3870`. |
| MBF21 dehacked surface (2026-10-14, F3-C C2) | **DECIDED** -- mbf21's dehacked surface adds NO patch sections: new keys inside the vanilla Thing/Frame/Weapon blocks (dsda `d_deh.c` field tables :1141-1147/:1319-1327/:1357-1358; parse :2098-2148/:2229-2302/:2512-2557), 28 new `[CODEPTR]` mnemonics (:1514-1542), and the `BFG Cells/Shot` -> BFG `ammopershot` alias (:2803-2807). The DSDHacked substrate contract: the F3-A vanilla payloads are untouched; each new key is a NEW typed payload field. Flag values decode per the reference: a numeric value is the bit-POSITION encoding (`deh_translate_bits`, :1169-1183 -- identical to the raw value on the positional mbf21 tables), a non-numeric value the case-insensitive mnemonic list over dsda's non-boom delimiter set (:105-115, :1556-1575); thing group values stay patch-verbatim (the +IG_END/PG_END/SG_END engine offsets and the >= 0 validations decode applier-side, :1997-2021). The mbf21 state/mobj columns land as `deh/mbf21.rs` SIDE TABLES, not struct growth -- `info::State`/`MobjInfo` stay byte-pinned to the C oracle (spec (3) guards, `c_tests/g_game_c.rs`); `weaponinfo_t` grows (+ammopershot/intflags/flags) with dsda's `doom_weaponinfo` defaults riding UNSET (`d_items.c:54-175`). The applier is tier-blind (the reference deh path has no mbf21 gate; the tier gates only the C3 consumers), and dsda's four unconditional startup I_Errors are reproduced verbatim (infighting/splash < 0 :1997-2021; excess args :3433-3438, mandated by spec.md:219; the BFG cells/aps mismatch :3410-3416) -- the documented exception to diagnostics-never-gate. `PostProcessDeh` runs once after ALL -deh files (`d_main.c:2190`); the 28 codepointer BODIES land with C3, so a `[CODEPTR]` naming one records its row and the pass runs the row's metadata while the pointer write defers (zero change until a body exists). Derived from `reference/dsda-doom/prboom2/src/d_deh.c` + `reference/mbf21/docs/spec.md:56-228`. |
| MBF21 codepointer bodies (2026-10-17, F3-C C3) | **DECIDED** -- all 28 mbf21 codepointer bodies are LIVE (actor half in `p_enemy/mbf21/`, weapon half in `p_pspr/mbf21/` -- per-mechanism module directories per the F10 anatomy; landed in reviewed batches 2026-10-17..18); `[CODEPTR]` resolution is TIER-BLIND exactly as dsda (the reference name lookup has no tier check anywhere, `d_deh.c:1866-1886`; only the bodies self-gate, `p_enemy.c:3409, 3427, 3447, 3467, 3482` -- the `mbf21` macro is `compatibility_level == mbf21`), superseding the C2 row's interim "pointer write defers" posture; the post-parse pass matches RESOLVED rows by pointer identity like dsda's `bexptr_match` (`d_deh.c:3425-3430`), with the pending-row mechanism now provably never-populated (invariant-pinned). Args are the post-pass-filled `deh/mbf21.rs` STATE_EXT columns read by index (the pointer->index address probe precedent, `p_mobj/movement.rs:246`), i64->int truncating exactly at dsda's truncation sites; patch-authored arithmetic wraps explicitly (gcc-release-bit-identical; debug builds must not panic on WAD input). The weapon bodies forced two shared-substrate parity fixes at the tier: the mbf21 masked bulletslope (`dsda_PlayerAimBad` MF_FRIEND-masked ladder + killough mask-free second pass, aim.c:92-130; native fire path adoption deferred, documented shared-spot) and P_CheckAmmo's mbf21 count arm (`weaponinfo[..].ammopershot`, BFG reading the weapon column, p_pspr.c:404-410) + the CF_INFINITE_AMMO early-true (:417, structurally dead today). Reference UB pockets are guarded without in-range behavior change: deh-authored args are WAD input and must not panic; every guard is documented in-module. The campaign RNG grew dsda's frozen tail (pr_heretic/pr_mbf21/pr_hexen, additive with the M4 prefix-stability pin) -- correcting spec §2.8's original "no RNG growth" claim. Derived from `reference/dsda-doom/prboom2/src/p_enemy.c` + `p_pspr.c` + `reference/mbf21/docs/spec.md:221-458` + `developer_spec.md:292-323`. |
| MBF21 behaviors (2026-10-19, F3-C C3) | **DECIDED** -- the tier's gameplay surface beyond the codepointer bodies (the row above carries those) is LIVE. Weapons/ammo: P_CheckAmmo's mbf21 count arm (ammopershot, BFG reading the weapon column, `p_pspr.c:404-410`; the CF_INFINITE_AMMO early-true `:417`) grew the full native aps behavior set -- feasibility, refire threshold, subtraction, pickup accounting, the negative-ammo clamp; the six WPF_ weapon-flag consumers; and the pickup autoswitch rework (`P_GiveAmmoAutoSwitch`, `p_inter.c:134-160`). The native fire path adopts the masked bulletslope (`dsda_PlayerAimBad`, `aim.c:90-123`), superseding the bodies row's "native fire path adoption deferred" note: `P_BulletSlope` is reset-arm-free per dsda commit 962cf9719's desync fix while `P_SpawnPlayerMissile` keeps `dsda_PlayerAim`, which legitimately has the arm. Things: the 19 flags2 consumers (flags table `developer_spec.md:98-116`), the infighting/projectile/splash group systems, the seven MF2_*BOSS rows replacing `A_BossDeath`'s hardcoded type ladder (`spec.md:118-129`, `p_enemy.c:2636-2744`), the ripsound/altspeed swap, and SKILL5FAST with the S_SARG seeding (`global.c:309-310`). Map features: DEATH_MASK/KILL_MONSTERS sector types (`p_spec.h:93-94`), ML_BLOCKLANDMONSTERS/ML_BLOCKPLAYERS (`doomdata.h:177-178`), the 0x0800 x comp_reservedlineflag line-flag filter (`p_setup.c:1907-1916`; our deviation: dsda's mbf21 arm masks unconditionally, ours applies the clear only on the 0x0800 bit -- zero consumers for the differencing bits today, observably identical, recorded), and the tagged scroll specials 1024-1026 with the tag-0 I_Error (`p_spec.c:3809-3818`, `developer_spec.md:32-36`). Comp consumers: comp_ledgeblock and the comp_dropoff permit are live; comp_friendlyspawn (`A_Spawn` friend inheritance, `p_enemy.c:3103-3108`) and comp_voodooscroller (the doll arm, `p_mobj.c:590`) have their queries landed but consumers DEFERRED with documented windows -- no MBF-era `A_Spawn` body and no voodoo dolls exist on this tree, so the arms are provably unreachable; the soak manifest must exclude doll-on-scroller mapsets until those surfaces exist. Engine-fix arms (the fixes-since-MBF audit set, each mbf21-gated): EV_VerticalDoor reversal identity gate (`p_doors.c:699-733`), A_CheckReload downstate (`p_pspr.c:666-677`), sight divline y-test (`p_sight.c:441-451`), the i64 `P_InterceptVector` intermediate (`p_maputl.c:178-190`), generalized WALK crusher dispatch (`p_spec.c:1709-1719`), the `P_VerifyBlockMap` skip-blstart consult (`p_maputl.c:520`; the load-time verification itself is unconditional), the `EV_BuildStairs` tip-tracking cursor restore (all-tier base correctness) + the comp_stairs comp-CLEAR restore arm (`p_floor.c:933-958`), and the bouncer damage-gate widening at the tier (`P_DamageMobj` SHOOTABLE|BOUNCES, `p_inter.c:1228-1230`, killough 8/31/98). Standing facts: dsda's complevel enum orders boom_202/mbf BELOW prboom_4 (`doomtype.h:113-139`), so a reference `>= prboom_4` gate is mbf21-ONLY on our tier set -- two "gate drift" claims written against this were retracted; verify enum position before any future drift note. The mbf21 default row is comp_stairs 0 / comp_dropoff 0 / monkeys 0 (`default_latest_options`, `dsda/options.c:111-151`). The campaign RNG frozen tail (pr_heretic/pr_mbf21/pr_hexen) rides the bodies row above. Derived from `reference/dsda-doom/prboom2/src/{p_pspr.c,p_inter.c,p_enemy.c,p_spec.c,p_setup.c,p_doors.c,p_sight.c,p_maputl.c,p_floor.c}` + `dsda/{aim.c,global.c,options.c}` + `reference/mbf21/docs/{spec.md,developer_spec.md}`. |

| Oracle management (2026-11-16, MBF campaign close) | **DECIDED** -- the instrumented dsda-doom oracle lives in its OWN git repo (`C:\kv_temp\mbf\dsda-src`, independent of woom24), with the upstream v0.29.4 checkout kept beside it (`dsda-upstream`) purely as a rebaseline reference. The snapshot is an untagged dev pull (version string says v0.29.4; sources predate the tag -- `P_SetupLevel` lacks the playermask param), recorded in `ORACLE-DRIFT.md` along with the full drift list. Rationale: the 2026-11-16 incident -- probe excision drifted `p_maputl.c` into a double `list++` (every blockmap cell skipped a real linedef; demos desynced from tic ~129) while the unversioned tree made the drift invisible to every source-diff audit -- cost a full day to find. Rules going forward: (1) every oracle change is a commit; uncommitted drift is forbidden; (2) probe installation and removal proceed one reviewable commit at a time; (3) each commit is gated by `oracle-verify.sh` -- rebuild, re-capture the d2m7uvfast frame sequence (10722 PNGs via `-viddump` + per-frame image2 pipe), byte-compare against the `frames_probe` baseline, tolerate only the 3 known isolated +-LSB renderer-noise frames; (4) the exe must contain zero `D_PROBE`/`D_ProbeTick` strings at the final state. The probe-era validated behavior remains reproducible from tag-like commits (`948c903` snapshot+probes). Room-side findings from the same session, all verified 64,445/64,445 against the repaired oracle: P_TryMove grew killough 11/98's MIF_FALLING step-up rejection arm (`p_map.c:1725-1728`, side-car intflags) + the bouncer step arm (`:1718-1723`, sentient macro), `zone_free_tags` lost a port-era 2000-block walk cap that silently stranded map-unload purges on long D2All runs, `P_CreateSecNodeList`'s Vanilla-only restore carries dsda's `if (tmthing)` null guard (`p_map.c:3594-3601`; the title-demo player spawn parks a NULL `tmthing` and the unguarded radius deref was an access violation), and the suite's parallel test harness now runs serialized (`.cargo/config.toml RUST_TEST_THREADS=1` -- the engine statics are process-global by design). |

## Non-Negotiable Product Constraints

1. **Self-contained artifact.** The final `.wasm` + static assets must run standalone from any static host or
   `file://`. At runtime the engine fetches nothing: no CDN, no `fetch()` of remote resources, no telemetry, no
   server component, no analytics. The user supplies IWAD/PWAD files locally (file picker / IndexedDB).
   WAD files are copyrighted — never commit, bundle, or upload them.
2. **Low runtime requirements.** Pure Rust compiled to `wasm32-unknown-unknown` (wasm-bindgen). No Emscripten,
   no C dependencies unless one is explicitly approved. Browser APIs only; degrade gracefully where practical.
3. **Uncapped FPS.** Simulation is fixed at 35 tics/s; rendering runs at display rate with interpolation between
   the last two tics (prboom+ model). Render rate must never influence simulation state.
4. **Custom resolution & custom aspect ratio.** The renderer is resolution-independent; the vanilla 4:3 aspect
   correction (320×200 on non-square pixels) is the correctness baseline. Widescreen/custom aspect is
   render-side only — extra view frustum, never extra simulation.
5. **Demo playback is a hard requirement.** Record + playback across complevels: vanilla LMP (incl. longtics),
   Boom / MBF / MBF21 extended formats. Demos double as our regression vectors (see Testing Standards).
6. **Multiplayer is optional.** Core simulation stays single-player deterministic. Networking lives behind a
   feature boundary and must never leak into the core loop's structure or determinism.
7. **WAD compatibility levels.** REQUIRED: **Vanilla, Limit-Removing, Boom (2.02), MBF**. NAMED TARGET:
   **MBF21, ID24**. Behavior is selected by an explicit complevel value; never silently mix behaviors across
   tiers, and never let a higher tier change a lower tier's observable behavior.

## Compatibility Strategy (Spec-First, No ZDoom)

Resolution order for any compatibility question: **(1) published spec → (2) mature reference port → (3)
original source**. The ZDoom family (ZDoom/GZDoom/UZDoom) is excluded as a reference.

**Reference policy (decided 2026-09-17):** the implementation base is our fork of `sunsided/room`
(Vanilla-exact core); every tier above Vanilla is additive engine work validated against the references in the
table — reading material, never wholesale pasted code. Other Rust Doom projects (rust-doom, iron-doom, doome,
ferrum-doom, …) are **not** references. WASM-layer references: `crustyview` (browser WAD loading UX, automap
rendering ideas) and `GMH-Code/Dwasm` (uncapped FPS, custom resolution/aspect, single-file self-contained
deployment; GPL-2.0 — code-level borrowing is license-compatible).

| Tier | Spec? | Primary reference | Secondary |
|---|---|---|---|
| Vanilla | No (semantics = linuxdoom-1.10) | `id-Software/DOOM`; Chocolate Doom as the vanilla-accuracy checklist (`PHILOSOPHY`, `NOT-BUGS`) | Doom Wiki |
| Limit-Removing | No | Crispy Doom — enumerate exactly which limits are lifted (visplanes, SPECHITS, plats, openings, …) | Doom Wiki "Limit removing" |
| Boom | No | Boom 2.02 source (`doom-cross-port-collab/boom`) + its `BOOMREF.TXT` / `BOOMDEH.TXT` / `BOOMLUMP.TXT`; complevel table in prboom-plus docs | dsda-doom compat switches |
| MBF | No | MBF 2.03 source (`doom-cross-port-collab/mbf`, Boom-based) | Woof! (MBF continuation) |
| MBF21 | **Yes** — `kraflab/mbf21` `docs/spec.md` + `docs/developer_spec.md` (v1.4) | dsda-doom (first implementation, complevel 21) | Woof! |
| ID24 | **Yes** — `doom-cross-port-collab/id24` (v0.99.2 draft) | Woof! 16.x (most complete community implementation) | spec repo's `source_code_reference/` |

Notes:
- prboom-plus (`coelckers/prboom-plus`) was archived 2023 — treat it as a frozen snapshot; its successor is
  dsda-doom.
- ID24 is a pre-1.0 draft and **not** fully Boom/MBF21-compatible (demos, weapon behavior differ). Implement it
  **last**, as an additive layer; keep the DeHacked layer DSDHacked-ready so ID24 slots in without rework.
- Reference research notes (URLs, the port×complevel matrix) are local working material, like all specs; the distilled tier/reference table above is the public record.

## Architecture

- Workspace: `core` (the single source of truth for all engine logic) + thin platform shells (a `web` shell on
  wasm-bindgen; a native dev shell is allowed). Shells own only rendering surfaces, input plumbing, and platform
  concerns — never logic. Logic is never duplicated between shells.
- `core` must not depend on `wasm-bindgen`, `web-sys`, `winit`, or any DOM/OS API. The shell↔core boundary is a
  small trait set modeled on doomgeneric's minimal interface (init / draw frame / get ticks / get keys).
- **Determinism is a feature, not an optimization detail.** Simulation is integer/fixed-point exactly as
  vanilla used it: no floats in sim, no hash-map iteration order reaching sim state, seeded deterministic RNG.
  When vanilla relied on accidental behavior, replicate that behavior explicitly and mark it with `// !`.
- **Freeze zone + graduation (F10).** Every ported file under `room/src/doom/` that has not graduated is in
  the freeze zone: no renames, no splits, no reorders, and any edit inside the zone runs the full golden gate.
  Graduation is the only exit: a module adopts the graduated anatomy (module directory, pinned doc templates,
  extracted `dtmc` demo-synchronization surface) and only then becomes free terrain for idiomatic rewriting.
  Graduated modules hold boundary shims that re-export upstream names so freeze-zone callers stay untouched
  (plus C-symbol pins via `#[export_name]` where legacy extern-C declarers link by symbol); shims die when
  the freeze zone retires. `dtmc` admission is per function — "does this function's observable
  behavior belong to the demo synchronization surface?" — extract the qualifying part, never wholesale moves.
  Process, anatomy, and doc templates: local working spec `docs/specs/F10-foundation-reform.md`.
- One `Complevel` enum drives every compat switch. Per-tier behavior gets its own table in `core`, reviewed
  against that tier's primary reference.
- Wasm FFI rule: variadic `extern "C"` calls must never be declared directly in `room/src/doom/` — wasm-lld
  replaces arity-mismatched calls with trapping `signature_mismatch` stubs; they route through the per-arity
  `crt.rs` wrappers (decision record: `docs/decision-wasm-per-arity-crt.md`).

### Fork Discipline (`sunsided/room`)

- The upstream is **active** — keep an `upstream` remote as the source for behavior cherry-picks, and never
  rewrite history in ways that block future merges.
- The C-vs-Rust differential-test culture is PRESERVED. Module layout and file names are not frozen: ported
  modules graduate from the freeze zone per the F10 process (local working spec
  `docs/specs/F10-foundation-reform.md`). Upstream is a cherry-pick source, not a merge target — behavior
  fixes are manually ported through the graduated modules' name-mapping tables.
- Keep changes upstreamable: bugfixes and general improvements (the WASM platform layer itself is a prime
  candidate) stay PR-shaped and go back to room. This is how the DOOM community works — participate.
- GPL-2.0 inheritance is accepted: keep `LICENSE`, preserve copyright/provenance headers, add ours on new
  files.
- First milestones on the fork: (1) run upstream's `cargo test --test demo_playthrough` to establish the
  demo-playback baseline (upstream already ships this regression — it is the evidence that demo playback
  works there); (2) carve the platform layer (winit/wgpu/rodio) into a shell trait so the native dev shell
  and the new wasm shell can coexist.

### Upstream Engineering References

- room's own engineering/agent doc is preserved in-tree at `docs/upstream/room-AGENTS.md` (moved from the
  repo root, tracked as a rename). It documents the C→Rust porting lessons that MUST be followed when
  touching ported modules — e.g. `angle_t` (`u32`) arithmetic must use `wrapping_*`, FFI strings must be
  null-terminated byte slices, `#[repr(C)]` padding/zeroing rules — plus the ASan workflow and the
  `c2rust-intermediate/` behavioral reference crate (excluded from default build; nightly-only). Read it
  before editing anything under `room/src/doom/`.
- The GitNexus sections inside that doc apply only when the GitNexus MCP server is connected; it is not part
  of this environment's toolset — ignore those instructions and keep the rest.

### Web Entry Contract (two explicit exports)

The wasm surface exposes two entry functions that MUST stay explicitly separated — their behaviors differ by
design, and one must never degrade into the other via optional parameters or flags:

- **Minimal entry** — arguments: device metadata (at minimum the maximum render resolution the host allows,
  so the engine caps its framebuffer to the device) + the loaded IWAD. It boots the engine into **launcher
  mode**: the config UI is shown first, where the user supplies PWADs, SF2/MIDI assets, and options; the game
  starts only after that.
- **Standard entry** — arguments: a complete boot profile (IWAD, PWADs and their order, options, assets). It
  starts the game directly with no config UI. Intended for hosts that bring their own UI.

Separation lives at the contract surface only: internally both entries converge on the same init pipeline
with different boot profiles — never two divergent init code paths. The PWAD/asset set is fixed at boot;
mid-game asset swaps are out of scope until explicitly designed (they are determinism hazards).

## Code Formatting & Style Guidelines

- **Formatting: KSamFmt, never rustfmt.** `cargo fmt`/`rustfmt` rewrite to K&R and must not be run on this
  tree (decided 2026-09-19). Format Rust files with the stable family formatter
  `D:\cmd_tools\ksamfmt.exe format <paths>` (`check` verifies - exit 1 on violations; `diff` previews without
  writing; the stable build is guaranteed available, independent of the evolving dev source). Upstream room
  code keeps its existing style untouched; when we modify a piece of code, format with KSamFmt - scope
  formatting to the files you touch (bulk-reformatting untouched files, especially freeze-zone files, is
  churn and a golden-gate hazard). **Zero `cargo clippy` warnings is the goal.** For unavoidable findings,
  suppress with an inline reason (`#![allow(...)] // ! Reason…`). Deprecated APIs are never used.
- Comment prefix system:
  - `//*` — explains something important.
  - `// !` — explains something edgy, counterintuitive, or footgunny, `//!` represents module doc in rust, so we have to use `// !` to avoid rustdoc issues.
  - `//?` — confusion, TODO, FIX.
- The `//*` / `// !` / `//?` markers live **only in `//` comments**. Doc comments (`///`, `//!`) are
  rendered by rustdoc — these markers have no effect there and render literally (decided
  2026-09-18: never prefix doc comments with them). Doc comments use standard Markdown and
  Rustdoc conventions instead (headings, backticks, `# Panics` / `# Safety` sections).
- Comments explain **why, not what**; no doc block on the self-evident. Comments are written in
  **English** (decided 2026-09-18: the project is global-facing); ASCII punctuation only; follow
  file-local convention when a file already uses another language.
- Always use guard clauses; prefer expression bodies for one-liners. Self-descriptive names; readability over
  brevity — long but meaningful names are acceptable.
- Temporary mess is acceptable inside module boundaries; anything crossing a declared boundary must be clean.
- Model WAD/lump data as typed structs — no `serde_json::Value` or weakly-typed maps as DTO substitutes.
- `unsafe` only with local justification and a `// SAFETY:` comment. Code reachable from WAD input must not
  panic — parse with `Result` and report errors.

## Tooling & Workflow Protocols

1. Any file referenced here or in `docs/` must be read via file-reading tools before writing code that depends
   on it.
2. **Verification before done:** `cargo build` + `cargo clippy` + `cargo test` on host, plus
   `cargo build --target wasm32-unknown-unknown` whenever the web layer is touched. Never claim success without
   running them; report failures with real output.
3. **Timeout discipline:** every build/test/run command carries an explicit bounded timeout - run these through
   the canonical watchdog wrapper (`& 'C:\Users\Lenovo\.config\opencode\tools\Invoke-WithWatchdog.ps1' '<command>'`;
   child `pwsh -NoProfile`, hard-kills the entire process tree at 300 s). Exit 124 = timed out = FAILED; record
   partial evidence, report the stall — never retry blindly, and never raise the limit. A command needing >300 s
   is a signal to **decompose** the work.
4. **No concurrent heavy commands.** Never run two builds/tests in parallel (not as parallel tool-call batches,
   not across subagents) — this machine freezes. Use `--no-<phase>` flags to keep re-runs cheap.
5. **Dependency freeze.** Introducing any new crate requires explicit user approval. Prefer zero-dependency,
   wasm-clean pure-Rust crates. The approved list starts empty and grows only via the Open Decisions table.
6. **Reference clones are read-only.** Vendored upstream sources (Chocolate, Crispy, Boom/MBF sources,
   dsda-doom, Woof!, Dwasm, crustyview, …) live under `reference/` and are never built into our targets,
   never modified, never committed inside. Cite their files as evidence; write shipped code fresh in Rust.
   The exception is the fork itself — room code in our tree is ours to change (see Fork Discipline).
7. Never commit unless the user explicitly asks; inspect `git status` / `git diff` first, stage only intended
   files, never commit secrets or WAD files.
8. PowerShell invocations use `-NoProfile`. Long-running scripts the user waits on end with
   `[console]::beep(880, 250)`.

## Testing Standards

- Tests never hit the network and never require commercial IWADs. Use tiny synthetic WAD fixtures built
  in-test or committed fixtures we generate ourselves.
- Offline rule scope: unit and golden tests never touch the network and never require commercial IWADs; the
  CI soak job alone (F9 §7, not yet landed) may fetch public corpus files pinned in its manifest.
- **Golden demo tests are mandatory:** a fixed demo input must produce byte-identical simulation state hashes
  across runs **and across host/wasm targets**. This is the project's core regression mechanism — demo-exact
  determinism is both a product requirement (constraint 5) and the test oracle.
- Where a GPL reference's behavior must be matched but its code cannot be reused, use differential testing:
  run reference and ours side-by-side on the same inputs and compare observable outputs (the
  `sunsided/room` C-vs-Rust harness pattern), rather than copying code.
- When a shared test helper exists for a fixture type, using it is mandatory; no ad-hoc inline duplicates.

## Documentation Standards

- After a task changes design or usage, synchronize `docs/DESIGN.md` and `README.md`.
- **Working specs and implementation plans are local-only** (decided 2026-09-26): they live
  git-ignored under `docs/specs/` and never enter the repository or its history. The repository
  carries only distilled, reader-facing documents (`docs/DESIGN.md`, `README.md`, the
  `docs/vanilla-workarounds.md` catalog, decision records); any spec content worth keeping must
  be distilled into those before landing.
- Compatibility decisions are recorded per complevel in this file's Decision Log, each entry citing the
  spec section or reference-port file it was derived from. No uncited compat behavior.
- **Vanilla workarounds are documented in `docs/vanilla-workarounds.md`** (decided 2026-09-19): every
  emulation of a vanilla DOOM bug/memory-violation/legacy behavior (spechit/tmbbox overruns, demo-window
  quirks, …) — its DOS-era root cause, what the trample observably affected, where we emulate it (file:line),
  semantics, status (complete/partial/gap) and the reference-port lines it was derived from — must be
  cataloged there. Adding or changing a workaround REQUIRES updating this document in the same change; the
  doc is also the intake checklist for new findings from reference-source audits.
- Changelogs (once shipping) are user-facing: no implementation details, no `[Unreleased]` header churn;
  feature → minor bump, fix → patch bump.
