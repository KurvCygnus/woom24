//! Live-corpus soak support (F9 M5): everything the `live_soak` binary's
//! parent and children share -- the strict manifest model, the std-only JSON
//! scanner, a dependency-free SHA-256, the soak cache paths, the demo
//! byte-layout reader and the parent-to-child job spec.
//!
//! Contract highlights (normative; see `docs/e2e/live-soak.md` for the
//! runbook):
//!
//! * The manifest (`tests/fixtures/soak/manifest.json`, override
//!   `WOOM24_SOAK_MANIFEST`) is the single source of truth: every entry names
//!   its kind, IWAD, demo(s), PWADs, drive cap and provenance.
//! * Files resolve "vendored" against the repo root (git-lfs tracked) and
//!   "cache"/"local"/"selftest" against the cache dir (`~/.cache/woom24/soak/`,
//!   override `WOOM24_SOAK_CACHE`). Downloads happen OUTSIDE the tests (the
//!   CI fetch step / the local curl loop -- the tests themselves never touch
//!   the network); an absent file means the entry is SKIPPED with a printed
//!   notice, never a failure. "local" is the hand-supplied variant: a file
//!   with no legal download URL (copyrighted IWADs like doom2.wad) that the
//!   maintainer places into the cache dir under its pinned sha256 -- CI never
//!   fetches it, so local-file entries are maintainer-run oracles.
//! * SHA-256 pins are verified in Rust before any entry runs; a present
//!   file with a wrong hash is a hard failure (stale cache or, for
//!   selftest files, engine drift).
//! * "selftest" files are produced by the test binary itself (an in-engine
//!   recording, the `demo_roundtrip` pattern) into the cache dir, so the
//!   pipeline is fully exercisable offline.
//! * The bless pin (`<fixtures>/<name>.bless.json`) carries, per demo, the
//!   driven tic count, the final `state_hash` and the SHA-256 of the whole
//!   per-tic hash series (each hash as 16 lowercase hex chars + '\n').
//!   `WOOM24_SOAK_BLESS=1` rewrites it instead of comparing.
//!
//! One engine lives per process: the parent test spawns fresh child
//! processes of this same test binary (the `demo_roundtrip` /
//! `scenario_harness` self-exec pattern) and itself never boots the engine.

use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------
// Paths
// ---------------------------------------------------------------------------

/// The room crate's parent -- the repository root (the `find_wad` pattern,
/// `demo_playthrough.rs`). Vendored file names resolve against this.
pub fn repo_root() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..") }

/// The committed soak fixtures: `manifest.json` + the per-entry
/// `<name>.bless.json` pins.
pub fn fixtures_dir() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/soak") }

/// The soak manifest: `WOOM24_SOAK_MANIFEST` or the committed default.
pub fn manifest_path() -> PathBuf
{
    match std::env::var("WOOM24_SOAK_MANIFEST")
    {
        Ok(p) if !p.is_empty() => PathBuf::from(p),
        _ => fixtures_dir().join("manifest.json"),
    }
}

/// The per-entry bless pin (regression snapshot), next to the manifest.
pub fn bless_path(name: &str) -> PathBuf { fixtures_dir().join(format!("{name}.bless.json")) }

/// The soak cache dir: `WOOM24_SOAK_CACHE` or `<home>/.cache/woom24/soak/`
/// (the CI `actions/cache` path; HOME on unix, USERPROFILE on Windows,
/// a temp-dir fallback when neither is set).
pub fn cache_dir() -> PathBuf
{
    if let Ok(p) = std::env::var("WOOM24_SOAK_CACHE")
    {
        if !p.is_empty() { return PathBuf::from(p); }
    }
    let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap_or_default();
    if home.is_empty() { return std::env::temp_dir().join("woom24-soak-cache"); }
    PathBuf::from(home).join(".cache").join("woom24").join("soak")
}

/// Whether the run is in BLESS mode (rewrite the pins instead of comparing).
pub fn bless_mode() -> bool { std::env::var("WOOM24_SOAK_BLESS").as_deref() == Ok("1") }

// ---------------------------------------------------------------------------
// Minimal strict JSON scanner (std only; serde is not an approved crate).
// Mirrors the `scenario_harness` scanner's shape; trimmed to the soak needs.
// ---------------------------------------------------------------------------

enum JValue
{
    Null,
    Num(f64),
    Str(String),
    Arr(Vec<JValue>),
    Obj(Vec<(String, JValue)>),
}

impl JValue
{
    fn type_name(&self) -> &'static str
    {
        match self
        {
            JValue::Null => "null",
            JValue::Num(_) => "number",
            JValue::Str(_) => "string",
            JValue::Arr(_) => "array",
            JValue::Obj(_) => "object",
        }
    }

    fn as_object(&self) -> Result<&[(String, JValue)], String>
    {
        match self
        {
            JValue::Obj(o) => Ok(o),
            other => Err(format!("expected object, got {}", other.type_name())),
        }
    }

    fn as_array(&self) -> Result<&[JValue], String>
    {
        match self
        {
            JValue::Arr(a) => Ok(a),
            other => Err(format!("expected array, got {}", other.type_name())),
        }
    }

    fn as_str(&self) -> Result<&str, String>
    {
        match self
        {
            JValue::Str(s) => Ok(s),
            other => Err(format!("expected string, got {}", other.type_name())),
        }
    }

    /// Finite integral view of a JSON number (the manifest only carries
    /// non-negative integers).
    fn as_int(&self) -> Result<i64, String>
    {
        let n = match self
        {
            JValue::Num(n) => *n,
            other => return Err(format!("expected number, got {}", other.type_name())),
        };
        // Round-trip check: rejects fractions, infinities, NaN and anything
        // outside the i64 domain in one comparison.
        if !n.is_finite() || (n as i64) as f64 != n
        {
            return Err(format!("expected integer, got {n}"));
        }
        Ok(n as i64)
    }
}

struct JParser<'a>
{
    b: &'a [u8],
    i: usize,
}

impl<'a> JParser<'a>
{
    fn new(s: &'a str) -> Self { JParser { b: s.as_bytes(), i: 0 } }

    fn ws(&mut self)
    {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace()
        {
            self.i += 1;
        }
    }

    fn peek(&mut self) -> Result<u8, String>
    {
        self.ws();
        self.b.get(self.i).copied().ok_or_else(|| "unexpected end of JSON".to_string())
    }

    fn eat(&mut self, c: u8) -> Result<(), String>
    {
        if self.peek()? == c
        {
            self.i += 1;
            Ok(())
        }
        else
        {
            Err(format!("expected '{}' at byte {}", c as char, self.i))
        }
    }

    fn lit(&mut self, word: &str) -> Result<(), String>
    {
        if self.b[self.i..].starts_with(word.as_bytes())
        {
            self.i += word.len();
            Ok(())
        }
        else
        {
            Err(format!("invalid literal at byte {}", self.i))
        }
    }

    fn value(&mut self) -> Result<JValue, String>
    {
        match self.peek()?
        {
            b'n' =>
            {
                self.lit("null")?;
                Ok(JValue::Null)
            }
            // The soak schema carries no boolean fields, so `true`/`false`
            // are rejected with a schema-shaped error instead of being
            // parsed into an unused variant.
            b't' | b'f' => Err("the soak schema has no boolean values (a boolean appeared where a string/number belongs)".to_string()),
            b'"' => Ok(JValue::Str(self.string()?)),
            b'[' =>
            {
                self.i += 1;
                let mut out = Vec::new();
                if self.peek()? == b']'
                {
                    self.i += 1;
                    return Ok(JValue::Arr(out));
                }
                loop
                {
                    out.push(self.value()?);
                    match self.peek()?
                    {
                        b',' => self.i += 1,
                        b']' =>
                        {
                            self.i += 1;
                            return Ok(JValue::Arr(out));
                        }
                        _ => return Err(format!("expected ',' or ']' at byte {}", self.i)),
                    }
                }
            }
            b'{' =>
            {
                self.i += 1;
                let mut out: Vec<(String, JValue)> = Vec::new();
                if self.peek()? == b'}'
                {
                    self.i += 1;
                    return Ok(JValue::Obj(out));
                }
                loop
                {
                    let key = self.string()?;
                    self.eat(b':')?;
                    let val = self.value()?;
                    // JSON.parse semantics: a duplicate key's last value wins.
                    match out.iter_mut().find(|(k, _)| *k == key)
                    {
                        Some(slot) => slot.1 = val,
                        None => out.push((key, val)),
                    }
                    match self.peek()?
                    {
                        b',' => self.i += 1,
                        b'}' =>
                        {
                            self.i += 1;
                            return Ok(JValue::Obj(out));
                        }
                        _ => return Err(format!("expected ',' or '}}' at byte {}", self.i)),
                    }
                }
            }
            _ => self.number(),
        }
    }

    fn string(&mut self) -> Result<String, String>
    {
        self.eat(b'"')?;
        let mut out = String::new();
        loop
        {
            let c = self.b.get(self.i).copied().ok_or("unterminated string")?;
            self.i += 1;
            match c
            {
                b'"' => return Ok(out),
                b'\\' =>
                {
                    let e = self.b.get(self.i).copied().ok_or("bad escape")?;
                    self.i += 1;
                    match e
                    {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'n' => out.push('\n'),
                        b't' => out.push('\t'),
                        b'r' => out.push('\r'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'u' =>
                        {
                            if self.i + 4 > self.b.len()
                            {
                                return Err("truncated \\u escape".to_string());
                            }
                            let hex = std::str::from_utf8(&self.b[self.i..self.i + 4]).
                                map_err(|_| "bad \\u escape")?;
                            let cp = u32::from_str_radix(hex, 16).map_err(|_| "bad \\u escape")?;
                            self.i += 4;
                            let ch = char::from_u32(cp).ok_or("\\u escape is a surrogate (not supported)")?;
                            out.push(ch);
                        }
                        _ => return Err("unsupported escape".to_string()),
                    }
                }
                0 => return Err("NUL byte in string value".to_string()),
                _ =>
                {
                    // Multi-byte UTF-8 passes through byte-wise: the bytes are
                    // re-interpreted as UTF-8 wholesale because `out` only ever
                    // receives full characters from valid UTF-8 input (the
                    // source &str guarantees it).
                    out.push(c as char);
                }
            }
        }
    }

    fn number(&mut self) -> Result<JValue, String>
    {
        let start = self.i;
        if self.b.get(self.i) == Some(&b'-')
        {
            self.i += 1;
        }
        while matches!(self.b.get(self.i), Some(c) if c.is_ascii_digit())
        {
            self.i += 1;
        }
        if self.b.get(self.i) == Some(&b'.')
        {
            self.i += 1;
            while matches!(self.b.get(self.i), Some(c) if c.is_ascii_digit())
            {
                self.i += 1;
            }
        }
        if matches!(self.b.get(self.i), Some(&b'e') | Some(&b'E'))
        {
            self.i += 1;
            if matches!(self.b.get(self.i), Some(&b'+') | Some(&b'-'))
            {
                self.i += 1;
            }
            while matches!(self.b.get(self.i), Some(c) if c.is_ascii_digit())
            {
                self.i += 1;
            }
        }
        let text = std::str::from_utf8(&self.b[start..self.i]).map_err(|_| "bad number bytes")?;
        if text.is_empty() || text == "-"
        {
            return Err(format!("expected number at byte {start}"));
        }
        text.parse::<f64>().map(JValue::Num).map_err(|e| format!("bad number {text:?}: {e}"))
    }
}

fn parse_json(text: &str) -> Result<JValue, String>
{
    let mut p = JParser::new(text);
    let v = p.value()?;
    p.ws();
    if p.i != p.b.len()
    {
        return Err("trailing characters after JSON".to_string());
    }
    Ok(v)
}

// --- JSON document helpers (the scenario_harness accessor set) ---

/// Object-key set check: unknown keys are a hard error (the schema is the
/// corpus contract; silently ignored keys would mask drift).
fn jkeys_ok(obj: &[(String, JValue)], allowed: &[&str], what: &str) -> Result<(), String>
{
    for (k, _) in obj
    {
        if !allowed.contains(&k.as_str())
        {
            return Err(format!("{what}: unknown key \"{k}\""));
        }
    }
    Ok(())
}

fn jget<'a>(obj: &'a [(String, JValue)], key: &str) -> Option<&'a JValue>
{
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn jreq<'a>(obj: &'a [(String, JValue)], key: &str, what: &str) -> Result<&'a JValue, String>
{
    jget(obj, key).ok_or_else(|| format!("{what}: missing \"{key}\""))
}

fn j_string(v: &JValue, what: &str) -> Result<String, String>
{
    v.as_str().map_err(|e| format!("{what}: {e}")).map(str::to_string)
}

fn j_nonempty_string(v: &JValue, what: &str) -> Result<String, String>
{
    let s = j_string(v, what)?;
    if s.is_empty()
    {
        return Err(format!("{what}: must be a non-empty string"));
    }
    Ok(s)
}

fn j_nonneg_int(v: &JValue, what: &str) -> Result<i64, String>
{
    let n = v.as_int().map_err(|e| format!("{what}: {e}"))?;
    if n < 0
    {
        return Err(format!("{what}: must be a non-negative integer"));
    }
    Ok(n)
}

/// Escape one string for the hand-rolled writers (job spec, bless doc):
/// the same escaping rules the scanner above accepts.
pub fn json_string(out: &mut String, s: &str)
{
    out.push('"');
    for c in s.chars()
    {
        match c
        {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

// ---------------------------------------------------------------------------
// SHA-256 (FIPS 180-4, std only -- the corpus verification must be
// self-contained in the test binary, zero new crates)
// ---------------------------------------------------------------------------

/// The round constants (FIPS 180-4 section 4.2.3, first 64 primes).
const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// SHA-256 of `data` (FIPS 180-4). One-shot over a full copy: the soak
/// files are at most tens of MiB and this is offline test tooling.
pub fn sha256(data: &[u8]) -> [u8; 32]
{
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while padded.len() % 64 != 56
    {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let (blocks, _tail) = padded.as_chunks::<64>();
    for block in blocks
    {
        let mut w = [0u32; 64];
        for (t, word) in block.as_chunks::<4>().0.iter().enumerate()
        {
            w[t] = u32::from_be_bytes(*word);
        }
        for t in 16..64
        {
            let s0 = w[t - 15].rotate_right(7) ^ w[t - 15].rotate_right(18) ^ (w[t - 15] >> 3);
            let s1 = w[t - 2].rotate_right(17) ^ w[t - 2].rotate_right(19) ^ (w[t - 2] >> 10);
            w[t] = w[t - 16].wrapping_add(s0).wrapping_add(w[t - 7]).wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d) = (h[0], h[1], h[2], h[3]);
        let (mut e, mut f, mut g, mut hh) = (h[4], h[5], h[6], h[7]);
        for t in 0..64
        {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[t]).wrapping_add(w[t]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate()
    {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// Lowercase hex of a digest (the manifest pin format).
pub fn to_hex32(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }

/// Read `path` and verify its SHA-256 against the lowercase-hex pin.
pub fn verify_sha256(path: &Path, expected_hex: &str, what: &str) -> Result<(), String>
{
    let bytes = std::fs::read(path).map_err(|e| format!("{what}: cannot read {}: {e}", path.display()))?;
    let actual = to_hex32(&sha256(&bytes));
    if actual != expected_hex
    {
        return Err(format!(
            "{what}: sha256 mismatch on {} - manifest pins {expected_hex}, file hashes {actual} \
             (stale/corrupt cache, wrong upload, or engine drift on a selftest file)",
            path.display()
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Manifest model + strict parse
// ---------------------------------------------------------------------------

/// The demo format family an entry replays (drives the detection assertion
/// and the tic-count byte layout). Additive by schema version bump: new
/// kinds land here together with the parser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoakKind
{
    Boom,
    Mbf,
}

impl SoakKind
{
    pub fn parse(s: &str) -> Result<Self, String>
    {
        match s
        {
            "boom" => Ok(SoakKind::Boom),
            "mbf" => Ok(SoakKind::Mbf),
            other => Err(format!("\"kind\" must be \"boom\" or \"mbf\", got \"{other}\"")),
        }
    }

    pub fn as_str(self) -> &'static str
    {
        match self
        {
            SoakKind::Boom => "boom",
            SoakKind::Mbf => "mbf",
        }
    }
}

/// Where a manifest file comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoakSource
{
    /// Repo-tracked (git-lfs) file, resolved against the repo root.
    Vendored,
    /// Downloaded into the cache dir by the OUTSIDE-the-tests fetch step.
    Cache,
    /// Hand-supplied pinned file in the cache dir: no legal download URL
    /// exists (copyrighted IWADs like doom2.wad), so nobody fetches it --
    /// the maintainer places it under its sha256 pin and entries that need
    /// it skip wherever it is absent (CI included). Verified like any pin
    /// when present.
    Local,
    /// Produced by the test binary itself (in-engine recording into the
    /// cache dir) -- the offline pipeline proof.
    Selftest,
}

/// One IWAD/demo/PWAD reference in the manifest.
#[derive(Debug, Clone)]
pub struct SoakFile
{
    pub source: SoakSource,
    /// Vendored: repo-root-relative path. Cache/local/selftest: file name
    /// inside the cache dir. Demos must end in ".lmp" (the engine's
    /// `-playdemo` file path demands the extension).
    pub file: String,
    /// Cache files only: the URL the external fetch step downloads from.
    /// A `.zip` URL means the fetch step downloads the archive and extracts
    /// its single `.lmp` under `file` (DSDA serves demos only as zips).
    pub url: Option<String>,
    /// Lowercase-hex SHA-256 pin; required for cache/local/selftest,
    /// optional for vendored (the vendored WADs' provenance lives in
    /// docs/e2e/fixtures.md).
    pub sha256: Option<String>,
}

/// One soak entry: a boot configuration plus the demo(s) replayed through
/// the real detection path.
#[derive(Debug, Clone)]
pub struct SoakEntry
{
    pub name: String,
    pub kind: SoakKind,
    pub iwad: SoakFile,
    pub demos: Vec<SoakFile>,
    pub pwads: Vec<SoakFile>,
    /// Drive cap per demo run (tics). A demo shorter than the cap is driven
    /// to its own length (the marker tic is never consumed).
    pub max_tics: u32,
    /// Inline provenance; the human-readable record of where the demo came
    /// from (mirrors the docs/e2e fixtures discipline).
    pub provenance: String,
}

/// The parsed manifest document.
#[derive(Debug, Clone)]
pub struct SoakManifest
{
    pub version: u32,
    pub entries: Vec<SoakEntry>,
}

fn valid_sha256_hex(s: &str) -> Result<(), String>
{
    if s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
    {
        return Ok(());
    }
    Err("must be exactly 64 hex characters".to_string())
}

fn valid_entry_name(name: &str) -> Result<(), String>
{
    if name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Ok(());
    }
    Err("must be ASCII alphanumeric plus '-', '_', '.' (it names the bless pin and log lines)".to_string())
}

fn parse_soak_file(v: &JValue, what: &str) -> Result<SoakFile, String>
{
    let obj = v.as_object().map_err(|e| format!("{what}: {e}"))?;
    jkeys_ok(obj, &["source", "file", "url", "sha256"], what)?;
    let source = match j_string(jreq(obj, "source", what)?, &format!("{what} \"source\""))?.as_str()
    {
        "vendored" => SoakSource::Vendored,
        "cache" => SoakSource::Cache,
        "local" => SoakSource::Local,
        "selftest" => SoakSource::Selftest,
        other => return Err(format!(
            "{what} \"source\" must be \"vendored\", \"cache\", \"local\" or \"selftest\", got \"{other}\""
        )),
    };
    let file = j_nonempty_string(jreq(obj, "file", what)?, &format!("{what} \"file\""))?;
    let url = match jget(obj, "url")
    {
        None => None,
        Some(u) => Some(j_nonempty_string(u, &format!("{what} \"url\""))?),
    };
    let sha256 = match jget(obj, "sha256")
    {
        None => None,
        Some(s) =>
        {
            let hex = j_nonempty_string(s, &format!("{what} \"sha256\""))?.to_ascii_lowercase();
            valid_sha256_hex(&hex).map_err(|e| format!("{what} \"sha256\": {e}"))?;
            Some(hex)
        }
    };
    let f = SoakFile { source, file, url, sha256 };
    match f.source
    {
        SoakSource::Vendored =>
        {
            if f.url.is_some()
            {
                return Err(format!("{what}: \"url\" is forbidden on a vendored file (downloads never happen in-test)"));
            }
        }
        SoakSource::Cache =>
        {
            if f.url.is_none()
            {
                return Err(format!("{what}: a cache file requires \"url\" (the external fetch step reads it)"));
            }
            if f.sha256.is_none()
            {
                return Err(format!("{what}: a cache file requires \"sha256\""));
            }
        }
        SoakSource::Local =>
        {
            if f.url.is_some()
            {
                return Err(format!(
                    "{what}: \"url\" is forbidden on a local file (no legal download exists -- supply it by hand)"
                ));
            }
            if f.sha256.is_none()
            {
                return Err(format!("{what}: a local file requires \"sha256\" (the hand-placed bytes are pinned)"));
            }
        }
        SoakSource::Selftest =>
        {
            if f.url.is_some()
            {
                return Err(format!("{what}: \"url\" is forbidden on a selftest file (it is produced in-engine)"));
            }
            if f.sha256.is_none()
            {
                return Err(format!("{what}: a selftest file requires \"sha256\" (the recorded bytes are pinned)"));
            }
        }
    }
    Ok(f)
}

fn parse_soak_entry(v: &JValue, what: &str) -> Result<SoakEntry, String>
{
    let obj = v.as_object().map_err(|e| format!("{what}: {e}"))?;
    let keys = ["name", "kind", "iwad", "demos", "pwads", "max_tics", "provenance"];
    jkeys_ok(obj, &keys, what)?;
    for key in keys
    {
        if jget(obj, key).is_none()
        {
            return Err(format!("{what}: missing \"{key}\""));
        }
    }
    let name = j_nonempty_string(jreq(obj, "name", what)?, &format!("{what} \"name\""))?;
    valid_entry_name(&name).map_err(|e| format!("{what} \"name\" {name:?}: {e}"))?;
    let kind = SoakKind::parse(&j_string(jreq(obj, "kind", what)?, &format!("{what} \"kind\""))?)
        .map_err(|e| format!("{what}: {e}"))?;

    let iwad = parse_soak_file(jreq(obj, "iwad", what)?, &format!("{what} \"iwad\""))?;
    if iwad.source == SoakSource::Selftest
    {
        return Err(format!("{what}: the IWAD cannot be \"selftest\" (only demos are produced in-engine)"));
    }

    let demos_v = jreq(obj, "demos", what)?;
    let demos_arr = demos_v.as_array().map_err(|e| format!("{what} \"demos\": {e}"))?;
    if demos_arr.is_empty()
    {
        return Err(format!("{what} \"demos\": must be a non-empty array"));
    }
    let mut demos = Vec::with_capacity(demos_arr.len());
    for (i, dv) in demos_arr.iter().enumerate()
    {
        let d = parse_soak_file(dv, &format!("{what} demos[{i}]"))?;
        if !d.file.ends_with(".lmp")
        {
            return Err(format!("{what} demos[{i}] \"file\": must end in \".lmp\" (the engine's -playdemo file path)"));
        }
        demos.push(d);
    }

    let pwads_v = jreq(obj, "pwads", what)?;
    let pwads_arr = pwads_v.as_array().map_err(|e| format!("{what} \"pwads\": {e}"))?;
    let mut pwads = Vec::with_capacity(pwads_arr.len());
    for (i, pv) in pwads_arr.iter().enumerate()
    {
        pwads.push(parse_soak_file(pv, &format!("{what} pwads[{i}]"))?);
    }

    let max_tics = j_nonneg_int(jreq(obj, "max_tics", what)?, &format!("{what} \"max_tics\""))?;
    if max_tics == 0
    {
        return Err(format!("{what} \"max_tics\": must be at least 1"));
    }
    let max_tics = u32::try_from(max_tics).map_err(|_| format!("{what} \"max_tics\": exceeds the u32 domain"))?;
    let provenance = j_nonempty_string(jreq(obj, "provenance", what)?, &format!("{what} \"provenance\""))?;

    Ok(SoakEntry { name, kind, iwad, demos, pwads, max_tics, provenance })
}

/// Parse the soak manifest with the scenario manifest's strictness: unknown
/// keys and shapes fail loudly because the schema is the corpus contract.
pub fn parse_soak_manifest(text: &str, label: &str) -> Result<SoakManifest, String>
{
    let doc = parse_json(text).map_err(|e| format!("soak manifest {label}: invalid JSON: {e}"))?;
    let obj = doc.
        as_object().
        map_err(|e| format!("soak manifest {label}: top level must be an object: {e}"))?;
    jkeys_ok(obj, &["version", "entries"], &format!("soak manifest {label}"))?;
    let version = j_nonneg_int(jreq(obj, "version", &format!("soak manifest {label}"))?, "soak manifest \"version\"")?;
    if version != 1
    {
        return Err(format!("soak manifest {label}: unsupported \"version\" {version} (this binary speaks version 1)"));
    }
    let entries_v = jreq(obj, "entries", &format!("soak manifest {label}"))?;
    let entries_arr = entries_v.as_array().map_err(|e| format!("soak manifest {label} \"entries\": {e}"))?;
    if entries_arr.is_empty()
    {
        return Err(format!("soak manifest {label}: \"entries\" must be a non-empty array"));
    }
    let mut entries = Vec::with_capacity(entries_arr.len());
    for (i, ev) in entries_arr.iter().enumerate()
    {
        entries.push(parse_soak_entry(ev, &format!("soak manifest {label} entries[{i}]"))?);
    }
    for pair in entries.windows(2)
    {
        if pair[0].name == pair[1].name
        {
            return Err(format!("soak manifest {label}: duplicate entry name \"{}\"", pair[0].name));
        }
    }
    Ok(SoakManifest { version: 1, entries })
}

// ---------------------------------------------------------------------------
// File resolution (vendored repo path / cache dir) + skip semantics
// ---------------------------------------------------------------------------

/// The outcome of resolving one manifest file against the disk.
pub enum Resolved
{
    Found(PathBuf),
    /// The file is absent: the ENTRY is skipped with this printed reason
    /// (never a failure -- downloads live outside the tests).
    Missing(String),
}

/// Resolve a manifest file reference to an absolute path.
pub fn resolve_soak_file(f: &SoakFile) -> Resolved
{
    let path = match f.source
    {
        SoakSource::Vendored => repo_root().join(&f.file),
        SoakSource::Cache | SoakSource::Local | SoakSource::Selftest => cache_dir().join(&f.file),
    };
    match path.canonicalize()
    {
        Ok(p) => Resolved::Found(strip_verbatim(&p)),
        Err(e) =>
        {
            let reason = match f.source
            {
                SoakSource::Vendored =>
                    format!("vendored file {} not found ({e}) - is the git-lfs checkout present?", f.file),
                SoakSource::Cache =>
                    format!("cache file {} absent ({e}) - run the fetch command (docs/e2e/live-soak.md)", f.file),
                SoakSource::Local =>
                    format!(
                        "local file {} absent ({e}) - no legal download exists; supply it by hand \
                         (docs/e2e/live-soak.md)",
                        f.file
                    ),
                SoakSource::Selftest =>
                    format!("selftest cache file {} absent and could not be checked ({e})", f.file),
            };
            Resolved::Missing(reason)
        }
    }
}

/// Windows `canonicalize` yields `\\?\C:\...` verbatim paths; the engine's
/// lump-name derivation from a `-playdemo` file path truncates that prefix
/// into a meaningless 8-char name. Strip it: the remainder is already
/// absolute and normal. Non-UTF-8 remainders keep the original path.
fn strip_verbatim(p: &Path) -> PathBuf
{
    let bytes = p.as_os_str().as_encoded_bytes();
    if bytes.starts_with(br"\\?\")
    {
        match std::str::from_utf8(&bytes[4..])
        {
            Ok(s) => PathBuf::from(s),
            Err(_) => p.to_path_buf(),
        }
    }
    else
    {
        p.to_path_buf()
    }
}

// ---------------------------------------------------------------------------
// Demo byte layout (the parent's tic-count read, mirroring the
// demo_roundtrip structural pins)
// ---------------------------------------------------------------------------

/// Vanilla demo end marker (`g_game` consts; Boom/MBF write the same byte).
pub const DEMOMARKER: u8 = 0x80;

/// Boom/MBF shared header length (boom g_game.c:1886-1924; the MBF v203
/// extension extends the options block inside the same 109-byte header).
pub const BOOM_HEADER_LEN: usize = 109;

/// Number of demo tics in `bytes`, or None when the byte layout does not
/// parse as `kind` (Boom/MBF: 109-byte header + 4-byte tics + one
/// DEMOMARKER). A None here hard-fails the entry before any engine boot:
/// the file was hash-verified, so an unparseable layout is a corpus error.
///
/// The scan is the ENGINE-FAITHFUL walk, not a whole-file arithmetic check:
/// tics are read in 4-byte steps from the header end until the first `0x80`
/// at a tic boundary (the reader checks that byte before each tic). This
/// matters because prboom+/dsda-doom append an extended-metadata block
/// (PWAD/FEATURES/PORTNAME/VERSION/CMDLINE records) AFTER the end marker --
/// real cl9 corpus demos carry it, the engine never reads past the marker,
/// and a whole-file remainder check would reject those files outright. The
/// first-marker rule also means a multi-block movie demo counts its first
/// level block only, which is exactly the block the capped drive plays.
pub fn demo_tic_count(kind: SoakKind, bytes: &[u8]) -> Option<u64>
{
    match kind
    {
        SoakKind::Boom | SoakKind::Mbf =>
        {
            let mut pos = BOOM_HEADER_LEN;
            while pos < bytes.len() && bytes[pos] != DEMOMARKER
            {
                pos += 4;
            }
            // pos is past-or-at len (no marker at any tic boundary -- a
            // truncated or ragged file, which the engine would starve on)
            // or on the first tic-boundary marker (the engine's stop point,
            // wherever the bytes after it continue).
            if pos >= bytes.len() || pos == BOOM_HEADER_LEN
            {
                return None;
            }
            Some(((pos - BOOM_HEADER_LEN) / 4) as u64)
        }
    }
}

// ---------------------------------------------------------------------------
// Parent-to-child job spec (env-carried JSON, one process per role run)
// ---------------------------------------------------------------------------

/// The record role: `-complevel <kind> -record <stem>` + the hold drive.
pub const ROLE_RECORD: &str = "soak_record_child";
/// The playback role: `-playdemo <demo>` + the capped drive.
pub const ROLE_PLAY: &str = "soak_playback_child";

/// Everything a child process needs to boot and drive one engine.
#[derive(Debug, Clone, PartialEq)]
pub struct JobSpec
{
    /// [`ROLE_RECORD`] or [`ROLE_PLAY`] (the child double-checks it against
    /// the role env).
    pub role: String,
    /// Entry name (logging only).
    pub name: String,
    pub kind: SoakKind,
    /// Absolute IWAD path.
    pub iwad: String,
    /// Absolute PWAD paths (played with `-file`, in order).
    pub pwads: Vec<String>,
    /// Absolute demo path (play role; None for record).
    pub demo: Option<String>,
    /// Record role: the demo file stem the engine writes (`<stem>.lmp`
    /// lands in the child's CWD).
    pub stem: String,
    /// Tics driven after the boot tic is counted (play: the capped drive
    /// count; record: the drive length).
    pub tics: u64,
    /// Record role: tics 1..=hold_tics hold `key_right` (payload for the
    /// turn bytes); 0 for play.
    pub hold_tics: u64,
}

/// Serialize the job spec (fixed field order; absolute paths may carry
/// backslashes on Windows -- `json_string` escapes them).
pub fn job_spec_json(j: &JobSpec) -> String
{
    let mut s = String::from("{\"role\":");
    json_string(&mut s, &j.role);
    s.push_str(",\"name\":");
    json_string(&mut s, &j.name);
    s.push_str(",\"kind\":");
    json_string(&mut s, j.kind.as_str());
    s.push_str(",\"iwad\":");
    json_string(&mut s, &j.iwad);
    s.push_str(",\"pwads\":[");
    for (i, p) in j.pwads.iter().enumerate()
    {
        if i > 0
        {
            s.push(',');
        }
        json_string(&mut s, p);
    }
    s.push_str("],\"demo\":");
    match &j.demo
    {
        Some(d) => json_string(&mut s, d),
        None => s.push_str("null"),
    }
    s.push_str(",\"stem\":");
    json_string(&mut s, &j.stem);
    s.push_str(&format!(",\"tics\":{},\"hold_tics\":{}}}", j.tics, j.hold_tics));
    s
}

/// Strict parse of the job spec (the child's view; unknown keys fail).
pub fn parse_job_spec(text: &str) -> Result<JobSpec, String>
{
    let doc = parse_json(text).map_err(|e| format!("job spec: invalid JSON: {e}"))?;
    let obj = doc.as_object().map_err(|e| format!("job spec: top level must be an object: {e}"))?;
    let keys = ["role", "name", "kind", "iwad", "pwads", "demo", "stem", "tics", "hold_tics"];
    jkeys_ok(obj, &keys, "job spec")?;
    for key in keys
    {
        if jget(obj, key).is_none()
        {
            return Err(format!("job spec: missing \"{key}\""));
        }
    }
    let role = j_nonempty_string(jreq(obj, "role", "job spec")?, "job spec \"role\"")?;
    if role != ROLE_RECORD && role != ROLE_PLAY
    {
        return Err(format!("job spec \"role\" must be \"{ROLE_RECORD}\" or \"{ROLE_PLAY}\", got \"{role}\""));
    }
    let name = j_nonempty_string(jreq(obj, "name", "job spec")?, "job spec \"name\"")?;
    let kind = SoakKind::parse(&j_string(jreq(obj, "kind", "job spec")?, "job spec \"kind\"")?)
        .map_err(|e| format!("job spec: {e}"))?;
    let iwad = j_nonempty_string(jreq(obj, "iwad", "job spec")?, "job spec \"iwad\"")?;
    let pwads_v = jreq(obj, "pwads", "job spec")?;
    let pwads_arr = pwads_v.as_array().map_err(|e| format!("job spec \"pwads\": {e}"))?;
    let pwads = pwads_arr.
        iter().
        enumerate().
        map(|(i, x)| j_string(x, &format!("job spec \"pwads\"[{i}]"))).
        collect::<Result<Vec<_>, _>>()?;
    let demo = match jreq(obj, "demo", "job spec")?
    {
        JValue::Null => None,
        v => Some(j_nonempty_string(v, "job spec \"demo\"")?),
    };
    let stem = j_nonempty_string(jreq(obj, "stem", "job spec")?, "job spec \"stem\"")?;
    let tics = j_nonneg_int(jreq(obj, "tics", "job spec")?, "job spec \"tics\"")?;
    let tics = u64::try_from(tics).map_err(|_| "job spec \"tics\": negative".to_string())?;
    let hold_tics = j_nonneg_int(jreq(obj, "hold_tics", "job spec")?, "job spec \"hold_tics\"")?;
    let hold_tics = u64::try_from(hold_tics).map_err(|_| "job spec \"hold_tics\": negative".to_string())?;
    Ok(JobSpec { role, name, kind, iwad, pwads, demo, stem, tics, hold_tics })
}

// ---------------------------------------------------------------------------
// Bless pin (final-state regression snapshot, one per entry, positionally
// aligned with the manifest demos array)
// ---------------------------------------------------------------------------

/// One demo's pin inside a bless document.
#[derive(Debug, Clone, PartialEq)]
pub struct BlessDemo
{
    /// The cache file name this pin belongs to (guards against manifest
    /// reordering).
    pub file: String,
    pub tics: u64,
    /// Final `state_hash` after the last driven tic, `0x%016x`.
    pub final_state_hash: String,
    /// SHA-256 over the per-tic series text (each hash as 16 lowercase hex
    /// chars + '\n', in drive order).
    pub series_sha256: String,
}

/// The per-entry bless document (`<fixtures>/<name>.bless.json`).
#[derive(Debug, Clone, PartialEq)]
pub struct BlessDoc
{
    pub version: u32,
    pub name: String,
    pub kind: SoakKind,
    pub demos: Vec<BlessDemo>,
}

pub fn bless_doc_json(b: &BlessDoc) -> String
{
    let mut s = String::from("{\"version\":1,\"name\":");
    json_string(&mut s, &b.name);
    s.push_str(",\"kind\":");
    json_string(&mut s, b.kind.as_str());
    s.push_str(",\"demos\":[");
    for (i, d) in b.demos.iter().enumerate()
    {
        if i > 0
        {
            s.push(',');
        }
        s.push_str("{\"file\":");
        json_string(&mut s, &d.file);
        s.push_str(&format!(",\"tics\":{}", d.tics));
        s.push_str(",\"final_state_hash\":");
        json_string(&mut s, &d.final_state_hash);
        s.push_str(",\"series_sha256\":");
        json_string(&mut s, &d.series_sha256);
        s.push('}');
    }
    s.push_str("]}");
    s
}

pub fn parse_bless_doc(text: &str) -> Result<BlessDoc, String>
{
    let doc = parse_json(text).map_err(|e| format!("bless doc: invalid JSON: {e}"))?;
    let obj = doc.as_object().map_err(|e| format!("bless doc: top level must be an object: {e}"))?;
    let keys = ["version", "name", "kind", "demos"];
    jkeys_ok(obj, &keys, "bless doc")?;
    for key in keys
    {
        if jget(obj, key).is_none()
        {
            return Err(format!("bless doc: missing \"{key}\""));
        }
    }
    let version = j_nonneg_int(jreq(obj, "version", "bless doc")?, "bless doc \"version\"")?;
    if version != 1
    {
        return Err(format!("bless doc: unsupported \"version\" {version}"));
    }
    let name = j_nonempty_string(jreq(obj, "name", "bless doc")?, "bless doc \"name\"")?;
    let kind = SoakKind::parse(&j_string(jreq(obj, "kind", "bless doc")?, "bless doc \"kind\"")?)
        .map_err(|e| format!("bless doc: {e}"))?;
    let demos_v = jreq(obj, "demos", "bless doc")?;
    let demos_arr = demos_v.as_array().map_err(|e| format!("bless doc \"demos\": {e}"))?;
    let mut demos = Vec::with_capacity(demos_arr.len());
    for (i, dv) in demos_arr.iter().enumerate()
    {
        let what = format!("bless doc demos[{i}]");
        let dobj = dv.as_object().map_err(|e| format!("{what}: {e}"))?;
        let dkeys = ["file", "tics", "final_state_hash", "series_sha256"];
        jkeys_ok(dobj, &dkeys, &what)?;
        for key in dkeys
        {
            if jget(dobj, key).is_none()
            {
                return Err(format!("{what}: missing \"{key}\""));
            }
        }
        demos.push(BlessDemo {
            file: j_nonempty_string(jreq(dobj, "file", &what)?, &format!("{what} \"file\""))?,
            tics: j_nonneg_int(jreq(dobj, "tics", &what)?, &format!("{what} \"tics\""))? as u64,
            final_state_hash: j_nonempty_string(
                jreq(dobj, "final_state_hash", &what)?,
                &format!("{what} \"final_state_hash\""),
            )?,
            series_sha256: j_nonempty_string(jreq(dobj, "series_sha256", &what)?, &format!("{what} \"series_sha256\""))?,
        });
    }
    Ok(BlessDoc { version: 1, name, kind, demos })
}

/// The series text digested into [`BlessDemo::series_sha256`].
pub fn series_text(series: &[(u64, u64)]) -> String
{
    let mut s = String::with_capacity(series.len() * 17);
    for (tic, hash) in series
    {
        s.push_str(&format!("{tic:016x}{hash:016x}\n"));
    }
    s
}

// ---------------------------------------------------------------------------
// Unit tests (offline; the FIPS vectors are the SHA-256 oracle)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn sha256_matches_the_fips_vectors()
    {
        // FIPS 180-4 / the NIST CAVP standard three plus the two-block
        // message: empty, "abc", the two-block alphabet string, and the
        // one-million-'a' vector.
        assert_eq!(
            to_hex32(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            to_hex32(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            to_hex32(&sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        let million = vec![b'a'; 1_000_000];
        assert_eq!(
            to_hex32(&sha256(&million)),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn sha256_is_block_boundary_safe()
    {
        // Lengths around the 55/56/64-byte padding boundaries must all differ
        // (a classic off-by-one in hand-rolled padding).
        let base = [b'x'; 200];
        let mut seen = std::collections::HashSet::new();
        for len in 54..=66
        {
            seen.insert(to_hex32(&sha256(&base[..len])));
        }
        assert_eq!(seen.len(), 13, "each boundary length must hash distinctly");
    }

    fn committed_manifest_text() -> String
    {
        let path = fixtures_dir().join("manifest.json");
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("fixture {} unreadable: {e}", path.display()))
    }

    #[test]
    fn parses_the_committed_manifest()
    {
        let m = parse_soak_manifest(&committed_manifest_text(), "manifest.json").unwrap();
        assert_eq!(m.version, 1);
        assert_eq!(m.entries.len(), 6);
        // entries[0] stays the offline pipeline proof.
        let e = &m.entries[0];
        assert_eq!(e.name, "boom-selftest");
        assert_eq!(e.kind, SoakKind::Boom);
        assert_eq!(e.iwad.source, SoakSource::Vendored);
        assert_eq!(e.iwad.file, "doom1.wad");
        assert_eq!(e.demos.len(), 1);
        assert_eq!(e.demos[0].source, SoakSource::Selftest);
        assert_eq!(e.demos[0].file, "boom-selftest.lmp");
        assert!(e.demos[0].sha256.is_some());
        assert_eq!(e.pwads.len(), 0);
        assert_eq!(e.max_tics, 300);
        assert!(!e.provenance.is_empty());
        // The curated corpus: four Boom + two MBF entries (boom-d2m7uvfast
        // was re-curated after the wall.rs wrapping-arithmetic fix -- see
        // the curation report), every one on the local pinned doom2.wad
        // with a cache-pinned demo.
        let boom = m.entries.iter().filter(|e| e.kind == SoakKind::Boom).count();
        let mbf = m.entries.iter().filter(|e| e.kind == SoakKind::Mbf).count();
        assert_eq!((boom, mbf), (4, 2));
        assert!(
            m.entries.iter().any(|e| e.name == "boom-d2m7uvfast"),
            "the re-curated external-oracle catch must stay in the manifest"
        );
        for e in m.entries.iter().skip(1)
        {
            assert_eq!(e.iwad.source, SoakSource::Local, "curated entries run on the local pinned IWAD");
            assert_eq!(e.iwad.file, "doom2.wad");
            assert!(e.iwad.sha256.is_some());
            assert_eq!(e.demos.len(), 1);
            assert_eq!(e.demos[0].source, SoakSource::Cache);
            assert!(e.demos[0].url.as_ref().unwrap().starts_with("https://dsdarchive.com/"));
            assert!(e.max_tics <= 20000, "CI budget: low tens of thousands of tics");
        }
    }

    /// Compact single-line manifest used as the flip base for the rejection
    /// tests (independent of the committed fixture's formatting).
    fn good_manifest_text() -> String
    {
        let sha = "a".repeat(64);
        format!(
            "{{\"version\":1,\"entries\":[{{\"name\":\"probe\",\"kind\":\"boom\",\
             \"iwad\":{{\"source\":\"vendored\",\"file\":\"doom1.wad\"}},\
             \"demos\":[{{\"source\":\"selftest\",\"file\":\"probe.lmp\",\"sha256\":\"{sha}\"}}],\
             \"pwads\":[],\"max_tics\":10,\"provenance\":\"probe\"}}]}}"
        )
    }

    #[test]
    fn rejects_bad_manifests()
    {
        let good = good_manifest_text();
        let flip = |from: &str, to: &str| good.replace(from, to);
        let expect = |text: String, needle: &str|
        {
            let err = parse_soak_manifest(&text, "m").unwrap_err();
            assert!(err.contains(needle), "expected {needle:?} in: {err}");
        };

        // Unknown top-level key.
        expect(flip("\"entries\":", "\"extra\":1,\"entries\":"), "unknown key");

        // Wrong version.
        expect(flip("\"version\":1", "\"version\":2"), "version");

        // Bad kind.
        expect(flip("\"kind\":\"boom\"", "\"kind\":\"mbf21\""), "\"kind\"");

        // Unknown key inside the demo object.
        expect(flip("\"sha256\"", "\"note\":1,\"sha256\""), "unknown key");

        // Non-hex sha.
        expect(flip("\"sha256\":\"aaaa", "\"sha256\":\"zzzz"), "64 hex");

        // Empty demos array (duplicate-key semantics: the LAST "demos" wins).
        expect(flip("\"pwads\":[]", "\"demos\":[],\"pwads\":[]"), "non-empty array");

        // Demo file without the .lmp extension.
        expect(flip("probe.lmp", "probe.demo"), ".lmp");

        // Entry name with a path separator.
        expect(flip("\"name\":\"probe\"", "\"name\":\"../evil\""), "name");

        // Zero max_tics.
        expect(flip("\"max_tics\":10", "\"max_tics\":0"), "at least 1");

        // Empty provenance.
        expect(flip("\"provenance\":\"probe\"", "\"provenance\":\"\""), "non-empty");
    }

    #[test]
    fn cache_files_demand_url_and_sha()
    {
        let text = r#"{
            "version": 1,
            "entries": [
                {
                    "name": "probe",
                    "kind": "boom",
                    "iwad": { "source": "vendored", "file": "freedoom1.wad" },
                    "demos": [ { "source": "cache", "file": "demo.lmp", "sha256": "aa" } ],
                    "pwads": [],
                    "max_tics": 10,
                    "provenance": "probe"
                }
            ]
        }"#;
        let err = parse_soak_manifest(text, "probe").unwrap_err();
        assert!(err.contains("64 hex"), "{err}");

        let text = text.replace("\"file\": \"demo.lmp\", \"sha256\": \"aa\"", "\"file\": \"demo.lmp\"");
        let err = parse_soak_manifest(&text, "probe").unwrap_err();
        assert!(err.contains("requires \"url\""), "{err}");

        let text = text.replace(
            "\"source\": \"cache\", \"file\": \"demo.lmp\"",
            "\"source\": \"cache\", \"url\": \"https://example.invalid/demo.lmp\", \"file\": \"demo.lmp\", \"sha256\": \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"",
        );
        assert!(parse_soak_manifest(&text, "probe").is_ok());
    }

    #[test]
    fn demo_tic_count_reads_the_boom_layout()
    {
        let mut bytes = vec![0u8; BOOM_HEADER_LEN];
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        bytes.extend_from_slice(&[1, 2, 3, 4]);
        bytes.push(DEMOMARKER);
        assert_eq!(demo_tic_count(SoakKind::Boom, &bytes), Some(2));
        assert_eq!(demo_tic_count(SoakKind::Mbf, &bytes), Some(2));

        // Truncated body / missing marker / ragged tail all decline.
        assert_eq!(demo_tic_count(SoakKind::Boom, &bytes[..bytes.len() - 1]), None);
        let mut marked = bytes.clone();
        *marked.last_mut().unwrap() = 0x7f;
        assert_eq!(demo_tic_count(SoakKind::Boom, &marked), None);
        let mut ragged = bytes.clone();
        ragged.insert(ragged.len() - 1, 0);
        assert_eq!(demo_tic_count(SoakKind::Boom, &ragged), None);
        assert_eq!(demo_tic_count(SoakKind::Boom, &bytes[..40]), None);
    }

    /// prboom+/dsda-doom append an extended-metadata block after the end
    /// marker (the real cl9 corpus shape -- DSDA demos); the engine stops at
    /// the marker, so the count must too. A 0x80 byte inside the trailer
    /// must not fool the walk.
    #[test]
    fn demo_tic_count_stops_at_the_engine_marker_before_a_trailer()
    {
        let mut bytes = vec![0u8; BOOM_HEADER_LEN];
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        bytes.extend_from_slice(&[1, 2, 3, 4]);
        bytes.extend_from_slice(&[1, 2, 3, 4]);
        bytes.push(DEMOMARKER);
        assert_eq!(demo_tic_count(SoakKind::Boom, &bytes), Some(3));

        // Trailer: metadata records after the marker; one record's payload
        // even contains an 0x80 byte at a non-tic-boundary offset.
        bytes.extend_from_slice(b"PWAD\0\0\0\x03\x80ab");
        bytes.extend_from_slice(b"CMDLINE\0");
        assert_eq!(demo_tic_count(SoakKind::Boom, &bytes), Some(3));
        assert_eq!(demo_tic_count(SoakKind::Mbf, &bytes), Some(3));
    }

    #[test]
    fn local_files_forbid_url_and_demand_sha()
    {
        let sha = "a".repeat(64);
        let base = r#"{
            "version": 1,
            "entries": [
                {
                    "name": "probe",
                    "kind": "boom",
                    "iwad": { "source": "local", "file": "doom2.wad", "sha256": "IWADSHA" },
                    "demos": [ { "source": "selftest", "file": "probe.lmp", "sha256": "DEmosha" } ],
                    "pwads": [],
                    "max_tics": 10,
                    "provenance": "probe"
                }
            ]
        }"#
        .replace("IWADSHA", &sha)
        .replace("DEmosha", &sha);
        assert!(parse_soak_manifest(&base, "probe").is_ok());

        // url on a local file is forbidden (no legal download exists).
        let err = parse_soak_manifest(
            &base.replace(
                "{ \"source\": \"local\", \"file\": \"doom2.wad\"",
                "{ \"url\": \"https://x/y\", \"source\": \"local\", \"file\": \"doom2.wad\"",
            ),
            "probe",
        )
        .unwrap_err();
        assert!(err.contains("forbidden on a local file"), "{err}");

        // A missing sha is a hard error (the hand-placed bytes are pinned).
        let no_sha = base.replace(&format!("\"doom2.wad\", \"sha256\": \"{sha}\""), "\"doom2.wad\"");
        let err = parse_soak_manifest(&no_sha, "probe").unwrap_err();
        assert!(err.contains("local file requires \"sha256\""), "{err}");
    }

    #[test]
    fn job_spec_roundtrips()
    {
        let play = JobSpec {
            role: ROLE_PLAY.to_string(),
            name: "boom-selftest".to_string(),
            kind: SoakKind::Boom,
            iwad: r"D:\temp odd\doom1.wad".to_string(),
            pwads: vec![r"C:\a b\pw.wad".to_string()],
            demo: Some("/home/x/d.lmp".to_string()),
            stem: "boom-selftest".to_string(),
            tics: 300,
            hold_tics: 0,
        };
        let text = job_spec_json(&play);
        assert_eq!(parse_job_spec(&text).unwrap(), play);

        let record = JobSpec {
            role: ROLE_RECORD.to_string(),
            name: "boom-selftest".to_string(),
            kind: SoakKind::Boom,
            iwad: "doom1.wad".to_string(),
            pwads: Vec::new(),
            demo: None,
            stem: "boom-selftest".to_string(),
            tics: 300,
            hold_tics: 100,
        };
        let text = job_spec_json(&record);
        assert!(text.contains("\"demo\":null"));
        assert_eq!(parse_job_spec(&text).unwrap(), record);
        assert!(parse_job_spec(&text.replace("\"tics\":300", "\"tics\":-1")).unwrap_err().contains("non-negative"));
        assert!(parse_job_spec(&text.replace("\"role\"", "\"nope\"")).unwrap_err().contains("unknown key"));
    }

    #[test]
    fn bless_doc_roundtrips_and_series_hash_is_stable()
    {
        let b = BlessDoc {
            version: 1,
            name: "boom-selftest".to_string(),
            kind: SoakKind::Boom,
            demos: vec![BlessDemo {
                file: "boom-selftest.lmp".to_string(),
                tics: 300,
                final_state_hash: "0x0123456789abcdef".to_string(),
                series_sha256: "aa".repeat(32),
            }],
        };
        let text = bless_doc_json(&b);
        assert_eq!(parse_bless_doc(&text).unwrap(), b);

        let series = vec![(1u64, 0xdead), (2u64, 0xbeef)];
        let h1 = to_hex32(&sha256(series_text(&series).as_bytes()));
        let h2 = to_hex32(&sha256(series_text(&series).as_bytes()));
        assert_eq!(h1, h2);
        let flipped = vec![(1u64, 0xdead), (2u64, 0xbeec)];
        assert_ne!(h1, to_hex32(&sha256(series_text(&flipped).as_bytes())));
    }
}
