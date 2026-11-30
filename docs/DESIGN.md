# woom24 — Architecture & Roadmap (living document)

**Status:** Active. This is the umbrella every feature hangs from; the design decisions of all
landed units are distilled here (working specs are local-only, git-ignored under `docs/specs/`).
Update this file whenever a layer's contract changes.
**Decided:** 2026-09-18 (roadmap approved by the user; F8 visual design deferred to a Visual
Companion session). 2026-09-26: working specs/plans retired from the repository - they are
local-only under `docs/specs/` (git-ignored); this document carries the distilled decisions.

## Mission recap

woom24 = a WASM Doom (1993) port in Rust. Hard rules that shape every layer below: deterministic
integer simulation pinned at 35 tics/s; rendering is presentation and never feeds back into
simulation; compatibility is selected by an explicit complevel; the shipped artifact is
self-contained; upstream (`sunsided/room`) behavior fixes arrive as cherry-picks ported through
graduated modules' name-mapping tables. Full contract: `AGENTS.md`.

## Layer map

```
L0  Foundation (landed)         room ported engine, crt.rs seam, DG_* boundary,
                                AudioBackend control plane, SynthEngine, Presenter trait,
                                vanilla demo playback, c_tests differential culture
L1  Complevel behavior layer    F2 (extended by F3/F4)   doom/compat.rs query tables
L2  r_interp snapshot board     F1                       prev/curr tic snapshots, fraction
L3  video_cfg resolution/fov    F1                       W×H raster, aspect/fov modes
L4  deh mutation pipeline       F3-A landed              lexer/typed IR/parser/applier/texttable, -deh
L5  demo format layer           F2 (extended by F3/F4)   per-complevel DemoFormat tables
L6  audio fallback chain        F5                       SF2 → OPL2 → silence selector
L7  StorageHost persistence     F5                       native=fs, web=IndexedDB writeback
L8  NetTransport boundary       F6                       declaration only, no implementation
L9  settings registry           F7 landed                typed Setting descriptors, SettingsStore/VideoControl seams
L10 ui toolkit (backend)        F8                       screen stack, widgets, primitives
```

Rule: engines layers live in `room/src/` (new modules, English comments, `//`-only markers).
Shell layers never own logic. Anything that would put a `match complevel` inside a ported `p_*` /
`g_*` file is a design violation — route it through the owning layer's query surface.

Freeze zone (F10): ported `room/src/doom/` files stay frozen (no renames, splits, reorders) until they
graduate — graduation is the only exit and adopts the module-directory anatomy with an extracted `dtmc`
demo-synchronization surface and boundary shims re-exporting upstream names. Landed pilots: `m_fixed`
(dtmc extraction) and `w_wad` (mechanics split); rolling graduation per the F10 process (local spec
`docs/specs/F10-foundation-reform.md`).

## Roadmap

| Unit | Spec | Delivers | Depends on | Status |
|---|---|---|---|---|
| F1 modern rendering | local spec | uncapped FPS (full visible-motion interpolation), arbitrary internal raster resolution, 4:3 correction baseline, extended-frustum widescreen (configurable) | — | **COMPLETE**: M1+M2+M3 landed (r_interp + frame/pump split; `video_cfg` + arbitrary raster; Wide extended frustum with adjustable 4:3-equivalent FOV 60..=120 via `?aspect=wide&fov=N` / `woom24_set_video` / native `-aspect`/`-fov`; VanillaStretch frames byte-identical, pinned by the Wide frame anchors `tests/video_wide.rs`) |
| F2 complevel backbone | local spec | `Complevel` enum + detection + behavior/limit tables, demo format layer (vanilla/longtics/Boom/MBF), limit-removing | F1 (demo golden infrastructure) | **M1 landed**: `doom/compat` backbone (`Complevel`/`Feature` profile matrix, limit tables), playback detection policy (explicit `-complevel` > header byte > block-structure heuristic; `-strict-demo` fatal; unknown header keeps the exact vanilla warning + continue-as-vanilla), longtics record→playback roundtrip golden (`tests/demo_roundtrip.rs`: cross-process record `-record -longtics` → `-playdemo` header-detect, 300 per-tic state hashes exact, 16-bit turn bytes pinned). **M2 landed**: limit-removing infrastructure — `Feature::LimitRemoval` wired into the capability/profile matrix (Vanilla profile stays empty: zero behavior change), and every logical limit CHECK site converted to `compat::limits::max_*()` queries (visplane pool, drawsegs, vissprites, spechit store bound + drain guards, plat scans; openings has no check site — array-sized only; the spechit `MAXSPECIALCROSS_ORIGINAL` trample trigger stays verbatim per the workarounds catalog). Removed limit values activate with the Boom profile — **M2 landed as infrastructure; activation rode M3.** **M3 landed**: Boom 2.02 tier — 109/173-byte demo codec + detection (explicit > 200-202 compat-byte > probe), killough per-class RNG (83-site callsite classification audited 1:1), the Boom capability branches (SectorCheck/BlockmapSkip/SkyHit/PassUse/TrueTwoSided/HeightInits/VileGhostFix/PainSkulls/SkullWall/DoorLight/GodMode/FloorClamp/DoorStuck/Stairs/StairCrush/ZeroTags/SectorActive/CheckAmmoNoSwitch/FastParms/Finale), limit-pool growth activations, Boom recording + tier roundtrip golden; generalized-specials deferment window documented. **M4 landed**: MBF tier — 203 demo codec + `1d 'M' 'B' 'F' e6 00` signature detection (the 111 longtics route untouched — no collision), RNG classes 51-62 prefix-stable, gate-C knob/comp[32] queries (SPLIT layering: gate-B stays byte-keyed at Boom), friend/enemy infrastructure (MF_FRIEND lifecycle, class threads side-car, helper dogs, chase AI knobs), unconditional 203 fixes (vile fog y, tmunstuck, split P_TryMove, icy-slide, pr_opendoor), basetic writers, MBF recording + tier roundtrip golden. F3-C intake: [STRINGS] honest subset, sound Zero/One, [PARS] bounds, seam-bypass sites (hud map title/chat/p_switch), cheat byte-fidelity edge, `-deh <dir>` |
| F3 MBF/DeHacked | local spec | MBF behaviors (landed via F2-M4), `deh` typed mutation pipeline (DSDHacked-ready), MBF21, generalized-specials port (F2-M3 deferred window) | F2 | **F3-A landed** (`doom/deh` typed mutation pipeline): lexer (LF splitting, `[STRINGS]` escapes, `[TEXT]` counted runs) + typed `DehMutation` IR (unknown sections captured raw, never silently dropped) + per-section parsers with line-numbered diagnostics + the central applier writing the seeded statics (states/actions via boom's per-file `deh_codeptr[]` refresh, mobjinfo, weaponinfo, ammo+par tables, cheat sequences with the 0xff-pad truncation, `S_sfx`, misc globals) + `texttable` behind all twelve rewired `deh_string()` seams + the boom-shaped `-deh` loader (multi-file in order, `.bex`-first probe, INCLUDE/NOTEXT, diagnostics never gate loading). Documented windows (F3-C intake): `[STRINGS]` honest 56-key subset, sound Zero/One (our `SfxInfo` lineage has no slot), `[PARS]` E1-E3/M1-9 + MAP01-32 bounds, unknown-section capture unapplied. Goldens byte-identical throughout (no `-deh` = zero change). **F3-B landed**: generalized line specials port CLOSED (decode 20608-special roundtrip + the full p_genlin dispatch + the end-to-end synthetic oracle c95e674), MBF residue (fall-off torque system 4130ce4, ML_BLOCKMONSTERS 00d0a5a, SpawnFly 2462d02, moveangle guard 51cd2ea, intermission accelerate 9821523, cfg writers+parm-pass latch 8c4ac38, basetic writers 739f330). Wave review CLOSEOUT-READY. **F3-C C1 landed** (`Complevel::Mbf21` format spine): the 221 demo codec (90-byte header — the compat byte dropped, the 46-byte options block with the count-byte armor: >25 = the reference I_Error, <24/<25 voodooscroller/reservedlineflag backfills; the 25 comp wire bytes translated into MBF's comp[32] index space per dsda's `mbf21_comp_translation` so every gate-C query reads one index space), unconditional 221 detection between the 203+`M` route and strict/probe (dsda g_game.c:3807-3810 — 221 is exclusively MBF21's byte), the always-5-byte longtics tic shape with the record-side shorttics quantization (`-complevel mbf21 -record`, dsda's own parm value), the forced friction/pushers/insurance trio, the `default_latest_options` session row + the OPTIONS lump reader (lump → the mbf21 cfg store, dsda-parse-exact line windowing/clamps), and the tier roundtrip golden (record 221 → replay via detection, 300 per-tic hashes exact). MBF21 behaviors are the C3 dispatches. **F3-C C2 landed** (the mbf21 dehacked surface): the parser half (Thing +7 keys -- Infighting/Projectile/Splash groups patch-verbatim, MBF21 Bits -> flags2, Rip sound, Fast speed, Melee range; Frame +Args1..8 + MBF21 Bits; Weapon +Ammo per shot + MBF21 Bits; no new sections -- dsda d_deh.c field tables) and the applier half (the deh/mbf21.rs SIDE-TABLE store carrying the dsda state_t/mobjinfo_t mbf21 columns OUT of the C-ABI structs -- the spec-3 sizeof guards hold, no freeze-zone table churn; weaponinfo_t grown +ammopershot/intflags/flags with dsda's doom_weaponinfo default row riding UNSET; the BFG Cells/Shot misc alias; the PostProcessDeh args pass run once after all -deh files: excess-args hard error, unset-arg default fill from the 28-row deh_bexptr metadata table, flag-arg translations; dsda's four unconditional startup I_Errors reproduced verbatim; a [CODEPTR] naming an mbf21 pointer whose body lands with C3 records the row -- the pass runs its metadata, and the pointer write resolved against the live bodies with the behaviors wave). The DSDHacked-additive-readiness test pins: mbf21 patches land typed with no raw capture, change no vanilla-visible state, and ID24-shaped futures still capture raw. **F3-C C3 landed** (the mbf21 gameplay behaviors): all 28 new codepointers live (actor and weapon halves in per-mechanism module directories; `[CODEPTR]` resolution tier-blind exactly as the reference with only the bodies self-gating; pointer args are the post-parse typed columns read by index, truncating reference-exactly, with patch-authored arithmetic wrapping explicitly so debug builds never panic on WAD input); ammo-per-shot runs the native weapon behaviors end to end (feasibility, refire, subtraction, pickup accounting, the negative-ammo clamp, the pickup autoswitch rework) with the six weapon-flag consumers, and the native fire path adopts the reference's masked bulletslope (the friendly-mask bullets ladder; the missile twin keeps its own legitimately-armed shape); the 19 extended thing flags have their consumers, alongside the infighting/projectile/splash group systems, the boss-death flags2 matrix, ripsound/altspeed and SKILL5FAST (with the demon-state seeding); map features landed (DEATH_MASK/KILL_MONSTERS sector types, the block-land-monsters/block-players line flags, the 0x0800 reserved-flag filter, tagged scroll specials 1024-1026); the comp consumers ledgeblock and dropoff are live (friendlyspawn/voodooscroller queries landed with provably unreachable consumers on this tree — no MBF-era `A_Spawn` patch lane, no voodoo dolls — documented windows); the reference's fixes-since-MBF engine arms carry at the tier (repeatable-door reversal identity, checkreload downstate, sight divline y-test, the 64-bit intercept intermediate, generalized crusher walkover, the blockmap-verify consult, the stair cursor tip-tracking restore as an all-tier base-correctness repair plus its comp_stairs arm, and the bouncer damage gate); and the RNG grew the reference's frozen tail (heretic/mbf21/hexen classes), correcting the earlier no-RNG-growth claim. |
| F4 ID24 | local spec | ID24 additive layer (the name's promise) | F3 | spec ready |
| F5 experience completion | local spec | OPL2 music fallback, launcher options, web IndexedDB persistence (L7 writeback), console-logger polish | none (interleave anywhere) | spec ready |
| F6 multiplayer (optional) | local spec | `NetTransport` boundary declaration + lockstep contract; no implementation | all of the above settled | boundary-only spec |
| F7 in-game settings | local spec | `settings` typed registry (L9), persistence via L7, bindings for vanilla menu + F8 UI | F1 (video settings exist), F2 (compat override), F5 (L7 storage, settings blob) | **LANDED**: schema macro + typed descriptors, portable native `woom24.cfg` / web `localStorage` stores, engine-rendered `SETTINGS` hub (VIDEO/GAMEPLAY/AUDIO/CONTROLS), `VideoControl` resize seam; no simulation-affecting setting; user-facing details in `README.md` |
| F8 fullscreen modern UI | local spec | `ui` toolkit backend (L10): screen stack, widget model, input routing, framebuffer primitives — Eternity-Engine-inspired; **visual design deferred** to a Visual Companion session | F7, F1 (presenters) | backend-only spec |
| F9 e2e infra | local spec | engine-framebuffer pixel goldens (wasm `harness` exports + Node scenario runner), host/wasm cross-target hash gate, I_Error overlay + audio-health counters, CI (GitHub Actions), CI-only live-corpus soak (non-blocking) | F1 (frame/pump driver), spec ② (shell exports) | M1-M3 landed (goldens, twin, CI); **M4 landed**: browser golden smoke (playwright/chromium drives the real production wasm artifact `shells/web/www` through boot -> launcher -> menu-driven new game -> E1M1 spawn golden + movement smoke; canvas-only goldens with 5% pixel-ratio tolerance (structural assertions on top, never exact hashes — browser rendering is not bit-deterministic across GPUs); `data-woom24-started` boot-completion DOM marker in the loader; non-blocking `browser-e2e` CI job; runbook `docs/e2e/browser-smoke.md`); **M5 landed**: manifest-driven live-corpus soak (`tests/live_soak.rs` + `tests/fixtures/soak/manifest.json` — external Boom/MBF demos through the real detection path, sha256-verified cache filled OUTSIDE the tests, skip-on-absent, two-run determinism, bless pins; non-blocking CI job with manifest-keyed corpus cache; the selftest entry proves the pipeline fully offline; runbook `docs/e2e/live-soak.md`). **M5 curation pass (2026-10-03)**: four real public DSDA Boom/MBF demos wired in (bless pins committed), replays on the maintainer-supplied pinned `doom2.wad` (new `local` source kind — no legal download, CI skips); first oracle catch recorded (a real cl9 demo overflows wall-texture arithmetic in `r_segs` mid-play, entry withheld — curation report) |
| F10 foundation reform | local spec | freeze-zone + graduation process; per-module `dtmc` extraction with pinned doc templates; module-directory anatomy (`mod.rs` = docs + wiring only); m_fixed-pattern naming (plain-English internal names, upstream-name root shims, `#[export_name]` C-symbol pins) | F9 (golden gates as the graduation safety net) | **COMPLETE**: freeze zone fully graduated (77/77); house idiom codified and propagated tree-wide. F2 complete — M1 backbone+detection+longtics roundtrip; M2 complevel-aware limits; M3 Boom 2.02 tier (codec, killough RNG 83-site classification, capability branches, pool growth, recording+roundtrip); M4 MBF tier (203 codec+detection, RNG classes 51-62 prefix-stable, gate-C knobs/comp[32] queries, friend/enemy infrastructure incl. helper dogs, unconditional 203 fixes, recording+roundtrip). F3-A DeHacked typed-mutation pipeline (lexer/IR/parser); F3-B MBF residue (finale accelerate caller, cfg option writers + parm-pass latch, the variable-friction engine — `T_Friction` thinkers at Boom, the sector-value model + `P_GetFriction`/`P_GetMoveFactor` at MBF, the icy-slide/ice-bob/monster move-factor windows closed; the generalized line-specials port — the 1a decode (`compat/genlin`) + the 1b dispatch (`p_genlin` walk/use/shoot ladders behind `generalized_specials()`, the seven mover spawners over the graduated thinkers, the Boom finder sweeps, the stair-chain lock side-car), closing the F2-M3-T5 desync window at the line-special surface). Documented desync windows: sector-check/sector-active structural ports (the generalized spawners ride the class-split window). Goldens unmoved throughout; every tier carries a record→playback roundtrip golden |

## Settings surface (F7)

The live surface is the `settings` typed registry (`room/src/doom/settings/`) and an engine-rendered
`SETTINGS` hub reached from the main menu; its pages are VIDEO, GAMEPLAY, AUDIO and CONTROLS. Shells
plug in through two extension points: `SettingsStore` (native portable `woom24.cfg` with a
`-config <path>` override; web `localStorage` under `woom24.settings.v1`) and `VideoControl` (raster
and present-surface resize). All V1 settings hardcode `sim_affecting: false` in the schema macro and
assert it in a runtime unit test, so F8 can reskin the same registry without schema changes.

The old Options/Sound page and legacy config file bodies stay in-tree as **Dead Code + References
Only** (user ruling m10102): no live menu path reaches `OptionsMenu` / `OptionsDef` / `options_item`,
and the legacy `m_config` bindings remain the compatibility mirror while settings own the canonical
values.

Iron rules (every spec inherits): (1) landing any unit must leave the full host suite AND the
vanilla demo bit-exact baseline green; (2) interpolation/resolution/widescreen/net never mutate
simulation state; (3) prefer central-table queries > boundary parameterization > in-place hooks
when touching ported code; (4) every unit ships a coverage-list test (snapshot census / behavior
table conformance / demo golden).

## Sequencing

F1 → F2 → F3 → F4 is the long march (F5 interleaves anywhere; F6 last, optional). Rationale:
F1 is self-contained and user-visible, and its demo-golden hardening doubles as the safety net
that certifies "interpolation did not touch the simulation" before compat work begins.

## Vanilla violations

Every shipped emulation of a vanilla DOOM bug or memory violation is cataloged in
`docs/vanilla-workarounds.md` -- binding per `AGENTS.md` (Documentation Standards): adding or
changing a workaround requires updating that catalog in the same change. Each cataloged hook
records its trigger into the diagnostics census `room/src/doom/violations.rs`
(`VanillaViolation` counters -- pure diagnostics, never read by simulation); tests and audits
read `violations::hits(...)` to prove which workarounds a given input exercises. Status: ten
completed entries; the tmbbox trample family needs no emulation beyond the spechit model (G1,
pinned), and the browser ticdup=0 freeze is fixed by the spechit store bound, with the root-cause
audit resolved pending a human browser re-test (G2).

## Open follow-ups (from completed specs)

`woom24-libc` relocation out of `shells/web/` (layering); upstream PRs (doom lint fixes, per-arity CRT
wrappers, SynthEngine extraction); Chinese runtime string sweep before any public release. Closed by F9
(2026-09-26): headless boot smoke (covered by the Node scenario runner + host twin; real-browser smoke
is F9 M4) and the in-framebuffer error screen hook (landed as the shell DOM I_Error overlay, spec-4 E).

`woom24-diag` in-browser forensics (spec-4 defect C): strip `auto_diag_tick`/`woom24_diag_frame` from
the production wasm when defect C closes (browser forensics conclude) — owner: defect-C closure,
tracker: this line.

## Pending audit (2026-09-19, user directive)

**Multi-platform abstraction audit** — after the spec refresh completes: sweep the core for
WASM-specific leakage (cfg gates, wasm-shape assumptions in shared code) and platform couplings that
need abstraction, per the expanded platform roadmap (WASM first; desktop 3 as shipping shells;
Android = control wrapper + WebView over the WASM build). Deliverable: an audit doc + required
boundary changes. Do not start before the spec batch is closed.
